// Editar o que as cartas da coleção são, no Android, com cartas inventadas: a condição, o acabamento,
// o proxy, a troca, as etiquetas e a edição, numa linha, em parte das cópias e em várias marcadas; o
// desfazer; a linha que se junta a outra; os toques em dobro; a letra 2,0 com o teclado aberto e com o
// aparelho girado; e o aplicativo morto no meio da gravação.
//
//   node tools/ci/app-edit.mjs <novo.apk> <pasta de saída>
//
// O modo avião fica ligado do começo ao fim. As edições vêm de uma rede de mentira, que responde pela
// depuração do WebView. A lista das edições é a do Android, e nela quem escolhe é a página, e não o
// dedo. O que se diz do dedo, do banco e da morte está no app-owned.mjs.
import { sleep } from './chrome.mjs';
import * as device from './app-device.mjs';
import { fakeNet } from './app-net.mjs';
import {
  BIG, HOME, MANY, NEW, SETTLES, aim, bank, bring, calibrate, closeList, counted, cutsDuring, deliberate, enter, grouped, heading, isSheetOpen, leftoverOnCard, leftoverOnList, makeFile, nameOf, named, openCard, opensCalm, pick, proves, reach, reaches, restoring, said, same, sameRows, select, tapAt, tapFast, tapOnList, toScreen, touch, touchButton, turn, windows, withRow, write,
} from './app-owned.mjs';

const { apart, dialogs, prove, run, shell, shot, stop, until } = device;
const [apk, out] = process.argv.slice(2);
const FILE = 'ensaio-editar.db';

// --- O arquivo ---

/** Cada passo muda as suas cartas, e a mudança fica: um não depende do que o outro deixou. */
const [ONE, PART, JOINED, JOINED_PART, REAL, SAME, SHINY, WORN, TAGGED, BARE, PRINTED, AWAY, LARGE, TWICE, COVERED] = [5, 8, 12, 13, 15, 20, 21, 22, 25, 26, 30, 31, 33, 36, 38].map(nameOf);
/** O que foge do comum, pelo número da carta. */
const SPECIAL = {
  5: { quantity: 3, finish: 'foil', condition: 'DMG', trade: 1, tags: '["removal","ramp"]' },
  8: { quantity: 4, tags: '["ramp"]' },
  12: { quantity: 3, tags: '["ramp"]' }, 13: { quantity: 4, tags: '["ramp"]' }, 15: { quantity: 3 },
  20: { quantity: 2, tags: '["ramp"]' }, 21: { quantity: 1, finish: 'foil', condition: 'SP', trade: 1 },
  22: { quantity: 3, finish: 'etched', condition: 'HP', proxy: 1, tags: '["draw"]' },
  25: { quantity: 2, tags: '["ramp","draw"]' }, 26: { quantity: 1 },
  30: { quantity: 3, condition: 'SP', trade: 1, tags: '["draw"]' }, 31: { quantity: 2 },
  33: { quantity: 4, tags: '["ramp"]' }, 36: { quantity: 4 }, 38: { quantity: 4 },
};
/** As que morrem ao mudar uma cópia de quatro, uma por volta. */
const DYING = 45;
const LINES = 60;
function fill(add) {
  for (let i = 1; i <= LINES; i += 1) add(i, HOME, i >= DYING ? { quantity: 4, tags: '["ramp"]' } : SPECIAL[i]);
  // Iguais a outra em tudo, menos no acabamento ou em ser proxy. A data também é outra.
  for (const i of [12, 13]) add(i, HOME, { quantity: 2, finish: 'foil', tags: '["draw"]', day: 500 + i });
  add(15, HOME, { quantity: 2, proxy: 1, tags: '["draw"]', day: 515 });
  for (let i = 1_001; i <= 1_000 + MANY; i += 1) add(i, BIG);
}
/** A linha do "Fichário" com este nome e estas marcas. */
function find(rows, name, marks = {}) {
  const found = rows.filter((row) => row.place === HOME && row.name === name && Object.entries(marks).every(([key, value]) => row[key] === value));
  if (found.length !== 1) throw new Error(`o banco tem ${found.length} linhas de "${name}" com ${JSON.stringify(marks)}`);
  return found[0];
}
/** `count` cópias de uma linha viram uma linha nova, com a data e as etiquetas dela. */
const splitOff = (rows, row, count, change) => [...withRow(rows, row, { quantity: row.quantity - count }), { ...row, id: NEW, quantity: count, ...change }];

