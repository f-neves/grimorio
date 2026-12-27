// Provas dos pedaços do programa: o do deck, o de "Trazer meus dados", o da coleção, o de mudar
// os locais dela, o da carta ampliada e os comuns, com o que mais de um usa.
// Cada comum é pedido junto com o primeiro que precisa dele, e uma vez só. Depois, os que não
// chegam: ausentes, com a soma errada, sem fim, parados no meio do caminho e só devagar; e o
// que confere a soma: sem o `crypto.subtle` e com o carregador adulterado. Por último, a página de uma montagem que já saiu do site, que não
// se recarrega por cima de uma gravação sem resposta. Cada uma num Chrome próprio, porque
// só uma aba usa o banco.
//
//   node tools/ci/parts.mjs <dist> [pedaço do nome]
import { readFile, readdir } from 'node:fs/promises';
import { join } from 'node:path';
import { TIMEOUT, openTab, sleep, withChrome } from './chrome.mjs';

const dist = process.argv[2] ?? 'dist';
// Não existe, e a tela do deck abre do mesmo jeito.
const DECK = '/deck/qualquer';
const MANIFEST = '/cartas-1.json';
// Maior que o prazo sem receber nada, que é de 15 s (tools/split/src/download.js).
const PATIENCE = 40_000;
// O arquivo lento leva mais que esse prazo, sem nunca parar tanto tempo.
const PIECES = 7;
const PAUSE = 3_000;

const files = await readdir(dist);
async function find(kind) {
  const [name, ...more] = files.filter((file) => file.startsWith(`grimorio-web-${kind}-`) && file.endsWith('.wasm'));
  if (!name || more.length) throw new Error(`esperava um arquivo ${kind} em ${dist}`);
  return { path: `/${name}`, bytes: await readFile(join(dist, name)) };
}
const deck = await find('split-deck');
const data = await find('split-data');
const collection = await find('split-collection');
const edit = await find('split-edit');
const viewer = await find('split-viewer');
const loader = files.find((file) => /^grimorio-web-wasm-split-.*\.js$/.test(file));
if (!loader) throw new Error('não há carregador');
/** Os comuns, com os pedaços que os usam: o carregador diz, num comentário antes de cada um. */
async function findCommons() {
  const text = await readFile(join(dist, loader), 'utf8');
  const found = text.matchAll(/\/\* ([\w, ]+) \*\/\s*const __chunk_\d+ = makeLoad\([^;]*?"\.\/(grimorio-web-chunk-[^"]+\.wasm)"/g);
  const commons = [];
  for (const [, users, file] of found) {
    commons.push({ path: `/${file}`, bytes: await readFile(join(dist, file)), users: users.split(', ') });
  }
  const served = files.filter((file) => file.startsWith('grimorio-web-chunk-') && file.endsWith('.wasm'));
  if (!commons.length || commons.length !== served.length) {
    throw new Error(`${served.length} comuns em ${dist}, e o carregador cita ${commons.length}`);
  }
  return commons;
}
const commons = await findCommons();
const commonsOf = (part) => commons.filter(({ users }) => users.includes(part));
const label = ({ users }) => `o comum de ${users.join(' e ')}`;
const { path: name, bytes: part } = deck;
const spoil = (bytes) => {
  const wrong = Buffer.from(bytes);
  wrong[wrong.length - 1] ^= 1;
  return wrong;
};
const wrong = spoil(part);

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

// Enquanto `held` for uma lista, o que a página manda ao banco fica nela.
const HOLD = `{
  const { postMessage } = Worker.prototype;
  globalThis.held = null;
  Worker.prototype.postMessage = function (...args) {
    if (held) held.push(() => postMessage.apply(this, args));
    else postMessage.apply(this, args);
  };
}`;
const RELEASE = 'held.splice(0).forEach((send) => send()); held = null;';

