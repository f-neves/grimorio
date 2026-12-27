// O que os roteiros de mudar, de editar e de pôr cartas na coleção têm em comum: o arquivo inventado,
// as linhas do banco, o dedo do Android, a tela do local e a morte no meio da gravação.
//
// Quem toca é o dedo do Android (`input`), no ponto da tela em que o botão está. Depois de cada
// mudança, as linhas são lidas do arquivo do banco, e não só da tela.
//
// Matar o processo não é cortar a energia: o que o Android ainda não pôs no disco sobrevive a esta
// prova, e não a uma queda de energia.
import { existsSync, readFileSync, rmSync } from 'node:fs';
import { DatabaseSync } from 'node:sqlite';
import { sleep } from './chrome.mjs';
import * as device from './app-device.mjs';
import * as files from './app-files.mjs';

const { back, click, dialogs, pid, run, shell, shot, start, stop, until } = device;

/** Os locais, na ordem da tela. */
export const HOME = 'Fichário';
export const SHELF = 'Caixa da estante';
export const EMPTY = 'Caixa vazia';
export const BIG = 'Caixa grande';
export const OTHER = 'Outra caixa grande';
export const PLACES = [HOME, SHELF, EMPTY, BIG, OTHER];
/** As linhas da "Caixa grande". */
export const MANY = 1_200;

// --- O arquivo ---

export const nameOf = (i) => `Carta ${String(i).padStart(4, '0')}`;
/** O arquivo de backup inventado. `fill` põe as cartas: o número, o local e o que foge do comum. */
export function makeFile(file, fill, places = PLACES) {
  const db = new DatabaseSync(files.local(file));
  db.exec(readFileSync(new URL('../../crates/grimorio-store/tests/backup-antigo/esquema.sql', import.meta.url), 'utf8'));
  db.exec(`PRAGMA user_version = 31;
    INSERT INTO decks (id, name, created_at) VALUES (1, 'Azul', 2);
    INSERT INTO deck_cards (deck_id, name, scryfall_id, quantity, added_at) VALUES (1, 'Opt', NULL, 1, 5);
    BEGIN;`);
  places.forEach((name, at) => db.prepare('INSERT INTO locations (id, name, created_at, sort_order) VALUES (?, ?, 1, ?)').run(at + 1, name, at));
  const insert = db.prepare(`INSERT INTO collection
    (name, match_key, scryfall_id, set_code, collector_number, finish, condition, quantity, location_id, proxy, for_trade, tags, tags_src, added_at)
    VALUES (?, ?, ?, 'tst', ?, ?, ?, ?, ?, ?, ?, ?, 'manual', ?)`);
  const add = (i, place, { quantity = 1 + (i % 3), finish = 'nonfoil', condition = 'NM', proxy = 0, trade = 0, tags = null, day = i, name = nameOf(i) } = {}) => {
    const id = `${String(i).padStart(8, '0')}-0000-4000-8000-000000000000`;
    insert.run(name, name.toLowerCase(), id, String(i), finish, condition, quantity, place === null ? null : places.indexOf(place) + 1, proxy, trade, tags, 1_700_000_000_000 + day * 1_000);
  };
  fill(add);
  db.exec('COMMIT');
  db.close();
}

// --- O banco ---

let copied = 0;
/** As linhas vivas de uma cópia do banco. */
function rowsOf(db) {
  return db.prepare(`SELECT c.id, l.name AS place, c.name, c.printing_id, c.oracle_id, c.finish, c.condition, c.proxy, c.quantity, c.for_trade, c.tags, c.added_at
    FROM collection c LEFT JOIN locations l ON l.id = c.location_id WHERE c.deleted_at IS NULL ORDER BY c.id`).all().map((row) => ({ ...row }));
}
/**
 * Copia o arquivo do banco e lê as linhas. Diz se havia uma transação aberta, que é o diário valendo,
 * e se ela já tinha escrito uma parte no arquivo.
 */
export function bank() {
  const name = `banco-${(copied += 1)}`;
  const db = device.copyDatabase(name);
  const file = device.at(`${name}.db`);
  const before = readFileSync(file);
  const journal = existsSync(`${file}-journal`) ? readFileSync(`${file}-journal`) : [];
  // O SQLite só usa o diário que começa por este byte: antes de valer, e depois do fim, ele é zero.
  const isOpen = journal[0] === 0xd9;
  device.isWhole(db);
  const rows = rowsOf(db);
  // Na ordem da tela.
  const places = db.prepare('SELECT id, name FROM locations WHERE deleted_at IS NULL ORDER BY sort_order, created_at DESC, id').all().map((place) => ({ ...place }));
  db.close();
  const isTorn = !before.equals(readFileSync(file));
  for (const end of ['', '-journal']) rmSync(file + end, { force: true });
  return { rows, places, isOpen, isTorn };
}
export const NEW = 'nova';
/** Os dois têm as mesmas linhas. A que nasceu depois de `before` não tem id conhecido. */
export function sameRows(what, found, expected, before = expected) {
  const known = new Set(before.map(({ id }) => id));
  const texts = (rows) => rows.map((row) => JSON.stringify({ ...row, id: known.has(row.id) ? row.id : NEW })).sort();
  const [one, other] = [texts(found), texts(expected)];
  const extra = one.filter((row) => !other.includes(row));
  const missing = other.filter((row) => !one.includes(row));
  if (extra.length || missing.length || one.length !== other.length) {
    throw new Error(`${what}: o banco tem ${one.length} linhas, e devia ter ${other.length}; a mais: ${extra.slice(0, 3).join(' ') || 'nada'}; a menos: ${missing.slice(0, 3).join(' ') || 'nada'}`);
  }
}
export const namesOf = (places) => places.map(({ name }) => name);
/** Os locais do banco são estes, nesta ordem. */
export const samePlaces = (what, places, names) => same(`${what}, os locais do banco`, namesOf(places).join(' | '), names.join(' | '));
const isSameRows = (...args) => {
  try {
    sameRows('', ...args);
    return true;
  } catch {
    return false;
  }
};
export const rowIn = (rows, place, name) => {
  const found = rows.find((row) => row.place === place && row.name === name);
  if (!found) throw new Error(`o banco não tem "${name}" em "${place}"`);
  return found;
};
/** As linhas depois de mudar uma. `null` a tira. */
export const withRow = (rows, { id }, change) => rows.flatMap((row) => (row.id !== id ? [row] : change ? [{ ...row, ...change }] : []));
/** Todas de um lugar em outro, sem nenhuma igual lá. */
export const withMoved = (rows, from, to) => rows.map((row) => (row.place === from ? { ...row, place: to } : row));

