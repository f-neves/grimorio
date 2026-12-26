// O "Salvar como" do Android nos roteiros: o seletor de arquivos, o que ficou em Downloads e um
// cartão de memória de mentira, que se enche.
import { createHash } from 'node:crypto';
import { sleep } from './chrome.mjs';
import * as device from './app-device.mjs';
import { isFront } from './app-files.mjs';

const { adb, root, shell, until } = device;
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
