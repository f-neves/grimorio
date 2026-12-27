// Provas do banco do site, pela tela Decks: o que foi gravado continua lá depois de
// recarregar, com duas abas, com "Usar nesta aba" e com a aba morta no meio de uma gravação.
//
// Não cobre queda de energia: a aba morre, mas o que ela já entregou ao sistema fica.
// Sem o `flush`, ou com `synchronous=OFF`, estas provas passariam do mesmo jeito. Também
// não cobre "Usar nesta aba" quando a outra aba está gravando ou não responde.
//
// As três últimas falam com o worker sem a tela, e medem a abertura das pastas dele.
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

// Vai na frente do script do worker. Conta quanto leva cada pasta, do pedido à última
// abertura de arquivo dela, e prende a do backup até a página mandar soltar, se pedido.
const watchFolders = (isStuck) => `{
  const times = {};
  let now = null;
  let release;
  const released = new Promise((ok) => (release = ok));
  addEventListener('message', ({ data }) => {
    if (data === 'solte') release();
    if (data === 'tempos') postMessage({ times });
  });
  const wrap = (kind, name, before) => {
    const original = kind.prototype[name];
    kind.prototype[name] = async function (...args) {
      await before?.(...args);
      const folder = now;
      const done = await original.apply(this, args);
      if (folder) folder.end = performance.now();
      return done;
    };
  };
  wrap(FileSystemDirectoryHandle, 'getDirectoryHandle', async (name) => {
    if (name.startsWith('grimorio')) now = times[name] = { start: performance.now() };
    if (${isStuck} && name === 'grimorio-backup') await released;
  });
  wrap(FileSystemFileHandle, 'createSyncAccessHandle');
}\n`;

let dist;
let prefix = null;
let halt = null;
let isHalted = false;

