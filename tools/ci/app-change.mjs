// Mudar a coleção no Android, com cartas inventadas: somar, tirar, mover, mover parte, mover
// várias, remover e desfazer; o número escrito, que só "Gravar" ou Enter gravam; o aplicativo
// fechado à força antes e depois de dizer que gravou; e a janela de mover com o aparelho girado, em
// segundo plano, com o Voltar e com a letra dobrada. No fim, os locais: criar, renomear, ordenar,
// excluir e criar de dentro de "Mover".
//
//   node tools/ci/app-change.mjs <novo.apk> <pasta de saída>
//
// O modo avião fica ligado. O que se diz do dedo, do banco e da morte está no app-owned.mjs.
import { spawn } from 'node:child_process';
import { join } from 'node:path';
import { sleep } from './chrome.mjs';
import * as device from './app-device.mjs';
import * as files from './app-files.mjs';
import {
  BAR, BIG, EMPTY, HOME, MANY, NEW, NUMBER, OTHER, PLACES, SETTLES, SHELF, aim, bank, bring, calibrate, choose, counted, cutsDuring, deliberate, enter, grouped, headerIs, heading, holdReplies, isSheetOpen, last, leftoverOnCard, leftoverOnList, lineOf, linesInSight, makeFile, nameOf, namesOf, numbers, openCard, opensCalm, openSheet, openSteps, pick, proves, reach, reopens, restoring, rowIn, said, same, samePlaces, sameRows, shelvesAre, showShelves, tapAt, text, toScreen, touch, touchButton, turn, watch, withMoved, withRow, write,
} from './app-owned.mjs';

const { apart, back, dialogs, pid, prove, run, shell, shot, stop, until } = device;
const [apk, out] = process.argv.slice(2);
const FILE = 'ensaio-mudar.db';
/** Por quantos segundos o banco fica ocupado, menos do que o aplicativo espera por ele. */
const HELD = 6;

// --- O arquivo ---

/** Cada passo muda as suas cartas, e a mudança fica: um não depende do que o outro deixou. */
const [ADDED, TAKEN, MOVED, TWIN, SPLIT, PROXY, TAGGED, WINDOW, LARGE, RACED, COVERED, PRESSED] = [10, 7, 9, 15, 18, 12, 20, 26, 29, 37, 11, 17].map(nameOf);
/** O que foge do comum, pelo número da carta. */
const SPECIAL = {
  7: { quantity: 2 }, 9: { quantity: 1 }, 10: { quantity: 2 }, 12: { quantity: 2, proxy: 1 }, 15: { quantity: 3 },
  18: { quantity: 4, condition: 'SP', trade: 1, tags: '["ramp","draw"]' },
  20: { quantity: 3, finish: 'foil', condition: 'DMG', trade: 1, tags: '["removal"]' },
  26: { quantity: 4 }, 37: { quantity: 4 }, 29: { quantity: 3, finish: 'etched', condition: 'DMG', trade: 1, tags: '["combo"]' },
};
function fill(add) {
  for (let i = 1; i <= 60; i += 1) add(i, HOME, SPECIAL[i]);
  // A mesma carta, com as mesmas marcas: a que chegar se junta a ela.
  add(15, SHELF, { quantity: 2 });
  for (let i = 101; i <= 106; i += 1) add(i, SHELF);
  for (let i = 1_001; i <= 1_000 + MANY; i += 1) add(i, BIG);
}

/** Outro processo segura o banco por alguns segundos. `isFree` espera ele soltar. */
async function hold(seconds) {
  if (!shell('command -v sqlite3 || true')) throw new Error('esta imagem do Android não tem sqlite3 (não é defeito do aplicativo)');
  const holder = spawn(join(process.env.ANDROID_HOME, 'platform-tools/adb'), ['shell', `su 0 sh -c '(echo "BEGIN EXCLUSIVE;"; sleep ${seconds}) | sqlite3 ${device.DATABASE}'`], { stdio: 'ignore' });
  const isFree = new Promise((ok) => holder.on('exit', ok));
  await sleep(1_500);
  return { isFree };
}
/** A linha com um a mais. */
const plusOne = (rows, name) => {
  const row = rowIn(rows, HOME, name);
  return { from: row.quantity, to: row.quantity + 1, after: withRow(rows, row, { quantity: row.quantity + 1 }) };
};
const showsUnsaid = (to) => until(`a tela não mostrou ${to}`, () => last.number === String(to), 5_000);