export const grouped = (count) => String(count).replace(/\B(?=(\d{3})+$)/g, '.');
export const counted = (count, one, many) => `${grouped(count)} ${count === 1 ? one : many}`;
/** Os números de um lugar, como a tela os escreve. Sem lugar, os da coleção inteira. */
export function numbers(rows, place) {
  const here = place === undefined ? rows : rows.filter((row) => row.place === place);
  const sum = (proxy) => here.filter((row) => row.proxy === proxy).reduce((total, { quantity }) => total + quantity, 0);
  const [copies, proxies] = [sum(0), sum(1)];
  const cards = new Set(here.filter(({ proxy }) => !proxy).map(({ name }) => name)).size;
  const totals = copies + proxies ? counted(copies, 'carta', 'cartas') + (proxies ? ` · ${counted(proxies, 'proxy', 'proxies')}` : '') : 'Vazio';
  return { totals, different: counted(cards, 'carta diferente', 'cartas diferentes') };
}

// --- O dedo ---

/** Do ponto da página, em px do CSS, para o da tela do aparelho. */
export let toScreen;
/** O teclado do Android está aberto? */
export const isTyping = () => /mInputShown=true/.test(shell('dumpsys input_method'));
/** Baixa o teclado, se ele está aberto. O Voltar, com ele aberto, não chega ao aplicativo. */
export async function lowerKeyboard() {
  if (!isTyping()) return;
  device.back();
  await until('o teclado não baixou', () => !isTyping(), 5_000);
  await sleep(500);
}
/**
 * Um toque neste ponto da tela diz onde a página começa nela. Recusado já no `touchstart`, ele não vira
 * clique: com um campo em foco, qualquer clique reabre o teclado e rola a janela até o campo.
 */
async function pageAt([x, y]) {
  await run(`(() => {
    window.touched = null;
    // O que sobrou de um toque interrompido não pode engolir o próximo, que é o da prova.
    window.probing?.abort();
    window.probing = new AbortController();
    for (const type of ['pointerdown', 'touchstart', 'pointerup', 'touchend']) addEventListener(type, (event) => {
      event.stopImmediatePropagation();
      // Com a página ainda rolando, o toque só a para: não dá para recusar, e ele não vira clique.
      if (event.cancelable) event.preventDefault();
      if (type === 'touchstart') window.start = event.touches[0];
      if (type === 'touchend') window.touched = { x: start.clientX, y: start.clientY, scale: devicePixelRatio };
    }, { capture: true, once: true, passive: false, signal: probing.signal });
  })()`);
  shell(`input tap ${x} ${y}`);
  const seen = await until('a página não viu o toque', () => run('window.touched'), 10_000);
  await run('probing.abort()');
  return [x - seen.x * seen.scale, y - seen.y * seen.scale, seen.scale];
}
/** Mede até dar duas vezes o mesmo: girado, ou com o teclado baixando, o Android ainda move a página. */
async function measure(point) {
  let last = await pageAt(point);
  return until('a página não parou no lugar (não é defeito do aplicativo)', async () => {
    await sleep(400);
    const now = await pageAt(point);
    const isStill = now.every((one, at) => Math.abs(one - last[at]) < 2);
    last = now;
    return isStill && now;
  }, 20_000);
}
const screenFrom = ([left, high, scale]) => (px, py) => [left + px * scale, high + py * scale].map(Math.round);
/** Na beira esquerda e no alto, que o teclado não cobre. */
const CORNER = [20, 300];
/** Mede onde a página está, com o teclado baixado. */
export async function calibrate() {
  toScreen = await until('o teclado não ficou baixado', async () => {
    await lowerKeyboard();
    const found = screenFrom(await measure(CORNER));
    // O giro o reabre depois de um tempo.
    return !isTyping() && found;
  }, 60_000);
}
/** O ponto da tela em que está o que `find` acha, parado e sem nada por cima. Com o teclado aberto, o Android pode
 * empurrar a página, e o lugar dela se mede outra vez. O desligado só com `isOffToo`. */
export async function aim(what, find, isOffToo = false) {
  let last = '';
  const { x, y } = await until(`não dá para tocar em ${what}`, async () => {
    const now = await run(`(() => {
      const target = ${find};
      if (!target) return { why: 'não está na página' };
      if ((target.disabled || target.ariaDisabled === 'true') && !${isOffToo}) return { why: 'está desligado' };
      const box = target.getBoundingClientRect();
      const [x, y] = [box.left + box.width / 2, box.top + box.height / 2];
      const over = document.elementFromPoint(x, y);
      if (over && target.contains(over)) return { x, y };
      target.scrollIntoView({ block: 'center', behavior: 'instant' });
      return { why: over ? 'está embaixo de "' + (over.className || over.tagName) + '"' : 'está fora da tela' };
    })()`);
    if (now.why) throw new Error(now.why);
    const text = JSON.stringify(now);
    const isStill = text === last;
    last = text;
    return isStill && now;
  }, 15_000);
  if (!isTyping()) return toScreen(x, y);
  return screenFrom(await measure(CORNER))(x, y);
}
/** `pause` é a espera entre um toque e outro, em segundos. */
export const tapAt = ([x, y], times = 1, pause = 0) => shell(Array(times).fill(`input tap ${x} ${y}`).join(pause ? `; sleep ${pause}; ` : '; '));
export const touch = async (what, find, times = 1) => tapAt(await aim(what, find), times);
/** O botão com este nome, na janela de cima ou na tela. */
export const touchButton = (label, times) => touch(`"${label}"`, `button(${JSON.stringify(label)})`, times);

