// O `localStorage` do WebView como lugar da sessão da conta: quanto demora a chegar ao disco, o
// que uma morte perde, e o que se lê no arquivo com acesso de administrador.
//
//   node tools/ci/app-session.mjs <novo.apk> <pasta de saída>
//
// O valor guardado é inventado. É medida, para o parecer da sessão: nada disto é do aplicativo.
import { sleep } from './chrome.mjs';
import * as device from './app-device.mjs';

const { PACKAGE, pid, prove, root, run, shell, start, stop, until } = device;
const [apk, out] = process.argv.slice(2);
const KEY = 'ensaio-sessao';
const put = (value) => run(`(localStorage.setItem('${KEY}', '${value}'), true)`);
const get = () => run(`localStorage.getItem('${KEY}')`);
const FOLDER = `/data/data/${PACKAGE}/app_webview`;

/** Quantas de `times` mortes, `wait` ms depois de gravar, guardaram o valor novo. */
async function kept(wait, times, kill) {
  let right = 0;
  for (let lap = 0; lap < times; lap += 1) {
    const value = `valor-${wait}-${lap}`;
    await put(value);
    await sleep(wait);
    const before = pid();
    await kill(before);
    await until('o aplicativo não morreu', () => pid() !== before, 20_000);
    await start();
    if ((await get()) === value) right += 1;
  }
  return `${wait} ms: ${right} de ${times}`;
}

await prove(out, {
  'instala do zero': async () => {
    const answer = device.install(apk);
    if (!/Success/.test(answer)) throw new Error(answer);
    await start();
  },
  'morto à força depois de gravar': async () => {
    const seen = [];
    for (const wait of [0, 500, 2_000, 6_000, 12_000]) seen.push(await kept(wait, 4, (id) => root(`kill -9 ${id}`)));
    return seen.join('; ');
  },
  'tirado dos recentes depois de gravar': async () => {
    const seen = [];
    for (const wait of [0, 2_000]) {
      seen.push(await kept(wait, 4, () => {
        const task = /MainActivity t(\d+)/.exec(shell('dumpsys activity activities | grep -m1 ResumedActivity'))?.[1];
        shell(`timeout 8 am stack remove ${task} || true`);
      }));
    }
    return seen.join('; ');
  },
  'em segundo plano por 3 s, e morto': async () =>
    kept(0, 4, async (id) => {
      shell('input keyevent HOME');
      await sleep(3_000);
      root(`kill -9 ${id}`);
    }),
  'o que se lê no arquivo, como administrador': async () => {
    await put('SEGREDO-DE-ENSAIO');
    await sleep(12_000);
    await stop();
    const files = root(`grep -rlE "SEGREDO-DE-ENSAIO|S.E.G.R.E.D.O" ${FOLDER} || true`);
    const others = shell(`run-as ${PACKAGE} ls 2>&1 || true`);
    return `em texto aberto em: ${files || 'nenhum arquivo'}. Depuração de aplicativo (run-as): ${others.slice(0, 120)}`;
  },
});
