// A tela do deck no Android: o Voltar do sistema e a seta durante a seleção, a rolagem, o
// aplicativo encerrado pelo Android ou morto no meio de uma gravação, e linhas iguais que se juntam.
//
//   node tools/ci/app-deck.mjs <novo.apk> <pasta de saída>
import { spawn } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { sleep } from './chrome.mjs';
import * as device from './app-device.mjs';

const { DATABASE, PACKAGE, ask, back, click, dialogs, fill, path, pid, press, prove, root, run, shell, shot, start, stop, until } = device;
const [apk, out] = process.argv.slice(2);
const decks = {};
// Cartas do deck que é regravado inteiro: quanto maior a gravação, mais fácil a morte cair nela.
const BIG = 1500;

const card = (name, id, more = {}) => ({
  name, zone: 'Main', quantity: 1, finish: 'Nonfoil', proxy: false, ...more,
  printing: { Asked: { id, oracle_id: `o${id}`, set_code: 'tst', collector_number: '1', lang: 'en', name, printed_name: null, type_line: 'Instant', oracle_text: '', mana_cost: '', mana_value: 1, colors: [], color_identity: [], layout: 'normal', has_back: false } },
});
// Id que não vira endereço de imagem: cem linhas sem cem pedidos ao Scryfall.
const many = (count) => Array.from({ length: count }, (_, i) => card(`Carta ${String(i).padStart(4, '0')}`, `ç${i}`));
async function make(name, cards) {
  const { id } = await ask({ create: { name, format: null } });
  await ask({ replace_cards: { deck: id, cards } });
  return id;
}

const home = async () => {
  if ((await path()) !== '/') {
    await stop();
    await start();
  }
};
async function enter(deck) {
  await home();
  await click('o deck', `document.querySelector('a[href="/deck/${deck}"]')`);
  await until('o deck não abriu', async () => (await path()) === `/deck/${deck}` && (await run(`document.querySelectorAll('.card-row').length`)) > 0);
}
const picked = () => run('picked()');
async function select(...names) {
  await press('Menu do deck');
  await press('Selecionar várias');
  await until('a seleção não abriu', async () => !(await dialogs()) && (await run(`!!document.querySelector('.pick-bar')`)));
  for (const name of names) await click(name, `row(${JSON.stringify(name)})?.querySelector('.card-open')`);
}
const picks = (text) => until(`esperava "${text}"`, async () => (await picked()) === text, 10_000);
/** Saiu da seleção e continua no deck. Espera um pouco, para ver se não sai de lá. */
async function leftSelection(deck) {
  await until('a seleção continuou aberta', async () => !(await picked()), 10_000);
  await sleep(700);
  if ((await path()) !== `/deck/${deck}`) throw new Error(`saiu do deck, para ${await path()}`);
}
const quantities = () => run(`[...document.querySelectorAll('.card-row')].map((r) => r.querySelector('.card-quantity')?.textContent.trim() ?? '1').join()`);
const isWritten = () => until('a gravação não terminou', async () => !(await run(`!!document.querySelector('.card-row[aria-busy=true], dialog[open]')`)));

/** Encerra o aplicativo um instante depois de o diário do banco passar a valer: `$1` é o processo, `$2` a espera. */
const CUTTER = `n=0; while [ $n -lt 3000000 ]; do n=$((n+1)); if [ -s ${DATABASE}-journal ]; then b=x; read -r -N 1 b < ${DATABASE}-journal 2>/dev/null; if [ -n "$b" ] && [ "$b" != x ]; then i=0; while [ $i -lt $2 ]; do i=$((i+1)); done; kill -9 $1; exit; fi; fi; done`;
const ADB = join(process.env.ANDROID_HOME, 'platform-tools/adb');

