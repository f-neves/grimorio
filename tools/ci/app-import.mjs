// Importar um arquivo CSV na coleção, no Android, com o seletor de arquivos de verdade e cartas inventadas:
// do aparelho, do cartão e da nuvem de ensaio; o arquivo que o próprio aplicativo exportou, ida e volta; o
// que se repete; desfazer; o que não é CSV; sem internet; morto no meio da gravação; girar e letra grande.
//
//   node tools/ci/app-import.mjs <novo.apk> <pasta de saída> <arquivos|repetidas|morte|telas|20 mil linhas>
//
// Cada parte é uma rodada, com o aplicativo recém-instalado. A última mede o tempo e a memória.
//
// O que entrou é lido do arquivo do banco, e não só da tela. O modo avião fica ligado, e as edições vêm da
// rede de mentira do app-net.mjs.
import { execFileSync } from 'node:child_process';
import { copyFileSync, truncateSync, writeFileSync } from 'node:fs';
import { sleep } from './chrome.mjs';
import * as device from './app-device.mjs';
import * as files from './app-files.mjs';
import { fakeNet } from './app-net.mjs';
import {
  EMPTY, HOME, NEW, SETTLES, SHELF, aim, bank, bring, calibrate, calibrateAsIs, counted, cutsDuring, grouped, heading, holdReplies, isTyping, last, lowerKeyboard, makeFile, measured, nameOf, named, namesOf, outlasts, paused, reaches, restoring, said, same, samePlaces, sameRows, select, shelvesAre, showShelves, tapAt, toScreen, touch, touchButton, turn, watchPauses, write,
} from './app-owned.mjs';
import { CARD, DOWNLOADS, accept, ejectCard, folder, insertCard, isOpen, nodes, read } from './app-saveas.mjs';

const { adb, apart, back, dialogs, pid, prove, root, run, send, shell, shot, stop, until } = device;
const [apk, out, part] = process.argv.slice(2);
const isLarge = part === '20 mil linhas';
if (!part) {
  console.log('::error::uso: app-import.mjs <novo.apk> <pasta de saída> <arquivos|repetidas|morte|telas|20 mil linhas>');
  process.exit(2);
}

// --- As cartas ---

const LINES = 42;
/** O que foge do comum, pelo número da carta: o que um CSV escreve de um jeito próprio. */
const SPECIAL = {
  1: { quantity: 4, finish: 'foil', condition: 'SP' }, 2: { finish: 'etched', condition: 'DMG', proxy: 1 }, 3: { condition: 'MP', trade: 1, tags: '["ramp"]' }, 4: { condition: 'HP', quantity: 1_234 },
  5: { name: 'Fogo, Gelo e Ar' }, 6: { name: 'O "Grande" Jötun' }, 7: { name: 'Ação; Reação' }, 8: { name: '+2 Maça' }, 9: { name: '=Soma, "de" dois' }, 10: { name: 'Fogo // Gelo' }, 11: { name: "D'Avenant" },
};
const placeOf = (i) => (i <= 30 ? HOME : i <= 40 ? SHELF : null);
const padded = (i) => String(i).padStart(8, '0');
const idOf = (i) => `${padded(i)}-0000-4000-8000-000000000000`;
/** As que a coleção não tem, e que a rede conhece. Depois de uma busca, o aparelho também: cada passo tem a sua. */
const [WRITTEN, WITH_ID, SWAPPED] = [9_101, 9_102, 9_103];
/** As 20 mil linhas. */
const LARGE = 20_000;
const MANY = Array.from({ length: LARGE }, (_, at) => 10_000 + at);
const net = fakeNet([...Array.from({ length: LINES }, (_, at) => at + 1), WRITTEN, WITH_ID, SWAPPED, ...(isLarge ? MANY : [])].map((i) => ({
  name: SPECIAL[i]?.name ?? nameOf(i), oracle: `${padded(i)}-0000-4000-9000-000000000000`, isKnown: true,
  editions: [{ id: idOf(i), set: 'tst', set_name: 'Ensaio', collector_number: i === 12 ? '12★' : String(i), released_at: '2024-01-01', finishes: ['nonfoil', 'foil', 'etched'] }],
})));

/** O que um arquivo leva de uma linha. O resto é do banco. */
const kept = ({ id = NEW, place, name, printing_id, finish, condition, proxy, quantity }) => ({ id, place, name, printing_id, finish, condition, proxy, quantity });
/** Uma linha que entra. */
const fresh = (name, place, marks = {}) => kept({ place, name, printing_id: null, finish: 'nonfoil', condition: 'NM', proxy: 0, quantity: 1, ...marks });
/** As de antes, como estavam, e das novas só o que o arquivo diz. */
const plainFrom = (before) => {
  const known = new Set(before.map(({ id }) => id));
  return (rows) => rows.map((row) => (known.has(row.id) ? { ...row, oracle_id: null } : kept(row)));
};
/** O banco tem as linhas de antes, sem mudança, e mais estas. */
function entered(what, before, news) {
  const plain = plainFrom(before);
  sameRows(what, plain(bank().rows), [...plain(before), ...news], before);
}
/** A carta da edição o aplicativo descobre sozinho, também ao procurar. */
const unchanged = (what, before) => entered(what, before, []);
const amountOf = (rows) => {
  const count = (proxy) => rows.filter((row) => row.proxy === proxy).reduce((all, { quantity }) => all + quantity, 0);
  const [real, proxies] = [count(0), count(1)];
  return [(real || !proxies) && counted(real, 'carta', 'cartas'), proxies && counted(proxies, 'proxy', 'proxies')].filter(Boolean).join(' e ');
};
const copiesOf = (rows) => rows.reduce((all, { quantity }) => all + quantity, 0);

// --- Os arquivos ---

