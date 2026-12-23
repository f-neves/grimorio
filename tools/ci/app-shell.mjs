// A casca no Android: o "Tentar de novo" com a abertura do banco presa, e o que a política de
// segurança deixa a página pedir de fora, e a página que não sai para outro endereço.
//
//   node tools/ci/app-shell.mjs <novo.apk> <pasta de saída> [abertura|rede|saida]
//
// Sem a última palavra, faz as três partes. A abertura presa é simulada na página: o primeiro
// pedido dela só chega à casca quando o roteiro o solta. O segundo é de verdade.
import { sleep } from './chrome.mjs';
import * as device from './app-device.mjs';

const { ask, click, consoleErrors, dialogs, fill, path, press, prove, run, send, shot, start, stop, until } = device;
const [apk, out, part] = process.argv.slice(2);
if (!out || ![undefined, 'abertura', 'rede', 'saida'].includes(part)) {
  console.log('::error::uso: app-shell.mjs <novo.apk> <pasta> [abertura|rede|saida]');
  process.exit(2);
}

// O WebView põe o `ipc` na página ao criar o documento, talvez depois deste script. Troca-se
// quando o documento acaba de ser lido, antes de o módulo da página rodar.
const HOLD = `(() => {
  window.opens = 0;
  document.addEventListener('readystatechange', () => {
    const real = window.ipc;
    Object.defineProperty(window, 'ipc', { configurable: true, value: { postMessage(data) {
      if (JSON.parse(data).cmd === 'store_open' && ++window.opens === 1) window.release = () => real.postMessage(data);
      else real.postMessage(data);
    } } });
  }, { once: true });
})()`;
const text = () => run(`document.body.innerText.replace(/\\s+/g, ' ')`);
const offers = () => run(`!!button('Tentar de novo')`);
const showsDeck = () => run(`!!document.querySelector('[aria-label="Menu de Guardado"]')`);

const install = {
  'instala do zero, com um deck': async () => {
    const answer = device.install(apk);
    if (!/Success/.test(answer)) throw new Error(answer);
    await start();
    await ask({ create: { name: 'Guardado', format: null } });
  },
};

const opening = {
  'com a abertura presa, "Tentar de novo" aparece e abre o banco': async () => {
    const { identifier } = await send('Page.addScriptToEvaluateOnNewDocument', { source: HOLD });
    await send('Page.reload');
    await until('a abertura não ficou presa (não é defeito do aplicativo)', () => run(`window.opens === 1 && !!window.release`));
    await until('"Tentar de novo" não apareceu', offers, 25_000);
    await shot('abertura-presa');
    await press('Tentar de novo');
    await until('o toque não pediu outra abertura', () => run('window.opens === 2'), 5_000);
    await until('os decks não apareceram', showsDeck, 20_000);
    if (await offers()) throw new Error('o botão continua na tela');
    // A resposta atrasada da primeira não muda nada.
    await run('window.release()');
    await sleep(2_000);
    if (!(await showsDeck()) || (await offers())) throw new Error(`a primeira resposta mudou a tela: ${await text()}`);
    await send('Page.removeScriptToEvaluateOnNewDocument', { identifier });
    await stop();
    await start();
    await until('fechado e aberto, o deck não está lá', showsDeck);
  },
};

const network = {
  'a página pede ao Scryfall, e a mais ninguém': async () => {
    const get = (url) => run(`await fetch(${JSON.stringify(url)}).then((answer) => answer.status, () => 0)`);
    const found = await get('https://api.scryfall.com/cards/named?exact=Opt');
    if (found !== 200) throw new Error(`o Scryfall respondeu ${found || 'nada: barrado, ou sem rede'}`);
    const before = consoleErrors.length;
    await run(`(window.barred = [], addEventListener('securitypolicyviolation', (event) => window.barred.push(event.blockedURI)), true)`);
    const others = ['http://api.scryfall.com/cards/named?exact=Opt', 'https://api.scryfall.com:8443/', 'https://scryfall.com/', 'https://example.com/'];
    for (const url of others) await get(url);
    await sleep(500);
    const barred = await run('window.barred.length');
    // Cada barrado escreve no console, como deve.
    consoleErrors.splice(before);
    if (barred !== others.length) throw new Error(`a política barrou ${barred} de ${others.length}`);
  },
};

