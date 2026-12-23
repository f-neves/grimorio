// Adicionar carta pela busca, no Android: com o Scryfall de verdade, sem internet, o Voltar com
// as duas janelas e o aplicativo encerrado ou o banco ocupado durante a adição.
//
//   node tools/ci/app-search.mjs <novo.apk> <pasta de saída>
//
// Faz poucos pedidos ao Scryfall, um de cada vez. Liga o modo avião do emulador e o desliga no fim.
import { spawn } from 'node:child_process';
import { join } from 'node:path';
import { sleep } from './chrome.mjs';
import * as device from './app-device.mjs';

const { DATABASE, ask, back, click, consoleErrors, dialogs, fill, path, pid, press, prove, root, run, send, shell, shot, start, stop, until } = device;
const [apk, out] = process.argv.slice(2);
const ADB = join(process.env.ANDROID_HOME, 'platform-tools/adb');
let deck = '';

const home = async () => {
  if ((await path()) === '/') return;
  await stop();
  await start();
};
async function enter() {
  await home();
  await click('o deck', `document.querySelector('a[href="/deck/${deck}"]')`);
  await until('o deck não abriu', async () => (await path()) === `/deck/${deck}` && (await run(`!!document.querySelector('[aria-label="Adicionar carta"]')`)));
}
async function type(text) {
  await until('a busca não abriu', () => run(`!!document.querySelector('dialog[open] input[aria-label="Nome da carta"]')`), 15_000);
  await run(`(() => { const field = document.querySelector('dialog[open] input[aria-label="Nome da carta"]'); field.value = ${JSON.stringify(text)}; field.dispatchEvent(new Event('input', { bubbles: true })); })()`);
}
const found = () => run(`document.querySelector('.found-cards')?.innerText.replace(/\\s+/g, ' ').trim() ?? ''`);
const isIdle = () => run(`document.querySelector('.found-cards')?.getAttribute('aria-busy') === 'false'`);
const result = (name) => `[...document.querySelectorAll('.found-cards .card-row')].find((r) => r.innerText.includes(${JSON.stringify(name)}))?.querySelector('.card-open')`;
async function search(text) {
  await press('Adicionar carta');
  await type(text);
}
/** Abre a carta achada e espera as edições. */
async function choose(name) {
  await until(`"${name}" não foi achada`, () => run(`!!(${result(name)})`), 30_000);
  await click(name, result(name));
  await until('a janela da carta não abriu', async () => (await dialogs()) === 2);
  await until('as edições não chegaram', () => run(`!/Procurando/.test(document.querySelector('.card-choice [role=status]')?.innerText ?? 'Procurando')`), 30_000);
}
/** O que o banco tem no deck, por nome. */
async function saved() {
  const { cards } = await ask({ read: { deck } });
  return cards.map(({ name, quantity }) => `${quantity} ${name}`).sort().join(', ');
}
async function has(expected) {
  const now = await saved();
  if (now !== expected) throw new Error(`o banco devia ter "${expected}", e tem "${now}"`);
}
/** O `navigator.onLine` do WebView não acompanha o modo avião: quem responde é o Android. */
const airplane = async (isOn) => {
  root(`cmd connectivity airplane-mode ${isOn ? 'enable' : 'disable'}`);
  await until(`o modo avião não ${isOn ? 'ligou' : 'desligou'} (não é defeito do aplicativo)`, () => {
    const network = /Active default network: (\S+)/.exec(shell('dumpsys connectivity'))?.[1];
    if (!network) throw new Error('o Android não disse qual é a rede');
    return (network === 'none') === isOn;
  }, 60_000);
};
/** Outro processo segura o banco por mais tempo do que a gravação espera. */
const holdBank = () => spawn(ADB, ['shell', `su 0 sh -c '(echo "BEGIN EXCLUSIVE;"; sleep 14) | sqlite3 ${DATABASE}'`], { stdio: 'ignore' });

/** Encerra o aplicativo um instante depois de o diário do banco passar a valer, como no `app-deck.mjs`. */
const CUTTER = `n=0; while [ $n -lt 3000000 ]; do n=$((n+1)); if [ -s ${DATABASE}-journal ]; then b=x; read -r -N 1 b < ${DATABASE}-journal 2>/dev/null; if [ -n "$b" ] && [ "$b" != x ]; then i=0; while [ $i -lt $2 ]; do i=$((i+1)); done; kill -9 $1; exit; fi; fi; done`;