const stemOf = (file) => file.slice(0, file.lastIndexOf('.'));
/** Põe em Downloads um arquivo com este conteúdo. */
async function put(file, content) {
  writeFileSync(files.local(file), content);
  await files.push(file);
  files.scan();
}
/** Uma carta por linha, só com o nome. */
const bare = (names) => `Name,Quantity\n${names.map((name) => `${name},1`).join('\n')}\n`;
/** Passa do que cabe num cano: a leitura pela metade apareceria na conta. */
const LONG = 6_000;
const long = (what) => bare(Array.from({ length: LONG }, (_, at) => `Carta ${what} ${at + 1}`));
const WHOLE = `O arquivo tem ${counted(LONG, 'carta', 'cartas')}, em ${counted(LONG, 'linha', 'linhas')}.`;
const CLOUD = '/data/data/ensaio.nuvem';
/** Põe um arquivo na nuvem de ensaio, como dela. */
function putInCloud(file, content) {
  writeFileSync(files.local(file), content);
  adb('push', files.local(file), `/data/local/tmp/${file}`);
  root(`mkdir -p ${CLOUD}/files && cp /data/local/tmp/${file} ${CLOUD}/files/${file} && chown -R $(stat -c %u:%g ${CLOUD}) ${CLOUD}/files && restorecon -R ${CLOUD}/files; rm /data/local/tmp/${file}`);
}
function installCloud() {
  execFileSync('bash', ['tools/ci/nuvem/build.sh', files.local('nuvem.apk')], { stdio: 'inherit' });
  const installed = device.install(files.local('nuvem.apk'));
  if (!/Success/.test(installed)) throw new Error(installed);
}

// --- A janela ---

const [PICK, CHECK, UNSOLVED, GOAL, ASK, SAVING, END, PART] = ['Escolher o arquivo', 'O que há no arquivo', 'O que ficou por resolver', 'Para onde vão as cartas', 'Sua coleção já tem cartas', 'Gravando. Não feche o Grimório', 'Importado', 'Importado em parte'];
const stepNow = () => run(`top().querySelector('.backup-step')?.ariaLabel ?? ''`);
const words = () => run(`top().textContent.replace(/\\s+/g, ' ').trim()`);
const NAME = `top().querySelector('input[type=text]')`;
/** "Importar 3 cartas", na escolha do local. */
const IMPORT = `[...top().querySelectorAll('button')].find((one) => /^importar \\d/i.test(one.innerText.trim()))`;
/** A janela chega a um destes passos. Os toques valem depois da pausa dela. */
async function reachStep(...steps) {
  const step = await until(`a janela não chegou a "${steps.join('" nem a "')}"`, async () => {
    const now = await stepNow();
    if (steps.includes(now)) return now;
    throw new Error(`está em "${now}"`);
  }, 120_000);
  await sleep(SETTLES);
  return step;
}
async function tells(...all) {
  for (const text of all) await until(`a janela não disse "${text}"`, async () => {
    const now = await words();
    if (now.includes(text)) return true;
    throw new Error(`diz "${now.slice(0, 600)}"`);
  }, 15_000);
}
const problem = () => run(`top().querySelector('.check-failed[role=alert]')?.textContent.trim() ?? ''`);

async function fromShelves(isEmpty = false) {
  await stop();
  if (isEmpty) {
    await device.start();
    await device.click('a aba Coleção', `document.querySelector('.tabs a[href="/colecao"]')`);
    await until('a coleção não abriu', () => run(`!!button('Adicionar') && document.body.innerText.toLowerCase().includes('está vazia')`), 30_000);
  } else await showShelves();
  await sleep(700);
  await calibrate();
}
/** Pelo "+" dos locais. */
async function openImport() {
  await touchButton('Adicionar');
  await until('o menu não abriu', () => run(`!!button('Importar arquivo')`), 10_000);
  await sleep(SETTLES);
  await touchButton('Importar arquivo');
  await reachStep(PICK);
}
async function choose(file, place) {
  await touchButton('Escolher arquivo');
  await isOpen();
  await files.pick(file, place);
  await until('o aplicativo não voltou do seletor', files.isFront, 20_000);
}
/** Escolhe e lê. Devolve por que o arquivo não serve, ou nada. */
async function reads(file, place) {
  await run(`(() => {
    window.picks = 0;
    window.picking ??= addEventListener('change', ({ target }) => { if (target.type === 'file') window.picks += 1; }, true) ?? true;
  })()`);
  await choose(file, place);
  await until(`a página não recebeu ${file}`, () => run('picks > 0'), 60_000);
  // O aviso do arquivo anterior já saiu da tela.
  await sleep(300);
  const why = await until(`a janela nem leu ${file} nem disse o que houve`, async () => {
    const step = await stepNow();
    return step === CHECK ? 'lido' : step === PICK && problem();
  }, 60_000);
  await sleep(SETTLES);
  return why === 'lido' ? '' : why;
}
/** Do arquivo lido até a escolha do local. */
async function toGoal() {
  await touchButton('Continuar');
  if ((await reachStep(UNSOLVED, GOAL)) === UNSOLVED) {
    await touchButton('Continuar');
    await reachStep(GOAL);
  }
}
/** Da tela dos locais até a escolha do local, com um arquivo que serve. */
async function brings(file, place) {
  await openImport();
  const why = await reads(file, place);
  if (why) throw new Error(`${file}: a janela diz "${why}"`);
  await toGoal();
}
const doubles = (rows) => `As ${counted(copiesOf(rows), 'cópia', 'cópias')} deste arquivo já estão na sua coleção. Se continuar, elas ficam em dobro.`;
const none = (rows) => `Sua coleção já tem cartas, mas nenhuma igual às deste arquivo. Se continuar, ${counted(copiesOf(rows), 'cópia', 'cópias')} se ${copiesOf(rows) === 1 ? 'soma' : 'somam'} a ela.`;
const YES = `[...top().querySelectorAll('button')].find((one) => /^importar( mesmo assim)?$/i.test(one.innerText.trim()))`;
/** Pede a importação e lê a pergunta. */
async function asks(question) {
  await touch('"Importar"', IMPORT);
  await reachStep(ASK);
  await tells(question);
}
async function accepts(what, place) {
  await touch('o sim', YES);
  await reachStep(END);
  await tells(`Na coleção: ${what}, em "${place}".`);
}
/** Fecha o resultado, e desfaz pela barra. */
async function undoes(what, place, start = 'Importado') {
  await touchButton('Fechar');
  await said(`${start}: ${what}, em "${place}"`);
  await sleep(SETTLES);
  await touchButton('Desfazer');
  await said('Desfeito');
}
async function leaves() {
  await touchButton('Cancelar');
  await until('a janela não fechou', async () => !(await dialogs()), 10_000);
  await sleep(SETTLES);
}
const goalNow = () => run(`[...top().querySelectorAll('.field-label')].find((one) => one.querySelector('span').textContent === ${JSON.stringify(GOAL)}).querySelector('select').selectedOptions[0].text`);

