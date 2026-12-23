// Troca de versão do aplicativo: os decks, a ordem deles e cada linha do banco continuam, nada
// sai para a rede sozinho e a versão antiga não volta por cima.
//
//   node tools/ci/app-upgrade.mjs <novo.apk> <antigo.apk> <pasta de saída>
//
// Os dois APKs com a mesma chave. Quem conta o que sai é o Android, desde antes de abrir. A
// consulta de nome (DNS) sai pelo sistema, e não pelo aplicativo: essa não é contada.
import { sleep } from './chrome.mjs';
import { DATABASE, PACKAGE, adb, ask, at, consoleErrors, copyDatabase, fill, install, isWhole, press, prove, remove, requests, root, run, shell, start, stop, until } from './app-device.mjs';

const [fresh, old, out] = process.argv.slice(2);
// Quanto se olha a rede com o aplicativo parado.
const QUIET = 60_000;

const list = () => run(`[...document.querySelectorAll('.deck-menu')].map((menu) => menu.ariaLabel.replace('Menu de ', '')).join()`);
const version = () => Number(shell(`dumpsys package ${PACKAGE} | grep -m1 versionCode`).match(/versionCode=(\d+)/)?.[1]);
const isSaved = () => until('a gravação não terminou', async () => !(await run(`document.querySelector('[aria-busy=true], dialog[open]')`)));

async function shows(expected) {
  let seen;
  await until(`esperava os decks "${expected}"`, async () => (seen = await list()) === expected, 20_000).catch((error) => {
    throw new Error(`${error.message}, há "${seen}"`);
  });
}
async function create(name) {
  await press('Novo deck');
  await fill(name, 'Criar');
  await until('o deck não foi gravado', () => run(`location.pathname.startsWith('/deck/')`));
  await run('history.back()');
  await until(`"${name}" não está em Decks`, async () => (await list()).split(',').includes(name));
}
async function act(deck, action) {
  await press(`Menu de ${deck}`);
  await press(action);
}
async function rename(from, to) {
  await act(from, 'Renomear');
  await fill(to, 'Salvar');
  await until(`"${to}" não apareceu`, async () => (await list()).split(',').includes(to));
  await isSaved();
}

/** O arquivo, com o aplicativo parado: inteiro, com os decks da tela, na ordem dela. */
function holds(name, decks) {
  const db = copyDatabase(name);
  isWhole(db);
  // Deck excluído fica no arquivo, com a data.
  const found = db.prepare('SELECT name FROM decks WHERE deleted_at IS NULL ORDER BY sort_order, rowid').all().map((row) => row.name).join();
  const { user_version: schema } = db.prepare('PRAGMA user_version').get();
  const tables = {};
  for (const { name: table } of db.prepare(`SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite_%'`).all()) {
    tables[table] = db.prepare(`SELECT * FROM "${table}"`).all();
  }
  db.close();
  if (found !== decks) throw new Error(`o arquivo tem "${found}", e a tela mostrava "${decks}"`);
  return { schema, tables };
}
/** Põe uma cópia a mais numa linha, no banco do aparelho. O sqlite3 do Android 13 não lê STRICT. */
function changeQuantity() {
  const db = copyDatabase('defeito-plantado');
  const { changes } = db.prepare('UPDATE deck_cards SET quantity = quantity + 1 WHERE rowid = (SELECT min(rowid) FROM deck_cards)').run();
  db.close();
  if (changes !== 1) throw new Error('o defeito não foi plantado (não é do aplicativo)');
  const there = '/data/local/tmp/defeito.db';
  adb('push', at('defeito-plantado.db'), there);
  // Pelo `cat`, o arquivo continua do aplicativo.
  root(`cat ${there} > ${DATABASE} && rm -f ${DATABASE}-journal ${there}`);
}
/** Cada linha do banco de antes está no de agora, com os mesmos valores nas colunas que já havia. */
function sameRows(then, now) {
  for (const [table, rows] of Object.entries(then)) {
    if (!now[table]) throw new Error(`a tabela ${table} sumiu`);
    const columns = Object.keys(rows[0] ?? {});
    const lines = (all) => all.map((row) => JSON.stringify(columns.map((column) => row[column]))).sort();
    const [has, wants] = [lines(now[table]), lines(rows)];
    const at = wants.findIndex((line, i) => line !== has[i]);
    if (has.length !== wants.length || at >= 0) throw new Error(`em ${table}, havia ${wants.length} linhas e há ${has.length}; a primeira diferente era ${wants[at]}, e é ${has[at]}`);
  }
}

