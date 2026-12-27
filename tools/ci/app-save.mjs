// O "Salvar como" do Android: o que a casca grava e o que responde, quando dá certo e quando a
// pessoa ou o Android atrapalham.
//
//   node tools/ci/app-save.mjs <novo.apk> <pasta de saída>
//
// O pedido vai direto à casca, como a página o faz: a tela de exportar tem o roteiro dela.
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { sleep } from './chrome.mjs';
import * as device from './app-device.mjs';
import * as files from './app-files.mjs';

const { adb, apart, pid, prove, root, run, shell, shot, start, until } = device;
const { giveUp, isFront } = files;
const [apk, out] = process.argv.slice(2);
if (!out) {
  console.log('::error::uso: app-save.mjs <novo.apk> <pasta de saída>');
  process.exit(2);
}
const DOWNLOADS = '/sdcard/Download';
/** Onde o cartão de mentira está montado, com ele posto. */
let folder = '';
const FULL = 'Falta espaço para salvar o arquivo.';
const LOST = 'O arquivo que já existia ficou incompleto.';
// Marca de ordem de bytes, acento, aspas, fim de linha do Windows e um caractere de quatro bytes.
const CSV = '\u{feff}Quantity,Name\r\n4,"Jötun Grunt"\r\n1,"Fogo, ""e"" Gelo \u{1f525}"\r\n';

const sum = (data) => createHash('sha256').update(data).digest('hex');
const exists = (name) => shell(`ls ${DOWNLOADS} | grep -Fx '${name}' || true`) === name;
const read = (name) => adb('exec-out', 'cat', `${DOWNLOADS}/${name}`);
function holds(name, text) {
  const found = read(name);
  if (sum(found) !== sum(Buffer.from(text))) throw new Error(`${name} tem ${found.length} bytes, e não é o texto pedido, de ${Buffer.from(text).length}. Em Downloads: ${listing()}`);
}

/** Pede e não espera. A resposta fica em `window.saves`, na posição devolvida. */
const request = (name, text, mime = 'text/csv') =>
  run(`(() => {
    const all = (window.saves ??= []);
    const mine = all.push({}) - 1;
    __TAURI_INTERNALS__.invoke('save_file', ${JSON.stringify({ name, mime, text })})
      .then((saved) => { all[mine] = { saved }; }, (error) => { all[mine] = { error }; });
    return mine;
  })()`);
const answer = (at) =>
  until('a casca não respondeu', () => run(`(({ saved, error }) => (saved === undefined && error === undefined ? null : { saved, error }))(window.saves[${at}])`), 60_000);
/** O que há em Downloads, com o tamanho. */
const listing = () => shell(`cd ${DOWNLOADS} && stat -c "%s %n" * 2>/dev/null || true`).replaceAll('\n', ' | ');
async function answers(at, expected) {
  const { saved, error } = await answer(at);
  const said = error ?? saved;
  if (said !== expected) throw new Error(`a resposta devia ser "${expected}", e é "${said}". Em Downloads: ${listing()}`);
}
/** O Android cria "nome (1)" quando não troca: aí o passo não provou nada. */
function isOnly(name) {
  const [start, end] = name.split('.');
  const copies = shell(`ls ${DOWNLOADS}`).split('\n').filter((file) => file.startsWith(`${start} (`) && file.endsWith(`.${end}`));
  if (copies.length) throw new Error(`o seletor criou ${copies.join(', ')} em vez de trocar ${name} (não é defeito do aplicativo)`);
}
const isOpen = () => until('o seletor não abriu', () => !isFront() && /documentsui/i.test(shell('dumpsys activity activities | grep -m1 ResumedActivity')), 20_000);

