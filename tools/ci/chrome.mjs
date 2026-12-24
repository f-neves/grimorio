// O que as provas do site no Chrome têm em comum: servir o dist/ e falar com um
// Chrome sem janela. Só Node e um Chrome (`CHROME` diz outro caminho).
import { spawn, spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, readdirSync, rmSync } from 'node:fs';
import { readFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { DatabaseSync } from 'node:sqlite';
import { mkdirSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { extname, join, resolve, sep } from 'node:path';
import { securityHeaders } from '../preview/security.mjs';

// O `node:sqlite` sem opção na linha de comando veio no 22.13 e no 23.4.
const MIN_MINOR = { 22: 13, 23: 4 };
// A primeira com `Uint8Array.prototype.toBase64`.
const MIN_CHROME = 140;

const [major, minor] = process.versions.node.split('.').map(Number);
if (major < 22 || minor < MIN_MINOR[major]) {
  console.error(`Node ${process.versions.node} não serve: precisa do 22.13, do 23.4 ou mais novo`);
  process.exit(1);
}

// Prazo de cada tela e de cada pedido ao Chrome. Página presa num laço não
// responde a pedido nenhum.
export const TIMEOUT = 20_000;
// Numa máquina do CI recém-ligada, abrir o Chrome e a primeira página já levou 43 s.
const START_TIMEOUT = 120_000;
// Prazo para o Chrome sair no fim.
const EXIT_TIMEOUT = 3_000;

const TYPES = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.wasm': 'application/wasm',
  '.json': 'application/json',
  '.svg': 'image/svg+xml',
};

// O manifesto do índice de nomes, que não vem no dist/: é publicado ao lado do site.
const INDEX_MANIFEST = '/cartas-1.json';

export const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));

/**
 * O dist/ servido como a publicação promete (CONTRACTS.md): na raiz, com o index.html
 * para endereço de tela e 404 para arquivo ausente. O `answer` vê cada pedido antes e
 * devolve true se já cuidou dele. Toda resposta leva os cabeçalhos de segurança da
 * publicação: o que eles barram aparece como erro no console.
 */
export async function serve(dist, answer) {
  const security = securityHeaders(await readFile(join(dist, 'index.html'), 'utf8'));
  const server = createServer(async (req, res) => {
    const path = decodeURIComponent(new URL(req.url, 'http://x').pathname);
    for (const [name, value] of Object.entries(security)) res.setHeader(name, value);
    if (await answer(path, res)) return;
    let file = join(dist, path);
    let body = file.startsWith(dist + sep) ? await readFile(file).catch(() => null) : null;
    // Sem ele a página só avisa no console. Um 404 contaria como erro de quem o pediu, e
    // conforme a pressa da aba. Qualquer outro arquivo ausente continua sendo erro.
    if (body === null && path === INDEX_MANIFEST) {
      res.writeHead(200, { 'content-type': TYPES['.json'] }).end('{}');
      return;
    }
    if (body === null && extname(path)) {
      res.writeHead(404).end();
      return;
    }
    if (body === null) {
      file = join(dist, 'index.html');
      body = await readFile(file);
    }
    res.writeHead(200, { 'content-type': TYPES[extname(file)] ?? 'application/octet-stream' });
    res.end(body);
  });
  await new Promise((ok) => server.listen(0, '127.0.0.1', ok));
  return server;
}

function findChrome() {
  const found = [
    process.env.CHROME,
    '/usr/bin/google-chrome',
    'C:/Program Files/Google/Chrome/Application/chrome.exe',
  ].find((path) => path && existsSync(path));
  if (!found) throw new Error('Chrome não encontrado: diga o caminho em CHROME');
  return found;
}

