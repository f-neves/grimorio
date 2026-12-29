// A câmera no Android, pela tela de medida: a permissão negada e dada, o APK com as redes, os quadros
// que chegam ao leitor, o giro, a pausa e a volta. O emulador precisa ter câmera traseira.
//
//   node tools/ci/app-camera.mjs <novo.apk> <pasta de saída>
//
// O índice de cartas é um inventado, com uma carta só. A câmera do emulador não mostra carta nenhuma:
// prova-se o caminho, e não a leitura.
import { DatabaseSync } from 'node:sqlite';
import { sleep } from './chrome.mjs';
import * as device from './app-device.mjs';
import { isFront, local, make, pick, push, scan } from './app-files.mjs';

const { PACKAGE, adb, at, back, click, consoleErrors, pid, prove, run, shell, shot, start, stop, until } = device;
const [apk, out] = process.argv.slice(2);
const INDEX = 'ensaio-indice.db';
const OTHER = 'ensaio-lista.txt';
const CAMERA = 'android.permission.CAMERA';

const state = () => run(`document.getElementById('state')?.textContent ?? ''`);
const press = (id) => click(id, `document.getElementById('${id}')`);
const says = (text) => until(`a tela não disse "${text}"`, async () => (await state()).includes(text), 30_000);
/** Quantos quadros o leitor já leu nesta medida. */
const frames = async () => Number((await run(`document.getElementById('numbers').innerText.match(/(\\d+) quadros/)?.[1] ?? '0'`)));
const isClear = () => run(`document.body.classList.contains('is-open')`);
/** Quem está com a câmera aberta, segundo o Android. */
const holds = () => shell('dumpsys media.camera').includes(`Client Package Name: ${PACKAGE}`);

async function measure() {
  // O atalho recarrega a página, e a tela de antes pode ser esta mesma.
  await run('window.isOld = true');
  shell(`am start -a ${PACKAGE}.MEASURE -n ${PACKAGE}/.MainActivity`);
  await until('a tela de medida não abriu', () => run(`!window.isOld && location.pathname === '/medida.html' && !!document.getElementById('start')`));
}
async function reads() {
  await says('Lendo');
  const before = await frames();
  await until('os quadros não chegam ao leitor', async () => (await frames()) > before + 3, 60_000);
}

/** Escolhe o arquivo pelo seletor do Android, como a pessoa. */
async function choose(name) {
  await push(name);
  scan();
  await press('pick');
  await until('o seletor não abriu', () => !isFront(), 20_000);
  await pick(name);
  await until('o aplicativo não voltou do seletor', isFront, 20_000);
}
/** De hoje: com um velho, o aplicativo baixaria outro no meio da prova. */
function makeIndex() {
  const db = new DatabaseSync(local(INDEX));
  db.exec(`
    CREATE TABLE about (updated_at TEXT);
    CREATE TABLE sets (id INTEGER PRIMARY KEY, code TEXT, name TEXT, printed_total INTEGER);
    CREATE TABLE cards (id INTEGER PRIMARY KEY, name TEXT, oracle_id BLOB, has_token INTEGER);
    CREATE TABLE names (card INTEGER, is_pt INTEGER, name TEXT);
    CREATE TABLE lang_finishes (set_id INTEGER, number TEXT, lang INTEGER, finishes INTEGER);
    CREATE TABLE titles (set_id INTEGER, number TEXT, name TEXT);
    CREATE TABLE prints (set_id INTEGER, number TEXT, card INTEGER, kind INTEGER, released_at INTEGER, langs INTEGER,
      finishes INTEGER, footer_set INTEGER, footer_number TEXT, id_en BLOB, id_pt BLOB, has_token INTEGER, look INTEGER, promo TEXT);
    INSERT INTO about VALUES ('${new Date().toISOString()}');
    INSERT INTO cards VALUES (1, 'Carta Inventada', x'00000000000000000000000000000001', 0);
    PRAGMA user_version = 3;`);
  db.close();
}
const indexSays = () => run(`document.getElementById('index').textContent`);