const OUTSIDE = 'https://example.com/';
const WAYS = {
  'troca de endereço': `location.assign('${OUTSIDE}')`,
  'toque num link': `Object.assign(document.createElement('a'), { href: '${OUTSIDE}' }).click()`,
  'link para outra janela': `(() => { const link = Object.assign(document.createElement('a'), { href: '${OUTSIDE}', target: '_blank' }); document.body.append(link); link.click(); link.remove(); })()`,
  'janela nova': `(window.open('${OUTSIDE}'), true)`,
  'formulário, por GET': `(() => { const form = Object.assign(document.createElement('form'), { action: '${OUTSIDE}' }); document.body.append(form); form.submit(); form.remove(); })()`,
  'formulário, por POST': `(() => { const form = Object.assign(document.createElement('form'), { action: '${OUTSIDE}', method: 'post' }); document.body.append(form); form.submit(); form.remove(); })()`,
};
const leaving = {
  'a página não sai para outro endereço': async () => {
    await start();
    const errors = consoleErrors.length;
    // Some se a página for trocada, mesmo que volte.
    await run('(window.mark = true)');
    const left = [];
    for (const [way, expression] of Object.entries(WAYS)) {
      await run(`(${expression}, true)`).catch(() => {});
      await sleep(3_000);
      if (await run(`window.mark === true && location.origin === 'http://tauri.localhost'`).catch(() => false)) continue;
      left.push(way);
      await stop();
      await start();
      await run('(window.mark = true)');
    }
    // A política escreve no console o formulário que barrou, como deve.
    consoleErrors.splice(errors);
    if (left.length) throw new Error(`saiu por: ${left.join(', ')}`);
    if (!(await showsDeck())) throw new Error(`a tela mudou: ${await text()}`);
  },
  'as janelas com formulário, de texto e de quantidade, continuam funcionando': async () => {
    // Enter no campo é o envio do formulário, e não o toque no botão.
    const enter = () => run(`document.querySelector('dialog[open] form').requestSubmit()`);
    const type = async (value) => {
      await until('a janela não abriu com o campo', () => run(`!!document.querySelector('dialog[open] input')`), 15_000);
      await run(`(() => { const field = document.querySelector('dialog[open] input'); field.value = ${JSON.stringify(value)}; field.dispatchEvent(new Event('input', { bubbles: true })); })()`);
      await sleep(200);
    };
    await press('Novo deck');
    await fill('Pelo botão', 'Criar');
    await until('o deck não foi gravado', async () => (await path()).startsWith('/deck/'));
    const deck = (await path()).replace('/deck/', '');
    const printing = { Asked: { id: 'çs', oracle_id: 'oçs', set_code: 'tst', collector_number: '1', lang: 'en', name: 'Carta', printed_name: null, type_line: 'Instant', oracle_text: '', mana_cost: '', mana_value: 1, colors: [], color_identity: [], layout: 'normal', has_back: false } };
    await ask({ add_card: { deck, card: { name: 'Carta', zone: 'Main', quantity: 1, finish: 'Nonfoil', proxy: false, printing } } });
    await stop();
    await start();
    await press('Menu de Pelo botão');
    await press('Renomear');
    await type('Pelo formulário');
    await enter();
    await until('o nome não mudou', () => run(`!!document.querySelector('[aria-label="Menu de Pelo formulário"]')`), 15_000);
    await until('a janela não fechou', async () => !(await dialogs()));
    await click('o deck', `document.querySelector('a[href="/deck/${deck}"]')`);
    const quantity = async (want) => until(`a quantidade não ficou ${want}`, () => run(`row('Carta')?.querySelector('.card-quantity')?.textContent.trim() === '${want}'`), 15_000);
    await until('a carta não apareceu', () => run(`!!row('Carta')`));
    for (const [want, submit] of [['5', () => press('Salvar')], ['7', enter]]) {
      await click('o menu da carta', `row('Carta')?.querySelector('.card-menu')`);
      await press('Mudar quantidade');
      await type(want);
      await submit();
      await quantity(want);
      await until('a gravação não terminou', async () => !(await run(`!!document.querySelector('.card-row[aria-busy=true], dialog[open]')`)));
    }
    const [saved] = (await ask({ read: { deck } })).cards;
    if (saved.quantity !== 7) throw new Error(`o banco tem ${saved.quantity}`);
  },
};

const PARTS = { abertura: opening, rede: network, saida: leaving };
await prove(out, Object.assign({}, install, ...(part ? [PARTS[part]] : Object.values(PARTS))));
