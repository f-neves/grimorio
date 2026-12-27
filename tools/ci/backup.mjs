// Prova de "Trazer meus dados", da tela ao banco de verdade: um arquivo que não é backup, um
// largado no meio, um perdido para outra aba, a gravação que cai antes, a primeira entrada, o deck recarregado, a segunda
// entrada, com a pergunta, o mesmo arquivo com o deck renomeado, a resposta que se perde depois de gravar, a tentativa
// repetida e um do tamanho dos de verdade. Os backups são inventados e feitos na hora. O Scryfall é de mentira, com as respostas gravadas do
// `grimorio-scryfall`, e nada sai para a internet.
//
//   node tools/ci/backup.mjs <dist>
import { mkdtempSync, readFileSync, renameSync, rmSync, statSync, utimesSync, writeFileSync } from 'node:fs';
import { readFile, readdir } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { errorIn, openTab, sleep, withChrome } from './chrome.mjs';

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
const small = backup('mtgdecks-backup-pequeno.db', `
  INSERT INTO decks (id, name, created_at) VALUES (1, 'Verde', 1);
  INSERT INTO deck_cards (deck_id, name, scryfall_id, quantity, added_at) VALUES (1, 'Opt', '${idOf('Opt')}', 4, 5);`);
// Outro conteúdo, com o tamanho e a data do pequeno.
const twin = backup('gemeo.db', `
  INSERT INTO decks (id, name, created_at) VALUES (1, 'Lagoa', 1);
  INSERT INTO deck_cards (deck_id, name, scryfall_id, quantity, added_at) VALUES (1, 'Opt', '${idOf('Opt')}', 3, 5);`);
for (const path of [small, twin]) utimesSync(path, 1_700_000_000, 1_700_000_000);
if (statSync(small).size !== statSync(twin).size) throw new Error('os dois arquivos deviam ter o mesmo tamanho');
const mixed = backup('mtgdecks-backup-misto.db', `
  INSERT INTO decks (id, name, created_at) VALUES (1, 'Raiz', 1);
  INSERT INTO deck_cards (deck_id, name, scryfall_id, quantity, added_at) VALUES (1, 'Opt', '${idOf('Opt')}', 4, 5);
  INSERT INTO collection (name, match_key, scryfall_id, quantity, added_at) VALUES ('Cancel', 'cancel', '${idOf('Cancel')}', 2, 5);`);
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