await prove(out, {
  'sem o índice, a câmera diz o que falta e não fica aberta': async () => {
    const answer = device.install(apk);
    if (!/Success/.test(answer)) throw new Error(answer);
    shell(`pm grant ${PACKAGE} ${CAMERA}`);
    await start();
    await measure();
    await until('a tela não disse que falta o índice', () => run(`/Falta o índice/.test(document.getElementById('index').textContent)`));
    await press('start');
    await says('Falta o índice');
    await until('a câmera ficou aberta', () => !holds());
    if (await isClear()) throw new Error('a página ficou transparente');
  },
  'com a permissão negada, a tela diz e não abre': async () => {
    await stop();
    shell(`pm revoke ${PACKAGE} ${CAMERA}`);
    shell(`pm set-permission-flags ${PACKAGE} ${CAMERA} user-fixed`);
    await start();
    await measure();
    await press('start');
    await until('a tela não falou da câmera', async () => /não deixou|bloqueada/.test(await state()), 30_000);
    if (holds()) throw new Error('a câmera abriu sem permissão');
    shell(`pm clear-permission-flags ${PACKAGE} ${CAMERA} user-fixed`);
  },
  'pelo seletor do Android, um arquivo qualquer é recusado, e o índice entra': async () => {
    make(OTHER);
    makeIndex();
    await choose(OTHER);
    await says('não é o índice da câmera');
    if (!/^Falta/.test(await indexSays())) throw new Error('o arquivo errado virou índice');
    await choose(INDEX);
    await until('o índice não entrou', async () => /^Índice de [0-9]/.test(await indexSays()));
  },
  'com o aplicativo fechado, o atalho abre a tela de medida, e os quadros chegam ao leitor': async () => {
    await stop();
    shell(`pm grant ${PACKAGE} ${CAMERA}`);
    shell(`am start -W -a ${PACKAGE}.MEASURE -n ${PACKAGE}/.MainActivity`);
    await device.launch();
    await until('o atalho não abriu a tela de medida', () => run(`location.pathname === '/medida.html' && !!document.getElementById('start')`));
    await until('o índice não continua lá depois de reabrir', async () => /^Índice de [0-9]/.test(await indexSays()));
    await press('start');
    await reads();
    if (!holds()) throw new Error('o Android não vê a câmera aberta (o roteiro não mede nada)');
    // A imagem aparece atrás da página: a foto da tela fica para conferir.
    adb('shell', 'screencap -p /data/local/tmp/tela.png');
    adb('pull', '/data/local/tmp/tela.png', at('camera.png'));
  },
  'girar não para a leitura': async () => {
    const own = pid();
    shell('settings put system accelerometer_rotation 0');
    try {
      // O 3 é o outro lado deitado: dele para o 1, a página não muda de tamanho.
      for (const side of [1, 3, 0]) {
        shell(`settings put system user_rotation ${side}`);
        await sleep(2_000);
        await reads();
      }
    } finally {
      shell('settings put system user_rotation 0');
    }
    if (pid() !== own) throw new Error('o aplicativo reabriu');
  },
  'sair da frente solta a câmera, e na volta ela lê de novo': async () => {
    shell('input keyevent HOME');
    await until('a câmera ficou aberta com o aplicativo atrás', () => !holds());
    await measure();
    await press('start');
    await reads();
  },
  'sair da frente enquanto a câmera abre não a deixa ligada': async () => {
    await press('stop');
    await until('a medida não parou', () => run(`!document.getElementById('start').disabled`));
    await press('start');
    shell('input keyevent HOME');
    await sleep(4_000);
    if (holds()) throw new Error('a câmera ficou aberta com o aplicativo atrás');
    await device.launch();
    await says('Parado');
    await sleep(3_000);
    if (holds()) throw new Error('a câmera abriu sozinha na volta');
    await press('start');
    await reads();
  },
  'parar fecha a câmera e a página volta a ser opaca': async () => {
    await press('stop');
    await until('a câmera ficou aberta', () => !holds());
    if (await isClear()) throw new Error('a página ficou transparente');
    await shot('parada');
  },
  'o Voltar com a câmera aberta sai da tela e solta a câmera': async () => {
    // Pelo atalho com o aplicativo fechado não há tela antes desta, e o Voltar sairia dele.
    await stop();
    await start();
    await measure();
    await press('start');
    await reads();
    back();
    await until('a câmera ficou aberta', () => !holds());
    if (!pid()) throw new Error('o aplicativo fechou');
    // A página seguinte abre e lê o banco.
    await until('a página seguinte não ficou pronta', async () => (await device.path()) !== '/medida.html' && (await device.isReady()));
    await click('a aba Coleção', `document.querySelector('.tabs a[href="/colecao"]')`);
    await until('a Coleção não leu o banco', async () => (await device.path()) === '/colecao' && (await device.isReady()));
    await sleep(1_000);
    // O que a câmera já tinha mandado à tela de medida pode cair nesta página antes de o Tauri existir
    // nela. Conferido acima que ela funciona, só este erro, inteiro, se aceita. Vale só para a tela de
    // medida, que troca de página: na do aplicativo, sair não recarrega.
    const isLate = (error) => error.includes("Cannot read properties of undefined (reading 'runCallback')");
    const others = consoleErrors.filter((error) => !isLate(error));
    const count = consoleErrors.length - others.length;
    consoleErrors.splice(0, consoleErrors.length, ...others);
    return `${count} mensagens da câmera chegaram depois da troca de página`;
  },
});
