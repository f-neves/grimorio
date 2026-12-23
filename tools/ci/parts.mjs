// Provas do pedaço do deck que não chega: ausente, com a soma errada, sem fim, parado no
// meio do caminho e só devagar; e do que confere a soma: sem o `crypto.subtle` e com o
// carregador adulterado. Por último, a página de uma montagem que já saiu do site, que não
// se recarrega por cima de uma gravação sem resposta. Cada uma num Chrome próprio, porque
// só uma aba usa o banco.
//
//   node tools/ci/parts.mjs <dist>
import { readFile, readdir } from 'node:fs/promises';
import { join } from 'node:path';
import { TIMEOUT, sleep, withChrome } from './chrome.mjs';

const dist = process.argv[2] ?? 'dist';
const PART = /^grimorio-web-split-deck-.*\.wasm$/;
const MANIFEST = '/cartas-1.json';
// Maior que o prazo sem receber nada, que é de 15 s (tools/split/src/download.js).
const PATIENCE = 40_000;
// O arquivo lento leva mais que esse prazo, sem nunca parar tanto tempo.
const PIECES = 7;
const PAUSE = 3_000;

const name = (await readdir(dist)).find((file) => PART.test(file));
if (!name) throw new Error(`não há pedaço do deck em ${dist}`);
const part = await readFile(join(dist, name));
const wrong = Buffer.from(part);
wrong[wrong.length - 1] ^= 1;

const send = (res, body) => {
  // Um ano no cache, como na publicação: repetir tem de passar por fora dele.
  const cache = 'public, max-age=31536000, immutable';
  res.writeHead(200, { 'content-type': 'application/wasm', 'cache-control': cache });
  res.end(body);
};
const stop = (res) => {
  res.writeHead(200, { 'content-type': 'application/wasm', 'content-length': part.length });
  res.write(part.subarray(0, part.length / 2));
};
const drip = async (res) => {
  res.writeHead(200, { 'content-type': 'application/wasm' });
  const size = Math.ceil(part.length / PIECES);
  for (let at = 0; at < part.length; at += size) {
    res.write(part.subarray(at, at + size));
    await sleep(PAUSE);
  }
  res.end();
};

const endless = async (res) => {
  res.writeHead(200, { 'content-type': 'application/wasm' });
  res.write(part);
  // Sempre andando: só o tamanho diz que não é o arquivo.
  while (!res.destroyed) {
    res.write('x');
    await sleep(500);
  }
};

// O que o primeiro pedido recebe. Os seguintes recebem o arquivo certo.
const CASES = [
  ['pedaço ausente', (res) => res.writeHead(404).end(), true],
  ['soma errada', (res) => send(res, wrong), true],
  ['resposta sem fim', endless, true],
  ['parado no meio', stop, true],
  ['devagar, sem parar', drip, false],
];

/** Abre um deck, ou outro endereço, numa aba nova. O `script` roda antes da página. */
async function openDeck(browser, origin, script = '', path = '/deck/qualquer') {
  const { targetId } = await browser.send('Target.createTarget', { url: 'about:blank' });
  const { sessionId } = await browser.send('Target.attachToTarget', { targetId, flatten: true });
  const send = (method, params) => browser.send(method, params, sessionId);
  await send('Page.enable');
  await send('Page.addScriptToEvaluateOnNewDocument', { source: script });
  await send('Page.navigate', { url: origin + path });
  return async (expression) => (await send('Runtime.evaluate', { expression })).result.value;
}

/** Sem como conferir a soma, o pedaço nem é pedido, e a tela diz que não abriu. */
async function proveNoDigest() {
  let parts = 0;
  let title;
  const answer = (path) => {
    if (path === `/${name}`) parts += 1;
    return false;
  };
  await withChrome(dist, async (browser, origin) => {
    const script = `Object.defineProperty(Crypto.prototype, 'subtle', { value: undefined })`;
    const run = await openDeck(browser, origin, script);
    const deadline = Date.now() + TIMEOUT;
    while (!title && Date.now() < deadline) {
      await sleep(50);
      title = await run(`document.querySelector('.state.error .state-title')?.textContent`).catch(() => null);
    }
  }, answer);
  if (!title || parts) throw new Error(`a tela diz "${title}", com ${parts} pedidos do pedaço`);
}

/** O carregador leva a soma do pedaço. Mudado, o navegador o recusa, e com ele a página. */
async function proveLoader() {
  const loader = (await readdir(dist)).find((file) => /^grimorio-web-wasm-split-.*\.js$/.test(file));
  if (!loader) throw new Error('não há carregador');
  const text = await readFile(join(dist, loader), 'utf8');
  // Um carregador que funciona, só com uma linha a mais.
  const forged = `${text}\nglobalThis.forged = true;\n`;
  let served = 0;
  let seen;
  const answer = (path, res) => {
    if (path !== `/${loader}`) return false;
    served += 1;
    res.writeHead(200, { 'content-type': 'text/javascript' }).end(forged);
    return true;
  };
  await withChrome(dist, async (browser, origin) => {
    const run = await openDeck(browser, origin);
    const deadline = Date.now() + TIMEOUT;
    while (!seen && Date.now() < deadline) {
      await sleep(50);
      // Recusado, quem fala é o requirements.js.
      seen = await run(`globalThis.forged ? 'rodou' : document.querySelector('h1')?.textContent`).catch(() => null);
    }
  }, answer);
  if (!served || seen !== 'O Grimório não abriu') throw new Error(`carregador servido ${served} vezes: ${seen}`);
}

