// O índice de nomes no aparelho: baixar e gravar, procurar a cada tecla, trocar por um mais
// novo, morrer no meio da troca, ficar sem espaço e perder a conexão.
//
//   node tools/ci/app-index.mjs <apk> <pasta com cartas-1.json> <pasta de saída>
//
// Pede um APK que baixe o índice de http://127.0.0.1:9080/: o do main ainda não baixa de
// lugar nenhum. O servidor é este roteiro, e o emulador chega nele pelo adb. Mede e conta;
// só reprova o que o aplicativo não pode ter: índice estragado, decks parados ou queda.
import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { gunzipSync, gzipSync } from 'node:zlib';
import { Worker, isMainThread, parentPort } from 'node:worker_threads';
import { fileURLToPath } from 'node:url';
import { sleep } from './chrome.mjs';
import * as device from './app-device.mjs';

const PORT = 9080;

// --- O servidor, noutra thread: o adb prende a do roteiro ---

function serve() {
  let mode = { folder: '', rate: 0, stall: 0, cut: 0, off: true };
  parentPort.on('message', (next) => { mode = next; });
  createServer(async (request, response) => {
    const name = request.url.slice(1);
    const { folder, rate, stall, cut, off } = mode;
    // Cada espera pela rede deixa um ouvinte.
    response.setMaxListeners(0);
    const say = (what, sent = 0) => parentPort.postMessage({ what, name, sent, at: Date.now() });
    say('pedido');
    response.setHeader('Access-Control-Allow-Origin', '*');
    if (off || !/^cartas-[\w.-]+$/.test(name)) {
      response.writeHead(404).end();
      return;
    }
    const bytes = readFileSync(join(folder, name));
    response.writeHead(200, { 'Content-Length': bytes.length, 'Content-Type': 'application/octet-stream' });
    if (name.endsWith('.json')) {
      response.end(bytes);
      return;
    }
    const step = rate ? Math.ceil(rate / 20) : 65_536;
    let gone = false;
    response.on('close', () => { gone = true; });
    for (let at = 0; at < bytes.length && !gone; at += step) {
      if (stall && at >= stall) {
        say('parou', at);
        return;
      }
      if (cut && at >= cut) {
        say('cortou', at);
        response.destroy();
        return;
      }
      if (!response.write(bytes.subarray(at, at + step))) {
        await new Promise((ok) => { response.once('drain', ok); response.once('close', ok); });
      }
      if (rate) await sleep(50);
    }
    response.end();
    response.on('finish', () => say('acabou', bytes.length));
  }).listen(PORT, '127.0.0.1');
}

if (!isMainThread) serve();
else await main();