await prove(out, {
  'instala do zero e prepara os decks': async () => {
    const answer = device.install(apk);
    if (!/Success/.test(answer)) throw new Error(answer);
    await start();
    decks.hundred = await make('Cem', many(100));
    decks.twins = await make('Gêmeas', [card('Relâmpago', 'çg', { quantity: 2 }), card('Relâmpago', 'çg', { quantity: 2, zone: 'Side' })]);
    decks.write = await make('Gravação', many(BIG));
    // Decks bastantes para a lista rolar.
    for (let n = 1; n <= 12; n += 1) await make(`Outro ${n}`, []);
    await stop();
    await start();
  },
  'sem janela, o Voltar sai da seleção, e o seguinte vai para Decks': async () => {
    await enter(decks.hundred);
    await select('Carta 0000', 'Carta 0004');
    await picks('2 selecionadas');
    back();
    await leftSelection(decks.hundred);
    back();
    await until('não foi para Decks', async () => (await path()) === '/');
  },
  'com as ações abertas, o Voltar fecha só elas': async () => {
    await enter(decks.hundred);
    await select('Carta 0000', 'Carta 0004');
    await press('Ações');
    await until('as ações não abriram', async () => (await dialogs()) === 1);
    back();
    await until('as ações não fecharam', async () => !(await dialogs()));
    await sleep(700);
    await picks('2 selecionadas');
    back();
    await leftSelection(decks.hundred);
  },
  'com o aviso de uma gravação que falhou por cima, o Voltar fecha só o aviso': async () => {
    await enter(decks.hundred);
    // Outro processo segura o banco por mais tempo do que a gravação espera.
    if (!shell('command -v sqlite3 || true')) throw new Error('esta imagem do Android não tem sqlite3 (não é defeito do aplicativo)');
    const holder = spawn(ADB, ['shell', `su 0 sh -c '(echo "BEGIN EXCLUSIVE;"; sleep 14) | sqlite3 ${DATABASE}'`], { stdio: 'ignore' });
    await sleep(1200);
    await click('o menu da carta', `row('Carta 0010')?.querySelector('.card-menu')`);
    await press('Mudar quantidade');
    await fill('77', 'Salvar');
    await until('a janela não fechou', async () => !(await dialogs()));
    await select('Carta 0000');
    await picks('1 selecionada');
    if (await dialogs()) throw new Error('a falha chegou antes de a seleção abrir (não é defeito do aplicativo)');
    await until('o aviso da falha não abriu', dialogs, 30_000);
    await shot('aviso-na-selecao');
    back();
    await until('o aviso não fechou', async () => !(await dialogs()));
    await sleep(700);
    await picks('1 selecionada');
    back();
    await leftSelection(decks.hundred);
    holder.kill();
    // A falha é de propósito: o que o aplicativo escreve no console por causa dela não reprova.
    const expected = device.consoleErrors.splice(0);
    return expected.length ? `no console, da falha: ${expected.join(' | ')}` : '';
  },
  'sem a Navigation API, a seta sai da seleção, e a seguinte vai para Decks': async () => {
    await home();
    const { identifier } = await device.send('Page.addScriptToEvaluateOnNewDocument', { source: `Object.defineProperty(window, 'navigation', { value: undefined, configurable: true })` });
    await device.send('Page.navigate', { url: `http://tauri.localhost/deck/${decks.hundred}` });
    await until('o deck não abriu', () => run(`document.readyState === 'complete' && document.querySelectorAll('.card-row').length > 0`));
    if (await run(`typeof window.navigation !== 'undefined'`)) throw new Error('a página ainda tem a Navigation API (não é defeito do aplicativo)');
    await select('Carta 0000');
    await picks('1 selecionada');
    await press('Voltar');
    await leftSelection(decks.hundred);
    await press('Voltar');
    await until('não foi para Decks', async () => (await path()) === '/');
    await device.send('Page.removeScriptToEvaluateOnNewDocument', { identifier });
    await stop();
    await start();
  },
  'sair da seleção não rola a tela, e voltar a Decks devolve a rolagem': async () => {
    const top = () => run('Math.round(scroller().scrollTop)');
    const scroll = async (to) => {
      await run(`scroller().scrollTop = ${to}`);
      await sleep(500);
      return top();
    };
    const close = (what, from, to) => {
      if (from < 100 || Math.abs(from - to) > 2) throw new Error(`${what}: a tela foi de ${from} para ${to}`);
    };
    await enter(decks.hundred);
    await select('Carta 0050');
    const inDeck = await scroll(1500);
    back();
    await leftSelection(decks.hundred);
    close('ao sair da seleção', inDeck, await top());
    await home();
    const inList = await scroll(300);
    await click('um deck', `document.querySelector('a[href="/deck/${decks.hundred}"]')`);
    await until('o deck não abriu', async () => (await path()) !== '/');
    await sleep(900);
    back();
    await until('não voltou a Decks', async () => (await path()) === '/');
    await sleep(1200);
    close('ao voltar a Decks', inList, await top());
    return `${inDeck} no deck, ${inList} em Decks`;
  },
  'encerrado pelo Android durante a seleção, reabre no deck, sem seleção': async () => {
    await enter(decks.hundred);
    await select('Carta 0000');
    await picks('1 selecionada');
    const before = pid();
    shell('input keyevent HOME');
    // O `am kill` só encerra quem o Android já considera dispensável.
    await until('o Android não pôs o aplicativo entre os dispensáveis (não é defeito dele)', () => !pid() || Number(root(`cat /proc/${before}/oom_score_adj`)) > 500, 30_000);
    shell(`am kill ${PACKAGE}`);
    await until('o Android não encerrou o aplicativo (não é defeito dele)', () => !pid(), 15_000);
    await device.launch();
    await until('não reabriu no deck', async () => (await path()) === `/deck/${decks.hundred}` && (await run(`document.querySelectorAll('.card-row').length`)) > 0);
    if (pid() === before) throw new Error('o processo é o mesmo');
    if ((await run(`!!document.querySelector('.pick-bar')`)) || (await dialogs())) throw new Error('reabriu com a seleção ou com uma janela');
    back();
    await until('o Voltar não foi para Decks', async () => (await path()) === '/');
  },
  'duas linhas iguais com 2 viram uma com 4, e depois 3': async () => {
    const shows = async (expected) => {
      let seen;
      await until(`esperava as quantidades ${expected}`, async () => (seen = await quantities()) === expected, 10_000).catch((error) => {
        throw new Error(`${error.message}, há ${seen}`);
      });
    };
    await enter(decks.twins);
    await shows('2,2');
    await click('o menu da segunda linha', `row('Relâmpago', 1)?.querySelector('.card-menu')`);
    await press('Mover para Deck principal');
    await shows('4');
    await isWritten();
    await click('a quantidade', `row('Relâmpago')?.querySelector('button.card-quantity')`);
    await fill('3', 'Salvar');
    await shows('3');
    await isWritten();
    await stop();
    await start();
    await enter(decks.twins);
    await shows('3');
    const saved = (await ask({ read: { deck: decks.twins } })).cards.map(({ name, zone, quantity }) => `${quantity} ${name} em ${zone}`).join();
    if (saved !== '3 Relâmpago em Main') throw new Error(`o banco tem ${saved}`);
  },
  'morto no meio de uma gravação, abre com o que valia antes dela': async () => {
    // As cartas mudam todas juntas: quantas são e as quantidades que há entre elas.
    const read = (cards) => `${cards.length} cartas com ${[...new Set(cards.map(({ quantity }) => quantity))].join(' e ')}`;
    const seen = [];
    let deaths = 0;
    let laps = 0;
    await home();
    while (laps < 60 && seen.length < 3) {
      laps += 1;
      const before = pid();
      const cutter = spawn(ADB, ['shell', `su 0 sh -s ${before} ${100 + ((laps * 37) % 300)}`], { stdio: ['pipe', 'ignore', 'ignore'] });
      cutter.stdin.end(CUTTER);
      await sleep(500);
      // Quatro regravações do deck inteiro, sem esperar a resposta: a morte cai numa delas.
      const base = (laps % 9) * 100 + 100;
      await run(`(() => { const cards = ${JSON.stringify(many(BIG))}; for (let quantity = ${base}; quantity < ${base + 4}; quantity += 1) __TAURI_INTERNALS__.invoke('store_call', { call: JSON.stringify({ Decks: { replace_cards: { deck: ${JSON.stringify(decks.write)}, cards: cards.map((card) => ({ ...card, quantity })) } } }) }); })()`).catch(() => {});
      const died = await until('ninguém morreu', () => pid() !== before, 20_000).catch(() => false);
      cutter.kill();
      if (!died) continue;
      await stop();
      deaths += 1;
      // A cópia, aberta aqui com o diário, diz como o banco tem de ficar. Se abri-la muda o
      // arquivo, a morte o deixou escrito em parte: só essa conta.
      const db = device.copyDatabase(`morte-${laps}`);
      const file = device.at(`morte-${laps}.db`);
      const torn = readFileSync(file);
      device.isWhole(db);
      const right = read(db.prepare('SELECT quantity FROM deck_cards WHERE deck_id = ?').all(decks.write));
      db.close();
      const isTorn = !torn.equals(readFileSync(file));
      await start();
      const kept = read((await ask({ read: { deck: decks.write } })).cards);
      if (kept !== right) throw new Error(`volta ${laps}: devia abrir com ${right}, e abriu com ${kept}`);
      if (!new RegExp(`^${BIG} cartas com \\d+$`).test(kept)) throw new Error(`volta ${laps}: a gravação ficou pela metade, ${kept}`);
      if (isTorn) seen.push(`volta ${laps}, ${kept}`);
    }
    if (seen.length < 3) throw new Error(`em ${deaths} mortes, só ${seen.length} de 3 deixaram o banco escrito em parte (não é defeito do aplicativo)`);
    return `${deaths} mortes em ${laps} voltas; com o banco escrito em parte: ${seen.join('; ')}`;
  },
});
