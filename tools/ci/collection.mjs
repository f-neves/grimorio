// Prova da coleção, da tela ao banco de verdade: vazia, trazida de um backup de 20 mil linhas, os
// locais, a lista que só tem na página o que se vê, a busca sem acento, as setas, o toque com a
// lista em movimento, as marcas inteiras com a letra grande, a carta sem ficha, a mudança e a
// leitura largada no meio, a releitura que falha, a carta aberta que sai da lista ou da coleção, e a
// lista maior do que a página pode ter. O backup é inventado e feito na hora, e nada sai para a internet.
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
// Uma edição que o Scryfall não conhece: a ficha dela não vem nunca.
const UNKNOWN = '1d000000-0000-4000-8000-00000000000b';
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
  WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ${LINES - 4})
    INSERT INTO collection (name, match_key, edition_status, quantity, added_at)
    SELECT printf('Dragão Ancião %05d', i), 'dragao anciao ' || i, 'pending', 1, i FROM n;
  INSERT INTO collection (name, match_key, scryfall_id, set_code, quantity, added_at, location_id, tags, tags_src, for_trade) VALUES
    ('Opt', 'opt', '${idOf('Opt')}', 'xln', 4, 1, 1, '["u:meu-combo"]', 'manual', 1),
    ('Cancel', 'cancel', '${idOf('Cancel')}', 'm20', 2, 2, 1, NULL, NULL, 0),
    ('Choque', 'choque', '${UNKNOWN}', 'xln', 1, 4, 1, NULL, NULL, 1),
    ('Zebra de casa', 'zebra', NULL, NULL, 1, 3, NULL, NULL, NULL, 0);
  UPDATE collection SET finish = 'etched', condition = 'DMG', proxy = 1 WHERE name = 'Choque';`);
db.close();

/** Roda na página, no lugar do `fetch` do Scryfall: só conhece as cartas gravadas, pelo id. */
function fakeScryfall(cards) {
  const { fetch } = globalThis;
  globalThis.fetch = async (address, init) => {
    if (!String(address).startsWith('https://api.scryfall.com/')) return fetch(address, init);
    const identifiers = init?.body ? JSON.parse(init.body).identifiers : [];
    const found = identifiers.map(({ id }) => cards.find((card) => card.id === id));
    globalThis.hasFetched = true;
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
    line: (name) => all('.line').find((line) => text(line.querySelector('.card-name')) === name),
    /** Toca na carta, pelo nome. */
    touch: (name) => {
      const button = ui.line(name).querySelector('.card-open');
      button.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
      button.dispatchEvent(new MouseEvent('click', { bubbles: true, detail: 1 }));
    },
    /** O nome da carta ampliada, como o leitor de tela o ouve. */
    viewed: () => text(document.querySelector('.card-steps [role=status]')).split(',')[0],
    /** A letra do sistema aumenta o texto, e mais nada. */
    letters: (scale) => {
      for (const [size, rem] of Object.entries({ xs: 0.75, sm: 0.875, md: 1, lg: 1.125 })) {
        document.documentElement.style.setProperty(`--text-${size}`, `${rem * scale}rem`);
      }
    },
    /** As marcas da carta que não estão inteiras na linha. */
    cut: (name) => {
      const line = ui.line(name);
      const [room, box] = ['.card-text', '.card-open'].map((part) => line.querySelector(part).getBoundingClientRect());
      const isCut = ({ left, right, top, bottom }) =>
        left < room.left - 0.5 || right > room.right + 0.5 || top < box.top || bottom > box.bottom;
      return [...line.querySelectorAll('.card-finish')].filter((mark) => isCut(mark.getBoundingClientRect())).map(text).join();
    },
    marks: (name) => [...ui.line(name).querySelectorAll('.card-finish')].map(text).join(),
    heights: () => new Set(all('.line').map((line) => line.getBoundingClientRect().height.toFixed(2))).size,
    down: (place) => row(place).dispatchEvent(new PointerEvent('pointerdown', { bubbles: true })),
    tap: (place) => row(place).dispatchEvent(new MouseEvent('click', { bubbles: true, detail: 1 })),
    arrow: (key) => document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true })),
    focused: () => document.activeElement.closest('.line')?.getAttribute('aria-posinset'),
    isOpen: () => !!document.querySelector('dialog[open]'),
  };
}

/**
 * Roda na página: põe um pedido ao banco antes de outro. `before` é `[texto do pedido, o que
 * pôr]`, uma vez só, e `reads` conta as leituras que começaram. A de número `hold` fica presa
 * até o `release()`, e `inject()` põe pedidos antes dela. `drops` diz quantas o banco larga.
 * `images` guarda os endereços de imagem que a tela pediu.
 */
function meddle() {
  const { postMessage } = Worker.prototype;
  const { setAttribute } = Element.prototype;
  globalThis.images = [];
  Element.prototype.setAttribute = function (name, value) {
    if (name === 'src') images.push(value);
    return setAttribute.call(this, name, value);
  };
  globalThis.reads = 0;
  Worker.prototype.postMessage = function (...args) {
    const call = Array.isArray(args[0]) ? args[0][1] : '';
    // Um número que a página não usou: a resposta não é de ninguém.
    const put = (extra) => postMessage.call(this, [4_000_000_000, extra]);
    const send = () => postMessage.apply(this, args);
    if (call.startsWith('{"Parts":{"begin"')) {
      globalThis.reads += 1;
      if (globalThis.hold === reads) {
        globalThis.inject = put;
        globalThis.release = send;
        return undefined;
      }
    }
    const read = () => Object.values(JSON.parse(call).Parts ?? {})[0]?.read;
    if (globalThis.before && call.includes(before[0])) {
      const extra = before[1].replace('READ', read());
      globalThis.before = null;
      put(extra);
    }
    if (globalThis.drops > 0 && call.startsWith('{"Parts":{"next"')) {
      globalThis.drops -= 1;
      put(`{"Parts":{"drop":{"read":${read()}}}}`);
    }
    return send();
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
  // Antes de sair desta página: as fichas que faltam vêm logo depois da importação.
  await until('as fichas pedidas', 'globalThis.hasFetched', 60_000);
  await sleep(1000);
  await until('os locais', 'ui.shelves()', 60_000);
  await has('o resumo leva à coleção', '20.003 cartas · 1 proxy');
  await has('as sem edição são contadas', '19.997 itens sem edição definida');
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
  expect('as cartas do local', 'Cancel,Choque,Opt', await run('ui.names().sort().join()'));
  await has('a etiqueta com o nome dela', 'Meu combo');
  await press('Só para troca');
  await until('só as de troca', `ui.names().sort().join() === 'Choque,Opt'`);
  await has('o que se achou, com as proxies à parte', 'Encontradas: 4 cartas · 1 proxy');
  await press('Limpar filtros');
  await until('as três de volta', 'ui.names().length === 3');

  const asks = (id) => `images.some((src) => src.includes('${id}'))`;
  await until('a imagem da carta com ficha', asks(idOf('Opt')), 60_000);
  await until('o enfeite no lugar da imagem que não veio', `ui.line('Opt').querySelector('.card-thumb.empty')`);
  await run(`ui.touch('Choque')`);
  await until('a carta sem ficha aberta', `ui.viewed() === 'Choque'`);
  await sleep(400);
  expect('sem ficha, nenhuma imagem é pedida', false, await run(asks(UNKNOWN)));
  const close = async () => {
    await send('Input.dispatchKeyEvent', { type: 'rawKeyDown', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
    await until('a carta fechada', '!ui.isOpen()');
  };
  await close();

  const spoken = await run(`ui.line('Cancel').querySelector('.card-open').getAttribute('aria-label')`);
  expect('a linha diz o acabamento comum e a condição NM', true, spoken.includes('Comum, NM'));
  const metrics = { height: 844, deviceScaleFactor: 2.75, mobile: true };
  await send('Emulation.setDeviceMetricsOverride', { ...metrics, width: 360 });
  for (const scale of [1, 1.3, 2]) {
    await run(`ui.letters(${scale})`);
    await sleep(400);
    expect(`as marcas a 360 px com letra ${scale}`, 'Etched,DMG,Proxy,Troca', await run(`ui.marks('Choque')`));
    expect(`nenhuma marca cortada com letra ${scale}`, '', await run(`ui.cut('Choque')`));
    expect(`uma altura só com letra ${scale}`, 1, await run('ui.heights()'));
  }
  await run('ui.letters(1)');
  await send('Emulation.setDeviceMetricsOverride', { ...metrics, width: 390 });

  const start = Date.now();
  await open('/colecao/todas');
  await listed();
  console.log(`a lista de ${LINES} linhas apareceu em ${Date.now() - start} ms, página incluída`);
  expect('só o que se vê está na página', true, (await run(`document.querySelectorAll('.line').length`)) < 60);
  await run('scrollTo(0, document.documentElement.scrollHeight)');
  await until('o fim da lista', `ui.names().includes('Zebra de casa') || ui.names().includes('Dragão Ancião ${String(LINES - 4).padStart(5, '0')}')`);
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
  await run(`ui.down(${place}); scrollBy(0, 150)`);
  await sleep(100);
  await run('scrollBy(0, -150)');
  await sleep(100);
  await run(`ui.tap(${place})`);
  await sleep(200);
  expect('nem o da lista que foi e voltou', false, await run('ui.isOpen()'));
  const name = await run(`ui.text(ui.row(${place}).querySelector('.card-name'))`);
  await run(`ui.down(${place}); ui.tap(${place})`);
  await until('a carta aberta', 'ui.isOpen()');
  expect('o toque parado abre a carta tocada', true, await run(`ui.text(document.querySelector('dialog[open]')).includes('${name}')`));
  await send('Input.dispatchKeyEvent', { type: 'rawKeyDown', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
  await until('o foco de volta na linha', `!ui.isOpen() && ui.focused() === '${place}'`);
  console.log('passou o foco de volta na linha');

  // Uma mudança entre as partes: a tela mostra o que leu e lê de novo, sem sair do lugar.
  const card = await run(`document.querySelector('.line').dataset.key`);
  const changeTo = (quantity) => JSON.stringify({ Collection: { set_quantity: { card, quantity } } });
  const change = changeTo(77);
  await open('/colecao');
  await until('os locais', 'ui.shelves()');
  await run(`globalThis.reads = 0; globalThis.before = ['"next"', ${JSON.stringify(change)}]; document.querySelector('.deck-tile a').click()`);
  await listed();
  await until('a segunda leitura', 'globalThis.reads === 2');
  await sleep(4000);
  expect('uma leitura a mais basta', 2, await run('globalThis.reads'));
  await until('a quantidade nova', `ui.has('20.079 cartas') || ui.has('77')`);

  // Outra leitura tomou o lugar desta: começa de novo, sem dizer nada.
  await open('/colecao');
  await until('os locais', 'ui.shelves()');
  await run(`globalThis.reads = 0; globalThis.before = ['"next"', '{"Parts":{"drop":{"read":READ}}}']; document.querySelector('.deck-tile a').click()`);
  await listed();
  expect('a leitura largada recomeça', 2, await run('globalThis.reads'));

  // A primeira leitura chega velha, e a segunda fica presa: o que se põe antes dela entra no
  // banco com a pessoa já na lista.
  const openHeld = async (quantity) => {
    await open('/colecao');
    await until('os locais', 'ui.shelves()');
    await run(`globalThis.reads = 0; globalThis.hold = 2; globalThis.before = ['"next"', ${JSON.stringify(changeTo(quantity))}]; document.querySelector('.deck-tile a').click()`);
    await listed();
    await until('a segunda leitura presa', 'globalThis.release', 60_000);
  };
  const letGo = (call) => run(`inject(${JSON.stringify(JSON.stringify({ Collection: call }))}); release()`);

  await openHeld(78);
  await run('globalThis.drops = 4; release()');
  await has('a releitura que falha é dita', 'pode estar desatualizada');
  expect('e a lista continua', true, await run('ui.names().length > 10'));
  await press('Tentar de novo');
  await until('o aviso sair na leitura boa', `!ui.has('pode estar desatualizada')`, 60_000);
  console.log('passou o aviso sai na leitura boa');

  // A carta aberta sai da lista, porque já não passa no filtro.
  await openHeld(79);
  await press('Só para troca');
  await until('só as de troca', `ui.names().sort().join() === 'Choque,Opt'`);
  const traded = await run(`ui.line('Opt').dataset.key`);
  await run(`ui.touch('Opt')`);
  await until('a carta aberta', `ui.viewed() === 'Opt'`);
  await letGo({ set_for_trade: { cards: [traded], for_trade: false } });
  await until('a carta sair da lista', `ui.names().join() === 'Choque'`, 60_000);
  await sleep(400);
  expect('a carta aberta que saiu da lista continua', 'Opt', await run('ui.viewed()'));
  await run(`dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight' }))`);
  await until('andar passa à que ficou', `ui.viewed() === 'Choque'`);
  console.log('passou andar passa à que ficou');
  await close();

  // Só há incertas, e chega uma certa: elas continuam abertas, e a carta também.
  await openHeld(80);
  await run(`ui.search('zzz')`);
  await until('só as incertas', `ui.text(document.querySelector('.found')).startsWith('Podem servir ao filtro')`);
  const unsure = await run(`ui.names()[0]`);
  await run(`ui.touch('${unsure}')`);
  await until('a carta aberta', `ui.viewed() === '${unsure}'`);
  const added = { name: 'Zzz de teste', location: null, quantity: 1, finish: 'Nonfoil', condition: 'NearMint', proxy: false, for_trade: false, printing: null };
  await letGo({ add_card: { card: added } });
  await until('a carta certa', `ui.text(document.querySelector('.found')).startsWith('Encontradas: 1 carta')`, 60_000);
  await sleep(400);
  expect('a incerta aberta continua', unsure, await run('ui.viewed()'));
  expect('o trecho das incertas não fecha sozinho', 'true', await run(`document.querySelector('.unsure').getAttribute('aria-expanded')`));
  await close();

  // A carta aberta sai da coleção.
  await openHeld(81);
  await run(`ui.touch('Opt')`);
  await until('a carta aberta', `ui.viewed() === 'Opt'`);
  await letGo({ remove_cards: { cards: [traded] } });
  await until('fechar a que saiu da coleção', '!ui.isOpen()', 60_000);
  expect('ela não está mais na lista', false, await run(`ui.names().includes('Opt')`));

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
