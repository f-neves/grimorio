// Escolher um arquivo de dentro do WebView e mandá-lo ao banco em pedaços: o que a tela de
// importar backup vai usar. Ainda não há tela: o campo de arquivo é posto na página pelo roteiro.
//
//   node tools/ci/app-picker.mjs <novo.apk> <pasta de saída>
//
// Mede e conta o que acontece. Só reprova o que a importação não pode ter: arquivo trocado ou
// cortado, tela perdida ou aplicativo caído.
import { execFileSync } from 'node:child_process';
import { readFileSync, rmSync, statSync, mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { sleep } from './chrome.mjs';
import * as device from './app-device.mjs';

const { PACKAGE, adb, ask, back, pid, prove, root, run, send, shell, shot, start, stop, until } = device;
const [apk, out] = process.argv.slice(2);
if (!out) {
  console.log('::error::uso: app-picker.mjs <novo.apk> <pasta de saída>');
  process.exit(2);
}
const SCHEMA = new URL('../../crates/grimorio-store/tests/backup-antigo/esquema.sql', import.meta.url);
const FOLDER = `/data/data/${PACKAGE}/backup-que-chega`;
const NAME = 'mtgdecks-ensaio.db';
const work = mkdtempSync(join(tmpdir(), 'seletor-'));
process.on('exit', () => rmSync(work, { recursive: true, force: true }));
const file = join(work, NAME);
let size = 0;

const count = (most, sql) => `WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ${most}) ${sql} FROM n;`;
const FILL = `
  PRAGMA user_version = 31;
  INSERT INTO decks (id, name, created_at) VALUES (1, 'Um', 1), (2, 'Dois', 1);
  ${count(100, `INSERT INTO deck_cards (deck_id, name, scryfall_id, quantity, added_at)
    SELECT 1 + i % 2, 'Carta ' || i, printf('%08d-0000-4000-8000-000000000000', i), 1, 5`)}
  ${count(5000, `INSERT INTO collection (name, match_key, scryfall_id, quantity, added_at)
    SELECT 'Carta ' || i, i, printf('%08d-0000-4000-8000-000000000000', i), 2, 5`)}
  ${count(70_000, `INSERT INTO card_index (oracle_id, english_name, scryfall_id, oracle_text, updated_at)
    SELECT printf('%08d-0000-4000-9000-000000000000', i), 'Carta ' || i,
      printf('%08d-0000-4000-8000-000000000000', i), printf('%.1400c', 'a'), 1`)}`;

const note = (text) => console.log(`  ${text}`);
const front = () => shell('dumpsys activity activities | grep -m1 ResumedActivity');
const isFront = () => front().includes(PACKAGE);

// --- A página ---

/** Põe o campo na página, e o que manda o arquivo ao banco, 1 MB por vez. */
async function plant(accept = '') {
  // A depuração da rede guardaria os pedaços na página, e a memória medida seria a dela.
  await send('Network.disable');
  await run(`(() => {
    document.querySelector('#ensaio')?.remove();
    const input = Object.assign(document.createElement('input'), { type: 'file', id: 'ensaio' });
    if (${JSON.stringify(accept)}) input.accept = ${JSON.stringify(accept)};
    window.mark = true;
    window.chosen = null;
    window.gaveUp = 0;
    input.addEventListener('change', () => { const [file] = input.files; window.file = file; window.chosen = file ? { name: file.name, size: file.size, type: file.type } : 'nenhum'; });
    input.addEventListener('cancel', () => { window.gaveUp += 1; });
    document.body.append(input);
    const call = async (what) => {
      const answer = JSON.parse(await __TAURI_INTERNALS__.invoke('store_call', { call: JSON.stringify({ Backup: what }) }));
      if (!('Ok' in answer)) throw new Error('o banco recusou: ' + JSON.stringify(answer));
      return answer.Ok;
    };
    const base64 = (blob) => new Promise((ok, no) => {
      const reader = new FileReader();
      reader.onload = () => ok(reader.result.slice(reader.result.indexOf(',') + 1));
      reader.onerror = () => no(reader.error);
      reader.readAsDataURL(blob);
    });
    window.upload = () => {
      const job = window.job = { sent: 0, done: false, error: null, longest: 0 };
      (async () => {
        const { file } = window;
        await call({ begin: { bytes: file.size } });
        for (let at = 0; at < file.size; at += 1048576) {
          const begin = performance.now();
          const part = await base64(file.slice(at, at + 1048576));
          await call({ append: { at, part } });
          job.sent = Math.min(at + 1048576, file.size);
          job.longest = Math.max(job.longest, performance.now() - begin);
        }
        job.done = true;
      })().catch((error) => { job.error = String(error); });
      return true;
    };
    return true;
  })()`);
}
/** O toque no campo tem de ser de gente, ou o WebView não abre o seletor. */
async function openPicker() {
  await run('(window.chosen = null, true)');
  await send('Runtime.evaluate', { expression: `document.querySelector('#ensaio').click()`, userGesture: true });
  await until('o seletor não abriu', () => !isFront() && /documentsui|DocumentsActivity|PickActivity/i.test(front()), 20_000);
}
const chosen = (timeout = 20_000) => until('a página não recebeu o arquivo', () => run('window.chosen'), timeout);

// --- O seletor, que é de outro aplicativo ---

function screen() {
  shell('uiautomator dump /data/local/tmp/tela.xml');
  return [...shell('cat /data/local/tmp/tela.xml').matchAll(/<node [^>]*>/g)].map(([node]) => {
    const read = (name) => new RegExp(` ${name}="([^"]*)"`).exec(node)?.[1] ?? '';
    const [left, top, right, bottom] = (read('bounds').match(/\d+/g) ?? [0, 0, 0, 0]).map(Number);
    return { text: read('text'), label: read('content-desc'), x: (left + right) >> 1, y: (top + bottom) >> 1 };
  });
}
const see = (pattern) => screen().findLast(({ text, label }) => pattern.test(text) || pattern.test(label));
async function tap(pattern, timeout = 30_000) {
  let tries = 0;
  const node = await until(`o seletor não mostra ${pattern}`, () => {
    const found = see(pattern);
    // Com a tela deitada, o arquivo fica abaixo do que se vê.
    if (!found && (tries += 1) % 3 === 0) shell('input swipe 900 800 900 300 300');
    return found;
  }, timeout).catch((error) => {
    note(`na tela: ${screen().map(({ text, label }) => text || label).filter(Boolean).join(' | ')}`);
    throw error;
  });
  shell(`input tap ${node.x} ${node.y}`);
  await sleep(700);
}
/** Vai à raiz pedida pelo menu e toca no arquivo. */
async function pick(rootName, name) {
  await sleep(1_500);
  await tap(/^(Show roots|Mostrar raízes)$/i);
  await tap(rootName);
  await tap(name);
}
const DOWNLOADS = /^Downloads?$/;
const FILE = /^mtgdecks-ensaio(\.db)?$/;

// --- Medidas ---

function processes() {
  const page = root('ps -A -o PID,NAME').split('\n').find((line) => /sandboxed_process/.test(line));
  if (!page) throw new Error('não achei o processo da página');
  return { aplicativo: pid(), página: page.trim().split(/\s+/)[0] };
}
function memory(id) {
  const status = root(`cat /proc/${id}/status`);
  const read = (name) => Math.round(Number(new RegExp(`${name}:\\s+(\\d+)`).exec(status)?.[1]) / 1024);
  return { now: read('VmRSS'), peak: read('VmHWM') };
}
const job = () => run('window.job');
async function uploaded(timeout = 180_000) {
  const end = await until('o envio não acabou', async () => {
    const now = await job();
    return (now.done || now.error) && now;
  }, timeout);
  if (end.error) throw new Error(`o envio parou em ${end.sent}: ${end.error}`);
  return end;
}
const left = () => root(`ls -A ${FOLDER} 2>/dev/null || true`);
/** O banco confere e lê o arquivo: se chegou cortado ou trocado, recusa. */
async function finish() {
  const text = JSON.stringify(JSON.stringify({ Backup: { finish: { attempt: crypto.randomUUID(), choice: 'Everything', confirmation: null } } }));
  await run(`(window.finished = null, __TAURI_INTERNALS__.invoke('store_call', { call: ${text} }).then((answer) => { window.finished = answer; }, (error) => { window.finished = JSON.stringify({ Err: String(error) }); }), true)`);
  return JSON.parse(await until('o banco não acabou de ler', () => run('window.finished'), 120_000));
}
/** O banco lê o arquivo inteiro, com o que o roteiro pôs nele, e nada fica no aparelho. */
async function wasRead() {
  const answer = await finish();
  const done = answer.Ok?.Done?.summary;
  // Do segundo envio em diante, o banco lê o arquivo e pergunta antes de importar de novo.
  const again = answer.Ok?.Ask?.new;
  const [decks, lines] = done ? [done.decks.length, done.collection_lines] : [again?.decks, again?.collection_lines];
  if (again) await run(`(__TAURI_INTERNALS__.invoke('store_call', { call: '{"Backup":{"cancel":{}}}' }))`);
  if (decks !== 2 || lines !== 5000) throw new Error(`o banco respondeu ${JSON.stringify(answer).slice(0, 400)}`);
  if (left()) throw new Error(`ficou no aparelho: ${left()}`);
}
const rotate = (to) => shell(`settings put system accelerometer_rotation 0; settings put system user_rotation ${to}`);
const isSame = () => run('window.mark === true');
const reopen = () => shell(`am start -W -a android.intent.action.MAIN -c android.intent.category.LAUNCHER -n ${PACKAGE}/.MainActivity`);
async function restart() {
  await stop();
  await start();
  await plant();
}
/** O arquivo grande chegou à página com o nome e o tamanho dele. */
async function isChosen() {
  const found = await chosen();
  if (found.name !== NAME || found.size !== size) throw new Error(`a página recebeu ${JSON.stringify(found)}, e o arquivo tem ${size} bytes`);
  return found;
}
/** Escolhe o arquivo grande, de novo, na página de agora. */
async function choose() {
  await openPicker();
  await pick(DOWNLOADS, FILE);
  return isChosen();
}

await prove(out, {
  'instala, e põe um arquivo de 150 MB em Downloads': async () => {
    const db = new DatabaseSync(file);
    db.exec(readFileSync(SCHEMA, 'utf8'));
    db.exec(FILL);
    db.close();
    ({ size } = statSync(file));
    // Logo depois de ligar, o Android ainda não deixa escrever em Downloads.
    adb('push', file, `/data/local/tmp/${NAME}`);
    await until('não consegui pôr o arquivo em Downloads', () => shell(`cp /data/local/tmp/${NAME} /sdcard/Download/${NAME} 2>&1 && echo feito`).endsWith('feito'), 90_000);
    shell(`rm /data/local/tmp/${NAME}`);
    shell(`content call --uri content://media --method scan_volume --arg external_primary`);
    execFileSync('bash', ['tools/ci/nuvem/build.sh', join(work, 'nuvem.apk')], { stdio: 'inherit' });
    for (const path of [apk, join(work, 'nuvem.apk')]) {
      const answer = device.install(path);
      if (!/Success/.test(answer)) throw new Error(answer);
    }
    await start();
    await plant();
    return `${Math.round(size / 1e6)} MB`;
  },
  'o seletor abre e devolve o .db de Downloads': async () => {
    await openPicker();
    await sleep(2_000);
    await shot('seletor');
    await pick(DOWNLOADS, FILE);
    const found = await isChosen();
    if (!(await isSame())) throw new Error('a página recarregou');
    return JSON.stringify(found);
  },
  'o Voltar no seletor desiste, e dá para escolher de novo': async () => {
    await plant();
    await openPicker();
    let taps = 0;
    while (!isFront() && taps < 5) {
      back();
      taps += 1;
      await sleep(1_500);
    }
    if (!isFront()) throw new Error('o Voltar não trouxe o aplicativo de volta');
    if (!(await isSame())) throw new Error('a página recarregou');
    const state = await run('({ chosen: window.chosen, gaveUp: window.gaveUp })');
    if (state.chosen) throw new Error(`veio arquivo: ${JSON.stringify(state)}`);
    await choose();
    return `${taps} toques; o evento de desistência veio ${state.gaveUp} vez(es)`;
  },
  'girar durante a escolha': async () => {
    await plant();
    await openPicker();
    rotate(1);
    await sleep(3_000);
    try {
      await pick(DOWNLOADS, FILE);
      const found = await isChosen();
      if (!(await isSame())) throw new Error('a página recarregou');
      return JSON.stringify(found);
    } finally {
      rotate(0);
      await sleep(2_000);
    }
  },
  'ir para a tela inicial durante a escolha, e voltar pelo ícone': async () => {
    await plant();
    await openPicker();
    shell('input keyevent HOME');
    await sleep(2_000);
    reopen();
    await sleep(2_000);
    const isPickerOpen = !isFront();
    if (isPickerOpen) {
      await pick(DOWNLOADS, FILE);
      await isChosen();
    }
    if (!(await isSame())) throw new Error('a página recarregou');
    const state = await run('({ chosen: window.chosen, gaveUp: window.gaveUp })');
    if (!isPickerOpen) await choose();
    return `${isPickerOpen ? 'o seletor continuava aberto' : 'o seletor fechou'}: ${JSON.stringify(state)}`;
  },
  'o Android encerra o aplicativo durante a escolha': async () => {
    await plant();
    await openPicker();
    // O Android só guarda o estado da tela depois de o seletor a cobrir.
    await sleep(3_000);
    const before = pid();
    root(`kill -9 ${before}`);
    await sleep(1_500);
    await pick(DOWNLOADS, FILE);
    await until('o aplicativo não voltou', () => isFront() && pid() && pid() !== before, 30_000);
    await sleep(3_000);
    await shot('depois-de-encerrado');
    // Religa a depuração ao processo novo.
    await stop();
    await start();
    await plant();
    await choose();
    return 'o aplicativo reabre sem o arquivo, e a escolha seguinte funciona';
  },
  'manda os 150 MB em pedaços, e o banco os lê': async () => {
    await restart();
    await choose();
    const ids = processes();
    const before = {};
    for (const [name, id] of Object.entries(ids)) {
      root(`echo 5 > /proc/${id}/clear_refs`);
      before[name] = memory(id);
    }
    const begin = Date.now();
    await run('window.upload()');
    const { longest } = await uploaded();
    const sent = Date.now() - begin;
    const notes = Object.entries(ids).map(([name, id]) => {
      const { now, peak } = memory(id);
      return `${name}: ${before[name].now} MB antes, pico ${peak}, ${now} depois`;
    });
    const grown = Object.entries(ids).map(([name, id]) => memory(id).peak - before[name].now);
    await wasRead();
    if (Math.max(...grown) > 140) throw new Error(`a memória cresceu ${grown.join(' e ')} MB: ${notes.join('. ')}`);
    return `${(sent / 1000).toFixed(1)} s, o pedaço mais demorado ${Math.round(longest)} ms. ${notes.join('. ')}`;
  },
  'girar e ir para outro aplicativo no meio do envio': async () => {
    await restart();
    await choose();
    await run('window.upload()');
    await until('o envio não começou', async () => (await job()).sent > 5e6);
    rotate(1);
    await sleep(1_500);
    rotate(0);
    shell('input keyevent HOME');
    await sleep(500);
    const gone = (await job()).sent;
    await sleep(5_000);
    const later = (await job()).sent;
    reopen();
    if (!(await isSame())) throw new Error('a página recarregou');
    await uploaded();
    await wasRead();
    return `fora da tela, foi de ${Math.round(gone / 1e6)} a ${Math.round(later / 1e6)} MB em 5 s; de volta, terminou, e o banco leu`;
  },
  'o Voltar no meio do envio, em Decks': async () => {
    await restart();
    await choose();
    await run('window.upload()');
    await until('o envio não começou', async () => (await job()).sent > 5e6);
    back();
    await sleep(2_000);
    const isAway = !isFront();
    reopen();
    if (!(await isSame())) throw new Error('a página recarregou');
    await uploaded();
    await wasRead();
    return `${isAway ? 'saiu da tela' : 'ficou na tela'}, o envio terminou, e o banco leu`;
  },
  'o Android destrói a atividade no meio do envio': async () => {
    await restart();
    await choose();
    await run('window.upload()');
    await until('o envio não começou', async () => (await job()).sent > 5e6);
    const before = pid();
    // O mesmo que tirar o aplicativo da lista de recentes. O comando às vezes não volta, ou não tira.
    const task = /MainActivity t(\d+)/.exec(front())?.[1];
    if (!task) throw new Error('não achei a tarefa do aplicativo');
    const hasTask = () => shell('dumpsys activity activities').includes(`${PACKAGE}/.MainActivity t${task}`);
    await until('o Android não encerrou o aplicativo tirado dos recentes (não é defeito dele)', async () => {
      if (hasTask()) shell(`timeout 8 am stack remove ${task} || true`);
      await sleep(1_000);
      return pid() !== before;
    }, 40_000);
    await device.settle();
    const kept = left();
    await start();
    if (left()) throw new Error(`reaberto, ficou no aparelho: ${left()}`);
    return kept ? 'o pedaço que chegou ficou no aparelho, e sumiu ao abrir' : 'nada ficou no aparelho';
  },
  'arquivo que sumiu ou mudou entre a escolha e o envio': async () => {
    const said = [];
    for (const [what, change] of [['mudou', `echo x >> /sdcard/Download/${NAME}`], ['sumiu', `rm /sdcard/Download/${NAME}`]]) {
      await restart();
      await choose();
      shell(change);
      if (what === 'mudou') size += 2;
      await run('window.upload()');
      const end = await until('o envio nem acabou nem falhou', async () => {
        const now = await job();
        return (now.done || now.error) && now;
      }, 120_000);
      if (!/NotReadableError|NotFoundError/.test(end.error)) throw new Error(`o arquivo ${what}, e o envio ${end.error ?? 'terminou como se nada fosse'}`);
      said.push(`${what}: ${end.error}`);
    }
    size = statSync(file).size;
    adb('push', file, `/data/local/tmp/${NAME}`);
    shell(`cp /data/local/tmp/${NAME} /sdcard/Download/${NAME}`);
    return said.join('; ');
  },
  'provedor que não tem o arquivo no aparelho': async () => {
    const said = [];
    for (const name of ['guardado.db', 'baixado.db', 'cano.db', 'cano-sem-tamanho.db']) {
      await restart();
      await openPicker();
      await pick(/^Nuvem de ensaio$/, new RegExp(`^${name.replace('.', '\\.')}$`));
      const begin = Date.now();
      const found = await chosen(60_000).catch((error) => ({ error: error.message }));
      const wait = ((Date.now() - begin) / 1000).toFixed(1);
      if (found.error) {
        if (name === 'guardado.db') throw new Error(`${name}: ${found.error}`);
        said.push(`${name}: ${found.error}`);
        continue;
      }
      // Confere cada byte com a conta do provedor.
      const read = await run(`await (async () => {
        const { file } = window;
        let right = 0;
        const begin = performance.now();
        try {
          for (let at = 0; at < file.size; at += 1048576) {
            const part = new Uint8Array(await file.slice(at, at + 1048576).arrayBuffer());
            for (let i = 0; i < part.length; i += 1) if (part[i] !== (((at + i) * 31 + ((at + i) >> 12)) & 255)) return 'byte trocado em ' + (at + i);
            right += part.length;
          }
          return right + ' bytes certos em ' + Math.round(performance.now() - begin) + ' ms';
        } catch (error) { return right + ' bytes certos, e depois ' + error; }
      })()`).catch((error) => error.message);
      // Lido do começo ao fim, sem passar pela página, como a casca poderia fazer.
      const direct = root(`content read --uri content://ensaio.nuvem/document/${name} | wc -c`);
      said.push(`${name}: chegou à página em ${wait} s, com ${JSON.stringify(found)}; ${read}. Lido direto do provedor: ${direct} bytes`);
      if (/byte trocado/.test(read)) throw new Error(said.at(-1));
      // O que baixa uma vez e guarda é o único que tem de funcionar.
      if (name === 'guardado.db' && (found.size !== 20_971_520 || !read.startsWith('20971520 bytes certos em '))) throw new Error(said.at(-1));
    }
    note(said.join('\n  '));
    return `aberturas no provedor: ${shell('logcat -d -s Nuvem').split('\n').filter((line) => /abriu/.test(line)).length}`;
  },
  'o que pedir no accept': async () => {
    const said = [];
    for (const accept of ['application/octet-stream', '.db,application/octet-stream', '.db']) {
      await restart();
      await plant(accept);
      const found = await choose().catch((error) => { throw new Error(`com accept "${accept}": ${error.message}`); });
      said.push(`${accept}: entrega ${JSON.stringify(found)}`);
      note(said.at(-1));
    }
    return said.join('; ');
  },
});