/** Exporta a coleção inteira para Downloads, pela tela, e devolve o nome do arquivo. */
async function exports(format, isFetching = false) {
  await fromShelves();
  if (isFetching) await net.connect();
  await touchButton('Exportar');
  await until('a janela de exportar não abriu', async () => (await heading()) === 'Exportar' && (await run(`!!top().querySelector('select')`)), 30_000);
  await sleep(SETTLES);
  const isBare = () => run(`!!button('Buscar as fichas')`);
  if (await isBare()) {
    await touchButton('Buscar as fichas');
    await until('as fichas não vieram', async () => !(await isBare()), 60_000);
  }
  await select('Formato', format);
  shell(`rm -f ${DOWNLOADS}/grimorio*`);
  files.scan();
  await touchButton('Exportar');
  await isOpen();
  await accept();
  await tells('O arquivo foi salvo.');
  const file = shell(`ls ${DOWNLOADS} | grep '^grimorio'`);
  // Fica também no computador: outro aparelho o recebe.
  writeFileSync(files.local(file), read(file));
  return file;
}

// --- Os passos compridos ---

/** Com o teclado aberto, rola com o dedo até o "Importar" e o toca uma vez. */
async function importsWhileTyping(what, snap) {
  // Quem escreveu está no campo.
  await run(`${NAME}.scrollIntoView({ block: 'center', behavior: 'instant' })`);
  await sleep(500);
  if (!isTyping()) throw new device.Unproven(`${what}: o teclado não está aberto`);
  const where = () => run(`(() => {
    const [box, around] = [${IMPORT}.getBoundingClientRect(), top().getBoundingClientRect()];
    const [first, last] = [Math.max(around.top, 0), Math.min(around.bottom, innerHeight)];
    return { isIn: box.top >= first && box.bottom <= last, x: box.left + box.width / 2, y: box.top + box.height / 2, middle: around.left + around.width / 2, first, last };
  })()`);
  await calibrateAsIs();
  let spot = await where();
  for (let lap = 0; !spot.isIn && lap < 8; lap += 1) {
    const gap = spot.last - spot.first;
    const [from, to] = [toScreen(spot.middle, spot.last - gap * 0.15), toScreen(spot.middle, spot.first + gap * 0.15)];
    shell(`input swipe ${from.join(' ')} ${to.join(' ')} 500`);
    await sleep(1_200);
    spot = await where();
  }
  if (!spot.isIn) throw new Error(`${what}: o dedo não chega ao "Importar" com o teclado aberto`);
  if (!isTyping()) throw new device.Unproven(`${what}: o teclado baixou antes do toque`);
  tapAt(toScreen(spot.x, spot.y));
  const isAsked = () => until('a pergunta não veio', async () => (await stepNow()) === ASK, 5_000).then(() => true, () => false);
  if (!(await isAsked())) {
    const after = await where();
    await snap('toque-perdido');
    tapAt(toScreen(after.x, after.y));
    throw new Error(`${what}: um toque em "Importar" com o teclado aberto não abriu a pergunta; o botão foi de ${Math.round(spot.y)} para ${Math.round(after.y)} px; o segundo toque ${(await isAsked()) ? 'abriu' : 'também não'}`);
  }
  await sleep(SETTLES);
}
/** Cada tela da importação, de pé e deitada: tudo cabe e o dedo alcança, também com o teclado aberto. */
async function windowFits(scale) {
  await stop();
  shell(`settings put system font_scale ${scale}`);
  await sleep(3_000);
  for (const [side, what] of [[0, 'de pé'], [1, 'deitado']]) {
    await fromShelves();
    if (side) {
      await turn(side);
      await calibrate();
    }
    const snap = (name) => shot(`letra-${scale}-${side}-${name}`);
    await openImport();
    await snap('escolher');
    await reaches(`${what}, escolher`, named('Cancelar', 'Escolher arquivo'));
    same(`${what}, o arquivo`, await reads('duvidas.csv'), '');
    await snap('conferir');
    await reaches(`${what}, conferir`, named('Cancelar', 'Escolher outro', 'Continuar'));
    await touchButton('Continuar');
    await reachStep(UNSOLVED);
    await snap('por-resolver');
    await reaches(`${what}, por resolver`, named('Cancelar', 'Continuar'));
    await touchButton('Continuar');
    await reachStep(GOAL);
    const all = [['a lista dos locais', `top().querySelector('select')`], ['o nome do local', NAME], ['"Cancelar"', `button('Cancelar')`], ['"Importar"', IMPORT]];
    await reaches(`${what}, o local`, all);
    await write(NAME, 'Girado');
    await snap('com-o-teclado');
    await reaches(`${what}, o local, com o teclado`, all);
    await importsWhileTyping(what, snap);
    await snap('pergunta');
    await reaches(`${what}, a pergunta`, [['"Voltar"', `button('Voltar')`], ['o sim', YES]]);
    await touchButton('Voltar');
    await reachStep(GOAL);
    same(`${what}, o nome escrito`, await run(`${NAME}.value`), 'Girado');
    await leaves();
  }
}