// --- A janela de mover ---

/** A janela de mover, com o que ela diz e tem escrito. */
const sheet = () => run(`(() => {
  const open = document.querySelector('dialog.sheet[open]');
  return open && [open.querySelector('.dialog-title').textContent, 'cópias ' + open.querySelector('.stepper input')?.value, [...open.querySelectorAll('.places .action')].map((one) => one.innerText.trim()).join(', ')].join(' | ');
})()`);
/** O título, o "Cancelar" e nada para os lados: a janela cabe. */
async function sheetFits(what) {
  const wrong = await run(`(() => {
    const open = document.querySelector('dialog.sheet[open]');
    const box = open.getBoundingClientRect();
    const cancel = button('Cancelar');
    const { left, right, top, bottom, width, height } = cancel.getBoundingClientRect();
    const wrong = [];
    if (box.left < -0.5 || box.right > innerWidth + 0.5 || box.top < -0.5 || box.bottom > innerHeight + 0.5) wrong.push('a janela passa da tela');
    if (open.scrollWidth > open.clientWidth + 1) wrong.push('a janela rola para o lado');
    if (top < 0 || bottom > innerHeight + 0.5 || left < 0 || right > innerWidth) wrong.push('"Cancelar" está fora da tela');
    else if (!cancel.contains(document.elementFromPoint(left + width / 2, top + height / 2))) wrong.push('"Cancelar" está coberto');
    for (const one of open.querySelectorAll('button, .dialog-title, .deck-hint')) if (one.scrollWidth > one.clientWidth + 1) wrong.push('"' + one.innerText.trim() + '" não cabe');
    return wrong.join('; ');
  })()`);
  if (wrong) throw new Error(`${what}: ${wrong}`);
}
async function windowStands(scale) {
  await stop();
  shell(`settings put system font_scale ${scale}`);
  await sleep(3_000);
  await enter(HOME);
  const { rows: before } = bank();
  await openCard(WINDOW);
  await openSheet();
  await touch('"Uma a menos"', `document.querySelector('dialog.sheet[open] .stepper [aria-label="Uma a menos"]')`);
  await until('o número de cópias não mudou', async () => (await sheet()).includes('cópias 3'), 5_000);
  const wanted = await sheet();
  const process = pid();
  const isStill = async (what) => {
    same(`${what}, a janela de mover`, await sheet(), wanted);
    same(`${what}, as janelas abertas`, await dialogs(), 2);
    same(`${what}, o processo`, pid(), process);
    await sheetFits(what);
    await shot(`mover-letra-${scale}`);
  };
  await isStill('de pé');
  await turn(1);
  await isStill('deitado');
  await turn(0);
  await isStill('de pé outra vez');
  shell('input keyevent HOME');
  await until('o aplicativo não saiu da frente', () => !files.isFront(), 15_000);
  await sleep(10_000);
  files.reopen();
  await until('o aplicativo não voltou', () => files.isFront(), 15_000);
  await sleep(1_500);
  await isStill('de volta do segundo plano');
  // Um Voltar para a janela de mover, outro para a carta.
  back();
  await until('o Voltar não fechou a janela de mover', async () => !(await isSheetOpen()), 10_000);
  await sleep(700);
  same('depois do Voltar, as janelas abertas', await dialogs(), 1);
  same('depois do Voltar, a carta', await run(`document.querySelector('dialog[open]').ariaLabel`), WINDOW);
  back();
  await until('o Voltar não fechou a carta', async () => !(await dialogs()), 10_000);
  await sleep(700);
  if (!/^\/colecao\/./.test(await device.path())) throw new Error(`o Voltar saiu do local, para ${await device.path()}`);
  sameRows('sem escolher, nada muda', bank().rows, before);
  // Escolher com o aparelho deitado também move.
  await openCard(WINDOW);
  await openSheet();
  await turn(1);
  await calibrate();
  await choose(EMPTY);
  await said(EMPTY);
  sameRows('escolhido deitado', bank().rows, withRow(before, rowIn(before, HOME, WINDOW), { place: EMPTY }));
  // Os toques logo depois de uma janela fechar não valem.
  await sleep(SETTLES);
  await touchButton('Desfazer');
  await said('Desfeito');
  sameRows('desfeito deitado', bank().rows, before);
  await turn(0);
  // Com várias, o Voltar fecha a janela e deixa a seleção.
  await enter(HOME);
  await pick(nameOf(27), nameOf(28));
  await openSheet();
  await sheetFits('com várias');
  await shot(`mover-varias-letra-${scale}`);
  back();
  await until('o Voltar não fechou a janela de mover', async () => !(await isSheetOpen()), 10_000);
  await sleep(700);
  same('depois do Voltar, as marcadas', await run(`document.querySelectorAll('.line .card-open[aria-pressed=true]').length`), 2);
  back();
  await until('o Voltar não saiu da seleção', () => run(`!document.querySelector('.pick-bar')`), 10_000);
  sameRows('no fim, nada mudou', bank().rows, before);
  return wanted;
}