// --- A tela ---

const FINISHES = { nonfoil: 'Comum', foil: 'Foil', etched: 'Etched' };
const TAGS = { ramp: 'Ramp', draw: 'Compra', removal: 'Remoção' };
/** O nome falado de uma linha, que diz tudo o que ela é. Sem internet, a edição não tem nome. */
const spoken = (row, editionOf) => [
  row.name, counted(row.quantity, 'cópia', 'cópias'), editionOf(row), FINISHES[row.finish], row.condition, row.proxy && 'Proxy', row.for_trade && 'Troca', ...JSON.parse(row.tags ?? '[]').map((tag) => TAGS[tag]),
].filter(Boolean).join(', ');
/** A lista mostra destas cartas o que o banco tem, linha por linha. */
async function listShows(names, editionOf = () => 'Buscando a edição') {
  const { rows } = bank();
  for (const name of names) {
    const wanted = rows.filter((row) => row.place === HOME && row.name === name).map((row) => spoken(row, editionOf)).sort().join(' | ');
    await reach(name);
    await until(`as linhas de "${name}"`, async () => {
      const shown = await run(`[...document.querySelectorAll('.line')].filter((line) => line.querySelector('.card-name').textContent === ${JSON.stringify(name)}).map((line) => line.querySelector('.card-open').ariaLabel)`);
      same('a lista', shown.sort().join(' | '), wanted);
      return true;
    }, 10_000);
  }
}

// --- A janela de editar ---