// --- A tela ---

/** A linha de uma carta, pelo nome dela, ou a de uma linha do banco. */
export const lineOf = (one) => (one.id ? `document.querySelector('.line[data-key="${one.id}"]')` : `[...document.querySelectorAll('.line')].find((line) => line.querySelector('.card-name')?.textContent === ${JSON.stringify(one)})`);
const called = (one) => one.name ?? one;
export const NUMBER = `document.querySelector('dialog[open] .line-steps input, .line-steps input')?.value`;
/** O que a barra do desfazer diz, sem o "Gravando…". */
export const BAR = `((document.querySelector('dialog[open] .undo-bar') ?? document.querySelector('.undo-bar'))?.querySelector('span:not(.slow)')?.innerText.trim() ?? '')`;
export const text = (find) => run(`document.querySelector(${JSON.stringify(find)})?.textContent.replace(/\\s+/g, ' ').trim() ?? ''`);
export const said = (words) => until(`a barra não disse "${words}"`, async () => {
  const bar = await run(BAR);
  if (!bar.includes(words)) throw new Error(`diz "${bar}"`);
  return true;
}, 20_000);
export function same(what, found, expected) {
  if (found !== expected) throw new Error(`${what}: veio "${found}", e devia ser "${expected}"`);
}
export async function showShelves() {
  await start();
  await click('a aba Coleção', `document.querySelector('.tabs a[href="/colecao"]')`);
  await until('os locais não apareceram', () => run(`!!document.querySelector('.deck-tile')`), 30_000);
}
/** Abre um local, com o aplicativo recém-aberto. */
export async function enter(place) {
  await stop();
  await showShelves();
  await click(`"${place}"`, `[...document.querySelectorAll('.deck-tile')].find((tile) => tile.querySelector('.deck-name').textContent === ${JSON.stringify(place)})?.querySelector('a')`);
  await until(`"${place}" não abriu`, async () => /^\/colecao\/./.test(await device.path()) && (await run(`!!document.querySelector('.line, .state')`)), 30_000);
  await sleep(700);
  await calibrate();
}
/** Rola até a linha existir na página. Depois de rolar, as linhas de antes ainda ficam lá um instante. */
export async function reach(one) {
  const isThere = () => run(`!!${lineOf(one)}`);
  await sleep(300);
  if (await isThere()) return;
  await run(`(scrollTo({ top: 0, behavior: 'instant' }), true)`);
  await sleep(300);
  await until(`"${called(one)}" não está na lista`, async () => {
    if (await isThere()) return true;
    await run(`(scrollBy({ top: innerHeight * 0.7, behavior: 'instant' }), true)`);
    await sleep(300);
    return false;
  }, 30_000);
}
export async function openSteps(name) {
  await reach(name);
  // Depois de um desfazer, continua aberto.
  if (await run(`!!${lineOf(name)}.querySelector('.line-steps')`)) return;
  await touch(`o número de "${name}"`, `${lineOf(name)}?.querySelector('.card-quantity')`);
  await until('o "− n +" não abriu', () => run(`!!${lineOf(name)}?.querySelector('.line-steps')`), 10_000);
}
export async function openCard(one) {
  await reach(one);
  await touch(`"${called(one)}"`, `${lineOf(one)}?.querySelector('.card-open')`);
  await until(`"${called(one)}" não abriu`, async () => (await dialogs()) === 1 && (await run(`document.querySelector('dialog[open]').ariaLabel`)) === called(one), 10_000);
}
export const isSheetOpen = () => run(`!!document.querySelector('dialog.sheet[open]')`);
export async function openSheet() {
  await touchButton('Mover');
  await until('a janela de mover não abriu', isSheetOpen, 10_000);
}
export async function choose(place) {
  await touchButton(place);
  await until('a janela de mover não fechou', async () => !(await isSheetOpen()), 10_000);
}
export async function pick(...names) {
  await run(`(scrollTo({ top: 0, behavior: 'instant' }), true)`);
  await touchButton('Selecionar várias');
  await until('a seleção não abriu', () => run(`!!document.querySelector('.pick-bar')`), 10_000);
  for (const name of names) {
    await reach(name);
    await touch(`"${name}"`, `${lineOf(name)}?.querySelector('.card-open')`);
    await until(`"${name}" não ficou marcada`, () => run(`${lineOf(name)}?.querySelector('.card-open').ariaPressed === 'true'`), 10_000);
  }
}
/** O alto do local diz os números que o banco dá. */
export async function headerIs(place, rows) {
  const { totals, different } = numbers(rows, place);
  if (totals === 'Vazio') await until(`"${place}" devia estar vazio`, () => run(`document.querySelector('.state')?.innerText.toLowerCase().includes('vazio')`), 10_000);
  else await until(`o alto de "${place}"`, async () => {
    same('a tela', await text('.deck-panel .deck-hint'), `${totals} · ${different}`);
    return true;
  }, 10_000);
}
/** Volta aos locais e confere os nomes, a ordem e os números de todos. */
export async function shelvesAre(rows, names = PLACES) {
  await until('os locais não voltaram', async () => {
    if ((await device.path()) === '/colecao') return true;
    back();
    await sleep(900);
    return false;
  }, 20_000);
  const wanted = [['Toda a coleção'], ['Sem local', null], ...names.map((name) => [name, name])]
    .map(([name, place]) => `${name}: ${numbers(rows, place).totals}`).join(' | ');
  await until('os números dos locais', async () => {
    const tiles = await run(`[...document.querySelectorAll('.deck-tile')].map((tile) => tile.querySelector('.deck-name').textContent + ': ' + tile.querySelector('.deck-numbers').textContent).join(' | ')`);
    // Sem nada fora de local, esse pode não aparecer.
    const isThere = tiles.includes('Sem local: ');
    same('a tela', tiles, isThere ? wanted : wanted.replace(/ \| Sem local: [^|]*(?= \|)/, ''));
    return true;
  }, 15_000);
  return wanted;
}
/**
 * Faz a mudança, desfaz e faz de novo. Em cada uma, as linhas do banco e o alto do local são
 * conferidos, e no fim os números de todos os locais. `shows` confere a tela também depois do desfazer.
 */
