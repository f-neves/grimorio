// "Trazer meus dados" no Android, da tela ao banco: o arquivo escolhido no seletor, o que a tela
// mostra antes de gravar, o que entrou, carta por carta, e o que não pode entrar pela metade.
//
//   node tools/ci/app-backup.mjs <novo.apk> <pasta de saída>
//
// Os arquivos são inventados e feitos na hora, fora da pasta de saída, que o workflow guarda. O
// tempo e a memória são os do emulador, e não os de um celular.
import { DatabaseSync } from 'node:sqlite';
import { sleep } from './chrome.mjs';
import * as device from './app-device.mjs';
import * as files from './app-files.mjs';

const { ask, click, consoleErrors, pid, press, prove, root, run, send, shot, start, stop, until } = device;
const { BIG, SMALL, bring, cancel, choose, isClean, left, local, make, outcome, push, sending, shows, sizeOf, step } = files;
const [apk, out] = process.argv.slice(2);
if (!out) {
  console.log('::error::uso: app-backup.mjs <novo.apk> <pasta de saída>');
  process.exit(2);
}
const [small, big] = ['ensaio-pequeno.db', 'ensaio-grande.db'];
const FILLER = '/data/local/tmp/enchimento';
const SAVED = '/data/local/tmp/guardado.db';
/** Quanto o aplicativo pode crescer ao importar, em MB. Uma cópia do arquivo não caberia nisto. */
const MOST_MEMORY = 100;
/** Quanto a página pode crescer no pico, com o lixo por coletar, e depois da coleta. */
const MOST_PEAK = 200;
const MOST_KEPT = 50;
const BRING_SMALL = 'Trazer 2 decks e 3 cartas da coleção';
const BRING_BIG = 'Trazer 2 decks e 10.000 cartas da coleção';
const YES = 'Trazer mesmo assim';
const END = 'Ver meus decks';

// Quantas cópias de cada carta, em cada deck e na coleção: no arquivo e no banco.
const SENT = `
  SELECT 'deck ' || d.name || ' main ' || coalesce(c.scryfall_id, c.name) AS line, c.quantity AS copies
    FROM deck_cards c JOIN decks d ON d.id = c.deck_id
  UNION ALL SELECT 'coleção ' || coalesce(scryfall_id, name), quantity FROM collection`;
const KEPT = `
  SELECT 'deck ' || d.name || ' ' || c.zone || ' ' || coalesce(c.printing_id, c.name) AS line, c.quantity AS copies
    FROM deck_cards c JOIN decks d ON d.id = c.deck_id WHERE c.deleted_at IS NULL AND d.deleted_at IS NULL
  UNION ALL SELECT 'coleção ' || coalesce(printing_id, name), quantity FROM collection WHERE deleted_at IS NULL`;
function add(content, db, sql, rename = (line) => line) {
  for (const { line, copies } of db.prepare(sql).all()) content.set(rename(line), (content.get(rename(line)) ?? 0) + copies);
  return content;
}
/** O que o banco devia ter, e quantos backups entraram. */
let kept = new Map();
let imports = 0;
/** `kept` mais o arquivo. */
function plus(name, rename) {
  const db = new DatabaseSync(local(name));
  try {
    return add(new Map(kept), db, SENT, rename);
  } finally {
    db.close();
  }
}
/** Uma diferença entre os dois, ou nada. */
function difference(expected, found) {
  for (const line of new Set([...expected.keys(), ...found.keys()])) {
    if (expected.get(line) !== found.get(line)) return `"${line}" devia ter ${expected.get(line) ?? 0} cópias, e tem ${found.get(line) ?? 0}`;
  }
  return '';
}
/** O que há no banco. Com o aplicativo aberto, só quando ele não está gravando. */
function read(name) {
  const db = device.copyDatabase(name);
  try {
    device.isWhole(db);
    const { entered } = db.prepare(`SELECT count(*) AS entered FROM imports WHERE id LIKE 'backup:%'`).get();
    return { content: add(new Map(), db, KEPT), entered };
  } finally {
    db.close();
  }
}
function checkBank(name) {
  const { content, entered } = read(name);
  const wrong = difference(kept, content);
  if (wrong) throw new Error(`no banco, ${wrong}`);
  if (entered !== imports) throw new Error(`o banco anotou ${entered} backups, e entraram ${imports}`);
}
async function says(...lines) {
  const text = await step();
  const missing = lines.filter((line) => !text.includes(line));
  if (missing.length) throw new Error(`na tela falta "${missing.join('" e "')}". Ela diz: ${text}`);
}
// O sim da pergunta nasce desligado, contra o segundo toque.
const has = (label) => run(`button(${JSON.stringify(label)})?.disabled === false`);
const offers = (label, timeout) => until(`a tela não oferece "${label}"`, () => has(label), timeout);
/** Os decks da lista, na tela. */
async function decksAre(expected) {
  const found = async () => (await run(`[...document.querySelectorAll('[data-deck-name]')].map((name) => name.innerText.trim()).sort().join(', ')`));
  await until('a lista de decks', async () => (await found()) === expected, 15_000).catch(async () => {
    throw new Error(`a lista de decks devia ser "${expected}", e é "${await found()}"`);
  });
}
async function restart() {
  await stop();
  await start();
  await bring();
}

