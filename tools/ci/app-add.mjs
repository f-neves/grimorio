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
async function probe(when) {
  await run(`(() => {
    window.probed = null;
    for (const type of ['pointerdown', 'pointerup', 'click']) addEventListener(type, (event) => {
      event.stopImmediatePropagation(); event.preventDefault();
      if (type === 'click') window.probed = { y: event.clientY, off: visualViewport.offsetTop, high: innerHeight, view: visualViewport.height, dpr: devicePixelRatio, screenY: event.screenY, top: window.screenY };
    }, { capture: true, once: true });
  })()`);
  shell('input tap 1170 300');
  const seen = await until('sem toque', () => run('window.probed'), 5_000).catch((error) => error.message);
  console.log(`  ENSAIO ${when}: tela 300 -> ${JSON.stringify(seen)}; a página começa em ${Math.round(300 - seen.y * seen.dpr)} px; conta do roteiro para 0: ${toScreen(0, 0)}`);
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
      await probe('logo depois de medir');
      await sleep(3_000);
      await probe('3 s depois');
    }
    await openChoice(LARGE);
    if (side) await probe('com a carta aberta');
    await shot(`letra-${scale}-abre-${side}`);
    await nameIsSeen(what);
    if (!side) await footIsSeen(what);
    await reaches(what, all);
    await write(COPIES, '2');
    if (!side && (await run('visualViewport.height > screen.height * 0.8'))) throw new device.Unproven('o teclado do Android não abriu');
    await shot(`letra-${scale}-teclado-${side}`);
    await reaches(`${what} e com o teclado`, [[`a lista "Local"`, listOf('Local')], ...named('Adicionar')]);
    if (side) {
      await probe('com o teclado');
      const box = () => run(`JSON.stringify((({ top, bottom }) => ({ top, bottom }))(button('Adicionar').getBoundingClientRect()))`);
      console.log(`  ENSAIO antes da mira ${await box()}, mira ${await aim('"Adicionar"', `button('Adicionar')`)}, depois ${await box()}`);
    }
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