export async function proves({ place = HOME, change, words, expected, look = () => {}, shows = () => {} }) {
  await enter(place);
  const { rows: before } = bank();
  const after = expected(before);
  const goes = async (what) => {
    await change();
    await said(words);
    sameRows(`${what}, a mudança`, bank().rows, after, before);
    await headerIs(place, after);
    await shows();
    await look();
  };
  await goes('na primeira vez');
  await shot('mudou');
  await touchButton('Desfazer');
  await said('Desfeito');
  // Com o id, a etiqueta e a data que tinham.
  sameRows('desfeita', bank().rows, before);
  await headerIs(place, before);
  await shows();
  await shot('desfez');
  while (await dialogs()) {
    back();
    await sleep(900);
  }
  await goes('na segunda vez');
  return `antes ${PLACES.slice(0, 3).map((name) => `${name}: ${numbers(before, name).totals}`).join(' | ')}; depois ${await shelvesAre(after)}`;
}

// --- Fechar à força ---

/** O que a página mostrou por último, dito por ela a cada quadro que muda. Fechado o aplicativo, fica aqui. */
export const last = { number: '', bar: '', windows: 0 };
device.listeners.add(({ method, params }) => {
  const said = method === 'Runtime.consoleAPICalled' && params.args[0]?.value;
  if (typeof said === 'string' && said.startsWith('ensaio:')) Object.assign(last, JSON.parse(said.slice(7)));
});
export async function watch() {
  Object.assign(last, { number: '', bar: '', windows: 0 });
  await run(`(() => {
    let before = '';
    const look = () => {
      const now = JSON.stringify({ number: ${NUMBER} ?? '', bar: ${BAR}, windows: document.querySelectorAll('dialog[open]').length });
      if (now !== before) console.log('ensaio:' + (before = now));
      requestAnimationFrame(look);
    };
    look();
  })()`);
}
/** Reabre e confere: o banco é um dos dois, e a tela diz o que ele diz. `plain` tira o que não se sabe antes. */
export async function reopens(what, before, after, plain = (all) => all) {
  const { rows: found, places, isOpen, isTorn } = bank();
  const rows = plain(found);
  const isIn = isSameRows(rows, after, before);
  if (!isIn) sameRows(`${what}: nem inteira nem ausente. Contra o que havia antes`, rows, before);
  await showShelves();
  await shelvesAre(found, namesOf(places));
  // Abrir o aplicativo não muda o que o arquivo já dizia.
  const again = bank();
  sameRows(`${what}, depois de reabrir`, plain(again.rows), rows);
  samePlaces(`${what}, depois de reabrir`, again.places, namesOf(places));
  return { isIn, isOpen, isTorn, places };
}
/**
 * A gravação entra no banco, e a resposta dela para na porta da página até `release()`. Com `words`,
 * só para a resposta que diz isso.
 */
export const holdReplies = (words = '') => run(`(() => {
  const { callbacks } = __TAURI_INTERNALS__;
  window.kept = [];
  callbacks.get = (id) => (data) => {
    if (String(data).includes(${JSON.stringify(words)})) kept.push([id, data]);
    else Map.prototype.get.call(callbacks, id)?.(data);
  };
  window.release = () => {
    delete callbacks.get;
    for (const [id, data] of kept.splice(0)) callbacks.get(id)?.(data);
    return true;
  };
})()`);
/**
 * O aplicativo morre com o diário do banco valendo, no meio da gravação. Repete até a morte cair
 * assim algumas vezes. `prepare` deixa a tela a um toque da gravação, e diz como o banco fica. O
 * `check` recebe o que o banco tem depois da morte, e diz se a tela já tinha dito que gravou.
 */
export async function cutsDuring(laps, wanted, waits, prepare) {
  const tally = { deaths: 0, open: 0, torn: 0, shown: 0 };
  let lap = 0;
  while (lap < laps && tally.torn < wanted) {
    const { before, after, spot, number, go = () => tapAt(spot), check, plain } = await prepare(lap);
    await watch();
    const process = pid();
    const cutter = device.cutDuringWrite(waits[lap % waits.length]);
    lap += 1;
    await sleep(700);
    await go();
    const died = await until('ninguém morreu', () => pid() !== process, 15_000).catch(() => false);
    cutter.kill();
    if (!died) continue;
    await stop();
    let isSaid = last.bar !== '';
    tally.deaths += 1;
    tally.shown += number !== undefined && last.number === String(number);
    const { isIn, isOpen, isTorn, places } = await reopens(`volta ${lap}`, before, after, plain);
    if (check) isSaid = check({ what: `volta ${lap}`, isIn, isOpen, places });
    if (isSaid && !isIn) throw new Error(`volta ${lap}: a tela disse "${last.bar}", e o banco não tem a mudança`);
    if (isIn && isOpen) throw new Error(`volta ${lap}: a transação estava aberta, e a mudança ficou`);
    tally.open += isOpen;
    tally.torn += isTorn;
    const where = isTorn ? 'no meio da transação, com o arquivo escrito em parte' : isOpen ? 'no meio da transação, com o arquivo ainda igual' : isIn ? 'depois da transação' : 'antes da transação';
    console.log(`  volta ${lap}: morreu ${where}; a mudança ${isIn ? 'está inteira' : 'não está'}; a tela ${isSaid ? 'já tinha dito' : 'ainda não tinha dito'} que gravou`);
  }
  const note = `${tally.deaths} mortes em ${lap} voltas, ${tally.open} no meio da transação, ${tally.torn} delas com o arquivo escrito em parte`;
  if (!tally.open) throw new device.Unproven(`nenhuma morte caiu no meio da transação: ${note}`);
  return { note, tally };
}

