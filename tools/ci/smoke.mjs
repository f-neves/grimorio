// Teste de fumaça do site no Chrome sem janela: cada endereço abre com o
// título certo, recarrega, e nada sai como erro no console.
//
//   node tools/ci/smoke.mjs <dist>
//
// Só Node 22 ou mais novo e um Chrome (`CHROME` diz outro caminho). O dist/ é
// servido como a publicação promete (CONTRACTS.md): na raiz, e endereço que não
// é arquivo recebe o index.html.
import { spawn } from 'node:child_process';
import { existsSync, mkdtempSync, rmSync } from 'node:fs';
import { readFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { extname, join, resolve, sep } from 'node:path';

// Endereço e o `h1` que ele mostra. Tela nova com rota funda entra aqui.
const PAGES = [
  ['/', 'Grimório'],
  ['/nao/existe', 'Página não encontrada'],
];
const TIMEOUT = 20_000;
// Erro que chega logo depois de a tela aparecer ainda conta.
const SETTLE = 500;

const TYPES = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.wasm': 'application/wasm',
  '.json': 'application/json',
  '.svg': 'image/svg+xml',
};

const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));

async function serve(dist) {
  const server = createServer(async (req, res) => {
    const path = decodeURIComponent(new URL(req.url, 'http://x').pathname);
    let file = join(dist, path);
    let body = file.startsWith(dist + sep) ? await readFile(file).catch(() => null) : null;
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
function launch(profile) {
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
  const fail = (error) => {
    for (const { no } of pending.values()) no(error);
    pending.clear();
  };
  const exited = new Promise((ok) => chrome.once('exit', ok));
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
        if (message.error) call.no(new Error(message.error.message));
        else call.ok(message.result);
      } else {
        for (const listener of listeners) listener(message);
      }
    }
  });

  let id = 0;
  const send = (method, params = {}, sessionId = undefined) =>
    new Promise((ok, no) => {
      id += 1;
      pending.set(id, { ok, no });
      chrome.stdio[3].write(`${JSON.stringify({ id, method, params, sessionId })}\0`);
    });
  return { chrome, exited, send, listen: (listener) => listeners.push(listener) };
}

/** O texto do erro que a mensagem do Chrome conta, ou nada. */
function errorIn({ method, params }) {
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

async function visit(browser, origin, [path, title]) {
  const { targetId } = await browser.send('Target.createTarget', { url: 'about:blank' });
  const { sessionId } = await browser.send('Target.attachToTarget', { targetId, flatten: true });
  const send = (method, params) => browser.send(method, params, sessionId);
  const errors = [];
  browser.listen((message) => {
    const error = message.sessionId === sessionId ? errorIn(message) : null;
    if (error) errors.push(error);
  });
  await send('Page.enable');
  await send('Runtime.enable');
  await send('Log.enable');

  // A marca some com o documento: sem ela, a tela é de uma carga nova.
  const state = `JSON.stringify([window.smokeSeen === true, location.pathname, document.querySelector('h1')?.textContent ?? null])`;
  const expected = JSON.stringify([false, path, title]);
  const shows = async (step) => {
    const deadline = Date.now() + TIMEOUT;
    let seen = null;
    while (Date.now() < deadline) {
      // No meio da navegação a consulta falha: ainda não chegou.
      const answer = await send('Runtime.evaluate', { expression: state }).catch(() => null);
      seen = answer?.result?.value ?? seen;
      if (seen === expected) {
        await sleep(SETTLE);
        return;
      }
      if (browser.chrome.exitCode !== null) break;
      await sleep(50);
    }
    errors.push(`${step}: esperava ${expected}, a página mostra ${seen}`);
  };

  const { errorText } = await send('Page.navigate', { url: origin + path });
  if (errorText) errors.push(errorText);
  await shows('ao abrir');
  await send('Runtime.evaluate', { expression: 'window.smokeSeen = true' });
  await send('Page.reload');
  await shows('ao recarregar');
  return errors;
}

const dist = resolve(process.argv[2] ?? 'dist');
if (!existsSync(join(dist, 'index.html'))) throw new Error(`não há index.html em ${dist}`);
const profile = mkdtempSync(join(tmpdir(), 'smoke-'));
const server = await serve(dist);
const browser = launch(profile);
try {
  const origin = `http://127.0.0.1:${server.address().port}`;
  const results = await Promise.all(PAGES.map((page) => visit(browser, origin, page)));
  for (const [index, errors] of results.entries()) {
    console.log(`${errors.length ? 'FALHOU' : 'passou'} ${PAGES[index][0]}`);
    for (const error of errors) console.log(`  ${error}`);
    if (errors.length) process.exitCode = 1;
  }
} finally {
  // Nada do perfil interessa: matar é mais rápido que pedir para fechar.
  browser.chrome.kill('SIGKILL');
  await browser.exited;
  server.closeAllConnections();
  server.close();
  // Sobra de perfil temporário não é falha.
  try {
    rmSync(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
  } catch {}
}
