// Provas do banco do site, pela tela Decks: o que foi gravado continua lá depois de
// recarregar, com duas abas, com "Usar nesta aba" e com a aba morta no meio de uma gravação.
//
// Não cobre queda de energia: a aba morre, mas o que ela já entregou ao sistema fica.
// Sem o `flush`, ou com `synchronous=OFF`, estas provas passariam do mesmo jeito. Também
// não cobre "Usar nesta aba" quando a outra aba está gravando ou não responde.
//
//   node tools/ci/store.mjs <dist>
import { readFile } from 'node:fs/promises';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { TIMEOUT, errorIn, sleep, withChrome } from './chrome.mjs';

// Só depois que o chrome.mjs conferiu a versão do Node.
const { DatabaseSync } = await import('node:sqlite');

const LOADER = '/store-worker-loader.js';
// O nome do deck cuja gravação é interrompida.
const VICTIM = 'Vítima';

// Vai na frente do script do worker. Depois do pedido que cita a vítima, prende o
// worker antes da operação de arquivo que atende à condição: o pedido síncrono fica
// sem resposta. Assim a parada não depende de relógio. Na condição, `isBank` diz se o
// arquivo é o banco ou o diário dele, e `writes` conta as gravações no banco.
const haltAt = (condition) => `{
  let armed = false;
  let writes = 0;
  addEventListener('message', ({ data }) => {
    armed ||= JSON.stringify(data)?.includes('${VICTIM}');
  });
  const file = FileSystemSyncAccessHandle.prototype;
  const { read } = file;
  for (const op of ['write', 'truncate', 'flush']) {
    const original = file[op];
    file[op] = function (...args) {
      if (armed) {
        // O começo de cada arquivo diz de quem ele é.
        const head = new Uint8Array(512);
        read.call(this, head, { at: 0 });
        const isBank = new TextDecoder().decode(head).split('\\0')[0].endsWith('grimorio.db');
        if (isBank && op === 'write') writes += 1;
        if (${condition}) {
          const request = new XMLHttpRequest();
          request.open('GET', '/parado', false);
          request.send();
        }
      }
      return original.apply(this, args);
    };
  }
}\n`;

let dist;
let halt = null;
let isHalted = false;

/** O que o servidor responde além do dist/. */
async function answer(path, res) {
  if (path === '/parado') {
    isHalted = true;
    return true;
  }
  // Página do mesmo endereço sem o Grimório, para olhar o arquivo do banco.
  if (path === '/vazia') {
    res.writeHead(200, { 'content-type': 'text/html' }).end('<title>vazia</title>');
    return true;
  }
  if (path === LOADER && halt) {
    const loader = await readFile(join(dist, LOADER), 'utf8');
    res.writeHead(200, { 'content-type': 'text/javascript; charset=utf-8' });
    res.end(haltAt(halt) + loader);
    return true;
  }
  return false;
}

// Os nomes na tela, em ordem alfabética, ou nada enquanto a lista não chegou.
const DECKS = `(() => {
  const state = document.querySelector('[data-decks]')?.dataset.decks;
  const names = [...document.querySelectorAll('[data-deck-name]')].map((name) => name.textContent);
  if (state === 'empty') return '(nenhum)';
  return state === 'ready' ? names.sort().join(', ') : null;
})()`;
// Criado o deck, a tela só vai para ele depois de gravar.
const IS_SAVED = `location.pathname.startsWith('/deck/')`;
const IS_IN_OTHER_TAB = `!!document.querySelector('[data-other-tab]')`;