const inMenu = (kind) => `[...top().querySelectorAll('.action')].find((one) => one.querySelector('.action-label')?.textContent === ${JSON.stringify(kind)})`;
const inSheet = (find) => `document.querySelector('dialog.sheet[open]')?.querySelector(${JSON.stringify(find)})`;
const COUNT = inSheet('.stepper input');
const says = () => run(`document.querySelector('dialog.sheet[open]')?.innerText.replace(/\\s+/g, ' ') ?? ''`);
const inForm = (kind) => until(`"${kind}" não abriu`, () => run(`!!${inSheet('.dialog-start')}`), 10_000);
/** Abre "Editar" e, com `kind`, escolhe o que mudar. */
async function openEdit(kind) {
  await touchButton('Editar');
  await until('a janela de editar não abriu', async () => (await isSheetOpen()) && (await run(`!!${inMenu('Condição')}`)), 15_000);
  // Os toques numa janela que acabou de trocar não valem.
  await sleep(SETTLES);
  if (!kind) return;
  await touch(`"${kind}"`, inMenu(kind));
  await inForm(kind);
  await sleep(SETTLES);
}
/** Deixa a janela em `count` cópias. */
async function copies(count) {
  const now = Number(await run(`${COUNT}.value`));
  await touch('"Uma a menos"', inSheet('.stepper [aria-label="Uma a menos"]'), now - count);
  await until(`não ficou em ${count}`, async () => (await run(`${COUNT}.value`)) === String(count), 5_000);
}
const isShut = () => until('a janela de editar não fechou', async () => !(await isSheetOpen()), 10_000);
async function choose(value) {
  await touchButton(value);
  await isShut();
}
async function change(kind, value, count) {
  await openEdit(kind);
  if (count) await copies(count);
  await choose(value);
}
/** Muda uma linha pela carta ampliada, que continua aberta. */
const changeRow = (name, marks, ...rest) => async () => {
  await openCard(find(bank().rows, name, marks));
  await change(...rest);
};
const staysOpen = (name) => async () => same('a carta aberta', await run(`document.querySelector('dialog[open]')?.ariaLabel`), name);
/** Uma mudança numa linha, com o desfazer, conferida no banco e na lista. */
const provesRow = (name, marks, kind, value, count, words, expected) => proves({
  change: changeRow(name, marks, kind, value, count),
  words,
  expected: (rows) => expected(rows, find(rows, name, marks)),
  look: staysOpen(name),
  shows: () => listShows([name]),
});
const KINDS = ['Condição', 'Acabamento', 'Edição', 'Etiquetas', 'Proxy', 'Para troca'];
const NM = 'NM · Praticamente nova';
/** Os que a carta em NM pode escolher. */
const VALUES = ['SP · Pouco usada', 'MP · Usada', 'HP · Muito usada', 'DMG · Danificada'];
const [SP, MP, HP] = VALUES;
/** Tudo na janela de editar fica ao alcance do dedo, e ela grava com o teclado aberto e deitada. */
async function windowFits(scale) {
  await stop();
  shell(`settings put system font_scale ${scale}`);
  await sleep(3_000);
  const menu = KINDS.map((kind) => [`"${kind}"`, inMenu(kind)]);
  const steps = [['o campo das cópias', COUNT], ['"Uma a menos"', inSheet('.stepper [aria-label="Uma a menos"]')], ['"Uma a mais"', inSheet('.stepper [aria-label="Uma a mais"]')]];
  const form = [...steps, ...named(...VALUES, 'Cancelar')];
  const tags = named(...Object.values(TAGS), 'Cancelar', 'Gravar');
  for (const [side, what] of [[0, 'de pé'], [1, 'deitado']]) {
    await enter(HOME);
    const { rows: before } = bank();
    const row = find(before, LARGE);
    await openCard(row);
    await openEdit();
    if (side) {
      await turn(side);
      await calibrate();
    }
    same(`${what}, a janela`, await heading(), `Editar ${LARGE}`);
    await reaches(`o menu, ${what}`, [...menu, ...named('Cancelar')]);
    await shot(`letra-${scale}-menu-${side}`);
    await touch('"Etiquetas"', inMenu('Etiquetas'));
    await inForm('Etiquetas');
    await sleep(SETTLES);
    await reaches(`as etiquetas, ${what}`, tags);
    await shot(`letra-${scale}-etiquetas-${side}`);
    await touchButton('Cancelar');
    await isShut();
    await sleep(SETTLES);
    await openEdit('Condição');
    await reaches(`a condição, ${what}`, form);
    if (side) await copies(1);
    else {
      // O teclado fica aberto até o toque que grava.
      await write(COUNT, '1');
      if (await run('visualViewport.height > screen.height * 0.8')) throw new device.Unproven('o teclado do Android não abriu');
      await reaches(`a condição, ${what} e com o teclado`, form);
    }
    await shot(`letra-${scale}-condicao-${side}`);
    await choose(SP);
    await said(`${LARGE}, 1 cópia: agora SP`);
    sameRows(`${what}, gravado`, bank().rows, splitOff(before, row, 1, { condition: 'SP' }), before);
    await sleep(SETTLES);
    await touchButton('Desfazer');
    await said('Desfeito');
    sameRows(`${what}, desfeito`, bank().rows, before);
  }
  return 'de pé, também com o teclado, e deitado: o menu, as cópias, os valores, as etiquetas e "Gravar" ao alcance do dedo';
}

/** Traz a carta dos toques em dobro de volta a NM. */
const toNew = async (row) => {
  if (row.condition === 'NM') return;
  await openCard(row);
  await change('Condição', NM);
  await said(`${TWICE}: agora NM`);
};

// --- A rede de mentira ---

const ORACLE = '00000030-0000-4000-9000-000000000000';
const [OWN, OTHER_SET, ONLY_FOIL] = [
  { id: '00000030-0000-4000-8000-000000000000', set: 'tst', set_name: 'Ensaio', collector_number: '30', released_at: '2024-01-01', finishes: ['nonfoil'] },
  { id: '00000030-0000-4000-8000-000000000077', set: 'alt', set_name: 'Outro ensaio', collector_number: '77', released_at: '2025-01-01', finishes: ['nonfoil', 'foil'] },
  { id: '00000030-0000-4000-8000-000000000088', set: 'bri', set_name: 'Ensaio brilhante', collector_number: '88', released_at: '2026-01-01', finishes: ['foil'] },
];
const net = fakeNet([{ name: PRINTED, oracle: ORACLE, editions: [ONLY_FOIL, OTHER_SET, OWN] }]);

