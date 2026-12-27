// Prova da coleção, da tela ao banco de verdade: vazia, trazida de um backup de 20 mil linhas, os
// locais, a lista que só tem na página o que se vê, a busca sem acento, as setas, o toque com a
// lista em movimento, as marcas inteiras com a letra grande, a carta sem ficha, a mudança e a
// leitura largada no meio, as fichas que chegam com a lista aberta, a releitura que falha, a carta aberta que sai da lista ou da coleção, e a
// lista maior do que a página pode ter. O backup é inventado e feito na hora, e nada sai para a internet.
//
//   node tools/ci/collection.mjs <dist>
import { existsSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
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

// As da lista que se completa aos poucos. O id e o nome levam o mesmo número.
const numbered = (id) => id.match(/^a0000000-0000-4000-8000-(\d{12})$/)?.[1];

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

/** Um backup em que cada linha é de uma impressão, e nenhuma tem a ficha. */
function withoutData(lines) {
  const file = join(work, `mtgdecks-backup-${lines}.db`);
  if (existsSync(file)) return file;
  const db = new DatabaseSync(file);
  db.exec(readFileSync(SCHEMA, 'utf8'));
  db.exec(`PRAGMA user_version = 31;
    WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ${lines})
      INSERT INTO collection (name, match_key, scryfall_id, set_code, quantity, added_at)
      SELECT printf('Dragão Ancião %05d', i), 'dragao anciao ' || i, printf('a0000000-0000-4000-8000-%012d', i), 'xln', 1, i FROM n;`);
  db.close();
  return file;
}

/** Roda na página, no lugar do `fetch` do Scryfall: só conhece as cartas gravadas, pelo id. */
function fakeScryfall(cards) {
  const { fetch } = globalThis;
  const numbered = NUMBERED;
  const invented = (id) => {
    const number = numbered(id);
    const card = cards.find((card) => card.name === 'Opt' && card.lang === 'en');
    return number && { ...card, id, oracle_id: id.replace('a', 'b'), name: `Dragão Ancião ${number.slice(-5)}` };
  };
  globalThis.fetch = async (address, init) => {
    if (!String(address).startsWith('https://api.scryfall.com/')) return fetch(address, init);
    const identifiers = init?.body ? JSON.parse(init.body).identifiers : [];
    if (globalThis.isOffline) throw new TypeError('sem rede');
    const found = identifiers.map(({ id }) => invented(id) ?? cards.find((card) => card.id === id));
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
 * `images` guarda os endereços de imagem que a tela pediu. Enquanto `learns` for uma lista, os
 * lotes de fichas ficam nela, sem chegar ao banco. `times` tem a hora de cada leitura.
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
  globalThis.times = [];
  globalThis.tasks = [];
  new PerformanceObserver((list) => tasks.push(...list.getEntries())).observe({ type: 'longtask' });
  Worker.prototype.postMessage = function (...args) {
    const call = Array.isArray(args[0]) ? args[0][1] : '';
    // Um número que a página não usou: a resposta não é de ninguém.
    const put = (extra) => postMessage.call(this, [4_000_000_000, extra]);
    const send = () => postMessage.apply(this, args);
    if (call.startsWith('{"Parts":{"begin"')) {
      globalThis.reads += 1;
      globalThis.began = call;
      globalThis.onBegin?.();
      times.push(performance.now());
      if (globalThis.hold === reads) {
        globalThis.inject = put;
        globalThis.release = send;
        return undefined;
      }
    }
    // Do pedido à resposta, sem o que a página faz antes e depois.
    if (!this.isTimed) {
      this.isTimed = true;
      globalThis.asked = new Map();
      this.addEventListener('message', ({ data }) => {
        const one = Array.isArray(data) && asked.get(data[0]);
        if (one) {
          one.end ??= performance.now();
          one.reply = data[1];
        }
      }, { capture: true });
    }
    if (call.startsWith('{"Collection"')) {
      const what = call.match(/set_quantity|remove_cards|shelves/)?.[0];
      asked.set(args[0][0], { what, call, start: performance.now() });
      globalThis.askAgain = (text) => {
        const id = 4_000_000_001 + asked.size;
        asked.set(id, { what: 'de novo', start: performance.now() });
        postMessage.call(this, [id, text]);
        return id;
      };
    }
    if (globalThis.refuse && call.startsWith('{"Collection":{"set_quantity"')) {
      globalThis.refuse = false;
      this.dispatchEvent(new MessageEvent('message', { data: [args[0][0], '{"Err":"NoSpace"}'] }));
      return undefined;
    }
    if (globalThis.learns && call.startsWith('{"Known":{"learn"')) {
      learns.push(send);
      globalThis.learned = call;
      return undefined;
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
const script = `(${String(fakeScryfall).replace('NUMBERED', String(numbered))})(${JSON.stringify(cards)}); (${tools})(); (${meddle})();`;
const errors = [];
let hasRun = false;
let runs = 0;
let changes = 0;
let vanished = 0;
let typed = 0;
let undos = 0;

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

  // Só escrever o arquivo: o que a página fica parada entre o toque e o pedido ao navegador.
  await run(`HTMLAnchorElement.prototype.click = function () { globalThis.sentAt = performance.now(); }`);
  await run(`document.querySelector('[aria-label=Exportar]').click()`);
  await until('a janela de exportar', `document.querySelector('dialog[open] .file-said')`);
  const go = `[...document.querySelectorAll('dialog[open] button')].at(-1)`;
  for (const format of [0, 1, 2]) {
    await run(`(() => {
      const list = [...document.querySelectorAll('dialog[open] select')].at(-1);
      list.selectedIndex = ${format};
      list.dispatchEvent(new Event('change', { bubbles: true }));
    })()`);
    await until('as cartas a exportar', `/em 20\\.000 linhas/.test(ui.text(document.querySelector('.file-said'))) && ${go}.ariaDisabled !== 'true'`, 60_000);
    await run(`globalThis.sentAt = 0; globalThis.pressedAt = performance.now(); ${go}.click()`);
    await until('o arquivo', 'sentAt', 60_000);
    console.log(`  exportar ${LINES} linhas, formato ${format + 1}: a página parada por ${await run('Math.round(sentAt - pressedAt)')} ms`);
  }
  await run(`document.querySelector('dialog[open] .ghost').click()`);
  await until('a janela fechada', '!ui.isOpen()');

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

/** As fichas chegam da internet com a lista aberta. */
const arriving = (lines) => async (browser, origin) => {
  browser.listen((message) => {
    const error = errorIn(message);
    if (error && !error.includes('cards.scryfall.io')) errors.push(error);
  });
  const { run, until, send } = await openTab(browser, `${origin}/configuracoes`, script);
  await send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2.75, mobile: true });
  await send('Emulation.setFocusEmulationEnabled', { enabled: true });
  for (const area of ['Runtime', 'Log', 'Network']) await send(`${area}.enable`);
  await send('Network.setBlockedURLs', { urls: ['*cards.scryfall.io*'] });
  const expect = (what, wanted, found) => {
    if (wanted !== found) throw new Error(`${lines} linhas, ${what}:\n    esperava ${wanted}\n    veio     ${found}`);
    console.log(`passou com ${lines} linhas: ${what}`);
  };
  const press = async (label) => {
    const button = `[...document.querySelectorAll('dialog[open] button, dialog[open] a')].find((one) => ui.text(one).startsWith('${label}') && !one.disabled && one.ariaDisabled !== 'true')`;
    await until(`"${label}"`, button, 60_000);
    await run(`${button}.click()`);
  };
  /** O `run` só traz texto e número. */
  const look = async (expression) => JSON.parse(await run(`JSON.stringify(${expression})`));
  await run('globalThis.learns = []');
  const bring = `[...document.querySelectorAll('.menu-row')].find((row) => ui.text(row).startsWith('Trazer meus dados'))`;
  await until('o botão de trazer', bring);
  await run(`${bring}.click()`);
  await until('a janela', `ui.button('Escolher arquivo')`);
  const { result } = await send('Runtime.evaluate', { expression: `document.querySelector('[data-backup-field]')` });
  await send('DOM.setFileInputFiles', { files: [withoutData(lines)], objectId: result.objectId });
  await press('Trazer ');
  await press('Ver minha coleção');
  await until('os locais', 'ui.shelves()', 60_000);
  await until('o primeiro lote preso', 'learns.length === 1', 60_000);
  await run(`document.querySelector('.deck-tile a').click()`);
  await until('as linhas', `document.querySelector('.line')`, 60_000);
  await sleep(1000);
  expect('uma leitura ao abrir', 1, await run('reads'));

  /** Deixa um lote entrar, e espera o seguinte. */
  const learn = async () => {
    await run('learns.shift()()');
    await until('o lote seguinte', 'learns.length === 1', 60_000);
  };
  /** Espera a leitura `number`, com o que ela pôs na tela, e diz o que custou. */
  const reread = async (number) => {
    await run('tasks.length = 0');
    await until(`a leitura ${number}`, `reads === ${number}`, 60_000);
    const known = await run('globalThis.known ?? 0');
    await until('as fichas na tela', `ui.known() > ${known}`, 60_000);
    await sleep(1000);
    const { took, longest } = await look(`(() => {
      const took = tasks.map((task) => task.duration);
      globalThis.known = ui.known();
      return { took: took.reduce((sum, one) => sum + one, 0), longest: Math.max(0, ...took) };
    })()`);
    console.log(`  leitura ${number}: a página ocupada por ${Math.round(took)} ms, ${Math.round(longest)} ms de uma vez`);
  };
  // Quantas cartas já estão no trecho das que têm tipo.
  await run(`ui.known = () => {
    const title = [...document.querySelectorAll('.rule-label')].map(ui.text).find((title) => title.startsWith('Mágicas instantâneas'));
    return Number((title?.split(' · ')[1] ?? '0').replace(/\\D/g, ''));
  }`);

  // No meio da lista, com o foco na primeira linha à vista.
  await run('scrollTo(0, 60000)');
  await sleep(500);
  await run(`(() => {
    const line = [...document.querySelectorAll('.line')].find((line) => line.getBoundingClientRect().top > 110);
    line.querySelector('.card-open').focus({ preventScroll: true });
    globalThis.mine = line.dataset.key;
  })()`);
  const where = () => look(`(() => {
    const top = document.querySelector('.line[data-key="' + mine + '"]')?.getBoundingClientRect().top;
    return { top, isFocused: document.activeElement.closest('.line')?.dataset.key === mine };
  })()`);
  const before = await where();
  const isStill = async (what) => {
    const { top, isFocused } = await where();
    expect(`${what}, a mesma linha no mesmo lugar`, before.top, Math.abs(top - before.top) <= 2 ? before.top : top);
    expect(`${what}, o foco na mesma linha`, true, isFocused);
  };

  await learn();
  await reread(2);
  await isStill('com as fichas novas');

  // Com uma carta aberta, vários lotes dão uma leitura só.
  await run(`document.activeElement.click()`);
  await until('a carta aberta', 'ui.isOpen()');
  const viewed = await run('ui.viewed()');
  for (let batch = 0; batch < 3; batch += 1) await learn();
  await reread(3);
  expect('a carta ampliada não troca', viewed, await run('ui.viewed()'));
  await send('Input.dispatchKeyEvent', { type: 'rawKeyDown', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
  await until('a carta fechada', '!ui.isOpen()');
  await sleep(300);
  await isStill('com a carta fechada');

  await sleep(15_000);
  expect('sem ficha nova, nenhuma leitura', 3, await run('reads'));

  // A internet cai depois de mais um lote: a busca acaba, e a lista se lê uma última vez.
  await run('globalThis.isOffline = true; learns.shift()()');
  const end = Date.now();
  await reread(4);
  console.log(`  a última veio em ${Date.now() - end} ms`);
  await sleep(12_000);
  expect('acabou a busca, e não se lê mais', 4, await run('reads'));
  await isStill('no fim');
  const gaps = await look('times.slice(1).map((time, at) => Math.round(time - times[at]))');
  expect('entre as leituras do meio, dez segundos ou mais', true, gaps.slice(0, 2).every((gap) => gap >= 10_000));
  console.log(`  entre uma leitura e outra: ${gaps.join(', ')} ms`);
  runs += 1;
};

/** Desfaz no banco de verdade: cada linha volta com tudo o que tinha. */
const undoing = async (browser, origin) => {
  browser.listen((message) => {
    const error = errorIn(message);
    // O desfazer recusado de propósito também vai para o console.
    if (error && !error.includes('cards.scryfall.io') && !error.includes('não dá mais para desfazer')) errors.push(error);
  });
  const { run, until, send } = await openTab(browser, `${origin}/configuracoes`, script);
  await send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2.75, mobile: true });
  await send('Emulation.setFocusEmulationEnabled', { enabled: true });
  for (const area of ['Runtime', 'Log', 'Network']) await send(`${area}.enable`);
  await send('Network.setBlockedURLs', { urls: ['*cards.scryfall.io*'] });
  const expect = (what, wanted, found) => {
    if (wanted !== found) throw new Error(`desfazer, ${what}:\n    esperava ${wanted}\n    veio     ${found}`);
    console.log(`passou desfazer, ${what}`);
  };
  const press = async (label) => {
    const button = `[...document.querySelectorAll(document.querySelector('dialog[open]') ? 'dialog[open] :is(button, a)' : 'button')].findLast((one) => ui.text(one).startsWith('${label}') && !one.disabled && one.ariaDisabled !== 'true')`;
    await until(`"${label}"`, button, 60_000);
    await run(`${button}.click()`);
  };
  const bring = `[...document.querySelectorAll('.menu-row')].find((row) => ui.text(row).startsWith('Trazer meus dados'))`;
  await until('o botão de trazer', bring);
  await run(`${bring}.click()`);
  await until('a janela', `ui.button('Escolher arquivo')`);
  const { result } = await send('Runtime.evaluate', { expression: `document.querySelector('[data-backup-field]')` });
  await send('DOM.setFileInputFiles', { files: [file], objectId: result.objectId });
  await press('Trazer ');
  await press('Ver minha coleção');
  const enter = async () => {
    const shelf = `[...document.querySelectorAll('.deck-tile a')].find((one) => ui.text(one).includes('Fichário azul'))`;
    await until('o local', shelf, 60_000);
    await run(`${shelf}.click()`);
    await until('as três linhas', `document.querySelectorAll('.line').length === 3`, 60_000);
  };
  await enter();
  // As fichas de duas delas ainda podem chegar.
  await sleep(12_000);
  const lines = `[...document.querySelectorAll('.line')].map((line) => line.dataset.key + ' ' + line.querySelector('.card-open').ariaLabel + ' ' + ui.text(line)).sort().join('\\n')`;
  const before = await run(lines);
  // As mesmas linhas, como o banco as tem: a tela não mostra a etiqueta nem a data.
  const bank = async () => {
    await run(`globalThis.last = askAgain(began.replace(/"read":\\d+/, '"read":3999999999'))`);
    await until('as linhas do banco', 'asked.get(last).reply', 60_000);
    return run(`(() => {
      const { Ok: { cards, has_more } } = JSON.parse(asked.get(last).reply);
      return has_more ? 'veio só uma parte' : cards.map((card) => JSON.stringify(card)).sort().join('\\n');
    })()`);
  };
  const kept = await bank();
  for (const part of ['u:meu-combo', 'added_at', 'Etched', 'Damaged']) {
    expect(`o banco traz ${part}`, true, kept.includes(part));
  }
  const bar = `ui.text(document.querySelector('.undo-bar'))`;
  const isBack = async (what) => {
    await press('Desfazer');
    await until(`${what}: desfeito`, `${bar}.startsWith('Desfeito')`, 60_000);
    await sleep(300);
    expect(`${what}: as linhas voltam iguais`, before, await run(lines));
    expect(`${what}: e no banco também, com etiqueta e data`, kept, await bank());
  };
  const pickAll = async () => {
    await press('Selecionar várias');
    await press('Todas');
  };
  await pickAll();
  await press('Mover');
  await press('Caixa vazia');
  await until('nenhuma linha', `!document.querySelector('.line')`, 60_000);
  await isBack('mover todas');
  await pickAll();
  await press('Mover');
  await press('Caixa vazia');
  await until('nenhuma linha', `!document.querySelector('.line')`, 60_000);
  // Dois toques seguidos no botão desfazem uma vez só.
  await run(`(() => { const button = ui.button('Desfazer'); button.click(); button.click(); ui.button('Desfazer')?.click(); })()`);
  await until('desfeito', `${bar}.startsWith('Desfeito')`, 60_000);
  await sleep(1000);
  expect('dois toques: nenhuma recusa', false, await run(`!!document.querySelector('dialog[open]')`));
  expect('dois toques: as linhas do banco', kept, await bank());
  await pickAll();
  await press('Remover');
  await until('nenhuma linha', `!document.querySelector('.line')`, 60_000);
  await isBack('remover todas');
  await run(`ui.touch('Opt')`);
  await press('Mover');
  await run(`[...document.querySelectorAll('dialog[open] .stepper button')][0].click()`);
  await press('Caixa vazia');
  await until('três cópias', `${bar}.includes('Caixa vazia')`, 60_000);
  await press('Desfazer');
  await until('a parte desfeita', `${bar}.startsWith('Desfeito')`, 60_000);
  await press('Fechar');
  await until('a carta fechada', '!ui.isOpen()');
  expect('mover parte: as linhas voltam iguais', before, await run(lines));
  expect('mover parte: e no banco também, com etiqueta e data', kept, await bank());

  // A linha muda por fora depois da mudança: desfazer apagaria a outra.
  await run(`ui.line('Opt').querySelector('.card-quantity').click()`);
  await until('os sinais', `document.querySelector('.line-steps')`);
  await run(`document.querySelector('[aria-label="Uma a mais"]').click()`);
  await until('gravou', `${bar}.includes('para 5')`, 60_000);
  await run(`globalThis.last = askAgain([...asked.values()].findLast((one) => one.what === 'set_quantity').call.replace(/("quantity":)\\d+/, '$19'))`);
  await until('a mudança por fora', 'asked.get(last).end', 60_000);
  await press('Desfazer');
  await until('a recusa', `ui.text(document.querySelector('dialog[open]')).includes('Não dá mais para desfazer')`, 60_000);
  expect('a recusa não oferece repetir', false, await run(`ui.text(document.querySelector('dialog[open]')).includes('Tentar de novo')`));
  await press('Fechar');
  await until('o que há no banco', `ui.text(ui.line('Opt').querySelector('.card-line')).includes('Opt') && document.querySelector('.line-steps input, .card-quantity') && [...document.querySelectorAll('.line-steps input')].every((one) => one.value === '9')`, 60_000);
  expect('o botão sai da barra', false, await run(`${bar}.includes('Desfazer')`));
  undos += 1;
};

/**
 * As fichas chegam para todas as linhas do trecho: ele sai da página, e o foco vai com a linha. Com
 * `isFar`, ela vai para longe da vista, onde as linhas não se desenham.
 */
const vanishing = (lines, isFar) => async (browser, origin) => {
  const { run, until, send } = await openTab(browser, `${origin}/configuracoes`, script);
  await send('Emulation.setFocusEmulationEnabled', { enabled: true });
  await send('Network.enable');
  await send('Network.setBlockedURLs', { urls: ['*cards.scryfall.io*'] });
  await run('globalThis.learns = []');
  const bring = `[...document.querySelectorAll('.menu-row')].find((row) => ui.text(row).startsWith('Trazer meus dados'))`;
  await until('o botão de trazer', bring);
  await run(`${bring}.click()`);
  await until('a janela', `ui.button('Escolher arquivo')`);
  const { result } = await send('Runtime.evaluate', { expression: `document.querySelector('[data-backup-field]')` });
  await send('DOM.setFileInputFiles', { files: [withoutData(lines)], objectId: result.objectId });
  for (const label of ['Trazer ', 'Ver minha coleção']) {
    const button = `[...document.querySelectorAll('dialog[open] button, dialog[open] a')].find((one) => ui.text(one).startsWith('${label}') && !one.disabled && one.ariaDisabled !== 'true')`;
    await until(`"${label}"`, button, 60_000);
    await run(`${button}.click()`);
  }
  await until('os locais', 'ui.shelves()', 60_000);
  await run(`document.querySelector('.deck-tile a').click()`);
  await until('as linhas', `document.querySelectorAll('.line').length > 2`, 60_000);
  await until('as fichas presas', 'learns.length', 60_000);
  await sleep(500);
  if (isFar) {
    // As primeiras 75 passam ao outro trecho, e as últimas ficam.
    await run('learns.shift()()');
    await until('os dois trechos e o lote seguinte', `document.querySelectorAll('.lines').length === 2 && learns.length`, 60_000);
    await run(`scrollTo(0, document.documentElement.scrollHeight)`);
    await sleep(500);
  }
  const title = `[...document.querySelectorAll('.lines')].at(-1).dataset.list`;
  const before = await run(title);
  await run(`(() => {
    const line = [...document.querySelectorAll('.line')].at(-1);
    globalThis.mine = line.dataset.key;
    line.querySelector('.card-open').focus();
    ${isFar ? 'scrollTo(0, 0);' : ''}
    learns.shift()();
  })()`);
  if (isFar) await sleep(500);
  await until('o outro trecho', `document.querySelector('.lines') && ${title} !== '${before}'`, 60_000);
  await sleep(1000);
  const where = await run(`document.activeElement.closest('.line')?.dataset.key === mine || document.activeElement.tagName`);
  if (where !== true) throw new Error(`o trecho que sai leva o foco: ficou em ${where}`);
  console.log(`passou: o trecho sai, e o foco vai com a linha${isFar ? ', para longe da vista' : ''}`);
  vanished += 1;
};

/**
 * As fichas chegam com o campo aberto. Elas não mudam número nenhum: o que se escreve fica no campo
 * quando a linha se desenha de novo, e vale ao sair dele, também com a leitura a caminho.
 */
const typing = async (browser, origin) => {
  const { run, until, send } = await openTab(browser, `${origin}/configuracoes`, script);
  await send('Emulation.setFocusEmulationEnabled', { enabled: true });
  await send('Network.enable');
  await send('Network.setBlockedURLs', { urls: ['*cards.scryfall.io*'] });
  await run('globalThis.learns = []');
  const bring = `[...document.querySelectorAll('.menu-row')].find((row) => ui.text(row).startsWith('Trazer meus dados'))`;
  await until('o botão de trazer', bring);
  await run(`${bring}.click()`);
  await until('a janela', `ui.button('Escolher arquivo')`);
  const { result } = await send('Runtime.evaluate', { expression: `document.querySelector('[data-backup-field]')` });
  await send('DOM.setFileInputFiles', { files: [withoutData(3)], objectId: result.objectId });
  for (const label of ['Trazer ', 'Ver minha coleção']) {
    const button = `[...document.querySelectorAll('dialog[open] button, dialog[open] a')].find((one) => ui.text(one).startsWith('${label}') && !one.disabled && one.ariaDisabled !== 'true')`;
    await until(`"${label}"`, button, 60_000);
    await run(`${button}.click()`);
  }
  await until('os locais', 'ui.shelves()', 60_000);
  await run(`document.querySelector('.deck-tile a').click()`);
  await until('as fichas presas', `document.querySelectorAll('.line').length === 3 && learns.length`, 60_000);
  await sleep(500);
  const title = `document.querySelector('.lines').dataset.list`;
  const before = await run(title);
  await run(`(() => {
    const line = [...document.querySelectorAll('.line')].at(-1);
    globalThis.mine = line.dataset.key;
    globalThis.field = () => document.querySelector('.line[data-key="' + mine + '"] .line-steps input');
    line.querySelector('.card-quantity').click();
  })()`);
  await until('o campo', 'field()');
  await run(`(() => {
    field().focus();
    field().select();
    document.execCommand('insertText', false, '1');
    globalThis.release = null;
    globalThis.hold = reads + 1;
    learns.shift()();
  })()`);
  await until('a leitura presa', 'release', 60_000);
  await sleep(300);
  const isStopped = await run(`document.querySelector('.line-steps button').ariaDisabled === 'true'`);
  await run('release()');
  await until('o outro trecho', `document.querySelector('.lines') && ${title} !== '${before}'`, 60_000);
  await sleep(1000);
  const expect = (what, wanted, found) => {
    if (wanted !== found) throw new Error(`fichas com o campo aberto, ${what}: esperava ${wanted}, veio ${found}`);
  };
  expect('os botões parados', false, isStopped);
  expect('o que se escrevia', '1', await run('field()?.value'));
  expect('o foco', true, await run('document.activeElement === field()'));
  await run(`document.execCommand('insertText', false, '2'); field().blur()`);
  await sleep(300);
  await run(`field().dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }))`);
  await until('a barra', `ui.text(document.querySelector('.undo-bar')).includes('para 12')`, 10_000);
  typed += 1;
  console.log('passou: as fichas chegam, e o que se escreve continua no campo e vale');
};

/** Muda a coleção grande pela tela, e diz quanto cada toque custa. */
const changing = (lines, hasData) => async (browser, origin) => {
  browser.listen((message) => {
    const error = errorIn(message);
    if (error && !/cards\.scryfall\.io|Não consegui mudar/.test(error)) errors.push(error);
  });
  const { run, until, send } = await openTab(browser, `${origin}/configuracoes`, script);
  await send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2.75, mobile: true });
  await send('Emulation.setFocusEmulationEnabled', { enabled: true });
  for (const area of ['Runtime', 'Log', 'Network']) await send(`${area}.enable`);
  await send('Network.setBlockedURLs', { urls: ['*cards.scryfall.io*'] });
  const told = `${lines} linhas ${hasData ? 'com' : 'sem'} fichas`;
  const expect = (what, wanted, found) => {
    if (wanted !== found) throw new Error(`mudar com ${told}, ${what}:\n    esperava ${wanted}\n    veio     ${found}`);
    console.log(`passou com ${told}: ${what}`);
  };
  // As fichas ficam presas: nenhuma leitura entra na conta.
  await run('globalThis.learns = []');
  const bring = `[...document.querySelectorAll('.menu-row')].find((row) => ui.text(row).startsWith('Trazer meus dados'))`;
  await until('o botão de trazer', bring);
  await run(`${bring}.click()`);
  await until('a janela', `ui.button('Escolher arquivo')`);
  const { result } = await send('Runtime.evaluate', { expression: `document.querySelector('[data-backup-field]')` });
  await send('DOM.setFileInputFiles', { files: [withoutData(lines)], objectId: result.objectId });
  for (const label of ['Trazer ', 'Ver minha coleção']) {
    const button = `[...document.querySelectorAll('dialog[open] button, dialog[open] a')].find((one) => ui.text(one).startsWith('${label}') && !one.disabled && one.ariaDisabled !== 'true')`;
    await until(`"${label}"`, button, 60_000);
    await run(`${button}.click()`);
  }
  await until('os locais', 'ui.shelves()', 60_000);
  await run(`document.querySelector('.deck-tile a').click()`);
  await until('as linhas', `document.querySelector('.line')`, 60_000);
  if (hasData) {
    // As fichas de todas, de uma vez, como o primeiro lote as traz.
    await until('o primeiro lote', 'learns.length', 60_000);
    await run(`(() => {
      const call = JSON.parse(learned);
      const [one] = call.Known.learn.printings;
      const id = (at) => 'a0000000-0000-4000-8000-' + String(at + 1).padStart(12, '0');
      const card = (_, at) => ({ ...one, printing: { ...one.printing, id: id(at), oracle_id: id(at).replace('a', 'b'), name: 'Dragão Ancião ' + String(at + 1).padStart(5, '0') } });
      call.Known.learn = { printings: Array.from({ length: ${lines} }, card), unknown: [] };
      globalThis.last = askAgain(JSON.stringify(call));
    })()`);
    await until('todas as fichas', 'asked.get(last).end', 60_000);
    expect('o banco aceita as fichas', '{"Ok":null}', await run('asked.get(last).reply'));
    await run('globalThis.isOld = true; location.reload()');
    await until('a página de novo', `!globalThis.isOld && document.querySelector('.line')`, 60_000);
    await run('globalThis.learns = []');
  }
  await sleep(1500);
  await run('scrollTo(0, 60000)');
  await sleep(500);
  await run(`(() => {
    const line = [...document.querySelectorAll('.line')].find((line) => line.getBoundingClientRect().top > 200);
    globalThis.mine = line.dataset.key;
    globalThis.myLine = () => document.querySelector('.line[data-key="' + mine + '"]');
    globalThis.labeled = (label) => [...document.querySelectorAll('[aria-label="' + label + '"]')].find((one) => one.closest('.line'));
    line.querySelector('.card-quantity').click();
  })()`);
  await until('os sinais', `labeled('Uma a mais')`);
  const place = () => run('Math.round(myLine().getBoundingClientRect().top)');
  const top = await place();
  const reads = await run('reads');
  /** Do toque até a tela dizer que gravou. */
  const cost = async (what, tap, done) => {
    await run(`(() => {
      tasks.length = 0;
      globalThis.took = null;
      globalThis.from = asked.size;
      const start = performance.now();
      ${tap};
      const look = () => (${done}) ? globalThis.took = performance.now() - start : requestAnimationFrame(look);
      requestAnimationFrame(look);
    })()`);
    await until(what, 'took !== null', 60_000);
    await sleep(600);
    const { bank, took, busy, longest } = JSON.parse(await run(`(() => {
      const each = tasks.map((task) => task.duration);
      const bank = [...asked.values()].slice(from).map(({ start, end }) => Math.round(end - start));
      return JSON.stringify({ bank, took, busy: each.reduce((sum, one) => sum + one, 0), longest: Math.max(0, ...each) });
    })()`));
    console.log(`  ${told}, ${what}: ${Math.round(took)} ms até a tela dizer; pedidos ao banco: ${bank.join(' + ')} ms; página ocupada por ${Math.round(busy)} ms, ${Math.round(longest)} ms de uma vez`);
  };
  const bar = `ui.text(document.querySelector('.undo-bar'))`;
  await cost('uma a mais', `labeled('Uma a mais').click()`, `${bar}.includes('de 1 para 2')`);
  await cost('cinco toques seguidos', `for (let tap = 0; tap < 5; tap += 1) labeled('Uma a mais').click()`, `${bar}.includes('para 7')`);
  const now = await place();
  expect('a linha não sai do lugar', top, Math.abs(now - top) <= 2 ? top : now);
  const field = `labeled('Quantidade').matches('input') ? labeled('Quantidade') : labeled('Quantidade').querySelector('input')`;
  await cost('tirar a linha', `const field = ${field}; field.focus({ preventScroll: true }); field.value = '0'; field.dispatchEvent(new Event('input', { bubbles: true })); field.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }))`, `${bar}.includes('fora da coleção')`);
  expect('a linha saiu', false, await run('!!myLine()'));
  // De que é feito o tempo do pedido: a ida e a volta, com uma carta que não existe, e as contagens.
  const spend = async (what, text) => {
    const each = [];
    for (let time = 0; time < 5; time += 1) {
      await run(`globalThis.last = askAgain(${text})`);
      await until(what, 'asked.get(last).end', 60_000);
      each.push(Math.round(await run('asked.get(last).end - asked.get(last).start')));
    }
    console.log(`  ${told}, ${what}: ${each.join(', ')} ms`);
  };
  const call = (what) => `[...asked.values()].findLast((one) => one.what === '${what}').call`;
  await spend('só a ida e a volta', `${call('set_quantity')}.replace(/("card":")[^"]*/, '$1nenhuma')`);
  await spend('só as contagens', call('shelves'));
  // As três mudanças se desfazem de uma vez.
  await run(`ui.button('Desfazer').click()`);
  await until('desfeito', `${bar}.startsWith('Desfeito')`, 60_000);
  await sleep(300);
  expect('desfeito, a linha volta ao número do começo', '1', await run(`myLine().querySelector('.line-steps input')?.value ?? ui.text(myLine().querySelector('.card-quantity'))`));
  expect('nenhuma leitura por causa das mudanças', reads, await run('reads'));
  // Repetir lê a coleção inteira antes de gravar.
  await run(`myLine().querySelector('button.card-quantity')?.click()`);
  await until('os sinais', `labeled('Uma a mais')`);
  await run(`globalThis.refuse = true; labeled('Uma a mais').click()`);
  await until('a falha', `ui.button('Tentar de novo')`, 60_000);
  await sleep(3000);
  await cost('repetir a que falhou', `ui.button('Tentar de novo').click()`, `${bar}.includes('de 1 para 2')`);
  await run(`ui.button('Desfazer').click()`);
  await until('desfeito', `${bar}.startsWith('Desfeito')`, 60_000);
  await sleep(3000);
  // Uma mudança no meio de uma leitura, que já tem a linha de antes: ela não volta atrás. Até 5
  // mil linhas a leitura vem de uma vez, e não há meio.
  if (lines > 5_000 && !hasData) {
    const reads = await run('reads');
    await run(`myLine().querySelector('button.card-quantity')?.click()`);
    await until('os sinais', `labeled('Uma a mais')`);
    await run(`(() => {
      // Uns quadros atrasam, como num aparelho ocupado: a linha se desenha antes ou depois de o
      // foco a procurar.
      const frame = requestAnimationFrame.bind(globalThis);
      globalThis.requestAnimationFrame = (then) => {
        let left = Math.floor(Math.random() * 4);
        const wait = (time) => (left-- > 0 ? frame(wait) : then(time));
        return frame(wait);
      };
      globalThis.seen = [];
      const watch = () => {
        // Com as fichas a linha troca de trecho, e se desenha de novo no quadro seguinte.
        const now = myLine()?.querySelector('.line-steps input')?.value;
        if (now && seen.at(-1) !== now) seen.push(now);
        requestAnimationFrame(watch);
      };
      watch();
      globalThis.onBegin = () => {
        globalThis.onBegin = null;
        setTimeout(() => {
          labeled('Uma a mais').focus({ preventScroll: true });
          labeled('Uma a mais').click();
        });
      };
      learns.shift()();
    })()`);
    // A leitura que ficou velha no meio se repete.
    await until('a leitura velha e a seguinte', `reads >= ${reads + 2}`, 60_000);
    await sleep(4000);
    expect('a leitura velha não desfaz a mudança', '1,2', await run('seen.join()'));
    expect('o foco continua na linha', true, await run('!!myLine()?.contains(document.activeElement)'));
  }
  changes += 1;
};

try {
  await withChrome(process.argv[2] ?? 'dist', prove);
  for (const lines of [4_000, LINES]) await withChrome(process.argv[2] ?? 'dist', arriving(lines));
  await withChrome(process.argv[2] ?? 'dist', undoing);
  await withChrome(process.argv[2] ?? 'dist', vanishing(3, false));
  await withChrome(process.argv[2] ?? 'dist', vanishing(150, true));
  await withChrome(process.argv[2] ?? 'dist', typing);
  for (const lines of [4_000, LINES]) {
    for (const hasData of [false, true]) await withChrome(process.argv[2] ?? 'dist', changing(lines, hasData));
  }
  if (runs !== 2) throw new Error('as fichas não foram provadas');
  if (vanished !== 2) throw new Error('o trecho que sai não foi provado');
  if (typed !== 1) throw new Error('o campo aberto não foi provado');
  if (undos !== 1) throw new Error('o desfazer não foi provado');
  if (changes !== 4) throw new Error('as mudanças não foram provadas');
  if (!hasRun) throw new Error('não rodou');
  if (errors.length) throw new Error(`erros no console: ${errors.join('; ')}`);
} catch (error) {
  console.log(`FALHOU ${error.message}`);
  process.exitCode = 1;
}