/** Abre o Chrome e fala com ele por um cano: se este programa morrer, o Chrome fecha. */
export function launch(profile) {
  const chrome = spawn(
    findChrome(),
    [
      '--headless=new',
      '--remote-debugging-pipe',
      `--user-data-dir=${profile}`,
      '--no-first-run',
      '--disable-extensions',
      '--disable-background-networking',
      // As abas abrem juntas: sem isto, os relógios das que ficam atrás atrasam.
      '--disable-background-timer-throttling',
      '--disable-backgrounding-occluded-windows',
      '--disable-renderer-backgrounding',
      'about:blank',
    ],
    { stdio: ['ignore', 'ignore', 'ignore', 'pipe', 'pipe'] },
  );
  const pending = new Map();
  const listeners = [];
  // Depois do primeiro erro o Chrome não volta: o que estava pedido e o que vier
  // recebem esse erro na hora.
  let failure = null;
  const fail = (error) => {
    failure ??= error;
    for (const { no } of pending.values()) no(failure);
    pending.clear();
  };
  // Quando o Chrome nem inicia, só vem o `error`.
  const exited = new Promise((ok) => {
    chrome.once('exit', ok);
    chrome.once('error', ok);
  });
  chrome.once('error', fail);
  chrome.once('exit', (code) => fail(new Error(`o Chrome fechou (saída ${code})`)));
  chrome.stdio[3].on('error', fail);

  let rest = '';
  chrome.stdio[4].setEncoding('utf8');
  chrome.stdio[4].on('data', (chunk) => {
    const parts = (rest + chunk).split('\0');
    rest = parts.pop();
    for (const part of parts) {
      const message = JSON.parse(part);
      const call = pending.get(message.id);
      if (call) {
        pending.delete(message.id);
        if (message.error) call.no(Object.assign(new Error(message.error.message), { refused: true }));
        else call.ok(message.result);
      } else {
        for (const listener of listeners) listener(message);
      }
    }
  });

  let id = 0;
  const send = (method, params = {}, sessionId = undefined, timeout = TIMEOUT) =>
    new Promise((ok, no) => {
      if (failure) {
        no(failure);
        return;
      }
      id += 1;
      const call = id;
      const timer = setTimeout(() => {
        pending.delete(call);
        no(new Error(`sem resposta a ${method} em ${timeout / 1000} s`));
      }, timeout);
      const settle = (done) => (value) => {
        clearTimeout(timer);
        done(value);
      };
      pending.set(id, { ok: settle(ok), no: settle(no) });
      chrome.stdio[3].write(`${JSON.stringify({ id, method, params, sessionId })}\0`);
    });
  /** Espera o Chrome sair, por pouco tempo, e solta o que prenderia este programa. */
  const ended = async () => {
    let timer;
    const limit = new Promise((ok) => {
      timer = setTimeout(ok, EXIT_TIMEOUT);
    });
    await Promise.race([exited, limit]);
    clearTimeout(timer);
    chrome.unref();
    chrome.stdio[3].destroy();
    chrome.stdio[4].destroy();
  };
  return { chrome, ended, send, listen: (listener) => listeners.push(listener) };
}

/** O texto do erro que a mensagem do Chrome conta, ou nada. */
export function errorIn({ method, params }) {
  if (method === 'Runtime.exceptionThrown') {
    const { text, exception } = params.exceptionDetails;
    return `${text} ${exception?.description ?? ''}`;
  }
  if (method === 'Runtime.consoleAPICalled' && ['error', 'assert'].includes(params.type)) {
    return params.args.map((arg) => arg.value ?? arg.description ?? arg.type).join(' ');
  }
  if (method === 'Log.entryAdded' && params.entry.level === 'error') {
    return `${params.entry.text} ${params.entry.url ?? ''}`;
  }
  return null;
}

