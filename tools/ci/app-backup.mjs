// A importação de um backup do tamanho dos de verdade, no Android: tempo, memória, falta de
// espaço e o arquivo que não pode ficar no aparelho. Ainda não há tela: fala com o banco pela
// página.
//
//   node tools/ci/app-backup.mjs <novo.apk> <pasta de saída>
//
// O arquivo é inventado e feito na hora, fora da pasta de saída, que o workflow guarda. O
// tempo e a memória são os do emulador, e não os de um celular.
import { closeSync, mkdtempSync, openSync, readFileSync, readSync, rmSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import * as device from './app-device.mjs';

const { PACKAGE, pid, prove, root, run, start, stop, until } = device;
const [apk, out] = process.argv.slice(2);
if (!out) {
  console.log('::error::uso: app-backup.mjs <novo.apk> <pasta de saída>');
  process.exit(2);
}
const SCHEMA = new URL('../../crates/grimorio-store/tests/backup-antigo/esquema.sql', import.meta.url);
const DATA = `/data/data/${PACKAGE}`;
const FOLDER = `${DATA}/backup-que-chega`;
const FILLER = '/data/local/tmp/enchimento';
const PART = 1024 * 1024;
/** Uma cópia do arquivo não caberia nisto, em MB. */
const MOST_MEMORY = 100;

const work = mkdtempSync(join(tmpdir(), 'backup-'));
process.on('exit', () => rmSync(work, { recursive: true, force: true }));
const file = join(work, 'a.db');
let size = 0;

const count = (most, sql) =>
  `WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ${most}) ${sql} FROM n;`;
// O catálogo ocupa quase tudo, como no aplicativo antigo com dois decks.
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

/** A chamada ao banco, pela ligação da página. */
const call = (what) => `__TAURI_INTERNALS__.invoke('store_call', { call: ${JSON.stringify(JSON.stringify(what))} })`;
const ask = async (what) => JSON.parse(await run(`await ${call(what)}`));
async function backup(what) {
  const answer = await ask({ Backup: what });
  if (!('Ok' in answer)) throw new Error(`o banco recusou: ${JSON.stringify(answer)}`);
  return answer.Ok;
}
/** Manda o começo do arquivo, ou ele inteiro. */
async function upload(most = Infinity) {
  await backup({ begin: { bytes: size } });
  const input = openSync(file, 'r');
  try {
    const part = Buffer.alloc(PART);
    for (let sent = 0; sent < most; sent += 1) {
      const read = readSync(input, part, 0, PART, null);
      if (!read) break;
      await backup({ append: { at: sent * PART, part: part.toString('base64', 0, read) } });
    }
  } finally {
    closeSync(input);
  }
}
/** O `finish` pode demorar mais do que uma chamada à página espera: consulta até acabar. */
async function finish() {
  const what = call({ Backup: { finish: { choice: 'Everything', confirmation: null } } });
  await run(`(window.finished = null, ${what}.then((answer) => { window.finished = answer; }, (error) => { window.finished = JSON.stringify({ Err: String(error) }); }), true)`);
  const answer = JSON.parse(await until('o banco não acabou de ler o backup', () => run('window.finished'), 300_000));
  if (!answer.Ok?.Done) throw new Error(`o backup não entrou: ${JSON.stringify(answer).slice(0, 500)}`);
  return answer.Ok.Done.summary;
}

/** Como a tela fará: a página lê cada pedaço, passa a base64, manda e espera a resposta. */
async function uploadFromPage() {
  await backup({ begin: { bytes: size } });
  await run(`(window.sent = null, (async () => {
    for (let at = 0; at < ${size}; at += ${PART}) {
      const bytes = new Uint8Array(Math.min(${PART}, ${size} - at)).fill(at / ${PART});
      const part = await new Promise((ok, fail) => {
        const reader = new FileReader();
        reader.onload = () => ok(reader.result.slice(reader.result.indexOf(',') + 1));
        reader.onerror = () => fail(reader.error);
        reader.readAsDataURL(new Blob([bytes]));
      });
      const answer = await __TAURI_INTERNALS__.invoke('store_call', { call: JSON.stringify({ Backup: { append: { at, part } } }) });
      if (!('Ok' in JSON.parse(answer))) throw new Error(answer);
    }
  })().then(() => { window.sent = 'ok'; }, (error) => { window.sent = String(error); }), true)`);
  const sent = await until('o envio não acabou', () => run('window.sent'), 300_000);
  if (sent !== 'ok') throw new Error(`o envio falhou: ${sent}`);
}
async function reload() {
  await run('window.isOld = true');
  await device.send('Page.reload');
  await until('a página não recarregou', async () => (await run('!window.isOld')) && (await device.isReady()));
}

const left = () => root(`ls -A ${FOLDER} 2>/dev/null || true`);
function isClean() {
  const names = left();
  if (names) throw new Error(`ficou no aparelho: ${names}`);
}

/** O processo do aplicativo e o que desenha a página, por onde o base64 também passa. */
function processes() {
  const page = root('ps -A -o PID,NAME').split('\n').find((line) => /sandboxed_process/.test(line));
  if (!page) throw new Error('não achei o processo da página');
  return { aplicativo: pid(), página: page.trim().split(/\s+/)[0] };
}
/** Memória de agora e o pico, em MB. */
function memory(id) {
  const status = root(`cat /proc/${id}/status`);
  const read = (name) => Math.round(Number(new RegExp(`${name}:\\s+(\\d+)`).exec(status)?.[1]) / 1024);
  const [now, peak] = [read('VmRSS'), read('VmHWM')];
  if (!now || !peak) throw new Error(`não li a memória do processo ${id}`);
  return { now, peak };
}
/** Um envio inteiro num aplicativo recém-aberto, sem importar: a memória da página, em MB. */
async function measure({ isReloaded, isWatched, send }) {
  await stop();
  await start();
  if (isReloaded) {
    await upload(20);
    await reload();
  }
  // A depuração da rede guarda o corpo dos pedidos, que aqui são os pedaços.
  if (!isWatched) await device.send('Network.disable');
  const { página: id } = processes();
  root(`echo 5 > /proc/${id}/clear_refs`);
  const before = memory(id).now;
  await send();
  const { now, peak } = memory(id);
  await device.send('HeapProfiler.collectGarbage');
  const kept = memory(id).now;
  await backup({ cancel: {} });
  return `${before} antes, pico ${peak}, ${now} no fim, ${kept} depois da coleta`;
}
const seconds = (since) => `${((Date.now() - since) / 1000).toFixed(1)} s`;

await prove(out, {
  'instala do zero': async () => {
    const db = new DatabaseSync(file);
    db.exec(readFileSync(SCHEMA, 'utf8'));
    db.exec(FILL);
    db.close();
    ({ size } = statSync(file));
    if (size < 140_000_000) throw new Error(`o arquivo inventado saiu com ${size} bytes`);
    const answer = device.install(apk);
    if (!/Success/.test(answer)) throw new Error(answer);
    await start();
    return `arquivo inventado de ${Math.round(size / 1e6)} MB`;
  },
  'encerrado no meio do envio: o arquivo some ao abrir': async () => {
    await upload(20);
    await stop();
    // Sem isto, o passo passaria mesmo que o envio não gravasse nada.
    if (!left()) throw new Error('o envio não deixou arquivo: a prova não prova nada');
    await start();
    // A página aparece depois de o banco abrir.
    isClean();
  },
  'página recarregada no meio do envio: o arquivo some': async () => {
    await upload(20);
    if (!left()) throw new Error('o envio não deixou arquivo: a prova não prova nada');
    const before = pid();
    await reload();
    // Se o aplicativo tivesse reaberto, quem limparia seria a abertura do banco.
    if (pid() !== before) throw new Error('o aplicativo não é mais o mesmo');
    isClean();
  },
  'a conferência acusa um arquivo esquecido': () => {
    root(`touch ${FOLDER}/sobra`);
    let found = '';
    try {
      isClean();
    } catch (error) {
      found = error.message;
    } finally {
      root(`rm ${FOLDER}/sobra`);
    }
    if (!found.includes('sobra')) throw new Error('não acusou');
  },
  'sem espaço: avisa antes de receber': async () => {
    const free = Number(root('df -k /data').split('\n').at(-1).trim().split(/\s+/)[3]);
    try {
      // Deixa 100 MB, menos do que o arquivo pede.
      root(`fallocate -l ${(free - 100 * 1024) * 1024} ${FILLER}`);
      const answer = await ask({ Backup: { begin: { bytes: size } } });
      if (!/não há espaço livre/.test(answer.Err?.Invalid)) throw new Error(`respondeu ${JSON.stringify(answer)}`);
      isClean();
    } finally {
      root(`rm -f ${FILLER}`);
    }
    return `havia ${Math.round(free / 1024)} MB livres`;
  },
  'importa o backup inteiro': async () => {
    const ids = processes();
    const before = {};
    for (const [name, id] of Object.entries(ids)) {
      // Zera o pico, para ele ser o da importação.
      root(`echo 5 > /proc/${id}/clear_refs`);
      before[name] = memory(id);
    }
    const start = Date.now();
    await upload();
    const sent = seconds(start);
    const reading = Date.now();
    const { decks, collection_lines: lines } = await finish();
    const read = seconds(reading);
    const notes = Object.entries(ids).map(([name, id]) => {
      const { now, peak } = memory(id);
      return `${name}: ${before[name].now} MB antes, pico ${peak}, ${now} depois`;
    });
    if (decks.length !== 2 || lines !== 5000) throw new Error(`entraram ${decks.length} decks e ${lines} linhas`);
    isClean();
    const grown = memory(ids.aplicativo).peak - before.aplicativo.now;
    const note = `enviar ${sent}, ler e gravar ${read}. ${notes.join('. ')}`;
    if (grown > MOST_MEMORY) throw new Error(`a memória cresceu ${grown} MB. ${note}`);
    return note;
  },
  'memória da página, por jeito de enviar': async () => {
    const ways = {
      'pela depuração': { isWatched: true, send: upload },
      'pela depuração, recarregada': { isWatched: true, isReloaded: true, send: upload },
      'pela depuração, sem vigiar a rede': { send: upload },
      'como a tela fará': { send: uploadFromPage },
      'como a tela fará, recarregada': { isReloaded: true, send: uploadFromPage },
      'como a tela fará, com a rede vigiada': { isWatched: true, send: uploadFromPage },
    };
    const notes = [];
    for (const [name, way] of Object.entries(ways)) notes.push(`${name}: ${await measure(way)}`);
    return `\n  ${notes.join('\n  ')}`;
  },
  'reaberto, os decks estão lá': async () => {
    await stop();
    await start();
    const names = (await device.ask({ list: {} })).map(({ name }) => name).sort().join(', ');
    if (names !== 'Dois, Um') throw new Error(`o banco tem "${names}"`);
    isClean();
  },
});
