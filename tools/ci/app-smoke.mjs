// Fumaça do aplicativo num emulador já ligado, pelo adb e pela depuração do WebView:
// instalar por cima, criar e renomear deck, fechar, ser encerrado pelo Android e reabrir.
//
//   node tools/ci/app-smoke.mjs <novo.apk> <antigo.apk> <pasta de saída> [voltas] [--cartas]
//
// `voltas` é quantas vezes o Android encerra o aplicativo com um deck aberto; sem ela, uma.
// `--cartas` confere também a tela do deck com carta e a imagem do Scryfall.
//
// Os toques são eventos na página, e não dedos na tela. Não cobre teclado, TalkBack, área
// segura, tempos de aparelho de verdade nem a chave com que o APK é assinado.
import { execFileSync } from 'node:child_process';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { errorIn, sleep } from './chrome.mjs';

const PACKAGE = 'com.neves.grimorio.dev';
const PORT = 9333;
// Logo depois de ligar, o emulador já levou 6 s só para abrir o aplicativo.
const TIMEOUT = 60_000;
// Resposta do adb e da página.
const ANSWER_TIMEOUT = 30_000;

const [newApk, oldApk, out, laps = '1', option] = process.argv.slice(2);
mkdirSync(out, { recursive: true });

const adb = (...args) =>
  execFileSync(join(process.env.ANDROID_HOME, 'platform-tools/adb'), args, {
    maxBuffer: 1 << 28,
    timeout: 180_000,
    stdio: ['ignore', 'pipe', 'pipe'],
  });
const shell = (command) => adb('shell', command).toString().trim();
// Sem o processo, o pidof sai com erro.
const pid = () => shell(`pidof ${PACKAGE} || true`);

const consoleErrors = [];
const pids = new Set();
let page = null;

/** Espera a condição dar algo. Durante a abertura, a página pode não responder. */
async function until(what, check, timeout = TIMEOUT) {
  const deadline = Date.now() + timeout;
  let last = '';
  while (Date.now() < deadline) {
    try {
      const value = await check();
      if (value) return value;
      last = '';
    } catch (error) {
      last = `: ${error.message}`;
    }
    await sleep(200);
  }
  throw new Error(`${what}, em ${timeout / 1000} s${last}`);
}

let webView = '';

/** Liga na página do aplicativo. */
async function connect() {
  adb('forward', `tcp:${PORT}`, `localabstract:webview_devtools_remote_${pid()}`);
  const ask = async (path) => {
    const answer = await fetch(`http://127.0.0.1:${PORT}${path}`, { signal: AbortSignal.timeout(ANSWER_TIMEOUT) });
    return answer.json();
  };
  const target = (await ask('/json')).find(({ type }) => type === 'page');
  if (!target) return null;
  if (!webView) {
    webView = (await ask('/json/version')).Browser;
    console.log(`WebView: ${webView}`);
  }
  const socket = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((ok, no) => {
    socket.onopen = ok;
    socket.onerror = () => no(new Error('o WebView recusou a depuração'));
  });
  const pending = new Map();
  socket.onmessage = ({ data }) => {
    const message = JSON.parse(data);
    const error = errorIn(message);
    if (error) consoleErrors.push(error);
    pending.get(message.id)?.(message);
    pending.delete(message.id);
  };
  let id = 0;
  const send = (method, params = {}) =>
    new Promise((ok, no) => {
      id += 1;
      const timer = setTimeout(() => no(new Error(`a página não respondeu a ${method}`)), ANSWER_TIMEOUT);
      pending.set(id, (message) => {
        clearTimeout(timer);
        if (message.error) no(new Error(message.error.message));
        else ok(message.result);
      });
      socket.send(JSON.stringify({ id, method, params }));
    });
  // Os dois contam também o que veio antes.
  await send('Runtime.enable');
  await send('Log.enable');
  const run = async (expression) => {
    const params = { expression, awaitPromise: true, returnByValue: true };
    const { result, exceptionDetails } = await send('Runtime.evaluate', params);
    if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
    return result.value;
  };
  return { run, close: () => socket.close() };
}

async function launch() {
  page?.close();
  shell(`am start -W -n ${PACKAGE}/.MainActivity`);
  pids.add(await until('o processo não apareceu', pid));
  page = await until('a página não apareceu', connect);
}

async function start() {
  await launch();
  await until('a tela Decks não apareceu, ou não leu o banco', () =>
    page.run(`[...document.querySelectorAll('h1')].some((title) => title.textContent === 'Decks') && !!document.querySelector('[aria-label="Novo deck"]')`),
  );
}

async function stop() {
  shell(`am force-stop ${PACKAGE}`);
  await until('o aplicativo não fechou', () => !pid());
}

// Só o que a pessoa vê, para valer também na montagem antiga.
const names = () =>
  page.run(`[...document.querySelectorAll('.deck-menu')].map((menu) => menu.ariaLabel.replace('Menu de ', '')).sort().join(', ')`);

