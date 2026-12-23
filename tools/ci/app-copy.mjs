// O que o Android leva do aplicativo na cópia para um celular novo, e na nuvem: nada.
//
//   node tools/ci/app-copy.mjs <novo.apk> <antigo.apk> <pasta de saída>
//
// Usa o transporte de ensaio que vem no Android, no lugar do do Google. Com o
// allowBackup desligado, esse transporte recusa tudo, com regra ou sem ela. Por isso os dois APKs
// são montados com ele LIGADO: o antigo sem a regra, que é o controle, e o novo com ela.
import { sleep } from './chrome.mjs';
import * as device from './app-device.mjs';

const { DATABASE, PACKAGE, fill, path, press, prove, root, run, shell, start, stop, until } = device;
const [apk, before, out] = process.argv.slice(2);
if (!out) {
  console.log('::error::uso: app-copy.mjs <novo.apk> <antigo.apk> <pasta de saída>');
  process.exit(2);
}
const TRANSPORT = 'com.android.localtransport/.LocalTransport';
const STORE = '/data/data/com.android.localtransport';
const FOUND = `find ${STORE} -type f -name "${PACKAGE}*"`;

/** O aplicativo com um deck e com algo na pasta do WebView, e parado. */
async function prepare(file) {
  await stop().catch(() => {});
  shell(`pm uninstall ${PACKAGE} || true`);
  const answer = device.install(file);
  if (!/Success/.test(answer)) throw new Error(answer);
  await start();
  await press('Novo deck');
  await fill('Fica aqui', 'Criar');
  await until('o deck não foi gravado', async () => (await path()).startsWith('/deck/'));
  await run(`(localStorage.setItem('ensaio', 'sessao-inventada'), true)`);
  await sleep(4_000);
  // Sem o force-stop: o Android não copia aplicativo parado à força.
  shell('input keyevent HOME');
  await sleep(2_000);
  if (!root(`ls ${DATABASE}`)) throw new Error('não há banco para copiar');
}
/** Pede a cópia ao Android e diz quais arquivos foram. */
async function copy(isTransfer) {
  shell('bmgr enable true');
  shell(`settings put secure backup_local_transport_parameters is_device_transfer=${isTransfer}`);
  const transport = shell(`bmgr transport ${TRANSPORT}`);
  shell(`bmgr init ${TRANSPORT}`);
  root(`${FOUND} -delete`);
  const said = shell(`bmgr backupnow ${PACKAGE}`);
  await sleep(1_000);
  const files = root(FOUND).split('\n').filter(Boolean);
  const names = files.flatMap((file) => root(`tar -tf ${file} 2>/dev/null || true`).split('\n')).filter(Boolean);
  const result = /with result: (.*)/.exec(said)?.[1] ?? said.replaceAll('\n', ' ');
  console.log(`  ${transport}; resultado: ${result}; arquivos: ${names.map((name) => name.replace(`apps/${PACKAGE}/`, '')).join(', ').slice(0, 1_500) || 'nenhum'}`);
  if (/not allowed/.test(result)) throw new Error('o Android nem tentou copiar: o APK tem de ter o allowBackup ligado');
  return names.filter((name) => !name.endsWith('_manifest'));
}

await prove(out, {
  'controle: antes da regra, a cópia direta leva os dados': async () => {
    await prepare(before);
    const names = await copy(true);
    if (!names.some((name) => name.includes('grimorio.db')) || !names.some((name) => name.includes('app_webview'))) throw new Error('nada saiu do APK antigo: este ensaio não prova a regra');
    return `${names.length} arquivos`;
  },
  'com a regra, não sai nada na cópia direta': async () => {
    await prepare(apk);
    const names = await copy(true);
    if (names.length) throw new Error(`saíram: ${names.join(', ')}`);
  },
  'com a regra, não sai nada para a nuvem': async () => {
    const names = await copy(false);
    if (names.length) throw new Error(`saíram: ${names.join(', ')}`);
  },
});
