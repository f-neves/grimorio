// A casca no Android: o "Tentar de novo" com a abertura do banco presa, e o que a política de
// segurança deixa a página pedir de fora, e a página que não sai para outro endereço.
//
//   node tools/ci/app-shell.mjs <novo.apk> <pasta de saída> [abertura|rede|saida|cabecalhos]
//
// Sem a última palavra, faz todas as partes. A abertura presa é simulada na página: o primeiro
// pedido não chega à casca e falha quando o roteiro manda. O segundo é de verdade, e espera.
import { createServer } from 'node:net';
import { sleep } from './chrome.mjs';
import * as device from './app-device.mjs';

const { adb, ask, click, consoleErrors, dialogs, fill, path, press, prove, run, send, shot, start, stop, until } = device;
const [apk, out, part] = process.argv.slice(2);
if (!out || ![undefined, 'abertura', 'rede', 'saida', 'cabecalhos'].includes(part)) {
  console.log('::error::uso: app-shell.mjs <novo.apk> <pasta> [abertura|rede|saida|cabecalhos]');
  process.exit(2);
}

// O WebView põe o `ipc` na página ao criar o documento, talvez depois deste script. Troca-se
// quando o documento acaba de ser lido, antes de o módulo da página rodar.
const HOLD = `(() => {
  window.opens = 0;
  document.addEventListener('readystatechange', () => {
    const real = window.ipc;
    Object.defineProperty(window, 'ipc', { configurable: true, value: { postMessage(data) {
      const { cmd, error } = JSON.parse(data);
      if (cmd !== 'store_open') return real.postMessage(data);
      window.opens += 1;
      if (window.opens === 1) window.failFirst = () => {
        const tauri = window.__TAURI_INTERNALS__;
        if (!tauri.callbacks.has(error)) return false;
        tauri.runCallback(error, 'falha do roteiro');
        return true;
      };
      else window.release = () => real.postMessage(data);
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
    await device.answered();
    await send('Page.reload');
    await until('a abertura não ficou presa (não é defeito do aplicativo)', () => run(`window.opens === 1 && !!window.failFirst`));
    await until('"Tentar de novo" não apareceu', offers, 25_000);
    await shot('abertura-presa');
    await press('Tentar de novo');
    await until('o toque não pediu outra abertura', () => run('window.opens === 2'), 5_000);
    // A primeira falha com a segunda ainda sem resposta: a tela continua esperando.
    await sleep(500);
    const waiting = await text();
    if (!(await run('window.failFirst()'))) throw new Error('a primeira já tinha resposta (não é defeito do aplicativo)');
    await sleep(1_500);
    if ((await text()) !== waiting || (await dialogs())) throw new Error(`a falha da primeira chegou à tela: ${await text()}`);
    await run('window.release()');
    await until('os decks não apareceram', showsDeck, 20_000);
    if (await offers()) throw new Error('o botão continua na tela');
    await send('Page.removeScriptToEvaluateOnNewDocument', { identifier });
    await stop();
    await start();
    await until('fechado e aberto, o deck não está lá', showsDeck);
  },
};

/** Faz e devolve o que a política barrou: a diretiva e o endereço de cada um. */
async function barredBy(work) {
  // O que é barrado escreve no console, como deve.
  const errors = consoleErrors.length;
  await run(`(window.barred ??= (addEventListener('securitypolicyviolation', (event) => window.barred.push(event.effectiveDirective + ' ' + event.blockedURI)), []), window.barred.length = 0, true)`);
  await work();
  await sleep(1_000);
  consoleErrors.splice(errors);
  return JSON.parse(await run('JSON.stringify(window.barred)'));
}
function same(found, expected) {
  const [has, wants] = [found, expected].map((list) => [...list].sort().join('; '));
  if (has !== wants) throw new Error(`a política devia barrar "${wants}", e barrou "${has}"`);
}

const network = {
  'a página pede ao Scryfall, e a mais ninguém': async () => {
    const found = await run(`await fetch('https://api.scryfall.com/cards/named?exact=Opt').then((answer) => answer.status, () => 0)`);
    if (found !== 200) throw new Error(`o Scryfall respondeu ${found || 'nada: barrado, ou sem rede'}`);
    const fetched = ['http://api.scryfall.com/cards/named?exact=Opt', 'https://api.scryfall.com:8443/', 'https://scryfall.com/', 'https://example.com/'];
    const barred = await barredBy(async () => {
      for (const url of fetched) await run(`await fetch(${JSON.stringify(url)}).then(() => true, () => false)`);
      await run(`(navigator.sendBeacon('https://example.com/aviso', 'x'), true)`);
      await run(`(() => { try { new WebSocket('wss://example.com/ws'); } catch {} })()`);
      await run(`(() => { try { new EventSource('https://example.com/fluxo'); } catch {} })()`);
      await run(`(new Image().src = 'https://example.com/imagem.png', true)`);
      await run(`(() => { for (const [tag, more] of [['base', { href: 'https://example.com/' }], ['object', { data: 'https://example.com/objeto' }], ['iframe', { src: 'https://example.com/quadro' }]]) { const element = Object.assign(document.createElement(tag), more); document.body.append(element); setTimeout(() => element.remove(), 500); } })()`);
    });
    same(barred, [
      ...fetched.map((url) => `connect-src ${url}`),
      'connect-src https://example.com/aviso',
      'connect-src wss://example.com/ws',
      'connect-src https://example.com/fluxo',
      'img-src https://example.com/imagem.png',
      'base-uri https://example.com/',
      // Destes dois, o WebView só conta a origem.
      'object-src https://example.com',
      'frame-src https://example.com',
    ]);
    return `${barred.length} barrados, cada um pela sua diretiva`;
  },
};

const HEADER = 'x-requested-with';
const headers = {
  'o modelo do aparelho e a montagem do Android não saem para o Scryfall': async () => {
    await run(`await fetch('https://api.scryfall.com/cards/named?exact=Opt').then((answer) => answer.status)`);
    await run(`await new Promise((ok, no) => { const image = new Image(); image.onload = () => ok(true); image.onerror = () => no(new Error('a imagem não veio')); image.src = 'https://cards.scryfall.io/small/front/b/b/bbc99a51-1501-4525-a3cc-f48249b64bed.jpg'; })`);
    // De onde vem o índice de impressões. O pedido sai, haja ou não resposta.
    const site = 'https://grimorio-previa.grimorio-mtg.workers.dev/';
    await run(`await fetch('${site}impressoes-3.json', { credentials: 'omit', referrerPolicy: 'no-referrer' }).then(() => true, () => false)`);
    const found = {};
    for (const host of ['https://api.scryfall.com/', 'https://cards.scryfall.io/', site]) {
      const sent = await until(`sem os cabeçalhos de ${host}`, () => device.headersTo(host), 10_000);
      found[host] = Object.fromEntries(Object.entries(sent).map(([name, value]) => [name.toLowerCase(), value]));
      console.log(`  ${host} ${JSON.stringify(found[host])}`);
    }
    const [model, build] = ['ro.product.model', 'ro.build.id'].map((name) => device.shell(`getprop ${name}`).trim());
    if (!model || !build) throw new Error('não li o modelo e a montagem do aparelho (não é defeito do aplicativo)');
    const page = await run('navigator.userAgent');
    for (const [host, sent] of Object.entries(found)) {
      const all = JSON.stringify(sent);
      for (const [what, value] of [['o modelo do aparelho', model], ['a montagem do Android', build]]) if (all.includes(value)) throw new Error(`${what} sai para ${host}`);
      // O aviso de WebView antigo lê a versão daqui.
      if (sent['user-agent'] !== page || !/Chrome\/\d+/.test(page)) throw new Error(`para ${host} vai "${sent['user-agent']}", e a página lê "${page}"`);
    }
    // Conhecido e registrado no contrato: quem o põe é o WebView.
    return `User-Agent: ${page}. ${HEADER}: ${Object.values(found).map((sent) => sent[HEADER] ?? 'não sai').join(' e ')}`;
  },
};

// O endereço de fora é esta máquina: ela conta as conexões, e basta uma para ter saído. Não há
// certificado, então a página de fora nunca abre.
const OUTSIDE_PORT = 9443;
const OUTSIDE = `https://localhost:${OUTSIDE_PORT}/`;
const WAYS = {
  'troca de endereço': `location.assign('${OUTSIDE}')`,
  'toque num link': `Object.assign(document.createElement('a'), { href: '${OUTSIDE}' }).click()`,
  'link para outra janela': `(() => { const link = Object.assign(document.createElement('a'), { href: '${OUTSIDE}', target: '_blank' }); document.body.append(link); link.click(); link.remove(); })()`,
  'janela nova': `(window.open('${OUTSIDE}'), true)`,
  // O sistema dá a volta para esta máquina em todo nome que acaba em `.localhost`.
  'nome parecido': `location.assign('https://tauri.localhost.localhost:${OUTSIDE_PORT}/')`,
  'porta trocada': `location.assign('http://tauri.localhost:${OUTSIDE_PORT}/')`,
  'esquema trocado': `location.assign('https://tauri.localhost/')`,
  'outro aplicativo, por intent:': `location.assign('intent://localhost:${OUTSIDE_PORT}/#Intent;scheme=https;action=android.intent.action.VIEW;end')`,
  'documento feito na página, por blob:': `location.assign(URL.createObjectURL(new Blob(['fora'], { type: 'text/html' })))`,
  'formulário, por GET': `(() => { const form = Object.assign(document.createElement('form'), { action: '${OUTSIDE}por-get' }); document.body.append(form); form.submit(); form.remove(); })()`,
  'formulário, por POST': `(() => { const form = Object.assign(document.createElement('form'), { action: '${OUTSIDE}por-post', method: 'post' }); document.body.append(form); form.submit(); form.remove(); })()`,
};
const leaving = {
  'a página não sai para outro endereço': async () => {
    // O deck entrou direto no banco: a tela só o mostra ao abrir de novo.
    await stop();
    await start();
    // Some se a página for trocada, mesmo que volte.
    await run('(window.mark = true)');
    const left = [];
    const barred = [];
    let calls = 0;
    const outside = createServer((socket) => {
      calls += 1;
      socket.on('error', () => {}).destroy();
    });
    await new Promise((ok, no) => outside.on('error', no).listen(OUTSIDE_PORT, '127.0.0.1', ok));
    adb('reverse', `tcp:${OUTSIDE_PORT}`, `tcp:${OUTSIDE_PORT}`);
    for (const [way, expression] of Object.entries(WAYS)) {
      calls = 0;
      const found = await barredBy(async () => {
        await run(`(${expression}, true)`).catch(() => {});
        await sleep(2_000);
      }).catch(() => []);
      barred.push(...found.map((one) => `${way}: ${one}`));
      const front = device.shell('dumpsys activity activities | grep -m1 ResumedActivity');
      const stayed = front.includes(device.PACKAGE) && (await run(`window.mark === true && location.origin === 'http://tauri.localhost'`).catch(() => false));
      console.log(`  ${way}: ${stayed ? 'a página ficou' : 'a página saiu'}, ${calls} conexões de fora, violação: ${found.join('; ') || 'nenhuma'}`);
      if (stayed && !calls) continue;
      left.push(way);
      await stop();
      await start();
      await run('(window.mark = true)');
    }
    outside.close();
    adb('reverse', '--remove', `tcp:${OUTSIDE_PORT}`);
    if (left.length) throw new Error(`saiu por: ${left.join(', ')}`);
    if (!(await showsDeck())) throw new Error(`a tela mudou: ${await text()}`);
    // A casca não vê o POST: esse, só a política barra. O resto, até o formulário por GET, para
    // antes, sem violação. Sem as travas, o roteiro sai.
    same(barred, [`formulário, por POST: form-action ${OUTSIDE}por-post`]);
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

const PARTS = { abertura: opening, rede: network, saida: leaving, cabecalhos: headers };
await prove(out, Object.assign({}, install, ...(part ? [PARTS[part]] : Object.values(PARTS))));
