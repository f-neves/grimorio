// O "Salvar como" do Android nos roteiros: o seletor de arquivos, o que ficou em Downloads e um
// cartão de memória de mentira, que se enche.
import { createHash } from 'node:crypto';
import { sleep } from './chrome.mjs';
import * as device from './app-device.mjs';
import { isFront } from './app-files.mjs';

const { adb, root, run, shell, shot, until } = device;
export const DOWNLOADS = '/sdcard/Download';
export const sum = (data) => createHash('sha256').update(data).digest('hex');
export const exists = (name) => shell(`ls ${DOWNLOADS} | grep -Fx '${name}' || true`) === name;
export const read = (name) => adb('exec-out', 'cat', `${DOWNLOADS}/${name}`);
export function holds(name, text) {
  const found = read(name);
  if (sum(found) !== sum(Buffer.from(text))) throw new Error(`${name} tem ${found.length} bytes, e não é o texto pedido, de ${Buffer.from(text).length}. Em Downloads: ${listing()}`);
}

/** O que há em Downloads, com o tamanho. */
export const listing = () => shell(`cd ${DOWNLOADS} && stat -c "%s %n" * 2>/dev/null || true`).replaceAll('\n', ' | ');

export const isOpen = () => until('o seletor não abriu', () => !isFront() && /documentsui/i.test(shell('dumpsys activity activities | grep -m1 ResumedActivity')), 20_000);

export function nodes() {
  shell('uiautomator dump /data/local/tmp/tela.xml');
  return [...shell('cat /data/local/tmp/tela.xml').matchAll(/<node [^>]*>/g)].map(([node]) => {
    const get = (name) => new RegExp(` ${name}="([^"]*)"`).exec(node)?.[1] ?? '';
    const [left, top, right, bottom] = (get('bounds').match(/\d+/g) ?? [0, 0, 0, 0]).map(Number);
    return { kind: get('class'), text: get('text'), label: get('content-desc'), isEnabled: get('enabled') === 'true', x: (left + right) >> 1, y: (top + bottom) >> 1 };
  });
}
export async function tap(pattern) {
  const node = await until(`o seletor não mostra ${pattern}`, () => nodes().findLast(({ text, label, isEnabled }) => isEnabled && (pattern.test(text) || pattern.test(label))), 30_000).catch((error) => {
    console.log(`  na tela: ${nodes().map(({ text, label }) => text || label).filter(Boolean).join(' | ')}`);
    throw error;
  });
  shell(`input tap ${node.x} ${node.y}`);
  await sleep(700);
}
export const SAVE = /^(Save|Salvar)$/i;
/** Vai ao lugar pedido e salva com o nome sugerido. */
export async function accept(place = /^Downloads?$/) {
  await sleep(1_500);
  await tap(/^(Show roots|Mostrar raízes)$/i);
  await tap(place);
  await tap(SAVE);
}

/** Onde o cartão de mentira está montado, com ele posto. */
export let folder = '';
/**
 * Um cartão de memória de mentira, que se enche sem tirar espaço do aparelho: sem espaço nenhum,
 * quem morre antes é o seletor do Android. Some no fim, mesmo quando o passo falha.
 */