/** Abre um endereço numa aba nova. O `script` roda antes de cada página dela. */
export async function openTab(browser, url, script = '') {
  const { targetId } = await browser.send('Target.createTarget', { url: 'about:blank' });
  const { sessionId } = await browser.send('Target.attachToTarget', { targetId, flatten: true });
  const send = (method, params, timeout) => browser.send(method, params, sessionId, timeout);
  // O que a aba andou fazendo, para a espera que não termina dizer por quê.
  const past = [];
  const start = Date.now();
  browser.listen((message) => {
    if (message.sessionId !== sessionId) return;
    const { method, params } = message;
    const what = {
      'Page.frameStartedLoading': () => 'começou a carregar',
      'Page.frameNavigated': () => `foi a ${params.frame.url}`,
      'Page.domContentEventFired': () => 'leu o HTML',
      'Page.loadEventFired': () => 'carregou',
      'Page.javascriptDialogOpening': () => `abriu um diálogo: ${params.type}`,
      'Inspector.targetCrashed': () => 'caiu',
      'Runtime.exceptionThrown': () => errorIn(message),
      'Runtime.consoleAPICalled': () => `console: ${params.args.map((arg) => arg.value ?? arg.description).join(' ')}`,
      'Network.requestWillBeSent': () => `pediu ${params.request.url.slice(0, 120)}`,
      'Network.loadingFinished': () => 'um pedido terminou',
      'Network.loadingFailed': () => `um pedido falhou: ${params.errorText}`,
    }[method]?.();
    if (what) past.push(`${Date.now() - start} ms: ${what}`);
    if (past.length > 40) past.shift();
  });
  /** Quanto cada thread dos processos do Chrome gastou num segundo, e onde está parada. */
  const threads = async () => {
    if (process.platform !== 'linux') return 'só no Linux';
    const look = () => {
      const all = new Map();
      for (const pid of readdirSync('/proc').filter((name) => /^\d+$/.test(name))) {
        try {
          const line = readFileSync(`/proc/${pid}/cmdline`, 'utf8');
          if (!line.includes('--type=renderer')) continue;
          for (const tid of readdirSync(`/proc/${pid}/task`)) {
            const stat = readFileSync(`/proc/${pid}/task/${tid}/stat`, 'utf8');
            const name = stat.slice(stat.indexOf('(') + 1, stat.lastIndexOf(')'));
            const rest = stat.slice(stat.lastIndexOf(')') + 2).split(' ');
            all.set(`${pid}/${tid} ${name}`, { ticks: Number(rest[11]) + Number(rest[12]), state: rest[0], born: rest[19] });
          }
        } catch {}
      }
      return all;
    };
    const before = look();
    await sleep(1_000);
    const lines = [];
    const pids = new Set();
    for (const [key, { ticks, state, born }] of look()) {
      const spent = ticks - (before.get(key)?.ticks ?? ticks);
      const [pid, tid] = key.split(' ')[0].split('/');
      if (spent > 2 || pid === tid || key.includes('Dedicated')) {
        lines.push(`${key}: ${spent * 10} ms de processador em 1 s, estado ${state}, nascida em ${born}`);
        if (spent > 2 || key.includes('Dedicated')) pids.add(pid);
      }
    }
    const shell = (command) => {
      const { stdout, stderr } = spawnSync('sudo', ['sh', '-c', command], { encoding: 'utf8', timeout: 90_000 });
      return `${stdout ?? ''}${stderr ?? ''}`.trim();
    };
    lines.push(shell('uname -r; cat /etc/os-release | head -1; free -m | head -2; dmesg | tail -15'));
    for (const pid of pids) {
      lines.push(shell(`for t in /proc/${pid}/task/*; do echo "== $t $(cat $t/comm) $(grep State $t/status) wchan=$(cat $t/wchan) syscall=$(cat $t/syscall)"; case "$(grep State $t/status)" in *I*|*D*) cat $t/stack;; esac; done`));
      lines.push(shell(`timeout 60 gdb -p ${pid} -batch -ex 'set pagination off' -ex 'thread apply all bt 20' 2>&1 | grep -E '^(Thread|#)' | cut -c1-200 | head -260`));
    }
    return lines.join('\n    ');
  };
  let paused = null;
  browser.listen((message) => {
    if (message.sessionId === sessionId && message.method === 'Debugger.paused') paused = message.params;
  });
  /** Laço ou trava? As métricas o Chrome responde mesmo no meio de um laço da página. */
  const freeze = async () => {
    const metrics = async () => {
      const answer = await send('Performance.getMetrics', {}, 3_000).catch((error) => error.message);
      if (typeof answer === 'string') return answer;
      const kept = ['Timestamp', 'TaskDuration', 'ScriptDuration', 'V8CompileDuration', 'JSHeapUsedSize'];
      return answer.metrics.filter(({ name }) => kept.includes(name)).map(({ name, value }) => `${name}=${value}`).join(' ');
    };
    const { targetInfos = [] } = await browser.send('Target.getTargets', {}, undefined, 5_000).catch(() => ({}));
    const workers = [];
    for (const { targetId: id, type } of targetInfos) {
      if (type !== 'worker') continue;
      const ask = async () => {
        const { sessionId: at } = await browser.send('Target.attachToTarget', { targetId: id, flatten: true }, undefined, 3_000);
        const expression = "self.name + ' vivo há ' + Math.round(performance.now()) + ' ms'";
        const { result } = await browser.send('Runtime.evaluate', { expression }, at, 3_000);
        return result.value;
      };
      workers.push(await ask().catch((error) => error.message));
    }
    const out = [`workers: ${workers.join(' | ')}`, `métricas: ${await metrics()}`, `threads:\n    ${await threads()}`, `métricas: ${await metrics()}`];
    for (let round = 0; process.env.DIAG_DEBUGGER && round < 3; round += 1) {
      paused = null;
      await send('Debugger.pause', {}, 3_000).catch((error) => out.push(`pausa: ${error.message}`));
      await sleep(500);
      const frames = paused?.callFrames ?? [];
      out.push(`parada ${round}: ${frames.slice(0, 40).map(({ functionName, url, location }) => `${functionName}@${url.split('/').at(-1)}:${location.lineNumber}:${location.columnNumber}`).join(' < ') || 'não parou'}`);
      await send('Debugger.resume', {}, 3_000).catch(() => {});
      await sleep(300);
    }
    const start = Date.now();
    const limit = Number(process.env.DIAG_LIMIT ?? 60) * 1000;
    let back = `não voltou em ${limit / 1000} s`;
    while (Date.now() - start < limit) {
      if (await send('Runtime.evaluate', { expression: '1' }, 5_000).then(() => true, () => false)) {
        back = `voltou a responder ${Date.now() - start} ms depois`;
        break;
      }
    }
    return [...out, back].join('\n  ');
  };
  /** A tela, o que o navegador responde e os últimos acontecimentos. */
  const describe = async () => {
    const asked = Date.now();
    const look = `JSON.stringify({ url: location.href, estado: document.readyState, visivel: document.visibilityState,
      desde: Math.round(performance.now()), velha: !!globalThis.isOld, ui: !!globalThis.ui,
      titulo: document.querySelector('h1')?.textContent, texto: document.body?.innerText.slice(0, 600) })`;
    const page = await send('Runtime.evaluate', { expression: look }, 5_000).then(
      ({ result }) => result.value,
      (error) => error.message,
    );
    const store = `(async () => {
      const locks = await navigator.locks.query();
      const { usage, quota } = await navigator.storage.estimate();
      const name = ({ name, mode }) => name + ' ' + mode;
      return JSON.stringify({ travas: locks.held.map(name), fila: locks.pending.map(name), usage, quota });
    })()`;
    const disk = await send('Runtime.evaluate', { expression: store, awaitPromise: true }, 5_000).then(
      ({ result }) => result.value ?? result.description,
      (error) => error.message,
    );
    const { targetInfos } = await browser.send('Target.getTargets', {}, undefined, 5_000).catch(() => ({ targetInfos: [] }));
    const tabs = targetInfos.map(({ type, url }) => `${type} ${url}`);
    return [
      `agora, aos ${asked - start} ms (a resposta levou ${Date.now() - asked} ms)`,
      `página: ${page}`,
      `banco: ${disk}`,
      `abertos: ${tabs.join(', ')}`,
      await freeze(),
      ...past,
    ].join('\n  ');
  };
  await send('Page.enable');
  if (process.env.DIAG_DEBUGGER) await send('Debugger.enable');
  await send('Page.addScriptToEvaluateOnNewDocument', { source: script });
  await send('Page.navigate', { url });
  const run = async (expression) => (await send('Runtime.evaluate', { expression })).result.value;
  /** Espera a expressão valer. No meio da navegação a consulta falha: ainda não vale. */
  const until = async (what, expression) => {
    const deadline = Date.now() + TIMEOUT;
    while (Date.now() < deadline) {
      if (await run(`Boolean(${expression})`).catch(() => false)) return;
      await sleep(50);
    }
    throw new Error(`esperava ${what}\n  ${await describe()}`);
  };
  return { send, run, until, describe };
}

