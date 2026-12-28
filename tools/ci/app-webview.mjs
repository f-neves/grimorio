// WebView antigo demais: o aplicativo avisa no lugar da tela vazia. No que serve, abre em
// Decks, sem o aviso, e cria e reabre um deck: a tela dele vem num arquivo à parte, que
// com um byte trocado é recusado.
//
//   node tools/ci/app-webview.mjs <novo.apk> <pasta de saída>
import { answered, click, consoleErrors, fill, install, launch, path, press, prove, run, send, shot, start, stop, until } from './app-device.mjs';

// O mesmo de crates/grimorio-ui/requirements.js.
const MINIMUM = 97;

const [apk, out] = process.argv.slice(2);
if (!out) {
  console.log('::error::uso: app-webview.mjs <novo.apk> <pasta>');
  process.exit(2);
}

/** Calcula na página só com o que o Chrome 66 entende: o `run` do app-device.mjs não serve. */
async function old(expression) {
  const { result, exceptionDetails } = await send('Runtime.evaluate', { expression, returnByValue: true });
  if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
  return result.value;
}
const notice = () => old(`(document.querySelector('main[role=alert]') || { innerText: '' }).innerText`);
const opened = () => old(`!!document.querySelector('[data-new-deck]')`);
/** O menu só existe com a tela do deck inteira, e não enquanto ela chega nem se não chegou. */
const deckOpened = () => until('a tela do deck não abriu', async () => (await path()).startsWith('/deck/') && (await run(`!!button('Menu do deck')`)));

// O primeiro pedido do arquivo à parte chega com um byte trocado. Os seguintes, certos.
const SPOIL = `(() => {
  const real = window.fetch;
  window.spoiled = 0;
  window.fetch = async (...args) => {
    const answer = await real(...args);
    if (window.spoiled || !/split.*\\.wasm$/.test(answer.url)) return answer;
    window.spoiled = 1;
    const bytes = new Uint8Array(await answer.arrayBuffer());
    bytes[bytes.length - 1] ^= 1;
    return new Response(bytes, { headers: { 'content-type': 'application/wasm' } });
  };
})()`;

/** Com um deck aberto: recarregado com o byte trocado, ele não abre. Pedido de novo, abre. */
async function refusesSpoiled() {
  const { identifier } = await send('Page.addScriptToEvaluateOnNewDocument', { source: SPOIL });
  await answered();
  await send('Page.reload');
  await until('o arquivo à parte não foi pedido', () => run('window.spoiled === 1'));
  await until('com um byte trocado, a tela não disse que não abriu', () => run(`/Não consegui abrir a tela do deck/i.test(document.body.innerText)`), 20_000);
  if (await run(`!!button('Menu do deck')`)) throw new Error('com um byte trocado, o deck abriu');
  // A recusa escreve no console, como deve.
  const errors = consoleErrors.splice(0);
  if (errors.some((error) => !/integrity|split/.test(error))) throw new Error(`outro erro no console: ${errors.join(' | ')}`);
  await press('Tentar de novo');
  await deckOpened();
  await send('Page.removeScriptToEvaluateOnNewDocument', { identifier });
}

await prove(out, {
  'o WebView antigo mostra o aviso, e o que serve abre Decks e um deck': async () => {
    const answer = install(apk);
    if (!/Success/.test(answer)) throw new Error(answer);
    await launch();
    const version = Number(/Chrome\/(\d+)/.exec(await old('navigator.userAgent'))[1]);
    if (version >= MINIMUM) {
      await until(`com o WebView ${version}, a tela Decks não apareceu`, opened);
      if (await notice()) throw new Error(`com o WebView ${version}, há um aviso: ${await notice()}`);
      await shot(`webview-${version}`);
      await press('Novo deck');
      await fill('Neste WebView', 'Criar');
      await deckOpened();
      // De novo, com a página do zero.
      await stop();
      await start();
      await click('o deck', `document.querySelector('a[href^="/deck/"]')`);
      await deckOpened();
      await shot(`webview-${version}-deck`);
      const parts = await run(`performance.getEntriesByType('resource').map(({ name }) => name).filter((name) => /split.*\\.wasm$/.test(name)).join()`);
      const origin = await run('location.origin');
      if (!(await run(`isSecureContext && !!crypto.subtle`))) throw new Error(`em ${origin}, não há crypto.subtle`);
      if (!parts) throw new Error('a tela do deck não veio num arquivo à parte');
      await refusesSpoiled();
      return `WebView ${version}, abriu Decks e o deck, e recusou o arquivo com um byte trocado. Em ${origin}, com crypto.subtle: ${parts}`;
    }
    const text = await until(`com o WebView ${version}, o aviso não apareceu`, notice);
    await shot(`webview-${version}`);
    for (const part of ['Atualize o WebView', `${MINIMUM} ou mais novo`, `tem a versão ${version}.`]) {
      if (!text.includes(part)) throw new Error(`o aviso não diz "${part}": ${text}`);
    }
    if (await opened()) throw new Error('o aviso apareceu com a tela Decks por baixo');
    // Aqui o erro é esperado: é por ele que a página não abre.
    const expected = consoleErrors.splice(0);
    return `WebView ${version}, com o aviso. No console: ${expected.join(' | ') || 'nada'}`;
  },
});
