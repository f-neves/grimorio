// A casca no Android: o "Tentar de novo" com a abertura do banco presa, e o que a política de
// segurança deixa a página pedir de fora.
//
//   node tools/ci/app-shell.mjs <novo.apk> <pasta de saída> [abertura|rede]
//
// Sem a última palavra, faz as duas partes. A abertura presa é simulada na página: o primeiro
// pedido dela só chega à casca quando o roteiro o solta. O segundo é de verdade.
import { sleep } from './chrome.mjs';
import * as device from './app-device.mjs';

const { ask, consoleErrors, press, prove, run, send, shot, start, stop, until } = device;
const [apk, out, part] = process.argv.slice(2);
if (!out || ![undefined, 'abertura', 'rede'].includes(part)) {
  console.log('::error::uso: app-shell.mjs <novo.apk> <pasta> [abertura|rede]');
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

await prove(out, { ...install, ...(part === 'rede' ? {} : opening), ...(part === 'abertura' ? {} : network) });