/** Uma aba nova na tela Decks. */
async function open(browser, url) {
  const { targetId } = await browser.send('Target.createTarget', { url: 'about:blank' });
  const { sessionId } = await browser.send('Target.attachToTarget', { targetId, flatten: true });
  const errors = [];
  browser.listen((message) => {
    const error = message.sessionId === sessionId ? errorIn(message) : null;
    if (error) errors.push(error);
  });
  const send = (method, params) => browser.send(method, params, sessionId);
  await send('Page.enable');
  await send('Runtime.enable');
  await send('Log.enable');

  const run = async (expression) => {
    const params = { expression, awaitPromise: true, returnByValue: true };
    const { result, exceptionDetails } = await send('Runtime.evaluate', params);
    if (exceptionDetails) throw new Error(exceptionDetails.exception?.description);
    return result.value;
  };
  /** Espera a expressão dar algo, ou `isOver` dizer que não vem mais. */
  const until = async (what, expression, isOver = () => false) => {
    const deadline = Date.now() + TIMEOUT;
    while (Date.now() < deadline) {
      if (isOver()) return null;
      // No meio da navegação a consulta falha: ainda não chegou.
      const value = await run(expression).catch((error) => {
        if (error.refused) return null;
        throw error;
      });
      if (value) return value;
      await sleep(20);
    }
    const seen = await run('document.body.innerText').catch((error) => error.message);
    throw new Error([`${what}: a página mostra "${seen}"`, ...errors].join('\n  '));
  };
  const go = async () => {
    const { errorText } = await send('Page.navigate', { url });
    if (errorText) throw new Error(errorText);
  };
  await go();
  return {
    errors,
    go,
    run,
    until,
    shows: (names) => until(`esperava os decks "${names}"`, `${DECKS} === '${names}'`),
    decks: () => until('esperava a lista de decks', DECKS),
    /** Recarrega e espera sair a página antiga. */
    reload: async () => {
      await run('window.isOld = true');
      await send('Page.reload');
      await until('ao recarregar', '!window.isOld');
    },
    create: async (name) => {
      await until('sem o botão de deck novo', `!!document.querySelector('[data-new-deck]')`);
      await run(`document.querySelector('[data-new-deck]').click()`);
      await until('sem o campo do nome', `!!document.querySelector('dialog[open] input')`);
      await run(`{
        const input = document.querySelector('dialog[open] input');
        input.value = '${name}';
        input.dispatchEvent(new Event('input', { bubbles: true }));
      }`);
      const submit = `document.querySelector('dialog[open] button[type=submit]')`;
      await until('o nome não foi aceito', `!${submit}.disabled`);
      await run(`${submit}.click()`);
    },
    close: () => browser.send('Target.closeTarget', { targetId }),
  };
}

/**
 * Mata as abas todas, sem lhes dar tempo de nada. O `Page.crash` não serve: no Linux
 * a aba leva uns 3 s para soltar a trava do banco.
 */
async function killTabs(browser) {
  const renderers = async () => {
    const { processInfo } = await browser.send('SystemInfo.getProcessInfo');
    return processInfo.filter(({ type }) => type === 'renderer').map(({ id }) => id);
  };
  const doomed = await renderers();
  for (const id of doomed) {
    try {
      process.kill(id, 'SIGKILL');
    } catch {} // Já saiu.
  }
  // Aba pedida antes disto pode nascer num processo morto.
  const deadline = Date.now() + TIMEOUT;
  while ((await renderers()).some((id) => doomed.includes(id))) {
    if (Date.now() > deadline) throw new Error('o processo da aba não saiu');
    await sleep(20);
  }
}

/**
 * O que o SQLite acha do banco inteiro. Um índice sem a linha dele não aparece na
 * lista de decks.
 */
