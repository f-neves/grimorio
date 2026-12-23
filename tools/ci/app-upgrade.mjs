// Troca de versão do aplicativo: os decks, a ordem deles e o arquivo do banco continuam, nada
// sai para a rede sozinho e a versão antiga não volta por cima.
//
//   node tools/ci/app-upgrade.mjs <novo.apk> <antigo.apk> <pasta de saída>
//
// Os dois APKs com a mesma chave. Quem conta o que sai é o Android, desde antes de abrir. A
// consulta de nome (DNS) sai pelo sistema, e não pelo aplicativo: essa não é contada.
import { sleep } from './chrome.mjs';
import { PACKAGE, consoleErrors, copyDatabase, fill, install, isWhole, press, prove, requests, root, run, shell, start, stop, until } from './app-device.mjs';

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
  db.close();
  if (found !== decks) throw new Error(`o arquivo tem "${found}", e a tela mostrava "${decks}"`);
  return schema;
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
let schema = 0;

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
    await stop();
    schema = holds('antigo', order);
    return `montagem ${before}, "${order}", banco na versão ${schema}`;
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
    if (now < schema) throw new Error(`o banco foi da versão ${schema} para a ${now}`);
    // A regra vê mesmo o que sai: um pedido de propósito tem de ser contado.
    await start();
    const errors = consoleErrors.length;
    await run(`await fetch('https://api.scryfall.com/cards/named?exact=Opt').then(() => true, () => false)`);
    // Basta ele sair: a resposta não importa, nem se o Scryfall está no ar.
    consoleErrors.splice(errors);
    if (!packets()) throw new Error('a contagem da rede não viu um pedido feito de propósito (não é defeito do aplicativo)');
    await stop();
    requests.length = 0;
    return `montagem ${after}, banco na versão ${now}`;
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
});