/** As fichas de carta que já estavam lá são de papel: a coluna que veio no banco 5 as marca assim. */
function areOnPaper(then, now, schema) {
  if (then.printings.length < LINES) throw new Error(`o banco antigo devia ter ${LINES} fichas de carta, e tem ${then.printings.length}`);
  if (schema < 5) return '';
  if (!('is_digital' in now.printings[0])) throw new Error(`o banco está na versão ${schema}, e as fichas não têm is_digital`);
  const wrong = now.printings.filter((row) => row.is_digital !== 0).length;
  if (wrong) throw new Error(`${wrong} fichas antigas passaram a ser só digitais`);
  return ', nenhuma só digital';
}

// Zonas, acabamentos, proxies, quantidades e fichas variados. O id não vira endereço de
// imagem: a lista de decks não pode pedir a capa ao Scryfall.
const LINES = 120;
const cards = Array.from({ length: LINES }, (_, i) => ({
  name: `Carta ${i}`, zone: ['Main', 'Side', 'Maybe'][i % 3], quantity: 1 + (i % 7), finish: i % 4 ? 'Nonfoil' : 'Foil', proxy: i % 5 === 0,
  printing: { Asked: { id: `ç${i}`, oracle_id: `o${i}`, set_code: 'tst', collector_number: `${i}`, lang: 'en', name: `Carta ${i}`, printed_name: i % 3 ? null : `Ação "${i}"`, type_line: i % 2 ? 'Instant' : 'Sorcery // Land', oracle_text: `Linha 1\nAether's ${i}`, mana_cost: '{1}{G}', mana_value: (i % 9) + 0.5, colors: ['Green'], color_identity: i % 2 ? ['Green'] : ['White', 'Green'], layout: i % 8 ? 'normal' : 'transform', has_back: i % 8 === 0 } },
}));
const COPIES = cards.reduce((sum, { quantity }) => sum + quantity, 0);
/** Enche de cartas o primeiro deck da lista. */
async function addCards() {
  deck = await run(`document.querySelector('a[href^="/deck/"]').getAttribute('href').replace('/deck/', '')`);
  await ask({ replace_cards: { deck, cards } });
  await readsCards();
}
/** O que o aplicativo lê do deck com cartas. */
async function readsCards() {
  const { cards: found } = await ask({ read: { deck } });
  const copies = found.reduce((sum, { quantity }) => sum + quantity, 0);
  if (found.length !== LINES || copies !== COPIES) throw new Error(`o deck devia ter ${LINES} linhas e ${COPIES} cópias, e tem ${found.length} e ${copies}`);
}

// Uma regra por protocolo conta os pacotes do usuário do aplicativo. Os que ficam no aparelho,
// como os da depuração, não contam.
const TABLES = ['iptables', 'ip6tables'];
function countPackets() {
  const uid = shell(`dumpsys package ${PACKAGE} | grep -m1 -oE '(appId|userId)=[0-9]+'`).split('=')[1];
  for (const table of TABLES) root(`${table} -w -I OUTPUT 1 ! -o lo -m owner --uid-owner ${uid}`);
}
const packets = () => TABLES.map((table) => Number(root(`${table} -w -nvxL OUTPUT 1`).trim().split(/\s+/)[0])).reduce((sum, one) => sum + one);

let order = '';
let before = 0;
let after = 0;
let saved;
let deck = '';

