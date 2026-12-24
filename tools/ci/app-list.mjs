// Importar lista, no Android: colar, conferir com o Scryfall de verdade, somar ao deck, fechar,
// reabrir e conferir no banco.
//
//   node tools/ci/app-list.mjs <novo.apk> <pasta de saída>
//
// Os casos da tela, com um Scryfall de mentira, são do list.mjs. Aqui se prova o que só o aparelho
// tem: o Voltar, o aplicativo encerrado e o arquivo do banco. Faz poucos pedidos ao Scryfall.
import { readFileSync } from 'node:fs';
import { sleep } from './chrome.mjs';
import * as device from './app-device.mjs';

const { ask, back, click, consoleErrors, dialogs, fill, path, pid, press, prove, run, shot, start, stop, until } = device;
const [apk, out] = process.argv.slice(2);

const LIST = `4 Lightning Bolt (CLU) 141
2 Counterspell
1 Cancel (ZZZ) 9
1 Carta Que Nao Existe

Sideboard
3 Negate *F*`;
const MISSING = 'Carta Que Nao Existe';
const CHECKED = '5 linhas lidas: 4 entram no deck, com 10 cartas. 1 fica de fora.';
/** O WebView escreve no console a resposta 404 do Scryfall, que é a da carta que não existe. */
const NOT_FOUND = /status of 404.*https:\/\/api\.scryfall\.com\//;
let deck = '';
let printings = '';
/** As linhas do último arquivo conferido. */
let held = [];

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
/** As linhas do deck num arquivo do banco, com o id e a edição da impressão. */
const rowsOf = (db) =>
  db
    .prepare(
      `SELECT c.zone, c.quantity, c.name, c.finish, c.proxy, p.id, p.set_code, p.collector_number
         FROM deck_cards c LEFT JOIN printings p ON p.id = c.printing_id
        WHERE c.deck_id = ? AND c.deleted_at IS NULL ORDER BY c.name`,
    )
    .all(deck);
