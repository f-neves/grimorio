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

const { Unproven, adb, apart, pid, prove, root, run, shell, shot, start, until } = device;
const { giveUp, isFront } = files;
const [apk, out] = process.argv.slice(2);
if (!out) {
  console.log('::error::uso: app-save.mjs <novo.apk> <pasta de saída>');
  process.exit(2);
}
const DOWNLOADS = '/sdcard/Download';
const FILLER = '/data/local/tmp/enchimento';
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
/** `before` corre com o botão já achado: com o disco cheio, o Android nem consegue dizer o que há na tela. */
async function tap(pattern, before) {
  const node = await until(`o seletor não mostra ${pattern}`, () => nodes().findLast(({ text, label, isEnabled }) => isEnabled && (pattern.test(text) || pattern.test(label))), 30_000).catch((error) => {
    console.log(`  na tela: ${nodes().map(({ text, label }) => text || label).filter(Boolean).join(' | ')}`);
    throw error;
  });
  before?.();
  shell(`input tap ${node.x} ${node.y}`);
  await sleep(700);
}
const SAVE = /^(Save|Salvar)$/i;
/** Vai ao lugar pedido e salva com o nome sugerido. */
async function accept(place = /^Downloads?$/, before) {
  await sleep(1_500);
  await tap(/^(Show roots|Mostrar raízes)$/i);
  await tap(place);
  await tap(SAVE, before);
}
const CLOUD = /^Nuvem de ensaio$/;
const inCloud = (name) => root(`cat /data/data/ensaio.nuvem/files/${name} 2>/dev/null | wc -c; ls /data/data/ensaio.nuvem/files`).split('\n');
async function save(name, text, mime, place, before) {
  const at = await request(name, text, mime);
  await isOpen();
  await accept(place, before);
  return at;
}
/** Com o seletor aberto, toca num arquivo que já está em Downloads, salva e confirma a troca. */
async function overwrite(name, before) {
  await sleep(1_500);
  await tap(/^(Show roots|Mostrar raízes)$/i);
  await tap(/^Downloads?$/);
  await sleep(1_000);
  // Na lista, o arquivo pode aparecer sem o final do nome. O campo de baixo tem o nome sugerido, e não é ele.
  const [start, end] = name.split('.');
  const file = await until(`o seletor não mostra ${name}`, () => nodes().find(({ kind, text }) => !kind.endsWith('EditText') && (text === name || text === start)), 30_000).catch((error) => {
    console.log(`  na tela: ${nodes().map(({ kind, text, label }) => `${kind.split('.').at(-1)}: ${text || label}`).filter((line) => !line.endsWith(': ')).join(' | ')}`);
    throw error;
  });
  shell(`input tap ${file.x} ${file.y}`);
  await sleep(1_000);
  await shot(`escolhido-${start}-${end}`);
  await tap(SAVE);
  await sleep(1_500);
  await shot(`pergunta-${start}-${end}`);
  if (isFront()) throw new Error(`o seletor não perguntou se troca ${name} (não é defeito do aplicativo). Em Downloads: ${listing()}`);
  await tap(/^(OK|Overwrite|Substituir)$/i, before);
}
/** Só com texto simples: ao salvar um CSV, o seletor mostra os CSV que já estão lá apagados. */
async function replace(name, text, before) {
  const at = await request(name, text, 'text/plain');
  await isOpen();
  await overwrite(name, before);
  return at;
}
const rotate = (to) => shell(`settings put system accelerometer_rotation 0; settings put system user_rotation ${to}`);

/** Dá a `work` o que enche o aparelho até sobrar `left` kB, com a reserva do sistema na conta, e devolve o espaço no fim. */
async function whenFull(left, work) {
  const free = () => {
    const [size, all, usable] = root(`stat -f -c "%S %f %a" ${FILLER.replace(/\/[^/]*$/, '')}`).split(' ').map(Number);
    return { all: Math.floor((all * size) / 1024), usable: Math.floor((usable * size) / 1024) };
  };
  const say = ({ all, usable }) => `${usable} kB livres, ${all} kB com a reserva`;
  const fill = () => {
    const before = free();
    // Em pedaços cada vez menores, até não caber mais nada: a conta do Android não diz quanto cabe.
    root(`mkdir -p ${FILLER}; i=0; for size in 512 64 8 1; do while fallocate -l $((size * 1048576)) ${FILLER}/$size-$i 2>/dev/null; do i=$((i + 1)); done; rm -f ${FILLER}/$size-$i; done`);
    // Pelo menos um sai, para o próprio Android ter onde escrever.
    for (const file of root(`ls ${FILLER}`).split('\n').filter((name) => name.startsWith('1-') || name.startsWith('8-')).toSorted((a, b) => parseInt(a) - parseInt(b))) {
      root(`rm ${FILLER}/${file}`);
      if (free().all >= left) break;
    }
    const full = free();
    console.log(`  antes, ${say(before)}; cheio, ${say(full)}`);
    if (full.usable > left * 1.5) throw new Error(`o aparelho não encheu (não é defeito do aplicativo): ${say(full)}`);
  };
  try {
    await work(fill);
    console.log(`  depois, ${say(free())}`);
  } finally {
    root(`rm -rf ${FILLER}`);
  }
}
/** Com o aparelho cheio: se a casca diz que gravou, o arquivo tem de estar inteiro no disco. */
async function refuses(at, name, text, expected) {
  const { saved } = await answer(at);
  if (saved === true) {
    root('sync; echo 3 > /proc/sys/vm/drop_caches');
    holds(name, text);
    throw new Unproven(`gravou os ${Buffer.from(text).length} bytes, inteiros: não faltou espaço. Em Downloads: ${listing()}`);
  }
  await answers(at, expected);
}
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
  'disco cheio com arquivo novo: diz que falta espaço, e não deixa pedaço': async () => {
    await whenFull(2_000, async (fill) => {
      await refuses(await save('ensaio-cheio.csv', BIG, 'text/csv', undefined, fill), 'ensaio-cheio.csv', BIG, FULL);
      if (exists('ensaio-cheio.csv')) throw new Error('ficou um pedaço do arquivo');
    });
  },
  'disco cheio por cima de um arquivo: ele fica lá, e a frase diz que ficou incompleto': async () => {
    await whenFull(2_000, async (fill) => {
      const at = await replace('ensaio.txt', BIG, fill);
      isOnly('ensaio.txt');
      await refuses(at, 'ensaio.txt', BIG, `${FULL} ${LOST}`);
      if (!exists('ensaio.txt')) throw new Error('o arquivo que já existia sumiu');
    });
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
}));