export const turn = async (to) => {
  shell(`settings put system accelerometer_rotation 0; settings put system user_rotation ${to}`);
  await until('a tela não girou (não é defeito do aplicativo)', () => run(`(innerWidth > innerHeight) === ${to !== 0}`), 20_000);
  await sleep(1_500);
};
/** Escreve por cima do que está no campo, com o dedo e o teclado do Android. Não grava. */
export async function write(field, text) {
  await touch('o campo do número', field);
  await until('o campo não ficou com o foco', () => run(`document.activeElement === ${field}`), 5_000);
  // O teclado sobe.
  await sleep(1_000);
  const { length } = await run(`${field}.value`);
  shell(`input keyevent MOVE_END; ${'input keyevent DEL; '.repeat(length)}input text ${text}`);
  await until(`o campo não mostrou ${text}`, async () => (await run(`${field}?.value`)) === text, 5_000);
}
/** O que `finds` acha cabe na janela, e o dedo alcança cada um, também acima do teclado. */
export async function reaches(what, finds) {
  const wrong = [];
  for (const [label, find] of finds) {
    await aim(`${label}, ${what}`, find, true);
    const bad = await run(`(() => {
      const [target, open, { offsetTop, height }] = [${find}, top(), visualViewport];
      const [box, around] = [target.getBoundingClientRect(), open.getBoundingClientRect()];
      return [(box.left < around.left - 0.5 || box.right > around.right + 0.5) && 'passa da janela', target.scrollWidth > target.clientWidth + 1 && 'está cortado',
        box.top + box.height / 2 > offsetTop + height && 'está embaixo do teclado', open.scrollWidth > open.clientWidth + 1 && 'a janela rola para o lado'].filter(Boolean).join(', ');
    })()`);
    if (bad) wrong.push(`${label}: ${bad}`);
  }
  if (wrong.length) throw new Error(`${what}: ${wrong.join('; ')}`);
}
/** Escolhe numa das listas da janela. */
export const select = (label, text) => run(`(() => {
  const list = [...top().querySelectorAll('.field-label')].find((one) => one.querySelector('span').textContent === ${JSON.stringify(label)}).querySelector('select');
  const at = [...list.options].findIndex((one) => one.text.includes(${JSON.stringify(text)}));
  if (at < 0) throw new Error(${JSON.stringify(`sem "${text}" em "${label}"`)} + ': ' + [...list.options].map((one) => one.text).join(', '));
  list.selectedIndex = at;
  list.dispatchEvent(new Event('change', { bubbles: true }));
  return true;
})()`);
export const heading = () => run(`document.querySelector('dialog[open]') ? top().querySelector('h2').textContent : ''`);
/** Os toques numa janela que acabou de trocar não valem por 600 ms. */
export const SETTLES = 900;
// --- A nuvem que não responde ---

/** Guarda na página a maior parada dela. `paused()` diz quantos ms foram, e zera a conta. */
export const watchPauses = () => run(`(() => {
  window.pause = 0;
  let last = performance.now();
  window.pausing ??= setInterval(() => { const now = performance.now(); pause = Math.max(pause, now - last); last = now; }, 20);
})()`);
export const paused = () => run('(() => { const most = Math.round(window.pause); window.pause = 0; return most; })()');
/**
 * Com o arquivo que nunca chega: a página responde, e o "Cancelar" e o Voltar largam a janela.
 * `begin` abre a janela e o escolhe, `after` traz um arquivo que serve, e `cancels` são os pontos da
 * tela em que o "Cancelar" pode estar: com a página parada, não dá para perguntar a ela.
 */
export async function outlasts(name, { begin, after, cancels }) {
  const answers = () => Promise.race([run('1').then(() => true, () => false), sleep(5_000).then(() => false)]);
  const notes = [];
  let isDead = false;
  for (const way of ['Cancelar', 'Voltar', 'esperar']) {
    await begin();
    const start = Date.now();
    const seen = [];
    const look = async (what) => {
      const isAlive = await answers();
      seen.push(`${Math.round((Date.now() - start) / 1000)} s${what}: ${isAlive ? 'responde' : 'não responde'}`);
      return isAlive;
    };
    await sleep(3_000);
    let isAlive = await look('');
    await sleep(6_000);
    isAlive = (await look('')) && isAlive;
    if (isAlive) seen.push(`a janela diz "${await run(`top()?.innerText.replace(/\\s+/g, ' ').trim() ?? 'nada: fechou'`)}"`);
    await device.shot(`${name}-${way}`);
    if (isAlive) {
      if (way === 'esperar') {
        await sleep(60_000);
        if (!(await look(', depois de esperar'))) isDead = true;
      }
      if (way === 'Voltar') {
        device.back();
        await until('o Voltar não perguntou se larga', () => run(`!!button('Largar') && !!button('Continuar')`), 10_000);
        await sleep(SETTLES);
        await touchButton('Continuar');
        await sleep(SETTLES);
        same('depois do "Continuar", as janelas', await device.dialogs(), 1);
        device.back();
        await until('o Voltar não perguntou de novo', () => run(`!!button('Largar')`), 10_000);
        await sleep(SETTLES);
        await touchButton('Largar');
      } else await touchButton('Cancelar');
      await until(`a janela não fechou com "${way}"`, async () => !(await device.dialogs()), 10_000);
      await sleep(SETTLES);
      await after();
      seen.push('largou, e outro arquivo foi lido');
    } else {
      isDead = true;
      if (way === 'Cancelar') for (const spot of cancels) tapAt(spot);
      if (way === 'Voltar') device.back();
      if (way !== 'esperar') {
        await sleep(15_000);
        await look(`, 15 s depois do ${way}`);
        await device.shot(`${name}-${way}-depois`);
      } else {
        let isBack = false;
        while (!isBack && Date.now() - start < 300_000) {
          await sleep(15_000);
          isBack = await answers();
        }
        await look(', sem mexer em nada');
        shell('input keyevent HOME');
        await sleep(3_000);
        files.reopen();
        await sleep(3_000);
        await look(', depois de sair e voltar pelo ícone');
        await device.shot(`${name}-pelo-icone`);
        await device.stop();
        await device.start();
        await look(', encerrado e aberto de novo');
      }
    }
    notes.push(`${way}: ${seen.join('; ')}`);
  }
  const note = notes.join('\n  ');
  if (isDead) throw new Error(`a página parou com o arquivo que não chega:\n  ${note}`);
  return note;
}