await prove(out, {
  'montagem antiga: três decks, um renomeado e a ordem trocada': async () => {
    const answer = install(old);
    if (!/Success/.test(answer)) throw new Error(answer);
    before = version();
    await start();
    for (const name of ['Alfa', 'Beta', 'Gama']) await create(name);
    await rename('Beta', 'Beta 2');
    const [first] = (await list()).split(',');
    await act(first, 'Mover para depois');
    await until('a ordem não mudou', async () => (await list()).split(',')[1] === first);
    await isSaved();
    order = await list();
    await addCards();
    await stop();
    saved = holds('antigo', order);
    if (saved.tables.deck_cards.length !== LINES) throw new Error('as cartas não foram para o arquivo');
    return `montagem ${before}, "${order}", ${LINES} linhas com ${COPIES} cópias, banco na versão ${saved.schema}`;
  },
  'instala por cima: os decks continuam, na ordem, e, da abertura em diante, parado, nada sai para a rede': async () => {
    const answer = install('-r', fresh);
    if (!/Success/.test(answer)) throw new Error(answer);
    after = version();
    if (after <= before) throw new Error(`a montagem foi de ${before} para ${after}`);
    requests.length = 0;
    countPackets();
    await start();
    await shows(order);
    await sleep(QUIET);
    const outside = requests.filter((url) => !/^(http:\/\/(tauri|ipc)\.localhost\/|data:|blob:|ipc:)/.test(url));
    if (outside.length) throw new Error(`pediu ${outside.join(' ')}`);
    const sent = packets();
    if (sent) throw new Error(`saíram ${sent} pacotes para a rede`);
    await stop();
    const now = holds('novo', order);
    if (now.schema < saved.schema) throw new Error(`o banco foi da versão ${saved.schema} para a ${now.schema}`);
    sameRows(saved.tables, now.tables);
    const paper = areOnPaper(saved.tables, now.tables, now.schema);
    // A regra vê mesmo o que sai: um pedido de propósito tem de ser contado.
    await start();
    const errors = consoleErrors.length;
    await run(`await fetch('https://api.scryfall.com/cards/named?exact=Opt').then(() => true, () => false)`);
    // Basta ele sair: a resposta não importa, nem se o Scryfall está no ar.
    consoleErrors.splice(errors);
    if (!packets()) throw new Error('a contagem da rede não viu um pedido feito de propósito (não é defeito do aplicativo)');
    await readsCards();
    await stop();
    requests.length = 0;
    return `montagem ${after}, banco na versão ${now.schema}, com as mesmas linhas em ${Object.keys(saved.tables).length} tabelas e ${saved.tables.printings.length} fichas${paper}`;
  },
  'cria, renomeia e exclui, e o arquivo guarda o mesmo': async () => {
    await start();
    await create('Delta');
    await rename('Delta', 'Delta 2');
    await act('Alfa', 'Excluir deck');
    await press('Excluir');
    await until('o deck não saiu', async () => !(await list()).split(',').includes('Alfa'));
    await isSaved();
    order = await list();
    await stop();
    holds('mudado', order);
    await start();
    await shows(order);
    return order;
  },
  'a montagem antiga por cima é recusada, e os decks continuam': async () => {
    const answer = install('-r', old);
    if (!/INSTALL_FAILED_VERSION_DOWNGRADE/.test(answer)) throw new Error(`esperava a recusa: ${answer}`);
    await start();
    if (version() !== after) throw new Error(`a montagem agora é a ${version()}`);
    await shows(order);
  },
  // Defeito plantado: sem ele, uma comparação que não olha nada passaria do mesmo jeito.
  'uma quantidade trocada entre instalar por cima e abrir é acusada': async () => {
    await stop();
    await remove();
    let answer = install(old);
    if (!/Success/.test(answer)) throw new Error(answer);
    await start();
    await create('Alfa');
    await addCards();
    await stop();
    const { tables } = holds('defeito-antes', 'Alfa');
    answer = install('-r', fresh);
    if (!/Success/.test(answer)) throw new Error(answer);
    changeQuantity();
    await start();
    await shows('Alfa');
    const seen = await readsCards().then(() => '', (error) => error.message);
    if (!seen.includes(`e tem ${LINES} e ${COPIES + 1}`)) throw new Error(`a leitura pelo aplicativo não acusou a cópia a mais: "${seen}"`);
    await stop();
    const now = holds('defeito-depois', 'Alfa');
    let accused = '';
    try {
      sameRows(tables, now.tables);
    } catch (error) {
      accused = error.message;
    }
    if (!accused.startsWith('em deck_cards,')) throw new Error(`a comparação não acusou a quantidade trocada: "${accused}"`);
    return seen;
  },});
