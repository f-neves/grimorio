// Teste de fumaça do site no Chrome sem janela: cada endereço abre com o
// título certo, recarrega, e nada sai como erro no console.
//
//   node tools/ci/smoke.mjs <dist>
import { TIMEOUT, errorIn, sleep, withChrome } from './chrome.mjs';

// Endereço e o `h1` que ele mostra. Tela nova entra aqui. Endereço desconhecido
// tem dois casos: o de um trecho passa pela rota das telas em construção.
const PAGES = [
  ['/', 'Decks'],
  ['/deck/qualquer', 'Deck'],
  ['/colecao', 'Coleção'],
  ['/menus', 'Menus'],
  ['/identificar', 'Identificar carta'],
  // Saiu do menu com os preços: o endereço antigo é como outro qualquer que não existe.
  ['/portfolio', 'Página não encontrada'],
  // A tela da câmera é só do aplicativo.
  ['/camera', 'Página não encontrada'],
  ['/estatisticas', 'Estatísticas'],
  ['/watchlist', 'Watchlist'],
  ['/tradelist', 'Tradelist'],
  ['/sets', 'Completar sets'],
  ['/sem-edicao', 'Cartas sem edição'],
  ['/uso', 'Uso nos decks'],
  ['/importar', 'Importar lista'],
  ['/configuracoes', 'Configurações'],
  ['/sobre', 'Sobre'],
  ['/conta', 'Minha conta'],
  ['/desconhecido', 'Página não encontrada'],
  ['/nao/existe', 'Página não encontrada'],
];
// Telas com a barra de abas: a casca do Android procura nelas a aba Decks por este
// atributo, para o Voltar.
const WITH_TABS = ['/colecao', '/menus'];
// Abas ao mesmo tempo. Quase todo o tempo é a espera, e ela corre junto. 18 é o
// maior número medido no CI, que tem quatro núcleos.
const TABS = 18;
// Erro que chega logo depois de a tela aparecer ainda conta.
const SETTLE = 2_000;

/** Abre e recarrega um endereço. Devolve os erros. */
async function visit(browser, origin, page) {
  const errors = [];
  await check(browser, origin, page, errors).catch((error) => errors.push(error.message));
  return errors;
}

async function check(browser, origin, [path, title], errors) {
  const { targetId } = await browser.send('Target.createTarget', { url: 'about:blank' });
  const { sessionId } = await browser.send('Target.attachToTarget', { targetId, flatten: true });
  const send = (method, params) => browser.send(method, params, sessionId);
  browser.listen((message) => {
    const error = message.sessionId === sessionId ? errorIn(message) : null;
    if (error) errors.push(error);
  });
  await send('Page.enable');
  await send('Runtime.enable');
  await send('Log.enable');

  // A marca some com o documento: sem ela, a tela é de uma carga nova.
  const state = `(() => {
    const h1 = document.querySelector('h1');
    const visible = h1?.checkVisibility({ opacityProperty: true, visibilityProperty: true });
    // Só o deck aberto conta: "Carregando…" e o erro têm o mesmo título.
    const isOpen = !location.pathname.startsWith('/deck/') || document.querySelector('.deck-layout');
    return [
      window.smokeSeen ? 'documento antigo' : 'documento novo',
      location.pathname,
      h1 ? h1.textContent + (visible ? '' : ' (escondido)') : 'sem h1',
      isOpen ? 'aberta' : 'sem a tela do deck',
    ].join(' | ');
  })()`;
  const expected = ['documento novo', path, title, 'aberta'].join(' | ');
  const read = async () => (await send('Runtime.evaluate', { expression: state })).result.value;
  const shows = async (step) => {
    const deadline = Date.now() + TIMEOUT;
    let seen = null;
    while (Date.now() < deadline) {
      // No meio da navegação a consulta falha: ainda não chegou.
      seen = await read().catch((error) => {
        if (error.refused) return seen;
        throw new Error(`${step}: ${error.message}`);
      });
      if (seen === expected) {
        await sleep(SETTLE);
        // A tela ainda está lá e a página ainda responde.
        seen = await read().catch((error) => {
          throw new Error(`${step}: ${error.message}`);
        });
        if (seen === expected) return;
        break;
      }
      await sleep(50);
    }
    throw new Error(`${step}: esperava "${expected}", a página mostra "${seen}"`);
  };

  const { errorText } = await send('Page.navigate', { url: origin + path });
  if (errorText) throw new Error(errorText);
  await shows('ao abrir');
  if (WITH_TABS.includes(path)) {
    const expression = `document.querySelectorAll('.tabs a[data-home-tab][href="/"]').length`;
    const { value } = (await send('Runtime.evaluate', { expression })).result;
    if (value !== 1) throw new Error(`esperava uma aba com data-home-tab, há ${value}`);
  }
  await send('Runtime.evaluate', { expression: 'window.smokeSeen = true' });
  await send('Page.reload');
  await shows('ao recarregar');
  await browser.send('Target.closeTarget', { targetId });
}

await withChrome(process.argv[2] ?? 'dist', async (browser, origin) => {
  const results = [];
  const queue = [...PAGES.entries()];
  const work = async () => {
    for (let next = queue.shift(); next; next = queue.shift()) {
      results[next[0]] = await visit(browser, origin, next[1]);
    }
  };
  await Promise.all(Array.from({ length: TABS }, work));
  for (const [index, errors] of results.entries()) {
    console.log(`${errors.length ? 'FALHOU' : 'passou'} ${PAGES[index][0]}`);
    for (const error of errors) console.log(`  ${error}`);
    if (errors.length) process.exitCode = 1;
  }
});