function processes() {
  const page = root('ps -A -o PID,NAME').split('\n').find((line) => /sandboxed_process/.test(line));
  if (!page) throw new Error('não achei o processo da página');
  return { aplicativo: pid(), página: page.trim().split(/\s+/)[0] };
}
/** Memória de agora e o pico, em MB. */
function memory(id) {
  const status = root(`cat /proc/${id}/status`);
  const value = (name) => Math.round(Number(new RegExp(`${name}:\\s+(\\d+)`).exec(status)?.[1]) / 1024);
  const [now, peak] = [value('VmRSS'), value('VmHWM')];
  if (!now || !peak) throw new Error(`não li a memória do processo ${id}`);
  return { now, peak };
}
const seconds = (since) => `${((Date.now() - since) / 1000).toFixed(1)} s`;

/** Um passo sem rede: o que ela faz faltar no console não reprova. */
const offline = (work) => async () => {
  const from = consoleErrors.length;
  try {
    return await work();
  } finally {
    consoleErrors.push(...consoleErrors.splice(from).filter((error) => !device.OFFLINE.test(error)));
  }
};

/** Mexe na tela com a gravação do arquivo grande em curso, e deixa o banco como estava. */
async function interrupted(what, act) {
  await stop();
  root(`cat ${device.DATABASE} > ${SAVED}`);
  await start();
  await bring();
  await choose(big);
  await shows(BIG);
  await press(BRING_BIG);
  await offers(YES);
  const old = pid();
  const isWriting = () => root(`ls ${device.DATABASE}-journal 2>/dev/null || true`) !== '';
  await press(YES);
  await until('a gravação não começou', isWriting, 30_000);
  const begin = Date.now();
  await act();
  const took = seconds(begin);
  const isSame = pid() === old;
  const wasOpen = isWriting();
  await until('a gravação não acabou', () => !isWriting(), 60_000);
  await isClean();
  // O banco responde à página nova.
  await ask({ list: {} });
  await stop();
  const { content, entered } = read(`gravacao-${what}`);
  const isIn = entered === imports + 1;
  const wrong = difference(isIn ? plus(big) : kept, content);
  if (wrong) throw new Error(`entrou pela metade: ${wrong}`);
  root(`cat ${SAVED} > ${device.DATABASE}`);
  const note = `a tela voltou em ${took}, com ${isSame ? 'o mesmo' : 'outro'} processo, ${wasOpen ? 'ainda gravando' : 'e a gravação já tinha acabado'}; ${isIn ? 'entrou tudo' : 'não entrou nada'}`;
  // O banco está certo, mas a tela não voltou com o mesmo processo no meio da gravação.
  if (!isSame || !wasOpen) throw new device.Unproven(note);
  return note;
}

