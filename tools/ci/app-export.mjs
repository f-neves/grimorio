// Exportar a coleção no Android, pela tela e pelo "Salvar como" de verdade, com cartas inventadas: o
// que se grava é o que o banco tem, nos três formatos, de um local e da coleção inteira, com as fichas
// das cartas e sem elas; desistir; o cartão cheio; os toques em dobro; e 5 mil linhas.
//
//   node tools/ci/app-export.mjs <novo.apk> <pasta de saída>
//
// O arquivo é comparado byte a byte com o que este roteiro escreve a partir do banco, por conta própria,
// e não com o que a tela diz. O modo avião fica ligado, e as fichas vêm da rede de mentira do app-net.mjs.
import { execFileSync } from 'node:child_process';
import { rmSync } from 'node:fs';
import { sleep } from './chrome.mjs';
import * as device from './app-device.mjs';
import * as files from './app-files.mjs';
import { fakeNet } from './app-net.mjs';
import {
  BAR, HOME, RHYTHMS, SETTLES, SHELF, aim, bring, calibrate, counted, enter, heading, isTyping, makeFile, nameOf, named, openCard, openSteps, opensCalm, reaches, restoring, said, same, select, showShelves, touchButton, turn, windows,
} from './app-owned.mjs';
import { CARD, DOWNLOADS, accept, cardHolds, ejectCard, fillCard, freeOnCard, insertCard, isOnCard, isOpen, listing, onCard, read, sum } from './app-saveas.mjs';

const { adb, apart, dialogs, prove, root, run, shell, shot, stop, until } = device;
const [apk, out] = process.argv.slice(2);
if (!out) {
  console.log('::error::uso: app-export.mjs <novo.apk> <pasta de saída>');
  process.exit(2);
}

// --- As cartas ---

const LINES = 42;
/** O que foge do comum, pelo número da carta: o que cada formato escreve de um jeito. */
const SPECIAL = {
  1: { quantity: 4, finish: 'foil', condition: 'SP' }, 2: { finish: 'etched', condition: 'DMG', proxy: 1 }, 3: { condition: 'MP', trade: 1, tags: '["ramp"]' }, 4: { condition: 'HP', quantity: 1_234 },
  5: { name: 'Fogo, Gelo e Ar' }, 6: { name: 'O "Grande" Jötun' }, 7: { name: 'Ação; Reação' }, 8: { name: '+2 Maça' }, 9: { name: '=Soma, "de" dois' }, 10: { name: 'Fogo // Gelo' }, 11: { name: "D'Avenant" },
};
const placeOf = (i) => (i <= 30 ? HOME : i <= 40 ? SHELF : null);
const cardNamed = (i) => SPECIAL[i]?.name ?? nameOf(i);
const idOf = (i) => `${String(i).padStart(8, '0')}-0000-4000-8000-000000000000`;
const net = fakeNet(Array.from({ length: LINES }, (_, at) => at + 1).map((i) => ({
  name: cardNamed(i), oracle: `${String(i).padStart(8, '0')}-0000-4000-9000-000000000000`, isKnown: true,
  editions: [{ id: idOf(i), set: 'tst', set_name: 'Ensaio', collector_number: i === 12 ? '12★' : String(i), released_at: '2024-01-01', finishes: ['nonfoil', 'foil', 'etched'] }],
})));

// --- O que o arquivo deve ter ---

