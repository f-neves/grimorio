// O envio das imagens no Android, inteiro, pelas telas: o QR está na parede da cena do emulador, e o
// computador é de mentira, nesta máquina. As imagens são inventadas. Uso, com o emulador já ligado com
// a cena e o código do send-code.sh, que ficam em RUNNER_TEMP/envio:
//
//   node tools/ci/app-send.mjs <novo.apk> <pasta de saída>
//
// O código não se escreve em mensagem nenhuma, e a tela com a câmera aberta não se fotografa.
import { createHash, randomBytes } from 'node:crypto';
import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { createServer } from 'node:tls';
import { sleep } from './chrome.mjs';
import * as device from './app-device.mjs';

const { PACKAGE, adb, click, offline, press, prove, root, run, shell, shot, start, stop, until } = device;
const [apk, out] = process.argv.slice(2);
const secret = (name) => readFileSync(join(process.env.RUNNER_TEMP, 'envio', name));
const CODE = secret('codigo.txt').toString();
const COUNT = 40;
const FOLDER = `/data/data/${PACKAGE}/no_backup/leituras`;
const PARTED = 'O envio parou. Nenhuma imagem foi apagada.';
const NO_WIFI = 'Ligue o Wi-Fi na mesma rede do computador. As imagens não vão pelos dados móveis.';

// --- O computador ---

/** O que ele faz no próximo envio: lê tudo, ou para de ler depois do OK. O código só vale uma vez. */
let computer = { isArmed: false, isSlow: false };
/** O que ele ouviu no último envio. */
let heard = {};
const arm = (isSlow = false) => {
  computer = { isArmed: true, isSlow };
  heard = {};
};
createServer({ key: secret('chave.pem'), cert: secret('certificado.pem'), minVersion: 'TLSv1.3' }, (socket) => {
  const own = {};
  heard = own;
  let data = Buffer.alloc(0);
  const parts = [];
  socket.on('error', () => {});
  socket.on('data', (more) => {
    data = Buffer.concat([data, more]);
    if (!own.hasCode) {
      const end = data.indexOf(10);
      if (end < 0) return;
      own.hasCode = data.subarray(0, end).toString().split(' ')[1] === CODE;
      data = data.subarray(end + 1);
      if (!own.hasCode || !computer.isArmed) return void socket.end('NO other este código não vale\n');
      computer.isArmed = false;
      own.isTaken = true;
      socket.write('OK\n');
      if (computer.isSlow) return void socket.pause();
    }
    while (data.length >= 4) {
      const length = data.readUInt32BE(0);
      if (!length) {
        // No fim, o tamanho de tudo e a soma.
        if (data.length < 44) return;
        own.data = Buffer.concat(parts);
        const sum = createHash('sha256').update(own.data).digest();
        own.isWhole = Number(data.readBigUInt64BE(4)) === own.data.length && sum.equals(data.subarray(12, 44));
        return void socket.end(`OK ${sum.toString('hex')} ${COUNT}\n`);
      }
      if (data.length < 4 + length) return;
      parts.push(data.subarray(4, 4 + length));
      data = data.subarray(4 + length);
    }
  });
}).listen(53124, '0.0.0.0');

// --- O aparelho ---