await prove(out, apart({
  'o arquivo entra pela tela': () => {
    makeFile(FILE, fill);
    return bring(apk, FILE, LINES + 3 + MANY);
  },
  'uma linha: condição, acabamento, proxy e troca, e o desfazer de cada um': async () => {
    const notes = [];
    for (const [kind, value, to, words] of [
      ['Condição', HP, { condition: 'HP' }, 'agora HP'],
      ['Acabamento', 'Etched', { finish: 'etched' }, 'agora Etched'],
      ['Proxy', 'É proxy', { proxy: 1 }, 'agora é proxy'],
      ['Para troca', 'Tirar da troca', { for_trade: 0 }, 'fora da troca'],
    ]) {
      await provesRow(ONE, {}, kind, value, 0, `${ONE}: ${words}`, (rows, row) => withRow(rows, row, to));
      notes.push(words);
    }
    return `${notes.join(', ')}; o id, as etiquetas e a data ficam, e cada desfazer traz a linha de antes`;
  },
  'parte das cópias: 1 de 4 muda de condição, e o desfazer volta a uma linha': () =>
    provesRow(PART, { condition: 'NM' }, 'Condição', SP, 1, `${PART}, 1 cópia: agora SP`, (rows, row) => splitOff(rows, row, 1, { condition: 'SP' })),
  'a linha que fica igual a outra se soma a ela, e o desfazer separa as duas': () =>
    provesRow(JOINED, { finish: 'nonfoil' }, 'Acabamento', 'Foil', 0, `${JOINED}: agora Foil`, (rows, row) => {
      const twin = find(rows, JOINED, { finish: 'foil' });
      return withRow(withRow(rows, row, null), twin, { quantity: 5, tags: '["draw","ramp"]' });
    }),
  'uma cópia que fica igual a outra linha se soma a ela, que guarda as próprias etiquetas': () =>
    provesRow(JOINED_PART, { finish: 'nonfoil' }, 'Acabamento', 'Foil', 1, `${JOINED_PART}, 1 cópia: agora Foil`, (rows, row) =>
      withRow(withRow(rows, row, { quantity: 3 }), find(rows, JOINED_PART, { finish: 'foil' }), { quantity: 3 })),
  'o proxy e a carta real iguais não se misturam ao mudar a condição': async () => {
    // A cada volta, a que muda fica igual à outra em tudo, menos em ser proxy.
    await provesRow(REAL, { proxy: 1 }, 'Condição', SP, 0, `${REAL}: agora SP`, (rows, row) => withRow(rows, row, { condition: 'SP' }));
    await provesRow(REAL, { proxy: 0 }, 'Condição', SP, 1, `${REAL}, 1 cópia: agora SP`, (rows, row) => splitOff(rows, row, 1, { condition: 'SP' }));
    await provesRow(REAL, { proxy: 1 }, 'Condição', NM, 1, `${REAL}, 1 cópia: agora NM`, (rows, row) => splitOff(rows, row, 1, { condition: 'NM' }));
    const rows = bank().rows.filter(({ name }) => name === REAL);
    const count = (proxy) => rows.filter((row) => row.proxy === proxy).reduce((sum, { quantity }) => sum + quantity, 0);
    same('as cópias reais e as proxies', `${count(0)} e ${count(1)}`, '3 e 2');
    return `${rows.map((row) => `${row.quantity} ${row.condition}${row.proxy ? ' proxy' : ''}`).join(', ')}`;
  },
  'várias marcadas, com condições diferentes: muda só o que se escolheu': async () => {
    const names = [SAME, SHINY, WORN];
    const all = (kind, value, words, to) => proves({
      change: async () => {
        await pick(...names);
        await openEdit();
        same('no menu, as condições', await run(`${inMenu('Condição')}.querySelector('.action-value').textContent`), 'Várias');
        same('no menu, a edição', await run(`!!${inMenu('Edição')}`), false);
        await touch(`"${kind}"`, inMenu(kind));
        await inForm(kind);
        await sleep(SETTLES);
        await choose(value);
      },
      words,
      expected: (rows) => names.reduce((now, name) => withRow(now, find(now, name), to), rows),
      shows: () => listShows(names),
    });
    // Uma já é Foil, e outra já está para troca: elas ficam como estão.
    await all('Acabamento', 'Foil', 'agora Foil', { finish: 'foil' });
    await all('Para troca', 'Pôr para troca', 'agora para troca', { for_trade: 1 });
    await all('Condição', MP, 'agora MP', { condition: 'MP' });
    return `${names.join(', ')}: Foil, para troca e MP, com o proxy, as etiquetas e as cópias de cada uma`;
  },
  'etiqueta: pôr e tirar, sem perder as outras da linha': async () => {
    for (const [name, chip, was, tags, words] of [
      [TAGGED, 'Remoção', 'false', '["ramp","draw","removal"]', 'com Remoção'],
      [TAGGED, 'Ramp', 'true', '["draw","removal"]', 'sem Ramp'],
      [BARE, 'Compra', 'false', '["draw"]', 'com Compra'],
    ]) {
      const pressed = () => run(`button(${JSON.stringify(chip)}).ariaPressed`);
      await proves({
        change: async () => {
          await openCard(find(bank().rows, name));
          await openEdit('Etiquetas');
          same(`"${chip}", antes do toque`, await pressed(), was);
          same('"Gravar" parado, sem nada mudado', await run(`button('Gravar').ariaDisabled`), 'true');
          await touchButton(chip);
          await until(`"${chip}" não mudou`, async () => (await pressed()) !== was, 5_000);
          await choose('Gravar');
        },
        words: `${name}: ${words}`,
        expected: (rows) => withRow(rows, find(rows, name), { tags }),
        look: staysOpen(name),
        shows: () => listShows([name]),
      });
    }
    return `${TAGGED} ganhou Remoção e perdeu Ramp; ${BARE}, sem nenhuma, ganhou Compra`;
  },
  'edição, sem internet: a janela diz que não deu, e nada muda': async () => {
    await enter(HOME);
    const { rows: before } = bank();
    await openCard(find(before, AWAY));
    await openEdit('Edição');
    await until('a janela não disse que está sem internet', async () => (await says()).includes('Sem internet'), 60_000);
    const words = await run(`${inSheet('.edition-form [role=status]')}?.innerText.trim()`);
    same('"Gravar" parado', await run(`button('Gravar').ariaDisabled`), 'true');
    tapAt(await aim('"Gravar"', `button('Gravar')`, true));
    await sleep(1_500);
    await shot('edicao-sem-internet');
    same('a janela continua aberta', await isSheetOpen(), true);
    if (!(await run(`!!button('Tentar de novo')`))) throw new Error('a janela não oferece tentar de novo');
    await touchButton('Cancelar');
    await isShut();
    sameRows('sem internet', bank().rows, before);
    return words;
  },
  'edição, com a rede de mentira: trocar de parte das cópias e de todas, e desfazer': async () => {
    // A que a carta já tinha ganha o nome quando a resposta fica guardada, e a lista pode ainda não saber.
    const labels = new Map([OTHER_SET, ONLY_FOIL].map(({ id, set, collector_number }) => [id, `${set.toUpperCase()} ${collector_number} · inglês`]));
    const plain = (rows) => rows.map((row) => (row.name === PRINTED ? { ...row, oracle_id: null } : row));
    await enter(HOME);
    await net.connect();
    const { rows: before } = bank();
    const row = find(before, PRINTED);
    const lists = async (rows) => {
      const label = (text) => text.replace('TST 30 · inglês', 'Buscando a edição');
      const wanted = rows.filter(({ name }) => name === PRINTED).map((one) => spoken(one, ({ printing_id }) => labels.get(printing_id) ?? 'Buscando a edição')).sort().join(' | ');
      await until(`as linhas de "${PRINTED}"`, async () => {
        const shown = await run(`[...document.querySelectorAll('.line')].filter((line) => line.querySelector('.card-name').textContent === ${JSON.stringify(PRINTED)}).map((line) => line.querySelector('.card-open').ariaLabel)`);
        same('a lista', shown.map(label).sort().join(' | '), wanted);
        return true;
      }, 10_000);
    };
    const goes = async (what, edition, hint, count, words, after) => {
      await openEdit('Edição');
      await until('as edições não vieram', () => run(`top().querySelector('.field-label select')?.options.length === 3`), 60_000);
      await select('Edição', edition);
      if (hint) await until(`a janela não disse "${hint}"`, async () => (await says()).includes(hint), 5_000);
      if (count) await copies(count);
      await shot(`edicao-${what}`);
      await choose('Gravar');
      await said(words);
      const { rows } = bank();
      sameRows(what, plain(rows), plain(after), before);
      for (const one of rows.filter(({ printing_id }) => labels.has(printing_id))) same(`${what}, a carta da edição`, one.oracle_id, ORACLE);
      await lists(after);
      // Depois de uma gravação, os toques não valem por 600 ms.
      await sleep(SETTLES);
      await touchButton('Desfazer');
      await said('Desfeito');
      sameRows(`${what}, desfeito`, plain(bank().rows), plain(before));
      await lists(before);
      await sleep(SETTLES);
    };
    await openCard(row);
    await goes('uma', 'BRI 88', 'Esta edição não existe em comum: a carta passa a Foil.', 1, `${PRINTED}, 1 cópia: agora BRI 88 · inglês, Foil`, splitOff(before, row, 1, { printing_id: ONLY_FOIL.id, finish: 'foil' }));
    await goes('todas', 'ALT 77', '', 0, `${PRINTED}: agora ALT 77 · inglês, comum`, withRow(before, row, { printing_id: OTHER_SET.id }));
    net.isKnown();
    return `${net.counts.names} pedidos do nome e ${net.counts.editions} das edições; 1 de 3 foi para a BRI 88 em Foil, e as 3 para a ALT 77`;
  },
  'toques em dobro em "Editar", na carta e na seleção: só abre, e nada é escolhido': async () => {
    await enter(HOME);
    await openCard(LARGE);
    await sleep(SETTLES);
    const onCard = await opensCalm([['"Editar", na carta', `button('Editar')`]]);
    await enter(HOME);
    await pick(LARGE);
    await sleep(SETTLES);
    return `${onCard}; ${await opensCalm([['"Editar", na seleção', `button('Editar')`]])}`;
  },
  'toques seguidos em "Edição" não abrem a lista que a janela põe no mesmo ponto': async () => {
    const [notes, wrong] = [[], []];
    await enter(HOME);
    await net.connect();
    const { rows: before } = bank();
    await openCard(find(before, PRINTED));
    await openEdit();
    const box = (find) => run(`(({ left, top, right, bottom }) => [left, top, right, bottom])((${find}).getBoundingClientRect())`);
    const list = `top().querySelector('.field-label select')`;
    const menu = await box(inMenu('Edição'));
    await touch('"Edição"', inMenu('Edição'));
    const isReady = () => until('as edições não vieram', () => run(`${list}?.options.length === 3`), 20_000).catch(async (error) => {
      throw new Error(`${error.message}. Aberto: ${await windows()}: ${(await says()).slice(0, 300)}. Até aqui: ${[...wrong, ...notes].join('; ')}`);
    });
    await isReady();
    await sleep(SETTLES);
    const lists = await run(`[...top().querySelectorAll('.field-label')].map((one) => ({ label: one.querySelector('span').textContent, box: (({ left, top, right, bottom }) => [left, top, right, bottom])(one.querySelector('select').getBoundingClientRect()) }))`);
    const chosen = () => run(`[...top().querySelectorAll('.field-label')].map((one) => one.querySelector('select').selectedOptions[0].text).join(' | ')`);
    const defaults = await chosen();
    const pairs = lists.flatMap(({ label, box: over }) => {
      const [x, y, right, bottom] = [Math.max(menu[0], over[0]), Math.max(menu[1], over[1]), Math.min(menu[2], over[2]), Math.min(menu[3], over[3])];
      return right - x > 8 && bottom - y > 8 ? [{ label, at: [(x + right) / 2, (y + bottom) / 2] }] : [];
    });
    await touchButton('Cancelar');
    await isShut();
    if (!pairs.length) throw new device.Unproven(`"Edição" fica de ${menu.map(Math.round).join(',')}, e as listas em ${lists.map(({ label, box: at }) => `${label} ${at.map(Math.round).join(',')}`).join(' e ')}`);
    for (const { label, at } of pairs) {
      for (const [times, pause] of [[2, 0], [2, 0.08], [2, 0.15], [2, 0.25], [3, 0.12], [3, 0.2]]) {
        await sleep(SETTLES);
        await openEdit();
        const { note, isListOpen, own } = await tapOnList(`onde fica "${label}"`, toScreen(...at), times, pause);
        const bad = [];
        if (isListOpen) {
          bad.push('a lista do Android abriu');
          await shot('sobrou-na-edicao');
          await closeList(own);
        }
        if (await isSheetOpen()) {
          await isReady();
          if ((await chosen()) !== defaults) {
            bad.push(`a janela ficou com ${await chosen()}`);
            await shot('mudou-na-edicao');
          }
        } else {
          bad.push(`a janela fechou, e ficou aberto "${await windows()}"`);
          await shot('fechou-a-edicao');
        }
        if (bad.length) wrong.push(`${note}: ${bad.join('; ')}`);
        else notes.push(note);
        if (await isSheetOpen()) {
          await touchButton('Cancelar');
          await isShut();
        }
        if (!(await dialogs())) await openCard(find(before, PRINTED));
      }
    }
    const plain = (rows) => rows.map((row) => ({ ...row, oracle_id: null }));
    sameRows('no fim', plain(bank().rows), plain(before));
    if (wrong.length) throw new Error(`${wrong.join('. ')}. Certos: ${notes.join('; ') || 'nenhum'}`);
    return notes.join('; ');
  },
  'a janela com o teclado aberto e com o aparelho girado': restoring(() => windowFits('1.0')),
  'e também com a letra 2,0': restoring(() => windowFits('2.0')),
  'letra 2,0: três toques seguidos no "Uma a menos" tiram três, também com o aviso da junção': restoring(async () => {
    await stop();
    shell('settings put system font_scale 2.0');
    await sleep(3_000);
    await enter(HOME);
    const { rows: before } = bank();
    await openCard(find(before, JOINED_PART, { finish: 'nonfoil' }));
    await openEdit('Acabamento');
    const all = Number(await run(`${COUNT}.value`));
    if (all < 3) throw new device.Unproven(`a linha só tem ${all} cópias`);
    await copies(all - 3);
    await shot('letra-2.0-juncao');
    await touchButton('Cancelar');
    await isShut();
    sameRows('sem escolher, nada muda', bank().rows, before);
    return `de ${all} para ${all - 3}`;
  }),
  'toques em dobro ao abrir a janela, ao escolher e ao gravar fazem uma mudança só': async () => {
    const [notes, wrong] = [[], []];
    await enter(HOME);
    const { rows: before } = bank();
    const row = find(before, TWICE);
    await openCard(row);
    const sheets = () => run(`document.querySelectorAll('dialog.sheet[open]').length`);
    notes.push(await tapFast('em "Editar"', await aim('"Editar"', `button('Editar')`), 2));
    same('depois de "Editar" em dobro, as janelas', await sheets(), 1);
    sameRows('depois de "Editar" em dobro', bank().rows, before);
    notes.push(`ficou ${(await run(`!!${inMenu('Condição')}`)) ? 'no menu' : 'dentro de uma opção'}`);
    await touchButton('Cancelar');
    await isShut();
    await sleep(SETTLES);
    await openEdit();
    notes.push(await tapFast('em "Condição"', await aim('"Condição"', inMenu('Condição')), 2));
    same('depois de "Condição" em dobro, as janelas', await sheets(), 1);
    same('depois de "Condição" em dobro, os valores esperam', await run(`!!button(${JSON.stringify(SP)})`), true);
    sameRows('depois de "Condição" em dobro', bank().rows, before);
    await touchButton('Cancelar');
    await isShut();
    await sleep(SETTLES);
    const saves = async (what, times, words, after) => {
      notes.push(await tapFast(what, await aim(what, `button(${JSON.stringify(what)})`), times));
      await said(words);
      sameRows(`"${what}", ${times} toques`, bank().rows, after, before);
      const shown = await run(`[...document.querySelectorAll('dialog[open]')].map((one) => one.ariaLabel).join(' e ')`);
      if (shown !== TWICE) wrong.push(`"${what}", ${times} toques: gravou uma vez, e ficou aberto "${shown}", em vez da carta`);
      if (await isSheetOpen()) {
        await touchButton('Cancelar');
        await isShut();
      }
      await touchButton('Desfazer');
      await said('Desfeito');
      sameRows(`"${what}", desfeito`, bank().rows, before);
      await sleep(SETTLES);
      if (!(await dialogs())) await openCard(row);
    };
    for (const times of [2, 3]) {
      await openEdit('Condição');
      await copies(1);
      await saves(SP, times, `${TWICE}, 1 cópia: agora SP`, splitOff(before, row, 1, { condition: 'SP' }));
      await openEdit('Etiquetas');
      await touchButton('Ramp');
      await saves('Gravar', times, `${TWICE}: com Ramp`, withRow(before, row, { tags: '["ramp"]' }));
    }
    if (wrong.length) throw new Error(`${wrong.join('; ')}. ${notes.join('; ')}`);
    return notes.join('; ');
  },
  'o toque que sobra num valor não aperta o botão da carta que estava embaixo': () => leftoverOnCard({
    name: COVERED,
    first: async ({ for_trade: isTraded }) => {
      await change('Para troca', isTraded ? 'Tirar da troca' : 'Pôr para troca');
      await said(isTraded ? 'fora da troca' : 'agora para troca');
    },
    kinds: Object.entries({
      'Condição': { [NM]: { condition: 'NM' }, [SP]: { condition: 'SP' }, [MP]: { condition: 'MP' }, [HP]: { condition: 'HP' }, 'DMG · Danificada': { condition: 'DMG' } },
      'Acabamento': { Comum: { finish: 'nonfoil' }, Foil: { finish: 'foil' }, Etched: { finish: 'etched' } },
      'Proxy': { 'É proxy': { proxy: 1 }, 'É carta de verdade': { proxy: 0 } },
      'Para troca': { 'Pôr para troca': { for_trade: 1 }, 'Tirar da troca': { for_trade: 0 } },
    }).map(([kind, values]) => ({ open: () => openEdit(kind), values })),
  }),
  'nem abre a linha da lista que estava embaixo, com uma marcada': () =>
    leftoverOnList({
      name: TWICE,
      open: () => openEdit('Condição'),
      value: MP,
      change: { condition: 'MP' },
      goBack: toNew,
    }),
  'depois da pausa, o toque de propósito vale': () => deliberate({ name: TWICE, other: nameOf(35), open: () => openEdit('Condição'), value: MP, goBack: toNew }),
  'morto no meio de mudar 1 de 4 cópias: inteiro ou nada': async () => {
    const { note } = await cutsDuring(14, 3, [0, 400, 1_500, 800, 3_000, 200, 5_000], async (lap) => {
      const name = nameOf(DYING + lap);
      await enter(HOME);
      const { rows: before } = bank();
      const row = find(before, name);
      await openCard(row);
      await openEdit('Condição');
      await copies(1);
      return { before, after: splitOff(before, row, 1, { condition: 'SP' }), spot: await aim(`"${SP}"`, `button(${JSON.stringify(SP)})`) };
    });
    return note;
  },
  [`morto no meio de mudar ${grouped(MANY)} linhas: inteiro ou nada`]: async () => {
    const { note } = await cutsDuring(12, 3, [100, 340, 700, 500, 1_500], async () => {
      const { rows: before } = bank();
      const isIn = (row) => row.place === BIG;
      const [to, value] = before.find(isIn).condition === 'NM' ? ['SP', SP] : ['NM', NM];
      await enter(BIG);
      await pick();
      await touchButton('Todas');
      await openEdit('Condição');
      return { before, after: before.map((row) => (isIn(row) ? { ...row, condition: to } : row)), spot: await aim(`"${value}"`, `button(${JSON.stringify(value)})`) };
    });
    return note;
  },
}));
