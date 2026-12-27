// Trazer um backup pela tela, com o seletor de arquivos do Android: o que os roteiros
// app-backup.mjs e app-picker.mjs têm em comum. Os backups são inventados e feitos na hora.
import { copyFileSync, mkdtempSync, readFileSync, rmSync, statSync, truncateSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { sleep } from './chrome.mjs';
import * as device from './app-device.mjs';

const { PACKAGE, adb, back, click, press, root, run, send, shell, until } = device;
const SCHEMA = new URL('../../crates/grimorio-store/tests/backup-antigo/esquema.sql', import.meta.url);
/** Onde o aplicativo guarda o arquivo que está chegando. */
export const FOLDER = `/data/data/${PACKAGE}/backup-que-chega`;

// --- Os arquivos ---

export const work = mkdtempSync(join(tmpdir(), 'backup-'));
process.on('exit', () => rmSync(work, { recursive: true, force: true }));
export const local = (name) => join(work, name);
export const sizeOf = (name) => statSync(local(name)).size;

const count = (most, sql) =>
  `WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ${most}) ${sql} FROM n;`;
// O catálogo ocupa quase tudo, como no aplicativo antigo.
const catalog = (most) => count(most, `INSERT INTO card_index (oracle_id, english_name, scryfall_id, oracle_text, updated_at)
  SELECT printf('%08d-0000-4000-9000-000000000000', i), 'Carta ' || i,
    printf('%08d-0000-4000-8000-000000000000', i), printf('%.1400c', 'a'), 1`);
const OPT = 'bbc99a51-1501-4525-a3cc-f48249b64bed';
const DELVER = '6904ea20-e504-47da-95a0-08739fdde260';
const ROWS = {
  'ensaio-pequeno.db': `
    INSERT INTO decks (id, name, created_at) VALUES (1, 'Azul', 2), (2, 'Outro', 1);
    INSERT INTO deck_cards (deck_id, name, scryfall_id, quantity, added_at) VALUES
      (1, 'Opt', '${OPT}', 4, 5), (1, 'Delver of Secrets', '${DELVER}', 2, 5),
      (1, 'Carta de casa', NULL, 1, 5), (2, 'Opt', '${OPT}', 1, 5);
    INSERT INTO collection (name, match_key, scryfall_id, quantity, added_at) VALUES ('Opt', 'opt', '${OPT}', 3, 5);
    ${catalog(2000)}`,
  'ensaio-grande.db': `
    INSERT INTO decks (id, name, created_at) VALUES (1, 'Grande', 2), (2, 'Maior', 1);
    ${count(100, `INSERT INTO deck_cards (deck_id, name, scryfall_id, quantity, added_at)
      SELECT 1 + i % 2, 'Carta ' || i, printf('%08d-0000-4000-8000-000000000000', i), 1, 5`)}
    ${count(5000, `INSERT INTO collection (name, match_key, scryfall_id, quantity, added_at)
      SELECT 'Carta ' || i, i, printf('%08d-0000-4000-8000-000000000000', i), 2, 5`)}
    ${catalog(70_000)}`,
  'ensaio-catalogo.db': catalog(10),
};
/** O que a tela diz que há em cada um. */
export const SMALL = '2 decks (8 cartas) e 3 cartas da coleção';
export const BIG = '2 decks (100 cartas) e 10.000 cartas da coleção';

/** Faz o arquivo no computador, pelo nome. */
export function make(name) {
  if (name === 'ensaio-lista.txt') writeFileSync(local(name), '4 Opt\n');
  else if (name === 'ensaio-vazio.db') writeFileSync(local(name), '');
  else if (name === 'ensaio-cortado.db') {
    copyFileSync(local('ensaio-pequeno.db'), local(name));
    truncateSync(local(name), sizeOf(name) >> 1);
  } else {
    const db = new DatabaseSync(local(name));
    db.exec(readFileSync(SCHEMA, 'utf8'));
    db.exec(`PRAGMA user_version = 31; ${ROWS[name]}`);
    db.close();
  }
}
/** Põe o arquivo em Downloads. */
export async function push(name) {
  adb('push', local(name), `/data/local/tmp/${name}`);
  // Logo depois de ligar, o Android ainda não deixa escrever em Downloads.
  await until('não consegui pôr o arquivo em Downloads', () => shell(`cp /data/local/tmp/${name} /sdcard/Download/${name} 2>&1 && echo feito`).endsWith('feito'), 90_000);
  shell(`rm /data/local/tmp/${name}`);
}
export const scan = () => shell('content call --uri content://media --method scan_volume --arg external_primary');

export const left = () => root(`ls -A ${FOLDER} 2>/dev/null || true`);
/** A página avisa o banco e não espera: o arquivo pode demorar um instante para sair. */
export const isClean = () => until('o arquivo ficou no aparelho', () => !left(), 15_000).catch((error) => {
  throw new Error(`${error.message}: ${left()}`);
});

// --- A tela ---

const FIELD = `document.querySelector('dialog[open] .backup-file')`;
export const step = () => run(`document.querySelector('dialog[open] .backup-step')?.innerText ?? ''`);
export const problem = () => run(`document.querySelector('dialog[open] .check-failed[role=alert]')?.innerText.trim() ?? ''`);
/** Quanto do arquivo já foi, e o tamanho. Nulo fora do envio. */
export const bar = () => run(`(({ value, max }) => ({ value, max }))(document.querySelector('dialog[open] progress') ?? {})`);
export const isSame = () => run('window.mark === true');

/** De Configurações, ou de uma tela com as abas, até a janela "Trazer meus dados", como quem toca. */
export async function bring() {
  // A depuração da rede guardaria os pedaços do arquivo na página.
  await send('Network.disable');
  await run(`(() => {
    if (window.mark) return;
    window.mark = true;
    window.file = null;
    // O que o seletor entregou, antes de a tela o pegar.
    addEventListener('change', (event) => {
      const { target } = event;
      if (target.type !== 'file') return;
      window.file = target.files[0] ?? null;
      if (!window.isHeld) return;
      event.stopImmediatePropagation();
      window.isHeld = false;
      window.release = () => target.dispatchEvent(new Event('change', { bubbles: true }));
    }, true);
  })()`);
  if ((await device.path()) !== '/configuracoes') {
    await click('a aba Menus', `document.querySelector('.tabs a[href="/menus"]')`);
    await click('Configurações', `document.querySelector('.menu-row[href="/configuracoes"]')`);
  }
  await click('"Trazer meus dados"', `[...document.querySelectorAll('button.menu-row')].find((row) => row.innerText.trim().startsWith('Trazer meus dados'))`);
  await canPick();
}
export const canPick = () => until('a janela não oferece escolher o arquivo', () => run(`!!${FIELD}`), 20_000);
/** O arquivo que a tela leu: o que ela diz que há nele, ou por que não serve. */
export async function outcome(timeout = 180_000) {
  return until('a tela nem mostrou o que há no arquivo nem disse o que houve', async () => {
    const why = await problem();
    if (why) return { why };
    const text = await step();
    return /^O arquivo (tem|não tem cartas)/.test(text) && { text };
  }, timeout);
}
export async function shows(what) {
  const { why, text } = await outcome();
  if (why || !text.includes(`O arquivo tem ${what}.`)) throw new Error(`a tela devia dizer que o arquivo tem ${what}, e diz: ${why ?? text}`);
}
export async function cancel() {
  await press('Cancelar');
  await until('a janela não fechou', async () => !(await device.dialogs()), 10_000);
  await isClean();
}
/** O envio passou de tantos bytes, e ainda falta. */
export async function sending(most = 5e6) {
  const now = await until('o envio não andou', async () => {
    const found = await bar();
    if (!found.max) {
      const why = await problem();
      if (why) return { why };
    }
    return found.value > most && found;
  });
  if (now.why) throw new Error(`o envio parou: ${now.why}`);
  if (now.value >= now.max) throw new Error('o envio acabou antes da hora (não é defeito do aplicativo)');
  return now;
}

// --- O seletor, que é de outro aplicativo ---

const front = () => shell('dumpsys activity activities | grep -m1 ResumedActivity');
export const isFront = () => front().includes(PACKAGE);
/** O número da tarefa do aplicativo, com ele na frente. */
export const taskOf = () => /MainActivity t(\d+)/.exec(front())?.[1];
export const reopen = () => shell(`am start -W -a android.intent.action.MAIN -c android.intent.category.LAUNCHER -n ${PACKAGE}/.MainActivity`);

/** Um dedo em "Escolher arquivo": sem toque de gente, o WebView não abre o seletor. */
export async function openPicker() {
  await canPick();
  const point = await run(`(() => {
    window.file = null;
    const button = ${FIELD};
    button.scrollIntoView({ block: 'center' });
    const { left, top, width, height } = button.getBoundingClientRect();
    return { x: left + width / 2, y: top + height / 2 };
  })()`);
  await send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [point] });
  await send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
  await until('o seletor não abriu', () => !isFront() && /documentsui|DocumentsActivity|PickActivity/i.test(front()), 20_000);
}
function screen() {
  shell('uiautomator dump /data/local/tmp/tela.xml');
  return [...shell('cat /data/local/tmp/tela.xml').matchAll(/<node [^>]*>/g)].map(([node]) => {
    const read = (name) => new RegExp(` ${name}="([^"]*)"`).exec(node)?.[1] ?? '';
    const [left, top, right, bottom] = (read('bounds').match(/\d+/g) ?? [0, 0, 0, 0]).map(Number);
    return { text: read('text'), label: read('content-desc'), x: (left + right) >> 1, y: (top + bottom) >> 1 };
  });
}
async function tap(pattern) {
  let tries = 0;
  let last;
  const [, high] = shell('wm size').match(/(\d+)x(\d+)/).map(Number).slice(1);
  const node = await until(`o seletor não mostra ${pattern}`, () => {
    const all = screen();
    const found = all.findLast(({ text, label }) => pattern.test(text) || pattern.test(label));
    // De pé, os botões do Android cobrem o fim da lista, e o toque cairia neles.
    if (found && all[0].y > all[0].x && found.y > high - 150) {
      // A lista já acabou: na grade, o desenho do arquivo fica acima do nome.
      if (last === found.y) return { ...found, y: high - 250 };
      last = found.y;
      shell('input swipe 900 1500 900 900 300');
      return null;
    }
    // Com a tela deitada, o arquivo fica abaixo do que se vê.
    if (!found && (tries += 1) % 3 === 0) shell('input swipe 900 800 900 300 300');
    return found;
  }, 30_000).catch((error) => {
    console.log(`  na tela: ${screen().map(({ text, label }) => text || label).filter(Boolean).join(' | ')}`);
    throw error;
  });
  shell(`input tap ${node.x} ${node.y}`);
  await sleep(700);
}
/** Vai pelo menu ao lugar pedido e toca no arquivo, que pode aparecer sem o final do nome. */
export async function pick(name, place = /^Downloads?$/) {
  await sleep(1_500);
  await tap(/^(Show roots|Mostrar raízes)$/i);
  await tap(place);
  const [start, end] = name.split('.');
  const file = new RegExp(`^${start}(\\.${end})?$`);
  await tap(file);
  // O seletor às vezes perde o toque, com a lista ainda chegando.
  await sleep(3_000);
  if (!isFront() && screen().some(({ text }) => file.test(text))) await tap(file);
}
/** O arquivo que a página recebeu é o escolhido, inteiro. */
export async function isChosen(name) {
  const found = await until('a página não recebeu o arquivo', () => run('window.file && { name: file.name, size: file.size, type: file.type }'), 20_000);
  if (found.name !== name || found.size !== sizeOf(name)) throw new Error(`a página recebeu ${JSON.stringify(found)}, e o arquivo tem ${sizeOf(name)} bytes`);
  return found;
}
export async function choose(name) {
  await openPicker();
  await pick(name);
  return isChosen(name);
}
/** Volta do seletor sem escolher. Devolve quantos toques levou. */
export async function giveUp() {
  let taps = 0;
  while (!isFront() && taps < 5) {
    back();
    taps += 1;
    await sleep(1_500);
  }
  if (!isFront()) throw new Error('o Voltar não trouxe o aplicativo de volta');
  return taps;
}
