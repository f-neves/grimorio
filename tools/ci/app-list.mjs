// Importar lista, no Android: colar, conferir com o Scryfall de verdade, somar ao deck, fechar,
// reabrir e conferir no banco.
//
//   node tools/ci/app-list.mjs <novo.apk> <pasta de saída>
//
// Os casos da tela, com um Scryfall de mentira, são do list.mjs. Aqui se prova o que só o aparelho
// tem: o Voltar, o aplicativo encerrado e o arquivo do banco. Faz poucos pedidos ao Scryfall.
import * as device from './app-device.mjs';

const { ask, back, click, consoleErrors, dialogs, fill, path, press, prove, run, shot, start, stop, until } = device;
const [apk, out] = process.argv.slice(2);

const LIST = `4 Lightning Bolt (CLU) 141
2 Counterspell
1 Cancel (ZZZ) 9
1 Carta Que Nao Existe

Sideboard
3 Negate *F*`;
const MISSING = 'Carta Que Nao Existe';
let deck = '';
let printings = '';

async function enter() {
  if ((await path()) !== '/') {
    await stop();
    await start();
  }
  await click('o deck', `document.querySelector('a[href="/deck/${deck}"]')`);
  await until('o deck não abriu', async () => (await path()) === `/deck/${deck}` && (await run(`!!button('Menu do deck')`)));
}
const total = () => run(`document.querySelector('.check-list .search-head p')?.innerText.replace(/\\s+/g, ' ').trim() ?? ''`);
/** O aviso da linha da conferência que mostra esse texto. */
const notice = (name) =>
  run(`[...document.querySelectorAll('.check-row')].find((r) => r.querySelector('.card-name').textContent === ${JSON.stringify(name)})?.querySelector('.check-notice').textContent.trim() ?? 'sem a linha'`);
