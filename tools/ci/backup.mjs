// Prova de "Trazer meus dados", da tela ao banco de verdade: um arquivo que não é backup, a
// primeira entrada, o deck recarregado e a segunda entrada, com a pergunta. O backup é
// inventado e feito na hora. O Scryfall é de mentira, com as respostas gravadas do
// `grimorio-scryfall`, e nada sai para a internet.
//
//   node tools/ci/backup.mjs <dist>
import { mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { readFile, readdir } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { errorIn, openTab, withChrome } from './chrome.mjs';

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
const file = join(work, 'mtgdecks-backup-inventado.db');
const db = new DatabaseSync(file);
db.exec(readFileSync(SCHEMA, 'utf8'));
// O catálogo, que não entra, faz o arquivo ir em vários pedaços.
db.exec(`
  PRAGMA user_version = 31;
  INSERT INTO decks (id, name, created_at) VALUES (1, 'Azul', 2), (2, 'Outro', 1);
  INSERT INTO deck_cards (deck_id, name, scryfall_id, quantity, added_at, tags, tags_src) VALUES
    (1, 'Opt', '${idOf('Opt')}', 4, 5, '["u:minha-remocao"]', 'manual'),
    (1, 'Cancel', '${idOf('Cancel')}', 2, 5, NULL, NULL),
    (1, 'Carta de casa', NULL, 1, 5, NULL, NULL),
    (2, 'Opt', '${idOf('Opt')}', 1, 5, NULL, NULL);
  INSERT INTO collection (name, match_key, scryfall_id, quantity, added_at) VALUES
    ('Opt', 'opt', '${idOf('Opt')}', 3, 5);
  WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 2000)
    INSERT INTO card_index (oracle_id, english_name, oracle_text, updated_at)
    SELECT 'o' || i, 'Carta ' || i, printf('%.1400c', 'a'), 1 FROM n;`);
db.close();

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
const errors = [];
let hasRun = false;

async function prove(browser, origin) {
  browser.listen((message) => {
    const error = errorIn(message);
    // As imagens das cartas são de fora, e aqui nenhuma vem.
    if (error && !error.includes('cards.scryfall.io')) errors.push(error);
  });
  const { run, until, send } = await openTab(browser, `${origin}/configuracoes`, script);
  await send('Runtime.enable');
  await send('Log.enable');
  await send('Network.enable');
  await send('Network.setBlockedURLs', { urls: ['*cards.scryfall.io*'] });

  const expect = (what, wanted, found) => {
    if (wanted !== found) throw new Error(`${what}:\n    esperava ${wanted}\n    veio     ${found}`);
    console.log(`passou ${what}`);
  };
  const says = async (what, ...lines) => {
    const step = await run('ui.step()');
    const missing = lines.filter((line) => !step.includes(line));
    if (missing.length) throw new Error(`${what}: falta ${missing.join(' | ')}\n${step}`);
    console.log(`passou ${what}`);
  };
  const press = async (label) => {
    await until(`"${label}"`, `ui.button('${label}') && !ui.button('${label}').disabled`);
    await run(`ui.button('${label}').click()`);
  };
  const open = async (path) => {
    await run('globalThis.isOld = true');
    await send('Page.navigate', { url: `${origin}${path}` });
    await until(path, `!globalThis.isOld && globalThis.ui && document.querySelector('h1')`);
  };
  const bring = async () => {
    const row = `[...document.querySelectorAll('.menu-row')].find((row) => ui.text(row).startsWith('Trazer meus dados'))`;
    await until('o botão de trazer', row);
    await run(`${row}.click()`);
    await until('a janela', `document.querySelector('dialog[open] input[type=file]')`);
  };
  const choose = async (path) => {
    const { result } = await send('Runtime.evaluate', { expression: `document.querySelector('dialog[open] input[type=file]')` });
    await send('DOM.setFileInputFiles', { files: [path], objectId: result.objectId });
  };
  const decks = async (what, wanted) => {
    await open('/');
    await until('os decks', 'ui.decks()');
    expect(what, wanted, await run('ui.decks()'));
  };

  await bring();
  await choose(wrong);
  await until('a recusa', 'ui.problem()');
  console.log(`passou o arquivo que não é backup: "${await run('ui.problem()')}"`);

  await choose(file);
  await press('Trazer 2 decks e 3 cartas da coleção');
  await until('o resumo', `ui.button('Ver meus decks')`);
  await says(
    'o resumo da primeira entrada',
    'Seus dados estão aqui: 2 decks (8 cartas) e 3 cartas da coleção.',
    '1 etiqueta sua não tinha o nome no arquivo',
    '1 linha está sem edição, para você escolher depois.',
  );
  await decks('os decks, recarregados', 'Azul, Outro');
  await run(`[...document.querySelectorAll('.deck-link')].find((link) => link.textContent.includes('Azul')).click()`);
  // O tipo não vem no arquivo: é a ficha buscada depois que o põe no grupo.
  await until('as fichas', `ui.groups().includes('Mágicas instantâneas')`);
  expect('o deck que entrou', '1 Carta de casa, 2 Cancel, 4 Opt', await run('ui.deck()'));

  await open('/configuracoes');
  await bring();
  await choose(file);
  await press('Trazer 2 decks e 3 cartas da coleção');
  await until('a pergunta', `ui.button('Trazer mesmo assim')`);
  await says('a pergunta da segunda entrada', 'A coleção vai dobrar: 3 cartas', '2 decks do arquivo têm o nome');
  expect('o sim não tem o foco', false, await run(`document.activeElement === ui.button('Trazer mesmo assim')`));
  await press('Voltar');
  await press('Trazer 2 decks e 3 cartas da coleção');
  await press('Trazer mesmo assim');
  await until('o resumo', `ui.button('Ver meus decks')`);
  await says('os nomes trocados', '"Azul" entrou como "Azul (2)".', '"Outro" entrou como "Outro (2)".');
  await decks('os quatro decks, recarregados', 'Azul, Azul (2), Outro, Outro (2)');
  hasRun = true;
}

console.log(`backup inventado de ${statSync(file).size} bytes`);
try {
  await withChrome(process.argv[2] ?? 'dist', prove);
  if (!hasRun) throw new Error('não rodou');
  if (errors.length) throw new Error(`erros no console: ${errors.join('; ')}`);
} catch (error) {
  console.log(`FALHOU ${error.message}`);
  process.exitCode = 1;
}