let copied = 0;
/** As linhas de um lugar, na ordem do arquivo, com a ficha de cada uma. Sem lugar, todas. */
function lines(place) {
  const name = `exportar-${(copied += 1)}`;
  const db = device.copyDatabase(name);
  device.isWhole(db);
  const all = db.prepare(`SELECT l.name AS place, c.name, c.printing_id AS id, c.finish, c.condition, c.proxy, c.quantity, p.name AS title, p.set_code AS code, p.collector_number AS number, p.lang
    FROM collection c LEFT JOIN locations l ON l.id = c.location_id LEFT JOIN printings p ON p.id = c.printing_id
    WHERE c.deleted_at IS NULL ORDER BY c.added_at, c.rowid`).all();
  db.close();
  for (const end of ['', '-journal']) rmSync(device.at(`${name}.db`) + end, { force: true });
  return place === undefined ? all : all.filter((row) => row.place === place);
}
/** Entre aspas quando a célula tem o que a partiria, e com um apóstrofo quando uma planilha a tomaria por conta. */
const cell = (text) => {
  const marked = /^[=+\-@\t\r]/.test(text) ? `'${text}` : text;
  return /[",;\n\r\t]/.test(text) ? `"${marked.replaceAll('"', '""')}"` : marked;
};
const csv = (separator) => (rows) =>
  `\u{feff}${[
    ['Name', 'Set code', 'Collector number', 'Foil', 'Quantity', 'Condition', 'Scryfall ID', 'Proxy', 'Language'],
    ...rows.map((row) => [
      cell(row.title ?? row.name), cell((row.code ?? '').toUpperCase()), cell(row.number ?? ''), row.finish === 'nonfoil' ? '' : row.finish, row.quantity,
      row.condition === 'NM' ? '' : row.condition, cell(row.id ?? ''), row.proxy ? '1' : '', cell(row.lang ?? ''),
    ]),
  ].map((cells) => cells.join(separator)).join('\n')}`;
const text = (rows) =>
  rows.map((row) => [
    row.quantity, row.title ?? row.name, row.code && `(${row.code.toUpperCase()}) ${row.number}`, row.finish !== 'nonfoil' && `[${row.finish}]`, row.condition !== 'NM' && `{${row.condition}}`, row.proxy && '[P]',
  ].filter(Boolean).join(' ')).join('\n');
/** Como a lista o chama, o fim do nome do arquivo, o que se escreve, e como a resposta o chama. */
const FORMATS = [['CSV, com vírgula', 'csv', csv(','), 'CSV com vírgula'], ['CSV, com ponto e vírgula (Excel)', 'csv', csv(';'), 'CSV com ponto e vírgula'], ['Texto, uma carta por linha', 'txt', text, 'texto']];
const [COMMA] = FORMATS;
const WHOLE = 'Toda a coleção';

// --- A tela ---

const SAVED = 'O arquivo foi salvo.';
const GIVEN_UP = 'O arquivo não foi salvo.';
const FULL = 'Falta espaço para salvar o arquivo.';
const LIST = (label) => `[...top().querySelectorAll('.field-label')].find((one) => one.querySelector('span').textContent === ${JSON.stringify(label)})?.querySelector('select')`;
const word = () => run(`document.querySelector('dialog[open] .file-said')?.innerText.trim() ?? ''`);
const tells = (words) => until(`a janela não disse "${words}"`, async () => {
  const now = await word();
  if (now !== words) throw new Error(`diz "${now}"`);
  return true;
}, 60_000);
/** O que ela diz de um arquivo: o nome é o que a página sugeriu, e não o que o seletor gravou. */
const about = (phrase, name, format = COMMA) => `${phrase} Formato: ${format[3]}. Nome sugerido: ${name}.`;
const savingWords = (name) => `${about('Salvando o arquivo.', name)} Se você fechar esta janela, a gravação continua.`;
/** O que ela diz de um lugar antes de exportar. */
const sizeOf = (rows) => {
  const count = (kind) => rows.filter(({ proxy }) => !!proxy === kind).reduce((all, { quantity }) => all + quantity, 0);
  const [real, proxies] = [count(false), count(true)];
  const parts = [real && counted(real, 'carta', 'cartas'), proxies && counted(proxies, 'proxy', 'proxies')].filter(Boolean);
  return `${parts.join(' · ')} em ${counted(rows.length, 'linha', 'linhas')}.`;
};
/** O nome do arquivo de um lugar, com o dia do aparelho. */
const fileOf = (place, end) => `grimorio-${place.toLowerCase().replaceAll(' ', '-')}-${shell('date +%F')}.${end}`;
const bareNow = () => run(`document.querySelector('dialog[open] .file-bare .dialog-message')?.innerText.trim() ?? ''`);

async function openWindow() {
  await touchButton('Exportar');
  await until('a janela de exportar não abriu', async () => (await heading()) === 'Exportar' && (await run(`!!${LIST('Formato')}`)), 30_000);
  await sleep(SETTLES);
}
/** A primeira abertura depois de iniciar o aplicativo espera um pedaço do código: as outras, não. */
async function warmUp() {
  await openWindow();
  await touchButton('Cancelar');
  await until('a janela não fechou', async () => !(await dialogs()), 10_000);
  await sleep(SETTLES);
}
async function fromShelves() {
  await stop();
  await showShelves();
  await sleep(700);
  await calibrate();
}
const clean = () => shell(`rm -f ${DOWNLOADS}/grimorio*`);
/** Aperta "Exportar" com o dedo e espera o seletor. */
async function press() {
  await touchButton('Exportar');
  await isOpen();
}
/** O arquivo que ficou em Downloads é este, só ele, e tem o que o banco diz. */
function landed(name, wanted) {
  const there = shell(`ls ${DOWNLOADS} | grep '^grimorio' || true`);
  same('os arquivos em Downloads', there, name);
  const found = read(name);
  if (sum(found) === sum(Buffer.from(wanted))) return;
  const [has, needs] = [found.toString().split('\n'), wanted.split('\n')];
  const at = needs.findIndex((line, index) => line !== has[index]);
  throw new Error(`${name} tem ${found.length} bytes, e devia ter ${Buffer.from(wanted).length}. Linha ${at + 1}: ${JSON.stringify(has[at])}, e devia ser ${JSON.stringify(needs[at])}`);
}
/** Com a janela aberta num lugar: escolhe o formato, salva em Downloads e confere o arquivo. */
async function saves(place, format) {
  const [label, end, write] = format;
  const rows = lines(place === WHOLE ? undefined : place === 'Sem local' ? null : place);
  await select('Formato', label);
  await tells(sizeOf(rows));
  clean();
  // Antes do toque: o dia pode virar com o seletor aberto.
  const name = fileOf(place, end);
  await press();
  await accept();
  await tells(about(SAVED, name, format));
  landed(name, write(rows));
  return rows.length;
}
/** Os três formatos do local, aberto por ele, e os três da coleção inteira, pela tela dos locais. */
async function savesAll() {
  const notes = [];
  for (const [place, open] of [[HOME, () => enter(HOME)], [WHOLE, fromShelves]]) {
    await open();
    await openWindow();
    same('o que ela começa a exportar', await run(`${LIST('O que exportar')}.selectedOptions[0].text`), place);
    for (const format of FORMATS) notes.push(`${place}, ${format[0]}: ${await saves(place, format)} linhas`);
  }
  return notes.join('; ');
}
/** Quantas vezes o Android abriu o "Salvar como" desde sempre. */
const pickers = () => Number(shell(`logcat -d -b system | grep -c 'START u0.*CREATE_DOCUMENT' || true`));

async function windowFits(scale) {
  await stop();
  shell(`settings put system font_scale ${scale}`);
  await sleep(3_000);
  for (const [side, what] of [[0, 'de pé'], [1, 'deitado']]) {
    await enter(HOME);
    if (side) {
      await turn(side);
      await calibrate();
    }
    await openWindow();
    await shot(`letra-${scale}-${side}`);
    await reaches(what, [['a lista "O que exportar"', LIST('O que exportar')], ['a lista "Formato"', LIST('Formato')], ...named('Cancelar', 'Exportar')]);
  }
}

await prove(out, apart({
  'o arquivo entra pela tela': () => {
    makeFile('ensaio-exportar.db', (put) => {
      for (let i = 1; i <= LINES; i += 1) put(i, placeOf(i), SPECIAL[i]);
    });
    clean();
    return bring(apk, 'ensaio-exportar.db', LINES);
  },
  'sem as fichas: o local e a coleção inteira, nos três formatos': async () => {
    await enter(HOME);
    await openWindow();
    await shot('sem-as-fichas');
    same('o aviso das fichas', await bareNow(), '30 linhas estão sem a ficha. Vão só com o nome e o id, sem coleção, número nem idioma.');
    return savesAll();
  },
  'com as fichas buscadas pela janela: o mesmo, com edição, número e idioma': async () => {
    await fromShelves();
    await net.connect();
    await openWindow();
    if (await bareNow()) await touchButton('Buscar as fichas');
    await until('as fichas não vieram', async () => !(await bareNow()), 60_000);
    await shot('com-as-fichas');
    const bare = lines().filter(({ code }) => !code);
    same('as linhas sem ficha no banco', bare.length, 0);
    return savesAll();
  },
  'outro local e "Sem local", escolhidos na janela': async () => {
    await enter(HOME);
    await openWindow();
    const notes = [];
    for (const place of [SHELF, 'Sem local']) {
      await select('O que exportar', place);
      notes.push(`${place}: ${await saves(place, COMMA)} linhas`);
    }
    return notes.join('; ');
  },
  'depois de mudar uma quantidade, o arquivo leva o número novo': async () => {
    await enter(HOME);
    const name = nameOf(20);
    const old = lines(HOME).find((row) => row.name === name).quantity;
    await openSteps(name);
    await touchButton('Uma a mais');
    await said(`para ${old + 1}`);
    await sleep(SETTLES);
    await openWindow();
    await saves(HOME, COMMA);
    return `de ${old} para ${old + 1}`;
  },
  'desistir no seletor: a janela diz, nada fica, e exportar de novo salva': async () => {
    await enter(HOME);
    await openWindow();
    clean();
    const name = fileOf(HOME, 'csv');
    await press();
    await files.giveUp();
    await tells(about(GIVEN_UP, name));
    await shot('desistiu');
    same('os arquivos em Downloads', shell(`ls ${DOWNLOADS} | grep '^grimorio' || true`), '');
    await press();
    await accept();
    await tells(about(SAVED, name));
    landed(name, COMMA[2](lines(HOME)));
  },
  'toques em dobro no "Exportar" do alto: só abre a janela': async () => {
    await enter(HOME);
    await warmUp();
    const inPlace = await opensCalm([['"Exportar", no local', `button('Exportar')`]]);
    await fromShelves();
    await warmUp();
    return `${inPlace}; ${await opensCalm([['"Exportar", nos locais', `button('Exportar')`]])}`;
  },
  'toques em dobro no "Exportar" da janela: um seletor só': async () => {
    const notes = [];
    for (const [times, pause] of [...RHYTHMS, [3, 0.2]]) {
      await enter(HOME);
      await openWindow();
      clean();
      const before = pickers();
      const name = fileOf(HOME, 'csv');
      const spot = await aim('"Exportar"', `button('Exportar')`);
      shell(Array(times).fill(`input tap ${spot.join(' ')}`).join(pause ? `; sleep ${pause}; ` : '; '));
      await isOpen();
      await sleep(3_000);
      const what = `${times} toques${pause ? ` a cada ${pause * 1_000} ms` : ''}`;
      same(`${what}, os seletores abertos`, pickers() - before, 1);
      await files.giveUp();
      await tells(about(GIVEN_UP, name));
      // Um segundo pedido abriria outro agora.
      await sleep(2_000);
      same(`${what}, o aplicativo na frente`, files.isFront(), true);
      same(`${what}, os seletores ao todo`, pickers() - before, 1);
      same(`${what}, as janelas`, await windows(), 'Exportar');
      notes.push(what);
    }
    return notes.join('; ');
  },
  'na primeira abertura, o foco entra na janela, no mesmo lugar da segunda, e o teclado só abre em "Adicionar carta"': async () => {
    const [notes, wrong] = [[], []];
    const card = nameOf(25);
    // Só em "Adicionar carta" a primeira coisa é escrever, e o teclado abre sozinho.
    for (const [label, title, keyboard, isOnTheCard] of [['Exportar', 'Exportar', 'fechado'], ['Adicionar carta', 'Adicionar carta', 'aberto'], ['Mover', `Mover ${card}`, 'fechado', true], ['Editar', `Editar ${card}`, 'fechado', true]]) {
      // O aplicativo recém-aberto ainda não tem o pedaço de código da janela.
      await enter(HOME);
      if (isOnTheCard) {
        await openCard(card);
        await sleep(SETTLES);
      }
      const under = await windows();
      const seen = [];
      for (const time of ['primeira', 'segunda']) {
        await touchButton(label);
        await until(`"${label}" não abriu`, async () => (await heading()) === title, 30_000);
        // O pedaço chega, o foco passa ao conteúdo, e o teclado, se vier, vem.
        await sleep(3_000);
        const focus = await run(`(() => {
          const one = document.activeElement;
          return (top().contains(one) ? 'dentro, em ' : 'FORA, em ') + one.tagName + ' ' + (one.ariaLabel ?? one.closest('label')?.querySelector('span')?.textContent ?? one.innerText ?? '').trim().slice(0, 40);
        })()`);
        seen.push(`${focus.replaceAll('\n', ' ')}, teclado ${isTyping() ? 'aberto' : 'fechado'}`);
        await shot(`foco-${label}-${time}`);
        for (let left = 4; left && (await windows()) !== under; left -= 1) {
          device.back();
          await sleep(1_200);
        }
        same(`"${label}" fechada`, await windows(), under);
        await sleep(SETTLES);
      }
      const note = `"${label}": ${seen[0] === seen[1] ? `${seen[0]}, nas duas` : `na primeira, ${seen[0]}; na segunda, ${seen[1]}`}`;
      (seen[0] === seen[1] && seen[0].startsWith('dentro') && seen[0].endsWith(`teclado ${keyboard}`) ? notes : wrong).push(note);
    }
    if (wrong.length) throw new Error(`${wrong.join('. ')}. Certos: ${notes.join('. ') || 'nenhum'}`);
    return notes.join('. ');
  },
  'a janela de pé e deitada': restoring(() => windowFits('1.0')),
  'e também com a letra 2,0': restoring(() => windowFits('2.0')),
  '5 mil linhas: o arquivo inteiro, e o tempo': async () => {
    const many = 5_000;
    await device.remove();
    makeFile('ensaio-exportar-5-mil.db', (put) => {
      for (let i = 1; i <= many; i += 1) put(i, i <= many - 10 ? HOME : SHELF);
    });
    await bring(apk, 'ensaio-exportar-5-mil.db', many);
    await fromShelves();
    const opened = Date.now();
    await touchButton('Exportar');
    const rows = lines();
    await tells(sizeOf(rows));
    const ready = Date.now() - opened;
    await sleep(SETTLES);
    const notes = [];
    for (const format of FORMATS) {
      const [label, end, write] = format;
      await select('Formato', label);
      await tells(sizeOf(rows));
      clean();
      const name = fileOf(WHOLE, end);
      const pressed = Date.now();
      await press();
      const picking = Date.now() - pressed;
      await accept();
      // O `accept` espera 700 ms depois do toque.
      const chosen = Date.now();
      await tells(about(SAVED, name, format));
      const wanted = write(rows);
      landed(name, wanted);
      notes.push(`${label}: ${Buffer.from(wanted).length} bytes, seletor em ${picking} ms, "${SAVED}" até ${Date.now() - chosen + 700} ms depois do "Salvar"`);
    }
    return `a janela pronta em até ${ready} ms; ${notes.join('; ')}`;
  },
  'trocar o lugar e o formato enquanto o Android grava: vale o que se pediu, e a escolha nova sai depois': async () => {
    execFileSync('bash', ['tools/ci/nuvem/build.sh', files.local('nuvem.apk')], { stdio: 'inherit' });
    const installed = device.install(files.local('nuvem.apk'));
    if (!/Success/.test(installed)) throw new Error(installed);
    // A gravação espera 15 segundos: o arquivo não cabe no cano, e a nuvem demora a ler.
    await fromShelves();
    await openWindow();
    const [all, few] = [lines(), lines(SHELF)];
    await tells(sizeOf(all));
    const name = fileOf(WHOLE, 'csv');
    await press();
    await accept(/^Nuvem lenta$/);
    await until('o aplicativo não voltou', files.isFront, 10_000);
    const label = () => run(`[...document.querySelectorAll('dialog[open] .dialog-buttons button')].at(-1).innerText.trim()`);
    const isSaving = async () => /^salvando/i.test(await label());
    const seen = [];
    const note = async (when) => seen.push(`${when}: "${await word()}", botão "${await label()}"`);
    await note('gravando');
    same('gravando, o botão de sair', (await run(`document.querySelector('dialog[open] .dialog-buttons button').innerText.trim()`)).toLowerCase(), 'fechar');
    const first = await word();
    if (!(await isSaving())) throw new device.Unproven(`a gravação acabou antes da troca. ${seen.join('. ')}`);
    await select('O que exportar', SHELF);
    await select('Formato', FORMATS[2][0]);
    await sleep(1_000);
    await note('trocado, e ainda gravando');
    const during = await word();
    if (!(await isSaving())) throw new device.Unproven(`a gravação acabou durante a troca. ${seen.join('. ')}`);
    await shot('trocado-gravando');
    await until('a gravação não acabou', async () => !(await isSaving()), 40_000);
    await sleep(1_000);
    await note('gravado');
    await shot('trocado-gravado');
    console.log(`  ${seen.join('. ')}`);
    const there = adb('exec-out', `su 0 cat '/data/data/ensaio.nuvem/files/lenta-${name}'`);
    if (sum(there) !== sum(Buffer.from(COMMA[2](all)))) throw new Error(`o arquivo pedido tem ${there.length} bytes, e não é a coleção inteira em CSV. ${root('ls -l /data/data/ensaio.nuvem/files')}`);
    const saving = savingWords(name);
    same('gravando, a janela', first, saving);
    same('gravando, e com outra escolha, a janela', during, saving);
    same('gravado, a janela', await word(), `${about(SAVED, name)} ${sizeOf(few)}`);
    same('os lugares e o formato escolhidos', await run(`${LIST('O que exportar')}.selectedOptions[0].text + ', ' + ${LIST('Formato')}.selectedOptions[0].text`), `${SHELF}, ${FORMATS[2][0]}`);
    same('o botão', (await label()).toLowerCase(), 'exportar');
    clean();
    const next = fileOf(SHELF, 'txt');
    await press();
    await accept();
    await tells(about(SAVED, next, FORMATS[2]));
    landed(next, text(few));
    return seen.join('. ');
  },
  'fechar a janela enquanto o Android grava: o arquivo sai inteiro, e a barra diz': async () => {
    await fromShelves();
    await openWindow();
    const all = lines();
    await tells(sizeOf(all));
    root('rm -f /data/data/ensaio.nuvem/files/lenta-*');
    const name = fileOf(WHOLE, 'csv');
    await press();
    await accept(/^Nuvem lenta$/);
    await until('o aplicativo não voltou', files.isFront, 10_000);
    await tells(savingWords(name));
    await touchButton('Fechar');
    await until('a janela não fechou', async () => !(await dialogs()), 5_000);
    if ((await run(BAR)).includes(SAVED)) throw new device.Unproven('a gravação acabou antes de a janela fechar');
    await until('a barra não disse que salvou', async () => {
      const bar = await run(BAR);
      if (bar !== about(SAVED, name)) throw new Error(`diz "${bar}"`);
      return true;
    }, 40_000);
    await shot('fechada-gravou');
    const there = adb('exec-out', `su 0 cat '/data/data/ensaio.nuvem/files/lenta-${name}'`);
    if (sum(there) !== sum(Buffer.from(COMMA[2](all)))) throw new Error(`o arquivo tem ${there.length} bytes, e não é a coleção inteira em CSV`);
    same('as janelas', await dialogs(), 0);
  },
  'cartão de memória: grava inteiro, e o cheio diz que falta espaço': async () => {
    try {
      await insertCard();
      // Pôr o cartão remonta o armazenamento, e o Android encerra quem o usava.
      await fromShelves();
      await openWindow();
      const [rows, name] = [lines(), fileOf(WHOLE, 'csv')];
      await tells(sizeOf(rows));
      await press();
      await accept(CARD);
      await tells(about(SAVED, name));
      cardHolds(`'${name}'`, COMMA[2](rows));
      fillCard(64);
      await select('Formato', FORMATS[1][0]);
      await tells(sizeOf(rows));
      await press();
      await accept(CARD);
      const copy = `${name.slice(0, -4)} (1).csv`;
      const verdict = await until('a janela não disse o que houve', async () => {
        const now = await word();
        return [SAVED, FULL].find((words) => now === about(words, name, FORMATS[1]));
      }, 60_000);
      await shot('cartao-cheio');
      if (verdict === SAVED) {
        console.log(`  no cartão, e ${freeOnCard()} kB livres: ${onCard()}`);
        cardHolds(`'${copy}'`, FORMATS[1][2](rows));
        throw new Error(`gravou inteiro: não faltou espaço (não é defeito do aplicativo). No cartão: ${onCard()}`);
      }
      if (isOnCard(copy)) throw new Error(`ficou um pedaço do arquivo. No cartão: ${onCard()}`);
      cardHolds(`'${name}'`, COMMA[2](rows));
      same('as janelas', await dialogs(), 1);
      return `o cheio não deixou pedaço, e o de antes está inteiro: ${onCard()}`;
    } catch (error) {
      console.log(`  em Downloads: ${listing()}`);
      throw error;
    } finally {
      ejectCard();
    }
  },
}));