// --- Escrever o número ---

const [SAVE, CANCEL] = ['Gravar quantidade', 'Cancelar a escrita'];
const VIEWED = `document.querySelector('dialog[open] .line-steps input')`;
const fieldIn = (name) => `${lineOf(name)}?.querySelector('.line-steps input')`;
const isStopped = (label) => run(`button('${label}')?.ariaDisabled === 'true'`);
/** Os nomes falados dos botões em volta do campo. */
const labels = () => run(`[...(top().querySelector('.line-steps')?.querySelectorAll('button') ?? [])].map((one) => one.ariaLabel).join(', ')`);
/** O número escrito foi gravado, e o desfazer traz o de antes. */
async function savedAs(name, from, to, before, row) {
  await said(`${name}: de ${from} para ${to}`);
  sameRows('gravado', bank().rows, withRow(before, row, { quantity: to }));
  same('gravado, os botões', await labels(), 'Uma a menos, Uma a mais');
  same('gravado, o número na tela', await run(NUMBER), String(to));
  // Depois de "Gravar", os toques não valem por 600 ms.
  await sleep(700);
  await touchButton('Desfazer');
  await said('Desfeito');
  sameRows('desfeito', bank().rows, before);
}
/** "Cancelar" volta ao número do banco, sem mudar nada. */
async function cancels(field, quantity, rows) {
  await touchButton(CANCEL);
  await until('os sinais não voltaram', async () => (await labels()) === 'Uma a menos, Uma a mais', 5_000);
  same('cancelado, o campo', await run(`${field}?.value`), String(quantity));
  await sleep(1_000);
  sameRows('cancelado', bank().rows, rows);
}

// --- Os locais ---