function nodes() {
  shell('uiautomator dump /data/local/tmp/tela.xml');
  return [...shell('cat /data/local/tmp/tela.xml').matchAll(/<node [^>]*>/g)].map(([node]) => {
    const get = (name) => new RegExp(` ${name}="([^"]*)"`).exec(node)?.[1] ?? '';
    const [left, top, right, bottom] = (get('bounds').match(/\d+/g) ?? [0, 0, 0, 0]).map(Number);
    return { kind: get('class'), text: get('text'), label: get('content-desc'), isEnabled: get('enabled') === 'true', x: (left + right) >> 1, y: (top + bottom) >> 1 };
  });
}
async function tap(pattern) {
  const node = await until(`o seletor não mostra ${pattern}`, () => nodes().findLast(({ text, label, isEnabled }) => isEnabled && (pattern.test(text) || pattern.test(label))), 30_000).catch((error) => {
    console.log(`  na tela: ${nodes().map(({ text, label }) => text || label).filter(Boolean).join(' | ')}`);
    throw error;
  });
  shell(`input tap ${node.x} ${node.y}`);
  await sleep(700);
}
const SAVE = /^(Save|Salvar)$/i;
/** Vai ao lugar pedido e salva com o nome sugerido. */
async function accept(place = /^Downloads?$/) {
  await sleep(1_500);
  await tap(/^(Show roots|Mostrar raízes)$/i);
  await tap(place);
  await tap(SAVE);
}
const CLOUD = /^Nuvem de ensaio$/;
const inCloud = (name) => root(`cat /data/data/ensaio.nuvem/files/${name} 2>/dev/null | wc -c; ls /data/data/ensaio.nuvem/files`).split('\n');
async function save(name, text, mime, place) {
  const at = await request(name, text, mime);
  await isOpen();
  await accept(place);
  return at;
}
/** O que a casca já respondeu ao pedido mais novo, e o que há nos dois lugares. */
async function state() {
  // O aplicativo pode ter sido encerrado de propósito, e aí não há página.
  const said = await run('JSON.stringify(window.saves?.at(-1) ?? null)').catch((error) => error.message);
  return `A casca respondeu ${said}. Em Downloads: ${listing()}${folder && `. No cartão: ${onCard()}`}`;
}
/** Com o seletor aberto, toca num arquivo que já está no lugar pedido, salva e confirma a troca. */
async function overwrite(name, place = /^Downloads?$/) {
  await sleep(1_500);
  await tap(/^(Show roots|Mostrar raízes)$/i);
  await tap(place);
  await sleep(1_000);
  // Na lista, o arquivo pode aparecer sem o final do nome. O campo de baixo tem o nome sugerido, e não é ele.
  const [start, end] = name.split('.');
  const file = await until(`o seletor não mostra ${name} acima do botão`, () => {
    const all = nodes();
    const bar = all.findLast(({ text }) => SAVE.test(text));
    // A barra do botão cobre o fim da lista: o toque num arquivo atrás dela cai no "Salvar".
    const found = bar && all.find(({ kind, text, y }) => !kind.endsWith('EditText') && (text === name || text === start) && y < bar.y - 200);
    if (!found) shell('input swipe 540 1500 540 900 400');
    return found;
  }, 40_000).catch((error) => {
    console.log(`  na tela: ${nodes().map(({ kind, text, label, x, y }) => `${kind.split('.').at(-1)} ${x},${y}: ${text || label}`).filter((line) => !line.endsWith(': ')).join(' | ')}`);
    throw error;
  });
  await shot(`antes-${start}-${end}`);
  console.log(`  toque em "${file.text}" (${file.kind}), em ${file.x},${file.y}`);
  shell(`input tap ${file.x} ${file.y}`);
  await sleep(1_000);
  await shot(`escolhido-${start}-${end}`);
  if (isFront()) throw new Error(`o seletor fechou ao tocar em ${name}. ${await state()}`);
  await tap(SAVE);
  await sleep(1_500);
  await shot(`pergunta-${start}-${end}`);
  if (isFront()) throw new Error(`o seletor não perguntou se troca ${name}. ${await state()}`);
  await tap(/^(OK|Overwrite|Substituir)$/i);
}
/** Só com texto simples: ao salvar um CSV, o seletor mostra os CSV que já estão lá apagados. */
async function replace(name, text, place) {
  const at = await request(name, text, 'text/plain');
  await isOpen();
  await overwrite(name, place);
  return at;
}
const rotate = (to) => shell(`settings put system accelerometer_rotation 0; settings put system user_rotation ${to}`);

/**
 * Um cartão de memória de mentira, que se enche sem tirar espaço do aparelho: sem espaço nenhum,
 * quem morre antes é o seletor do Android. Some no fim, mesmo quando o passo falha.
 */
