// Pôr cartas na coleção pela busca, no Android, com cartas inventadas: num local, em "Sem local" e
// somando a uma linha igual; o desfazer; o que volta ao padrão na carta seguinte; os toques em dobro;
// a falta de internet; a letra 2,0, o teclado e o aparelho girado; o aplicativo morto no meio da
// gravação; e a mesma peça no deck.
//
//   node tools/ci/app-add.mjs <novo.apk> <pasta de saída>
//
// O modo avião fica ligado do começo ao fim, e quem acha as cartas é a rede de mentira do app-net.mjs.
// As listas da janela são as do Android, e nelas quem escolhe é a página, e não o dedo. O que se diz do
// dedo, do banco e da morte está no app-owned.mjs.
import { sleep } from './chrome.mjs';
import * as device from './app-device.mjs';
import { fakeNet } from './app-net.mjs';
import {
  BAR, HOME, NEW, PLACES, RHYTHMS, SETTLES, aim, bank, bring, calibrate, clickTimes, closeList, countTaps, counted, cutsDuring, enter, headerIs, heading, isSheetOpen, isTyping, lowerKeyboard, makeFile, measured, nameOf, named, reaches, restoring, said, same, sameRows, select, shelvesAre, showShelves, tapAt, tapOnList, toScreen, touch, touchButton, turn, windows, withRow, write,
} from './app-owned.mjs';

const { apart, ask, back, dialogs, path, prove, run, shell, shot, stop, until } = device;
const [apk, out] = process.argv.slice(2);
const FILE = 'ensaio-adicionar.db';

// --- As cartas ---

const LINES = 30;
/** Muitos: a lista deles, aberta, cobre a tela, e um toque a mais cairia num deles. */
const ALL = [...PLACES, ...Array.from({ length: 14 }, (_, at) => `Local ${String(at + 1).padStart(2, '0')}`)];
/** A que o "Fichário" já tem, igual à que entra. */
const TWIN = nameOf(12);
/** As que a coleção não tem. Todas aparecem na busca por "Carta 90". */
const FRESH = 9_001;
const COUNT = 12;
/** Cada passo põe a sua: uma do que o outro deixou não se soma a ela. */
const [PLACED, LOOSE, SHELVED, RESET, NEXT, SPOTTED, TWICE, LARGE, DYING, DECKED] = Array.from({ length: COUNT }, (_, at) => nameOf(FRESH + at));
const numberOf = (name) => Number(name.split(' ')[1]);
const printingOf = (name) => `${String(numberOf(name)).padStart(8, '0')}-0000-4000-8000-000000000000`;
const cardOf = (name) => ({
  name,
  oracle: `${String(numberOf(name)).padStart(8, '0')}-0000-4000-9000-000000000000`,
  editions: [
    { id: `${String(numberOf(name)).padStart(8, '0')}-0000-4000-8000-000000000077`, set: 'alt', set_name: 'Outro ensaio', collector_number: '77', released_at: '2025-01-01', finishes: ['nonfoil', 'foil'] },
    { id: printingOf(name), set: 'tst', set_name: 'Ensaio', collector_number: String(numberOf(name)), released_at: '2024-01-01', finishes: ['nonfoil', 'foil'] },
  ],
});
const net = fakeNet([TWIN, ...Array.from({ length: COUNT }, (_, at) => nameOf(FRESH + at))].map(cardOf));

/** A linha nova, sem o que só o banco sabe. */
const fresh = (name, place, marks = {}) => ({
  id: NEW, place, name, printing_id: printingOf(name), oracle_id: null, finish: 'nonfoil', condition: 'NM', proxy: 0, quantity: 1, for_trade: 0, tags: null, added_at: 0, ...marks,
});
/**
 * As linhas, sem o que não se sabe antes: a data e o vazio das etiquetas das que nasceram depois de
 * `before`, e a carta da edição, que o aplicativo descobre ao procurar.
 */