export const CARD = /SD card|cartão SD|^Virtual/i;
export async function insertCard() {
  root('sm set-virtual-disk true');
  const disk = await until('o cartão não apareceu (não é defeito do aplicativo)', () => /disk:\S+/.exec(root('sm list-disks'))?.[0], 30_000);
  root(`sm partition ${disk} public`);
  const volume = await until('o cartão não montou (não é defeito do aplicativo)', () => /^\s*public:\S+ mounted (\S+)/m.exec(root('sm list-volumes public')), 60_000).catch((error) => {
    console.log(`  volumes: ${root('sm list-volumes all')}`);
    throw error;
  });
  folder = `/mnt/media_rw/${volume[1]}`;
}
/** O Android formata em vfat um cartão pequeno. Aqui ele é formatado à mão em exFAT, como os grandes. */
export async function formatExfat() {
  if (!root('ls /system/bin/mkfs.exfat 2>/dev/null || true')) throw new device.Unproven('este Android não formata em exFAT');
  const volume = /(public:\S+) mounted/.exec(root('sm list-volumes public'))[1];
  root(`sm unmount ${volume}`);
  await until('o cartão não desmontou', () => /unmounted/.test(root('sm list-volumes public')), 30_000);
  root(`mkfs.exfat /dev/block/vold/${volume}`);
  root(`sm mount ${volume}`);
  const mounted = await until('o cartão em exFAT não montou', () => /^\s*public:\S+ mounted (\S+)/m.exec(root('sm list-volumes public')), 60_000);
  folder = `/mnt/media_rw/${mounted[1]}`;
}
/** O sistema de arquivos do cartão, para o registro dizer onde se mediu. */
export const systemOfCard = () => root(`grep " ${folder} " /proc/mounts`).split(' ')[2];
export const ejectCard = () => {
  folder = '';
  root('sm set-virtual-disk false');
};
export const onCard = () => root(`cd ${folder} && stat -c "%s %n" * 2>/dev/null || true`).replaceAll('\n', ' | ');
export const freeOnCard = () => {
  const [size, blocks] = root(`stat -f -c "%S %a" ${folder}`).split(' ').map(Number);
  return Math.floor((size * blocks) / 1024);
};
/** Enche o cartão até sobrar pouco, uns 2 MB ou o que se pedir: a gravação começa e para no meio. */
export function fillCard(left = 2_048) {
  const before = freeOnCard();
  root(`dd if=/dev/zero of=${folder}/enchimento bs=1024 count=${before - left} 2>/dev/null; sync`);
  const full = freeOnCard();
  console.log(`  cartão: ${before} kB livres antes, ${full} kB depois de encher`);
  if (full > left * 2) throw new Error(`o cartão não ficou quase cheio (não é defeito do aplicativo): ${full} kB`);
}
/** Lê do disco, e não da memória do Android. */
export function cardHolds(name, text) {
  root('sync; echo 3 > /proc/sys/vm/drop_caches');
  const found = adb('exec-out', `su 0 cat ${folder}/${name}`);
  if (sum(found) !== sum(Buffer.from(text))) throw new Error(`${name} tem ${found.length} bytes no cartão, e não é o texto pedido, de ${Buffer.from(text).length}. No cartão: ${onCard()}`);
}
export const isOnCard = (name) => root(`ls ${folder}`).split('\n').includes(name);

// --- O pedido direto à casca, como a página o faz ---

// Marca de ordem de bytes, acento, aspas, fim de linha do Windows e um caractere de quatro bytes.
export const CSV = '\u{feff}Quantity,Name\r\n4,"Jötun Grunt"\r\n1,"Fogo, ""e"" Gelo \u{1f525}"\r\n';

/** Pede e não espera. A resposta fica em `window.saves`, na posição devolvida. */
export const request = (name, text, mime = 'text/csv') =>
  run(`(() => {
    const all = (window.saves ??= []);
    const mine = all.push({}) - 1;
    __TAURI_INTERNALS__.invoke('save_file', ${JSON.stringify({ name, mime, text })})
      .then((saved) => { all[mine] = { saved }; }, (error) => { all[mine] = { error }; });
    return mine;
  })()`);
export const answer = (at) =>
  until('a casca não respondeu', () => run(`(({ saved, error }) => (saved === undefined && error === undefined ? null : { saved, error }))(window.saves[${at}])`), 60_000);
export async function save(name, text, mime, place) {
  const at = await request(name, text, mime);
  await isOpen();
  await accept(place);
  return at;
}
/** O que a casca já respondeu ao pedido mais novo, e o que há nos dois lugares. */
export async function state() {
  // O aplicativo pode ter sido encerrado de propósito, e aí não há página.
  const said = await run('JSON.stringify(window.saves?.at(-1) ?? null)').catch((error) => error.message);
  return `A casca respondeu ${said}. Em Downloads: ${listing()}${folder && `. No cartão: ${onCard()}`}`;
}
/** Com o seletor aberto, toca num arquivo que já está no lugar pedido, salva e confirma a troca. */
export async function overwrite(name, place = /^Downloads?$/) {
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
export async function replace(name, text, place) {
  const at = await request(name, text, 'text/plain');
  await isOpen();
  await overwrite(name, place);
  return at;
}
