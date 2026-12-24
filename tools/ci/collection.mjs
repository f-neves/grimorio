// Prova da coleção, da tela ao banco de verdade: vazia, trazida de um backup de 20 mil linhas, os
// locais, a lista que só tem na página o que se vê, a busca sem acento, as setas, o toque com a
// lista em movimento, a mudança e a leitura largada no meio, e a lista maior do que a página pode
// ter. O backup é inventado e feito na hora, e nada sai para a internet.
//
//   node tools/ci/collection.mjs <dist>
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { readFile, readdir } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { errorIn, openTab, sleep, withChrome } from './chrome.mjs';

const ANSWERS = new URL('../../crates/grimorio-scryfall/tests/respostas/', import.meta.url);
const SCHEMA = new URL('../../crates/grimorio-store/tests/backup-antigo/esquema.sql', import.meta.url);
const LINES = 20_000;

const files = (await readdir(ANSWERS)).filter((file) => file.endsWith('.json'));
const answers = await Promise.all(
  files.map(async (file) => JSON.parse(await readFile(new URL(file, ANSWERS), 'utf8'))),
);
const cards = answers.flatMap(({ body }) => body.data ?? []);
const idOf = (name) => cards.find((card) => card.name === name && card.lang === 'en').id;

const work = mkdtempSync(join(tmpdir(), 'colecao-'));
process.on('exit', () => rmSync(work, { recursive: true, force: true }));
const file = join(work, 'mtgdecks-backup-inventado.db');
const db = new DatabaseSync(file);
db.exec(readFileSync(SCHEMA, 'utf8'));
// As de nome inventado vêm sem edição: assim a busca de fichas só pede as três de verdade.
db.exec(`PRAGMA user_version = 31;
  INSERT INTO locations (id, name, created_at, sort_order) VALUES (1, 'Fichário azul', 1, 0), (2, 'Caixa vazia', 2, 1);
  INSERT INTO custom_tags (key, label, color) VALUES ('u:meu-combo', 'Meu combo', '#2f8f5b');
  WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ${LINES - 3})
    INSERT INTO collection (name, match_key, edition_status, quantity, added_at)
    SELECT printf('Dragão Ancião %05d', i), 'dragao anciao ' || i, 'pending', 1, i FROM n;
  INSERT INTO collection (name, match_key, scryfall_id, set_code, quantity, added_at, location_id, tags, tags_src, for_trade) VALUES
    ('Opt', 'opt', '${idOf('Opt')}', 'xln', 4, 1, 1, '["u:meu-combo"]', 'manual', 1),
    ('Cancel', 'cancel', '${idOf('Cancel')}', 'm20', 2, 2, 1, NULL, NULL, 0),
    ('Zebra de casa', 'zebra', NULL, NULL, 1, 3, NULL, NULL, NULL, 0);`);
db.close();

/** Roda na página, no lugar do `fetch` do Scryfall: só conhece as cartas gravadas, pelo id. */
function fakeScryfall(cards) {
  const { fetch } = globalThis;
  globalThis.fetch = async (address, init) => {
    if (!String(address).startsWith('https://api.scryfall.com/')) return fetch(address, init);
    const identifiers = init?.body ? JSON.parse(init.body).identifiers : [];
    const found = identifiers.map(({ id }) => cards.find((card) => card.id === id));
    const body = { data: found.filter(Boolean), not_found: identifiers.filter((_, at) => !found[at]) };
    return new Response(JSON.stringify(body), { headers: { 'content-type': 'application/json' } });
  };
}

/** Roda na página: o que a prova lê e toca na tela. */
function tools() {
  const text = (node) => node?.textContent.replace(/\s+/g, ' ').trim() ?? '';
  const all = (selector) => [...document.querySelectorAll(selector)];
  const row = (place) => document.querySelector(`.line[aria-posinset="${place}"] .card-open`);
  globalThis.ui = {
    text,
    row,
    button: (label, inside = '') => all(`${inside} button`).find((button) => text(button) === label),
    screen: () => text(document.querySelector('main')),
    names: () => all('.line .card-name').map(text),
    shelves: () => all('.deck-tile').map(text).join(' | '),
    has: (part) => text(document.querySelector('main')).includes(part),
    search: (words) => {
      const field = document.querySelector('input[type=search]');
      field.value = words;
      field.dispatchEvent(new Event('input', { bubbles: true }));
    },
    down: (place) => row(place).dispatchEvent(new PointerEvent('pointerdown', { bubbles: true })),
    tap: (place) => row(place).dispatchEvent(new MouseEvent('click', { bubbles: true, detail: 1 })),
    arrow: (key) => document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true })),
    focused: () => document.activeElement.closest('.line')?.getAttribute('aria-posinset'),
    isOpen: () => !!document.querySelector('dialog[open]'),
  };
}

