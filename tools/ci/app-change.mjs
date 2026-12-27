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
  BAR, BIG, EMPTY, HOME, MANY, NEW, NUMBER, OTHER, PLACES, SETTLES, SHELF, aim, bank, bring, calibrate, choose, counted, cutsDuring, deliberate, enter, grouped, headerIs, heading, holdReplies, isSheetOpen, last, leftoverOnCard, leftoverOnList, lineOf, linesInSight, makeFile, nameOf, named, namesOf, numbers, openCard, opensCalm, openSheet, openSteps, pick, proves, reach, reaches, reopens, restoring, rowIn, said, same, samePlaces, sameRows, shelvesAre, showShelves, tapAt, text, toScreen, touch, touchButton, turn, watch, withMoved, withRow, write,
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
    // Numa tela baixa ele rola com os locais, em vez de os cobrir.
    if (innerHeight < 400) {
      if (getComputedStyle(cancel).position === 'sticky') wrong.push('"Cancelar" fica preso por cima dos locais');
    } else if (top < 0 || bottom > innerHeight + 0.5 || left < 0 || right > innerWidth) wrong.push('"Cancelar" está fora da tela');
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
    // Cada local e o "Cancelar", rolando.
    const places = await run(`[...top().querySelectorAll('.places .action')].map((one) => one.innerText.trim())`);
    await reaches(`a janela de mover, ${what}`, named(...places, 'Cancelar'));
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
  'somar 3 com "+" e desfazer de uma vez': () => proves({
    change: async () => {
      await openSteps(ADDED);
      await touchButton('Uma a mais', 3);
    },
    words: `${ADDED}: de 2 para 5`,
    expected: (rows) => withRow(rows, rowIn(rows, HOME, ADDED), { quantity: 5 }),
  }),
  'tirar até zero com toques rápidos: o que sobra não mexe na carta de baixo': async () => {
    await enter(HOME);
    const { rows: before } = bank();
    const row = rowIn(before, HOME, TAKEN);
    const names = () => run(`[...document.querySelectorAll('.line')].sort((a, b) => a.ariaPosInSet - b.ariaPosInSet).map((line) => line.querySelector('.card-name').textContent + ' ' + (line.querySelector('.card-quantity')?.textContent ?? line.querySelector('input').value)).join()`);
    await openSteps(TAKEN);
    const spot = await aim('"Uma a menos"', `button('Uma a menos')`);
    const list = await names();
    await watchTaking(TAKEN, false);
    tapAt(spot, 30);
    await said(`${TAKEN}: fora da coleção`);
    await sleep(1_000);
    const { taps, gone, told, opened } = await run('(() => { const seen = window.taking; window.taking = null; return seen; })()');
    const after = withRow(before, row, null);
    const gaps = taps.slice(1).map(({ time }, at) => Math.round(time - taps[at].time));
    const loose = taps.filter(({ line }) => line && line !== TAKEN);
    const note = `${taps.length} toques, a até ${Math.max(0, ...gaps)} ms um do outro, ${loose.length} deles em cima de "${loose[0]?.line ?? 'nenhuma outra'}"; duraram ${Math.round(taps.at(-1).time - taps[0].time)} ms, o último ${Math.round(taps.at(-1).time - gone)} ms depois de a carta sair, e a barra disse ${Math.round(told - gone)} ms depois dela`;
    // Depois de 0,6 s parado, o toque volta a valer.
    if (Math.max(0, ...gaps) >= 550) throw new device.Unproven(`o emulador demorou entre os toques: ${note}`);
    await shot('tirou');
    // Primeiro o banco: com uma janela aberta, os toques seguintes caem nos botões dela.
    sameRows(`só a linha tirada muda, ${note}`, bank().rows, after);
    if (opened) {
      const why = `um toque abriu ${opened.what}, ${Math.round(opened.time - gone)} ms depois de a carta sair: ${note}`;
      if (opened.time - gone < CEILING - 200) throw new Error(why);
      throw new device.Unproven(`o emulador passou do teto da pausa: ${why}`);
    }
    await headerIs(HOME, after);
    if (!loose.length) throw new device.Unproven(`nenhum toque caiu na carta de baixo: ${note}`);
    await touchButton('Desfazer');
    await said('Desfeito');
    sameRows('desfeito', bank().rows, before);
    await headerIs(HOME, before);
    // O "− n +" fecha com a linha: o que se compara são os nomes e os números.
    await until('a lista não voltou como era', async () => (await names()) === list, 10_000);
    return note;
  },
  'tocar sem parar depois de tirar a última: passado o teto da pausa, o toque volta a valer': async () => {
    await enter(HOME);
    const { rows: before } = bank();
    const row = rowIn(before, HOME, PRESSED);
    await openSteps(PRESSED);
    const spot = await aim('"Uma a menos"', `button('Uma a menos')`);
    await watchTaking(PRESSED, true);
    tapAt(spot, 50, 0.12);
    await said(`${PRESSED}: fora da coleção`);
    await sleep(1_000);
    const { taps, gone, told, opened } = await run('(() => { const seen = window.taking; window.taking = null; return seen; })()');
    await shot('passou-do-teto');
    const gap = Math.round(Math.max(0, ...taps.slice(1).map(({ time }, at) => time - taps[at].time)));
    const last = Math.round(taps.at(-1).time - gone);
    const note = `${taps.length} toques, a até ${gap} ms um do outro, o último ${last} ms depois de a carta sair`;
    sameRows(`só a linha tirada muda, ${note}`, bank().rows, withRow(before, row, null));
    if (gap >= 550) throw new device.Unproven(`o emulador demorou entre os toques: ${note}`);
    // O prazo se conta de novo quando a gravação chega, e o toque que vale é o seguinte.
    const limit = told - gone + CEILING + gap + 400;
    if (!opened) {
      if (last < limit) throw new device.Unproven(`os toques acabaram antes do teto: ${note}`);
      throw new Error(`nenhum toque voltou a valer: ${note}`);
    }
    const wait = Math.round(opened.time - gone);
    const what = `abriu ${opened.what}, ${wait} ms depois de a carta sair e ${Math.round(opened.time - told)} depois de a barra dizer`;
    if (wait < CEILING - 200) throw new Error(`um toque que sobrou ${what}: ${note}`);
    if (wait > limit) throw new Error(`o toque demorou a voltar a valer, ${what}: ${note}`);
    if (await dialogs()) {
      back();
      await until('a carta não fechou', async () => !(await dialogs()), 10_000);
      await sleep(SETTLES);
    }
    await touchButton('Desfazer');
    await said('Desfeito');
    sameRows('desfeito', bank().rows, before);
    return `${what}; ${note}`;
  },
  'mover pela carta ampliada, que continua aberta, e desfazer': () => proves({
    change: async () => {
      await openCard(MOVED);
      await openSheet();
      await choose(EMPTY);
    },
    words: `${MOVED}: agora em ${EMPTY}`,
    expected: (rows) => withRow(rows, rowIn(rows, HOME, MOVED), { place: EMPTY }),
    look: async () => {
      same('a carta aberta', await run(`document.querySelector('dialog[open]')?.ariaLabel`), MOVED);
      same('o local na carta aberta', await text('dialog[open] .card-change .deck-hint'), `Agora em ${EMPTY}`);
    },
  }),
  'o toque que sobra ao escolher o local não aperta o botão da carta que estava embaixo': () => leftoverOnCard({
    name: COVERED,
    first: async ({ place }) => {
      await openSheet();
      await choose(place === EMPTY ? SHELF : EMPTY);
      await said(`${COVERED}: agora em`);
    },
    kinds: [{
      open: async () => {
        await openSheet();
        await sleep(SETTLES);
      },
      values: Object.fromEntries([['Sem local', { place: null }], ...PLACES.map((place) => [place, { place }])]),
    }],
  }),
  'nem abre a linha da lista que estava embaixo, com uma marcada': () => leftoverOnList({
    name: nameOf(13),
    open: async () => {
      await openSheet();
      await sleep(SETTLES);
    },
    value: EMPTY,
    change: { place: EMPTY },
    goBack: toHome,
  }),
  'depois da pausa, o toque de propósito vale': () => deliberate({
    name: nameOf(13),
    other: nameOf(12),
    open: async () => {
      await openSheet();
      await sleep(SETTLES);
    },
    value: EMPTY,
    goBack: toHome,
  }),
  'toques em dobro ao abrir a carta ampliada, em qualquer botão dela: só abre': async () => {
    await enter(HOME);
    await reach(nameOf(40));
    await sleep(700);
    return opensCalm(await linesInSight());
  },
  'toques em dobro em "Mover", na carta e na seleção: só abre, e nenhum local é escolhido': async () => {
    await enter(HOME);
    await openCard(WINDOW);
    await sleep(SETTLES);
    const onCard = await opensCalm([['"Mover", na carta', `button('Mover')`]]);
    await enter(HOME);
    await pick(WINDOW);
    await sleep(SETTLES);
    return `${onCard}; ${await opensCalm([['"Mover", na seleção', `button('Mover')`]])}`;
  },
  'toques em dobro no menu de um local: só abre, e nada é escolhido': async () => {
    await openShelves();
    return opensCalm([HOME, SHELF, EMPTY].map((name) => [`o menu de "${name}"`, `button(${JSON.stringify(`Menu de ${name}`)})`]));
  },
  'mover para onde já há a mesma carta junta as duas, e desfazer as separa': () => proves({
    change: async () => {
      await openCard(TWIN);
      await openSheet();
      await choose(SHELF);
    },
    words: `${TWIN}: agora em ${SHELF}`,
    expected: (rows) => {
      const [here, there] = [rowIn(rows, HOME, TWIN), rowIn(rows, SHELF, TWIN)];
      return withRow(withRow(rows, here, null), there, { quantity: here.quantity + there.quantity });
    },
  }),
  'mover parte das cópias e desfazer': () => proves({
    change: async () => {
      await openCard(SPLIT);
      await openSheet();
      await touch('"Uma a menos"', `document.querySelector('dialog.sheet[open] .stepper [aria-label="Uma a menos"]')`, 3);
      await until('não ficou em 1 cópia', async () => (await sheet()).includes('cópias 1'), 5_000);
      await choose(SHELF);
    },
    words: `agora em ${SHELF}`,
    // A que nasce leva as marcas, as etiquetas e a data da outra.
    expected: (rows) => {
      const row = rowIn(rows, HOME, SPLIT);
      return [...withRow(rows, row, { quantity: row.quantity - 1 }), { ...row, id: NEW, place: SHELF, quantity: 1 }];
    },
  }),
  'mover várias, uma delas proxy, e desfazer': () => proves({
    change: async () => {
      await pick(ADDED, PROXY, TAGGED);
      await openSheet();
      await choose(EMPTY);
    },
    words: `agora em ${EMPTY}`,
    expected: (rows) => [ADDED, PROXY, TAGGED].reduce((all, name) => withRow(all, rowIn(all, HOME, name), { place: EMPTY }), rows),
  }),
  'remover pela carta ampliada e desfazer': () => {
    const name = nameOf(25);
    return proves({
      change: async () => {
        await openCard(name);
        await touchButton('Remover');
        await until('a carta não fechou', async () => !(await dialogs()), 10_000);
      },
      words: `${name}: fora da coleção`,
      expected: (rows) => withRow(rows, rowIn(rows, HOME, name), null),
    });
  },
  'remover várias e desfazer': () => {
    const names = [30, 31, 33].map(nameOf);
    return proves({
      change: async () => {
        await pick(...names);
        await touchButton('Remover');
        await until('a seleção não fechou', () => run(`!document.querySelector('.pick-bar')`), 10_000);
      },
      words: 'fora da coleção',
      expected: (rows) => names.reduce((all, name) => withRow(all, rowIn(all, HOME, name), null), rows),
    });
  },
  'com o banco ocupado, mover 2 de 4 cópias e tocar no "+" antes da resposta não cria nem perde cópia': async () => {
    await enter(HOME);
    const { rows: before } = bank();
    const total = (rows) => rows.filter(({ name }) => name === RACED).reduce((sum, { quantity }) => sum + quantity, 0);
    const had = total(before);
    await openCard(RACED);
    await openSheet();
    await touch('"Uma a menos"', `document.querySelector('dialog.sheet[open] .stepper [aria-label="Uma a menos"]')`, 2);
    await until('não ficou em 2 cópias', async () => (await sheet()).includes('cópias 2'), 5_000);
    const place = await aim(`"${SHELF}"`, `button(${JSON.stringify(SHELF)})`);
    await watch();
    const { isFree } = await hold(HELD);
    tapAt(place);
    await until('a janela de mover não fechou', async () => !(await isSheetOpen()), 5_000);
    const plus = `button('Uma a mais')`;
    // Desligado ou não, o dedo vai nele.
    const spot = await aim('"Uma a mais"', plus, true);
    const shown = await run(NUMBER);
    const isOff = await run(`${plus}.disabled || ${plus}.ariaDisabled === 'true'`);
    tapAt(spot);
    await sleep(400);
    const now = await run(NUMBER);
    if (last.bar) throw new device.Unproven(`a resposta chegou antes do toque: "${last.bar}"`);
    await shot('mais-antes-da-resposta');
    await isFree;
    await until('a barra não disse o que houve', () => last.bar, 15_000);
    await sleep(2_500);
    if ((await dialogs()) !== 1) throw new Error(`uma janela abriu: ${await run(`[...document.querySelectorAll('dialog[open]')].at(-1)?.innerText`)}`);
    await shot('depois-da-resposta');
    const { rows } = bank();
    // O que a tela aceitou: o número só anda se o toque valeu.
    const accepted = Number(now) - Number(shown);
    const note = `eram ${had}, e o banco tem ${total(rows)}: ${rows.filter(({ name }) => name === RACED).map(({ place, quantity }) => `${quantity} em ${place}`).join(' e ')}. O "+" estava ${isOff ? 'desligado' : 'ligado'}, e o número foi de ${shown} para ${now}; a barra diz "${last.bar}"`;
    if (total(rows) !== had + accepted) throw new Error(note);
    if (total(rows.filter(({ place }) => place === SHELF)) !== 2) throw new Error(`as 2 movidas não estão em "${SHELF}": ${note}`);
    await headerIs(HOME, rows);
    await shelvesAre(rows);
    return note;
  },
  'um número escrito com outra gravação em curso não grava, e só entra com um Enter depois da resposta': async () => {
    const [other, name] = [nameOf(39), nameOf(40)];
    await enter(HOME);
    const { rows: before } = bank();
    const row = rowIn(before, HOME, name);
    const moved = withRow(before, rowIn(before, HOME, other), { place: EMPTY });
    await openCard(other);
    await openSheet();
    const place = await aim(`"${EMPTY}"`, `button(${JSON.stringify(EMPTY)})`);
    await holdReplies();
    tapAt(place);
    await until('a janela de mover não fechou', async () => !(await isSheetOpen()), 10_000);
    await until('o banco não respondeu', () => run('kept.length > 0'), 10_000);
    back();
    await until('a carta não fechou', async () => !(await dialogs()), 10_000);
    await sleep(700);
    await openSteps(name);
    const field = fieldIn(name);
    await write(field, '7');
    const stays = async (what, isOff) => {
      same(`${what}, "Gravar" parado`, await isStopped(SAVE), isOff);
      same(`${what}, o campo`, await run(`${field}?.value`), '7');
      sameRows(what, bank().rows, moved);
    };
    await stays('com a resposta segurada', true);
    shell('input keyevent ENTER');
    tapAt(await aim(`"${SAVE}"`, `button('${SAVE}')`, true));
    await sleep(1_500);
    const why = await run(`document.querySelector('.steps-why')?.innerText.trim() ?? ''`);
    await stays('depois do Enter e do toque em "Gravar", com a resposta segurada', true);
    await shot('escrito-esperando');
    await run('release()');
    await said(`${other}: agora em ${EMPTY}`);
    await sleep(2_500);
    await stays('depois da resposta, sem outro Enter', false);
    // O toque em "Gravar" levou o foco para ele.
    await touch('o campo do número', field);
    await until('o campo não ficou com o foco', () => run(`document.activeElement === ${field}`), 5_000);
    shell('input keyevent ENTER');
    await savedAs(name, row.quantity, 7, moved, row);
    return `de ${row.quantity} para 7, só no Enter depois da resposta; antes dela, a tela dizia "${why}"`;
  },
  'na carta ampliada, um "0" ainda sendo escrito não apaga a carta quando a resposta chega': async () => {
    const name = nameOf(41);
    await enter(HOME);
    const { rows: before } = bank();
    const row = rowIn(before, HOME, name);
    const moved = withRow(before, row, { place: EMPTY });
    await openCard(name);
    await openSheet();
    const place = await aim(`"${EMPTY}"`, `button(${JSON.stringify(EMPTY)})`);
    await holdReplies();
    // Quando a janela fechou, e quando o dedo tocou depois disso, no relógio da página.
    await run(`(() => {
      window.closedAt = null;
      window.touchedAfter = null;
      // Ao fechar, a janela devolve o foco ao botão que a abriu.
      addEventListener('focusin', () => { if (touchedAfter === null) closedAt = performance.now(); }, true);
      addEventListener('pointerdown', (event) => { if (closedAt !== null) touchedAfter ??= Math.round(event.timeStamp - closedAt); }, true);
    })()`);
    tapAt(place);
    await until('a janela de mover não fechou', async () => !(await isSheetOpen()), 10_000);
    await until('o banco não respondeu', () => run('kept.length > 0'), 10_000);
    // Logo depois de uma janela fechar, a página recusa de propósito o toque que sobra.
    await sleep(SETTLES);
    const writing = async (what, isOff) => {
      same(`${what}, o campo`, await run(`${VIEWED}?.value`), '0');
      same(`${what}, o foco no campo`, await run(`document.activeElement === ${VIEWED}`), true);
      same(`${what}, a carta aberta`, await run(`document.querySelector('dialog[open]')?.ariaLabel`), name);
      same(`${what}, "Gravar" parado`, await isStopped(SAVE), isOff);
      sameRows(what, bank().rows, moved);
    };
    await write(VIEWED, '0').finally(async () => {
      console.log(`  o dedo tocou no campo ${await run('touchedAfter')} ms depois de a janela fechar`);
    });
    await writing('com a resposta segurada', true);
    await run('release()');
    await said(`${name}: agora em ${EMPTY}`);
    await sleep(2_500);
    await writing('depois da resposta', false);
    await shot('zero-escrito');
    await cancels(VIEWED, row.quantity, moved);
    return `${row.quantity} cópias movidas, "0" no campo com o foco nele, e o banco continua com ${row.quantity} em ${EMPTY}`;
  },
  'o toque em "Gravar" grava o número escrito, na linha e na ampliada': async () => {
    const seen = [];
    for (const [name, isViewed] of [[nameOf(42), false], [nameOf(43), true]]) {
      await enter(HOME);
      const { rows: before } = bank();
      const row = rowIn(before, HOME, name);
      await (isViewed ? openCard : openSteps)(name);
      await write(isViewed ? VIEWED : fieldIn(name), '12');
      same('escrevendo, os botões', await labels(), `${CANCEL}, ${SAVE}`);
      sameRows('antes de "Gravar"', bank().rows, before);
      await touchButton(SAVE);
      await savedAs(name, row.quantity, 12, before, row);
      seen.push(`${isViewed ? 'na ampliada' : 'na linha'}, de ${row.quantity} para 12, e de volta`);
    }
    return seen.join('; ');
  },
  'sair do campo não grava nem perde o que se escreveu, e "Cancelar" volta ao número do banco': async () => {
    const name = nameOf(44);
    for (const isViewed of [false, true]) {
      const where = isViewed ? 'na ampliada' : 'na linha';
      await enter(HOME);
      const { rows: before } = bank();
      const row = rowIn(before, HOME, name);
      await (isViewed ? openCard : openSteps)(name);
      const field = isViewed ? VIEWED : fieldIn(name);
      // Um zero gravado sem querer apagaria a carta.
      await write(field, '0');
      const stays = async (what) => {
        await sleep(1_500);
        same(`${where}, ${what}, o campo`, await run(`${field}?.value`), '0');
        same(`${where}, ${what}, os botões`, await labels(), `${CANCEL}, ${SAVE}`);
        same(`${where}, ${what}, a barra`, await run(BAR), '');
        sameRows(`${where}, ${what}`, bank().rows, before);
      };
      if (await run('visualViewport.height < screen.height * 0.7')) back();
      await stays('com o teclado fechado');
      // O título não é botão: o toque nele só tira o foco.
      await touch('o título', isViewed ? `document.querySelector('dialog[open] .dialog-title')` : `document.querySelector('h1')`);
      await sleep(500);
      if (await run(`document.activeElement === ${field}`)) throw new device.Unproven(`${where}, o toque fora não tirou o foco do campo`);
      await stays('com o toque fora');
      await touch('o campo do número', field);
      await until('o campo não ficou com o foco', () => run(`document.activeElement === ${field}`), 5_000);
      shell('input keyevent HOME');
      await until('o aplicativo não saiu da frente', () => !files.isFront(), 15_000);
      await sleep(3_000);
      files.reopen();
      await until('o aplicativo não voltou', () => files.isFront(), 15_000);
      await stays('de volta do segundo plano');
      await shot(isViewed ? 'fora-ampliada' : 'fora-linha');
      await cancels(field, row.quantity, before);
    }
    return '"0" escrito: o teclado fechado, o toque fora e o segundo plano não gravam nem o apagam';
  },
  'letra 2,0: escrever o número, na linha e na ampliada': restoring(async () => {
    await stop();
    shell('settings put system font_scale 2.0');
    await sleep(3_000);
    const wrong = [];
    for (const isViewed of [false, true]) {
      await enter(HOME);
      const { rows: before } = bank();
      const row = rowIn(before, HOME, LARGE);
      await (isViewed ? openCard : openSteps)(LARGE);
      const field = isViewed ? VIEWED : fieldIn(LARGE);
      for (const [text, reason] of [['12', ''], ['99999', 'De\u00a00 a\u00a09999']]) {
        await write(field, text);
        const where = `${isViewed ? 'na ampliada' : 'na linha'}, com "${text}"`;
        await until(`${where}, o motivo`, async () => (await run(`document.querySelector('.steps-why')?.innerText.trim()`)) === reason, 5_000);
        await shot(`letra-2-${isViewed ? 'ampliada' : 'linha'}-${text}`);
        const bad = await run(`(() => {
          const steps = ${field}.closest('.line-steps');
          const around = ${isViewed} ? steps.closest('dialog') : steps.closest('.line');
          const box = around.getBoundingClientRect();
          const parts = [...(${isViewed} ? steps : around).querySelectorAll('.card-name, .line-steps button, .line-steps input, button, input')].filter((part) => part.closest('.line-steps') || part.matches('.card-name')).map((part) => part.getBoundingClientRect());
          const isOut = parts.some(({ left, right, top, bottom }) => left < box.left - 0.5 || right > box.right + 0.5 || (!${isViewed} && (top < box.top - 0.5 || bottom > box.bottom + 0.5)));
          const isOver = parts.some((a, at) => parts.slice(at + 1).some((b) => a.left < b.right - 0.5 && b.left < a.right - 0.5 && a.top < b.bottom - 0.5 && b.top < a.bottom - 0.5));
          const why = steps.querySelector('.steps-why').getBoundingClientRect();
          const isWhyOut = why.width > 0 && (why.left < 0 || why.right > innerWidth);
          return [isOut && 'algo passa da borda', isOver && 'os botões e o resto se cobrem', isWhyOut && 'o motivo passa da tela',
            around.scrollWidth > around.clientWidth + 1 && 'rola para o lado', parts.length < 3 && 'faltam botões'].filter(Boolean).join('; ');
        })()`);
        if (bad) wrong.push(`${where}: ${bad}`);
        // O dedo alcança os dois, com o teclado aberto.
        for (const label of [CANCEL, SAVE]) await aim(`"${label}"`, `button('${label}')`, true);
      }
      same('com 99999, "Gravar" parado', await isStopped(SAVE), true);
      await cancels(field, row.quantity, before);
      await write(field, '12');
      await touchButton(SAVE);
      await savedAs(LARGE, row.quantity, 12, before, row);
    }
    if (wrong.length) throw new Error(wrong.join(' | '));
    return 'na linha e na ampliada, "Cancelar", o campo, "Gravar" e o motivo cabem, e o dedo grava';
  }),
  'segundo plano logo depois do "+": na volta, o número está gravado e se desfaz': async () => {
    const name = nameOf(36);
    await enter(HOME);
    const { rows: before } = bank();
    const { from, to, after } = plusOne(before, name);
    await openSteps(name);
    const [x, y] = await aim('"Uma a mais"', `button('Uma a mais')`);
    const process = pid();
    shell(`input tap ${x} ${y}; input keyevent HOME`);
    await until('o aplicativo não saiu da frente', () => !files.isFront(), 15_000);
    await sleep(10_000);
    sameRows('em segundo plano', bank().rows, after);
    files.reopen();
    await until('o aplicativo não voltou', () => files.isFront(), 15_000);
    same('o processo', pid(), process);
    await said(`de ${from} para ${to}`);
    same('o número', await run(NUMBER), String(to));
    await touchButton('Desfazer');
    await said('Desfeito');
    sameRows('desfeito', bank().rows, before);
    return `de ${from} para ${to}, e de volta`;
  },
  'girar com o "− n +" aberto e com a seleção aberta': restoring(async () => {
    const name = nameOf(35);
    await enter(HOME);
    const { rows: before } = bank();
    const { from, to, after } = plusOne(before, name);
    await openSteps(name);
    for (const [side, what] of [[1, 'deitado'], [0, 'de pé']]) {
      await turn(side);
      if (!(await run(`!!${lineOf(name)}?.querySelector('.line-steps')`))) throw new Error(`${what}, o "− n +" de "${name}" fechou`);
      same(`${what}, o número`, await run(NUMBER), String(from));
      await shot(`sinais-${what}`);
    }
    await touchButton('Uma a mais');
    await said(`de ${from} para ${to}`);
    sameRows('depois do giro', bank().rows, after);
    await touchButton('Desfazer');
    await said('Desfeito');
    await enter(HOME);
    await pick(name, nameOf(38));
    const picked = await text('.pick-bar [role=status]');
    for (const [side, what] of [[1, 'deitado'], [0, 'de pé']]) {
      await turn(side);
      same(`${what}, a seleção`, await text('.pick-bar [role=status]'), picked);
      await shot(`selecao-${what}`);
    }
    back();
    await until('o Voltar não saiu da seleção', () => run(`!document.querySelector('.pick-bar')`), 10_000);
    sameRows('no fim, nada mudou', bank().rows, before);
    return `"${name}" com ${from}; ${picked}`;
  }),
  'fechado à força com o número na tela e o banco ocupado: a mudança não está': async () => {
    await enter(HOME);
    const { rows: before } = bank();
    const { to, after } = plusOne(before, nameOf(3));
    await openSteps(nameOf(3));
    const spot = await aim('"Uma a mais"', `button('Uma a mais')`);
    await watch();
    // A gravação foi pedida, e não entra.
    const { isFree } = await hold(9);
    tapAt(spot);
    await showsUnsaid(to);
    await sleep(700);
    await shot('gravando');
    const { bar } = last;
    await stop();
    await isFree;
    if (bar) throw new Error(`a tela disse "${bar}" com o banco ocupado`);
    const { isIn } = await reopens('banco ocupado', before, after);
    if (isIn) throw new device.Unproven('a gravação entrou: o banco não estava ocupado');
    return `a tela mostrava ${to}, sem dizer que gravou, e reabriu com ${to - 1}`;
  },
  'fechado à força com o número na tela, gravado e ainda não dito: a mudança está inteira': async () => {
    await enter(HOME);
    const { rows: before } = bank();
    const { to, after } = plusOne(before, nameOf(4));
    await openSteps(nameOf(4));
    const spot = await aim('"Uma a mais"', `button('Uma a mais')`);
    await watch();
    // As respostas do banco param na porta da página.
    await run(`(() => {
      const { callbacks } = __TAURI_INTERNALS__;
      window.kept = [];
      callbacks.get = (id) => (data) => kept.push(data);
    })()`);
    tapAt(spot);
    await showsUnsaid(to);
    await until('o banco não respondeu', () => run(`kept.some((data) => String(data).includes('"Ok"'))`), 10_000);
    const { bar } = last;
    await stop();
    if (bar) throw new device.Unproven(`a resposta passou, e a tela disse "${bar}"`);
    const { isIn } = await reopens('resposta presa', before, after);
    if (!isIn) throw new Error(`o banco respondeu que gravou, e reabriu com ${to - 1}`);
    return `a tela mostrava ${to}, sem dizer que gravou, e reabriu com ${to}`;
  },
  'fechado à força logo depois de dizer que gravou: a mudança está': async () => {
    const seen = [];
    for (const name of [5, 6, 8].map(nameOf)) {
      await enter(HOME);
      const { rows: before } = bank();
      const { from, to, after } = plusOne(before, name);
      await openSteps(name);
      const spot = await aim('"Uma a mais"', `button('Uma a mais')`);
      await watch();
      tapAt(spot);
      await until('a tela não disse que gravou', () => last.bar.includes(`de ${from} para ${to}`), 15_000);
      await stop();
      if (!(await reopens(name, before, after)).isIn) throw new Error(`a tela disse "${last.bar}", e a mudança não está no banco`);
      seen.push(last.bar);
    }
    return seen.join('; ');
  },
  'morto no meio da gravação de um "+": o número é o de antes ou o de depois': async () => {
    const { note, tally } = await cutsDuring(14, 3, [0, 400, 1_500, 800, 3_000, 200, 5_000], async (lap) => {
      const name = nameOf(45 + lap);
      await enter(HOME);
      const { rows: before } = bank();
      const { to, after } = plusOne(before, name);
      await openSteps(name);
      return { before, after, number: to, spot: await aim('"Uma a mais"', `button('Uma a mais')`) };
    });
    return `${note}; ${tally.shown} com o número novo já na tela`;
  },
  [`morto no meio de mover ${grouped(MANY)} linhas: ou foram todas, ou nenhuma`]: async () => {
    const { note } = await cutsDuring(12, 3, [100, 340, 700, 500, 1_500], async () => {
      const { rows: before } = bank();
      const [from, to] = before.some(({ place }) => place === BIG) ? [BIG, OTHER] : [OTHER, BIG];
      await enter(from);
      await pick();
      await touchButton('Todas');
      await openSheet();
      return { before, after: withMoved(before, from, to), spot: await aim(`"${to}"`, `button(${JSON.stringify(to)})`) };
    });
    return note;
  },
  'a janela de mover aberta aguenta o giro, o segundo plano e o Voltar': restoring(() => windowStands('1.0')),
  'e também com a letra 2,0': restoring(() => windowStands('2.0')),
  'letra 2,0: somar, tirar e desfazer na linha': restoring(async () => {
    await stop();
    shell('settings put system font_scale 2.0');
    await sleep(3_000);
    await enter(HOME);
    const { rows: before } = bank();
    const row = rowIn(before, HOME, LARGE);
    await openSteps(LARGE);
    const wrong = await run(`(() => {
      const line = ${lineOf(LARGE)};
      const box = line.getBoundingClientRect();
      const parts = [...line.querySelectorAll('.card-name, .line-steps button, .line-steps input')].map((part) => part.getBoundingClientRect());
      const isOut = parts.some(({ left, right, top, bottom }) => left < box.left - 0.5 || right > box.right + 0.5 || top < box.top - 0.5 || bottom > box.bottom + 0.5);
      const isOver = parts.some((a, at) => parts.slice(at + 1).some((b) => a.left < b.right - 0.5 && b.left < a.right - 0.5 && a.top < b.bottom - 0.5 && b.top < a.bottom - 0.5));
      return [isOut && 'algo passa da linha', isOver && 'o nome e os botões se cobrem'].filter(Boolean).join('; ');
    })()`);
    await shot('linha-letra-2');
    if (wrong) throw new Error(wrong);
    await touchButton('Uma a mais', 2);
    await said(`de ${row.quantity} para ${row.quantity + 2}`);
    await touchButton('Uma a menos');
    await said(`de ${row.quantity} para ${row.quantity + 1}`);
    sameRows('com a letra 2,0', bank().rows, withRow(before, row, { quantity: row.quantity + 1 }));
    await shot('barra-letra-2');
    await touchButton('Desfazer');
    await said('Desfeito');
    sameRows('desfeito', bank().rows, before);
    return `de ${row.quantity} para ${row.quantity + 1}, e de volta`;
  }),
  'criar um local, com o nome repetido recusado': async () => {
    const [name, other] = ['Pasta nova', 'PASTA NOVA'];
    await openShelves();
    const { rows, places } = bank();
    const names = [...namesOf(places), name];
    await newPlace();
    await until('a janela não abriu com o campo', () => run(`!!document.querySelector('dialog[open] .place-form input')`), 15_000);
    await sleep(SETTLES);
    await writeName(name);
    await shot('local-novo');
    await touchButton('Criar');
    await isClosed();
    const now = bank();
    samePlaces('criado', now.places, names);
    sameRows('criado', now.rows, rows);
    await shelvesAre(rows, names);
    await sleep(700);
    await newPlace();
    await until('a janela não abriu com o campo', () => run(`!!document.querySelector('dialog[open] .place-form input')`), 15_000);
    await sleep(SETTLES);
    await writeName(other);
    shell('input keyevent ENTER');
    const trouble = await until('a tela não disse de quem é o nome', () => run(`(top().querySelector('.place-trouble')?.innerText ?? '').includes(${JSON.stringify(`"${name}"`)}) && top().querySelector('.place-trouble').innerText.trim()`), 10_000);
    same('recusado, o campo', await run(`top().querySelector('.place-form input').value`), other);
    await shot('nome-repetido');
    samePlaces('recusado', bank().places, names);
    await touchButton('Cancelar');
    await isClosed();
    return `${names.join(', ')}; com "${other}": ${trouble}`;
  },
  'renomear um local com cartas dentro': async () => {
    const [from, to] = [SHELF, 'Estante alta'];
    await openShelves();
    const { rows, places } = bank();
    await menuOf(from, 'Renomear', 'Renomear local');
    same('o campo começa com o nome', await run(`top().querySelector('.place-form input').value`), from);
    await writeName(to);
    shell('input keyevent ENTER');
    await isClosed();
    const now = bank();
    const wanted = places.map((place) => (place.name === from ? { ...place, name: to } : place));
    same('os locais do banco', JSON.stringify(now.places), JSON.stringify(wanted));
    const after = withMoved(rows, from, to);
    sameRows('renomeado', now.rows, after);
    await shelvesAre(after, namesOf(wanted));
    await openShelves();
    await shelvesAre(after, namesOf(wanted));
    return `${from} agora é ${to}, com ${numbers(after, to).totals}`;
  },
  'ordenar os locais com as setas e pela alça': async () => {
    await openShelves();
    const { rows, places } = bank();
    let names = namesOf(places);
    const isSaved = async (what) => {
      await touchButton('Salvar');
      await isClosed();
      const now = bank();
      samePlaces(what, now.places, names);
      sameRows(what, now.rows, rows);
      await shelvesAre(rows, names);
    };
    const moved = names.at(-1);
    await menuOf(moved, 'Ordenar locais', 'Ordenar locais');
    await orderBecomes(names);
    for (let time = 0; time < 2; time += 1) {
      const at = names.indexOf(moved);
      names = names.with(at, names[at - 1]).with(at - 1, moved);
      await touchButton(`Subir ${moved}`);
      await orderBecomes(names);
    }
    const down = names[0];
    names = [names[1], down, ...names.slice(2)];
    await touchButton(`Descer ${down}`);
    await orderBecomes(names);
    samePlaces('antes de "Salvar"', bank().places, namesOf(places));
    await shot('ordem-setas');
    await isSaved('com as setas');
    const arrows = names.join(', ');
    // O dedo leva a última para cima da primeira.
    await sleep(700);
    const dragged = names.at(-1);
    await menuOf(dragged, 'Ordenar locais', 'Ordenar locais');
    const grip = (name) => `[...top().querySelectorAll('.order-row')].find((row) => row.querySelector('.order-name').textContent === ${JSON.stringify(name)})?.querySelector('.grip')`;
    const to = await aim('a primeira alça', grip(names[0]));
    const from = await aim('a última alça', grip(dragged));
    same('as duas alças na tela ao mesmo tempo', JSON.stringify(await aim('a primeira alça', grip(names[0]))), JSON.stringify(to));
    shell(`input swipe ${from.join(' ')} ${to.join(' ')} 1500`);
    names = [dragged, ...names.slice(0, -1)];
    await orderBecomes(names);
    await shot('ordem-alca');
    await isSaved('pela alça');
    await openShelves();
    await shelvesAre(rows, names);
    return `com as setas: ${arrows}; pela alça: ${names.join(', ')}`;
  },
  'criar um local de dentro de "Mover" leva a carta a ele, e o desfazer a traz de volta': async () => {
    const [name, place] = [nameOf(32), 'Caixa do dedo'];
    await enter(HOME);
    const { rows: before, places } = bank();
    const names = [...namesOf(places), place];
    const after = withRow(before, rowIn(before, HOME, name), { place });
    await openCard(name);
    await openSheet();
    await writeNew(place);
    await shot('criar-e-mover');
    await touchButton('Criar e mover');
    await said(`${name}: agora em ${place}`);
    const now = bank();
    sameRows('movida', now.rows, after);
    samePlaces('movida', now.places, names);
    same('as janelas abertas', await dialogs(), 1);
    await touchButton('Desfazer');
    await said('Desfeito');
    const undone = bank();
    sameRows('desfeito', undone.rows, before);
    // O desfazer é da carta. O local fica.
    samePlaces('desfeito', undone.places, names);
    back();
    await isClosed();
    await sleep(700);
    await shelvesAre(before, names);
    return `${name} foi a "${place}", e voltou`;
  },
  'toques rápidos em "Excluir local" não excluem': async () => {
    const name = 'Estante alta';
    await openShelves();
    const { rows, places } = bank();
    const boxOf = (label) => run(`(() => { const { left, top: high, right, bottom } = button(${JSON.stringify(label)}).getBoundingClientRect(); return [left, high, right, bottom]; })()`);
    await menuOf(name);
    await shot('menu-do-local');
    const first = await boxOf('Excluir local');
    await touchButton('Excluir local');
    await until('a confirmação não abriu', async () => (await heading()) === 'Excluir local', 10_000);
    await sleep(SETTLES);
    const second = await boxOf('Excluir');
    same('o aviso', await warned(), warning(rows, name));
    await shot('excluir');
    await touchButton('Cancelar');
    await isClosed();
    await sleep(700);
    const [left, high, right, bottom] = [Math.max(first[0], second[0]), Math.max(first[1], second[1]), Math.min(first[2], second[2]), Math.min(first[3], second[3])];
    const isOver = right - left > 4 && bottom - high > 4;
    // Sem um ponto que seja dos dois, o dedo vai ao primeiro.
    const spot = isOver ? toScreen((left + right) / 2, (high + bottom) / 2) : toScreen((first[0] + first[2]) / 2, (first[1] + first[3]) / 2);
    for (const times of [2, 3]) {
      await menuOf(name);
      await run(`(() => {
        window.taps = [];
        window.tapping ??= addEventListener('pointerdown', (event) => taps.push(Math.round(event.timeStamp)), true) ?? true;
      })()`);
      tapAt(spot, times);
      await sleep(3_000);
      const taps = await run('taps');
      const what = `${times} toques, a até ${Math.max(...taps.slice(1).map((time, at) => time - taps[at]))} ms um do outro`;
      same(`${what}, os toques que a página viu`, taps.length, times);
      if (taps.at(-1) - taps[0] > 550) throw new device.Unproven(`o Android não tocou depressa: ${what}`);
      const now = bank();
      samePlaces(what, now.places, namesOf(places));
      sameRows(what, now.rows, rows);
      same(`${what}, a janela`, await heading(), 'Excluir local');
      same(`${what}, o aviso`, await warned(), warning(rows, name));
      await touchButton('Cancelar');
      await isClosed();
      await sleep(700);
    }
    const note = `"Excluir local" em ${first.map(Math.round)}, e "Excluir" em ${second.map(Math.round)}`;
    if (!isOver) throw new device.Unproven(`os dois botões não se cobrem nesta tela: ${note}`);
    return `2 e 3 toques no ponto em que os dois se cobrem: ${note}`;
  },
  'excluir um local com cartas dentro as deixa em "Sem local", e as iguais se somam': async () => {
    const notes = [];
    let joined = 0;
    for (const name of ['Estante alta', HOME]) {
      await openShelves();
      const { rows, places } = bank();
      const names = namesOf(places).filter((one) => one !== name);
      await menuOf(name, 'Excluir local', 'Excluir local');
      same('o aviso', await warned(), warning(rows, name));
      await touchButton('Excluir');
      await isClosed();
      const now = bank();
      samePlaces(`sem "${name}"`, now.places, names);
      joined += sameWithout(`sem "${name}"`, now.rows, rows, name);
      await shelvesAre(now.rows, names);
      await openShelves();
      await shelvesAre(now.rows, names);
      notes.push(`sem "${name}", "Sem local" tem ${numbers(now.rows, null).totals}`);
    }
    await shot('excluidos');
    if (!joined) throw new device.Unproven('nenhuma carta tinha uma igual em "Sem local"');
    return `${notes.join('; ')}; ${counted(joined, 'linha se juntou', 'linhas se juntaram')} a uma igual`;
  },
  [`morto no meio de criar um local de dentro de "Mover", com ${grouped(MANY)} linhas: nenhuma se perde`]: async () => {
    const seen = { create: 0, move: 0 };
    const { note } = await cutsDuring(14, 3, [0, 100, 0, 700, 300, 340, 1_000, 1_500], async (lap) => {
      const { rows: before, places } = bank();
      const names = namesOf(places);
      const place = `Caixa ${lap + 1}`;
      const from = crowded(before);
      await pickAll(from);
      await writeNew(place);
      const spot = await aim('"Criar e mover"', `button('Criar e mover')`);
      // São duas gravações. Numa volta a morte espera a primeira, e na outra só a segunda.
      const isMoving = lap % 2 === 1;
      if (isMoving) {
        // Outra leitura pode vir antes: só para a resposta com o nome do local.
        await holdReplies(place);
        tapAt(spot);
        await until('o banco não criou o local', () => run('kept.length > 0'), 10_000);
        samePlaces('criado, antes de mover', bank().places, [...names, place]);
      }
      return {
        before,
        after: withMoved(before, from, place),
        go: () => (isMoving ? run('release()') : tapAt(spot)),
        check: ({ what, isIn, isOpen, places: now }) => {
          const isBorn = now.length > names.length;
          samePlaces(what, now, isBorn ? [...names, place] : names);
          if (isIn && !isBorn) throw new Error(`${what}: as cartas foram a um local que não existe`);
          if (isMoving && !isBorn) throw new Error(`${what}: o local já estava gravado, e sumiu`);
          if (isOpen) seen[isBorn ? 'move' : 'create'] += 1;
          return last.bar.includes(place);
        },
      };
    });
    const where = `${seen.create} ao criar, ${seen.move} ao mover`;
    if (!seen.move) throw new device.Unproven(`nenhuma morte caiu no meio de mover: ${note}`);
    return `${note}; ${where}`;
  },
  [`morto no meio de excluir um local com ${grouped(MANY)} linhas: ou inteiro, ou nada`]: async () => {
    const { note } = await cutsDuring(12, 3, [100, 340, 700, 500, 1_500], async (lap) => {
      let { rows, places } = bank();
      let name = crowded(rows);
      if (name === null) {
        // A volta de antes excluiu: as cartas ganham outro local.
        name = `Pasta ${lap + 1}`;
        const wanted = withMoved(rows, null, name);
        await pickAll(null);
        await writeNew(name);
        await touchButton('Criar e mover');
        await said(name);
        ({ rows, places } = bank());
        sameRows('de novo num local', rows, wanted);
      }
      const names = namesOf(places);
      await openShelves();
      await menuOf(name, 'Excluir local', 'Excluir local');
      return {
        before: rows,
        after: withMoved(rows, name, null),
        spot: await aim('"Excluir"', `button('Excluir')`),
        check: ({ what, isIn, places: now }) => {
          samePlaces(what, now, isIn ? names.filter((one) => one !== name) : names);
          // A janela só fecha quando o banco responde.
          return last.windows === 0;
        },
      };
    });
    return note;
  },
}));