const CARD = /SD card|cartão SD|^Virtual/i;
async function insertCard() {
  root('sm set-virtual-disk true');
  const disk = await until('o cartão não apareceu (não é defeito do aplicativo)', () => /disk:\S+/.exec(root('sm list-disks'))?.[0], 30_000);
  root(`sm partition ${disk} public`);
  const volume = await until('o cartão não montou (não é defeito do aplicativo)', () => /^\s*public:\S+ mounted (\S+)/m.exec(root('sm list-volumes public')), 60_000).catch((error) => {
    console.log(`  volumes: ${root('sm list-volumes all')}`);
    throw error;
  });
  folder = `/mnt/media_rw/${volume[1]}`;
}
const ejectCard = () => {
  folder = '';
  root('sm set-virtual-disk false');
};
const onCard = () => root(`cd ${folder} && stat -c "%s %n" * 2>/dev/null || true`).replaceAll('\n', ' | ');
const freeOnCard = () => {
  const [size, blocks] = root(`stat -f -c "%S %a" ${folder}`).split(' ').map(Number);
  return Math.floor((size * blocks) / 1024);
};
/** Enche o cartão até sobrarem uns 2 MB: a gravação começa e para no meio. */
function fillCard() {
  const before = freeOnCard();
  root(`dd if=/dev/zero of=${folder}/enchimento bs=1048576 count=${Math.floor(before / 1024) - 2} 2>/dev/null; sync`);
  const full = freeOnCard();
  console.log(`  cartão: ${before} kB livres antes, ${full} kB depois de encher`);
  if (full < 500 || full > 4_000) throw new Error(`o cartão não ficou quase cheio (não é defeito do aplicativo): ${full} kB`);
}
/** Lê do disco, e não da memória do Android. */
function cardHolds(name, text) {
  root('sync; echo 3 > /proc/sys/vm/drop_caches');
  const found = adb('exec-out', `su 0 cat ${folder}/${name}`);
  if (sum(found) !== sum(Buffer.from(text))) throw new Error(`${name} tem ${found.length} bytes no cartão, e não é o texto pedido, de ${Buffer.from(text).length}. No cartão: ${onCard()}`);
}
/** Com o cartão cheio. Se a casca diz que gravou, a falha conta se o arquivo está mesmo inteiro. */
async function refuses(at, name, text, expected) {
  const { saved, error } = await answer(at);
  if (saved === true) {
    cardHolds(name, text);
    throw new Error(`gravou os ${Buffer.from(text).length} bytes, inteiros: não faltou espaço (não é defeito do aplicativo)`);
  }
  if (error !== expected) throw new Error(`a resposta devia ser "${expected}", e é "${error ?? saved}". No cartão: ${onCard()}`);
}
const isOnCard = (name) => root(`ls ${folder}`).split('\n').includes(name);
const BIG = `${CSV}${'1,"Carta de ensaio"\r\n'.repeat(260_000)}`;