/**
 * Roda na página: põe um pedido ao banco antes de outro. `before` é `[texto do pedido, o que
 * pôr]`, uma vez só, e `reads` conta as leituras que começaram.
 */
function meddle() {
  const { postMessage } = Worker.prototype;
  globalThis.reads = 0;
  Worker.prototype.postMessage = function (...args) {
    const call = Array.isArray(args[0]) ? args[0][1] : '';
    if (call.startsWith('{"Parts":{"begin"')) globalThis.reads += 1;
    if (globalThis.before && call.includes(before[0])) {
      const { read } = Object.values(JSON.parse(call).Parts ?? {})[0] ?? {};
      const extra = before[1].replace('READ', read);
      globalThis.before = null;
      // Um número que a página não usou: a resposta não é de ninguém.
      postMessage.call(this, [4_000_000_000, extra]);
    }
    return postMessage.apply(this, args);
  };
}
const script = `(${fakeScryfall})(${JSON.stringify(cards)}); (${tools})(); (${meddle})();`;
const errors = [];
let hasRun = false;

async function prove(browser, origin) {
  browser.listen((message) => {
    const error = errorIn(message);
    // As imagens das cartas são de fora, e aqui nenhuma vem.
    if (error && !error.includes('cards.scryfall.io')) errors.push(error);
  });
  const { run, until, send } = await openTab(browser, `${origin}/colecao`, script);
  await send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2.75, mobile: true });
  await send('Emulation.setFocusEmulationEnabled', { enabled: true });
  await send('Runtime.enable');
  await send('Log.enable');
  await send('Network.enable');
  await send('Network.setBlockedURLs', { urls: ['*cards.scryfall.io*'] });
  const expect = (what, wanted, found) => {
    if (wanted !== found) throw new Error(`${what}:\n    esperava ${wanted}\n    veio     ${found}`);
    console.log(`passou ${what}`);
  };
  const has = async (what, part) => {
    await until(`${what} (${part})`, `ui.has(${JSON.stringify(part)})`, 60_000);
    console.log(`passou ${what}`);
  };
  const press = async (label, inside) => {
    const button = `ui.button(${JSON.stringify(label)}, ${JSON.stringify(inside ?? '')})`;
    await until(`"${label}"`, `${button} && !${button}.disabled`, 60_000);
    await run(`${button}.click()`);
  };
  const open = async (path) => {
    await run('globalThis.isOld = true');
    await send('Page.navigate', { url: `${origin}${path}` });
    await until(path, `!globalThis.isOld && globalThis.ui && document.querySelector('h1')`);
  };
  const listed = () => until('as linhas', `document.querySelector('.line')`, 60_000);

  await has('a coleção vazia', 'Sua coleção está vazia');
  await open('/colecao/nenhum');
  await has('o local que não existe', 'Este local não existe mais');

  await open('/configuracoes');
  const bring = `[...document.querySelectorAll('.menu-row')].find((row) => ui.text(row).startsWith('Trazer meus dados'))`;
  await until('o botão de trazer', bring);
  await run(`${bring}.click()`);
  await until('a janela', `ui.button('Escolher arquivo')`);
  const { result } = await send('Runtime.evaluate', { expression: `document.querySelector('[data-backup-field]')` });
  await send('DOM.setFileInputFiles', { files: [file], objectId: result.objectId });
  await press('Trazer 20.004 cartas da coleção', 'dialog[open]');
  await press('Ver minha coleção', 'dialog[open]');
  await until('os locais', 'ui.shelves()', 60_000);
  await has('o resumo leva à coleção', '20.004 cartas');
  await has('as sem edição são contadas', '19.998 itens sem edição definida');
  const shelves = await run('ui.shelves()');
  for (const part of ['Toda a coleção', 'Sem local', 'Fichário azul', 'Caixa vazia']) {
    expect(`o bloco ${part}`, true, shelves.includes(part));
  }

  const hrefOf = (name) => run(`[...document.querySelectorAll('.deck-tile')].find((tile) => ui.text(tile).includes('${name}')).querySelector('a').getAttribute('href')`);
  const [binder, empty] = [await hrefOf('Fichário azul'), await hrefOf('Caixa vazia')];
  await open(empty);
  await has('o local vazio', 'Nenhuma carta aqui ainda.');
  await open(binder);
  await listed();
  expect('as cartas do local', 'Cancel, Opt', (await run('ui.names().sort().join()')).replace(',', ', '));
  await has('a etiqueta com o nome dela', 'Meu combo');
  await press('Só para troca');
  await until('só a de troca', `ui.names().join() === 'Opt'`);
  await press('Limpar filtros');
  await until('as duas de volta', 'ui.names().length === 2');

  const start = Date.now();
  await open('/colecao/todas');
  await listed();
  console.log(`a lista de ${LINES} linhas apareceu em ${Date.now() - start} ms, página incluída`);
  expect('só o que se vê está na página', true, (await run(`document.querySelectorAll('.line').length`)) < 60);
  await run('scrollTo(0, document.documentElement.scrollHeight)');
  await until('o fim da lista', `ui.names().includes('Zebra de casa') || ui.names().includes('Dragão Ancião ${String(LINES - 3).padStart(5, '0')}')`);
  console.log('passou o fim da lista');
  await run('scrollTo(0, 0)');

  await run(`ui.search('dragao anciao 00777')`);
  await until('a busca sem acento', `ui.names().join() === 'Dragão Ancião 00777'`);
  console.log('passou a busca sem acento');
  await has('as incertas ficam fechadas, e contadas', 'Podem servir ao filtro, mas faltam dados delas: ');
  await run(`ui.search('')`);
  await until('todas de volta', 'ui.names().length > 10');

  await run(`document.querySelector('.line .card-open').focus()`);
  for (let step = 0; step < 40; step += 1) {
    const at = await run('ui.focused()');
    await run(`ui.arrow('ArrowDown')`);
    await until(`a seta sair da linha ${at}`, `ui.focused() && ui.focused() !== '${at}'`);
  }
  console.log('passou as setas, quarenta linhas abaixo');
  const held = await run(`document.activeElement.closest('.line').dataset.key`);
  await run('scrollBy(0, 30000)');
  await sleep(300);
  expect('a linha com o foco não sai da página', held, await run(`document.activeElement.closest('.line')?.dataset.key`));
  await run('document.activeElement.blur(); scrollTo(0, 5000)');
  await sleep(300);

  const place = await run(`[...document.querySelectorAll('.line')].find((line) => line.getBoundingClientRect().top > 200).getAttribute('aria-posinset')`);
  await run(`ui.down(${place}); scrollBy(0, 150)`);
  await sleep(100);
  await run(`ui.tap(${place})`);
  await sleep(200);
  expect('o toque com a lista em movimento não abre carta', false, await run('ui.isOpen()'));
  const name = await run(`ui.text(ui.row(${place}).querySelector('.card-name'))`);
  await run(`ui.down(${place}); ui.tap(${place})`);
  await until('a carta aberta', 'ui.isOpen()');
  expect('o toque parado abre a carta tocada', true, await run(`ui.text(document.querySelector('dialog[open]')).includes('${name}')`));
  await send('Input.dispatchKeyEvent', { type: 'rawKeyDown', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
  await until('o foco de volta na linha', `!ui.isOpen() && ui.focused() === '${place}'`);
  console.log('passou o foco de volta na linha');

  // Uma mudança entre as partes: a tela mostra o que leu e lê de novo, sem sair do lugar.
  const card = await run(`document.querySelector('.line').dataset.key`);
  const change = JSON.stringify({ Collection: { set_quantity: { card, quantity: 77 } } });
  await open('/colecao');
  await until('os locais', 'ui.shelves()');
  await run(`globalThis.reads = 0; globalThis.before = ['"next"', ${JSON.stringify(change)}]; document.querySelector('.deck-tile a').click()`);
  await listed();
  await until('a segunda leitura', 'globalThis.reads === 2');
  await sleep(4000);
  expect('uma leitura a mais basta', 2, await run('globalThis.reads'));
  await until('a quantidade nova', `ui.has('20.080 cartas') || ui.has('77')`);

  // Outra leitura tomou o lugar desta: começa de novo, sem dizer nada.
  await open('/colecao');
  await until('os locais', 'ui.shelves()');
  await run(`globalThis.reads = 0; globalThis.before = ['"next"', '{"Parts":{"drop":{"read":READ}}}']; document.querySelector('.deck-tile a').click()`);
  await listed();
  expect('a leitura largada recomeça', 2, await run('globalThis.reads'));

  // Num aparelho de tela muito densa a lista não cabe na página.
  await run(`Object.defineProperty(globalThis, 'devicePixelRatio', { get: () => 60, configurable: true }); dispatchEvent(new Event('resize'))`);
  await has('a lista que não cabe diz quantas mostra', 'A lista mostra as primeiras ');
  hasRun = true;
}

try {
  await withChrome(process.argv[2] ?? 'dist', prove);
  if (!hasRun) throw new Error('não rodou');
  if (errors.length) throw new Error(`erros no console: ${errors.join('; ')}`);
} catch (error) {
  console.log(`FALHOU ${error.message}`);
  process.exitCode = 1;
}