const first = {
  'a coleção inventada entra': async () => {
    makeFile('ensaio-importar.db', (add) => {
      for (let i = 1; i <= LINES; i += 1) add(i, placeOf(i), SPECIAL[i]);
    });
    await bring(apk, 'ensaio-importar.db', LINES);
    installCloud();
    await put('duvidas.csv', 'Name,Quantity,Condition,Prateleira\nCarta sem edição,2,Good,X\nOutra carta,muitas,NM,\n');
  },
};
const repeating = {
  'o arquivo que o aplicativo exportou, no mesmo aparelho: diz que tudo se repete, entra noutro local, desfaz e entra de novo': async () => {
    const notes = [];
    for (const format of ['CSV, com vírgula', 'CSV, com ponto e vírgula']) {
      const file = await exports(format, true);
      const { rows: before, places } = bank();
      const place = stemOf(file);
      await fromShelves();
      await openImport();
      same('o arquivo', await reads(file), '');
      await tells(file, `O arquivo tem ${amountOf(before)}, em ${counted(LINES, 'linha', 'linhas')}.`);
      await shot('conferido');
      await touchButton('Continuar');
      same('as edições que o aparelho já conhece', await reachStep(UNSOLVED, GOAL), GOAL);
      same('o local sugerido', await run(`${NAME}.value`), place);
      await asks(doubles(before));
      await shot('tudo-repetido');
      same('o destaque', await run(`[...top().querySelectorAll('.button.primary')].map((one) => one.textContent.trim()).join(', ')`), 'Não importar');
      unchanged('com a pergunta', before);
      same('os locais, com a pergunta', namesOf(bank().places).join(' | '), namesOf(places).join(' | '));
      await touchButton('Não importar');
      await until('a janela não fechou', async () => !(await dialogs()), 10_000);
      await sleep(SETTLES);
      unchanged('sem importar', before);
      const news = before.map((row) => kept({ ...row, id: NEW, place }));
      for (const turn of ['primeira', 'segunda']) {
        await brings(file);
        await asks(doubles(before));
        await accepts(amountOf(before), place);
        entered(`${turn} vez, ida e volta`, before, news);
        if (turn === 'primeira') await shot('importado');
        await undoes(amountOf(before), place);
        // Com o id, a etiqueta e a data que tinham.
        sameRows(`${turn} vez, desfeito`, bank().rows, before);
      }
      notes.push(`${format}: ${amountOf(before)}`);
    }
    return notes.join('; ');
  },
  'a parte que se repete, em outro local: conta as cópias certas': async () => {
    const { rows: before } = bank();
    const [one, two] = [before.find(({ name }) => name === nameOf(20)), before.find(({ name }) => name === nameOf(35))];
    // A mesma carta em outra condição não é a mesma.
    const lines = [[one.name, 7, 'NM', one.printing_id], [two.name, 2, 'NM', two.printing_id], [two.name, 3, 'HP', two.printing_id], ['Carta que não tenho', 5, 'NM', '']];
    await put('em-parte.csv', `Name,Quantity,Condition,Scryfall ID\n${lines.map((line) => line.join(',')).join('\n')}\n`);
    await fromShelves();
    // Nome e id, sem a edição: o aplicativo confere na rede.
    await net.connect();
    await brings('em-parte.csv');
    await select(GOAL, EMPTY);
    await asks('9 das 17 cópias deste arquivo já estão na sua coleção. Se continuar, elas ficam em dobro.');
    await accepts('17 cartas', EMPTY);
    entered('no local que já havia', before, lines.map(([name, quantity, condition, id]) => fresh(name, EMPTY, { quantity, condition, printing_id: id || null })));
    await undoes('17 cartas', EMPTY);
    sameRows('desfeito', bank().rows, before);
  },
};
const choosing = {
  'o que não serve diz por quê, e deixa escolher outro': async () => {
    const { rows: before } = bank();
    writeFileSync(files.local('enorme.csv'), 'Name\n');
    truncateSync(files.local('enorme.csv'), 51 * 1024 * 1024);
    await files.push('enorme.csv');
    await put('planilha.xlsx', Buffer.from([0x50, 0x4b, 3, 4, 0, 0, 0, 8]));
    await put('vazio.csv', '');
    await put('gastos.csv', 'Data,Valor\n1,2\n');
    await put('titulos.csv', 'Name,Quantity\n');
    await fromShelves();
    await openImport();
    const notes = [];
    for (const [file, wanted] of [['planilha.xlsx', 'não é um CSV'], ['vazio.csv', 'está vazio'], ['gastos.csv', 'não tem uma coluna com o nome das cartas'], ['titulos.csv', 'só tem os títulos'], ['enorme.csv', 'passa de 50 MB']]) {
      const why = await reads(file);
      if (!why.includes(wanted)) throw new Error(`${file}: a janela diz "${why}", e devia dizer que ${wanted}`);
      same(`${file}, o passo`, await stepNow(), PICK);
      notes.push(`${file}: ${why}`);
    }
    await shot('nao-serve');
    same('depois deles, um que serve', await reads('duvidas.csv'), '');
    await tells('O arquivo tem 2 cartas, em 1 linha.', '1 linha não entra', 'não reconheci a condição', 'Prateleira');
    await leaves();
    unchanged('no fim', before);
    return notes.join(' ');
  },
  'em Windows-1252, como o Excel salva: os acentos entram certos': async () => {
    const { rows: before } = bank();
    const names = ['Coração de Dragão', 'Ação; Reação', 'Pé de Avô', 'JÖTUN ÇÃÉ'];
    const text = `Name;Quantity\r\n${names.map((name, at) => `${name.includes(';') ? `"${name}"` : name};${at + 1}`).join('\r\n')}\r\n`;
    await put('excel.csv', Buffer.from(text, 'latin1'));
    await fromShelves();
    await openImport();
    same('o arquivo', await reads('excel.csv'), '');
    if ((await words()).includes('letra estragada')) throw new Error(`diz que há letra estragada: ${await words()}`);
    await toGoal();
    // "Ação; Reação" a coleção tem com edição, e o arquivo a traz sem: não é a mesma linha.
    await touch('"Importar"', IMPORT);
    await reachStep(ASK);
    await accepts('10 cartas', 'excel');
    entered('os nomes', before, names.map((name, at) => fresh(name, 'excel', { quantity: at + 1 })));
    await undoes('10 cartas', 'excel');
  },
  'do cartão de memória: chega inteiro': async () => {
    const { rows: before } = bank();
    try {
      await insertCard();
      writeFileSync(files.local('no-cartao.csv'), long('do cartão'));
      adb('push', files.local('no-cartao.csv'), '/data/local/tmp/no-cartao.csv');
      root(`cp /data/local/tmp/no-cartao.csv ${folder}/no-cartao.csv; sync`);
      // Pôr o cartão remonta o armazenamento, e o Android encerra quem o usava.
      await fromShelves();
      await openImport();
      same('no-cartao.csv', await reads('no-cartao.csv', CARD), '');
      await tells(WHOLE);
      await leaves();
      unchanged('no fim', before);
    } catch (error) {
      // Antes de o cartão sair: o seletor muda de lugar.
      await shot('cartao');
      console.log(`  na tela: ${nodes().map(({ text, label }) => text || label).filter(Boolean).join(' | ')}`);
      throw error;
    } finally {
      await stop();
      ejectCard();
      await sleep(3_000);
    }
  },
  'da nuvem: chega inteiro, ou diz que não leu': async () => {
    const { rows: before } = bank();
    const notes = [];
    await fromShelves();
    // Um que a nuvem já baixou, e dois que chegam por um cano, com o tamanho e sem ele.
    for (const [file, isWhole] of [['guardada.csv', true], ['cano-lista.csv', false], ['cano-sem-tamanho-lista.csv', false]]) {
      putInCloud(file, long('da nuvem'));
      await openImport();
      await watchPauses();
      const why = await reads(file, /^Nuvem de ensaio$/);
      const pause = await paused();
      await shot(`nuvem-${stemOf(file)}`);
      if (why && (isWhole || !/nuvem|Não consegui ler/.test(why))) throw new Error(`${file}: a janela diz "${why}"`);
      if (!why) await tells(WHOLE);
      await leaves();
      notes.push(`${file}: ${why ? `"${why}"` : 'inteiro'}, a página parou no máximo ${pause} ms`);
    }
    unchanged('no fim', before);
    return notes.join('; ');
  },
  'a nuvem que não responde: a janela continua viva, e dá para cancelar': async () => outlasts('nuvem-travada', {
    async begin() {
      await fromShelves();
      await openImport();
      await choose('travado.db', /^Nuvem de ensaio$/);
    },
    async after() {
      await openImport();
      same('depois, um que serve', await reads('duvidas.csv'), '');
      await leaves();
    },
    // Na tela "Lendo o arquivo".
    cancels: [[868, 400]],
  }),
  'desistir no seletor, e girar com ele aberto': restoring(async () => {
    await fromShelves();
    await openImport();
    await touchButton('Escolher arquivo');
    await isOpen();
    await files.giveUp();
    await sleep(1_500);
    same('depois de desistir, as janelas', await dialogs(), 1);
    same('depois de desistir, o passo', await stepNow(), PICK);
    await touchButton('Escolher arquivo');
    await isOpen();
    shell('settings put system accelerometer_rotation 0; settings put system user_rotation 1');
    await sleep(3_000);
    await files.pick('duvidas.csv');
    await until('o aplicativo não voltou do seletor', files.isFront, 20_000);
    await reachStep(CHECK);
    const text = await words();
    await turn(0);
    await calibrate();
    same('girado com o arquivo lido', await words(), text);
    await toGoal();
    await write(NAME, 'Girado');
    await lowerKeyboard();
    await turn(1);
    await turn(0);
    await calibrate();
    same('girado, o nome escrito', await run(`${NAME}.value`), 'Girado');
    // O giro reabre o teclado, e o primeiro Voltar só o baixa. O outro pergunta antes de largar.
    await sleep(1_500);
    if (isTyping()) await lowerKeyboard();
    back();
    await until('não perguntou se larga o arquivo', () => run(`!!button('Largar')`), 10_000);
    await sleep(SETTLES);
    await touchButton('Continuar');
    await sleep(SETTLES);
    same('de volta, o nome escrito', await run(`${NAME}.value`), 'Girado');
    await leaves();
  }),
};
const tapping = {
  'toques em dobro: um seletor só, e nenhum passo pulado': async () => {
    await put('toques.csv', bare(['Carta dos toques']));
    const { rows: before } = bank();
    const pickers = () => Number(shell(`logcat -d -b system | grep -cE 'START u0.*(GET_CONTENT|OPEN_DOCUMENT)' || true`));
    const notes = [];
    let perOpen = 0;
    for (const [times, pause] of [[1, 0], [2, 0.08], [2, 0.25], [3, 0.12], [3, 0.2]]) {
      const what = `${times} toques${pause ? ` a cada ${pause * 1_000} ms` : ''}`;
      await fromShelves();
      await openImport();
      const opened = pickers();
      tapAt(await aim('"Escolher arquivo"', `button('Escolher arquivo')`), times, pause);
      await isOpen();
      await sleep(3_000);
      const count = pickers() - opened;
      if (times === 1) perOpen = count;
      else same(`${what}, os seletores abertos`, count, perOpen);
      await files.pick('toques.csv');
      await until('o aplicativo não voltou do seletor', files.isFront, 20_000);
      await reachStep(CHECK);
      if (times === 1) {
        if (!count) throw new device.Unproven('o registro do Android não diz quando o seletor abre');
        await leaves();
        continue;
      }
      const taps = async (label, find, next) => {
        const note = await measured(`"${label}"`, await aim(label, find), times, pause);
        same(`${what} em "${label}", o passo`, await stepNow(), next);
        notes.push(note);
      };
      await taps('Continuar', `button('Continuar')`, UNSOLVED);
      await taps('Continuar', `button('Continuar')`, GOAL);
      await taps('Importar 1 carta', IMPORT, ASK);
      unchanged(`${what}, com a pergunta`, before);
      await taps('Importar', YES, END);
      entered(`${what}, importado`, before, [fresh('Carta dos toques', 'toques')]);
      await undoes('1 carta', 'toques');
      sameRows(`${what}, desfeito`, bank().rows, before);
    }
    return notes.join('; ');
  },
};
const FAILED = 'Não consegui importar';
/** O pedido que importa não chega ao banco, e a página recebe o erro de quando o banco cai. `mends()` volta ao normal. */
const dropImports = () => run(`(() => {
  const real = window.ipc;
  window.dropped = 0;
  Object.defineProperty(window, 'ipc', { configurable: true, value: { postMessage(data) {
    const { cmd, error, payload } = JSON.parse(data);
    if (cmd !== 'store_call' || !payload.call.startsWith('{"Imports":{"import_csv"')) return real.postMessage(data);
    window.dropped += 1;
    setTimeout(() => __TAURI_INTERNALS__.runCallback(error, 'Interrupted'));
  } } });
  window.mends = () => { Object.defineProperty(window, 'ipc', { configurable: true, value: real }); return true; };
})()`);
/** Um pedido à coleção que a tela não faz. */
async function asksBank(call) {
  const text = JSON.stringify(JSON.stringify({ Collection: call }));
  const answer = JSON.parse(await run(`await __TAURI_INTERNALS__.invoke('store_call', { call: ${text} })`));
  if (!('Ok' in answer)) throw new Error(`o banco recusou: ${JSON.stringify(answer)}`);
}
const doubtful = {
  'o nome de uma carta com o id de outra pede conferência, e a do id nunca entra': async () => {
    const { rows: before } = bank();
    const known = before.find(({ name }) => name === nameOf(20));
    // Uma que o aparelho já conhece, e uma que ele busca na rede.
    for (const [file, other, id] of [['trocado-conhecido.csv', known.name, known.printing_id], ['trocado-da-rede.csv', nameOf(SWAPPED), idOf(SWAPPED)]]) {
      const place = stemOf(file);
      const name = `Nome trocado ${place}`;
      await put(file, `Name,Quantity,Scryfall ID\n${name},2,${id}\n`);
      await fromShelves();
      await net.connect();
      await openImport();
      same(file, await reads(file), '');
      await touchButton('Continuar');
      same(`${file}, o passo depois de conferir`, await reachStep(UNSOLVED, GOAL), UNSOLVED);
      await tells('1 linha sem edição: falta conferir a versão', `${name}. O id do arquivo é de outra: ${other}, TST`);
      await shot(place);
      await touchButton('Continuar');
      await reachStep(GOAL);
      await asks(none([{ quantity: 2 }]));
      await accepts('2 cartas', place);
      entered(file, before, [fresh(name, place, { quantity: 2 })]);
      await undoes('2 cartas', place);
      sameRows(`${file}, desfeito`, bank().rows, before);
    }
    net.isKnown();
  },
  'o acabamento e o proxy que não se reconhecem avisam, e a quantidade "1 000" fica de fora': async () => {
    const { rows: before } = bank();
    await put('calado.csv', 'Name,Quantity,Foil,Condition,Proxy\nCom brilho,1,brilhante,NM,\nMil e uma,1 000,,NM,\nA certa,3,foil,NM,talvez\nA de mentira,2,,NM,sim\n');
    await fromShelves();
    await openImport();
    same('o arquivo', await reads('calado.csv'), '');
    await tells('O arquivo tem 4 cartas e 2 proxies, em 3 linhas.', '1 carta entra como comum: não reconheci o acabamento', 'Com brilho: "brilhante"', 'não reconheci o que diz a coluna de proxy', 'A certa: "talvez"', '1 linha não entra', 'Linha 3: Mil e uma,1 000,,NM, (a quantidade não é um número de cópias)');
    await shot('calado');
    await toGoal();
    await asks(none([{ quantity: 6 }]));
    await touch('o sim', YES);
    await reachStep(PART);
    await tells('Na coleção: 4 cartas e 2 proxies, em "calado".', '1 linha do arquivo não entrou');
    entered('no banco', before, [fresh('Com brilho', 'calado'), fresh('A certa', 'calado', { quantity: 3, finish: 'foil' }), fresh('A de mentira', 'calado', { quantity: 2, proxy: 1 })]);
    await undoes('4 cartas e 2 proxies', 'calado', 'Importado em parte');
    sameRows('desfeito', bank().rows, before);
  },
  'sem saber se gravou: larga o arquivo; e com o local excluído depois, o novo nasce de novo, e o escolhido volta à escolha': async () => {
    const { rows: before } = bank();
    await put('sem-certeza.csv', bare(['Carta incerta']));
    const fails = async (place) => {
      await fromShelves();
      await brings('sem-certeza.csv');
      if (place) await select(GOAL, place);
      await asks(none([{ quantity: 1 }]));
      await dropImports();
      await touch('o sim', YES);
      await reachStep(FAILED);
      if (!(await run('dropped'))) throw new device.Unproven('a importação falhou antes de o roteiro a derrubar');
      await run('mends()');
      await tells('Se as cartas já entraram, nada se soma outra vez.', 'largue o arquivo e olhe na coleção se as cartas entraram.');
      unchanged('sem a gravação', before);
    };
    await fails();
    await shot('sem-certeza');
    await reaches('sem certeza', named('Largar o arquivo', 'Fechar', 'Tentar de novo'));
    await touchButton('Largar o arquivo');
    await until('a janela não fechou', async () => !(await dialogs()), 10_000);
    await sleep(SETTLES);
    await openImport();
    same('largado, o arquivo', await problem(), '');
    await leaves();
    unchanged('largado', before);

    const deletes = async (name) => {
      const place = bank().places.find((one) => one.name === name);
      if (!place) throw new Error(`"${name}" não está no banco: ${namesOf(bank().places).join(' | ')}`);
      await asksBank({ delete_location: { location: place.id } });
      await touchButton('Tentar de novo');
      // Excluir um local muda a coleção, e a pergunta volta antes.
      await reachStep(ASK);
      await touch('o sim', YES);
    };
    // Um local novo, de que a pessoa escreveu o nome, nasce outra vez.
    await fails();
    await deletes('sem-certeza');
    await reachStep(END);
    await tells('Na coleção: 1 carta, em "sem-certeza".');
    entered('no local que nasceu de novo', before, [fresh('Carta incerta', 'sem-certeza')]);
    same('os locais com esse nome', namesOf(bank().places).filter((name) => name === 'sem-certeza').length, 1);
    await undoes('1 carta', 'sem-certeza');
    sameRows('desfeito', bank().rows, before);

    // Um que a pessoa escolheu na lista não nasce: volta-se à escolha.
    await fromShelves();
    await asksBank({ create_location: { name: 'Some' } });
    await fails('Some');
    await deletes('Some');
    await reachStep(GOAL);
    await tells('Nada foi importado. O local "Some" não existe mais. Confira para onde vão as cartas.');
    await shot('local-excluido');
    unchanged('com o local excluído', before);
    same('"Some" no banco', namesOf(bank().places).includes('Some'), false);
    await select(GOAL, EMPTY);
    await asks(none([{ quantity: 1 }]));
    await accepts('1 carta', EMPTY);
    entered('no outro local', before, [fresh('Carta incerta', EMPTY)]);
    await undoes('1 carta', EMPTY);
    sameRows('desfeito', bank().rows, before);
  },
};
const offline = {
  'sem internet: diz o que fica de fora, e com ela tenta só essas, no mesmo local': async () => {
    const [written, withId] = [WRITTEN, WITH_ID].map(nameOf);
    await put('sem-rede.csv', `Name,Set code,Collector number,Quantity,Scryfall ID\nSó o nome,,,1,\n${written},tst,${WRITTEN},2,\n${withId},tst,${WITH_ID},3,${idOf(WITH_ID)}\n`);
    const { rows: before } = bank();
    await fromShelves();
    await openImport();
    same('o arquivo', await reads('sem-rede.csv'), '');
    await touchButton('Continuar');
    await reachStep(UNSOLVED);
    await tells('2 linhas ficam de fora', `${written}: TST ${WRITTEN} (sem internet)`, '1 linha entra mesmo assim, sem conferir');
    await shot('sem-internet');
    await touch('a escolha de entrar sem conferir', `top().querySelector('input[type=checkbox]')`);
    await touchButton('Continuar');
    await reachStep(GOAL);
    await tells('1 linha fica de fora.');
    await asks(none([{ quantity: 4 }]));
    await touch('o sim', YES);
    await reachStep(PART);
    await tells('Na coleção: 4 cartas, em "sem-rede".', '1 linha ficou de fora');
    await shot('em-parte');
    const first = [fresh('Só o nome', 'sem-rede'), fresh(withId, 'sem-rede', { quantity: 3, printing_id: idOf(WITH_ID) })];
    entered('sem internet', before, first);
    await net.connect();
    await touchButton('Tentar as que ficaram de fora');
    await reachStep(GOAL);
    same('o local', await goalNow(), 'sem-rede');
    await asks(none([{ quantity: 2 }]));
    await accepts('2 cartas', 'sem-rede');
    entered('com internet', before, [...first, fresh(written, 'sem-rede', { quantity: 2, printing_id: idOf(WRITTEN) })]);
    await touchButton('Fechar');
  },
};
const dying = {
  'enquanto grava, o Voltar não fecha; e morto depois de gravar, sem a tela saber, o arquivo se reconhece': async () => {
    const names = Array.from({ length: 300 }, (_, at) => `Carta sem resposta ${at + 1}`);
    await put('sem-resposta.csv', bare(names));
    const { rows: before } = bank();
    const news = names.map((name) => fresh(name, 'sem-resposta'));
    await fromShelves();
    await brings('sem-resposta.csv');
    await asks(none(news));
    // Só a resposta da gravação leva isto.
    await holdReplies('is_repeated');
    await touch('o sim', YES);
    await until('o banco não gravou', () => run('kept.length > 0'), 30_000);
    back();
    await sleep(1_500);
    same('gravando, o passo depois do Voltar', await stepNow(), SAVING);
    same('gravando, as janelas depois do Voltar', await dialogs(), 1);
    await shot('gravando');
    entered('gravado, sem a resposta', before, news);
    await fromShelves();
    entered('morto depois de gravar', before, news);
    await brings('sem-resposta.csv');
    await asks(doubles(news));
    await touchButton('Não importar');
    entered('sem importar outra vez', before, news);
  },
  'morto no meio da gravação: ou entra tudo, ou nada': async () => {
    const count = 1_500;
    let imports = 0;
    const { note } = await cutsDuring(12, 3, [0, 400, 100, 1_500, 700, 3_000], async (lap) => {
      const file = `morto-${lap + 1}.csv`;
      const names = Array.from({ length: count }, (_, at) => `Volta ${lap + 1} carta ${at + 1}`);
      await put(file, bare(names));
      const { rows: before, places } = bank();
      const known = namesOf(places);
      await fromShelves();
      await brings(file);
      // Para um local que há é uma gravação só. Para um novo são duas: a morte espera a primeira ou só a segunda.
      const kind = ['há', 'novo, ao importar', 'há', 'novo, ao criar'][lap % 4];
      const place = kind === 'há' ? EMPTY : stemOf(file);
      if (kind === 'há') await select(GOAL, EMPTY);
      const news = names.map((name) => fresh(name, place));
      await asks(none(news));
      const spot = await aim('o sim', YES);
      const isHeld = kind === 'novo, ao importar';
      if (isHeld) {
        await holdReplies(place);
        tapAt(spot);
        await until('o banco não criou o local', () => run('kept.length > 0'), 10_000);
        samePlaces('criado, antes de importar', bank().places.filter(({ name }) => name !== place), known);
      }
      const plain = plainFrom(before);
      return {
        before: plain(before),
        after: [...plain(before), ...news],
        plain,
        go: () => (isHeld ? run('release()') : tapAt(spot)),
        check: ({ what, isIn, isOpen: isCut, places: now }) => {
          const isBorn = namesOf(now).includes(place);
          if (isIn && !isBorn) throw new Error(`${what}: as cartas foram a um local que não existe`);
          same(`${what}, os outros locais`, namesOf(now).filter((name) => known.includes(name)).length, known.length);
          if (isCut && isBorn) imports += 1;
          return last.bar.includes('Importado');
        },
      };
    });
    if (!imports) throw new device.Unproven(`nenhuma morte caiu no meio de importar: ${note}`);
    return `${note}; ${imports} no meio de importar ${grouped(count)} linhas`;
  },
};
const fitting = {
  'as telas de pé e deitadas': restoring(() => windowFits('1.0')),
  'e também com a letra 2,0': restoring(() => windowFits('2.0')),
};
const returning = {
  'ida e volta para um aplicativo recém-instalado, com as edições vindas da rede': async () => {
    // O que o arquivo leva é a coleção de agora, com o que os passos de antes deixaram.
    const file = await exports('CSV, com vírgula', true);
    const { rows: before } = bank();
    copyFileSync(files.local(file), files.local('ida-e-volta.csv'));
    await device.remove();
    const installed = device.install(apk);
    if (!/Success/.test(installed)) throw new Error(installed);
    await files.push('ida-e-volta.csv');
    files.scan();
    await fromShelves(true);
    await net.connect();
    await openImport();
    same('o arquivo', await reads('ida-e-volta.csv'), '');
    await tells(`O arquivo tem ${amountOf(before)}, em ${counted(before.length, 'linha', 'linhas')}.`);
    await toGoal();
    // Na coleção vazia não há o que perguntar.
    await touch('"Importar"', IMPORT);
    await reachStep(END);
    await tells(`Na coleção: ${amountOf(before)}, em "ida-e-volta".`);
    await shot('ida-e-volta');
    const { rows } = bank();
    sameRows('a coleção de antes e a que voltou', rows.map(kept).map((row) => ({ ...row, id: NEW })), before.map((row) => ({ ...kept(row), id: NEW, place: 'ida-e-volta' })));
    await touchButton('Fechar');
    await shelvesAre(rows, ['ida-e-volta']);
    return `${amountOf(before)}, em ${counted(before.length, 'linha', 'linhas')}`;
  },
};

