// Só para o diagnóstico da trava ao recarregar: node tools/ci/trava.mjs <dist> <minutos> [variantes]
import { mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { readFile, readdir } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { cpSync } from 'node:fs';
import { launch, openTab, serve, sleep } from './chrome.mjs';

const ANSWERS = new URL('../../crates/grimorio-scryfall/tests/respostas/', import.meta.url);
const SCHEMA = new URL('../../crates/grimorio-store/tests/backup-antigo/esquema.sql', import.meta.url);

const files = (await readdir(ANSWERS)).filter((file) => file.endsWith('.json'));
const answers = await Promise.all(
  files.map(async (file) => JSON.parse(await readFile(new URL(file, ANSWERS), 'utf8'))),
);
const cards = answers.flatMap(({ body }) => body.data ?? []);
const idOf = (name) => cards.find((card) => card.name === name && card.lang === 'en').id;

const work = mkdtempSync(join(tmpdir(), 'backup-'));
process.on('exit', () => rmSync(work, { recursive: true, force: true }));
const wrong = join(work, 'lista.txt');
writeFileSync(wrong, '4 Opt\n');
/** Um backup inventado, com as linhas dadas. */
function backup(name, rows) {
  const path = join(work, name);
  const db = new DatabaseSync(path);
  db.exec(readFileSync(SCHEMA, 'utf8'));
  db.exec(`PRAGMA user_version = 31; ${rows}`);
  db.close();
  console.log(`${name}: ${(statSync(path).size / 1024 / 1024).toFixed(1)} MB`);
  return path;
}
const count = (most, sql) =>
  `WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ${most}) ${sql} FROM n;`;
// O catálogo não entra, e no aplicativo antigo ocupa quase tudo.
const catalog = (most) => count(most, `INSERT INTO card_index (oracle_id, english_name, oracle_text, updated_at)
  SELECT 'o' || i, 'Carta ' || i, printf('%.1400c', 'a'), 1`);
const file = backup('mtgdecks-backup-inventado.db', `
  INSERT INTO decks (id, name, created_at) VALUES (1, 'Azul', 2), (2, 'Outro', 1);
  INSERT INTO deck_cards (deck_id, name, scryfall_id, quantity, added_at, tags, tags_src) VALUES
    (1, 'Opt', '${idOf('Opt')}', 4, 5, '["u:minha-remocao"]', 'manual'),
    (1, 'Cancel', '${idOf('Cancel')}', 2, 5, '["ramp"]', 'auto'),
    (1, 'Carta de casa', NULL, 1, 5, NULL, NULL),
    (2, 'Opt', '${idOf('Opt')}', 1, 5, NULL, NULL);
  INSERT INTO collection (name, match_key, scryfall_id, quantity, added_at) VALUES
    ('Opt', 'opt', '${idOf('Opt')}', 3, 5);
  ${catalog(2000)}`);
const big = backup('mtgdecks-backup-grande.db', `
  INSERT INTO decks (id, name, created_at) VALUES (1, 'Grande', 2), (2, 'Maior', 1);
  ${count(100, `INSERT INTO deck_cards (deck_id, name, scryfall_id, quantity, added_at)
    SELECT 1 + i % 2, 'Carta ' || i, printf('%08d-0000-4000-8000-000000000000', i), 1, 5`)}
  ${count(5000, `INSERT INTO collection (name, match_key, scryfall_id, quantity, added_at)
    SELECT 'Carta ' || i, i, printf('%08d-0000-4000-8000-000000000000', i), 2, 5`)}
  ${catalog(70_000)}`);

/** Roda na página, no lugar do `fetch` do Scryfall: só conhece as cartas gravadas, pelo id. */
function fakeScryfall(cards) {
  const { fetch } = globalThis;
  globalThis.fetch = async (address, init) => {
    if (!String(address).startsWith('https://api.scryfall.com/')) return fetch(address, init);
    const identifiers = init?.body ? JSON.parse(init.body).identifiers : [];
    const found = identifiers.map(({ id }) => cards.find((card) => card.id === id));
    const body = { data: found.filter(Boolean), not_found: identifiers.filter((_, at) => !found[at]) };
    return new Response(JSON.stringify(body), { headers: { 'content-type': 'application/json' } });
  };
}

/** Roda na página: o que a prova lê e toca na tela. */
function tools() {
  const text = (node) => node?.textContent.replace(/\s+/g, ' ').trim() ?? '';
  const all = (selector) => [...document.querySelectorAll(selector)];
  globalThis.ui = {
    text,
    button: (label) => all('dialog[open] button').find((button) => text(button) === label),
    // O maior arquivo da pasta em que o backup chega.
    arriving: async () => {
      const largest = async (folder) => {
        let most = 0;
        for await (const entry of folder.values()) {
          const size = entry.kind === 'file' ? (await entry.getFile()).size : await largest(entry);
          most = Math.max(most, size);
        }
        return most;
      };
      const root = await navigator.storage.getDirectory();
      return largest(await root.getDirectoryHandle('grimorio-backup'));
    },
    step: () => all('dialog[open] .backup-step :is(p, li, h3)').map(text).filter(Boolean).join('\n'),
    problem: () => text(document.querySelector('dialog[open] .check-failed')),
    decks: () => all('[data-deck-name]').map(text).sort().join(', '),
    deck: () =>
      all('.deck-cards .card-row')
        .map((row) => `${text(row.querySelector('.card-quantity')) || '1'} ${text(row.querySelector('.card-name'))}`)
        .sort()
        .join(', '),
    groups: () => all('.deck-cards .rule-label').map(text).join(', '),
  };
}

const script = `(${fakeScryfall})(${JSON.stringify(cards)}); (${tools})();`;

const [, , given, minutes, wanted] = process.argv;
const dist = join(work, 'dist');
cpSync(given, dist, { recursive: true });
writeFileSync(join(dist, 'vazia.html'), '<!doctype html><title>vazia</title><h1>vazia</h1>');
// Encerra os workers da página que sai.
const killer = `{ const { Worker } = globalThis; const all = [];
  globalThis.Worker = class extends Worker { constructor(...args) { super(...args); all.push(this); } };
  addEventListener('pagehide', () => all.forEach((worker) => worker.terminate())); }`;
const VARIANTS = {
  grande: { file: big },
  'grande-vazia': { file: big, to: '/vazia.html' },
  'grande-pagehide': { file: big, script: killer },
  'grande-espera': { file: big, rest: 5_000 },
  pequena: { file },
  deck: { isDeck: true },
  parado: { rest: 3_000 },
};
const names = wanted ? wanted.split(',') : Object.keys(VARIANTS);
const tally = Object.fromEntries(names.map((name) => [name, { turns: 0, frozen: 0, slow: 0, broken: 0 }]));
const server = await serve(dist, () => false);
const origin = `http://127.0.0.1:${server.address().port}`;
const row = (label) => `[...document.querySelectorAll('.menu-row')].find((row) => ui.text(row).startsWith('${label}'))`;

/** Vai ao endereço e diz em quantos ms a página nova respondeu com o título, ou null em 12 s. */
async function go(tab, path) {
  await tab.run('globalThis.isOld = true');
  const start = Date.now();
  tab.send('Page.navigate', { url: `${origin}${path}` }, 200_000).catch(() => {});
  while (Date.now() - start < 12_000) {
    const look = `!globalThis.isOld && Boolean(document.querySelector('h1'))`;
    const isThere = await tab.send('Runtime.evaluate', { expression: look }, 4_000).then(({ result }) => result.value, () => false);
    if (isThere) return Date.now() - start;
    await sleep(20);
  }
  return null;
}

async function prepare(tab, { file, isDeck, rest }) {
  if (file) {
    await tab.until('o botão de trazer', row('Trazer meus dados'));
    await tab.run(`${row('Trazer meus dados')}.click()`);
    const input = `document.querySelector('dialog[open] input[type=file]')`;
    await tab.until('a janela', input);
    const { result } = await tab.send('Runtime.evaluate', { expression: input });
    await tab.send('DOM.setFileInputFiles', { files: [file], objectId: result.objectId });
    const bring = `[...document.querySelectorAll('dialog[open] button')].find((button) => ui.text(button).startsWith('Trazer 2 decks'))`;
    for (let turn = 0; turn < 6; turn += 1) if (await tab.until('o arquivo lido', bring).then(() => true, () => false)) break;
    await tab.run(`${bring}.click()`);
    await tab.until('o resumo', `ui.button('Ver meus decks')`);
  } else if (isDeck) {
    await tab.until('o +', `document.querySelector('.fab')`);
    await tab.run(`document.querySelector('.fab').click()`);
    const field = `document.querySelector('dialog[open] input')`;
    await tab.until('a janela do nome', field);
    await tab.run(`{ const input = ${field}; input.value = 'Prova'; input.dispatchEvent(new Event('input', { bubbles: true })); input.form.requestSubmit(); }`);
    await tab.until('a tela do deck', `document.querySelector('[aria-label="Menu do deck"]')`);
  }
  if (rest) await sleep(rest);
}

/** Depois de matar o Chrome: o que o banco diz, aberto de novo no mesmo perfil. */
async function reopened(profile) {
  const browser = launch(profile);
  try {
    const tab = await openTab(browser, `${origin}/`, script);
    await tab.until('os decks depois de reabrir', 'ui.decks()');
    const decks = await tab.run('ui.decks()');
    if ((await go(tab, '/colecao')) === null) return `${decks} | a coleção não abriu`;
    await sleep(2_000);
    return `${decks} | ${await tab.run(`document.body.innerText.replace(/\\s+/g, ' ').slice(0, 300)`)}`;
  } finally {
    browser.chrome.kill('SIGKILL');
    await browser.ended();
  }
}

let shown = 0;
async function turn(name) {
  const variant = VARIANTS[name];
  const profile = mkdtempSync(join(tmpdir(), 'trava-'));
  let browser = launch(profile);
  const count = tally[name];
  try {
    const { product } = await browser.send('Browser.getVersion', {}, undefined, 60_000);
    if (!shown && !count.turns) console.log(product);
    const tab = await openTab(browser, `${origin}${variant.isDeck ? '/' : '/configuracoes'}`, `${variant.script ?? ''};${script}`);
    for (const method of ['Runtime.enable', 'Network.enable']) await tab.send(method);
    await tab.send('Network.setBlockedURLs', { urls: ['*cards.scryfall.io*'] });
    await tab.until('a página', `document.querySelector('h1')`);
    // As que não importam são rápidas: cinco recarregadas por volta.
    for (let again = 0; again < (variant.file ? 1 : 5); again += 1) {
      await prepare(tab, variant);
      count.turns += 1;
      const took = await go(tab, variant.to ?? '/');
      if (took !== null) {
        if (took > 3_000) { count.slow += 1; console.log(`LENTA ${name}: ${took} ms`); }
        continue;
      }
      count.frozen += 1;
      shown += 1;
      process.env.DIAG_LIMIT = shown === 1 ? '180' : '10';
      const story = await tab.describe();
      console.log(`TRAVOU ${name}, volta ${count.turns}\n  ${shown <= 4 ? story : story.split('\n').filter((line) => /voltou|métricas|processador/.test(line)).join('\n')}`);
      browser.chrome.kill('SIGKILL');
      await browser.ended();
      browser = null;
      await sleep(1_000);
      console.log(`BANCO ${name}: ${await reopened(profile).catch((error) => `FALHOU ${error.message.slice(0, 600)}`)}`);
      return;
    }
  } catch (error) {
    count.broken += 1;
    console.log(`QUEBROU ${name}: ${error.message.slice(0, 700)}`);
  } finally {
    browser?.chrome.kill('SIGKILL');
    await browser?.ended();
    rmSync(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
  }
}

const end = Date.now() + Number(minutes) * 60_000;
while (Date.now() < end) for (const name of names) if (Date.now() < end) await turn(name);
for (const [name, count] of Object.entries(tally)) console.log(`DIAG ${name}: ${JSON.stringify(count)}`);
server.closeAllConnections();
server.close();
process.exit(0);