async function shows(expected) {
  let seen;
  await until(`esperava os decks "${expected}"`, async () => {
    seen = await names();
    return seen === expected;
  }).catch((error) => {
    throw new Error(`${error.message}, há "${seen}"`);
  });
}

async function press(what, find) {
  await until(`não achei ${what}`, () => page.run(`!!(${find})`));
  await page.run(`(${find}).click()`);
}

const inDialog = (text) =>
  `[...document.querySelectorAll('dialog[open] button')].find((button) => button.innerText.trim().toLowerCase() === '${text}')`;

async function answerDialog(name, button) {
  await until('sem o campo do nome', () => page.run(`!!document.querySelector('dialog[open] input')`));
  await page.run(`{
    const input = document.querySelector('dialog[open] input');
    input.value = '${name}';
    input.dispatchEvent(new Event('input', { bubbles: true }));
  }`);
  await until('o nome não foi aceito', () => page.run(`${inDialog(button)}?.disabled === false`));
  await press(`o botão ${button}`, inDialog(button));
}

async function create(name) {
  await press('o botão de deck novo', `document.querySelector('[aria-label="Novo deck"]')`);
  await answerDialog(name, 'criar');
  // Criado o deck, a tela só vai para ele depois de gravar.
  await until('o deck não foi gravado', () => page.run(`location.pathname.startsWith('/deck/')`));
}

let shots = 0;
async function shot(name) {
  shots += 1;
  // A tela do emulador chega bem depois da página.
  await sleep(1500);
  writeFileSync(join(out, `${String(shots).padStart(2, '0')}-${name}.png`), adb('exec-out', 'screencap', '-p'));
}

/** Queda, pânico e travamento do aplicativo no registro do Android. */
function crashes() {
  const log = adb('logcat', '-d', '-v', 'threadtime', '-b', 'events,main,system,crash').toString();
  writeFileSync(join(out, 'logcat.txt'), log);
  return log.split('\n').filter((line) => {
    if (line.includes(`ANR in ${PACKAGE}`) || line.includes(`Process: ${PACKAGE}`)) return true;
    // Dia, hora, processo.
    return pids.has(line.trim().split(/\s+/)[2]) && /panicked at|Fatal signal|FATAL EXCEPTION/.test(line);
  });
}

function noErrors() {
  const found = [...consoleErrors.map((error) => `console: ${error}`), ...crashes()];
  if (found.length) throw new Error(`erro no aplicativo:\n  ${found.join('\n  ')}`);
}

const OPT = {
  id: 'bbc99a51-1501-4525-a3cc-f48249b64bed',
  oracle_id: '713332c1-5bd8-400f-bfff-c1ca0697a043',
  set_code: 'tdc',
  collector_number: '158',
  lang: 'en',
  name: 'Opt',
  printed_name: null,
  type_line: 'Instant',
  oracle_text: 'Scry 1.\nDraw a card.',
  mana_cost: '{U}',
  mana_value: 1,
  colors: ['Blue'],
  color_identity: ['Blue'],
  layout: 'normal',
  has_back: false,
};

/** Põe a carta pela ligação da página com o banco: ainda não há tela que faça isso. */
async function addCard(deck) {
  const card = { name: 'Opt', zone: 'Main', quantity: 2, finish: 'Nonfoil', proxy: false, printing: { Asked: OPT } };
  const call = JSON.stringify({ Decks: { add_card: { deck, card } } });
  const answer = await page.run(`__TAURI_INTERNALS__.invoke('store_call', { call: ${JSON.stringify(call)} })`);
  if (!JSON.parse(answer).Ok) throw new Error(`o banco recusou a carta: ${answer}`);
}

async function killedAndBack() {
  await press('o deck', `document.querySelector('.deck-link[href]')`);
  await until('o deck não abriu', () => page.run(`location.pathname.startsWith('/deck/')`));
  const deck = await page.run('location.pathname');
  const before = pid();
  shell('input keyevent HOME');
  // O `am kill` só encerra quem o Android já considera dispensável.
  const left = Date.now();
  const how = await until(
    'o Android não pôs o aplicativo entre os dispensáveis (não é defeito dele)',
    () => {
      if (!pid()) return 'encerrado antes do pedido';
      const score = Number(shell(`su 0 cat /proc/${before}/oom_score_adj`));
      return score > 500 && `dispensável (${score})`;
    },
    20_000,
  );
  const waited = Date.now() - left;
  shell(`am kill ${PACKAGE}`);
  await until('o Android não encerrou o aplicativo (não é defeito dele)', () => !pid(), 15_000);

  const begin = Date.now();
  await launch();
  const seen = [];
  // Quanto tempo ele já está no deck. Dois segundos bastam para ver se sai de lá.
  let since = 0;
  while (Date.now() - begin < TIMEOUT && !(since && Date.now() - since > 2000)) {
    const [path, list] = await page.run(`[location.pathname, !!document.querySelector('.deck-link')]`);
    const now = path + (list ? ' com a lista' : '');
    if (seen.at(-1)?.now !== now) seen.push({ now, at: Date.now() - begin });
    since = now === deck ? since || Date.now() : 0;
    await sleep(100);
  }
  const trail = seen.map(({ now, at }) => `${now} em ${at} ms`).join(', ');
  const after = pid();
  if (after === before) throw new Error(`o processo é o mesmo, ${before}`);
  if (!since || seen.some(({ now }) => now === '/ com a lista')) throw new Error(`não reabriu direto em ${deck}: ${trail}`);
  shell('input keyevent BACK');
  await until('o Voltar não levou a Decks', () => page.run(`location.pathname === '/'`));
  await shows('Segundo');
  return `${how} em ${waited} ms, processo ${before} por ${after}, ${trail}`;
}

