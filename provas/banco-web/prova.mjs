// Roda a prova 4 no Chrome instalado, com um perfil descartável, e escreve o resultado em JSON.
//   node prova.mjs <dist> <native.exe> <pasta de trabalho> [--visivel] [--variantes]
import { execFileSync, spawn } from 'node:child_process';
import { createServer } from 'node:http';
import { readFileSync, rmSync, mkdirSync, writeFileSync } from 'node:fs';
import { join, resolve, extname, sep } from 'node:path';
import { gzipSync } from 'node:zlib';

const [distArg, nativeExe, workArg, ...flags] = process.argv.slice(2);
const visible = flags.includes('--visivel');
const dist = resolve(distArg);
const work = resolve(workArg);
const chromePath = process.env.CHROME ?? 'C:/Program Files/Google/Chrome/Application/chrome.exe';
mkdirSync(work, { recursive: true });
const native = (...args) => execFileSync(nativeExe, args, { encoding: 'utf8' });
const report = {};
const failures = [];
const check = (label, ok, detail) => {
  if (!ok) failures.push(label);
  console.error(`${ok ? 'ok   ' : 'FALHA'} ${label}${detail === undefined ? '' : `: ${detail}`}`);
};

// Servidor sem COOP nem COEP, como a hospedagem de hoje.
const types = { '.html': 'text/html', '.js': 'text/javascript', '.wasm': 'application/wasm', '.db': 'application/octet-stream' };
const uploads = new Map();
const server = createServer((req, res) => {
  const path = new URL(req.url, 'http://x').pathname;
  if (req.method === 'PUT') {
    const chunks = [];
    req.on('data', (c) => chunks.push(c)).on('end', () => {
      uploads.set(path, Buffer.concat(chunks));
      res.end();
    });
    return;
  }
  try {
    const file = path === '/fixture.db' ? join(work, 'origem.db') : resolve(dist, `.${path === '/' ? '/index.html' : path}`);
    if (path !== '/fixture.db' && !file.startsWith(dist + sep)) throw new Error('fora da pasta');
    const body = readFileSync(file);
    res.writeHead(200, { 'content-type': types[extname(file)] ?? 'text/plain' }).end(body);
  } catch {
    res.writeHead(404).end();
  }
});
await new Promise((ok) => server.listen(0, '127.0.0.1', ok));
const origin = `http://127.0.0.1:${server.address().port}`;

const profile = join(work, 'perfil');
rmSync(profile, { recursive: true, force: true });

async function launch() {
  const args = [`--user-data-dir=${profile}`, '--remote-debugging-port=0', '--no-first-run', '--no-default-browser-check'];
  if (!visible) args.push('--headless=new');
  const proc = spawn(chromePath, [...args, 'about:blank'], { stdio: ['ignore', 'ignore', 'pipe'] });
  const wsUrl = await new Promise((ok, fail) => {
    let text = '';
    proc.stderr.on('data', (d) => {
      text += d;
      const m = text.match(/DevTools listening on (ws:\S+)/);
      if (m) ok(m[1]);
    });
    proc.on('exit', () => fail(new Error(`Chrome saiu: ${text}`)));
  });
  const ws = new WebSocket(wsUrl);
  await new Promise((ok) => ws.addEventListener('open', ok));
  let id = 0;
  const waiting = new Map();
  ws.addEventListener('message', ({ data }) => {
    const msg = JSON.parse(data);
    if (!waiting.has(msg.id)) return;
    const { ok, fail } = waiting.get(msg.id);
    waiting.delete(msg.id);
    if (msg.error) fail(new Error(msg.error.message));
    else ok(msg.result);
  });
  const send = (method, params = {}, sessionId) =>
    new Promise((ok, fail) => {
      waiting.set(++id, { ok, fail });
      ws.send(JSON.stringify({ id, method, params, sessionId }));
    });
  const tab = async () => {
    const { targetId } = await send('Target.createTarget', { url: origin });
    const { sessionId } = await send('Target.attachToTarget', { targetId, flatten: true });
    const evaluate = async (expression) => {
      const r = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true }, sessionId);
      if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description?.split('\n')[0] ?? r.exceptionDetails.text);
      return r.result.value;
    };
    const loaded = async () => {
      for (let i = 0; i < 200; i++) {
        if (await evaluate('globalThis.ready === true').catch(() => false)) return;
        await new Promise((ok) => setTimeout(ok, 50));
      }
      throw new Error('a página não ficou pronta');
    };
    await loaded();
    return {
      evaluate,
      call: (method, ...args) => evaluate(`call(${[method, ...args].map((a) => JSON.stringify(a)).join(',')})`),
      reload: async () => {
        await evaluate('globalThis.ready = false');
        await send('Page.reload', {}, sessionId);
        await loaded();
      },
      close: () => send('Target.closeTarget', { targetId }),
    };
  };
  const quit = async () => {
    const gone = new Promise((ok) => proc.on('exit', ok));
    await send('Browser.close').catch(() => {});
    await gone;
  };
  const { product } = await send('Browser.getVersion');
  return { tab, quit, product };
}

