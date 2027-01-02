// O aplicativo num emulador já ligado, pelo adb e pela depuração do WebView: o que os
// roteiros app-upgrade.mjs e app-deck.mjs têm em comum.
//
// Os toques são eventos na página, e não dedos na tela. O Voltar é o do Android.
import { execFileSync, spawn, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { copyFileSync, existsSync, mkdirSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { errorIn, sleep } from './chrome.mjs';

export const PACKAGE = 'com.neves.grimorio.dev';
export const DATABASE = `/data/data/${PACKAGE}/grimorio.db`;
const PORT = 9334;
const TIMEOUT = 60_000;
const ANSWER_TIMEOUT = 30_000;
const ADB = join(process.env.ANDROID_HOME, 'platform-tools/adb');

let out = '';
export const at = (name) => join(out, name);

export const adb = (...args) =>
  execFileSync(ADB, args, { maxBuffer: 1 << 28, timeout: 180_000, stdio: ['ignore', 'pipe', 'pipe'] });
export const shell = (command) => adb('shell', command).toString().trim();
export const root = (command) => shell(`su 0 sh -c '${command}'`);
export const pid = () => shell(`pidof ${PACKAGE} || true`);
/** Instala e devolve o que o adb disse, com ou sem erro. */
export function install(...args) {
  const { stdout, stderr } = spawnSync(ADB, ['install', ...args], { encoding: 'utf8', timeout: 180_000 });
  return `${stdout}${stderr}`.trim();
}

/**
 * Espera depois de sumir a tarefa do aplicativo, desinstalado ou tirado dos recentes. Um segundo
 * depois, o Android encerra o processo que estiver nascendo com o mesmo nome, mesmo o de outra
 * instalação, e o `am start -W` não volta mais.
 */
export const settle = () => sleep(2_000);
/** Tira o aplicativo, se estiver lá. */
export async function remove() {
  shell(`am force-stop ${PACKAGE}`);
  if (shell(`pm uninstall ${PACKAGE} || true`).includes('Success')) await settle();
}

/** Espera a condição dar algo. Durante a abertura, a página pode não responder. */
export async function until(what, check, timeout = TIMEOUT) {
  const deadline = Date.now() + timeout;
  let last = '';
  do {
    try {
      const value = await check();
      if (value) return value;
      last = '';
    } catch (error) {
      last = `: ${error.message}`;
    }
    await sleep(150);
  } while (Date.now() < deadline);
  throw new Error(`${what}, em ${timeout / 1000} s${last}`);
}

export const consoleErrors = [];
/** Endereços pedidos pela página desde a última vez em que a lista foi esvaziada. */
export const requests = [];
/** Os cabeçalhos com que cada pedido saiu de fato, com os que o WebView acrescenta. */
export const sentHeaders = new Map();
const urls = new Map();
/** Quem ouve os eventos da depuração do WebView. */
export const listeners = new Set();
const pids = new Set();
let page = null;

// Disponível em todo `run`.
const HELPERS = `
  const top = () => [...document.querySelectorAll('dialog[open]')].pop() ?? document;
  const button = (label) => [...top().querySelectorAll('button, a')].find((b) => b.getClientRects().length && [b.ariaLabel, b.innerText].some((text) => text?.trim().toLowerCase() === label.toLowerCase()));
  const row = (name, at = 0) => [...document.querySelectorAll('.card-row')].filter((r) => r.querySelector('.card-name').textContent === name)[at];
  const picked = () => document.querySelector('.pick-bar [role=status]')?.innerText ?? '';
  const scroller = () => { const e = document.scrollingElement; return e.scrollHeight > e.clientHeight + 4 ? e : [...document.querySelectorAll('*')].filter((x) => x.scrollHeight > x.clientHeight + 40 && /auto|scroll/.test(getComputedStyle(x).overflowY)).sort((a, b) => b.scrollHeight - a.scrollHeight)[0] ?? e; };
`;

async function connect() {
  adb('forward', `tcp:${PORT}`, `localabstract:webview_devtools_remote_${pid()}`);
  const answer = await fetch(`http://127.0.0.1:${PORT}/json`, { signal: AbortSignal.timeout(ANSWER_TIMEOUT) });
  const target = (await answer.json()).find(({ type }) => type === 'page');
  if (!target) return null;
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
    if (message.method === 'Network.requestWillBeSent') {
      requests.push(message.params.request.url);
      urls.set(message.params.requestId, message.params.request.url);
    }
    if (message.method === 'Network.requestWillBeSentExtraInfo') sentHeaders.set(message.params.requestId, message.params.headers);
    for (const listener of listeners) listener(message);
    pending.get(message.id)?.(message);
    pending.delete(message.id);
  };
  let id = 0;
  const send = (method, params = {}) =>
    new Promise((ok, no) => {
      id += 1;
      const mine = id;
      const timer = setTimeout(() => {
        pending.delete(mine);
        no(new Error(`a página não respondeu a ${method}`));
      }, ANSWER_TIMEOUT);
      pending.set(mine, (message) => {
        clearTimeout(timer);
        if (message.error) no(new Error(message.error.message));
        else ok(message.result);
      });
      socket.send(JSON.stringify({ id: mine, method, params }));
    });
  for (const domain of ['Runtime', 'Log', 'Network', 'Page']) await send(`${domain}.enable`);
  return { send, close: () => socket.close() };
}

/** Os cabeçalhos do último pedido a um endereço que começa assim. */
export const headersTo = (start) => sentHeaders.get([...urls].findLast(([id, url]) => url.startsWith(start) && sentHeaders.has(id))?.[0]);

/** Calcula na página, com os `HELPERS`. */
export async function run(expression) {
  const { result, exceptionDetails } = await page.send('Runtime.evaluate', {
    expression: `(async () => { ${HELPERS} return (${expression}); })()`,
    awaitPromise: true,
    returnByValue: true,
  });
  if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
  return result.value;
}
export const send = (...args) => page.send(...args);

/** Abre o aplicativo onde ele estiver, sem esperar a tela. */
export async function launch() {
  page?.close();
  shell(`am start -W -n ${PACKAGE}/.MainActivity`);
  pids.add(await until('o processo não apareceu', pid));
  page = await until('a página não apareceu', connect);
}
/** Uma parte sem a depuração: com ela ligada, o próprio WebView prende a tela do aparelho acesa. */
export async function unplugged(work) {
  page.close();
  await sleep(1_500);
  try {
    return await work();
  } finally {
    page = await until('a página não voltou', connect);
  }
}
export const isReady = () => run(`!!document.querySelector('h1') && !/Carregando/.test(document.body.innerText)`);
export async function start() {
  await launch();
  await until('a tela Decks não apareceu, ou não leu o banco', async () => (await isReady()) && (await path()) === '/');
}
export async function stop() {
  shell(`am force-stop ${PACKAGE}`);
  await until('o aplicativo não fechou', () => !pid());
}
export const path = () => run('location.pathname');
export const dialogs = () => run(`document.querySelectorAll('dialog[open]').length`);
export const back = () => shell('input keyevent BACK');

/** Toca no que `find` acha. */
export async function click(what, find) {
  await until(`não achei ${what}`, () => run(`!!(${find})`), 15_000);
  await run(`(${find}).click()`);
}
export const press = (label) => click(`"${label}"`, `button(${JSON.stringify(label)})`);
/** Escreve no campo da janela aberta e aperta o botão dela. */
export async function fill(value, label) {
  await until('a janela não abriu com o campo', () => run(`!!document.querySelector('dialog[open] input')`), 15_000);
  await run(`(() => { const field = document.querySelector('dialog[open] input'); field.value = ${JSON.stringify(value)}; field.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  await until(`"${label}" não aceitou o texto`, () => run(`button(${JSON.stringify(label)})?.disabled === false`), 15_000);
  await press(label);
}

/** Um pedido de decks pela ligação da página com o banco. */
export async function ask(call) {
  const text = JSON.stringify(JSON.stringify({ Decks: call }));
  const answer = JSON.parse(await run(`await __TAURI_INTERNALS__.invoke('store_call', { call: ${text} })`));
  if (!('Ok' in answer)) throw new Error(`o banco recusou: ${JSON.stringify(answer)}`);
  return answer.Ok;
}

/**
 * Espera a página ficar meio segundo sem pedido à casca. Antes de trocar de página à força: a
 * resposta que chega no meio da troca cai na nova antes de o Tauri estar nela, e sai no console
 * o erro do `runCallback`.
 */
export async function answered() {
  let since = 0;
  await until('a página ficou com pedido sem resposta', async () => {
    if (await run('__TAURI_INTERNALS__.callbacks.size')) since = 0;
    else since ||= Date.now();
    return since && Date.now() - since >= 500;
  });
}

const CUTTER = `n=0; while [ $n -lt 3000000 ]; do n=$((n+1)); if [ -s ${DATABASE}-journal ]; then b=x; read -r -N 1 b < ${DATABASE}-journal 2>/dev/null; if [ -n "$b" ] && [ "$b" != x ]; then i=0; while [ $i -lt $2 ]; do i=$((i+1)); done; kill -9 $1; exit; fi; fi; done`;
/** Encerra o aplicativo um instante depois de o diário do banco passar a valer. A espera são voltas de um laço. */
export function cutDuringWrite(wait) {
  const cutter = spawn(ADB, ['shell', `su 0 sh -s ${pid()} ${wait}`], { stdio: ['pipe', 'ignore', 'ignore'] });
  cutter.stdin.end(CUTTER);
  return cutter;
}
/** O que o WebView escreve no console de cada pedido que a falta de rede derrubou. */
export const OFFLINE = /ERR_INTERNET_DISCONNECTED|ERR_NAME_NOT_RESOLVED|ERR_NETWORK_CHANGED|ERR_ADDRESS_UNREACHABLE/;
/** O `navigator.onLine` do WebView não acompanha o modo avião: quem responde é o Android. */
export const airplane = async (isOn) => {
  root(`cmd connectivity airplane-mode ${isOn ? 'enable' : 'disable'}`);
  await until(`o modo avião não ${isOn ? 'ligou' : 'desligou'} (não é defeito do aplicativo)`, () => {
    const network = /Active default network: (\S+)/.exec(shell('dumpsys connectivity'))?.[1];
    if (!network) throw new Error('o Android não disse qual é a rede');
    return (network === 'none') === isOn;
  }, 60_000);
};
/** Faz a parte que mexe na rede, e a devolve no fim. Se ela não voltar, o erro da parte continua à vista. */
export async function thenOnline(work) {
  let failure;
  try {
    await work();
  } catch (error) {
    failure = error;
  }
  try {
    await airplane(false);
  } catch (error) {
    if (!failure) throw error;
    failure.message += `\ne a rede não voltou: ${error.message}`;
  }
  if (failure) throw failure;
}

const PULLS = 3;
/**
 * Um arquivo do aparelho, conferido com o de lá pelo tamanho e pela soma: o `exec-out` pode entregar
 * só o começo, e sem erro. Repete só a cópia. Se o arquivo mudar lá enquanto isso, falha: esperar que
 * ele fique pronto esconderia um defeito. `su` vazio lê como o usuário do adb.
 */
export function pull(path, { su = 'su 0 ', call = adb } = {}) {
  const quoted = `'${path.replaceAll("'", `'\\''`)}'`;
  const measure = () => {
    const said = call('shell', `${su}stat -c %s ${quoted} && ${su}sha256sum ${quoted}`).toString();
    const [, size, sum] = /^(\d+)\s+([0-9a-f]{64})\s/.exec(said) ?? [];
    if (!sum) throw new Error(`o aparelho não disse o tamanho e a soma de ${path}: ${said.trim()}`);
    return { size: Number(size), sum };
  };
  const there = measure();
  const came = [];
  while (came.length < PULLS) {
    const data = call('exec-out', `${su}cat ${quoted}`);
    if (data.length === there.size && createHash('sha256').update(data).digest('hex') === there.sum) return data;
    came.push(data.length);
    console.log(`  cópia ${came.length} de ${path} veio errada: ${data.length} bytes, de ${there.size}`);
    const now = measure();
    if (now.sum !== there.sum) throw new Error(`${path} mudou no aparelho durante a cópia: tinha ${there.size} bytes, e tem ${now.size}`);
  }
  throw new Error(`a cópia pelo adb não chegou inteira, e nada se sabe do arquivo (não é defeito do aplicativo): ${path} tem ${there.size} bytes no aparelho, e chegaram ${came.join(', ')}`);
}

/** Cópia do banco, com o aplicativo parado. O diário vai junto: sem ele, a cópia pode estar pela metade. */
export function copyDatabase(name, call = adb) {
  const file = at(`${name}.db`);
  const trial = `${file}-conferir`;
  for (const end of ['', '-journal']) {
    // O diário de outra cópia com este nome estragaria esta.
    rmSync(file + end, { force: true });
    if (end && !call('shell', `su 0 ls ${DATABASE}${end} 2>/dev/null || true`).toString().trim()) continue;
    writeFileSync(file + end, pull(DATABASE + end, { call }));
  }
  // Abrir o banco com o diário muda o arquivo, e há roteiro que precisa dele como veio.
  try {
    for (const end of ['', '-journal']) if (existsSync(file + end)) copyFileSync(file + end, trial + end);
    const found = damage(trial);
    if (found) throw new Error(`o banco do aparelho está estragado, e a cópia chegou inteira: ${found}`);
  } finally {
    for (const end of ['', '-journal']) rmSync(trial + end, { force: true });
  }
  return new DatabaseSync(file);
}
/** O que o SQLite acha de errado no arquivo, ou nada. */
function damage(file) {
  const db = new DatabaseSync(file);
  try {
    const { integrity_check: found } = db.prepare('PRAGMA integrity_check').get();
    return found === 'ok' ? '' : found;
  } catch (error) {
    return error.message;
  } finally {
    db.close();
  }
}
/** O arquivo está inteiro. */
export function isWhole(db) {
  const { integrity_check: found } = db.prepare('PRAGMA integrity_check').get();
  const broken = db.prepare('PRAGMA foreign_key_check').all().length;
  if (found !== 'ok' || broken) throw new Error(`banco estragado: ${found}, ${broken} ligações quebradas`);
}

/** Queda, pânico e travamento do aplicativo no registro do Android. */
function crashes() {
  const log = adb('logcat', '-d', '-v', 'threadtime', '-b', 'events,main,system,crash').toString();
  writeFileSync(at('logcat.txt'), log);
  if (!log.includes(PACKAGE)) throw new Error('o registro do Android veio sem o aplicativo');
  return log.split('\n').filter((line) => {
    if (line.includes(`ANR in ${PACKAGE}`) || line.includes(`Process: ${PACKAGE}`)) return true;
    return pids.has(line.trim().split(/\s+/)[2]) && /panicked at|Fatal signal|FATAL EXCEPTION/.test(line);
  });
}

let shots = 0;
export async function shot(name) {
  shots += 1;
  // A tela do emulador chega bem depois da página.
  await sleep(1500);
  writeFileSync(at(`${String(shots).padStart(2, '0')}-${name}.png`), adb('exec-out', 'screencap', '-p'));
}

/** O passo não falhou, mas a situação que ele provaria não aconteceu. */
export class Unproven extends Error {}

/** Um passo sem rede: o que ela faz faltar no console não reprova. */
export const offline = (work) => async () => {
  const from = consoleErrors.length;
  try {
    return await work();
  } finally {
    consoleErrors.push(...consoleErrors.splice(from).filter((error) => !OFFLINE.test(error)));
  }
};

/** O que falhou é dito no fim, e os outros passos rodam. A tela da falha também é tirada sem rede. */
const failures = [];
export const apart = (steps) => ({
  ...Object.fromEntries(Object.entries(steps).map(([name, step]) => [name, offline(async () => {
    try {
      return await step();
    } catch (error) {
      if (error instanceof Unproven) throw error;
      await shot('falha');
      failures.push(name);
      shell('settings put system user_rotation 0');
      return `!!! FALHOU: ${error.message}`;
    }
  })])),
  'nenhum passo falhou': () => {
    if (failures.length) throw new Error(failures.join('; '));
  },
});

/**
 * Roda os passos em ordem, a partir do aparelho sem o aplicativo, e para no primeiro que falha.
 * Erro no console, pânico, queda e travamento reprovam o passo em que aparecem. O texto que o
 * passo devolve vai junto. O que lança `Unproven` sai como "não provado", e os outros seguem.
 */
export async function prove(folder, steps) {
  out = folder;
  mkdirSync(out, { recursive: true });
  // Os roteiros desinstalam o aplicativo: num celular, apagariam os dados.
  const devices = adb('devices').toString().trim().split('\n').slice(1);
  if (devices.length !== 1 || !/^emulator-\d+\s+device/.test(devices[0])) {
    console.log(`::error::precisa de um emulador ligado e de mais nada: ${devices.join(' ') || 'nenhum'}`);
    process.exit(2);
  }
  await remove();
  // Senão o teclado do emulador põe em cima dele uma faixa que pede os contatos, e o toque que cai nela abre
  // uma pergunta do Android por cima do aplicativo.
  shell('pm grant com.android.inputmethod.latin android.permission.READ_CONTACTS || true');
  // O Android 8 às vezes não apaga na primeira, com quem escreve no registro ainda ocupado.
  await until('o registro do Android não se apagou', () => adb('logcat', '-b', 'events,main,system,crash', '-c'), 20_000);
  for (const [name, step] of Object.entries(steps)) {
    const begin = Date.now();
    try {
      let unproven = null;
      const note = await (async () => step())().catch((error) => {
        if (!(error instanceof Unproven)) throw error;
        unproven = error;
      });
      const found = [...consoleErrors.map((error) => `console: ${error}`), ...crashes()];
      if (found.length) throw new Error(`erro no aplicativo:\n  ${found.join('\n  ')}`);
      if (unproven) console.log(`::warning::NÃO PROVADO ${name}: ${unproven.message}`);
      else console.log(`passou ${name} (${((Date.now() - begin) / 1000).toFixed(1)} s)${note ? `: ${note}` : ''}`);
    } catch (error) {
      const detail = [error.message, error.stderr?.toString().trim()].filter(Boolean).join('\n  ');
      console.log(`::error::FALHOU ${name}: ${detail.replaceAll('\n', '%0A')}`);
      process.exitCode = 1;
      // O que ajuda a entender. O emulador pode nem responder.
      try {
        await shot('falha');
        crashes();
        console.log(`  na frente: ${shell('dumpsys activity activities | grep -m1 ResumedActivity')}`);
        console.log(`  em ${await path()}, a página mostra: ${await run('document.body.innerText')}`);
      } catch {}
      break;
    }
  }
  page?.close();
  process.exit();
}