const STEPS = {
  'montagem antiga: instala, abre e cria um deck': async () => {
    adb('install', oldApk);
    await start();
    await create('Antigo');
    await shot('antiga');
    await stop();
    // Erro da montagem antiga não é desta.
    consoleErrors.length = 0;
    adb('logcat', '-b', 'events,main,system,crash', '-c');
  },
  'instala por cima: o deck continua': async () => {
    adb('install', '-r', newApk);
    await start();
    await shows('Antigo');
    await shot('por-cima');
    noErrors();
  },
  'instala do zero: abre em Decks, sem deck nenhum': async () => {
    await stop();
    adb('uninstall', PACKAGE);
    adb('install', newApk);
    await start();
    await until('a tela não disse que não há decks', () => page.run(`/nenhum deck/i.test(document.body.innerText)`));
    await shot('do-zero');
    noErrors();
  },
  'cria um deck e muda o nome': async () => {
    await create('Primeiro');
    await shot('deck-criado');
    await page.run('history.back()');
    await shows('Primeiro');
    await press('o menu do deck', `document.querySelector('[aria-label="Menu de Primeiro"]')`);
    await press('Renomear', inDialog('renomear'));
    await answerDialog('Segundo', 'salvar');
    await shows('Segundo');
    // O nome aparece antes de gravar; só depois o deck deixa de estar ocupado.
    await until('o nome não foi gravado', () => page.run(`!document.querySelector('[aria-busy=true]')`));
    await shot('renomeado');
  },
  'fechado à força, reabre com o deck': async () => {
    await stop();
    await start();
    await shows('Segundo');
    await shot('reaberto');
    noErrors();
  },
  'encerrado pelo Android em segundo plano, reabre no deck em que estava': async () => {
    for (let lap = 1; lap <= Number(laps); lap += 1) {
      try {
        console.log(`  volta ${lap}: ${await killedAndBack()}`);
      } catch (error) {
        throw new Error(`volta ${lap}: ${error.message}`);
      }
    }
    await shot('encerrado-e-reaberto');
    noErrors();
  },
};

if (option === '--cartas') {
  STEPS['a tela do deck mostra a carta e a imagem dela'] = async () => {
    const link = `document.querySelector('.deck-link')`;
    const deck = await page.run(`${link}.getAttribute('href').replace('/deck/', '')`);
    await addCard(deck);
    await stop();
    await start();
    await shows('Segundo');
    await press('o deck', link);
    await until('a carta não apareceu', () => page.run(`document.querySelector('.card-row')?.innerText.includes('Opt')`));
    await until('a imagem da carta não carregou', () =>
      page.run(`(() => {
        const image = document.querySelector('.card-row img');
        return image?.src.startsWith('https://cards.scryfall.io/') && image.complete && image.naturalWidth > 0;
      })()`),
    );
    await shot('deck-com-carta');
    noErrors();
  };
}

for (const [name, step] of Object.entries(STEPS)) {
  const begin = Date.now();
  try {
    await step();
    console.log(`passou ${name} (${((Date.now() - begin) / 1000).toFixed(1)} s)`);
  } catch (error) {
    const detail = [error.message, error.stderr?.toString().trim()].filter(Boolean).join('\n  ');
    console.log(`::error::FALHOU ${name}: ${detail.replaceAll('\n', '%0A')}`);
    process.exitCode = 1;
    // O que ajuda a entender. O emulador pode nem responder.
    try {
      await shot('falha');
      writeFileSync(join(out, 'processos.txt'), adb('shell', `dumpsys activity processes ${PACKAGE}`));
      for (const line of [...consoleErrors, ...crashes()]) console.log(`  ${line}`);
      console.log(`  a página mostra: ${await page?.run('document.body.innerText')}`);
    } catch {}
    // Os seguintes partem do que este deixaria.
    break;
  }
}
page?.close();
process.exit();