await prove(out, {
  'instala do zero e cria um deck': async () => {
    const answer = device.install(apk);
    if (!/Success/.test(answer)) throw new Error(answer);
    await start();
    await press('Novo deck');
    await fill('Busca', 'Criar');
    await until('o deck não foi gravado', async () => (await path()).startsWith('/deck/'));
    deck = (await path()).replace('/deck/', '');
  },
  'procura no Scryfall, adiciona, e a carta continua depois de reabrir': async () => {
    device.requests.length = 0;
    await search('lightning bolt');
    await choose('Lightning Bolt');
    if (!device.requests.some((url) => url.startsWith('https://api.scryfall.com/'))) throw new Error('a carta apareceu sem pedido ao Scryfall');
    await shot('carta-escolhida');
    const editions = await run(`document.querySelector('.card-choice select').options.length`);
    await press('Adicionar');
    await until('a tela não disse que adicionou', () => run(`/adicionada/.test(document.querySelector('.added')?.innerText ?? '')`), 15_000);
    await until('a janela da carta não fechou', async () => (await dialogs()) === 1);
    await press('Fechar');
    await until('a carta não está no deck', () => run(`!!row('Lightning Bolt')`), 15_000);
    await until('a gravação não terminou', async () => (await saved()) !== '', 15_000);
    await has('1 Lightning Bolt');
    await stop();
    await start();
    await enter();
    await until('reaberto, a carta não está no deck', () => run(`!!row('Lightning Bolt')`), 15_000);
    await has('1 Lightning Bolt');
    return `${editions} edições para escolher`;
  },
  'o Voltar fecha uma janela de cada vez': async () => {
    await enter();
    await search('lightning bolt');
    await choose('Lightning Bolt');
    for (const [left, what] of [[1, 'só a da carta'], [0, 'a da busca']]) {
      back();
      await until(`o Voltar não fechou ${what}`, async () => (await dialogs()) === left, 10_000);
      await sleep(700);
      if ((await dialogs()) !== left || (await path()) !== `/deck/${deck}`) throw new Error(`depois de fechar ${what}: ${await dialogs()} janelas em ${await path()}`);
    }
    back();
    await until('não foi para Decks', async () => (await path()) === '/');
    await has('1 Lightning Bolt');
  },
  'a internet cai no meio da busca: diz "Sem internet", e tentar de novo acha': async () => {
    await enter();
    const errors = consoleErrors.length;
    // O pedido fica parado no WebView até o modo avião ligar.
    const paused = new Promise((ok) => {
      const hear = ({ method, params }) => {
        if (method !== 'Fetch.requestPaused') return;
        device.listeners.delete(hear);
        ok(params.requestId);
      };
      device.listeners.add(hear);
    });
    await send('Fetch.enable', { patterns: [{ urlPattern: 'https://api.scryfall.com/*' }] });
    try {
      await search('counterspell');
      const requestId = await Promise.race([paused, sleep(20_000)]);
      if (!requestId) throw new Error('a busca não pediu nada ao Scryfall');
      await airplane(true);
      await send('Fetch.continueRequest', { requestId });
      await send('Fetch.disable');
      await until('a busca não terminou', isIdle, 40_000);
      const text = await found();
      await shot('sem-internet');
      // O estilo põe o título em maiúsculas.
      if (!/sem internet/i.test(text) || /nenhuma carta encontrada/i.test(text)) throw new Error(`sem internet, a tela disse: ${text}`);
      // A carta já vista continua à mão.
      await type('lightning bolt');
      await until('sem internet, a carta já vista não apareceu', () => run(`!!(${result('Lightning Bolt')})`), 20_000);
      await type('counterspell');
      await until('"Tentar de novo" não apareceu', () => run(`!!button('Tentar de novo')`), 40_000);
    } finally {
      await airplane(false);
    }
    // A rede do emulador demora um pouco a servir depois de voltar.
    await until('de volta a internet, a carta não foi achada', async () => {
      if (await run(`!!(${result('Counterspell')})`)) return true;
      if (await run(`!!button('Tentar de novo')`)) await press('Tentar de novo');
      await sleep(3_000);
      return false;
    }, 60_000);
    // O WebView escreve no console cada pedido que a rede derrubou.
    const expected = consoleErrors.splice(errors);
    const strange = expected.filter((error) => !/ERR_INTERNET_DISCONNECTED|ERR_NAME_NOT_RESOLVED|ERR_NETWORK_CHANGED|ERR_ADDRESS_UNREACHABLE/.test(error));
    if (strange.length) throw new Error(`no console: ${strange.join(' | ')}`);
    await has('1 Lightning Bolt');
  },
  'com o banco ocupado, a adição falha com aviso, e a repetição põe a carta uma vez só': async () => {
    await enter();
    await search('counterspell');
    await choose('Counterspell');
    const errors = consoleErrors.length;
    const holder = holdBank();
    const freed = new Promise((ok) => holder.on('exit', ok));
    await sleep(1_200);
    await press('Adicionar');
    // Com a busca aberta, a falha é uma linha nela. O botão vem quando a busca fecha.
    const warns = () => run(`/não consegui adicionar a carta/i.test([...document.querySelectorAll('dialog[open]')].map((d) => d.textContent).join(' '))`);
    await until('a falha não apareceu na busca', warns, 30_000);
    if (await run(`/adicionada/i.test(document.querySelector('.added')?.textContent ?? '')`)) throw new Error('a tela diz que adicionou a carta que falhou');
    await shot('falha-na-busca');
    await freed;
    await has('1 Lightning Bolt');
    await press('Fechar');
    await until('a janela da falha não abriu', async () => (await warns()) && (await run(`!!button('Tentar de novo')`)), 15_000);
    await shot('falha-na-adicao');
    await press('Tentar de novo');
    await until('a repetição não gravou', async () => (await saved()).includes('Counterspell'), 20_000);
    await sleep(1_000);
    await has('1 Counterspell, 1 Lightning Bolt');
    const expected = consoleErrors.splice(errors);
    return expected.length ? `no console, da falha: ${expected.join(' | ')}` : '';
  },
  'morto durante a adição, a carta entra inteira ou não entra': async () => {
    const seen = [];
    const count = (what) => seen.filter((one) => one === what).length;
    let copies = 1;
    // A morte cai com o diário já valendo, e depois disso conforme a espera: antes ou depois do fim.
    const waits = [0, 200, 0, 1_000, 0, 5_000, 50, 20_000, 0, 100, 0, 500, 0, 0];
    while (waits.length && (count('não entrou') < 2 || !count('entrou'))) {
      const wait = waits.shift();
      await enter();
      await search('counterspell');
      await choose('Counterspell');
      // As cartas vistas também se gravam: a mira só entra depois.
      await sleep(1_000);
      const before = pid();
      const cutter = spawn(ADB, ['shell', `su 0 sh -s ${before} ${wait}`], { stdio: ['pipe', 'ignore', 'ignore'] });
      cutter.stdin.end(CUTTER);
      await sleep(500);
      if (pid() !== before) throw new Error('morreu antes do toque (não é defeito do aplicativo)');
      await run(`(button('Adicionar').click(), true)`).catch(() => {});
      const died = await until('ninguém morreu', () => pid() !== before, 10_000).catch(() => false);
      cutter.kill();
      await stop();
      // A cópia, aberta aqui com o diário, diz como o banco tem de ficar.
      const db = device.copyDatabase(`adicao-${seen.length}`);
      device.isWhole(db);
      const right = db.prepare("SELECT quantity FROM deck_cards WHERE deck_id = ? AND name = 'Counterspell'").all(deck).map(({ quantity }) => quantity).join();
      db.close();
      await start();
      const now = (await ask({ read: { deck } })).cards.filter(({ name }) => name === 'Counterspell').map(({ quantity }) => quantity).join();
      if (now !== right) throw new Error(`o banco recuperado tem ${right}, e o aplicativo abriu com ${now}`);
      if (now !== `${copies}` && now !== `${copies + 1}`) throw new Error(`eram ${copies}, e depois da morte há ${now}`);
      if (!died && now !== `${copies + 1}`) throw new Error('ninguém morreu, e a carta não entrou');
      seen.push(!died ? 'sem morte' : now === `${copies}` ? 'não entrou' : 'entrou');
      copies = Number(now);
    }
    await has([`${copies} Counterspell`, '1 Lightning Bolt'].sort().join(', '));
    if (count('não entrou') < 2) throw new Error(`nenhuma ou só uma morte caiu antes do fim da gravação: ${seen.join(', ')} (não é defeito do aplicativo)`);
    return seen.join(', ');
  },
});