const holds = () => shell('dumpsys media.camera').includes(`Client Package Name: ${PACKAGE}`);
/** A janela do aplicativo prende a tela acesa? As outras janelas e o resumo do fim também citam o nome dele. */
function isLit() {
  const ours = shell('dumpsys window windows').split(/(?=Window #)/).filter((one) => one.split('\n')[0].includes(`${PACKAGE}/`));
  if (!ours.length) throw new Error('não achei a janela do aplicativo');
  return ours.some((one) => /^\s*fl=.*KEEP_SCREEN_ON/m.test(one));
}
const isDark = (when) => device.unplugged(() => until(`${when}, a tela do aparelho continuou presa acesa`, () => !isLit(), 10_000));
const sumOfAll = () => root(`cd ${FOLDER} && cat * | sha256sum`).split(' ')[0];
const wifi = async (isOn) => {
  shell(`svc wifi ${isOn ? 'enable' : 'disable'}`);
  await until(`o Wi-Fi não ${isOn ? 'voltou' : 'desligou'}`, async () => (await run(`__TAURI_INTERNALS__.invoke('images_gate')`)) === (isOn ? 'Ready' : 'NoWifi'), 60_000);
};

// --- A tela ---

const title = () => run(`document.querySelector('.scan-title')?.textContent.trim() ?? ''`);
const titled = (wanted, time = 20_000) => until(`a tela não chegou a "${wanted}"`, async () => {
  const now = await title();
  if (now !== wanted) throw new Error(`diz "${now}"`);
  return true;
}, time);
const shows = (text) => until(`a tela não disse "${text}"`, () => run(`document.querySelector('.scan-page').innerText.includes(${JSON.stringify(text)})`), 20_000);
/** O toque que cai logo depois de o botão mudar não vale. */
async function tap(label) {
  await until(`não achei "${label}"`, () => run(`!!button(${JSON.stringify(label)})`), 20_000);
  await sleep(700);
  await press(label);
}
/** Da leva até a pergunta, ou até o motivo para não dar. */
const ask = () => tap('Enviar ao computador');
/** Aponta para a parede, e o envio começa sozinho. */
async function point(label) {
  await tap(label);
  await until('o computador não ouviu o código da parede', async () => {
    if (!heard.hasCode) throw new Error(`a tela diz "${await title()}"`);
    return true;
  }, 60_000);
}
/** O fim do envio: a frase, a câmera solta, a tela do aparelho livre, e as imagens como estavam. */
let kept;
async function ends(wanted, text) {
  await titled(wanted, 90_000);
  await shows(text);
  await until('a câmera ficou aberta', () => !holds());
  await isDark('no fim do envio');
  if (sumOfAll() !== kept) throw new Error('o envio mexeu nas imagens do aparelho');
}
async function goBack() {
  await tap('Voltar');
  await until('não voltou à leva', () => run(`!!button('Enviar ao computador')`), 20_000);
}

const images = new Map();
await prove(out, {
  'do toque em Enviar às imagens no computador, iguais': async () => {
    const said = device.install(apk);
    if (!/Success/.test(said)) throw new Error(said);
    shell(`pm grant ${PACKAGE} android.permission.CAMERA`);
    const local = mkdtempSync(join(tmpdir(), 'envio-'));
    for (let n = 1; n <= COUNT; n += 1) {
      const id = `1798761600000-${String(n).padStart(6, '0')}`;
      images.set(`${id}.jpg`, Buffer.concat([Buffer.from([0xff, 0xd8, 0xff]), randomBytes(450_000)]));
      images.set(`${id}.json`, Buffer.from(JSON.stringify({ why: 'Doubt', right: null, text: 'inventada' })));
    }
    for (const [name, data] of images) writeFileSync(join(local, name), data);
    shell('rm -rf /data/local/tmp/leituras');
    adb('push', local, '/data/local/tmp/leituras');
    await start();
    await stop();
    const owner = root(`stat -c %u:%g /data/data/${PACKAGE}`);
    root(`mkdir -p ${FOLDER} && cp /data/local/tmp/leituras/* ${FOLDER}/ && chown -R ${owner} /data/data/${PACKAGE}/no_backup && restorecon -RF /data/data/${PACKAGE}/no_backup`);
    kept = sumOfAll();
    await start();
    // Tudo o que a casca responde à página, para ver depois que o código não está lá.
    await run(`(() => { window.told = []; const all = __TAURI_INTERNALS__.callbacks; const set = all.set;
      all.set = (id, hear) => set.call(all, id, (raw) => { window.told.push(JSON.stringify(raw) ?? ''); return hear(raw); }); })()`);
    const link = (path) => `[...document.querySelectorAll('a[href="${path}"]')].find((one) => one.getClientRects().length)`;
    await click('a aba dos menus', link('/menus'));
    await click('Ler cartas', link('/camera'));
    await tap('Baixar');
    await titled('Pronto para ler', 180_000);
    await sleep(700);
    await click('a leva', `document.querySelector('.scan-strip')`);
    await shows(`Em dúvida: ${COUNT}.`);
    await isDark('antes do envio');
    await ask();
    await titled('Enviar ao computador?');
    await shows(`São ${COUNT} imagens, 18,0 MB.`);
    await shot('pergunta');
    arm();
    await point('Continuar');
    await ends('Pronto', `${COUNT} imagens chegaram ao computador. Elas continuam neste celular.`);
    await shot('chegaram');
    if (!heard.isWhole) throw new Error('a soma do que chegou não confere');
    // Sem compressão: cada arquivo está inteiro dentro do zip.
    for (const [name, data] of images) if (heard.data.indexOf(data) < 0 || heard.data.indexOf(name) < 0) throw new Error(`${name} não chegou igual`);
    return `${COUNT} imagens, ${heard.data.length} bytes`;
  },
  'o código serve uma vez só, dos dois lados': async () => {
    const sent = await run(`__TAURI_INTERNALS__.invoke('images_send', { heard: '__CHANNEL__:' + __TAURI_INTERNALS__.transformCallback(() => {}) })`);
    if (sent.Failed !== 'NoCode') throw new Error(`sem outro código, o envio respondeu ${JSON.stringify(sent)}`);
    await goBack();
    await ask();
    heard = {};
    await point('Continuar');
    await ends('O envio não terminou', 'O computador recusou o envio. Use o código novo que aparece nele.');
    if (!heard.hasCode || heard.isTaken) throw new Error('não foi o computador que recusou');
    await shot('recusado');
  },
  'parar no meio diz como acabou, e o aparelho só fica com a tela acesa no envio': async () => {
    arm(true);
    await point('Apontar de novo');
    await until('o computador não ouviu o envio', () => heard.isTaken);
    await device.unplugged(() => until('a tela do aparelho não ficou presa acesa', isLit, 10_000));
    await shot('enviando');
    await tap('Parar o envio');
    await ends('O envio não terminou', PARTED);
  },
  'sair do aplicativo para o envio, e a volta diz isso': async () => {
    arm(true);
    await point('Apontar de novo');
    await until('o computador não ouviu o envio', () => heard.isTaken);
    await sleep(1_500);
    shell('input keyevent KEYCODE_HOME');
    await sleep(2_000);
    shell(`am start -n ${PACKAGE}/.MainActivity`);
    await ends('O envio não terminou', PARTED);
  },
  'sem Wi-Fi, a tela diz antes do código e depois dele, e nada sai': offline(async () => {
    await goBack();
    await wifi(false);
    await ask();
    await titled('Ainda não dá para enviar');
    await shows(NO_WIFI);
    await wifi(true);
    await tap('Tentar de novo');
    await titled('Enviar ao computador?');
    arm();
    await wifi(false);
    await tap('Continuar');
    await titled('Ainda não dá para enviar', 60_000);
    await shows(`Nada foi enviado. ${NO_WIFI}`);
    if (heard.hasCode) throw new Error('o computador ouviu o envio');
    await shot('sem-wifi');
    await wifi(true);
  }),
  'depois de tudo, o envio ainda chega': async () => {
    await tap('Tentar de novo');
    await titled('Enviar ao computador?');
    arm();
    await point('Continuar');
    await ends('Pronto', `${COUNT} imagens chegaram ao computador.`);
    if (!heard.isWhole) throw new Error('a soma do que chegou não confere');
  },
  'o código não chega à página nem ao registro do Android': async () => {
    const told = [...(await run('window.told')), await run('document.documentElement.outerHTML')].join('\n');
    if (told.length < 1_000 || !told.includes('Found')) throw new Error('não ouvi o que a casca disse à página');
    const log = adb('logcat', '-d').toString();
    for (const [where, text] of Object.entries({ 'à página': told, 'ao registro': log })) if (text.includes(CODE) || text.includes('GRIMORIO:1:')) throw new Error(`o código chegou ${where}`);
  },
});