const plainFrom = (before) => {
  const known = new Set(before.map(({ id }) => id));
  return (rows) => rows.map((row) => ({ ...row, oracle_id: null, ...(!known.has(row.id) && { added_at: 0, tags: row.tags === '[]' ? null : row.tags }) }));
};
/** O banco tem estas linhas, e a data das novas é a de agora. */
function holds(what, before, after) {
  const { rows } = bank();
  const plain = plainFrom(before);
  sameRows(what, plain(rows), plain(after), before);
  const known = new Set(before.map(({ id }) => id));
  // O relógio do emulador é o do computador, com pouca folga.
  for (const { id, added_at: at } of rows) if (!known.has(id) && Math.abs(Date.now() - at) > 600_000) throw new Error(`${what}: a data da linha nova é ${at}`);
  return rows;
}

// --- As janelas ---

const FIELD = `top().querySelector('input[aria-label="Nome da carta"]')`;
const CHOICE = `document.querySelector('dialog.sheet[open] .card-choice')`;
const inChoice = (find) => `${CHOICE}?.querySelector(${JSON.stringify(find)})`;
const COPIES = inChoice('.stepper input');
const PROXY = `button('Proxy')`;
const rowOf = (name) => `[...document.querySelectorAll('.found-cards .card-row')].find((row) => row.querySelector('.card-name').textContent === ${JSON.stringify(name)})?.querySelector('.card-open')`;
const chosen = (label) => run(`[...top().querySelectorAll('.field-label')].find((one) => one.querySelector('span').textContent === ${JSON.stringify(label)})?.querySelector('select').selectedOptions[0]?.text ?? ''`);
const listOf = (label) => `[...top().querySelectorAll('.field-label')].find((one) => one.querySelector('span').textContent === ${JSON.stringify(label)})?.querySelector('select')`;
const isPressed = () => run(`${PROXY}?.ariaPressed`);

const isFinderOpen = () => until('a busca não abriu', () => run(`!!${FIELD}`), 20_000);
/** Abre a busca do lugar que está na tela. */
async function openFinder() {
  await touchButton('Adicionar carta');
  await isFinderOpen();
  await sleep(SETTLES);
}
/** Procura e espera a carta aparecer. O mesmo texto não se escreve de novo. */
async function search(name, typed = name) {
  await run(`(() => {
    const field = ${FIELD};
    if (field.value === ${JSON.stringify(typed)}) return;
    field.value = ${JSON.stringify(typed)};
    field.dispatchEvent(new Event('input', { bubbles: true }));
  })()`);
  await until(`a busca não achou "${name}"`, () => run(`!!${rowOf(name)} && document.querySelector('.found-cards').ariaBusy === 'false'`), 40_000);
}
const isReady = () => until('as edições não vieram', () => run(`!!${CHOICE} && ${listOf('Edição')}?.options.length === 2 && !/Procurando|Conferindo/.test(${CHOICE}.innerText)`), 40_000);
/** Procura a carta e abre a janela dela. */
/** Quanto da lista de cartas achadas está à vista. */
const listHeight = () => run(`(() => {
  const list = document.querySelector('.found-cards');
  const [box, sheet] = [list.getBoundingClientRect(), list.closest('dialog').getBoundingClientRect()];
  const end = Math.min(box.bottom, sheet.bottom, visualViewport.height);
  return 'a lista de cartas achadas tem ' + Math.round(box.height) + ' px, ' + Math.max(0, Math.round(end - Math.max(box.top, sheet.top))) + ' à vista, e a janela, ' + Math.round(sheet.height);
})()`);
async function openChoice(name, typed) {
  await search(name, typed);
  // Deitado, a carta achada fica atrás do teclado, e a pessoa o baixa para vê-la.
  if (await run('screen.width > screen.height')) {
    if (isTyping()) console.log(`::warning::deitado, com o teclado aberto: ${await listHeight()}`);
    await lowerKeyboard();
  }
  await touch(`"${name}"`, rowOf(name));
  await isReady();
  same('a janela da carta', await heading(), name);
  await sleep(SETTLES);
}
async function more(count) {
  await touch('"Uma a mais"', inChoice('.stepper [aria-label="Uma a mais"]'), count - 1);
  await until(`não ficou em ${count}`, async () => (await run(`${COPIES}.value`)) === String(count), 5_000);
}
const isBack = () => until('a janela da carta não fechou', async () => !(await isSheetOpen()), 15_000);
async function add() {
  await touchButton('Adicionar');
  await isBack();
}
async function undo(words, before) {
  await sleep(SETTLES);
  await touchButton('Desfazer');
  await said(words);
  holds('desfeito', before, before);
  await sleep(SETTLES);
}
/** Fecha o que estiver aberto, pelo Voltar. */
async function closeAll() {
  for (let left = 5; left && (await dialogs()); left -= 1) {
    back();
    await sleep(900);
  }
  same('as janelas abertas', await dialogs(), 0);
}
/** O local, com a rede de mentira valendo e a busca aberta. */
async function begin(place = HOME) {
  await enter(place);
  await net.connect();
  const { rows } = bank();
  await openFinder();
  return rows;
}
/** O que a janela da carta tem escolhido. */
const choices = async () => {
  const [edition, finish, condition, place] = [await chosen('Edição'), await chosen('Acabamento'), await chosen('Condição'), await chosen('Local')];
  return `${edition.replace(/ · .*/, '')} | ${finish} | ${condition} | proxy ${await isPressed()} | ${await run(`${COPIES}?.value`)} | ${place}`;
};
const DEFAULTS = `Ensaio | Comum | NM · Praticamente nova | proxy false | 1 | ${HOME}`;