async function main() {
  const { PACKAGE, adb, ask, consoleErrors, fill, listeners, path, pid, press, prove, root, run, shell, start, stop, until } = device;
  const [apk, source, out] = process.argv.slice(2);
  if (!out) {
    console.log('::error::uso: app-index.mjs <apk> <pasta com cartas-1.json> <pasta de saída>');
    process.exit(2);
  }
  const FOLDER = `/data/data/${PACKAGE}/cartas`;
  const FILLER = '/data/local/tmp/enche';
  const work = mkdtempSync(join(tmpdir(), 'indice-'));
  process.on('exit', () => rmSync(work, { recursive: true, force: true }));
  const note = (text) => console.log(`  ${text}`);

  // O índice de verdade, e o mesmo com a data de 60 dias antes, para haver o que trocar.
  const fresh = JSON.parse(readFileSync(join(source, 'cartas-1.json'), 'utf8'));
  const old = join(work, 'velho');
  mkdirSync(old);
  const raw = join(work, 'velho.db');
  writeFileSync(raw, gunzipSync(readFileSync(join(source, fresh.file))));
  const db = new DatabaseSync(raw);
  const aged = new Date(Date.parse(fresh.updated_at) - 60 * 86_400_000).toISOString();
  db.prepare('UPDATE about SET updated_at = ?').run(aged);
  db.close();
  const opened = readFileSync(raw);
  const hash = createHash('sha256').update(opened).digest('hex');
  const packed = gzipSync(opened, { level: 9 });
  const stale = { ...fresh, updated_at: aged, file: `cartas-${hash.slice(0, 16)}.db.gz`, bytes: packed.length, opened_bytes: opened.length, sha256: hash };
  writeFileSync(join(old, stale.file), packed);
  writeFileSync(join(old, 'cartas-1.json'), JSON.stringify(stale));
  const onDevice = (manifest) => manifest.file.replace(/\.gz$/, '');

  const server = new Worker(fileURLToPath(import.meta.url));
  const events = [];
  server.on('message', (event) => events.push(event));
  server.on('error', (error) => { throw error; });
  const publish = (mode) => server.postMessage({ rate: 0, stall: 0, cut: 0, off: false, ...mode });
  const saw = (what, end) => events.findLast((event) => event.what === what && event.name.endsWith(end));

  const warnings = [];
  listeners.add(({ method, params }) => {
    if (method === 'Runtime.consoleAPICalled' && params.type === 'warning') warnings.push(params.args.map(({ value, description }) => value ?? description).join(' '));
  });

  /** Um pedido ao índice, pela ligação da página. */
  const index = async (call) => {
    const text = JSON.stringify(JSON.stringify({ Index: call }));
    const answer = JSON.parse(await run(`await __TAURI_INTERNALS__.invoke('store_call', { call: ${text} })`));
    if (!('Ok' in answer)) throw new Error(`o banco recusou: ${JSON.stringify(answer)}`);
    return answer.Ok;
  };
  const state = async () => (await index({ state: {} }))?.updated_at ?? 'nenhum';
  const which = async () => ({ [aged]: 'velho', [fresh.updated_at]: 'novo' })[await state()] ?? (await state());
  const files = () => root(`ls -A ${FOLDER} 2>/dev/null || true`).split('\n').filter(Boolean);
  const arrived = (name, timeout = 60_000) => until(`o índice ${name} não entrou`, async () => (await which()) === name, timeout);
  async function works() {
    const found = await index({ containing: { text: 'lightning bolt', limit: 5 } });
    if (!found.some(({ name }) => name === 'Lightning Bolt')) throw new Error(`o índice não acha Lightning Bolt: ${JSON.stringify(found)}`);
  }
  /** Um arquivo só na pasta, e ele responde. */
  async function isTidy() {
    const now = files();
    if (now.length !== 1) throw new Error(`sobrou na pasta: ${now.join(', ')}`);
    await works();
  }
  /** Só o índice velho no aparelho, e o aplicativo parado. */
  async function backToOld() {
    await stop();
    root(`rm -rf ${FOLDER}`);
    publish({ folder: old });
    await start();
    await arrived('velho');
    await stop();
  }
  const processes = () => {
    const page = root('ps -A -o PID,NAME').split('\n').find((line) => /sandboxed_process/.test(line));
    return { aplicativo: pid(), página: page.trim().split(/\s+/)[0] };
  };
  const memory = (id) => {
    const status = root(`cat /proc/${id}/status`);
    const read = (name) => Math.round(Number(new RegExp(`${name}:\\s+(\\d+)`).exec(status)?.[1]) / 1024);
    return `${read('VmRSS')} MB, pico ${read('VmHWM')}`;
  };
  /** Os erros de rede que o WebView escreve, no passo em que a falha é o ensaio. */
  const forgive = (from) => {
    const strange = consoleErrors.splice(from).filter((error) => !/ERR_|404/.test(error));
    if (strange.length) throw new Error(`no console: ${strange.join(' | ')}`);
  };
  const median = (list) => list.toSorted((a, b) => a - b)[list.length >> 1];
  /** Na página, enquanto o índice chega: quanto o banco demora a responder à tela. */
  const watchBank = () => run(`(() => {
    const seen = window.seen = { times: [], done: false };
    (async () => {
      while (!seen.done) {
        const begin = performance.now();
        await __TAURI_INTERNALS__.invoke('store_call', { call: '{"Decks":{"list":{}}}' });
        seen.times.push(performance.now() - begin);
        await new Promise((ok) => setTimeout(ok, 20));
      }
    })();
    return true;
  })()`);
  const bankTimes = async () => {
    const times = await run('(window.seen.done = true, window.seen.times)');
    return `o banco respondeu à tela em ${median(times).toFixed(0)} ms, e no pior em ${Math.max(...times).toFixed(0)} ms, em ${times.length} pedidos`;
  };

  await prove(out, {
    'instala, sem índice publicado': async () => {
      adb('reverse', `tcp:${PORT}`, `tcp:${PORT}`);
      const answer = device.install(apk);
      if (!/Success/.test(answer)) throw new Error(answer);
      const from = consoleErrors.length;
      publish({ off: true });
      await start();
      await until('o aplicativo não pediu o manifesto', () => saw('pedido', '.json'), 20_000);
      if ((await state()) !== 'nenhum') throw new Error('há índice antes de publicar');
      await press('Novo deck');
      await fill('Índice', 'Criar');
      await until('o deck não foi gravado', async () => (await path()).startsWith('/deck/'));
      forgive(from);
      return `a página avisou: ${warnings.join(' | ') || 'nada'}`;
    },
    'baixa e grava pela primeira vez, sem limite de velocidade': async () => {
      const seen = [];
      for (let lap = 0; lap < 5; lap += 1) {
        await stop();
        root(`rm -rf ${FOLDER}`);
        events.length = 0;
        publish({ folder: source });
        await start();
        await arrived('novo');
        const done = Date.now();
        seen.push({ all: done - saw('pedido', '.json').at, network: saw('acabou', '.gz').at - saw('pedido', '.gz').at, after: done - saw('acabou', '.gz').at });
      }
      await isTidy();
      const size = root(`stat -c %s ${FOLDER}/${onDevice(fresh)}`);
      const ids = processes();
      return `${fresh.bytes} bytes baixados, ${size} no aparelho. Do manifesto ao índice em uso: ${seen.map(({ all }) => all).join(', ')} ms. Rede: ${seen.map(({ network }) => network).join(', ')} ms. Mandar ao banco, conferir e gravar: ${seen.map(({ after }) => after).join(', ')} ms. Aplicativo: ${memory(ids.aplicativo)}; página: ${memory(ids.página)}`;
    },
    'baixa a 10 Mbit/s, com a tela em uso': async () => {
      await stop();
      root(`rm -rf ${FOLDER}`);
      events.length = 0;
      publish({ folder: source, rate: 1_250_000 });
      await start();
      await watchBank();
      await arrived('novo', 60_000);
      const all = Date.now() - saw('pedido', '.json').at;
      return `${(all / 1000).toFixed(1)} s ao todo; ${await bankTimes()}`;
    },
    'procura no índice, direto no banco': async () => {
      const lines = [];
      for (const word of ['l', 'li', 'lig', 'light', 'lightning', 'lightning bolt', 'of the', 'xyzxyz']) {
        const times = await run(`await (async () => {
          const times = [];
          for (let i = 0; i < 20; i += 1) {
            const begin = performance.now();
            await __TAURI_INTERNALS__.invoke('store_call', { call: JSON.stringify({ Index: { containing: { text: ${JSON.stringify(word)}, limit: 200 } } }) });
            times.push(performance.now() - begin);
          }
          return times;
        })()`);
        lines.push(`"${word}": ${median(times).toFixed(1)} ms, a primeira ${times[0].toFixed(1)}, a pior ${Math.max(...times).toFixed(1)}`);
      }
      return lines.join('; ');
    },
    'procura a cada tecla, pela tela': async () => {
      await stop();
      publish({ off: true });
      await start();
      await until('o deck não apareceu', () => run(`!!document.querySelector('a[href^="/deck/"]')`));
      await run(`(document.querySelector('a[href^="/deck/"]').click(), true)`);
      await press('Adicionar carta');
      await until('a busca não abriu', () => run(`!!document.querySelector('dialog[open] input[aria-label="Nome da carta"]')`), 15_000);
      device.requests.length = 0;
      const seen = [];
      for (const word of ['lightning bolt', 'counterspell', 'sol ring']) {
        for (let size = 1; size <= word.length; size += 1) {
          if (word[size - 1] === ' ') continue;
          seen.push(await run(`await (async () => {
            const field = document.querySelector('dialog[open] input[aria-label="Nome da carta"]');
            const list = () => document.querySelector('.found-cards');
            const begin = performance.now();
            field.value = ${JSON.stringify(word.slice(0, size))};
            field.dispatchEvent(new Event('input', { bubbles: true }));
            await new Promise((ok) => requestAnimationFrame(ok));
            while (list()?.getAttribute('aria-busy') !== 'false') {
              if (performance.now() - begin > 10000) return -1;
              await new Promise((ok) => setTimeout(ok, 4));
            }
            await new Promise((ok) => requestAnimationFrame(() => setTimeout(ok)));
            return performance.now() - begin;
          })()`));
        }
        if (!(await run(`document.querySelector('.found-cards').innerText.toLowerCase().includes(${JSON.stringify(word)})`))) throw new Error(`a tela não achou ${word}`);
      }
      const asked = device.requests.filter((url) => url.startsWith('https://api.scryfall.com/')).length;
      if (seen.includes(-1)) throw new Error('uma busca não terminou em 10 s');
      return `da tecla à lista na tela, com a espera de quem digita: ${median(seen).toFixed(0)} ms, a pior ${Math.max(...seen).toFixed(0)}, em ${seen.length} teclas; pedidos ao Scryfall: ${asked}`;
    },
    'troca o índice velho pelo novo': async () => {
      await backToOld();
      events.length = 0;
      publish({ folder: source });
      await start();
      await watchBank();
      await arrived('novo');
      const times = await bankTimes();
      await isTidy();
      return times;
    },
    'morto no meio da troca, fica um índice inteiro': async () => {
      const part = `${FOLDER}/${onDevice(fresh)}.parte`;
      const whole = `${FOLDER}/${onDevice(fresh)}`;
      const wait = (what) => `n=0; while [ $n -lt 4000000 ]; do n=$((n+1)); if ${what}; then kill -9 $(pidof ${PACKAGE}); exit; fi; done`;
      const moments = {
        'baixando': null,
        'com o arquivo pela metade': `[ -s ${part} ]`,
        'logo depois de o arquivo ganhar o nome': `[ -e ${whole} ]`,
      };
      for (const [moment, test] of Object.entries(moments)) {
        const seen = [];
        for (let lap = 0; lap < 3; lap += 1) {
          await backToOld();
          events.length = 0;
          publish({ folder: source, rate: test ? 0 : 1_250_000 });
          const cutter = test && spawn(join(process.env.ANDROID_HOME, 'platform-tools/adb'), ['shell', 'su 0 sh'], { stdio: ['pipe', 'ignore', 'ignore'] });
          cutter?.stdin.end(wait(test));
          await device.launch();
          const before = pid();
          if (!test) {
            await until('o arquivo não foi pedido', () => saw('pedido', '.gz'), 20_000);
            await sleep(2_000);
            root(`kill -9 ${before}`);
          }
          await until('ninguém morreu', () => pid() !== before, 20_000);
          cutter?.kill();
          const found = files().map((name) => (name.endsWith('.parte') ? 'parte' : name === onDevice(fresh) ? 'novo' : 'velho')).join('+');
          await stop();
          // Sem servidor: vale o que ficou no aparelho.
          publish({ off: true });
          const from = consoleErrors.length;
          await start();
          const now = await which();
          await isTidy();
          await sleep(500);
          forgive(from);
          if (now !== 'velho' && now !== 'novo') throw new Error(`depois da morte ${moment}, o índice é ${now}`);
          seen.push(`ficou ${found}, abriu com o ${now}`);
        }
        note(`${moment}: ${seen.join('; ')}`);
      }
    },
    'sem espaço, o velho continua, e com espaço troca': async () => {
      await backToOld();
      const free = () => Number(shell('df -k /data | tail -1').trim().split(/\s+/)[3]);
      const seen = [];
      try {
        for (const megabytes of [10, 1]) {
          root(`rm -f ${FILLER}`);
          root(`fallocate -l ${(free() - megabytes * 1024) * 1024} ${FILLER}`);
          const before = free();
          warnings.length = 0;
          const from = consoleErrors.length;
          publish({ folder: source });
          await start();
          await until('a página não avisou que a troca falhou', () => warnings.length, 60_000);
          if ((await which()) !== 'velho') throw new Error(`o índice é ${await which()}`);
          await isTidy();
          forgive(from);
          const wrote = await ask({ create: { name: `Cheio ${megabytes}`, format: null } }).then(() => 'grava deck', (error) => `não grava deck: ${error.message}`);
          seen.push(`com ${(before / 1024).toFixed(1)} MB livres: ${warnings.join(' | ')}; ${wrote}`);
          await stop();
        }
      } finally {
        root(`rm -f ${FILLER}`);
      }
      const copy = device.copyDatabase('sem-espaco');
      device.isWhole(copy);
      copy.close();
      await start();
      await arrived('novo');
      await isTidy();
      return seen.join('. ');
    },
    'a conexão para, ou cai, no meio': async () => {
      const seen = [];
      for (const [name, mode] of Object.entries({ caiu: { cut: 3_000_000 }, parou: { stall: 3_000_000 } })) {
        await backToOld();
        warnings.length = 0;
        const from = consoleErrors.length;
        publish({ folder: source, ...mode });
        await start();
        const begin = Date.now();
        await until('a página não desistiu', () => warnings.length, 60_000);
        if ((await which()) !== 'velho') throw new Error(`o índice é ${await which()}`);
        await isTidy();
        forgive(from);
        seen.push(`${name}: desistiu em ${((Date.now() - begin) / 1000).toFixed(1)} s, com "${warnings.join(' | ')}"`);
      }
      publish({ folder: source });
      await stop();
      await start();
      await arrived('novo');
      return `${seen.join('; ')}; reaberto com a rede boa, trocou`;
    },
  });
}