async function openShelves() {
  await stop();
  await showShelves();
  await sleep(700);
  await calibrate();
}
/** O "+" da tela dos locais, e nele "Novo local". */
async function newPlace() {
  await touchButton('Adicionar');
  await until('o menu do + não abriu', async () => (await heading()) === 'Adicionar', 15_000);
  await sleep(SETTLES);
  await touchButton('Novo local');
}
const isClosed = () => until('a janela não fechou', async () => !(await dialogs()), 15_000);
/** Abre o menu de um local e, com `label`, escolhe nele. */
async function menuOf(name, label, title) {
  await touchButton(`Menu de ${name}`);
  await until('o menu não abriu', async () => (await heading()) === name && (await run(`!!button('Renomear')`)), 15_000);
  await sleep(SETTLES);
  if (!label) return;
  await touchButton(label);
  await until(`"${title}" não abriu`, async () => (await heading()) === title, 10_000);
  await sleep(SETTLES);
}
/** Escreve o nome do local com o teclado do Android, no lugar do que está no campo. */
async function writeName(name) {
  const field = `top().querySelector('.place-form input')`;
  await touch('o campo do nome', field);
  await until('o campo não ficou com o foco', () => run(`document.activeElement === ${field}`), 5_000);
  await sleep(1_000);
  const { length } = await run(`${field}.value`);
  shell(`input keyevent MOVE_END; ${'input keyevent DEL; '.repeat(length)}input text ${name.replaceAll(' ', '%s')}`);
  await until(`o campo não mostrou "${name}"`, async () => (await run(`${field}.value`)) === name, 10_000);
}
/** De dentro da janela de mover, deixa o local novo escrito, a um toque de "Criar e mover". */
async function writeNew(name) {
  await touchButton('Novo local…');
  await until('"Novo local" não abriu', async () => (await heading()) === 'Novo local' && (await run(`!!top().querySelector('.place-form input')`)), 15_000);
  await sleep(SETTLES);
  await writeName(name);
}
const warned = () => run(`top().querySelector('.dialog-start')?.innerText.trim() ?? ''`);
/** O que a confirmação de excluir tem de dizer. */
function warning(rows, name) {
  const { totals } = numbers(rows, name);
  const count = rows.filter(({ place }) => place === name).reduce((sum, { quantity }) => sum + quantity, 0);
  const inside = !count ? 'Ele está vazio.' : `${totals.replace(/^0 cartas · /, '').replace(' · ', ' e ')} ${count === 1 ? 'fica' : 'ficam'} em "Sem local".`;
  return `Excluir "${name}"? ${inside} Isto não tem desfazer.`;
}
/** O que faz duas linhas do mesmo lugar serem uma só. */
const kind = ({ printing_id, name, finish, condition, proxy, place }) => JSON.stringify([printing_id, name, finish, condition, proxy, place]);
/** As cópias de cada linha, com as iguais somadas. */
function copiesOf(rows) {
  const copies = new Map();
  for (const row of rows) copies.set(kind(row), (copies.get(kind(row)) ?? 0) + row.quantity);
  return [...copies].map(([key, count]) => `${key} ${count}`).sort();
}
/**
 * As cartas do local excluído estão em "Sem local", e só isso mudou. As que já tinham uma igual lá
 * se somam a ela. Devolve quantas se juntaram.
 */
function sameWithout(what, found, before, name) {
  const wanted = withMoved(before, name, null);
  const [one, other] = [copiesOf(found), copiesOf(wanted)];
  same(`${what}, as cópias`, one.filter((line) => !other.includes(line)).concat(other.filter((line) => !one.includes(line))).slice(0, 3).join(' ; '), '');
  const times = new Map();
  for (const row of wanted) times.set(kind(row), (times.get(kind(row)) ?? 0) + 1);
  const isAlone = (row) => times.get(kind(row)) === 1;
  sameRows(`${what}, as linhas que não se juntam`, found.filter(isAlone), wanted.filter(isAlone));
  const joined = [...times.values()].filter((count) => count > 1).length;
  same(`${what}, o número de linhas`, found.length, wanted.filter(isAlone).length + joined);
  return joined;
}
const orderShown = () => run(`[...top().querySelectorAll('.order-name')].map((one) => one.textContent).join(' | ')`);
const orderBecomes = (names) => until('a ordem na janela', async () => {
  same('a janela', await orderShown(), names.join(' | '));
  return true;
}, 5_000);
/** O lugar com as linhas da "Caixa grande". */
const crowded = (rows) => [...new Set(rows.map(({ place }) => place))].find((place) => rows.filter((row) => row.place === place).length >= MANY);
/** Deixa a janela de mover aberta, com todas as linhas de um lugar escolhidas. */
async function pickAll(place) {
  await enter(place ?? 'Sem local');
  await pick();
  await touchButton('Todas');
  await openSheet();
}

/** Por quantos milissegundos, no máximo, a página joga fora os toques de quem não para. */
const CEILING = 3_500;
/**
 * Anota todo toque, com a linha em que caiu, antes de o aplicativo o ver; quando `name` saiu da
 * lista, quando a barra o disse, e o que um toque abriu depois. Com `isOnce`, o que vier depois de
 * algo abrir não chega ao aplicativo: cairia nos botões do que abriu.
 */