/** Ao abrir, sem rolar, o nome da carta está inteiro à vista. */
async function nameIsSeen(what) {
  const wrong = await run(`(() => {
    const title = top().querySelector('h2');
    const { left, top: up, right, bottom, width, height } = title.getBoundingClientRect();
    const { offsetTop, height: seen } = visualViewport;
    if (up < offsetTop - 0.5 || bottom > offsetTop + seen + 0.5 || left < -0.5 || right > innerWidth + 0.5) return 'fora da tela, de ' + Math.round(up) + ' a ' + Math.round(bottom) + ', com ' + Math.round(seen) + ' à vista';
    const over = document.elementFromPoint(left + width / 2, up + height / 2);
    return title.contains(over) ? '' : 'coberto por "' + (over?.className || over?.tagName) + '"';
  })()`);
  if (wrong) throw new Error(`${what}, ao abrir, o nome da carta está ${wrong}`);
}
/** "Adicionar" e o local à vista sem rolar. */
async function footIsSeen(what) {
  for (const [label, find] of [['"Adicionar"', `button('Adicionar')`], ['o local', listOf('Local')]]) {
    const isSeen = await run(`(() => {
      const one = ${find};
      const box = one.getBoundingClientRect();
      return one.contains(document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2)) && box.top >= visualViewport.offsetTop - 0.5 && box.bottom <= visualViewport.offsetTop + visualViewport.height + 0.5;
    })()`);
    if (!isSeen) throw new Error(`${what}: ${label} não está à vista sem rolar`);
  }
}
async function windowFits(scale) {
  await stop();
  shell(`settings put system font_scale ${scale}`);
  await sleep(3_000);
  const all = [
    ...['Edição', 'Acabamento', 'Condição', 'Local'].map((label) => [`a lista "${label}"`, listOf(label)]), ['"Proxy"', PROXY], ['o campo das cópias', COPIES],
    ...['Uma a menos', 'Uma a mais'].map((label) => [`"${label}"`, inChoice(`.stepper [aria-label="${label}"]`)]), ...named('Cancelar', 'Adicionar'),
  ];
  const notes = [];
  for (const [side, what] of [[0, 'de pé'], [1, 'deitado']]) {
    const before = await begin();
    if (side) {
      await turn(side);
      await calibrate();
    }
    await openChoice(LARGE);
    await shot(`letra-${scale}-abre-${side}`);
    await nameIsSeen(what);
    if (!side) await footIsSeen(what);
    await reaches(what, all);
    await write(COPIES, '2');
    if (!side && (await run('visualViewport.height > screen.height * 0.8'))) throw new device.Unproven('o teclado do Android não abriu');
    await shot(`letra-${scale}-teclado-${side}`);
    await reaches(`${what} e com o teclado`, [[`a lista "Local"`, listOf('Local')], ...named('Adicionar')]);
    await add();
    await said(`${LARGE}: 2 cópias em ${HOME}`);
    await shot(`letra-${scale}-entrou-${side}`);
    holds(`${what}, gravado`, before, [...before, fresh(LARGE, HOME, { quantity: 2 })]);
    await reaches(`a barra, ${what}`, named('Desfazer', 'Fechar'));
    await undo(`Desfeito: 2 cópias de ${LARGE} saíram de ${HOME}`, before);
    notes.push(what);
  }
  return `${notes.join(' e ')}: o nome à vista ao abrir, e tudo ao alcance do dedo, também com o teclado`;
}

