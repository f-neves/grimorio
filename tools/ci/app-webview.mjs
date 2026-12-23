// WebView antigo demais: o aplicativo avisa no lugar da tela vazia. No que serve, abre em
// Decks, sem o aviso.
//
//   node tools/ci/app-webview.mjs <novo.apk> <pasta de saída>
import { consoleErrors, install, launch, prove, send, shot, until } from './app-device.mjs';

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

await prove(out, {
  'o WebView antigo mostra o aviso, e o que serve abre em Decks': async () => {
    const answer = install(apk);
    if (!/Success/.test(answer)) throw new Error(answer);
    await launch();
    const version = Number(/Chrome\/(\d+)/.exec(await old('navigator.userAgent'))[1]);
    if (version >= MINIMUM) {
      await until(`com o WebView ${version}, a tela Decks não apareceu`, opened);
      if (await notice()) throw new Error(`com o WebView ${version}, há um aviso: ${await notice()}`);
      await shot(`webview-${version}`);
      return `WebView ${version}, abriu`;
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