/**
 * Saiu outra montagem, e o pedaço desta não existe mais: a tela pede para recarregar. Com
 * um nome de deck ainda por gravar, o botão espera.
 */
async function proveReload() {
  let hasMoved = false;
  const html = await readFile(join(dist, 'index.html'), 'utf8');
  const answer = (path, res) => {
    if (path === `/${name}`) {
      res.writeHead(404).end();
      return true;
    }
    if (path !== '/' || !hasMoved) return false;
    const body = html.replace(/grimorio-web-[0-9a-f]+/g, 'grimorio-web-0');
    res.writeHead(200, { 'content-type': 'text/html; charset=utf-8' }).end(body);
    return true;
  };
  // Enquanto `held` for uma lista, o que a página manda ao banco fica nela.
  const script = `{
    const { postMessage } = Worker.prototype;
    globalThis.held = null;
    Worker.prototype.postMessage = function (...args) {
      if (held) held.push(() => postMessage.apply(this, args));
      else postMessage.apply(this, args);
    };
    globalThis.type = (text) => {
      const input = document.querySelector('dialog[open] input');
      input.value = text;
      input.dispatchEvent(new Event('input', { bubbles: true }));
      input.form.requestSubmit();
    };
  }`;
  let hasRun = false;
  await withChrome(dist, async (browser, origin) => {
    const run = await openDeck(browser, origin, script, '/');
    const until = async (what, expression) => {
      const deadline = Date.now() + TIMEOUT;
      while (Date.now() < deadline) {
        if (await run(`Boolean(${expression})`).catch(() => false)) return;
        await sleep(50);
      }
      throw new Error(`esperava ${what}`);
    };
    const click = async (selector) => {
      await until(selector, `document.querySelector('${selector}')`);
      await run(`document.querySelector('${selector}').click()`);
    };
    const button = `[...document.querySelectorAll('.content button')]
      .find((button) => button.textContent.trim() === 'Recarregar')`;

    await click('.fab');
    await until('a janela do nome', `document.querySelector('dialog[open] input')`);
    await run(`type('Antes')`);
    await until('o deck criado', `location.pathname.startsWith('/deck/') && document.querySelector('.state.error')`);
    await run('history.back()');
    await click('.deck-menu');
    const rename = `[...document.querySelectorAll('dialog[open] .action')]
      .find((action) => action.textContent.includes('Renomear'))`;
    await until('o menu do deck', rename);
    hasMoved = true;
    await run(`${rename}.click()`);
    await until('a janela de renomear', `document.querySelector('dialog[open] input')`);
    await run(`held = []; type('Depois')`);
    await until('a gravação pedida', `held.length && !document.querySelector('dialog[open]')`);
    await click('.deck-link');
    await until('"Recarregar" à espera da gravação', `${button}?.disabled`);
    await run('held.splice(0).forEach((send) => send()); held = null;');
    await until('"Recarregar" depois da gravação', `${button} && !${button}.disabled`);
    hasRun = true;
  }, answer);
  if (!hasRun) throw new Error('não rodou');
}

async function prove(first, isRefused) {
  let parts = 0;
  let manifests = 0;
  const answer = (path, res) => {
    if (path === MANIFEST) manifests += 1;
    if (path !== `/${name}`) return false;
    parts += 1;
    if (parts === 1) first(res);
    else send(res, part);
    return true;
  };
  const expect = (what, wanted, found) => {
    if (wanted !== found) throw new Error(`${what}: esperava ${wanted}, veio ${found}`);
  };
  let hasRun = false;
  const work = async (browser, origin) => {
    const run = await openDeck(browser, origin);
    // `aberto` é a tela do deck, que vem no pedaço, mesmo que o deck não exista.
    const state = `document.querySelector('.deck-layout') ? 'aberto'
      : document.querySelector('.state.error') ? 'erro' : 'carregando'`;
    const shows = async (wanted, time) => {
      const deadline = Date.now() + time;
      let seen;
      while (Date.now() < deadline) {
        seen = await run(state).catch(() => seen);
        if (seen === wanted) return;
        // Qualquer uma das duas é o fim: a outra não vem depois.
        if (seen === (wanted === 'erro' ? 'aberto' : 'erro')) break;
        await sleep(50);
      }
      throw new Error(`esperava "${wanted}", a tela está em "${seen}"`);
    };
    if (isRefused) {
      await shows('erro', PATIENCE);
      expect('índice começado sem a busca', 0, manifests);
      const retry = `[...document.querySelectorAll('.state.error button')]
        .find((button) => button.textContent === 'Tentar de novo').click()`;
      await run(retry);
      // O clique troca o erro por "Carregando…" na hora seguinte.
      await sleep(100);
    }
    await shows('aberto', isRefused ? TIMEOUT : PATIENCE);
    await sleep(2_000);
    expect('pedidos do pedaço', isRefused ? 2 : 1, parts);
    expect('índices começados', 1, manifests);
    hasRun = true;
  };
  await withChrome(dist, work, answer);
  // O Chrome velho demais sai sem rodar nada.
  if (!hasRun) throw new Error('não rodou');
}

const proofs = [
  ...CASES.map(([title, first, isRefused]) => [title, () => prove(first, isRefused)]),
  ['sem crypto.subtle', proveNoDigest],
  ['carregador adulterado', proveLoader],
  ['recarregar espera a gravação', proveReload],
];
const results = await Promise.allSettled(proofs.map(([, run]) => run()));
for (const [index, { reason }] of results.entries()) {
  console.log(`${reason ? 'FALHOU' : 'passou'} ${proofs[index][0]}`);
  if (reason) {
    console.log(`  ${reason.message}`);
    process.exitCode = 1;
  }
}