/** Serve o dist/, abre um Chrome com perfil novo, roda o `work` e fecha tudo. */
export async function withChrome(dist, work, answer = () => false) {
  if (!existsSync(join(dist, 'index.html'))) throw new Error(`não há index.html em ${dist}`);
  const profile = mkdtempSync(join(tmpdir(), 'grimorio-ci-'));
  const server = await serve(resolve(dist), answer);
  let browser;
  /** Mata o Chrome, reabre o perfil sem o aplicativo e confere o arquivo do banco. */
  const inspect = async (what) => {
    browser?.chrome.kill('SIGKILL');
    await browser?.ended();
    await sleep(2_000);
    browser = launch(profile);
    // Um endereço da mesma origem que não abre o aplicativo nem o banco.
    const tab = await openTab(browser, `http://127.0.0.1:${server.address().port}/cartas-1.json`);
    await sleep(1_000);
    const read = `(async () => {
      const out = [];
      const walk = async (folder, at) => {
        for await (const entry of folder.values()) {
          if (entry.kind !== 'file') { await walk(entry, at + '/' + entry.name); continue; }
          const file = await entry.getFile();
          const head = new Uint8Array(await file.slice(0, 512).arrayBuffer());
          const name = new TextDecoder().decode(head.subarray(0, Math.max(0, head.indexOf(0))));
          if (!name.includes('grimorio.db')) continue;
          const bytes = new Uint8Array(await file.slice(4096).arrayBuffer());
          let text = '';
          for (let i = 0; i < bytes.length; i += 32768) text += String.fromCharCode(...bytes.subarray(i, i + 32768));
          out.push({ at, name, data: btoa(text) });
        }
      };
      await walk(await navigator.storage.getDirectory(), '');
      return JSON.stringify(out);
    })()`;
    const { result, exceptionDetails } = await tab.send('Runtime.evaluate', { expression: read, awaitPromise: true }, 60_000);
    if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? 'leitura');
    const files = JSON.parse(result.value);
    const folder = mkdtempSync(join(tmpdir(), 'banco-'));
    mkdirSync(folder, { recursive: true });
    for (const { name, data } of files) writeFileSync(join(folder, name.split('/').at(-1)), Buffer.from(data, 'base64'));
    const seen = files.map(({ at, name, data }) => `${at} ${name} ${data.length}`).join(', ');
    const db = new DatabaseSync(join(folder, 'grimorio.db'));
    const check = db.prepare('PRAGMA integrity_check').all().map((row) => Object.values(row)[0]).join('; ');
    const keys = db.prepare('PRAGMA foreign_key_check').all().length;
    const tables = db.prepare("SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite_%'").all().map(({ name }) => name);
    const counts = [];
    for (const table of tables) {
      const { n } = db.prepare(`SELECT count(*) AS n FROM "${table}"`).get();
      if (!n) continue;
      const has = db.prepare(`PRAGMA table_info("${table}")`).all().some(({ name }) => name === 'quantity');
      const sum = has ? ` (soma ${db.prepare(`SELECT sum(quantity) AS n FROM "${table}"`).get().n})` : '';
      counts.push(`${table} ${n}${sum}`);
    }
    db.close();
    rmSync(folder, { recursive: true, force: true });
    console.log(`BANCO ${what}: integridade ${check}; chaves soltas ${keys}; ${counts.join(', ')}; arquivos: ${seen}`);
  };
  try {
    browser = launch(profile);
    const start = Date.now();
    const { product } = await browser.send('Browser.getVersion', {}, undefined, START_TIMEOUT);
    if (!(Number(product.match(/\/(\d+)\./)?.[1]) >= MIN_CHROME)) {
      console.error(`${product} não serve: precisa do Chrome ${MIN_CHROME} ou mais novo`);
      process.exitCode = 1;
      return;
    }
    console.log(`${product} abriu em ${((Date.now() - start) / 1000).toFixed(1)} s`);
    await work(browser, `http://127.0.0.1:${server.address().port}`);
    if (process.env.DIAG_READ) await inspect('sem trava');
  } catch (error) {
    await inspect('depois da falha').catch((failure) => console.log(`BANCO FALHOU ${failure.message.slice(0, 500)}`));
    throw error;
  } finally {
    // Nada do perfil interessa: matar é mais rápido que pedir para fechar.
    browser?.chrome.kill('SIGKILL');
    await browser?.ended();
    server.closeAllConnections();
    server.close();
    // Sobra de perfil temporário não é falha.
    try {
      rmSync(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
    } catch {}
  }
}