/** Com a letra e os botões menores, a janela inteira cabe na tela. */
const tall = (step) => async () => {
  await stop();
  shell('wm density 300');
  await sleep(3_000);
  try {
    return await step();
  } catch (error) {
    await shot('como-falhou').catch(() => {});
    throw error;
  } finally {
    shell('wm density reset');
    await sleep(3_000);
  }
};
/** O que o dedo acha na janela da carta, sem rolar: o nome e o meio de cada um. */
const inSight = async () => {
  const finds = [
    ...['Edição', 'Acabamento', 'Condição', 'Local'].map((label) => [`a lista "${label}"`, listOf(label)]), ['Proxy', PROXY],
    ...['Uma a menos', 'Uma a mais'].map((label) => [label, inChoice(`.stepper [aria-label="${label}"]`)]), ['Cancelar', `button('Cancelar')`], ['Adicionar', `button('Adicionar')`],
  ];
  return run(`[${finds.map(([label, find]) => `[${JSON.stringify(label)}, ${find}]`).join(', ')}].flatMap(([label, one]) => {
    const box = one.getBoundingClientRect();
    const at = [box.left + box.width / 2, box.top + box.height / 2];
    return one.contains(document.elementFromPoint(...at)) ? [{ label, at }] : [];
  })`);
};
/**
 * Toques em dobro numa carta da busca, no ponto em que a janela dela põe cada botão e cada lista: ela
 * abre como abriria com um toque. A lista do Android abre com o dedo a encostar, antes do clique.
 */
async function leftoverOnChoice(needed) {
  const before = await begin();
  // Várias linhas na tela, para uma ficar onde a janela põe cada botão.
  const showRows = async () => {
    await search(SPOTTED, 'Carta 90');
    if (!(await run('visualViewport.height < screen.height * 0.8'))) return;
    back();
    await sleep(1_500);
    same('a busca, com o teclado fechado', await dialogs(), 1);
  };
  await showRows();
  const rows = await run(`[...document.querySelectorAll('.found-cards .card-open')].map((one) => { const { left, top, right, bottom } = one.getBoundingClientRect(); return { name: one.querySelector('.card-name').textContent, box: [left, top, right, bottom] }; })`);
  await touch(`"${SPOTTED}"`, rowOf(SPOTTED));
  await isReady();
  await sleep(SETTLES);
  const defaults = await choices();
  same('com um toque só', defaults, DEFAULTS);
  const pairs = (await inSight()).flatMap(({ label, at }) => {
    const row = rows.find(({ box }) => at[0] > box[0] + 4 && at[0] < box[2] - 4 && at[1] > box[1] + 4 && at[1] < box[3] - 4);
    return row ? [{ label, at, name: row.name }] : [];
  });
  await touchButton('Cancelar');
  await isBack();
  const labels = pairs.map(({ label }) => label).join(', ');
  if (!pairs.length || (needed && !labels.includes(needed))) throw new device.Unproven(`as cartas da busca só ficam onde a janela põe: ${labels || 'nada'}`);
  const [notes, wrong] = [[], []];
  for (const [times, pause] of [...RHYTHMS, [3, 0.2]]) {
    for (const { label, at, name } of pairs) {
      await sleep(SETTLES);
      const { note, isListOpen, own } = await tapOnList(`"${name}", onde fica ${label}`, toScreen(...at), times, pause);
      const bad = [];
      if (isListOpen) {
        bad.push('a lista do Android abriu');
        await shot(`sobrou-${label.replaceAll('"', '')}`);
        await closeList(own);
      }
      const open = await windows();
      if (open !== `Adicionar carta e ${name}`) bad.push(`ficou aberto "${open}"`);
      if (await isSheetOpen()) {
        await isReady();
        const now = await choices();
        if (now !== defaults) {
          bad.push(`a janela ficou com ${now}; ${await clickTimes()}`);
          await shot(`mudou-${label.replaceAll('"', '')}`);
          if (await run(`button('Adicionar').disabled || button('Adicionar').ariaDisabled === 'true'`)) {
            bad.push('"Adicionar" está desligado');
            await closeAll();
          }
        }
        if (now !== defaults && (await isSheetOpen())) {
          // O que a pessoa gravaria, sem reparar.
          await touchButton('Adicionar');
          await isBack();
          await said(name);
          const known = new Set(before.map(({ id }) => id));
          bad.push(`o banco recebeu ${bank().rows.filter(({ id }) => !known.has(id)).map((row) => `${row.quantity} ${row.name}, ${row.finish} ${row.condition}, em ${row.place ?? 'Sem local'}`).join(' e ') || 'nada de novo'}`);
          await sleep(SETTLES);
          await touchButton('Desfazer');
          await said('Desfeito');
          // A barra empurra as cartas, e o local errado ficaria para a próxima.
          await closeAll();
        }
      }
      holds(note, before, before);
      if (bad.length) wrong.push(`${note}: ${bad.join('; ')}`);
      else notes.push(note);
      if (await isSheetOpen()) {
        await touchButton('Cancelar');
        await isBack();
      }
      if (!(await dialogs())) {
        await sleep(SETTLES);
        await openFinder();
        await showRows();
      }
    }
  }
  if (wrong.length) throw new Error(`${wrong.join('. ')}. Certos: ${notes.join('; ') || 'nenhum'}`);
  return notes.join('; ');
}