await prove(out, apart(Object.fromEntries(Object.entries({
  'o arquivo entra pela tela': () => {
    makeFile(FILE, (put) => {
      for (let i = 1; i <= LINES; i += 1) put(i, HOME, numberOf(TWIN) === i ? { quantity: 3, tags: '["ramp"]' } : undefined);
    }, ALL);
    return bring(apk, FILE, LINES);
  },
  'num local: entra, a barra diz, e o desfazer a tira': async () => {
    const before = await begin();
    await openChoice(PLACED);
    same('a janela começa', await choices(), DEFAULTS);
    await more(2);
    await add();
    await said(`${PLACED}: 2 cópias em ${HOME}`);
    same('continua só a busca', await dialogs(), 1);
    await shot('entrou');
    const after = [...before, fresh(PLACED, HOME, { quantity: 2 })];
    holds('entrou', before, after);
    await undo(`Desfeito: 2 cópias de ${PLACED} saíram de ${HOME}`, before);
    await openChoice(PLACED);
    await more(2);
    await add();
    await said(`${PLACED}: 2 cópias em ${HOME}`);
    holds('entrou de novo', before, after);
    // Logo depois de a janela da carta fechar, os toques não valem.
    await sleep(SETTLES);
    await touchButton('Fechar');
    await until('a busca não fechou', async () => !(await dialogs()), 10_000);
    await headerIs(HOME, after);
    await until('a carta não está na lista', () => run(`[...document.querySelectorAll('.line .card-name')].length > 0`), 10_000);
    return shelvesAre(after, ALL);
  },
  'em "Sem local": entra, e o desfazer a tira': async () => {
    const before = await begin();
    await openChoice(LOOSE);
    await select('Local', 'Sem local');
    await add();
    await said(`${LOOSE}: 1 cópia sem local`);
    const after = [...before, fresh(LOOSE, null)];
    holds('entrou', before, after);
    await undo(`Desfeito: 1 cópia de ${LOOSE} saiu da coleção`, before);
  },
  'pelo "+" dos locais: a janela começa em "Sem local"': async () => {
    await stop();
    await showShelves();
    await net.connect();
    await sleep(700);
    await calibrate();
    const { rows: before } = bank();
    await touchButton('Adicionar');
    await until('o menu do + não abriu', async () => (await heading()) === 'Adicionar', 15_000);
    await sleep(SETTLES);
    await openFinder();
    await openChoice(SHELVED);
    same('o local', await chosen('Local'), 'Sem local');
    await add();
    await said(`${SHELVED}: 1 cópia sem local`);
    const after = [...before, fresh(SHELVED, null)];
    holds('entrou', before, after);
    await closeAll();
    return shelvesAre(after, ALL);
  },
  'a igual a uma linha se soma a ela, a barra diz com quantas ficou, e o desfazer tira só as novas': async () => {
    const before = await begin();
    const row = before.find(({ name }) => name === TWIN);
    await openChoice(TWIN);
    await more(2);
    await add();
    await said(`${TWIN}: 2 cópias em ${HOME}. Com as iguais, agora são ${row.quantity + 2}`);
    await shot('somou');
    // As etiquetas e a data são as da linha que já estava.
    holds('somou', before, withRow(before, row, { quantity: row.quantity + 2 }));
    await undo(`Desfeito: 2 cópias de ${TWIN} saíram de ${HOME}`, before);
    // Proxy não se soma à carta de verdade.
    await openChoice(TWIN);
    await touch('"Proxy"', PROXY);
    await add();
    await said(`${TWIN}: 1 proxy em ${HOME}`);
    same('a barra não fala das iguais', (await run(BAR)).includes('iguais'), false);
    holds('a proxy à parte', before, [...before, fresh(TWIN, HOME, { proxy: 1 })]);
    await undo(`Desfeito: 1 proxy de ${TWIN} saiu de ${HOME}`, before);
    return `de ${row.quantity} para ${row.quantity + 2}, e de volta; a proxy ficou em outra linha`;
  },
  'a condição, a proxy e as cópias voltam ao padrão na carta seguinte, e o local fica': async () => {
    const before = await begin();
    await openChoice(RESET);
    await select('Edição', 'ALT 77');
    await select('Acabamento', 'Foil');
    await select('Condição', 'HP');
    await select('Local', 'Caixa vazia');
    await touch('"Proxy"', PROXY);
    await until('"Proxy" não ficou marcada', async () => (await isPressed()) === 'true', 5_000);
    await more(3);
    await add();
    await said(`${RESET}: 3 proxies em Caixa vazia`);
    const after = [...before, fresh(RESET, 'Caixa vazia', { printing_id: cardOf(RESET).editions[0].id, finish: 'foil', condition: 'HP', proxy: 1, quantity: 3 })];
    holds('entrou com tudo', before, after);
    await openChoice(NEXT);
    const now = await choices();
    same('na carta seguinte', now, DEFAULTS.replace(HOME, 'Caixa vazia'));
    return now;
  },
  'toques seguidos na carta não mexem em nada na janela dela': () => leftoverOnChoice(),
  'nem numa tela mais alta, com "Proxy" e as cópias à vista': tall(() => leftoverOnChoice('Proxy')),
  'um toque em "Proxy" logo depois de a janela abrir vale': tall(async () => {
    await begin();
    await search(SPOTTED);
    const row = await aim(`"${SPOTTED}"`, rowOf(SPOTTED));
    // Onde "Proxy" está a cada quadro, desde que a janela abre: ela ainda se arruma enquanto as edições vêm.
    const observe = () => run(`(() => {
      const seen = window.opening = { at: 0, boxes: [], hits: [] };
      const look = () => {
        if (window.opening !== seen) return;
        if (document.querySelector('dialog.sheet[open]')) {
          seen.at ||= performance.now();
          const box = ${PROXY}?.getBoundingClientRect();
          if (box) seen.boxes.push({ time: performance.now() - seen.at, x: box.left + box.width / 2, y: box.top + box.height / 2 });
        }
        if (!seen.at || performance.now() - seen.at < 1500) requestAnimationFrame(look);
      };
      look();
      addEventListener('click', (event) => {
        if (window.opening === seen && seen.at) seen.hits.push({ time: performance.now() - seen.at, what: event.target.closest('button')?.innerText.trim() ?? event.target.tagName });
      }, true);
    })()`);
    const notes = [];
    const valid = [];
    let place;
    for (const pause of [0, 0, 0.05, 0.1, 0.15]) {
      await observe();
      if (place) shell(`input tap ${row.join(' ')}; ${pause ? `sleep ${pause}; ` : ''}input tap ${place.join(' ')}`);
      else tapAt(row);
      await isReady();
      await sleep(SETTLES);
      const { boxes: frames, hits } = await run('window.opening');
      if (place) {
        const hit = hits[0];
        const note = hit ? `${Math.round(hit.time)} ms depois de abrir, em "${hit.what}"` : 'nenhum toque chegou com a janela aberta';
        notes.push(note);
        if (hit?.what.toLowerCase() === 'proxy' && hit.time < 600) {
          valid.push(hit.time);
          same(`um toque ${note}, "Proxy" marcada`, await isPressed(), 'true');
        }
      }
      // Onde ela estava uns 100 ms depois de abrir.
      const near = frames.find(({ time }) => time >= 100) ?? frames.at(-1);
      place = toScreen(near.x, near.y);
      await touchButton('Cancelar');
      await isBack();
      await sleep(SETTLES);
    }
    if (!valid.length) throw new device.Unproven(`nenhum toque caiu em "Proxy" logo depois de abrir: ${notes.join('; ')}`);
    return notes.join('; ');
  }),
  '"Adicionar" em dobro põe uma vez só, e não abre outra carta': async () => {
    const before = await begin();
    const [notes, wrong] = [[], []];
    for (const [times, pause] of RHYTHMS) {
      await openChoice(TWICE, 'Carta 90');
      const note = await measured('"Adicionar"', await aim('"Adicionar"', `button('Adicionar')`), times, pause);
      try {
        await said(`${TWICE}: 1 cópia em ${HOME}`);
        holds('o banco', before, [...before, fresh(TWICE, HOME)]);
        same('as janelas', await windows(), 'Adicionar carta');
        notes.push(`${note}, certo`);
      } catch (error) {
        notes.push(`${note}, ERRADO`);
        wrong.push(`${note}: ${error.message.slice(0, 200)}`);
        await shot('adicionar-em-dobro');
        while ((await dialogs()) > 1) {
          back();
          await sleep(900);
        }
      }
      for (let left = 3; left && bank().rows.length > before.length; left -= 1) {
        await sleep(SETTLES);
        await touchButton('Desfazer');
        await said('Desfeito');
      }
      holds('desfeito', before, before);
      await sleep(SETTLES);
    }
    if (wrong.length) throw new Error(`${wrong.join('; ')}. Todos: ${notes.join('; ')}`);
    return notes.join('; ');
  },
  'o "+" tocado em dobro abre uma busca, e ela fica aberta': async () => {
    const notes = [];
    for (const [times, pause] of [...RHYTHMS, [2, 0.23], [2, 0.44], [3, 0.23], [3, 0.44]]) {
      await enter(HOME);
      const [{ rows: before }, page] = [bank(), await path()];
      const spot = await aim('"+"', `button('Adicionar carta')`);
      await countTaps();
      tapAt(spot, times, pause);
      await sleep(3_000);
      // O teclado sobe na primeira abertura, e o toque que cai junto com ele pode não chegar à página.
      const taps = await run('taps');
      const what = `"+", ${times} toques, ${pause * 1_000} ms entre eles, ${taps.length} na página${taps.length > 1 ? ` em ${taps.at(-1) - taps[0]} ms` : ''}`;
      notes.push(what);
      if (!taps.length) throw new device.Unproven(`${what}: nenhum toque chegou`);
      same(`${what}, as janelas`, await windows(), 'Adicionar carta');
      if (!(await run(`document.activeElement === ${FIELD}`))) {
        console.log(`::warning::${what}: o foco saiu do campo do nome, para ${await run('document.activeElement.tagName')}, com o teclado ${isTyping() ? 'aberto' : 'fechado'}`);
        await touch('o campo do nome', FIELD);
        await until(`${what}: tocado, o campo do nome não ganhou o foco`, () => run(`document.activeElement === ${FIELD}`), 5_000);
        await sleep(1_000);
      }
      // O "+" fica onde o teclado sobe: um toque atrasado cai numa tecla. A letra se vê e se apaga.
      const written = await run(`${FIELD}.value`);
      if (written) console.log(`::warning::${what}: um toque caiu no teclado, e o campo ficou com "${written}"`);
      // O primeiro Voltar pode só baixar o teclado.
      const isUp = isTyping();
      back();
      await sleep(1_200);
      if (isUp && (await dialogs())) {
        back();
        await sleep(1_200);
      }
      same(`${what}, as janelas depois do Voltar`, await dialogs(), 0);
      same(`${what}, a página depois do Voltar`, await path(), page);
      sameRows(what, bank().rows, before);
    }
    return notes.join('; ');
  },
  'sem internet: a janela diz, e nada muda': async () => {
    // Sem ligar a rede de mentira.
    await enter(HOME);
    const { rows: before } = bank();
    await openFinder();
    await run(`(() => { const field = ${FIELD}; field.value = 'Nunca Vista'; field.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    await until('a busca não disse que está sem internet', () => run(`/sem internet/i.test(document.querySelector('.found-cards').innerText)`), 60_000);
    const words = await run(`document.querySelector('.found-cards').innerText.replace(/\\s+/g, ' ').trim()`);
    if (/nenhuma carta encontrada/i.test(words)) throw new Error(`sem internet, a tela disse que não achou: ${words}`);
    await shot('sem-internet');
    // A que o aparelho já viu continua à mão, e a janela dela também diz.
    await search(TWIN);
    await touch(`"${TWIN}"`, rowOf(TWIN));
    await until('a janela da carta não disse que está sem internet', () => run(`/Sem internet: só aparecem as edições que este aparelho já viu/.test(${CHOICE}?.innerText ?? '')`), 60_000);
    await shot('edicoes-sem-internet');
    await sleep(SETTLES);
    await touchButton('Cancelar');
    await isBack();
    holds('sem internet', before, before);
    return words;
  },
  'a janela com o teclado aberto e com o aparelho girado': restoring(() => windowFits('1.0')),
  'e também com a letra 2,0': restoring(() => windowFits('2.0')),
  'morto no meio de pôr uma carta: inteiro ou nada': async () => {
    const { note } = await cutsDuring(14, 3, [0, 400, 1_500, 800, 3_000, 200, 5_000], async () => {
      const before = await begin();
      const plain = plainFrom(before);
      const old = before.find(({ name }) => name === DYING);
      await openChoice(DYING);
      await more(2);
      // As cartas que a busca viu também se gravam: a mira só entra depois.
      await sleep(1_500);
      const after = old ? withRow(before, old, { quantity: old.quantity + 2 }) : [...before, fresh(DYING, HOME, { quantity: 2 })];
      return { before: plain(before), after: plain(after), plain, spot: await aim('"Adicionar"', `button('Adicionar')`) };
    });
    return note;
  },
  'no deck, a mesma busca continua certa': async () => {
    await stop();
    await device.start();
    await sleep(700);
    await calibrate();
    const { rows: before } = bank();
    await touchButton('Novo deck');
    await device.fill('Ensaio', 'Criar');
    await until('o deck não foi gravado', async () => (await device.path()).startsWith('/deck/'), 20_000);
    const deck = (await device.path()).replace('/deck/', '');
    await until('o deck não abriu', () => run(`!!button('Adicionar carta')`), 20_000);
    await net.connect();
    await sleep(700);
    await openFinder();
    await openChoice(DECKED);
    const labels = await run(`[...${CHOICE}.querySelectorAll('.field-label span')].map((one) => one.textContent).join(', ')`);
    same('os campos do deck', labels.replace(/, Quantidade.*/, ''), 'Edição, Acabamento, Zona');
    same('sem "Proxy"', await run(`!!${PROXY}`), false);
    await nameIsSeen('no deck');
    await shot('deck');
    await more(2);
    await select('Zona', 'Sideboard');
    await add();
    await until('a tela não disse que adicionou', () => run(`/adicionada\\. Sideboard: 2/.test(document.querySelector('.added')?.innerText ?? '')`), 20_000);
    const { cards } = await ask({ read: { deck } });
    same('o deck no banco', cards.map(({ name, quantity }) => counted(quantity, `cópia de ${name}`, `cópias de ${name}`)).join(', '), `2 cópias de ${DECKED}`);
    holds('a coleção', before, before);
    net.isKnown();
    return labels;
  },
}).filter(([name]) => /entra pela tela|letra 2,0/.test(name)))));
