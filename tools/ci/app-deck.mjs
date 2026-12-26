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
  'ensaio: a página trocada logo depois de abrir': async () => {
    const seen = [];
    for (let lap = 1; lap <= 60; lap += 1) {
      await stop();
      await start();
      // Metade troca na hora, como o passo que falhou; metade espera a página se aquietar.
      const isAtOnce = lap % 2 === 1;
      if (!isAtOnce) await sleep(2_500);
      device.consoleErrors.splice(0);
      await device.send('Page.navigate', { url: `http://tauri.localhost/deck/${decks.hundred}` });
      await until('o deck não abriu', () => run(`document.readyState === 'complete' && document.querySelectorAll('.card-row').length > 0`));
      await sleep(400);
      const errors = device.consoleErrors.splice(0);
      if (errors.length) seen.push(`${isAtOnce ? 'na hora' : 'depois de esperar'}: ${errors.join(' | ')}`);
    }
    return `${seen.length} de 60 voltas com erro. ${seen.join(' ; ')}`;
  },
});