await prove(out, apart({
  'o arquivo entra pela tela': () => {
    makeFile(FILE, (put) => {
      for (let i = 1; i <= LINES; i += 1) put(i, HOME, numberOf(TWIN) === i ? { quantity: 3, tags: '["ramp"]' } : undefined);
    }, ALL);
    return bring(apk, FILE, LINES);
  },
  'ensaio: "Adicionar" deitado, com letra 2,0 e o teclado': restoring(async () => {
    const seen = [];
    await stop();
    shell('settings put system font_scale 2.0');
    await sleep(3_000);
    for (let time = 1; time <= 4; time += 1) {
      const before = await begin();
      await turn(1);
      await calibrate();
      await openChoice(LARGE);
      const parts = [['Edição', listOf('Edição')], ['Acabamento', listOf('Acabamento')], ['Condição', listOf('Condição')], ['cópias', COPIES], ['Local', listOf('Local')]];
      const sizes = [];
      for (const [label, find] of parts) sizes.push(`${label} ${await run(`(() => { const one = ${find}; const box = one.getBoundingClientRect(), up = one.closest('.card-fields')?.getBoundingClientRect(); return Math.round(box.top) + ' a ' + Math.round(box.bottom) + ' em ' + Math.round(up?.top) + ' a ' + Math.round(up?.bottom); })()`)}`);
      await write(COPIES, '2');
      await shot(`vez-${time}-teclado`);
      await run(`(() => {
        window.trail = [];
        const say = (what, target) => trail.push(Math.round(performance.now()) + ' ' + what + ' ' + target.tagName + ' ' + (target.ariaLabel ?? target.innerText ?? '').trim().slice(0, 20));
        for (const type of ['pointerdown', 'click', 'submit', 'focusin']) addEventListener(type, (event) => say(type + (event.clientY ? ' em ' + Math.round(event.clientX) + ',' + Math.round(event.clientY) : ''), event.target), true);
        visualViewport.addEventListener('resize', () => trail.push(Math.round(performance.now()) + ' altura ' + Math.round(visualViewport.height)));
      })()`);
      const spot = await aim('"Adicionar"', `button('Adicionar')`);
      const at = await run(`(() => { const box = button('Adicionar').getBoundingClientRect(); return [box.left, box.top, box.right, box.bottom].map(Math.round).join(' '); })()`);
      const was = isTyping();
      tapAt(spot);
      await sleep(1_000);
      await shot(`vez-${time}-depois-de-1-s`);
      await sleep(4_000);
      const now = bank().rows;
      seen.push(`vez ${time}: ${sizes.join('; ')}. Botão em ${at}, teclado ${was ? 'aberto' : 'fechado'} antes; ${JSON.stringify(await run('trail'))}; janelas ${await windows()}; barra "${await run(BAR)}"; linhas de ${before.length} para ${now.length}`);
      console.log(`  ${seen.at(-1)}`.replaceAll('\n', ' '));
      await stop();
      shell('settings put system user_rotation 0');
      await sleep(1_500);
    }
    return 'medido';
  }),
}));