// --- As 20 mil linhas ---

function processes() {
  const page = root('ps -A -o PID,NAME').split('\n').find((line) => /sandboxed_process/.test(line));
  if (!page) throw new Error('não achei o processo da página');
  return { aplicativo: pid(), página: page.trim().split(/\s+/)[0] };
}
/** Memória de agora e o pico desde a última vez, em MB, dos dois processos. */
function peaks() {
  return Object.entries(processes()).map(([name, id]) => {
    const status = root(`cat /proc/${id}/status`);
    const [now, peak] = ['VmRSS', 'VmHWM'].map((what) => Math.round(Number(new RegExp(`${what}:\\s+(\\d+)`).exec(status)?.[1]) / 1024));
    root(`echo 5 > /proc/${id}/clear_refs`);
    return `${name} ${now} MB, pico ${peak}`;
  }).join('; ');
}
const large = {
  'instala, e põe os arquivos de 20 mil linhas': async () => {
    makeFile('ensaio-pouco.db', (add) => add(1, HOME));
    await bring(apk, 'ensaio-pouco.db', 1);
    await put('so-nomes.csv', bare(MANY.map((i) => `Nome ${i}`)));
    await put('com-edicao.csv', `Name,Set code,Collector number,Quantity\n${MANY.map((i) => `Carta ${i},tst,${i},1`).join('\n')}\n`);
  },
  ...Object.fromEntries([['so-nomes', 'só com o nome'], ['com-edicao', 'com a edição, que se procura na rede']].map(([stem, what]) => [`${grouped(LARGE)} linhas, ${what}: o tempo e a memória, e desfazer`, async () => {
    const { rows: before } = bank();
    await fromShelves();
    if (stem === 'com-edicao') await net.connect();
    await openImport();
    await send('HeapProfiler.collectGarbage');
    const notes = [`antes: ${peaks()}`];
    const timed = async (label, act, ...steps) => {
      const begin = Date.now();
      await act();
      await until(`${label}: não acabou`, async () => steps.includes(await stepNow()), 900_000);
      notes.push(`${label} ${((Date.now() - begin) / 1000).toFixed(1)} s (${peaks()})`);
      console.log(`  ${notes.at(-1)}`);
      await sleep(SETTLES);
    };
    await timed('escolher no seletor e ler', () => choose(`${stem}.csv`), CHECK);
    await tells(`O arquivo tem ${counted(LARGE, 'carta', 'cartas')}, em ${counted(LARGE, 'linha', 'linhas')}.`);
    await timed('procurar as edições', () => touchButton('Continuar'), UNSOLVED, GOAL);
    if ((await stepNow()) === UNSOLVED) {
      if (stem === 'com-edicao') throw new Error(`não achou todas: ${(await words()).slice(0, 400)}`);
      await touchButton('Continuar');
      await reachStep(GOAL);
    }
    await timed('a pergunta', () => touch('"Importar"', IMPORT), ASK);
    await timed('gravar', () => touch('o sim', YES), END);
    const { rows } = bank();
    same('as linhas no banco', rows.length, before.length + LARGE);
    same('as com edição', rows.filter(({ printing_id: id }) => id).length, stem === 'com-edicao' ? LARGE + 1 : 1);
    await touchButton('Importar outro');
    await reachStep(PICK);
    same('outra vez, o arquivo', await reads(`${stem}.csv`), '');
    await toGoal();
    await timed('a pergunta com tudo repetido', () => touch('"Importar"', IMPORT), ASK);
    await tells(`As ${counted(LARGE, 'cópia', 'cópias')} deste arquivo já estão na sua coleção.`);
    await touchButton('Não importar');
    await until('a janela não fechou', async () => !(await dialogs()), 10_000);
    await sleep(SETTLES);
    const begin = Date.now();
    await touchButton('Desfazer');
    await until('não desfez', async () => (await run(`document.querySelector('.undo-bar')?.textContent ?? ''`)).includes('Desfeito'), 120_000);
    notes.push(`desfazer ${((Date.now() - begin) / 1000).toFixed(1)} s (${peaks()})`);
    sameRows('desfeito', bank().rows.map((row) => ({ ...row, oracle_id: null })), before.map((row) => ({ ...row, oracle_id: null })));
    return notes.join('; ');
  }])),
};

const PARTS = {
  arquivos: { ...first, ...choosing },
  repetidas: { ...first, ...repeating, ...doubtful, ...offline, ...returning },
  morte: { ...first, ...dying },
  telas: { ...first, ...tapping, ...fitting },
  '20 mil linhas': large,
};
if (!PARTS[part]) throw new Error(`não há a parte "${part}"`);
await prove(out, apart(PARTS[part]));