async function integrity(browser, origin) {
  const tab = await open(browser, `${origin}/vazia`);
  const bytes = await tab.run(`(async () => {
    const root = await navigator.storage.getDirectory();
    const pool = await (await root.getDirectoryHandle('grimorio')).getDirectoryHandle('.opaque');
    for await (const handle of pool.values()) {
      const file = new Uint8Array(await (await handle.getFile()).arrayBuffer());
      const name = new TextDecoder().decode(file.slice(0, 512)).split('\\0')[0];
      // O banco vem depois de um cabeçalho de 4096 bytes.
      if (name.endsWith('grimorio.db')) return file.slice(4096).toBase64();
    }
    throw new Error('não achei o arquivo do banco');
  })()`);
  await tab.close();
  const folder = mkdtempSync(join(tmpdir(), 'grimorio-ci-'));
  try {
    const path = join(folder, 'copia.db');
    writeFileSync(path, Buffer.from(bytes, 'base64'));
    const bank = new DatabaseSync(path);
    try {
      const rows = bank.prepare('PRAGMA integrity_check').all();
      return rows.map((row) => row.integrity_check).join('; ');
    } finally {
      bank.close();
    }
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
}

function noErrors({ errors }) {
  if (errors.length) throw new Error(`erro no console: ${errors.join('\n  ')}`);
}

/** Cria a vítima, mata a aba na condição e confere o que a aba seguinte acha. */
async function interrupt(browser, origin, condition, expected) {
  halt = condition;
  isHalted = false;
  const tab = await open(browser, origin);
  await tab.shows('Dois, Um');
  await tab.create(VICTIM);
  await tab.until('nem parou nem gravou', IS_SAVED, () => isHalted);
  if (!isHalted) throw new Error(`a gravação acabou sem passar por: ${condition}`);
  await killTabs(browser);
  halt = null;

  const next = await open(browser, origin);
  const seen = await next.decks();
  noErrors(next);
  await next.close();
  const verdict = await integrity(browser, origin);
  if (verdict !== 'ok') throw new Error(`banco danificado: ${verdict}`);
  if (seen !== expected) throw new Error(`esperava os decks "${expected}", há "${seen}"`);
}

// Na ordem: cada uma parte do que a anterior deixou.
const CASES = {
  'o deck continua depois de recarregar': async (browser, origin) => {
    const tab = await open(browser, origin);
    await tab.shows('(nenhum)');
    await tab.create('Um');
    await tab.until('não gravou', IS_SAVED);
    await tab.go();
    await tab.shows('Um');
    await tab.reload();
    await tab.shows('Um');
    noErrors(tab);
    await tab.close();
  },
  'a segunda aba espera a primeira, e abre sozinha': async (browser, origin) => {
    const first = await open(browser, origin);
    await first.shows('Um');
    const second = await open(browser, origin);
    await second.until('sem o aviso de outra aba', IS_IN_OTHER_TAB);
    await first.create('Dois');
    await first.until('não gravou', IS_SAVED);
    if (!(await second.run(IS_IN_OTHER_TAB))) throw new Error('a segunda abriu sem esperar');
    noErrors(first);
    await first.close();
    await second.shows('Dois, Um');
    if (await second.run(IS_IN_OTHER_TAB)) throw new Error('o aviso ficou na tela');
    noErrors(second);
    await second.close();
  },
  // O banco já tem duas páginas novas e uma velha: tem de voltar atrás.
  'aba morta com o banco gravado pela metade': (browser, origin) =>
    interrupt(browser, origin, `isBank && op === 'write' && writes === 3`, 'Dois, Um'),
  // O diário já não vale, só falta cortá-lo: a gravação entrou.
  'aba morta com a gravação confirmada': (browser, origin) =>
    interrupt(browser, origin, `!isBank && op === 'truncate' && writes`, `Dois, Um, ${VICTIM}`),
  '"Usar nesta aba" traz o banco, e a outra volta para a fila': async (browser, origin) => {
    const first = await open(browser, origin);
    await first.shows(`Dois, Um, ${VICTIM}`);
    const second = await open(browser, origin);
    await second.until('sem o aviso de outra aba', IS_IN_OTHER_TAB);
    await second.run(`document.querySelector('[data-other-tab] button').click()`);
    await second.shows(`Dois, Um, ${VICTIM}`);
    if (await second.run(IS_IN_OTHER_TAB)) throw new Error('o aviso ficou na tela');
    await first.until('a primeira não avisou que perdeu o banco', IS_IN_OTHER_TAB);
    await second.create('Três');
    await second.until('não gravou', IS_SAVED);
    noErrors(second);
    await second.close();
    await first.shows(`Dois, Três, Um, ${VICTIM}`);
    if (await first.run(IS_IN_OTHER_TAB)) throw new Error('o aviso ficou na primeira');
    noErrors(first);
    await first.close();
    const verdict = await integrity(browser, origin);
    if (verdict !== 'ok') throw new Error(`banco danificado: ${verdict}`);
  },
};

dist = process.argv[2] ?? 'dist';
await withChrome(
  dist,
  async (browser, origin) => {
    for (const [name, prove] of Object.entries(CASES)) {
      try {
        await prove(browser, origin);
        console.log(`passou ${name}`);
      } catch (error) {
        console.log(`FALHOU ${name}\n  ${error.message}`);
        process.exitCode = 1;
        // As seguintes partem do que esta deixaria.
        break;
      }
    }
  },
  answer,
);
