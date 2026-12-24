// Só para o diagnóstico: node tools/ci/saidas.mjs <dist> <minutos> <casos>
// Um caso é "cenário/saída". Cenários: roteiro, simples, sessao, dia. Saídas: nada, fechar,
// encerrar, ambos. Com ":quieto" no fim, sem os avisos de depuração do Chrome.
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { readFile, readdir } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { launch, openTab, serve, sleep } from './chrome.mjs';

process.env.DIAG_LIMIT = '1';
const ANSWERS = new URL('../../crates/grimorio-scryfall/tests/respostas/', import.meta.url);
const SCHEMA = new URL('../../crates/grimorio-store/tests/backup-antigo/esquema.sql', import.meta.url);
const names = (await readdir(ANSWERS)).filter((name) => name.endsWith('.json'));
const answers = await Promise.all(names.map(async (name) => JSON.parse(await readFile(new URL(name, ANSWERS), 'utf8'))));
const cards = answers.flatMap(({ body }) => body.data ?? []);
const idOf = (name) => cards.find((card) => card.name === name && card.lang === 'en').id;
const work = mkdtempSync(join(tmpdir(), 'saidas-'));
function backup(name, rows, most) {
  const path = join(work, name);
  const db = new DatabaseSync(path);
  db.exec(readFileSync(SCHEMA, 'utf8'));
  db.exec(`PRAGMA user_version = 31; ${rows};
    WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ${most})
    INSERT INTO card_index (oracle_id, english_name, oracle_text, updated_at) SELECT 'o' || i, 'Carta ' || i, printf('%.1400c', 'a'), 1 FROM n;`);
  db.close();
  return path;
}
const rows = `INSERT INTO decks (id, name, created_at) VALUES (1, 'Azul', 2), (2, 'Outro', 1);
  INSERT INTO deck_cards (deck_id, name, scryfall_id, quantity, added_at) VALUES
    (1, 'Opt', '${idOf('Opt')}', 4, 5), (1, 'Cancel', '${idOf('Cancel')}', 2, 5), (2, 'Opt', '${idOf('Opt')}', 1, 5);
  INSERT INTO collection (name, match_key, scryfall_id, quantity, added_at) VALUES ('Opt', 'opt', '${idOf('Opt')}', 3, 5)`;
const small = backup('pequeno.db', rows, 2000);
const big = backup('grande.db', rows, 70_000);
const wrong = join(work, 'lista.txt');
writeFileSync(wrong, '4 Opt\n');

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
function tools() {
  const text = (node) => node?.textContent.replace(/\s+/g, ' ').trim() ?? '';
  const all = (selector) => [...document.querySelectorAll(selector)];
  globalThis.ui = {
    button: (label) => all('dialog[open] button').find((button) => text(button).startsWith(label)),
    row: () => all('.menu-row').find((row) => text(row).startsWith('Trazer meus dados')),
    problem: () => text(document.querySelector('dialog[open] .check-failed')),
    decks: () => all('[data-deck-name]').map(text).sort().join(', '),
  };
}
// O worker solta o banco e os arquivos quando outra aba o pede por este canal.
const EXITS = {
  nada: '',
  fechar: `{ const c = new BroadcastChannel('grimorio'); addEventListener('pagehide', () => c.postMessage('sai')); }`,
  encerrar: `{ const { Worker } = globalThis; const all = [];
    globalThis.Worker = class extends Worker { constructor(...args) { super(...args); all.push(this); } };
    addEventListener('pagehide', () => all.forEach((worker) => worker.terminate())); }`,
  ambos: `{ const { Worker } = globalThis; const all = []; const c = new BroadcastChannel('grimorio');
    globalThis.Worker = class extends Worker { constructor(...args) { super(...args); all.push(this); } };
    addEventListener('pagehide', () => { c.postMessage('sai'); const end = performance.now() + 150;
      while (performance.now() < end); all.forEach((worker) => worker.terminate()); }); }`,
};

const [, , dist, minutes, wanted] = process.argv;
const cases = wanted.split(',');
const tally = Object.fromEntries(cases.map((name) => [name, { voltas: 0, recarregadas: 0, quedas: 0, em: {}, presas: 0, voltouInteiro: 0, quebrou: 0 }]));
const server = await serve(resolve(dist), () => false);
const origin = `http://127.0.0.1:${server.address().port}`;
class Crash extends Error {}