const watchTaking = (name, isOnce) => run(`(() => {
  const seen = window.taking = { taps: [], gone: 0, told: 0, opened: null };
  const nameOf = (one) => one?.querySelector('.card-name')?.textContent ?? '';
  const look = () => {
    if (window.taking !== seen) return;
    const now = performance.now();
    if (!seen.gone && ![...document.querySelectorAll('.line')].some((line) => nameOf(line) === ${JSON.stringify(name)})) seen.gone = now;
    if (!seen.told && ${BAR}?.includes('fora da coleção')) seen.told = now;
    const open = document.querySelector('dialog[open]');
    const steps = document.querySelector('.line-steps')?.closest('.line');
    if (seen.gone && !seen.opened && (open || steps)) seen.opened = { time: now, what: open ? open.ariaLabel : 'o "− n +" de ' + nameOf(steps) };
  };
  const frame = () => {
    look();
    if (window.taking === seen) requestAnimationFrame(frame);
  };
  frame();
  addEventListener('click', (event) => {
    if (window.taking !== seen || !event.isTrusted) return;
    look();
    if (${isOnce} && seen.opened) {
      event.stopImmediatePropagation();
      event.preventDefault();
      return;
    }
    seen.taps.push({ time: performance.now(), line: nameOf(event.target.closest?.('.line')) });
  }, true);
})()`);
/** Traz a carta de volta ao "Fichário". */
const toHome = async (row) => {
  if (row.place === HOME) return;
  await enter(row.place);
  await openCard(row);
  await openSheet();
  await sleep(SETTLES);
  await choose(HOME);
  await said(`agora em ${HOME}`);
};

await prove(out, apart({
  'o arquivo entra pela tela': () => {
    makeFile(FILE, fill);
    return bring(apk, FILE, 60 + 7 + MANY);
  },
  'ensaio: o toque no campo da carta ampliada, contado de quando a janela de mover fechou': async () => {
    const seen = [];
    for (const [at, pause] of [0.05, 0.15, 0.25, 0.35, 0.45, 0.55, 0.65, 0.75, 0.9, 1.2, 0.3, 0.6].entries()) {
      const name = nameOf(30 + at);
      await enter(HOME);
      await openCard(name);
      await sleep(SETTLES);
      const field = await aim('o campo', VIEWED);
      await openSheet();
      await sleep(SETTLES);
      const place = await aim(`"${EMPTY}"`, `button(${JSON.stringify(EMPTY)})`);
      await holdReplies();
      await run(`(() => {
        window.closedAt = null; window.notes = [];
        const note = (what) => notes.push([Math.round(performance.now() - (closedAt ?? performance.now())), what]);
        addEventListener('close', () => { closedAt = performance.now(); note('fechou'); }, true);
        addEventListener('pointerdown', (event) => { if (closedAt !== null) notes.push([Math.round(event.timeStamp - closedAt), 'dedo em ' + event.target.tagName]); }, true);
        addEventListener('click', (event) => { if (closedAt !== null) note('clique em ' + event.target.tagName); });
        addEventListener('focusin', (event) => note('foco em ' + event.target.tagName + ' ' + (event.target.ariaLabel ?? event.target.innerText ?? '').trim().slice(0, 15)), true);
        addEventListener('focusout', (event) => note('foco saiu de ' + event.target.tagName), true);
      })()`);
      shell(`input tap ${place.join(' ')}; sleep ${pause}; input tap ${field.join(' ')}`);
      await sleep(2_000);
      seen.push(`${await run(`document.activeElement === ${VIEWED}`) ? 'GANHOU' : 'não ganhou'} o foco: ${(await run('notes')).map(([when, what]) => `${when} ${what}`).join(', ').replaceAll('\n', ' ')}`);
      console.log(`  ${seen.at(-1)}`);
      await run('release()');
      await sleep(1_500);
    }
    return `${seen.length} vezes`;
  },
}));