const errorOf = (promise) => promise.then(() => null, (e) => e.message.replace(/^Error: /, ''));
/** Abre insistindo enquanto a trava for de outra aba. Devolve quantas tentativas levou. */
async function openRetrying(tab, name) {
  for (let attempt = 1; ; attempt++) {
    const error = await errorOf(tab.call('open', name));
    if (!error) return attempt;
    if (attempt === 20 || JSON.parse(error).kind !== 'in_use') throw new Error(error);
    await new Promise((ok) => setTimeout(ok, 100));
  }
}
/** Mesmos decks, sem depender da ordem das chaves do JSON. */
const sameDecks = (x, y) => {
  const list = (v) => JSON.stringify((typeof v === 'string' ? JSON.parse(v) : v).map((d) => [d.id, d.name, d.format, d.card_count]));
  return list(x) === list(y);
};
const stats = (list) => {
  const s = [...list].sort((a, b) => a - b);
  const round = (n) => Math.round(n * 100) / 100;
  return { mediana_ms: round(s[Math.floor(s.length / 2)]), pior_ms: round(s.at(-1)), medidas: s.length };
};

let chrome = await launch();
if (flags.includes('--variantes')) {
  const a = await chrome.tab();
  await a.call('open', 'variantes.db');
  await a.evaluate(`call('sample_names_json', 150000).then((j) => { globalThis.names = j; })`);
  const today = { cache_kib: 2000, sorted: false, extra_index: true };
  const variants = {
    'como hoje': today,
    'cache de 64 MB': { ...today, cache_kib: 64000 },
    'em ordem': { ...today, sorted: true },
    'sem o índice repetido': { ...today, extra_index: false },
    'em ordem e sem o índice repetido': { ...today, sorted: true, extra_index: false },
    'os três': { cache_kib: 64000, sorted: true, extra_index: false },
  };
  // Duas voltas, para o primeiro uso do arquivo não favorecer ninguém.
  const times = {};
  for (let round = 0; round < 2; round++) {
    for (const [label, options] of Object.entries(variants)) {
      const ms = await a.evaluate(`call('import_names_with', names, ${JSON.stringify(JSON.stringify(options))})`);
      (times[label] ??= []).push(Math.round(ms));
    }
  }
  console.log(JSON.stringify(times, null, 2));
  await chrome.quit();
  server.close();
  process.exit(0);
}
report.chrome = chrome.product + (visible ? ', com janela' : ', sem janela');
try {
  let a = await chrome.tab();
  report.isolada = await a.evaluate('crossOriginIsolated');
  report.carregar_wasm_ms = await a.call('load_ms');
  await a.call('open', 'prova.db');
  report.info = JSON.parse(await a.call('info'));

  // 1. Mesma bateria nos dois lados.
  const nativeText = native('bateria');
  const webText = await a.call('battery');
  writeFileSync(join(work, 'bateria-nativa.txt'), nativeText);
  writeFileSync(join(work, 'bateria-navegador.txt'), webText);
  check('bateria igual à nativa', nativeText === webText);
  report.versao_nativa = nativeText.match(/versao: (.*)/)[1];
  check('mesma versão do SQLite', report.versao_nativa === report.info.sqlite_version, report.info.sqlite_version);

  // 2. Gravar, recarregar, fechar o Chrome e ler.
  await a.call('save_sample_decks');
  const before = await a.call('decks_with_counts');
  check('três decks gravados', JSON.parse(before).length === 3);
  await a.reload();
  report.tentativas_depois_de_recarregar = await openRetrying(a, 'prova.db');
  check('dados iguais depois de recarregar', (await a.call('decks_with_counts')) === before);
  await chrome.quit();
  chrome = await launch();
  a = await chrome.tab();
  await openRetrying(a, 'prova.db');
  check('dados iguais depois de fechar e abrir o Chrome', (await a.call('decks_with_counts')) === before);

  // 3. 150 mil linhas, três vezes, e busca por prefixo.
  await a.evaluate(`call('sample_names_json', 150000).then((j) => { globalThis.names = j; })`);
  report.json_mb = (await a.evaluate('new Blob([names]).size')) / 1e6;
  report.importar = [];
  for (let i = 0; i < 3; i++) {
    report.importar.push(JSON.parse(await a.evaluate(
      `(async () => { const t = performance.now(); const r = JSON.parse(await call('import_names', names)); r.visto_da_pagina_ms = performance.now() - t; return JSON.stringify(r); })()`)));
  }
  check('150 mil linhas em até 15 s', report.importar.every((r) => r.visto_da_pagina_ms <= 15000),
    report.importar.map((r) => Math.round(r.visto_da_pagina_ms)).join(', '));
  check('150 mil linhas contadas', (await a.call('count', 'card_names')) === 150000);
  await a.reload();
  await openRetrying(a, 'prova.db');
  const prefixes = ['kadra', 'são', 'go', 'a', 'trishi', 'vorlu', 'zzz', 'corno', 'be', 'lumi'];
  report.busca = {};
  for (const like of [false, true]) {
    const first = JSON.parse(await a.call('time_prefix', 'mira', like, 25));
    const times = [];
    for (let round = 0; round < 5; round++) {
      for (const p of prefixes) times.push(JSON.parse(await a.call('time_prefix', p, like, 25)).ms);
    }
    report.busca[like ? 'like' : 'faixa'] = { primeira_ms: first.ms, ...stats(times) };
  }
  const seen = JSON.parse(await a.evaluate(
    `(async () => { const out = []; for (let i = 0; i < 5; i++) for (const p of ${JSON.stringify(prefixes)}) { const t = performance.now(); await call('search_prefix', p, 25); out.push(performance.now() - t); } return JSON.stringify(out); })()`));
  report.busca.faixa_vista_da_pagina = stats(seen);
  check('busca por faixa em até 50 ms', report.busca.faixa_vista_da_pagina.pior_ms <= 50, JSON.stringify(report.busca.faixa_vista_da_pagina));

  // 4. Segunda aba.
  const b = await chrome.tab();
  report.segunda_aba = JSON.parse((await errorOf(b.call('open', 'prova.db'))) ?? '{"kind":"abriu"}');
  check('segunda aba reconhecida no Rust', report.segunda_aba.kind === 'in_use', JSON.stringify(report.segunda_aba));
  check('primeira aba segue funcionando', (await a.call('decks_with_counts')) === before);
  await a.close();
  report.tentativas_da_segunda_aba = await openRetrying(b, 'prova.db');
  check('segunda aba abre quando a primeira fecha', (await b.call('decks_with_counts')) === before);

  // 5. Importar e exportar.
  const source = join(work, 'origem.db');
  for (const end of ['', '-wal', '-shm']) rmSync(source + end, { force: true });
  native('gera', source);
  const original = readFileSync(source);
  report.origem = { bytes: original.length, versao_de_escrita: original[18], ...JSON.parse(native('confere', source)) };
  report.exportar_com_conexao_aberta = await b.call('export_while_open');
  report.importar_arquivo = await b.evaluate(
    `fetch('/fixture.db').then((r) => r.arrayBuffer()).then((x) => call('import_db', new Uint8Array(x)))`);
  check('integridade depois de importar', report.importar_arquivo === 'ok');
  check('decks importados', sameDecks(await b.call('decks_with_counts'), report.origem.decks));
  check('nomes importados', (await b.call('count', 'card_names')) === 5000);
  await b.evaluate(`call('export_db').then((x) => fetch('/exportado.db', { method: 'PUT', body: x }))`);
  const exported = uploads.get('/exportado.db');
  const target = join(work, 'exportado.db');
  writeFileSync(target, exported);
  report.exportado = { bytes: exported.length, versao_de_escrita: exported[18], ...JSON.parse(native('confere', target)) };
  report.bytes_diferentes = [...original.keys()].filter((i) => original[i] !== exported[i]).slice(0, 20);
  check('integridade do exportado, no nativo', report.exportado.integridade === 'ok');
  check('exportado com os mesmos dados', sameDecks(report.exportado.decks, report.origem.decks) && report.exportado.nomes === 5000);
  report.arquivo_estragado = await errorOf(b.evaluate(`call('import_db', new Uint8Array(8192).fill(7))`));
  const cut = await errorOf(b.evaluate(
    `fetch('/fixture.db').then((r) => r.arrayBuffer()).then((x) => { const y = new Uint8Array(x); y.fill(0, 8192, 40960); return call('import_db', y); })`));
  report.arquivo_com_paginas_zeradas = cut;
  check('arquivo estragado recusado', report.arquivo_estragado !== null && cut !== null);
  check('banco atual intacto depois da recusa', sameDecks(await b.call('decks_with_counts'), report.origem.decks) && (await b.call('count', 'card_names')) === 5000);

  // 6. Tamanho.
  const wasm = readFileSync(join(dist, 'pkg/prova_banco_web_bg.wasm'));
  report.wasm = { bytes: wasm.length, gzip: gzipSync(wasm, { level: 9 }).length };
} catch (error) {
  failures.push(`interrompida: ${error.message}`);
  console.error(error);
} finally {
  await chrome.quit();
  server.close();
}
report.falhas = failures;
console.log(JSON.stringify(report, null, 2));
process.exitCode = failures.length ? 1 : 0;