await prove(out, {
  'instala, e põe os arquivos inventados em Downloads': async () => {
    const names = [small, big, 'ensaio-lista.txt', 'ensaio-vazio.db', 'ensaio-cortado.db', 'ensaio-catalogo.db'];
    for (const name of names) {
      make(name);
      await push(name);
    }
    files.scan();
    if (sizeOf(big) < 140_000_000) throw new Error(`o arquivo grande saiu com ${sizeOf(big)} bytes`);
    const answer = device.install(apk);
    if (!/Success/.test(answer)) throw new Error(answer);
    await start();
    await bring();
    return `o grande tem ${Math.round(sizeOf(big) / 1e6)} MB`;
  },
  'arquivo errado: diz por quê, não grava, e dá para escolher outro': async () => {
    const said = [];
    for (const [name, reason] of [
      ['ensaio-lista.txt', /^O arquivo não é um backup do Grimório\.$/],
      ['ensaio-vazio.db', /^Este arquivo não está no aparelho\./],
      ['ensaio-cortado.db', /^O arquivo está estragado\.$/],
      ['ensaio-catalogo.db', /^O arquivo não tem decks nem coleção\./],
    ]) {
      await choose(name);
      const { why, text } = await outcome();
      if (!reason.test(why)) throw new Error(`com ${name}, a tela diz: ${why ?? text}`);
      await isClean();
      said.push(`${name}: "${why}"`);
    }
    await shot('arquivo-errado');
    checkBank('arquivo-errado');
    return said.join(' ');
  },
  'mostra o que há no arquivo antes de gravar': async () => {
    await choose(small);
    await shows(SMALL);
    await says('O que já está aqui não é apagado.');
    await offers(BRING_SMALL);
    await shot('antes-de-gravar');
    checkBank('antes-de-gravar');
  },
  'a primeira entrada: confirma, e cada carta está no banco': async () => {
    await press(BRING_SMALL);
    await offers(END);
    await says(`Seus dados estão aqui: ${SMALL}.`);
    await shot('resumo');
    await isClean();
    kept = plus(small);
    imports += 1;
    await press(END);
    await decksAre('Azul, Outro');
    // O tipo não vem no arquivo: a carta só muda de grupo com a ficha buscada na internet.
    await click('o deck Azul', `[...document.querySelectorAll('.deck-link')].find((link) => link.innerText.includes('Azul'))`);
    await until('as fichas não chegaram', () => run(`[...document.querySelectorAll('.deck-cards .rule-label')].some((label) => /mágicas instantâneas/i.test(label.textContent))`));
    await shot('deck');
    await stop();
    checkBank('primeira');
  },
  'o mesmo arquivo de novo: pergunta, e sem o sim não grava': offline(async () => {
    // Daqui em diante, sem rede: as cartas do arquivo grande são inventadas.
    await device.airplane(true);
    await start();
    await bring();
    await choose(small);
    await shows(SMALL);
    await press(BRING_SMALL);
    await offers(YES);
    await says('A coleção pode dobrar: o arquivo soma 3 cópias', '2 decks do arquivo têm o nome', 'já entrou inteiro', 'Não há como desfazer.');
    if (await run(`document.activeElement === button(${JSON.stringify(YES)})`)) throw new Error('o foco está no sim');
    await shot('pergunta');
    await press('Voltar');
    await offers(BRING_SMALL);
    await cancel();
    await stop();
    checkBank('sem-o-sim');
  }),
  'com o sim, soma, e os decks repetidos trocam de nome': offline(async () => {
    await restart();
    await choose(small);
    await shows(SMALL);
    await press(BRING_SMALL);
    await offers(YES);
    await press(YES);
    await offers(END);
    await says('"Azul" entrou como "Azul (2)".', '"Outro" entrou como "Outro (2)".');
    await isClean();
    kept = plus(small, (line) => line.replace(/^deck (\S+)/, 'deck $1 (2)'));
    imports += 1;
    await press(END);
    await decksAre('Azul, Azul (2), Outro, Outro (2)');
    await stop();
    checkBank('com-o-sim');
  }),
  'sem espaço: avisa, e nada fica no aparelho': offline(async () => {
    await restart();
    const free = Number(root('df -k /data').split('\n').at(-1).trim().split(/\s+/)[3]);
    try {
      // A tela só recebe o arquivo com o aparelho já cheio: sem espaço, o seletor do Android cai.
      await run('window.isHeld = true');
      await choose(big);
      // Deixa 100 MB, menos do que o arquivo pede.
      root(`fallocate -l ${(free - 100 * 1024) * 1024} ${FILLER}`);
      await run('(window.release(), true)');
      const { why, text } = await outcome();
      if (!/^Falta espaço neste aparelho\. Libere espaço/.test(why)) throw new Error(`a tela diz: ${why ?? text}`);
      await isClean();
      return `havia ${Math.round(free / 1024)} MB livres. "${why}"`;
    } finally {
      root(`rm -f ${FILLER}`);
    }
  }),
  'encerrado no meio do envio: reaberto, o arquivo sumiu e o banco é o de antes': offline(async () => {
    await restart();
    await choose(big);
    const { value, max } = await sending();
    await stop();
    // Sem isto, o passo passaria mesmo que o envio não gravasse nada.
    if (!left()) throw new Error('o envio não deixou arquivo: a prova não prova nada');
    await start();
    // A página aparece depois de o banco abrir.
    if (left()) throw new Error(`ficou no aparelho: ${left()}`);
    await decksAre('Azul, Azul (2), Outro, Outro (2)');
    await stop();
    checkBank('meio-do-envio');
    return `com ${Math.round((value * 100) / max)}% do arquivo`;
  }),
  'encerrado no meio da gravação: entra tudo ou nada': offline(async () => {
    const notes = [];
    let cuts = 0;
    // As voltas esperam cada vez mais depois de o diário do banco passar a valer.
    for (const wait of [0, 1000, 5000]) {
      await stop();
      root(`cat ${device.DATABASE} > ${SAVED}`);
      await start();
      await bring();
      await choose(big);
      await shows(BIG);
      await press(BRING_BIG);
      await offers(YES);
      const old = pid();
      const cutter = device.cutDuringWrite(wait);
      // O tempo de o encerrador chegar ao aparelho.
      await sleep(1_500);
      await press(YES);
      await until('o aplicativo não foi encerrado na gravação (não é defeito dele)', () => pid() !== old, 60_000).finally(() => cutter.kill());
      const isOpen = root(`ls ${device.DATABASE}-journal 2>/dev/null || true`) !== '';
      await start();
      if (left()) throw new Error(`ficou no aparelho: ${left()}`);
      await stop();
      const { content, entered } = read(`meio-da-gravacao-${notes.length}`);
      const isIn = entered === imports + 1;
      const wrong = difference(isIn ? plus(big) : kept, content);
      if (wrong) throw new Error(`entrou pela metade: ${wrong}`);
      if (isOpen && !isIn) cuts += 1;
      notes.push(`${isIn ? 'entrou tudo' : 'não entrou nada'}${isOpen ? ', com a gravação aberta' : ''}`);
      // As voltas partem do mesmo banco, tenha ele entrado ou não.
      root(`cat ${SAVED} > ${device.DATABASE}`);
    }
    if (!cuts) throw new Error(`nenhum corte pegou a gravação aberta (não é defeito do aplicativo): ${notes.join('; ')}`);
    checkBank('depois-dos-cortes');
    return notes.join('; ');
  }),
  'a página recarrega com a gravação em curso: a tela volta, e entra tudo ou nada': offline(async () => {
    const reload = async () => {
      await run('window.isOld = true');
      await send('Page.reload');
      await until('a tela não voltou', async () => (await run('!window.isOld')) && (await device.isReady()), 60_000);
    };
    // A gravação dura décimos de segundo, e às vezes acaba antes da recarga.
    for (let lap = 1; ; lap += 1) {
      try {
        return `na volta ${lap}, ${await interrupted('recarregada', reload)}`;
      } catch (error) {
        if (!(error instanceof device.Unproven) || lap === 5) throw error;
      }
    }
  }),
  'o arquivo grande entra inteiro, e a memória não o acompanha': offline(async () => {
    await restart();
    await send('HeapProfiler.collectGarbage');
    const ids = processes();
    const before = {};
    for (const [name, id] of Object.entries(ids)) {
      // Zera o pico, para ele ser o da importação.
      root(`echo 5 > /proc/${id}/clear_refs`);
      before[name] = memory(id).now;
    }
    await choose(big);
    const begin = Date.now();
    await shows(BIG);
    const sent = seconds(begin);
    await press(BRING_BIG);
    await offers(YES);
    await says(`Este arquivo traz ${BIG}.`, 'O último backup entrou em');
    const writing = Date.now();
    await press(YES);
    await offers(END, 180_000);
    const written = seconds(writing);
    await says(`Seus dados estão aqui: ${BIG}.`);
    await isClean();
    const peaks = Object.fromEntries(Object.entries(ids).map(([name, id]) => [name, memory(id).peak]));
    await send('HeapProfiler.collectGarbage');
    const after = memory(ids.página).now;
    const note = `enviar e ler ${sent}, gravar ${written}. Aplicativo: ${before.aplicativo} MB antes, pico ${peaks.aplicativo}. Página: ${before.página} MB antes, pico ${peaks.página}, ${after} depois da coleta`;
    if (peaks.aplicativo - before.aplicativo > MOST_MEMORY || peaks.página - before.página > MOST_PEAK || after - before.página > MOST_KEPT) throw new Error(`a memória cresceu demais. ${note}`);
    kept = plus(big);
    imports += 1;
    await press(END);
    await decksAre('Azul, Azul (2), Grande, Maior, Outro, Outro (2)');
    await stop();
    checkBank('grande');
    return note;
  }),
  'reaberto, está tudo lá': offline(async () => {
    await start();
    await decksAre('Azul, Azul (2), Grande, Maior, Outro, Outro (2)');
    const names = (await ask({ list: {} })).length;
    if (names !== 6 || left()) throw new Error(`o banco tem ${names} decks, e no aparelho ficou "${left()}"`);
    await stop();
    checkBank('reaberto');
  }),
  'só a coleção, com o banco vazio: nenhum deck entra': offline(async () => {
    device.shell(`pm clear ${device.PACKAGE}`);
    await device.settle();
    [kept, imports] = [new Map(), 0];
    await start();
    await bring();
    await choose(small);
    await shows(SMALL);
    await click('"Só a coleção"', `[...document.querySelectorAll('dialog[open] .backup-choice')].find((choice) => choice.innerText.trim() === 'Só a coleção')`);
    await press('Trazer 3 cartas da coleção');
    await offers('Ver minha coleção');
    if (await run(`!!button(${JSON.stringify(END)})`)) throw new Error('oferece ver os decks, e nenhum entrou');
    const text = await step();
    if (!text.includes('3 cartas da coleção') || /deck/i.test(text.split('\n').find((line) => line.includes('3 cartas da coleção')))) throw new Error(`o resumo diz: ${text}`);
    await shot('so-a-colecao');
    await isClean();
    await stop();
    kept = new Map([...plus(small)].filter(([line]) => line.startsWith('coleção ')));
    imports = 1;
    checkBank('so-a-colecao');
  }),
  'o Android destrói a tela com a gravação em curso: reabre, e entra tudo ou nada': offline(() => interrupted('recriada', async () => {
    const record = () => /ActivityRecord\{(\w+) /.exec(device.shell('dumpsys activity activities | grep -m1 ResumedActivity'))?.[1];
    const before = record();
    // NEW_TASK com CLEAR_TASK destrói a tela de antes. O processo do aplicativo acaba junto.
    device.shell(`am start -f 0x10008000 -n ${device.PACKAGE}/.MainActivity`);
    await until('o Android não trocou a tela (não é defeito do aplicativo)', () => files.isFront() && record() !== before, 15_000);
    await sleep(1_000);
    await start();
  })),
});