async function session(browser, script, isQuiet, path) {
  let hasCrashed = false;
  browser.listen(({ method }) => { if (/argetCrashed$/.test(method ?? '')) hasCrashed = true; });
  const tab = await openTab(browser, `${origin}${path}`, script);
  if (!isQuiet) {
    for (const method of ['Runtime.enable', 'Log.enable', 'Network.enable']) await tab.send(method);
    await tab.send('Network.setBlockedURLs', { urls: ['*cards.scryfall.io*'] });
  }
  const until = async (what, expression, most = 60_000) => {
    const start = Date.now();
    while (Date.now() - start < most) {
      if (hasCrashed) throw new Crash(what);
      const { result } = await tab.send('Runtime.evaluate', { expression: `Boolean(${expression})` }, 4_000).catch(() => ({}));
      if (result?.value === true) return;
      await sleep(25);
    }
    throw new Error(`esperava ${what}`);
  };
  const click = async (what) => { await until(what, `${what} && !${what}.disabled`); await tab.run(`${what}.click()`); };
  const go = async (path) => {
    await tab.run('globalThis.isOld = true');
    tab.send('Page.navigate', { url: `${origin}${path}` }, 60_000).catch(() => {});
    await until(path, `!globalThis.isOld && globalThis.ui && document.querySelector('h1')`, 20_000);
  };
  const choose = async (path) => {
    const input = `document.querySelector('[data-backup-field]')`;
    await until('o campo', `ui.button('Escolher arquivo') || ${input}`);
    const { result } = await tab.send('Runtime.evaluate', { expression: input });
    await tab.send('DOM.setFileInputFiles', { files: [path], objectId: result.objectId });
  };
  const decks = async () => { await until('os decks', 'ui.decks()'); return tab.run('ui.decks()'); };
  return { tab, until, click, go, choose, decks, forget: () => { hasCrashed = false; } };
}

async function turn(name) {
  const [scenario, exit, quiet] = name.split(/[/:]/);
  const count = tally[name];
  const profile = mkdtempSync(join(tmpdir(), 'saida-'));
  const script = `${EXITS[exit]};(${fakeScryfall})(${JSON.stringify(cards)}); (${tools})();`;
  let browser = launch(profile);
  let where = 'preparo';
  let page;
  const reload = async (what, path) => { where = what; await page.go(path); if (path === '/') await page.decks(); count.recarregadas += 1; };
  try {
    const { product } = await browser.send('Browser.getVersion', {}, undefined, 60_000);
    if (!turn.told) console.log(turn.told = product);
    page = await session(browser, script, quiet, scenario === 'dia' ? '/' : '/configuracoes');
    count.voltas += 1;
    if (scenario === 'dia') {
      await page.click(`document.querySelector('.fab')`);
      const field = `document.querySelector('dialog[open] input')`;
      await page.until('o nome', field);
      await page.tab.run(`{ const input = ${field}; input.value = 'Prova'; input.dispatchEvent(new Event('input', { bubbles: true })); input.form.requestSubmit(); }`);
      await page.until('o deck', `document.querySelector('[aria-label="Menu do deck"]')`);
    } else {
      await page.click('ui.row()');
      if (scenario === 'roteiro') {
        await page.choose(wrong);
        await page.until('a recusa', 'ui.problem()');
        await page.choose(big);
        await page.until('o envio no meio', `document.querySelector('dialog[open] progress')?.value > 5e6`);
        await page.click(`ui.button('Cancelar')`);
        await page.until('a janela fechada', `!document.querySelector('dialog[open]')`);
        await sleep(500);
        await reload('0 depois de largar', '/configuracoes');
        await page.click('ui.row()');
      }
      await page.choose(small);
      await page.click(`ui.button('Trazer 2 decks')`);
      await page.until('o resumo', `ui.button('Ver meus decks')`);
    }
    if (scenario === 'sessao') {
      await browser.send('Browser.close').catch(() => {});
      await browser.ended();
      await sleep(500);
      browser = launch(profile);
      page = await session(browser, script, quiet, '/');
      await page.decks();
    }
    const most = scenario === 'dia' || scenario === 'sessao' ? 12 : 4;
    for (let at = 1; at <= most; at += 1) {
      await reload(`${at}`, '/');
      await sleep([0, 300, 1500][at % 3]);
    }
  } catch (error) {
    if (!(error instanceof Crash)) {
      const kind = where === 'preparo' ? 'quebrou' : 'presas';
      count[kind] += 1;
      console.log(`${kind} ${name}, recarregada ${where}: ${error.message.split('\n')[0].slice(0, 300)}`);
      return;
    }
    count.quedas += 1;
    count.em[where] = (count.em[where] ?? 0) + 1;
    // O que a pessoa faria: carregar de novo.
    try {
      page.forget();
      await page.tab.send('Page.navigate', { url: `${origin}/` }, 20_000);
      const found = await page.decks();
      if (found === (scenario === 'dia' ? 'Prova' : 'Azul, Outro')) count.voltouInteiro += 1;
      else console.log(`depois da queda, ${name}: ${found}`);
    } catch (again) {
      console.log(`depois da queda, ${name}, recarregada ${where}: ${again instanceof Crash ? 'caiu de novo' : again.message.slice(0, 200)}`);
    }
  } finally {
    browser.chrome.kill('SIGKILL');
    await browser.ended();
    try { rmSync(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 }); } catch {}
  }
}

const end = Date.now() + Number(minutes) * 60_000;
// Só voltas inteiras: todos os casos com a mesma conta.
while (Date.now() < end) for (const name of cases) await turn(name);
for (const [name, count] of Object.entries(tally)) console.log(`DIAG ${name}: ${JSON.stringify(count)}`);
process.exit(0);
