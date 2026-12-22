// Teste de fumaça do site no Chrome sem janela: cada endereço abre com o
// título certo, recarrega, e nada sai como erro no console.
//
//   node tools/ci/smoke.mjs <dist>
//
// Só Node 22 ou mais novo e um Chrome (`CHROME` diz outro caminho). O dist/ é
// servido como a publicação promete (CONTRACTS.md): na raiz, com o index.html para
// endereço de tela e 404 para arquivo ausente.
import { spawn } from 'node:child_process';
import { existsSync, mkdtempSync, rmSync } from 'node:fs';
import { readFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { extname, join, resolve, sep } from 'node:path';

// Endereço e o `h1` que ele mostra. Tela nova entra aqui. Endereço desconhecido
// tem dois casos: o de um trecho passa pela rota das telas em construção.
const PAGES = [
  ['/', 'Decks'],
  ['/deck/qualquer', 'Deck'],
  ['/colecao', 'Coleção'],
  ['/menus', 'Menus'],
  ['/identificar', 'Identificar carta'],
  ['/portfolio', 'Portfólio'],
  ['/estatisticas', 'Estatísticas'],
  ['/watchlist', 'Watchlist'],
  ['/tradelist', 'Tradelist'],
  ['/sets', 'Completar sets'],
  ['/sem-edicao', 'Cartas sem edição'],
  ['/uso', 'Uso nos decks'],
  ['/importar', 'Importar lista'],
  ['/configuracoes', 'Configurações'],
  ['/sobre', 'Sobre'],
  ['/conta', 'Minha conta'],
  ['/desconhecido', 'Página não encontrada'],
  ['/nao/existe', 'Página não encontrada'],
];
// Telas com a barra de abas: a casca do Android procura nelas a aba Decks por este
// atributo, para o Voltar.
const WITH_TABS = ['/colecao', '/menus'];
// Abas ao mesmo tempo. Quase todo o tempo é a espera, e ela corre junto. 17 é o
// maior número medido no CI, que tem quatro núcleos.
const TABS = 17;
// Prazo de cada tela e de cada pedido ao Chrome. Página presa num laço não
// responde a pedido nenhum.
const TIMEOUT = 20_000;
// Numa máquina do CI recém-ligada, o Chrome já levou 27 s para responder.
const START_TIMEOUT = 60_000;
// Prazo para o Chrome sair no fim.
const EXIT_TIMEOUT = 3_000;
// Erro que chega logo depois de a tela aparecer ainda conta.
const SETTLE = 2_000;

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

/** Abre e recarrega um endereço. Devolve os erros. */
async function visit(browser, origin, page) {
  const errors = [];
  await check(browser, origin, page, errors).catch((error) => errors.push(error.message));
  return errors;
}

async function check(browser, origin, [path, title], errors) {
  const { targetId } = await browser.send('Target.createTarget', { url: 'about:blank' });
  const { sessionId } = await browser.send('Target.attachToTarget', { targetId, flatten: true });
  const send = (method, params) => browser.send(method, params, sessionId);
  browser.listen((message) => {
    const error = message.sessionId === sessionId ? errorIn(message) : null;
    if (error) errors.push(error);
  });
  await send('Page.enable');
  await send('Runtime.enable');
  await send('Log.enable');

  // A marca some com o documento: sem ela, a tela é de uma carga nova.
  const state = `(() => {
    const h1 = document.querySelector('h1');
    const visible = h1?.checkVisibility({ opacityProperty: true, visibilityProperty: true });
    return [
      window.smokeSeen ? 'documento antigo' : 'documento novo',
      location.pathname,
      h1 ? h1.textContent + (visible ? '' : ' (escondido)') : 'sem h1',
    ].join(' | ');
  })()`;
  const expected = ['documento novo', path, title].join(' | ');
  const read = async () => (await send('Runtime.evaluate', { expression: state })).result.value;
  const shows = async (step) => {
    const deadline = Date.now() + TIMEOUT;
    let seen = null;
    while (Date.now() < deadline) {
      // No meio da navegação a consulta falha: ainda não chegou.
      seen = await read().catch((error) => {
        if (error.refused) return seen;
        throw new Error(`${step}: ${error.message}`);
      });
      if (seen === expected) {
        await sleep(SETTLE);
        // A tela ainda está lá e a página ainda responde.
        seen = await read().catch((error) => {
          throw new Error(`${step}: ${error.message}`);
        });
        if (seen === expected) return;
        break;
      }
      await sleep(50);
    }
    throw new Error(`${step}: esperava "${expected}", a página mostra "${seen}"`);
  };

  const { errorText } = await send('Page.navigate', { url: origin + path });
  if (errorText) throw new Error(errorText);
  await shows('ao abrir');
  if (WITH_TABS.includes(path)) {
    const expression = `document.querySelectorAll('.tabs a[data-home-tab][href="/"]').length`;
    const { value } = (await send('Runtime.evaluate', { expression })).result;
    if (value !== 1) throw new Error(`esperava uma aba com data-home-tab, há ${value}`);
  }
  await send('Runtime.evaluate', { expression: 'window.smokeSeen = true' });
  await send('Page.reload');
  await shows('ao recarregar');
  await browser.send('Target.closeTarget', { targetId });
}

const dist = resolve(process.argv[2] ?? 'dist');
if (!existsSync(join(dist, 'index.html'))) throw new Error(`não há index.html em ${dist}`);
const profile = mkdtempSync(join(tmpdir(), 'smoke-'));
const server = await serve(dist);
let browser;
try {
  browser = launch(profile);
  await browser.send('Browser.getVersion', {}, undefined, START_TIMEOUT);
  const origin = `http://127.0.0.1:${server.address().port}`;
  const results = [];
  const queue = [...PAGES.entries()];
  const work = async () => {
    for (let next = queue.shift(); next; next = queue.shift()) {
      results[next[0]] = await visit(browser, origin, next[1]);
    }
  };
  await Promise.all(Array.from({ length: TABS }, work));
  for (const [index, errors] of results.entries()) {
    console.log(`${errors.length ? 'FALHOU' : 'passou'} ${PAGES[index][0]}`);
    for (const error of errors) console.log(`  ${error}`);
    if (errors.length) process.exitCode = 1;
  }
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