// O banco cai ao receber o pedido que tem o texto de `willFall`, antes de fazer nada, ou ao dar a
// resposta que tem o de `willLose`, depois de gravar. Com `losesNext`, a resposta seguinte também
// se perde.
const fall = `{
  const { postMessage } = Worker.prototype;
  Worker.prototype.postMessage = function (...args) {
    if (!globalThis.willFall || !JSON.stringify(args[0]).includes(willFall)) return postMessage.apply(this, args);
    globalThis.willFall = null;
    this.terminate();
  };
  const handler = Object.getOwnPropertyDescriptor(Worker.prototype, 'onmessage');
  Object.defineProperty(Worker.prototype, 'onmessage', {
    ...handler,
    set(receive) {
      handler.set.call(this, (event) => {
        if (!globalThis.willLose || !Array.isArray(event.data) || !event.data[1].includes(willLose)) return receive(event);
        globalThis.willLose = null;
        if (globalThis.losesNext) globalThis.willFall = 'entered';
        globalThis.losesNext = false;
        this.terminate();
      });
    },
  });
}`;
const script = `(${fakeScryfall})(${JSON.stringify(cards)}); (${tools})(); ${fall}`;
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
  /** Sem prazo, o `until` desiste em 20 s, e o arquivo grande demora mais. */
  const wait = (what, expression) => until(what, expression, 180_000);
  const arriving = async () => {
    const { result } = await send('Runtime.evaluate', { expression: 'ui.arriving()', awaitPromise: true });
    return result.value;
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
    await until('a janela', `ui.button('Escolher arquivo')`);
  };
  const choose = async (path) => {
    const { result } = await send('Runtime.evaluate', { expression: `document.querySelector('[data-backup-field]')` });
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

  // O WebView 113 fecha a janela quando o "cancel" do campo sobe até ela.
  await run(`document.querySelector('[data-backup-field]').dispatchEvent(new Event('cancel', { bubbles: true }))`);
  expect('desistir de escolher não fecha a janela', false, await run(`!!document.querySelector('[data-backup-field]').closest('dialog') || !ui.button('Escolher arquivo')`));

  // A nuvem que não responde. No Android, perguntar o tamanho ou a data, e cortar, param a página.
  await run(`(() => {
    const [file, blob] = [File.prototype, Blob.prototype];
    const date = Object.getOwnPropertyDescriptor(file, 'lastModified');
    globalThis.touched = [];
    globalThis.dropped = 0;
    const stuck = (name) => ({ configurable: true, get() { touched.push(name); return 0; } });
    Object.defineProperty(file, 'size', stuck('size'));
    Object.defineProperty(file, 'lastModified', stuck('lastModified'));
    file.slice = function (...args) { touched.push('slice'); return blob.slice.apply(this, args); };
    file.stream = () => new ReadableStream({ pull: () => new Promise(() => {}), cancel() { dropped += 1; } });
    globalThis.restoreFiles = () => { delete file.size; delete file.slice; delete file.stream; Object.defineProperty(file, 'lastModified', date); };
  })()`);
  await choose(wrong);
  await until('a espera', `ui.step().includes('Esperando o arquivo…')`);
  await sleep(1000);
  await press('Cancelar');
  await until('desistir de esperar', `!ui.step().includes('Esperando o arquivo')`);
  expect('a nuvem que não responde: nada se pergunta ao arquivo, e a leitura é cancelada', ' 1', await run(`touched.join() + ' ' + dropped`));
  await run('restoreFiles()');
  if (!(await run(`!!ui.button('Escolher arquivo')`))) await bring();

  await run(`globalThis.willFall = 'begin'`);
  await choose(file);
  await until('a primeira queda', `ui.problem()?.startsWith('O arquivo se perdeu')`);
  await run(`globalThis.willFall = 'begin'`);
  await choose(file);
  await until('a segunda queda seguida', `ui.problem()?.includes('caiu de novo')`);
  await says('na segunda queda, manda fechar e abrir', 'Feche o Grimório, abra de novo', 'o arquivo pode ter um problema');

  await choose(big);
  const bar = `document.querySelector('dialog[open] progress')`;
  await wait('o envio no meio', `${bar}?.value > 5e6`);
  expect('largado no meio', true, await run(`${bar}.value < ${bar}.max`));
  // O lugar do arquivo inteiro é tomado de uma vez.
  expect('o arquivo que chega ocupa o aparelho', true, (await arriving()) > 100e6);
  await run(`ui.button('Cancelar').click()`);
  await until('a janela fechada', `!document.querySelector('dialog[open]')`);
  let kept = await arriving();
  for (let turn = 0; kept > 100_000 && turn < 40; turn += 1) {
    await sleep(50);
    kept = await arriving();
  }
  expect('e some com o cancelar', true, kept < 100_000);
  await open('/');
  await until('a lista vazia', `document.querySelector('[data-decks=empty]')`);
  console.log('passou nada do largado entrou');

  await open('/configuracoes');
  await bring();
  await choose(file);
  const bringAll = `ui.button('Trazer 2 decks e 3 cartas da coleção')`;
  await until('o arquivo lido', bringAll);
  const other = await openTab(browser, `${origin}/`, script);
  await other.until('o aviso de outra aba', `document.querySelector('[data-other-tab] button')`);
  await other.run(`document.querySelector('[data-other-tab] button').click()`);
  await other.until('o banco na outra aba', `document.querySelector('[data-decks=empty]')`);
  await other.send('Page.close').catch(() => {});
  await until('o banco de volta', `!ui.button('Usar nesta aba') && ${bringAll}`);
  await run(`${bringAll}.click()`);
  await until('o aviso de que se perdeu', 'ui.problem()');
  expect('perdido para outra aba', 'O arquivo se perdeu no caminho. Escolha de novo. Nada foi gravado.', await run('ui.problem()'));
  await choose(file);
  await until('o arquivo lido', bringAll);
  await run(`globalThis.willFall = 'finish'; ${bringAll}.click()`);
  await until('a queda antes de gravar', `ui.problem().endsWith('Nada foi gravado.')`);
  console.log(`passou a queda antes de gravar: "${await run('ui.problem()')}"`);
  await choose(file);
  await press('Trazer 2 decks e 3 cartas da coleção');
  await until('o resumo', `ui.button('Ver meus decks')`);
  await says(
    'o resumo da primeira entrada',
    'Seus dados estão aqui: 2 decks (8 cartas) e 3 cartas da coleção.',
    '1 linha tinha etiquetas automáticas',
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
  await says(
    'a pergunta da segunda entrada',
    'A coleção pode dobrar: o arquivo soma 3 cópias',
    '2 decks do arquivo têm o nome',
    'já entrou inteiro',
    'Trazer de novo pode repetir a coleção e os decks, mesmo os que mudaram de nome aqui.',
    'De outros backups já tinham vindo: 2 decks com nomes iguais aos deste arquivo e cartas da coleção que, neste arquivo, somam 3 cópias.',
  );
  expect('o sim não tem o foco', false, await run(`document.activeElement === ui.button('Trazer mesmo assim')`));
  await press('Voltar');
  await press('Trazer 2 decks e 3 cartas da coleção');
  await press('Trazer mesmo assim');
  await until('o resumo', `ui.button('Ver meus decks')`);
  await says('os nomes trocados, com o aviso de que o resumo some', 'Este resumo some quando você sai desta tela ou toca em "Trazer outro".', '"Azul" entrou como "Azul (2)".', '"Outro" entrou como "Outro (2)".');
  await decks('os quatro decks, recarregados', 'Azul, Azul (2), Outro, Outro (2)');

  await open('/configuracoes');
  await bring();
  await choose(small);
  await press('Trazer 1 deck');
  await press('Trazer mesmo assim');
  await until('o resumo', `ui.button('Ver meus decks')`);
  await open('/');
  await until('os decks', 'ui.decks()');
  await run(`[...document.querySelectorAll('.deck-menu')].find((menu) => menu.closest('[data-key]').textContent.includes('Verde')).click()`);
  const rename = `[...document.querySelectorAll('dialog[open] .action')].find((action) => action.textContent.includes('Renomear'))`;
  await until('o menu do deck', rename);
  await run(`${rename}.click()`);
  await until('a janela de renomear', `document.querySelector('dialog[open] input')?.value === 'Verde'`);
  await run(`{
    const input = document.querySelector('dialog[open] input');
    input.value = 'Musgo';
    input.dispatchEvent(new Event('input', { bubbles: true }));
    input.form.requestSubmit();
  }`);
  await until('o deck renomeado', `ui.decks().includes('Musgo') && !document.querySelector('dialog[open]')`);
  await open('/configuracoes');
  await bring();
  await choose(small);
  await press('Trazer 1 deck');
  await until('a pergunta', `ui.button('Trazer mesmo assim')`);
  await says('o deck renomeado não some da pergunta', 'já entraram só os decks', 'Trazer de novo pode repetir os decks, mesmo os que mudaram de nome aqui.');
  expect('e a tela não diz que ele saiu daqui', false, /recupera|aqui agora|mais aqui/.test(await run('ui.step()')));

  // A resposta se perde depois de gravar.
  await until('o sim', `!ui.button('Trazer mesmo assim').disabled`);
  await run(`globalThis.willLose = '"Done"'; ui.button('Trazer mesmo assim').click()`);
  await until('entrou sem resumo', `ui.step().includes('O resumo se perdeu no caminho.')`);
  await says('a resposta perdida depois de gravar', 'Seus dados entraram: 1 deck (4 cartas).');
  await press('Trazer outro');

  // E o banco também não diz se entrou.
  await choose(small);
  await press('Trazer 1 deck');
  await until('o sim', `ui.button('Trazer mesmo assim') && !ui.button('Trazer mesmo assim').disabled`);
  await run(`globalThis.losesNext = true; globalThis.willLose = '"Done"'; ui.button('Trazer mesmo assim').click()`);
  await until('não se sabe', `ui.problem().includes('Não dá para saber se os dados entraram.')`);
  expect('e não diz que nada foi gravado', false, (await run('ui.problem()')).includes('Nada foi gravado'));
  await choose(small);
  await press('Trazer 1 deck');
  await until('já tinha entrado', `ui.step().includes('Este backup já tinha entrado')`);
  await says('a mesma tentativa não grava de novo', ': 1 deck (4 cartas). Nada foi gravado agora.');
  await decks('os sete decks, recarregados', 'Azul, Azul (2), Musgo, Outro, Outro (2), Verde, Verde (2)');

  // Cada escolha do mesmo arquivo é uma tentativa, e outro arquivo no meio não a perde.
  const only = async (label) => {
    const radio = `[...document.querySelectorAll('.backup-choice')].find((choice) => ui.text(choice) === '${label}')`;
    await until(label, radio);
    await run(`${radio}.click()`);
  };
  await open('/configuracoes');
  await bring();
  await choose(mixed);
  await only('Só os decks');
  await press('Trazer 1 deck');
  await until('o sim', `ui.button('Trazer mesmo assim') && !ui.button('Trazer mesmo assim').disabled`);
  await run(`globalThis.losesNext = true; globalThis.willLose = '"Done"'; ui.button('Trazer mesmo assim').click()`);
  await until('não se sabe dos decks', `ui.problem().includes('Não dá para saber se os dados entraram.')`);
  await choose(mixed);
  await only('Só a coleção');
  await press('Trazer 2 cartas da coleção');
  await press('Trazer mesmo assim');
  await until('o resumo da coleção', `ui.step().includes('O que entrou')`);
  await says('depois dos decks, a coleção do mesmo arquivo entra', 'Seus dados estão aqui: 2 cartas da coleção.');
  await press('Trazer outro');
  await choose(small);
  await press('Trazer 1 deck');
  await until('a pergunta do arquivo errado', `ui.button('Trazer mesmo assim')`);
  await press('Voltar');
  await press('Cancelar');
  await until('a janela fechada', `!document.querySelector('dialog[open]')`);
  await bring();
  await choose(mixed);
  await only('Só os decks');
  await press('Trazer 1 deck');
  await until('já tinha entrado', `ui.step().includes('Este backup já tinha entrado')`);
  await says('outro arquivo no meio não perde a tentativa', ': 1 deck (4 cartas). Nada foi gravado agora.');
  await decks('e nada dobrou', 'Azul, Azul (2), Musgo, Outro, Outro (2), Raiz, Verde, Verde (2)');

  // Outro arquivo com o mesmo nome, tamanho e data não passa por já entrado.
  await open('/configuracoes');
  await bring();
  await choose(small);
  await press('Trazer 1 deck');
  await until('o sim', `ui.button('Trazer mesmo assim') && !ui.button('Trazer mesmo assim').disabled`);
  await run(`globalThis.losesNext = true; globalThis.willLose = '"Done"'; ui.button('Trazer mesmo assim').click()`);
  await until('não se sabe do pequeno', `ui.problem().includes('Não dá para saber se os dados entraram.')`);
  renameSync(twin, small);
  await choose(small);
  await press('Trazer 1 deck');
  await press('Trazer mesmo assim');
  await until('o resumo do outro', `ui.step().includes('O que entrou')`);
  await says('o arquivo que só parece o mesmo entra', 'Seus dados estão aqui: 1 deck (3 cartas).');
  await decks('os dez decks, recarregados', 'Azul, Azul (2), Lagoa, Musgo, Outro, Outro (2), Raiz, Verde, Verde (2), Verde (3)');

  await open('/configuracoes');
  await bring();
  await choose(big);
  const isRead = `ui.button('Trazer 2 decks e 10.000 cartas da coleção')`;
  const sent = await wait('o arquivo grande lido', isRead);
  await run(`${isRead}.click()`);
  await until('a pergunta', `ui.button('Trazer mesmo assim')`);
  await says('a pergunta de um backup novo', 'Este arquivo traz 2 decks', 'O último backup entrou em');
  await press('Trazer mesmo assim');
  const saved = await wait('o resumo do grande', `ui.button('Ver meus decks')`);
  await says('o resumo do grande', 'Seus dados estão aqui: 2 decks (100 cartas) e 10.000 cartas da coleção.');
  await decks('os doze decks, recarregados', 'Azul, Azul (2), Grande, Lagoa, Maior, Musgo, Outro, Outro (2), Raiz, Verde, Verde (2), Verde (3)');
  console.log(`o arquivo grande levou ${sent} ms para chegar e ser lido, e ${saved} ms para entrar`);
  hasRun = true;
}

try {
  await withChrome(process.argv[2] ?? 'dist', prove);
  if (!hasRun) throw new Error('não rodou');
  if (errors.length) throw new Error(`erros no console: ${errors.join('; ')}`);
} catch (error) {
  console.log(`FALHOU ${error.message}`);
  process.exitCode = 1;
}