// --- Os toques em dobro ---

export async function countTaps() {
  await run(`(() => {
    window.taps = [];
    window.handled = [];
    window.tapping ??= addEventListener('pointerdown', (event) => taps.push(Math.round(event.timeStamp)), true) ?? true;
    // Quando o dedo tocou, e quando a página tratou o clique: ocupada, ela o trata bem depois.
    window.clicking ??= addEventListener('click', (event) => handled.push([event.timeStamp, performance.now()].map(Math.round)), true) ?? true;
  })()`);
}
/** Os cliques, em ms desde que a página tratou o primeiro: quando o dedo tocou, e quando ela os tratou. */
export async function clickTimes() {
  const all = await run('handled');
  if (!all.length) return 'nenhum clique na página';
  const [, start] = all[0];
  return `cliques, contados de quando a página tratou o primeiro: ${all.map(([touched, seen]) => `dedo ${touched - start}, página ${seen - start}`).join('; ')}`;
}
/** Toca `times` vezes no mesmo ponto. Só vale se o Android tocou depressa. */
export async function tapFast(what, spot, times, pause) {
  await countTaps();
  tapAt(spot, times, pause);
  await sleep(3_000);
  const taps = await run('taps');
  const gap = Math.max(...taps.slice(1).map((time, at) => time - taps[at]));
  same(`${what}, os toques que a página viu`, taps.length, times);
  if (taps.at(-1) - taps[0] > 550) throw new device.Unproven(`o Android não tocou depressa: ${what}, a ${gap} ms um do outro`);
  return `${what}: ${times} toques, a até ${gap} ms`;
}
/** A janela do Android que recebe os toques. A lista de um campo é outra, por cima da do aplicativo. */
const front = () => /mCurrentFocus=Window\{(\w+)/.exec(shell('dumpsys window'))?.[1] ?? 'nenhuma';
/**
 * Toques em dobro que abrem uma janela, no ponto em que ela põe uma das suas listas. Devolve o que a
 * página viu e se a lista do Android ficou aberta: os toques que vão para ela não chegam à página.
 */
export async function tapOnList(what, spot, times, pause) {
  await countTaps();
  const own = front();
  tapAt(spot, times, pause);
  await sleep(3_000);
  const isListOpen = front() !== own;
  const seen = await run('taps');
  const note = `${what}: ${times} toques${pause ? ` a cada ${pause * 1_000} ms` : ''}, ${seen.length} na página${seen.length > 1 ? ` em ${seen.at(-1) - seen[0]} ms` : ''}`;
  return { note, isListOpen, own };
}
/** Fecha a lista do Android que o toque abriu. */
export async function closeList(own) {
  back();
  await until('a lista do Android não fechou', () => front() === own, 10_000);
  await sleep(500);
}
/** Os botões com estes nomes, cada um com o que o acha na página. */
export const named = (...labels) => labels.map((label) => [`"${label}"`, `button(${JSON.stringify(label)})`]);
/** Onde estão os que existem. */
export const boxes = (labels) => run(`[${named(...labels).map(([, find], at) => `[${JSON.stringify(labels[at])}, ${find}]`).join(', ')}].filter(([, one]) => one).map(([label, one]) => { const { left, top, right, bottom } = one.getBoundingClientRect(); return { label, box: [left, top, right, bottom] }; })`);
export const windows = () => run(`[...document.querySelectorAll('dialog[open]')].map((one) => one.ariaLabel).join(' e ')`);
/** Quantos toques, e quantos segundos entre eles: de uma vez, e no ritmo de um dedo. */
export const RHYTHMS = [[2, 0], [2, 0.08], [2, 0.15], [2, 0.25], [3, 0], [3, 0.12]];
/** Os botões da carta, do que faz menos estrago ao que faz mais. */
const UNDER = ['Fechar', 'Editar', 'Mover', 'Desfazer', 'Remover'];
export const measured = async (...args) => {
  try {
    return await tapFast(...args);
  } catch (error) {
    if (!(error instanceof device.Unproven)) throw error;
    return error.message;
  }
};
/** O que a janela de cima é, o que ela tem escolhido e escrito, e onde está o foco. */
const calm = () => run(`(() => {
  const one = document.activeElement;
  return JSON.stringify({
    janelas: [...document.querySelectorAll('dialog[open]')].map((one) => one.ariaLabel), título: top().querySelector('h2')?.textContent,
    botões: [...top().querySelectorAll('button')].filter((one) => one.getClientRects().length).map((one) => (one.ariaLabel ?? one.innerText.trim()) + (one.ariaPressed === 'true' ? ', marcado' : '')).join(', '),
    campos: [...top().querySelectorAll('input, select')].map(({ value }) => value).join(', '),
    foco: one.tagName + ' ' + (one.ariaLabel ?? one.innerText ?? '').trim().slice(0, 30),
  });
})()`);
/**
 * Toques em dobro no que abre uma janela, onde ela põe cada botão, campo e lista: ela fica como um
 * toque só a deixa. `openers` são os que abrem, pelo nome e pelo que os acha na página: de vários,
 * cada ponto da janela é tocado uma vez por ritmo, no que estiver por cima dele.
 */
export async function opensCalm(openers) {
  const [notes, wrong, plans] = [[], [], []];
  const under = await windows();
  const { rows } = bank();
  const shutsAll = async () => {
    for (let left = 4; left && (await windows()) !== under; left -= 1) {
      back();
      await sleep(900);
    }
    same('as janelas, fechado o que abriu', await windows(), under);
    await sleep(SETTLES);
  };
  const seen = new Set();
  for (const [what, find] of openers) {
    const spot = await aim(what, find);
    const [box, middle] = await run(`(({ left, top, right, bottom }) => [[left, top, right, bottom], [(left + right) / 2, (top + bottom) / 2]])((${find}).getBoundingClientRect())`);
    tapAt(spot);
    await until(`${what} não abriu a janela`, async () => (await windows()) !== under, 10_000);
    await sleep(1_500);
    const wanted = await calm();
    const points = (await run(`[...top().querySelectorAll('button, input, select')].flatMap((one) => {
      const over = one.getBoundingClientRect();
      const [x, y, right, bottom] = [Math.max(over.left, ${box[0]}), Math.max(over.top, ${box[1]}), Math.min(over.right, ${box[2]}), Math.min(over.bottom, ${box[3]})];
      const at = [(x + right) / 2, (y + bottom) / 2];
      if (right - x < 8 || bottom - y < 8 || !one.contains(document.elementFromPoint(...at))) return [];
      return [{ label: one.ariaLabel ?? (one.innerText.trim() || one.tagName), at }];
    })`)).filter(({ label }) => !seen.has(label));
    for (const { label } of points) seen.add(label);
    await shutsAll();
    for (const { label, at } of points) {
      const isOver = await run(`(${find}).contains(document.elementFromPoint(${at.join()}))`);
      if (isOver) plans.push({ what: `${what}, onde fica "${label}"`, at, wanted });
      else seen.delete(label);
    }
    if (!points.length && openers.length === 1) plans.push({ what: `${what}, sem botão embaixo`, at: middle, wanted });
  }
  if (!plans.length) throw new device.Unproven(`nada do que abre fica onde a janela põe um botão: ${openers.map(([what]) => what).join(', ')}`);
  for (const [times, pause] of [[2, 0.08], [2, 0.2], [3, 0.12]]) {
    for (const { what, at, wanted } of plans) {
      const { note, isListOpen, own } = await tapOnList(what, toScreen(...at), times, pause);
      const bad = [];
      if (isListOpen) {
        await shot('sobrou-lista');
        bad.push('a lista do Android abriu');
        await closeList(own);
      }
      const now = await calm();
      if (now !== wanted) {
        await shot('sobrou-ao-abrir');
        bad.push(`ficou ${now}, e com um toque só fica ${wanted}`);
      }
      const { rows: left } = bank();
      if (JSON.stringify(left) !== JSON.stringify(rows)) bad.push(`O BANCO MUDOU: a barra diz "${await run(BAR)}"`);
      if (bad.length) wrong.push(`${note}: ${bad.join('; ')}`);
      else notes.push(note);
      if (JSON.stringify(left) !== JSON.stringify(rows)) throw new Error(wrong.join('. '));
      await shutsAll();
    }
  }
  if (wrong.length) throw new Error(`${wrong.join('. ')}. Certos: ${notes.join('; ') || 'nenhum'}`);
  return notes.join('; ');
}
/** As linhas da lista que estão inteiras à vista, como o que abre a carta ampliada. */
export const linesInSight = async () => (await run(`[...document.querySelectorAll('.line')].filter((line) => {
  const { top: high, bottom } = line.getBoundingClientRect();
  return high > 60 && bottom < innerHeight;
}).map((line) => line.querySelector('.card-name').textContent)`)).map((name) => [`"${name}"`, `${lineOf(name)}?.querySelector('.card-open')`]);

/**
 * O toque que sobra quando uma janela de baixo fecha sobre a carta ampliada. Toques
 * em dobro num valor, no ponto em que ele cobre cada botão da carta: só a mudança do valor pode
 * acontecer, e a carta continua aberta. `first` muda algo, para a barra do desfazer aparecer.
 * `kinds` são as janelas: como abrir, e o que cada valor muda.
 */
export async function leftoverOnCard({ name, first, kinds }) {
  const [notes, wrong] = [[], []];
  const rowNow = () => bank().rows.find((row) => row.name === name);
  const ready = async () => {
    if (!rowNow()) {
      await touchButton('Desfazer');
      await said('Desfeito');
    }
    const row = rowNow();
    await enter(row.place);
    await openCard(row);
    await first(row);
    await sleep(SETTLES);
  };
  await ready();
  const under = await boxes(UNDER);
  for (const [times, pause] of RHYTHMS) {
    const left = new Set(under.map(({ label }) => label));
    for (const { open, values } of kinds) {
      while (left.size) {
        await open();
        const rows = await boxes(Object.keys(values));
        const pairs = under.filter(({ label }) => left.has(label)).flatMap(({ label, box }) => rows.map(({ label: value, box: over }) => {
          const [x, y, right, bottom] = [Math.max(box[0], over[0]), Math.max(box[1], over[1]), Math.min(box[2], over[2]), Math.min(box[3], over[3])];
          return { value, label, width: right - x, height: bottom - y, at: [(x + right) / 2, (y + bottom) / 2] };
        })).filter(({ width, height }) => width > 8 && height > 8);
        // O "Cancelar" fica preso embaixo, por cima dos valores.
        while (pairs.length && !(await run(`button(${JSON.stringify(pairs[0].value)}).contains(document.elementFromPoint(${pairs[0].at.join()}))`))) pairs.shift();
        if (!pairs.length) {
          await touchButton('Cancelar');
          await until('a janela não fechou', async () => !(await isSheetOpen()), 10_000);
          await sleep(SETTLES);
          break;
        }
        const { value, label, at } = pairs[0];
        left.delete(label);
        const { rows: before } = bank();
        const what = `"${value}", com "${label}" embaixo`;
        const note = await measured(what, toScreen(...at), times, pause);
        const { rows: now } = bank();
        try {
          sameRows('o banco', now, withRow(before, before.find((row) => row.name === name), values[value]));
          same('as janelas', await windows(), name);
          notes.push(`${note}, certo`);
        } catch (error) {
          notes.push(`${note}, ERRADO`);
          const why = now.some((row) => row.name === name) ? error.message : 'a carta saiu da coleção';
          wrong.push(`${note}: ${why.slice(0, 160)}; a barra diz "${await run(BAR)}"`);
          await shot(`embaixo-${label}`);
          await ready();
        }
      }
    }
    if (left.size) notes.push(`nenhum valor cobre ${[...left].join(', ')}`);
  }
  if (wrong.length) throw new Error(`${wrong.join('; ')}. Todos: ${notes.join('; ')}`);
  return notes.join('; ');
}
/**
 * O mesmo sobre a lista, com uma carta marcada: o toque que sobra não abre a carta nem o número da
 * linha que estava embaixo. `goBack` traz a carta ao que era.
 */
export async function leftoverOnList({ name, open, value, change, goBack }) {
  const [notes, wrong] = [[], []];
  const rowNow = () => bank().rows.find((row) => row.name === name);
  for (const [times, pause] of RHYTHMS) {
    for (const [side, where] of [[0.4, 'no meio'], [0.9, 'na direita']]) {
      await enter(HOME);
      const { rows: before } = bank();
      const row = rowIn(before, HOME, name);
      await pick(name);
      await open();
      const [{ box }] = await boxes([value]);
      const at = [box[0] + (box[2] - box[0]) * side, (box[1] + box[3]) / 2];
      const note = await measured(`"${value}", ${where}`, toScreen(...at), times, pause);
      const lost = await run(`document.elementFromPoint(${at.join()})?.closest('.line')?.querySelector('.card-name').textContent ?? 'nenhuma linha'`);
      const after = withRow(before, row, change);
      try {
        sameRows('o banco', bank().rows, after);
        same('as janelas', await windows(), '');
        same('o "− n +" aberto', await run(`!!document.querySelector('.line-steps')`), false);
        notes.push(`${note}, em cima de ${lost}, certo`);
      } catch (error) {
        notes.push(`${note}, ERRADO`);
        const other = bank().rows.filter((one) => one.id !== row.id && !before.some((old) => JSON.stringify(old) === JSON.stringify(one)));
        wrong.push(`${note}, em cima de ${lost}: ${other.length ? `outra carta mudou, ${other.map((one) => `${one.name} agora com ${one.quantity}`).join(', ')}` : error.message.slice(0, 160)}; a barra diz "${await run(BAR)}"`);
        await shot('embaixo-lista');
        while (await dialogs()) {
          back();
          await sleep(900);
        }
      }
      await sleep(SETTLES);
      // A outra carta que mudou, se houve, fica: a volta seguinte lê o banco de novo.
      await goBack(rowNow());
    }
  }
  if (wrong.length) throw new Error(`${wrong.join('; ')}. Todos: ${notes.join('; ')}`);
  return notes.join('; ');
}

/**
 * O contrário: depois que a janela fecha e a pausa passa, o toque de propósito vale. Na carta
 * ampliada, ele vai em "Fechar"; na lista, em outra linha. `open` abre a janela, e `value` a fecha.
 */
export async function deliberate({ name, other, open, value, goBack }) {
  const notes = [];
  for (const isOnList of [false, true]) {
    await enter(HOME);
    if (isOnList) await pick(name);
    else await openCard(name);
    const spot = isOnList ? await aim(`"${other}"`, `${lineOf(other)}?.querySelector('.card-open')`) : await aim('"Fechar"', `button('Fechar')`);
    await open();
    const first = await aim(`"${value}"`, `button(${JSON.stringify(value)})`);
    await countTaps();
    await run(`(() => {
      window.shutAt = 0;
      const look = () => {
        if (document.querySelector('dialog.sheet[open]')) requestAnimationFrame(look);
        else window.shutAt = performance.now();
      };
      look();
      // A lista pode andar quando a seleção fecha: vale a linha em que o dedo caiu.
      window.under = '';
      addEventListener('pointerdown', (event) => { under = event.target.closest('.line')?.querySelector('.card-name').textContent ?? ''; }, true);
    })()`);
    shell(`input tap ${first.join(' ')}; sleep 0.85; input tap ${spot.join(' ')}`);
    await sleep(2_500);
    const wait = Math.round(await run('taps.at(-1) - shutAt'));
    const what = `${isOnList ? 'na lista' : 'na carta'}, ${wait} ms depois de a janela fechar`;
    if (wait < 600 || wait > 1_200) throw new device.Unproven(`o toque não veio na hora: ${what}`);
    const under = await run('under');
    if (isOnList && !under) throw new device.Unproven(`o toque não caiu em linha nenhuma: ${what}`);
    same(`${what}, a janela aberta`, await windows(), isOnList ? under : '');
    notes.push(isOnList ? `${what}, em ${under}` : what);
    if (isOnList) {
      back();
      await until('a carta não fechou', async () => !(await dialogs()), 10_000);
      await sleep(SETTLES);
    }
    await goBack(bank().rows.find((row) => row.name === name));
  }
  return `${notes.join('; ')}: o toque valeu`;
}

/** Um passo que gira ou muda a letra deixa o aparelho como estava, também quando falha. */
export const restoring = (step) => async () => {
  try {
    return await step();
  } catch (error) {
    // Antes de o aparelho voltar ao que era.
    await shot('como-falhou').catch(() => {});
    throw error;
  } finally {
    shell('settings put system user_rotation 0; settings put system font_scale 1.0');
    await sleep(3_000);
  }
};
/** Instala o aplicativo, e o arquivo entra pela tela. Daqui em diante, sem rede. */
export async function bring(apk, file, count) {
  const answer = device.install(apk);
  if (!/Success/.test(answer)) throw new Error(answer);
  await device.airplane(true);
  await files.push(file);
  files.scan();
  await start();
  await files.bring();
  await files.choose(file);
  const { why, text: found } = await files.outcome();
  if (why) throw new Error(why);
  await click('"Só a coleção"', `[...document.querySelectorAll('dialog[open] .backup-choice')].find((choice) => choice.innerText.trim() === 'Só a coleção')`);
  await click('"Trazer"', `[...document.querySelectorAll('dialog[open] button')].find((one) => /^Trazer [\\d.]+ cartas/i.test(one.innerText.trim()))`);
  await until('a tela não terminou', () => run(`!!button('Trazer outro')`), 120_000);
  await stop();
  same('as linhas do banco', bank().rows.length, count);
  return found.split('\n')[0];
}
