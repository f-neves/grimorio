// O que as provas do site no Chrome têm em comum: servir o dist/ e falar com um
// Chrome sem janela. Só Node e um Chrome (`CHROME` diz outro caminho).
import { spawn } from 'node:child_process';
import { existsSync, mkdtempSync, rmSync } from 'node:fs';
import { readFile } from 'node:fs/promises';
import { createServer } from 'node:http';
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

const CARD_IMAGE = Buffer.from('<svg xmlns="http://www.w3.org/2000/svg" width="488" height="680"><rect width="488" height="680" fill="#357"/></svg>').toString('base64');

export const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));

/**
 * O dist/ servido como a publicação promete (CONTRACTS.md): na raiz, com o index.html
 * para endereço de tela e 404 para arquivo ausente. O `answer` vê cada pedido antes e
 * devolve true se já cuidou dele. Toda resposta leva os cabeçalhos de segurança da
 * publicação: o que eles barram aparece como erro no console.
 */
async function serve(dist, answer) {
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
      // Só existe o site servido aqui: pedido para fora falha sempre igual, com ou sem internet.
      '--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1',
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
    failure ??= Object.assign(error, { isGone: true });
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

/** O erro que a expressão perguntada à página lançou, ou nada. */
function thrown({ exceptionDetails }) {
  if (!exceptionDetails) return null;
  const { text, exception } = exceptionDetails;
  return exception?.description ?? `${text} ${exception?.value ?? ''}`.trim();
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
  /** A tela, o que o navegador responde e os últimos acontecimentos. */
  const describe = async () => {
    const asked = Date.now();
    const look = `JSON.stringify({ url: location.href, estado: document.readyState, visivel: document.visibilityState,
      desde: Math.round(performance.now()), velha: !!globalThis.isOld, ui: !!globalThis.ui,
      titulo: document.querySelector('h1')?.textContent, texto: document.body?.innerText.slice(0, 600) })`;
    const seen = (answer) => thrown(answer) ?? answer.result.value;
    const page = await send('Runtime.evaluate', { expression: look }, 5_000).then(seen, (error) => error.message);
    const store = `(async () => {
      const locks = await navigator.locks.query();
      const { usage, quota } = await navigator.storage.estimate();
      const name = ({ name, mode }) => name + ' ' + mode;
      return JSON.stringify({ travas: locks.held.map(name), fila: locks.pending.map(name), usage, quota });
    })()`;
    const ask = { expression: store, awaitPromise: true };
    const disk = await send('Runtime.evaluate', ask, 5_000).then(seen, (error) => error.message);
    const { targetInfos } = await browser.send('Target.getTargets', {}, undefined, 5_000).catch(() => ({ targetInfos: [] }));
    const tabs = targetInfos.map(({ type, url }) => `${type} ${url}`);
    return [
      `agora, aos ${asked - start} ms (a resposta levou ${Date.now() - asked} ms)`,
      `página: ${page}`,
      `banco: ${disk}`,
      `abertos: ${tabs.join(', ')}`,
      ...past,
    ].join('\n  ');
  };
  await send('Page.enable');
  await send('Page.addScriptToEvaluateOnNewDocument', { source: script });
  await send('Page.navigate', { url });
  const run = async (expression) => (await send('Runtime.evaluate', { expression })).result.value;
  /**
   * Espera a expressão valer e diz em quantos ms valeu. No meio da navegação a consulta falha:
   * ainda não vale. Com o Chrome fechado, desiste na hora.
   */
  const until = async (what, expression, most = TIMEOUT) => {
    const start = Date.now();
    let why = 'nada se perguntou';
    let isGone = false;
    while (!isGone && Date.now() - start < most) {
      try {
        const answer = await send('Runtime.evaluate', { expression: `Boolean(${expression})` });
        if (answer.result.value === true) return Date.now() - start;
        const error = thrown(answer);
        why = error ? `a página respondeu com um erro: ${error}` : 'a página respondeu, e não era a esperada';
      } catch (error) {
        isGone = Boolean(error.isGone);
        why = `o Chrome ${error.refused ? 'recusou a pergunta' : 'não respondeu'}: ${error.message}`;
      }
      if (!isGone) await sleep(50);
    }
    throw new Error(`esperava ${what}: ${why}\n  ${await describe()}`);
  };
  /**
   * Responde às imagens das cartas com uma fixa, daqui para a frente. Só a elas: outro pedido
   * para fora continua falhando, e aparece no console.
   */
  const drawCards = async () => {
    browser.listen(({ sessionId: from, method, params }) => {
      if (from !== sessionId || method !== 'Fetch.requestPaused') return;
      const reply = { requestId: params.requestId, responseCode: 200, body: CARD_IMAGE, responseHeaders: [{ name: 'content-type', value: 'image/svg+xml' }] };
      // A página pode ter saído antes da resposta.
      send('Fetch.fulfillRequest', reply).catch(() => {});
    });
    await send('Fetch.enable', { patterns: [{ urlPattern: 'https://cards.scryfall.io/*' }] });
  };
  /** Fecha a aba, e só volta quando ela saiu: cada uma aberta custa uns 200 MB. */
  const close = async () => {
    await browser.send('Target.closeTarget', { targetId });
    const isOpen = async () => (await browser.send('Target.getTargets')).targetInfos.some((one) => one.targetId === targetId);
    for (const deadline = Date.now() + 5_000; await isOpen(); await sleep(20)) {
      if (Date.now() > deadline) throw new Error('uma aba do caso não fechou');
    }
  };
  return { send, run, until, drawCards, close };
}

/** Roda um caso e fecha as abas que ele abriu, também quando falha. O `keep` guarda cada uma. */
export async function closingTabs(work) {
  const tabs = [];
  const keep = (tab) => {
    tabs.push(tab);
    return tab;
  };
  let failure;
  const result = await work(keep, tabs).catch((error) => {
    failure = error;
  });
  for (const tab of tabs) {
    // O erro do caso é o que se quer ler.
    await tab.close().catch((error) => {
      failure ??= error;
    });
  }
  if (failure) throw failure;
  return result;
}

/** Serve o dist/, abre um Chrome com perfil novo, roda o `work` e fecha tudo. */
export async function withChrome(dist, work, answer = () => false) {
  if (!existsSync(join(dist, 'index.html'))) throw new Error(`não há index.html em ${dist}`);
  const profile = mkdtempSync(join(tmpdir(), 'grimorio-ci-'));
  const server = await serve(resolve(dist), answer);
  let browser;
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