/** Sem como conferir a soma, o pedaço nem é pedido, e a tela diz que não abriu. */
async function proveNoDigest() {
  let parts = 0;
  let title;
  const answer = (path) => {
    if (path === name) parts += 1;
    return false;
  };
  await withChrome(dist, async (browser, origin) => {
    const script = `Object.defineProperty(Crypto.prototype, 'subtle', { value: undefined })`;
    const { run } = await openTab(browser, origin + DECK, script);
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
    const { run } = await openTab(browser, origin + DECK);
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
  let checks = 0;
  const html = await readFile(join(dist, 'index.html'), 'utf8');
  const answer = (path, res) => {
    if (path === name) {
      res.writeHead(404).end();
      return true;
    }
    if (path !== '/') return false;
    checks += 1;
    if (!hasMoved) return false;
    const body = html.replace(/grimorio-web-[0-9a-f]+/g, 'grimorio-web-0');
    res.writeHead(200, { 'content-type': 'text/html; charset=utf-8' }).end(body);
    return true;
  };
  const script = `${HOLD} {
    globalThis.type = (text) => {
      const input = document.querySelector('dialog[open] input');
      input.value = text;
      input.dispatchEvent(new Event('input', { bubbles: true }));
      input.form.requestSubmit();
    };
  }`;
  let hasRun = false;
  await withChrome(dist, async (browser, origin) => {
    const { run, until } = await openTab(browser, `${origin}/`, script);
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
    const before = checks;
    await run('history.back()');
    // A lista pede o deck de novo, e confere o `index.html`. Se ele trocasse no meio, o toque no deck
    // cairia num pedido que já leu o antigo.
    for (const deadline = Date.now() + TIMEOUT; checks === before; ) {
      if (Date.now() > deadline) throw new Error('a lista não pediu o deck de novo');
      await sleep(50);
    }
    await sleep(500);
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
    await run(RELEASE);
    await until('"Recarregar" depois da gravação', `${button} && !${button}.disabled`);
    hasRun = true;
  }, answer);
  if (!hasRun) throw new Error('não rodou');
}

async function prove(first, isRefused, { path: name, bytes: part } = deck) {
  let parts = 0;
  let manifests = 0;
  const answer = (path, res) => {
    if (path === MANIFEST) manifests += 1;
    if (path !== name) return false;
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
    const { run } = await openTab(browser, origin + DECK);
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
    // O índice só começa depois do banco, que numa máquina carregada demora.
    for (const deadline = Date.now() + TIMEOUT; !manifests && Date.now() < deadline; ) await sleep(50);
    await sleep(2_000);
    expect('pedidos do pedaço', isRefused ? 2 : 1, parts);
    expect('índices começados', 1, manifests);
    hasRun = true;
  };
  await withChrome(dist, work, answer);
  // O Chrome velho demais sai sem rodar nada.
  if (!hasRun) throw new Error('não rodou');
}

/** Cria um deck pela lista e espera a tela dele. */
async function createDeck({ run, until }) {
  await until('o +', `document.querySelector('.fab')`);
  await run(`document.querySelector('.fab').click()`);
  const field = `document.querySelector('dialog[open] input')`;
  await until('a janela do nome', field);
  await run(`{
    const input = ${field};
    input.value = 'Prova';
    input.dispatchEvent(new Event('input', { bubbles: true }));
    input.form.requestSubmit();
  }`);
  await until('a tela do deck', `document.querySelector('[aria-label="Menu do deck"]')`);
}

const inWindow = (label) => `[...document.querySelectorAll('dialog[open] button')]
  .find((button) => button.textContent.trim() === '${label}')`;

async function pick({ run, until }, action) {
  await run(`document.querySelector('[aria-label="Menu do deck"]').click()`);
  await until('o menu', inWindow(action));
  await run(`${inWindow(action)}.click()`);
}
const openList = (tab) => pick(tab, 'Importar lista');

/** Quantas vezes cada pedaço é pedido. O `first` responde aos `times` primeiros pedidos do `faulty`. */
function counter(first, faulty = data, times = 1) {
  const parts = { deck, data, collection, edit, viewer };
  const asked = new Map([...Object.values(parts), ...commons].map(({ path }) => [path, 0]));
  const answer = (path, res) => {
    if (!asked.has(path)) return false;
    asked.set(path, asked.get(path) + 1);
    if (path !== faulty.path || asked.get(path) > times) return false;
    return first(res) !== false;
  };
  /** Os pedidos de cada pedaço. Cada comum vem uma vez, se algum dos pedidos o usa. */
  const expect = (wanted) => {
    for (const [name, { path }] of Object.entries(parts)) {
      const count = wanted[name] ?? 0;
      if (asked.get(path) !== count) throw new Error(`pedidos de ${name}: esperava ${count}, veio ${asked.get(path)}`);
    }
    for (const common of commons) {
      const count = common.users.some((name) => wanted[name]) ? 1 : 0;
      const found = asked.get(common.path);
      if (found !== count) throw new Error(`pedidos de ${label(common)}: esperava ${count}, veio ${found}`);
    }
  };
  return { answer, expect, count: ({ path }) => asked.get(path) };
}

/** O pedaço de "Trazer meus dados" não chega: o deck segue aberto, e a janela tenta de novo. */
async function proveList(first) {
  let hasRun = false;
  const { answer, expect } = counter(first);
  await withChrome(dist, async (browser, origin) => {
    const tab = await openTab(browser, `${origin}/`);
    const { run, until } = tab;
    await createDeck(tab);
    // Uma recarga apagaria a marca.
    await run(`globalThis.isSame = true; document.querySelector('.deck-layout').isSame = true;`);
    await sleep(1_000);
    expect({ deck: 1 });
    await openList(tab);
    await until('o erro na janela', `document.querySelector('dialog[open] .state.error')`);
    await until('"Tentar de novo"', inWindow('Tentar de novo'));
    const stays = `globalThis.isSame && document.querySelector('.deck-layout').isSame`;
    await until('o deck ainda aberto', stays);
    await run(`${inWindow('Tentar de novo')}.click()`);
    await until('o campo da lista, com o foco', `document.activeElement.matches('dialog[open] textarea')`);
    await until('o deck ainda aberto', stays);
    expect({ deck: 1, data: 2 });
    // Fechada, o foco volta à página, e reaberta não há o que baixar.
    await run(`${inWindow('Cancelar')}.click()`);
    await until('a janela fechada', `!document.querySelector('dialog[open]')`);
    await openList(tab);
    await until('o campo de novo', `document.activeElement.matches('dialog[open] textarea')`);
    expect({ deck: 1, data: 2 });
    hasRun = true;
  }, answer);
  if (!hasRun) throw new Error('não rodou');
}

/**
 * Com o site já em outra montagem, a janela manda recarregar, e o deck segue aberto. Com uma
 * mudança do deck por gravar, o botão espera.
 */
async function proveOldList() {
  let hasRun = false;
  let hasMoved = false;
  const html = await readFile(join(dist, 'index.html'), 'utf8');
  const { answer: count, expect } = counter((res) => res.writeHead(404).end());
  const answer = (path, res) => {
    if (path !== '/' || !hasMoved) return count(path, res);
    const body = html.replace(/grimorio-web-[0-9a-f]+/g, 'grimorio-web-0');
    res.writeHead(200, { 'content-type': 'text/html; charset=utf-8' }).end(body);
    return true;
  };
  await withChrome(dist, async (browser, origin) => {
    const tab = await openTab(browser, `${origin}/`, HOLD);
    await createDeck(tab);
    hasMoved = true;
    await tab.run('held = []');
    await pick(tab, 'Marcar como virtual');
    await tab.until('a gravação pedida', `held.length && !document.querySelector('dialog[open]')`);
    await openList(tab);
    await tab.until('"Recarregar" à espera da gravação', `${inWindow('Recarregar')}?.disabled`);
    await tab.run(RELEASE);
    await tab.until('"Recarregar" depois da gravação', `${inWindow('Recarregar')}?.disabled === false`);
    await tab.until('o deck ainda aberto', `document.querySelector('.deck-layout')`);
    expect({ deck: 1, data: 1 });
    hasRun = true;
  }, answer);
  if (!hasRun) throw new Error('não rodou');
}

/** O pedaço da coleção não chega: a tela diz e tenta de novo. O deck, depois, só baixa o dele. */
async function proveCollection(first) {
  let hasRun = false;
  const { answer, expect } = counter(first, collection);
  await withChrome(dist, async (browser, origin) => {
    const tab = await openTab(browser, `${origin}/colecao`);
    const { run, until } = tab;
    await until('o erro na tela', `document.querySelector('.state.error')`);
    await run(`[...document.querySelectorAll('.state.error button')]
      .find((button) => button.textContent === 'Tentar de novo').click()`);
    await until('a coleção vazia', `document.querySelector('.state-title')?.textContent === 'Sua coleção está vazia'`);
    expect({ collection: 2 });
    await run(`document.querySelector('.tab[data-home-tab], .sidebar-link[data-home-tab]').click()`);
    await createDeck(tab);
    expect({ collection: 2, deck: 1 });
    hasRun = true;
  }, answer);
  if (!hasRun) throw new Error('não rodou');
}

/** Na página: fala com o banco por fora dela, e anota o que ela manda mudar nos locais. */
const PLACES = `{
  const { postMessage } = Worker.prototype;
  const replies = new Map();
  let bank;
  let hear;
  let next = 3_000_000_000;
  globalThis.wrote = [];
  const { set } = Object.getOwnPropertyDescriptor(Worker.prototype, 'onmessage');
  Object.defineProperty(Worker.prototype, 'onmessage', {
    set(handler) {
      hear = handler;
      set.call(this, (event) => {
        const [id, text] = Array.isArray(event.data) ? event.data : [];
        if (replies.has(id)) replies.get(id)(text);
        else if (globalThis.held) globalThis.held.push(() => handler(event));
        else handler(event);
      });
    },
  });
  Worker.prototype.postMessage = function (...args) {
    const call = Array.isArray(args[0]) ? args[0][1] : undefined;
    if (typeof call === 'string') bank = this;
    if (/"(create|rename|reorder|delete)_location/.test(call)) wrote.push(call);
    return postMessage.apply(this, args);
  };
  // O banco muda, e a página lê de novo.
  globalThis.place = async (call, area = 'Collection') => {
    const reply = await new Promise((ok) => {
      next += 1;
      replies.set(next, (text) => ok(JSON.parse(text)));
      postMessage.call(bank, [next, JSON.stringify({ [area]: call })]);
    });
    for (const Status of ['Opening', 'Ready']) hear({ data: JSON.stringify({ Status }) });
    return reply.Ok?.id ?? reply.Ok;
  };
  globalThis.windows = () => document.querySelectorAll('dialog[open]').length;
  globalThis.tile = (name) => [...document.querySelectorAll('.deck-tile')].find((one) => one.querySelector('.deck-name').textContent === name);
  globalThis.menu = (name) => tile(name)?.querySelector('button');
  // Como o dedo: o foco vai para o botão.
  globalThis.tap = (one) => { one.focus(); one.click(); };
  globalThis.save = (text) => {
    const input = document.querySelector('dialog[open] input');
    input.value = text;
    input.dispatchEvent(new Event('input', { bubbles: true }));
    input.form.requestSubmit();
  };
}`;

/** A tela dos locais, com um: "Caixa A". */
async function openPlaces(browser, origin) {
  const tab = await openTab(browser, `${origin}/colecao`, PLACES);
  await tab.until('o +', `document.querySelector('.fab')`);
  await tab.run(`place({ create_location: { name: 'Caixa A' } }).then((id) => { globalThis.box = id; }); 0`);
  await tab.until('o local', `globalThis.box && menu('Caixa A')`);
  return tab;
}

/** O pedaço de mudar não chega: a coleção segue em uso, nada vai ao banco, e o foco volta. */
async function proveEdit(first) {
  let hasRun = false;
  const { answer, expect } = counter(first, edit, 2);
  await withChrome(dist, async (browser, origin) => {
    const { run, until } = await openPlaces(browser, origin);
    const check = async (what, expression) => {
      if (!(await run(`Boolean(${expression})`))) throw new Error(what);
    };
    expect({ collection: 1 });
    // Dois toques, e um em outro botão: vale o primeiro.
    await run(`tap(menu('Caixa A')); menu('Caixa A').click(); document.querySelector('.fab').click()`);
    await until('o erro na janela', `document.querySelector('dialog[open] .state.error')`);
    await check('abriu mais de uma janela, ou outra', `windows() === 1 && document.querySelector('dialog[open] h2').textContent === 'Caixa A'`);
    await check('a coleção saiu da tela', `menu('Caixa A')`);
    await run(`${inWindow('Cancelar')}.click()`);
    await until('a janela fechada, com o foco no botão', `!windows() && document.activeElement === menu('Caixa A')`);
    await run(`tap(menu('Caixa A'))`);
    await until('"Tentar de novo"', inWindow('Tentar de novo'));
    expect({ collection: 1, edit: 2 });
    await check('algo foi pedido ao banco', '!wrote.length');
    await run(`${inWindow('Tentar de novo')}.click()`);
    await until('o menu, com o foco', `document.activeElement.matches('dialog[open] .action')`);
    await check('ordenar um local só', `!${inWindow('Ordenar locais')}`);
    await run(`${inWindow('Renomear')}.click()`);
    await until('o campo, com o nome e o foco', `document.activeElement.matches('dialog[open] input') && document.activeElement.value === 'Caixa A'`);
    await run(`save('Caixa B')`);
    await until('o nome novo, com o foco no botão', `!windows() && menu('Caixa B') && document.activeElement === menu('Caixa B')`);
    await run(`tap(document.querySelector('.fab'))`);
    await until('o menu do +', inWindow('Novo local'));
    await run(`${inWindow('Novo local')}.click()`);
    await until('o campo vazio', `document.querySelector('dialog[open] input')?.value === ''`);
    await run(`save('caixa b')`);
    await until('de quem é o nome', `document.querySelector('.place-trouble')?.textContent.includes('"Caixa B"')`);
    await check('o que se digitou sumiu', `document.querySelector('dialog[open] input').value === 'caixa b'`);
    await run(`save('Caixa C')`);
    await until('o local novo, com o foco nele', `!windows() && tile('Caixa C')?.contains(document.activeElement)`);
    await check('pedidos demais ao banco', 'wrote.length === 2');
    expect({ collection: 1, edit: 3 });
    hasRun = true;
  }, answer);
  if (!hasRun) throw new Error('não rodou');
}

/** O que acontece enquanto o pedaço vem: depois que ele chega, nenhuma janela abre. */
async function proveLateEdit(leave) {
  let hasRun = false;
  let release;
  const isFree = new Promise((ok) => {
    release = ok;
  });
  let count = 0;
  const answer = async (path) => {
    if (path === edit.path) {
      count += 1;
      await isFree;
    }
    return false;
  };
  await withChrome(dist, async (browser, origin) => {
    try {
      const tab = await openPlaces(browser, origin);
      await tab.run(`tap(menu('Caixa A')); menu('Caixa A').click()`);
      await tab.until('a janela à espera', `windows() === 1 && document.querySelector('dialog[open] .part-wait')`);
      for (const deadline = Date.now() + TIMEOUT; !count && Date.now() < deadline; ) await sleep(50);
      await leave(tab);
      await tab.until('nenhuma janela', '!windows()');
      release();
      await sleep(1_500);
      const found = await tab.run(`JSON.stringify([windows(), wrote.length])`);
      if (found !== '[0,0]' || count !== 1) throw new Error(`janelas e pedidos ao banco: ${found}; do pedaço: ${count}`);
      hasRun = true;
    } finally {
      release();
    }
  }, answer);
  if (!hasRun) throw new Error('não rodou');
}
const late = {
  desistir: async ({ run, until }) => {
    await run(`${inWindow('Cancelar')}.click()`);
    await until('o foco no botão', `!windows() && document.activeElement === menu('Caixa A')`);
  },
  'sair da tela': async ({ run, until }) => {
    await run(`document.querySelector('.tab[data-home-tab], .sidebar-link[data-home-tab]').click()`);
    await until('a tela dos decks', `location.pathname === '/' && document.querySelector('[data-new-deck]')`);
  },
  // As respostas presas: os blocos só se desenham de novo depois de fechado o aviso.
  'o local sumir, com o aviso já fechado,': async ({ run, until }) => {
    await run('globalThis.held = []; place({ delete_location: { location: box } }); 0');
    await until('a página diz que ela fechou', `windows() === 1 && !document.querySelector('.part-wait') && ${inWindow('Fechar')}`);
    await run(`${inWindow('Fechar')}.click()`);
    await until('o foco de volta no botão', `!windows() && document.activeElement === menu('Caixa A')`);
    await run('{ const late = held; held = undefined; late.forEach((one) => one()); }');
    await until('o local fora, com o foco no +', `!windows() && !tile('Caixa A') && document.activeElement?.matches('.fab')`);
  },
  'o local sumir': async ({ run, until }) => {
    await run('place({ delete_location: { location: box } }); 0');
    await until('a página diz que ela fechou', `windows() === 1 && !document.querySelector('.part-wait') && ${inWindow('Fechar')}`);
    await run(`${inWindow('Fechar')}.click()`);
    await until('o local fora, com o foco no +', `!windows() && !tile('Caixa A') && document.activeElement?.matches('.fab')`);
  },
};

/** Espera, aqui, algo que não está na página. */
async function wait(what, isDone) {
  for (const deadline = Date.now() + TIMEOUT; !isDone(); ) {
    if (Date.now() > deadline) throw new Error(`esperava ${what}`);
    await sleep(50);
  }
}

const NAMES = ['Alfa', 'Beta', 'Gama'];
const press = (key) => `dispatchEvent(new KeyboardEvent('keydown', { key: '${key}', bubbles: true }))`;
const row = (name) => `[...document.querySelectorAll('.collection-cards .card-open, .card-row .card-open')]
  .find((one) => one.querySelector('.card-name').textContent === '${name}')`;
/** Grava na coleção uma cópia de cada carta. */
const collect = (names, location = null) => {
  const card = { location, quantity: 1, finish: 'Nonfoil', condition: 'NearMint', proxy: false, for_trade: false, printing: null };
  const calls = JSON.stringify(names.map((name) => ({ add_card: { card: { ...card, name } } })));
  return `(async () => { for (const call of ${calls}) await place(call); globalThis.hasCards = true; })(); 0`;
};
const viewed = `document.querySelector('dialog[open] h2')?.textContent`;
/** As duas telas que ampliam uma carta, com três cartas, e o que cada uma baixa além da carta ampliada. */
const LISTS = {
  coleção: {
    also: { collection: 1, edit: 1 },
    async open(browser, origin, script = '') {
      const tab = await openTab(browser, `${origin}/colecao`, PLACES + script);
      await tab.until('o +', `document.querySelector('.fab')`);
      await tab.run(collect(NAMES));
      const all = `document.querySelector('.deck-tile a[href="/colecao/todas"]')`;
      await tab.until('as cartas gravadas', `globalThis.hasCards && ${all}`);
      await tab.run(`${all}.click()`);
      await tab.until('a lista', row('Gama'));
      return tab;
    },
  },
  deck: {
    also: { deck: 1 },
    async open(browser, origin, script = '') {
      const tab = await openTab(browser, `${origin}/`, PLACES + script);
      await tab.until('o +', `document.querySelector('.fab')`);
      // Sem imagem a linha abre o menu, e não a carta: o id é de imagem, e o pedido dela não sai daqui.
      await tab.send('Network.enable');
      await tab.send('Network.setBlockedURLs', { urls: ['*scryfall.*'] });
      const cards = NAMES.map((name, at) => ({
        name, zone: 'Main', quantity: 1, finish: 'Nonfoil', proxy: false,
        printing: { Asked: { id: `0000000${at}-0000-4000-8000-000000000000`, oracle_id: `o${name}`, set_code: 'tst', collector_number: '1', lang: 'en', name, printed_name: null, type_line: 'Instant', oracle_text: '', mana_cost: '', mana_value: 1, colors: [], color_identity: [], layout: 'normal', has_back: false } },
      }));
      await tab.run(`(async () => {
        const deck = await place({ create: { name: 'Prova', format: null } }, 'Decks');
        await place({ replace_cards: { deck, cards: ${JSON.stringify(cards)} } }, 'Decks');
        globalThis.isReady = true;
      })(); 0`);
      await tab.until('o deck gravado', `globalThis.isReady && document.querySelector('.deck-link')`);
      await tab.run(`document.querySelector('.deck-link').click()`);
      await tab.until('a lista', row('Gama'));
      return tab;
    },
  },
};

/** A carta aberta, com o conteúdo: o foco, as setas, o arrastar e o voltar, que deixa o foco na linha. */
async function useViewer({ run, until }) {
  await until('a carta, com o foco nela', `document.activeElement?.matches('dialog[open] .card-stage') && ${viewed} === 'Beta'`);
  await run(press('ArrowRight'));
  await until('a seguinte', `${viewed} === 'Gama'`);
  await run(press('ArrowLeft'));
  await until('a de antes', `${viewed} === 'Beta'`);
  await run(`{
    const stage = document.querySelector('.card-stage');
    const { left, top, width } = stage.getBoundingClientRect();
    const move = (type, x) => stage.dispatchEvent(new PointerEvent(type, { bubbles: true, isPrimary: true, pointerId: 1, pointerType: 'touch', clientX: left + x, clientY: top + 60 }));
    move('pointerdown', width * 0.8); move('pointermove', width * 0.5); move('pointermove', width * 0.1); move('pointerup', width * 0.1);
  }`);
  await until('a seguinte, com o dedo', `${viewed} === 'Gama'`);
  await run('history.back()');
  await until('a carta fechada, com o foco na linha dela', `!windows() && document.activeElement === ${row('Gama')}`);
}

/** Três toques na mesma linha, como os de quem acha que o primeiro não valeu. */
const taps = (name) => `{ const one = ${row(name)}; tap(one); one.click(); one.click(); }`;
const TAPS = taps('Beta');

/** O pedaço da carta ampliada não chega: a lista segue em uso, e a janela tenta de novo. */
async function proveViewer(list, first) {
  let hasRun = false;
  // O pedido antes do toque e os de duas aberturas.
  const { answer, expect, count } = counter(first, viewer, 3);
  await withChrome(dist, async (browser, origin) => {
    const tab = await list.open(browser, origin);
    const { run, until } = tab;
    await wait('o pedido antes do toque', () => count(viewer));
    await sleep(1_000);
    if (await run(`windows() || !!document.querySelector('.state.error')`)) throw new Error('a falha antes do toque apareceu');
    await run(TAPS);
    await until('o erro na janela, com o nome da carta', `document.querySelector('dialog[open] .state.error') && ${viewed} === 'Beta' && windows() === 1`);
    await run(`${inWindow('Cancelar')}.click()`);
    await until('a janela fechada, com o foco na linha', `!windows() && document.activeElement === ${row('Beta')}`);
    await run(TAPS);
    await until('"Tentar de novo"', inWindow('Tentar de novo'));
    await run(`${inWindow('Tentar de novo')}.click()`);
    await useViewer(tab);
    await run(TAPS);
    await until('a carta de novo, sem espera', `windows() === 1 && document.querySelector('.card-stage')`);
    expect({ ...list.also, viewer: 4 });
    hasRun = true;
  }, answer);
  if (!hasRun) throw new Error('não rodou');
}

/** O pedaço para no meio: a janela abre já com o nome, desiste no prazo e tenta de novo. */
async function proveStuckViewer(list) {
  let hasRun = false;
  const { answer, expect, count } = counter((res) => {
    res.writeHead(200, { 'content-type': 'application/wasm', 'content-length': viewer.bytes.length });
    res.write(viewer.bytes.subarray(0, viewer.bytes.length / 2));
  }, viewer);
  await withChrome(dist, async (browser, origin) => {
    const tab = await list.open(browser, origin);
    await wait('o pedido antes do toque', () => count(viewer));
    await tab.run(TAPS);
    await tab.until('a espera, com o nome da carta', `windows() === 1 && document.querySelector('dialog[open] .part-wait') && ${viewed} === 'Beta'`);
    await tab.until('"Tentar de novo"', inWindow('Tentar de novo'), PATIENCE);
    await tab.run(`${inWindow('Tentar de novo')}.click()`);
    await useViewer(tab);
    expect({ ...list.also, viewer: 2 });
    hasRun = true;
  }, answer);
  if (!hasRun) throw new Error('não rodou');
}

/** O pedaço demora, um pedido só: quem fecha antes não vê janela nenhuma, e quem espera tem a carta. */
async function proveLateViewer(list, leave) {
  let hasRun = false;
  let release;
  const isFree = new Promise((ok) => {
    release = ok;
  });
  const { answer: note, expect, count } = counter(() => false, viewer);
  const answer = async (path, res) => {
    const isDone = note(path, res);
    if (path === viewer.path) await isFree;
    return isDone;
  };
  await withChrome(dist, async (browser, origin) => {
    try {
      const tab = await list.open(browser, origin);
      const { run, until } = tab;
      await wait('o pedido antes do toque', () => count(viewer));
      for (const go of [`${inWindow('Cancelar')}.click()`, 'history.back()']) {
        await run(TAPS);
        await until('a espera, com o nome da carta', `windows() === 1 && document.querySelector('dialog[open] .part-wait') && ${viewed} === 'Beta'`);
        await run(go);
        await until('a janela fechada, com o foco na linha', `!windows() && document.activeElement === ${row('Beta')}`);
      }
      if (leave) {
        await leave(tab, release);
      } else {
        await run(TAPS);
        await until('a espera', `document.querySelector('dialog[open] .part-wait')`);
        // O dedo que ia em "Cancelar" encontra "Remover" no lugar, assim que o conteúdo chega.
        await run(`new MutationObserver((_, watch) => {
          const button = ${inWindow('Remover')};
          if (!button) return;
          watch.disconnect();
          button.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, detail: 1, clientX: 5, clientY: 5 }));
          globalThis.hasTapped = true;
        }).observe(document.body, { childList: true, subtree: true }); 0`);
        release();
        await until('o conteúdo', `document.querySelector('.card-stage')`);
        await sleep(1_000);
        if (list === LISTS.coleção) {
          if (!(await run('globalThis.hasTapped'))) throw new Error('o toque não caiu em "Remover"');
          // Passada a pausa, o toque vale.
          await run(`${inWindow('Mover')}.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, detail: 1, clientX: 5, clientY: 5 }))`);
          await until('a janela de mover', `windows() === 2 && ${inWindow('Cancelar')}`);
          await run(`${inWindow('Cancelar')}.click()`);
          await until('a carta outra vez', 'windows() === 1');
          await run(`document.querySelector('.card-stage').focus()`);
        }
        await useViewer(tab);
        if (!(await run(`!!${row('Beta')}`))) throw new Error('o toque que sobrou removeu a carta');
        expect({ ...list.also, viewer: 1 });
      }
      hasRun = true;
    } finally {
      release();
    }
  }, answer);
  if (!hasRun) throw new Error('não rodou');
}

const quantityOf = (name) => `${row(name)}.closest('.card-line').querySelector('.card-quantity')`;
const PLUS = `document.querySelector('.line-steps [aria-label="Uma a mais"]')`;
const LET_GO = '{ const late = held; held = undefined; late.forEach((one) => one()); }';
/** Uma cópia a mais, com a resposta do banco presa. */
async function addOne({ run, until }) {
  await run(`${quantityOf('Beta')}.click()`);
  await until('o + da linha', PLUS);
  await run(`globalThis.held = []; ${PLUS}.click()`);
  await until('a resposta presa', 'held.length');
}

/** Quantas cópias de cada carta estão no banco. Todas são sem edição. */
async function expectCopies({ run, until }, wanted) {
  await run(`globalThis.kept = undefined; place({ pending: {} }).then((cards) => {
    kept = cards.map(({ name, quantity }) => name + ' ' + quantity).sort().join(', ');
  }); 0`);
  await until('as cartas do banco', 'globalThis.kept !== undefined');
  const kept = await run('kept');
  if (kept !== wanted) throw new Error(`no banco: esperava ${wanted}, veio ${kept}`);
}

/** Muda uma carta, abre outra, sai da tela, e só então chegam a resposta e o pedaço. */
async function leaveWithChange(tab, release) {
  const { run, until } = tab;
  await addOne(tab);
  await run(taps('Gama'));
  await until('a espera', `document.querySelector('dialog[open] .part-wait') && ${viewed} === 'Gama'`);
  await run('history.back()');
  await until('a janela fechada', '!windows()');
  await run('history.back()');
  await until('os locais', `location.pathname === '/colecao'`);
  await run(LET_GO);
  release();
  await sleep(1_500);
  if (await run('windows()')) throw new Error('uma janela abriu depois de sair da tela');
  await expectCopies(tab, 'Alfa 1, Beta 2, Gama 1');
}

/** Quem abre antes do pedido de sempre, e recebe a falha, é quem tenta de novo: ele já não sai. */
async function proveEarlyTap(list) {
  let hasRun = false;
  const { answer, count } = counter(absent, viewer, Infinity);
  // Os temporizadores de meio segundo só andam quando a prova manda.
  const script = `{
    const { setTimeout } = globalThis;
    globalThis.halves = [];
    globalThis.setTimeout = (run, time, ...args) => (time === 500 ? (halves.push(run), 0) : setTimeout(run, time, ...args));
  }`;
  await withChrome(dist, async (browser, origin) => {
    const { run, until } = await list.open(browser, origin, script);
    await until('o temporizador do pedido', 'halves.length');
    if (count(viewer)) throw new Error('o pedido saiu antes do toque');
    await run(TAPS);
    await until('"Tentar de novo"', inWindow('Tentar de novo'));
    await run(`{ const one = ${inWindow('Tentar de novo')}; globalThis.again = one; halves.splice(0).forEach((run) => run()); }`);
    await sleep(1_000);
    if (count(viewer) !== 1) throw new Error(`pedidos: esperava 1, veio ${count(viewer)}`);
    if (!(await run('again.isConnected'))) throw new Error('"Tentar de novo" saiu do lugar');
    hasRun = true;
  }, answer);
  if (!hasRun) throw new Error('não rodou');
}

/** A carta muda de local com a janela ainda à espera: a janela vai com ela, e não fecha. */
async function proveFollow() {
  let hasRun = false;
  let release;
  const isFree = new Promise((ok) => {
    release = ok;
  });
  const { answer: note } = counter(() => false, viewer);
  const answer = async (path, res) => {
    const isDone = note(path, res);
    if (path === viewer.path) await isFree;
    return isDone;
  };
  await withChrome(dist, async (browser, origin) => {
    try {
      const { run, until } = await openPlaces(browser, origin);
      await run(`place({ create_location: { name: 'Caixa B' } }); 0`);
      await until('o outro local', `menu('Caixa B')`);
      await run(collect(NAMES, await run('box')));
      await until('as cartas gravadas', `globalThis.hasCards && tile('Caixa A')`);
      await run(`tile('Caixa A').querySelector('a').click()`);
      await until('a lista', row('Gama'));
      const button = (label) => `[...document.querySelectorAll('button')].find((one) => one.textContent.trim() === '${label}')`;
      await run(`${button('Selecionar várias')}.click()`);
      await sleep(500);
      await run(`${row('Beta')}.click()`);
      await sleep(500);
      await run(`${button('Mover')}.click()`);
      const box = `[...document.querySelectorAll('dialog[open] .places button')].find((one) => one.textContent.includes('Caixa B'))`;
      await until('os locais', box);
      await sleep(700);
      await run(`globalThis.held = []; ${box}.click()`);
      await until('a resposta presa', 'held.length && !windows()');
      await sleep(700);
      await run(TAPS);
      await until('a espera, com o nome da carta', `document.querySelector('dialog[open] .part-wait') && ${viewed} === 'Beta'`);
      await run(LET_GO);
      await until('a carta fora do local', `!${row('Beta')}`);
      await sleep(500);
      if (!(await run(`windows() === 1 && ${viewed} === 'Beta'`))) throw new Error('a janela não acompanhou a carta');
      release();
      await until('a carta, no outro local', `document.querySelector('.card-stage') && ${viewed} === 'Beta' && document.querySelector('dialog[open]').textContent.includes('Agora em Caixa B')`);
      hasRun = true;
    } finally {
      release();
    }
  }, answer);
  if (!hasRun) throw new Error('não rodou');
}

/** O site muda de montagem, e o pedaço da carta ampliada saiu de lá: só recarregando. */
async function withOldViewer(work) {
  let hasRun = false;
  let hasMoved = false;
  const html = await readFile(join(dist, 'index.html'), 'utf8');
  const { answer: note } = counter((res) => res.writeHead(404).end(), viewer, Infinity);
  const site = { move: (isOther) => (hasMoved = isOther) };
  const answer = (path, res) => {
    if (path !== '/' || !hasMoved) return note(path, res);
    const body = html.replace(/grimorio-web-[0-9a-f]+/g, 'grimorio-web-0');
    res.writeHead(200, { 'content-type': 'text/html; charset=utf-8' }).end(body);
    return true;
  };
  await withChrome(dist, async (browser, origin) => {
    await work(browser, origin, site);
    hasRun = true;
  }, answer);
  if (!hasRun) throw new Error('não rodou');
}

/** Dois + na coleção, o primeiro ainda no banco e o segundo na fila: recarregar espera os dois. */
async function reloadAfterSaving(tab, site, go = async () => {}) {
  const { run, until } = tab;
  site.move(true);
  await addOne(tab);
  await run(`${PLUS}.click()`);
  await go();
  await run(TAPS);
  await until('"Recarregar"', inWindow('Recarregar'));
  if (!(await run(`${inWindow('Recarregar')}.disabled`))) throw new Error('"Recarregar" não espera a coleção');
  await run(LET_GO);
  await until('"Recarregar" depois da gravação', `${inWindow('Recarregar')}?.disabled === false`);
  site.move(false);
  await run(`globalThis.isBefore = true; ${inWindow('Recarregar')}.click()`);
  await until('a página recarregada', `!globalThis.isBefore && ${row('Gama')}`);
  await expectCopies(tab, 'Alfa 1, Beta 3, Gama 1');
}

const reloads = {
  'na coleção': async (browser, origin, site) => {
    await reloadAfterSaving(await LISTS.coleção.open(browser, origin), site);
  },
  // O deck já foi aberto: com as respostas presas, ele aparece com o que ficou na memória.
  'no deck': async (browser, origin, site) => {
    const tab = await LISTS.deck.open(browser, origin);
    const { run, until } = tab;
    await run(collect(NAMES));
    await until('as cartas gravadas', 'globalThis.hasCards');
    const follow = async (href) => {
      const link = `document.querySelector('a[href="${href}"]')`;
      await until(href, link);
      await run(`${link}.click()`);
    };
    await follow('/colecao');
    await follow('/colecao/todas');
    await until('a lista', `document.querySelector('.collection-cards') && ${row('Gama')}`);
    await reloadAfterSaving(tab, site, async () => {
      await follow('/');
      await until('os decks', `document.querySelector('.deck-link')`);
      await run(`document.querySelector('.deck-link').click()`);
      await until('o deck', `location.pathname.startsWith('/deck/') && ${row('Gama')}`);
    });
  },
  // O banco não responde: a pessoa não fica presa, e sabe o que perde.
  'com o banco parado': async (browser, origin, site) => {
    const tab = await LISTS.coleção.open(browser, origin);
    site.move(true);
    await addOne(tab);
    await tab.run(TAPS);
    await tab.until('"Recarregar" à espera', `${inWindow('Recarregar')}?.disabled`);
    await tab.until('"Recarregar" com o aviso', `${inWindow('Recarregar')}?.disabled === false
      && document.querySelector('dialog[open]').textContent.includes('Recarregar agora perde as últimas mudanças')`);
  },
};

/**
 * O deck e a janela pedem os comuns ao mesmo tempo, e cada um vem uma vez. E ninguém espera por
 * eles para pedir o seu: aqui o deck e os comuns só vão à rede depois de pedidos todos. Quem os
 * segura é a página: o servidor daqui só ouve seis pedidos por vez, e eles são mais.
 */
async function proveTogether() {
  let hasRun = false;
  const shared = commonsOf('deck').map(({ path }) => path);
  const asked = Object.fromEntries([deck.path, data.path, ...shared].map((path) => [path, 0]));
  const answer = (path) => {
    if (path in asked) asked[path] += 1;
    return false;
  };
  const together = JSON.stringify([deck.path, ...shared]);
  // O carregador avisa quem pediu por uma função da tabela do programa. A de número -1 é daqui.
  const script = `{
    const { get } = WebAssembly.Table.prototype;
    WebAssembly.Table.prototype.get = function (at) {
      return at === -1 ? (_, hasCome) => { globalThis.hasCome = hasCome; } : get.call(this, at);
    };
    const { fetch } = globalThis;
    globalThis.held = [];
    globalThis.fetch = (address, init) => {
      const path = new URL(address, location.href).pathname;
      if (!held || !${together}.includes(path)) return fetch(address, init);
      return new Promise((ok) => held.push([path, () => ok(fetch(address, init))]));
    };
  }`;
  const wait = async (what, isDone) => {
    const deadline = Date.now() + TIMEOUT;
    while (!isDone()) {
      if (Date.now() > deadline) throw new Error(`esperava ${what}: ${JSON.stringify(asked)}`);
      await sleep(50);
    }
  };
  await withChrome(dist, async (browser, origin) => {
    const { run, until } = await openTab(browser, origin + DECK, script);
    await until('o deck e os comuns pedidos juntos', `${together}.every((path) => held.some(([one]) => one === path))`);
    await run(`import('/${loader}').then((loader) => loader.__wasm_split_load_data(-1, 0)); 0`);
    await wait('os dados pedidos sem esperar os comuns', () => asked[data.path]);
    await run('held.splice(0).forEach(([, go]) => go()); held = null;');
    await until('a tela do deck', `document.querySelector('.deck-layout')`);
    await until('o pedaço dos dados', 'globalThis.hasCome === true');
    const counts = Object.values(asked);
    if (counts.some((count) => count !== 1)) throw new Error(`pedidos: ${JSON.stringify(asked)}`);
    hasRun = true;
  }, answer);
  if (!hasRun) throw new Error('não rodou');
}

const absent = (res) => res.writeHead(404).end();
const proofs = [
  ['os pedaços pedidos juntos, e cada comum uma vez', proveTogether],
  ...commonsOf('deck').flatMap((common) => [
    [`${label(common)} ausente`, () => prove(absent, true, common)],
    [`${label(common)} com a soma errada`, () => prove((res) => send(res, spoil(common.bytes)), true, common)],
  ]),
  ['a coleção ausente', () => proveCollection(absent)],
  ['a coleção com a soma errada', () => proveCollection((res) => send(res, spoil(collection.bytes)))],
  ['a mudança dos locais ausente', () => proveEdit(absent)],
  ['a mudança dos locais com a soma errada', () => proveEdit((res) => send(res, spoil(edit.bytes)))],
  ...Object.entries(late).map(([what, leave]) => [`${what} enquanto a mudança dos locais vem`, () => proveLateEdit(leave)]),
  ...Object.entries(LISTS).flatMap(([where, list]) => [
    [`a carta ampliada ausente, na tela ${where}`, () => proveViewer(list, absent)],
    [`a carta ampliada com a soma errada, na tela ${where}`, () => proveViewer(list, (res) => send(res, spoil(viewer.bytes)))],
    [`a carta ampliada parada no meio, na tela ${where}`, () => proveStuckViewer(list)],
    [`a carta ampliada que demora, na tela ${where}`, () => proveLateViewer(list)],
    [`a carta aberta antes do pedido, na tela ${where}`, () => proveEarlyTap(list)],
  ]),
  ['mudar, abrir a carta e sair enquanto ela vem', () => proveLateViewer(LISTS.coleção, leaveWithChange)],
  ['a carta que muda de local enquanto a janela espera', proveFollow],
  ...Object.entries(reloads).map(([where, work]) => [`a carta ampliada de outra montagem, ${where}`, () => withOldViewer(work)]),
  ['os dados ausentes', () => proveList(absent)],
  ['os dados com a soma errada', () => proveList((res) => send(res, spoil(data.bytes)))],
  ['os dados no lugar errado', () => proveList((res) => send(res, commons[0].bytes))],
  ['os dados de outra montagem', proveOldList],
  ...CASES.map(([title, first, isRefused]) => [title, () => prove(first, isRefused)]),
  ['sem crypto.subtle', proveNoDigest],
  ['carregador adulterado', proveLoader],
  ['recarregar espera a gravação', proveReload],
];
/** Quantas ao mesmo tempo. Todas de uma vez são trinta Chromes, e o banco passa do prazo para abrir. */
const AT_ONCE = 8;
const results = [];
// Com um segundo argumento, só as provas que o têm no nome.
const waiting = [...proofs.entries()].filter(([, [title]]) => title.includes(process.argv[3] ?? ''));
await Promise.all(Array.from({ length: AT_ONCE }, async () => {
  for (let next = waiting.shift(); next; next = waiting.shift()) {
    const [index, [, run]] = next;
    [results[index]] = await Promise.allSettled([run()]);
  }
}));
results.forEach(({ reason }, index) => {
  console.log(`${reason ? 'FALHOU' : 'passou'} ${proofs[index][0]}`);
  if (reason) {
    console.log(`  ${reason.message}`);
    process.exitCode = 1;
  }
});
if (!results.length) throw new Error('nenhuma prova com esse nome');