await prove(out, apart({
  'instala e abre': async () => {
    execFileSync('bash', ['tools/ci/nuvem/build.sh', files.local('nuvem.apk')], { stdio: 'inherit' });
    for (const file of [apk, files.local('nuvem.apk')]) {
      const said = device.install(file);
      if (!/Success/.test(said)) throw new Error(said);
    }
    shell(`rm -f ${DOWNLOADS}/ensaio*`);
    await start();
  },
  'grava o CSV sem mudar um byte, com a marca, e só então responde': async () => {
    const at = await request('ensaio.csv', CSV);
    await isOpen();
    await sleep(2_000);
    await shot('salvar-como');
    if (await run(`'saved' in window.saves[${at}] || 'error' in window.saves[${at}]`)) throw new Error('respondeu com o seletor aberto');
    await accept();
    await answers(at, true);
    holds('ensaio.csv', CSV);
  },
  'grava texto simples': async () => {
    await answers(await save('ensaio.txt', '4 Opt\n', 'text/plain'), true);
    holds('ensaio.txt', '4 Opt\n');
  },
  'desistir responde que desistiu, e não cria arquivo': async () => {
    const at = await request('ensaio-desiste.csv', CSV);
    await isOpen();
    await giveUp();
    await answers(at, false);
    if (exists('ensaio-desiste.csv')) throw new Error('ficou um arquivo');
  },
  'segundo pedido com o seletor aberto é recusado, e o primeiro termina': async () => {
    const first = await request('ensaio-dois.csv', CSV);
    const second = await request('ensaio-outro.csv', CSV);
    await answers(second, 'Já há um arquivo sendo salvo.');
    await isOpen();
    await accept();
    await answers(first, true);
    holds('ensaio-dois.csv', CSV);
    if (exists('ensaio-outro.csv')) throw new Error('o segundo também gravou');
  },
  'girar com o seletor aberto': async () => {
    const at = await request('ensaio-gira.csv', CSV);
    await isOpen();
    rotate(1);
    await sleep(3_000);
    rotate(0);
    await sleep(2_000);
    await accept();
    await answers(at, true);
    holds('ensaio-gira.csv', CSV);
  },
  'texto de 5 MB': async () => {
    const begin = Date.now();
    await answers(await save('ensaio-grande.csv', BIG), true);
    holds('ensaio-grande.csv', BIG);
    return `${Buffer.from(BIG).length} bytes, ${((Date.now() - begin) / 1000).toFixed(1)} s com os toques`;
  },
  'por cima de um arquivo maior, não sobra nada do antigo': async () => {
    await answers(await save('ensaio-longo.txt', BIG, 'text/plain'), true);
    holds('ensaio-longo.txt', BIG);
    await answers(await replace('ensaio-longo.txt', CSV), true);
    isOnly('ensaio-longo.txt');
    holds('ensaio-longo.txt', CSV);
  },
  'nuvem que recebe por um cano: o arquivo chega inteiro': async () => {
    await answers(await save('inteira.csv', BIG, 'text/csv', CLOUD), true);
    const size = Buffer.from(BIG).length;
    await until('a nuvem não recebeu tudo', () => Number(inCloud('inteira.csv')[0]) === size, 20_000);
  },
  'nuvem que recusa: a tela diz, e o arquivo vazio some': async () => {
    await answers(await save('recusa.csv', CSV, 'text/csv', CLOUD), 'O lugar escolhido não aceitou o arquivo.');
    if (inCloud('recusa.csv').includes('recusa.csv')) throw new Error('ficou o arquivo vazio');
  },
  'nuvem que para no meio: não diz que salvou, e o pedaço some': async () => {
    await answers(await save('corta.csv', BIG, 'text/csv', CLOUD), 'O lugar escolhido não aceitou o arquivo.');
    if (inCloud('corta.csv').includes('corta.csv')) throw new Error('ficou o pedaço');
  },
  'nuvem que não responde: a tela diz em um minuto, e o pedido seguinte sai': async () => {
    const at = await save('surda.csv', BIG, 'text/csv', CLOUD);
    const { error } = await until('a casca não desistiu', () => run(`('error' in window.saves[${at}]) && window.saves[${at}]`), 80_000);
    if (error !== 'O lugar escolhido não respondeu. Pode ter ficado lá um arquivo incompleto.') throw new Error(`a frase é ${error}`);
    await answers(await save('ensaio-seguinte.csv', CSV), true);
    holds('ensaio-seguinte.csv', CSV);
  },
  'encerrado pelo Android com o seletor aberto: apaga o arquivo vazio e avisa': async () => {
    await request('ensaio-morto.csv', CSV);
    await isOpen();
    await sleep(3_000);
    const before = pid();
    root(`kill -9 ${before}`);
    await sleep(1_500);
    await accept();
    await until('o aplicativo não voltou', () => isFront() && pid() && pid() !== before, 30_000);
    await shot('avisa');
    await until('o arquivo vazio ficou lá', () => !exists('ensaio-morto.csv'), 15_000);
    await device.launch();
    await until('a tela não apareceu', device.isReady);
    await answers(await save('ensaio-depois.csv', CSV), true);
    holds('ensaio-depois.csv', CSV);
  },
  'encerrado com o seletor aberto, e por cima de um arquivo: não mexe nele': async () => {
    await answers(await save('ensaio-fica.txt', CSV, 'text/plain'), true);
    const kill = async () => {
      await sleep(1_500);
      const before = pid();
      root(`kill -9 ${before}`);
      return before;
    };
    await request('ensaio-fica.txt', 'outro texto', 'text/plain');
    await isOpen();
    const before = await kill();
    await sleep(1_500);
    await overwrite('ensaio-fica.txt');
    await until('o aplicativo não voltou', () => isFront() && pid() && pid() !== before, 30_000);
    await sleep(3_000);
    isOnly('ensaio-fica.txt');
    holds('ensaio-fica.txt', CSV);
  },
  'num cartão de memória: grava inteiro, e o cheio diz que falta espaço': async () => {
    try {
      await insertCard();
      // Pôr o cartão remonta o armazenamento, e o Android encerra quem o usava.
      await device.stop();
      await start();
      // Com espaço, para provar que é o cartão que se lê, e deixar um arquivo para a troca.
      await answers(await save('ensaio-antes.txt', CSV, 'text/plain', CARD), true);
      cardHolds('ensaio-antes.txt', CSV);
      await answers(await save('ensaio-cabe.csv', BIG, 'text/csv', CARD), true);
      cardHolds('ensaio-cabe.csv', BIG);
      root(`rm ${folder}/ensaio-cabe.csv`);
      fillCard();

      await refuses(await save('ensaio-cheio.csv', BIG, 'text/csv', CARD), 'ensaio-cheio.csv', BIG, FULL);
      if (isOnCard('ensaio-cheio.csv')) throw new Error(`ficou um pedaço do arquivo novo. No cartão: ${onCard()}`);
      const first = onCard();

      await refuses(await replace('ensaio-antes.txt', BIG, CARD), 'ensaio-antes.txt', BIG, `${FULL} ${LOST}`);
      if (isOnCard('ensaio-antes (1).txt')) throw new Error(`o seletor criou uma cópia em vez de trocar. No cartão: ${onCard()}`);
      if (!isOnCard('ensaio-antes.txt')) throw new Error(`o arquivo que já existia sumiu. No cartão: ${onCard()}`);
      return `arquivo novo: ${first}\n  por cima: ${onCard()}`;
    } finally {
      ejectCard();
    }
  },
}));