async function paste(list, expected) {
  await press('Menu do deck');
  await press('Importar lista');
  const field = `document.querySelector('dialog[open] textarea')`;
  await until('o campo da lista não abriu', () => run(`!!${field}`), 15_000);
  await run(`(() => { const field = ${field}; field.value = ${JSON.stringify(list)}; field.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  await press('Conferir');
  await until('a conferência não apareceu', async () => (await total()) !== '', 60_000);
  const seen = await total();
  if (seen !== expected) throw new Error(`a conferência devia dizer "${expected}", e diz "${seen}"`);
}
async function add() {
  await press('Somar ao deck');
  await until('a janela não fechou', async () => (await dialogs()) === 0, 15_000);
  await until('a gravação não terminou', () => run(`!!document.querySelector('.card-row') && !document.querySelector('.deck-cards .card-note')`), 20_000);
}
/** As linhas do deck, direto do arquivo, com o aplicativo parado. A impressão vai à parte. */
function fileHas(name, expected) {
  const db = device.copyDatabase(name);
  device.isWhole(db);
  const rows = db
    .prepare(
      `SELECT c.zone, c.quantity, c.name, c.finish, c.proxy, p.id, p.set_code, p.collector_number
         FROM deck_cards c LEFT JOIN printings p ON p.id = c.printing_id
        WHERE c.deck_id = ? AND c.deleted_at IS NULL ORDER BY c.name`,
    )
    .all(deck);
  db.close();
  const seen = rows.map(({ zone, quantity, name, finish, proxy }) => `${zone} ${quantity} ${name} ${finish} ${proxy}`).join(', ');
  if (seen !== expected) throw new Error(`o arquivo devia ter "${expected}", e tem "${seen}"`);
  const bare = rows.filter(({ id }) => !id).map(({ name }) => name);
  if (bare.length) throw new Error(`sem edição: ${bare.join(', ')}`);
  return rows.map(({ name, set_code: set, collector_number: number }) => `${name} ${set} ${number}`).join(', ');
}
/** Reaberto, o aplicativo lê o mesmo, e as cartas estão na tela. */
async function readsBack(expected) {
  await start();
  await enter();
  const { cards } = await ask({ read: { deck } });
  const seen = cards.map(({ zone, name, quantity, finish }) => `${zone} ${quantity} ${name} ${finish}`).sort().join(', ');
  if (seen !== expected) throw new Error(`reaberto, o aplicativo devia ler "${expected}", e lê "${seen}"`);
  for (const { name } of cards) await until(`reaberto, ${name} não está na tela`, () => run(`!!row(${JSON.stringify(name)})`), 15_000);
}

await prove(out, {
  'instala do zero e cria um deck': async () => {
    const answer = device.install(apk);
    if (!/Success/.test(answer)) throw new Error(answer);
    await start();
    await press('Novo deck');
    await fill('Lista', 'Criar');
    await until('o deck não foi gravado', async () => (await path()).startsWith('/deck/'));
    deck = (await path()).replace('/deck/', '');
  },
  'a conferência diz o que entra, a edição trocada e a que não existe': async () => {
    const errors = consoleErrors.length;
    await paste(LIST, '5 linhas lidas: 4 entram no deck, com 10 cartas. 1 fica de fora.');
    await shot('conferencia');
    const swapped = await notice('1 Cancel');
    if (!swapped.startsWith('A lista pede a edição ZZZ 9,')) throw new Error(`a edição trocada diz "${swapped}"`);
    const missing = await notice(`1 ${MISSING}`);
    if (!missing.startsWith('Não existe carta com este nome.')) throw new Error(`a que não existe diz "${missing}"`);
    for (const name of ['4 Lightning Bolt', '2 Counterspell', '3 Negate']) {
      const text = await notice(name);
      if (text) throw new Error(`"${name}" não devia ter aviso, e diz "${text}"`);
    }
    // O WebView escreve no console a resposta 404 do Scryfall, que é a da carta que não existe.
    const strange = consoleErrors.splice(errors).filter((error) => !/status of 404.*https:\/\/api\.scryfall\.com\//.test(error));
    if (strange.length) throw new Error(`no console: ${strange.join(' | ')}`);
    return swapped;
  },
  'o Voltar pergunta antes de largar a lista, e ela continua lá': async () => {
    const before = await total();
    back();
    await until('a pergunta não abriu', () => run(`/ainda não foi gravada/.test(top().innerText)`), 10_000);
    await press('Voltar à lista');
    await until('a lista não voltou', async () => (await dialogs()) === 1 && (await total()) === before, 10_000);
    if ((await path()) !== `/deck/${deck}`) throw new Error(`o Voltar saiu do deck: ${await path()}`);
  },
  'soma, fecha e reabre: as quatro estão no banco, e a que não existe não': async () => {
    await add();
    await stop();
    printings = fileHas('somada', 'main 1 Cancel nonfoil 0, main 2 Counterspell nonfoil 0, main 4 Lightning Bolt nonfoil 0, side 3 Negate foil 0');
    if (!printings.includes('Lightning Bolt clu 141')) throw new Error(`a edição pedida não entrou: ${printings}`);
    await readsBack('Main 1 Cancel Nonfoil, Main 2 Counterspell Nonfoil, Main 4 Lightning Bolt Nonfoil, Side 3 Negate Foil');
    await shot('reaberto');
    return printings;
  },
  'outra lista soma nas mesmas linhas, nas mesmas edições': async () => {
    await paste('1 Lightning Bolt\n2 Counterspell', '2 linhas lidas: 2 entram no deck, com 3 cartas.');
    await add();
    await stop();
    const now = fileHas('somada-de-novo', 'main 1 Cancel nonfoil 0, main 4 Counterspell nonfoil 0, main 5 Lightning Bolt nonfoil 0, side 3 Negate foil 0');
    if (now !== printings) throw new Error(`as edições eram ${printings}, e são ${now}`);
    await readsBack('Main 1 Cancel Nonfoil, Main 4 Counterspell Nonfoil, Main 5 Lightning Bolt Nonfoil, Side 3 Negate Foil');
  },
});