/** O que o servidor responde além do dist/. */
async function answer(path, res) {
  if (path === '/parado') {
    isHalted = true;
    return true;
  }
  // A página vazia não diz o ícone, e o Chrome pede este: o 404 seria um erro no console.
  if (path === '/favicon.ico') {
    res.writeHead(204).end();
    return true;
  }
  // Página do mesmo endereço sem o Grimório, para olhar o arquivo do banco.
  if (path === '/vazia') {
    res.writeHead(200, { 'content-type': 'text/html' }).end('<title>vazia</title>');
    return true;
  }
  if (path === LOADER && (halt || prefix)) {
    const loader = await readFile(join(dist, LOADER), 'utf8');
    res.writeHead(200, { 'content-type': 'text/javascript; charset=utf-8' });
    res.end((prefix ?? haltAt(halt)) + loader);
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
// O aviso de que a página vai para a memória do navegador.
const LEAVE = `dispatchEvent(new PageTransitionEvent('pagehide', { persisted: true }));`;
const IS_IN_OTHER_TAB = `!!document.querySelector('[data-other-tab]')`;

/** Uma aba nova na tela Decks. */
async function open(browser, url) {
  const { targetId } = await browser.send('Target.createTarget', { url: 'about:blank' });
  const { sessionId } = await browser.send('Target.attachToTarget', { targetId, flatten: true });
  const errors = [];
  // O que o Chrome disse ao voltar no histórico: se a página veio da memória, ou por que não.
  const returns = [];
  browser.listen((message) => {
    if (message.sessionId === sessionId) {
      const { method, params } = message;
      if (method === 'Page.frameNavigated' && params.type === 'BackForwardCacheRestore')
        returns.push('trouxe a página da memória');
      if (method === 'Page.backForwardCacheNotUsed')
        returns.push(`carregou a página de novo (${params.notRestoredExplanations.map(({ reason }) => reason).join(', ')})`);
    }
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
  /** Abre a janela do deck novo e põe o nome, sem enviar. */
  const fill = async (name) => {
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
  };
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
    returns,
    create: async (name) => {
      await fill(name);
      await run(`document.querySelector('dialog[open] button[type=submit]').click()`);
    },
    name: fill,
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
  await tab.shows('Dois, Passageiro, Um, Volta');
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

/**
 * O worker do banco sem a tela, numa página vazia, para falar direto com ele. Em `bank`:
 * `status`, o último; `ready`, os ms até o "pronto"; `ask`, que manda um pedido e dá a resposta e a demora.
 */
async function bare(browser, origin, awaited = 'Ready') {
  const tab = await open(browser, `${origin}/vazia`);
  await tab.run(`new Promise((ok, fail) => {
    const start = performance.now();
    const worker = new Worker('${LOADER}', { name: 'prova-' + Math.random() });
    const pending = new Map();
    let last = 0;
    let onTimes;
    const bank = {
      ask: (call) => new Promise((answer) => {
        const asked = performance.now();
        last += 1;
        pending.set(last, (text) =>
          answer({ text, ms: Math.round(performance.now() - asked) }));
        worker.postMessage([last, JSON.stringify(call)]);
      }),
      takeOver: () => worker.postMessage('take-over'),
      release: () => worker.postMessage('solte'),
      times: () => new Promise((answer) => {
        onTimes = answer;
        worker.postMessage('tempos');
      }),
    };
    window.bank = bank;
    worker.onerror = (event) => fail(new Error(event.message));
    worker.onmessage = ({ data }) => {
      if (data.times) return onTimes(data.times);
      if (Array.isArray(data)) {
        pending.get(data[0])(data[1]);
        return pending.delete(data[0]);
      }
      if (data.startsWith('{"Status"')) bank.status = data;
      if (data === '{"Status":"Ready"}') {
        bank.ready = Math.round(performance.now() - start);
      }
      if (data.startsWith('{"Status"') && data.includes('${awaited}')) ok();
      else if (/Failed|Broken|Mismatched/.test(data)) fail(new Error(data));
    };
  })`);
  return tab;
}

const BEGIN = `bank.ask({ Backup: { begin: { bytes: 1000 } } })`;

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
  // Os avisos de que a página foi para a memória e voltou são simulados aqui. A ida e a volta de
  // verdade são a prova seguinte.
  'a página que volta da memória recarrega, e a tela velha não grava': async (browser, origin) => {
    const first = await open(browser, origin);
    await first.shows('Dois, Um');
    await first.name('Fantasma');
    await first.run(`{ window.isOld = true; ${LEAVE} }`);
    await first.run(`document.querySelector('dialog[open] button[type=submit]')?.click()`);
    const second = await open(browser, origin);
    // Com o worker da primeira ainda vivo, a segunda ficaria no aviso de outra aba.
    await second.shows('Dois, Um');
    await second.create('Passageiro');
    await second.until('não gravou', IS_SAVED);
    noErrors(second);
    await second.close();
    if (!(await first.run('window.isOld'))) throw new Error('recarregou antes de voltar');
    await first.run(`{ dispatchEvent(new PageTransitionEvent('pageshow', { persisted: true })); }`);
    await first.until('não recarregou', '!window.isOld');
    await first.shows('Dois, Passageiro, Um');
    // Uma vez só: a página nova continua a mesma.
    await first.run('window.isSame = true');
    await sleep(1_000);
    if (!(await first.run('window.isSame'))) throw new Error('recarregou de novo');
    noErrors(first);
    await first.close();
  },
  'o botão Voltar mostra o que a outra aba gravou': async (browser, origin) => {
    const first = await open(browser, origin);
    await first.shows('Dois, Passageiro, Um');
    await first.run(`{ window.isOld = true; location.href = '/vazia'; }`);
    await first.until('não saiu', `document.title === 'vazia'`);
    const second = await open(browser, origin);
    await second.shows('Dois, Passageiro, Um');
    await second.create('Volta');
    await second.until('não gravou', IS_SAVED);
    noErrors(second);
    await second.close();
    await first.run('{ history.back(); }');
    await first.until('não voltou', `document.title !== 'vazia' && !window.isOld`);
    await first.shows('Dois, Passageiro, Um, Volta');
    console.log(`  na volta, o Chrome: ${first.returns.join('; ') || 'não disse'}`);
    noErrors(first);
    await first.close();
  },
  'sair no meio de uma gravação não perde as anteriores nem prende o banco': async (browser, origin) => {
    halt = `isBank && op === 'write' && writes === 3`;
    isHalted = false;
    const tab = await open(browser, origin);
    await tab.shows('Dois, Passageiro, Um, Volta');
    await tab.create(VICTIM);
    await tab.until('nem parou nem gravou', IS_SAVED, () => isHalted);
    if (!isHalted) throw new Error('a gravação acabou sem parar no meio');
    halt = null;
    // A página fica de pé: só quem encerra o worker parado é ela, e não o navegador.
    await tab.run(`{ ${LEAVE} }`);
    const next = await open(browser, origin);
    await next.shows('Dois, Passageiro, Um, Volta');
    noErrors(next);
    await next.close();
    await tab.close();
    const verdict = await integrity(browser, origin);
    if (verdict !== 'ok') throw new Error(`banco danificado: ${verdict}`);
  },
  // O banco já tem duas páginas novas e uma velha: tem de voltar atrás.
  'aba morta com o banco gravado pela metade': (browser, origin) =>
    interrupt(browser, origin, `isBank && op === 'write' && writes === 3`, 'Dois, Passageiro, Um, Volta'),
  // O diário já não vale, só falta cortá-lo: a gravação entrou.
  'aba morta com a gravação confirmada': (browser, origin) =>
    interrupt(browser, origin, `!isBank && op === 'truncate' && writes`, `Dois, Passageiro, Um, Volta, ${VICTIM}`),
  '"Usar nesta aba" traz o banco, e a outra volta para a fila': async (browser, origin) => {
    const first = await open(browser, origin);
    await first.shows(`Dois, Passageiro, Um, Volta, ${VICTIM}`);
    const second = await open(browser, origin);
    await second.until('sem o aviso de outra aba', IS_IN_OTHER_TAB);
    await second.run(`document.querySelector('[data-other-tab] button').click()`);
    await second.shows(`Dois, Passageiro, Um, Volta, ${VICTIM}`);
    if (await second.run(IS_IN_OTHER_TAB)) throw new Error('o aviso ficou na tela');
    await first.until('a primeira não avisou que perdeu o banco', IS_IN_OTHER_TAB);
    await second.create('Três');
    await second.until('não gravou', IS_SAVED);
    noErrors(second);
    await second.close();
    await first.shows(`Dois, Passageiro, Três, Um, Volta, ${VICTIM}`);
    if (await first.run(IS_IN_OTHER_TAB)) throw new Error('o aviso ficou na primeira');
    noErrors(first);
    await first.close();
    const verdict = await integrity(browser, origin);
    if (verdict !== 'ok') throw new Error(`banco danificado: ${verdict}`);
  },
  'pasta do backup presa não atrasa o banco': async (browser, origin) => {
    prefix = watchFolders(true);
    const tab = await bare(browser, origin);
    // Quando o banco esperava por ela, eram 3 s a mais.
    const ready = await tab.run('bank.ready');
    if (ready >= 3_000) throw new Error(`o banco levou ${ready} ms`);
    const decks = await tab.run(`bank.ask({ Decks: { list: {} } })`);
    if (!decks.text.includes(VICTIM)) throw new Error(`a lista de decks: ${decks.text}`);
    const refused = await tab.run(BEGIN);
    if (!refused.text.includes('pasta do backup: demorou a abrir') || refused.ms < 2_500)
      throw new Error(`com a pasta presa: ${JSON.stringify(refused)}`);
    // Cada pedido tem o prazo dele, e não o do que chegou antes.
    const second = await tab.run(`{
      const first = ${BEGIN};
      new Promise((ok) => setTimeout(ok, 1_500)).then(() => ${BEGIN});
    }`);
    if (!second.text.includes('demorou a abrir') || second.ms < 2_500)
      throw new Error(`o segundo pedido, com a pasta presa: ${JSON.stringify(second)}`);
    // O pedido que espera é atendido assim que ela abre.
    const waited = await tab.run(`{
      const answer = ${BEGIN};
      setTimeout(bank.release, 300);
      answer;
    }`);
    if (waited.text !== '{"Ok":null}' || waited.ms < 300 || waited.ms >= 2_500)
      throw new Error(`com a pasta solta: ${JSON.stringify(waited)}`);
    console.log(`  pronto em ${ready} ms com a pasta presa`);
    noErrors(tab);
    await tab.close();
  },
  // Uma aba perde o banco enquanto a pasta do backup dela ainda abre.
  '"Usar nesta aba" com a pasta do backup ainda abrindo': async (browser, origin) => {
    prefix = watchFolders(true);
    const first = await bare(browser, origin);
    prefix = watchFolders(false);
    const second = await bare(browser, origin, 'InOtherTab');
    // Um pedido ainda espera a pasta quando a outra aba toma o banco.
    await first.run(`{ window.early = ${BEGIN}; null; }`);
    await second.run('bank.takeOver()');
    await second.until('a segunda não abriu o banco', `bank.status.includes('Ready')`);
    const early = await first.run('window.early');
    if (early.text !== '{"Err":"InUse"}') throw new Error(`o pedido da primeira: ${early.text}`);
    await first.until('a primeira não avisou que perdeu o banco', `bank.status.includes('InOtherTab')`);
    const begun = await second.run(BEGIN);
    if (begun.text !== '{"Ok":null}') throw new Error(`a segunda não abriu a pasta: ${begun.text}`);
    // A da primeira continua de onde parou, e não pode tomar a da segunda.
    await first.run('bank.release()');
    await sleep(1_000);
    const part = await second.run(`bank.ask({ Backup: { append: { at: 0, part: 'AAAA' } } })`);
    if (part.text !== '{"Ok":null}') throw new Error(`a segunda perdeu a pasta: ${part.text}`);
    const decks = await second.run(`bank.ask({ Decks: { list: {} } })`);
    if (!decks.text.includes(VICTIM)) throw new Error(`a lista de decks: ${decks.text}`);
    noErrors(second);
    await second.close();
    // O banco volta para a primeira, com a pasta.
    await first.until('a primeira não retomou o banco', `bank.status.includes('Ready')`);
    const again = await first.run(BEGIN);
    if (again.text !== '{"Ok":null}') throw new Error(`a primeira ficou sem a pasta: ${again.text}`);
    noErrors(first);
    await first.close();
    const verdict = await integrity(browser, origin);
    if (verdict !== 'ok') throw new Error(`banco danificado: ${verdict}`);
  },
  'quanto leva cada pasta': async (browser, origin) => {
    prefix = watchFolders(false);
    for (let round = 1; round <= 3; round += 1) {
      const tab = await bare(browser, origin);
      const begun = await tab.run(BEGIN);
      if (begun.text !== '{"Ok":null}') throw new Error(`o backup não começou: ${begun.text}`);
      const times = Object.entries(await tab.run('bank.times()'));
      if (times.length !== 3) throw new Error(`não são três pastas: ${JSON.stringify(times)}`);
      const spent = times.map(([name, { start, end }]) => `${name} ${Math.round(end - start)} ms`);
      console.log(`  ${spent.join(', ')}; pronto em ${await tab.run('bank.ready')} ms`);
      noErrors(tab);
      await tab.close();
    }
    prefix = null;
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