/** As linhas do deck, direto do arquivo, com o aplicativo parado. A edição vai à parte. */
function fileHas(name, expected) {
  const db = device.copyDatabase(name);
  device.isWhole(db);
  const rows = rowsOf(db);
  db.close();
  const seen = rows.map(({ zone, quantity, name, finish, proxy }) => `${zone} ${quantity} ${name} ${finish} ${proxy}`).join(', ');
  if (seen !== expected) throw new Error(`o arquivo devia ter "${expected}", e tem "${seen}"`);
  const bare = rows.filter(({ id }) => !id).map(({ name }) => name);
  if (bare.length) throw new Error(`sem edição: ${bare.join(', ')}`);
  held = rows;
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
  'aberto sem internet, a janela da lista abre e diz que falta a internet, e com ela de volta a lista confere': async () => {
    await stop();
    const errors = consoleErrors.length;
    await device.thenOnline(async () => {
      await device.airplane(true);
      // Nada da janela veio antes: o que ela pedir ao abrir tem de vir do próprio APK.
      await start();
      await enter();
      await paste(LIST, '5 linhas lidas: 0 entram no deck, com 0 cartas. 5 ficam de fora.');
      await shot('sem-internet');
      const text = await notice('4 Lightning Bolt');
      if (!text.startsWith('Sem internet:')) throw new Error(`sem internet, a linha diz "${text}"`);
      if (!(await run(`button('Somar ao deck').disabled`))) throw new Error('sem nenhuma carta conferida, "Somar ao deck" está ligado');
    });
    // A rede do emulador demora um pouco a servir depois de voltar.
    const again = `[...top().querySelectorAll('button')].find((b) => /sem resposta/i.test(b.innerText) && !b.disabled)`;
    await until('de volta a internet, a lista não conferiu', async () => {
      if ((await total()) === CHECKED && (await notice(`1 ${MISSING}`)).startsWith('Não existe')) return true;
      await run(`(${again})?.click()`);
      await sleep(3_000);
      return false;
    }, 60_000);
    const strange = consoleErrors.splice(errors).filter((error) => !device.OFFLINE.test(error) && !NOT_FOUND.test(error));
    if (strange.length) throw new Error(`no console: ${strange.join(' | ')}`);
    // Conferir não grava nada no deck.
    await stop();
    fileHas('sem-internet', '');
    await start();
    await enter();
    const { cards } = await ask({ read: { deck } });
    if (cards.length) throw new Error(`o deck devia estar vazio, e tem ${cards.length} linhas`);
  },
  'a conferência diz o que entra, a edição trocada e a que não existe': async () => {
    const errors = consoleErrors.length;
    await paste(LIST, CHECKED);
    await shot('conferencia');
    const swapped = await notice('1 Cancel');
    if (!swapped.startsWith('A lista pede a edição ZZZ 9,')) throw new Error(`a edição trocada diz "${swapped}"`);
    const missing = await notice(`1 ${MISSING}`);
    if (!missing.startsWith('Não existe carta com este nome.')) throw new Error(`a que não existe diz "${missing}"`);
    for (const name of ['4 Lightning Bolt', '2 Counterspell', '3 Negate']) {
      const text = await notice(name);
      if (text) throw new Error(`"${name}" não devia ter aviso, e diz "${text}"`);
    }
    const strange = consoleErrors.splice(errors).filter((error) => !NOT_FOUND.test(error));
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
  'toques seguidos em "Somar ao deck", dois deles no mesmo instante, somam uma vez só': async () => {
    await paste('1 Cancel', '1 linha lida: 1 entra no deck, com 1 carta.');
    // Dois no mesmo instante, antes de a página desligar o botão. Os outros são eventos à parte,
    // como os do dedo: logo depois, no quadro seguinte e 100 ms depois. Todos no mesmo botão.
    const seen = await run(`await (async () => {
      const target = button('Somar ao deck');
      const seen = [];
      const tap = () => { if (target.isConnected) seen.push(target.innerText + (target.disabled ? ' (desligado)' : '')); target.click(); };
      tap();
      tap();
      await new Promise((ok) => setTimeout(ok));
      tap();
      await new Promise(requestAnimationFrame);
      tap();
      await new Promise((ok) => setTimeout(ok, 100));
      tap();
      return seen;
    })()`);
    if (seen.slice(0, 2).some((text) => text.includes('desligado'))) throw new Error(`os dois primeiros toques deviam pegar o botão ligado: ${seen.join(', ')} (não é defeito do aplicativo)`);
    if (seen.length < 3) throw new Error('o botão saiu antes do terceiro toque (não é defeito do aplicativo)');
    await until('a janela não fechou', async () => (await dialogs()) === 0, 15_000);
    // Tempo para uma segunda gravação, se houver.
    await sleep(2_000);
    await stop();
    fileHas('dois-toques', 'main 2 Cancel nonfoil 0, main 4 Counterspell nonfoil 0, main 5 Lightning Bolt nonfoil 0, side 3 Negate foil 0');
    await readsBack('Main 2 Cancel Nonfoil, Main 4 Counterspell Nonfoil, Main 5 Lightning Bolt Nonfoil, Side 3 Negate Foil');
    return `em cada toque, o botão era: ${seen.join(", ")}`;
  },
  'morto durante a soma, a lista entra inteira ou não entra': async () => {
    const seen = [];
    let torn = 0;
    const count = (what) => seen.filter((one) => one === what).length;
    // Tudo que faz a linha: a soma não pode trocar zona, acabamento, proxy nem edição.
    const text = (rows, more = 0) =>
      rows.map(({ zone, quantity, name, finish, proxy, id }) => [zone, quantity + more, name, finish, Number(proxy), id].join(' ').toLowerCase()).sort().join(', ');
    let rows = held;
    // Todas já estão no deck, e o aparelho não precisa perguntar por elas.
    device.requests.length = 0;
    // A morte cai com o diário já valendo. Sem espera, antes do fim da gravação; com ela, depois.
    const waits = [0, 5_000, 0, 20_000, 0, 50_000, 0, 100_000];
    while (waits.length && (count('não entrou') < 2 || !count('entrou'))) {
      await paste('1 Lightning Bolt\n1 Counterspell\n1 Cancel\n\nSideboard\n1 Negate *F*', '4 linhas lidas: 4 entram no deck, com 4 cartas.');
      // As cartas vistas também se gravam: a mira só entra depois.
      await sleep(1_000);
      const before = pid();
      const cutter = device.cutDuringWrite(waits.shift());
      await sleep(500);
      if (pid() !== before) throw new Error('morreu antes do toque (não é defeito do aplicativo)');
      await run(`(button('Somar ao deck').click(), true)`).catch(() => {});
      const died = await until('ninguém morreu', () => pid() !== before, 10_000).catch(() => false);
      cutter.kill();
      await stop();
      // A cópia, aberta aqui com o diário, diz como o banco tem de ficar. Se abri-la muda o
      // arquivo, a morte o deixou escrito em parte.
      const db = device.copyDatabase(`soma-${seen.length}`);
      const file = device.at(`soma-${seen.length}.db`);
      const found = readFileSync(file);
      device.isWhole(db);
      const now = rowsOf(db);
      db.close();
      if (!found.equals(readFileSync(file))) torn += 1;
      const entered = text(now) === text(rows, 1);
      if (!entered && text(now) !== text(rows)) throw new Error(`a lista entrou pela metade ou mudou uma linha: havia "${text(rows)}", e há "${text(now)}"`);
      await start();
      await enter();
      const { cards } = await ask({ read: { deck } });
      const read = text(cards.map((card) => ({ ...card, id: card.printing_id })));
      if (read !== text(now)) throw new Error(`o banco recuperado tem "${text(now)}", e o aplicativo abriu com "${read}"`);
      if (!died && !entered) throw new Error('ninguém morreu, e a lista não entrou');
      seen.push(!died ? 'sem morte' : entered ? 'entrou' : 'não entrou');
      rows = now;
    }
    const asked = device.requests.filter((url) => url.startsWith('https://api.scryfall.com/'));
    if (asked.length) throw new Error(`pediu ao Scryfall cartas que o aparelho já tinha: ${asked.join(' ')}`);
    if (count('não entrou') < 2 || !count('entrou')) throw new Error(`faltou morte antes ou depois do fim da gravação: ${seen.join(', ')} (não é defeito do aplicativo)`);
    return `${seen.join(', ')}; com o arquivo escrito em parte: ${torn}`;
  },
});
