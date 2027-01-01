// Prova da lista colada, da tela ao banco de verdade: cola, confere linha a linha, corrige,
// soma, soma de novo e troca as quantidades. Depois de cada gravação a página recarrega, e
// o deck do banco tem de ser o que a tela mostrava. O Scryfall é de mentira: só conhece as
// cartas das respostas gravadas do `grimorio-scryfall`, e nada sai para a internet.
//
//   node tools/ci/list.mjs <dist>
import { readFile, readdir } from 'node:fs/promises';
import { join } from 'node:path';
import { errorIn, openTab, sleep, withChrome } from './chrome.mjs';

const ANSWERS = new URL('../../crates/grimorio-scryfall/tests/respostas/', import.meta.url);

const BIG = 1000;
const LIST = `4 Opt
2 Contramágica
1 Cancel (zzz) 9
1 Carta Que Nao Existe

Sideboard
1 Kodama's Reach`;

/**
 * Roda na página, no lugar do `fetch` do Scryfall. `isOffline` finge que a rede caiu,
 * `held` é uma promessa que segura as respostas, e com `falls` o banco cai no próximo pedido.
 */
function fakeScryfall(cards) {
  const { fetch } = globalThis;
  const same = (one, other) =>
    Boolean(one && other) && one.localeCompare(other, 'pt', { sensitivity: 'base' }) === 0;
  const reply = (status, body) =>
    new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json' } });
  // As da lista grande não existem: cada nome vira uma carta.
  const invented = (name) => {
    const number = name?.match(/^Carta de prova (\d+)$/)?.[1].padStart(12, '0');
    const id = (start) => `${start}0000000-0000-4000-8000-${number}`;
    const card = cards.find((card) => card.name === 'Opt' && card.lang === 'en');
    return number && { ...card, name, id: id('a'), oracle_id: id('b') };
  };
  const collection = ({ identifiers }) => {
    const found = identifiers.map(({ name, set, collector_number: number }) =>
      invented(name) ?? cards.find((card) => {
        if (set && card.set !== set) return false;
        return number ? card.collector_number === number : card.lang === 'en' && same(card.name, name);
      }),
    );
    return reply(200, {
      data: found.filter(Boolean),
      not_found: identifiers.filter((_, at) => !found[at]),
    });
  };
  const search = (address) => {
    const query = new URL(address).searchParams.get('q');
    const names = [...query.matchAll(/!"([^"]+)"/g)].map(([, name]) => name);
    const oracle = query.match(/oracleid:([\w-]+)/)?.[1];
    const lang = query.match(/ lang:(\w+) \(/)?.[1];
    const data = cards.filter((card) => {
      // `withheld` é a edição que a busca deixa de trazer.
      if (oracle) return card.oracle_id === oracle && card.set !== globalThis.withheld;
      const isAsked = names.some((name) => same(card.name, name) || same(card.printed_name, name));
      return isAsked && (!lang || card.lang === lang);
    });
    if (data.length) return reply(200, { data, has_more: false });
    return reply(404, { object: 'error', status: 404, code: 'not_found' });
  };
  globalThis.isOffline = false;
  globalThis.falls = false;
  // Quantas vezes se pediu ao banco para pôr cartas.
  globalThis.writes = 0;
  // Enquanto for uma lista, as quantidades trocadas ficam nela, sem chegar ao banco.
  globalThis.held = null;
  const { postMessage } = Worker.prototype;
  Worker.prototype.postMessage = function (...args) {
    if (held && JSON.stringify(args[0]).includes('set_quantity')) {
      held.push(() => postMessage.apply(this, args));
      return;
    }
    if (/add_card|replace_cards/.test(JSON.stringify(args[0]))) globalThis.writes += 1;
    if (!falls) return postMessage.apply(this, args);
    globalThis.falls = false;
    setTimeout(() => this.dispatchEvent(new ErrorEvent('error', { message: 'queda de prova' })));
  };
  globalThis.fetch = async (address, init) => {
    if (!String(address).startsWith('https://api.scryfall.com/')) return fetch(address, init);
    if (isOffline) throw new TypeError('sem rede');
    await globalThis.held;
    return init?.body ? collection(JSON.parse(init.body)) : search(address);
  };
}

/** Roda na página: o que as provas leem e tocam na tela. */
function tools() {
  const text = (node) => node?.textContent.replace(/\s+/g, ' ').trim() ?? '';
  const inDialog = (selector) => [...document.querySelectorAll(`dialog[open] ${selector}`)];
  const type = (field, value) => {
    field.value = value;
    field.dispatchEvent(new Event('input', { bubbles: true }));
  };
  // A tarefa mais longa desde a última pergunta: enquanto ela dura, a página não responde.
  let tasks = [];
  const observer = new PerformanceObserver((list) => tasks.push(...list.getEntries()));
  observer.observe({ type: 'longtask' });
  globalThis.ui = {
    longest: () => {
      const durations = [...tasks, ...observer.takeRecords()].map((task) => Math.round(task.duration));
      tasks = [];
      return Math.max(0, ...durations);
    },
    type,
    button: (label) => inDialog('button').find((button) => text(button).includes(label)),
    total: () => text(document.querySelector('.check-list .search-head p')),
    row: (name) => inDialog('.check-row').find((row) => text(row.querySelector('.card-name')) === name),
    names: () => inDialog('.check-row .card-name').map(text).join(', '),
    question: () => inDialog('.dialog-message').map(text).find((line) => line.startsWith('Das cartas')),
    // Zona, cópias e nome de cada linha do deck.
    deck: () =>
      [...document.querySelectorAll('.deck-cards .card-row')]
        .map((row) => {
          const zone = text(row.closest('section').querySelector('.rule-label')).split(' · ')[0];
          const copies = text(row.querySelector('.card-quantity')) || '1';
          return `${zone}: ${copies} ${text(row.querySelector('.card-name'))}`;
        })
        .sort()
        .join('; '),
  };
}

const files = (await readdir(ANSWERS)).filter((file) => file.endsWith('.json'));
const answers = await Promise.all(
  files.map(async (file) => JSON.parse(await readFile(new URL(file, ANSWERS), 'utf8'))),
);
const cards = new Map(answers.flatMap(({ body }) => body.data ?? []).map((card) => [card.id, card]));
// Duas cartas com o mesmo nome em português: a tela pede para escolher.
const twin = [...cards.values()].find((card) => card.lang === 'pt' && card.printed_name);
for (const [at, name] of ['Dupla Um', 'Dupla Dois'].entries()) {
  const id = (start) => `${start}0000000-0000-4000-8000-00000000000${at}`;
  const card = { ...twin, name, printed_name: 'Carta dupla', id: id('c'), oracle_id: id('d') };
  cards.set(card.id, card);
}
const script = `(${fakeScryfall})(${JSON.stringify([...cards.values()])}); (${tools})();`;

const errors = [];
// O site já é de outra montagem, e o arquivo da lista saiu de lá.
let hasMoved = false;
let hasRun = false;

const dist = process.argv[2] ?? 'dist';
const html = await readFile(join(dist, 'index.html'), 'utf8');
const answer = (path, res) => {
  if (!hasMoved) return false;
  if (path === '/') {
    const body = html.replace(/grimorio-web-[0-9a-f]+/g, 'grimorio-web-0');
    res.writeHead(200, { 'content-type': 'text/html; charset=utf-8' }).end(body);
    return true;
  }
  if (!path.startsWith('/grimorio-web-split-data-')) return false;
  res.writeHead(404).end();
  return true;
};

async function prove(browser, origin) {
  // As imagens das cartas são de fora, e aqui nenhuma vem.
  browser.listen((message) => {
    const error = errorIn(message);
    // A recusa de propósito também vai ao console, e o arquivo que saiu do site de propósito.
    const isKnown = error?.includes('cards.scryfall.io')
      || error?.includes('somar a lista ao deck')
      || (hasMoved && error?.includes('/grimorio-web-split-data-'));
    if (error && !isKnown) errors.push(error);
  });
  const { run, until, send } = await openTab(browser, `${origin}/`, script);
  await send('Runtime.enable');
  await send('Log.enable');
  await send('Network.enable');
  await send('Network.setBlockedURLs', { urls: ['*cards.scryfall.io*'] });

  const press = async (label) => {
    await until(`"${label}"`, `ui.button('${label}') && !ui.button('${label}').disabled`);
    await run(`ui.button('${label}').click()`);
  };
  const expect = (what, wanted, found) => {
    if (wanted !== found) throw new Error(`${what}:\n    esperava ${wanted}\n    veio     ${found}`);
    console.log(`passou ${what}`);
  };
  const paste = async (list) => {
    await until('o menu do deck', `document.querySelector('[aria-label="Menu do deck"]')`);
    await run(`document.querySelector('[aria-label="Menu do deck"]').click()`);
    await press('Importar lista');
    await until('o campo', `document.querySelector('dialog[open] textarea')`);
    await run(`ui.type(document.querySelector('dialog[open] textarea'), ${JSON.stringify(list)})`);
    await press('Conferir');
    await until('a conferência', 'ui.total()');
  };
  // Recarregada, a tela só sabe o que está no banco.
  const saved = async (what, wanted, said) => {
    await until('a janela fechada', `!document.querySelector('dialog[open]')`);
    await until('o aviso de que gravou', `document.querySelector('.deck-done').textContent.trim()`);
    expect(`${what}: diz que gravou`, said, await run(`document.querySelector('.deck-done').textContent.trim()`));
    await until(`${what} na tela`, `ui.deck() === ${JSON.stringify(wanted)}`).catch(async (error) => {
      const seen = await run('ui.deck()').catch(() => 'nada: ela não respondeu');
      throw new Error(`${error.message}\n  a tela tem ${seen}`);
    });
    await until('o fim da gravação', `!document.querySelector('.deck-cards .card-note')`);
    await run('globalThis.isOld = true');
    await send('Page.reload');
    await until('o deck recarregado', '!globalThis.isOld && globalThis.ui?.deck()');
    expect(`${what}, também no banco`, wanted, await run('ui.deck()'));
  };

  // Na mesma ordem do `ui.deck()`.
  const deck = (counter, opt, brainstorm = 1) =>
    [
      `Mágicas instantâneas: ${brainstorm} Brainstorm`,
      'Mágicas instantâneas: 1 Cancel',
      `Mágicas instantâneas: ${counter} Contramágica`,
      `Mágicas instantâneas: ${opt} Opt`,
      "Sideboard: 1 Kodama's Reach",
    ]
      .sort()
      .join('; ');
  // A resposta de uma linha chega enquanto se digita noutra.
  const editTwo = async () => {
    const known = Array.from({ length: 45 }, (_, at) => `1 Carta de prova ${at + 1}`);
    await paste(['# minha lista', '1 Errada um', '1 Errada dois', '1 Carta dupla', ...known].join('\n'));
    await until('todas as linhas', `document.querySelectorAll('.check-row').length === 48`);
    const ignored = `document.querySelector('.check-ignored').textContent.replace(/\\s+/g, ' ').trim()`;
    expect(
      'a linha ignorada é dita',
      '1 linha não é carta e ficou de foraLinha 1: "# minha lista"',
      await run(ignored),
    );
    await run(`{
      document.querySelector('.check-list').isSame = true;
      globalThis.held = new Promise((ok) => { globalThis.release = ok; });
      const first = ui.row('1 Errada um').querySelector('input');
      // Uma que o aparelho ainda não viu: a conhecida não vai à rede, e não esperaria.
      ui.type(first, '1 Cast Down');
      first.form.requestSubmit();
      const second = ui.row('1 Errada dois').querySelector('input');
      second.focus();
      ui.type(second, '1 Pela meta');
    }`);
    await until('a linha à espera', `ui.row('1 Errada um').textContent.includes('Procurando')`);
    await run('release()');
    await until('a linha corrigida', `ui.row('1 Cast Down')`);
    const kept = `JSON.stringify([
      document.querySelector('.check-list').isSame,
      document.activeElement === ui.row('1 Errada dois').querySelector('input'),
      document.activeElement.value,
    ])`;
    expect('o que se digita noutra linha fica, com o foco', '[true,true,"1 Pela meta"]', await run(kept));
    await run(`{
      const select = ui.row('1 Carta dupla').querySelector('select');
      select.focus();
      select.selectedIndex = 1;
      select.dispatchEvent(new Event('change', { bubbles: true }));
    }`);
    await until('a carta escolhida', `ui.total().includes('47 entram')`);
    const picked = `document.querySelector('.check-list').isSame && document.activeElement.matches('.check-row select')`;
    expect('escolher entre cartas de mesmo nome não tira o foco', true, await run(picked));
    await press('Voltar ao texto');
  };

  // As linhas só trocam de lugar quando "Procurar de novo" termina, e sem o foco numa delas.
  const searchAgain = async () => {
    await until('o texto', `document.querySelector('dialog[open] textarea')`);
    const list = ['1 Carta de prova 1', '1 Errada um', '1 Errada dois', '1 Errada quatro'].join('\n');
    await run(`ui.type(document.querySelector('dialog[open] textarea'), ${JSON.stringify(list)})`);
    await press('Conferir');
    await until('a conferência', 'ui.total()');
    // Corrigida sem rede, a linha fica à espera de "Procurar de novo".
    const fixOffline = async (line, name) => {
      await run('isOffline = true');
      await run(`{
        const field = ui.row('${line}').querySelector('input');
        ui.type(field, '${name}');
        field.form.requestSubmit();
      }`);
      await until('a linha sem resposta', `ui.button('sem resposta') && !ui.button('sem resposta').disabled`);
      await run('isOffline = false');
    };
    const state = `JSON.stringify([
      ui.names(),
      document.activeElement === ui.row('1 Errada dois').querySelector('input'),
      ui.row('1 Errada dois').querySelector('input').value,
    ])`;

    await fixOffline('1 Errada um', '1 Carta de prova 46');
    await run('globalThis.held = new Promise((ok) => { globalThis.release = ok; }); 0');
    await press('sem resposta');
    await run(`{
      const field = ui.row('1 Errada dois').querySelector('input');
      field.focus();
      ui.type(field, '1 Pela meta');
    }`);
    await run('release()');
    await until('a resposta', `ui.total().includes('2 entram')`);
    expect(
      'com o foco numa linha, nenhuma troca de lugar',
      '["1 Carta de prova 46, 1 Errada dois, 1 Errada quatro, 1 Carta de prova 1",true,"1 Pela meta"]',
      await run(state),
    );

    await fixOffline('1 Errada quatro', '1 Carta de prova 47');
    await run(`document.querySelector('.check-list').focus()`);
    await press('sem resposta');
    await until('a resposta', `ui.total().includes('3 entram')`);
    expect(
      'sem o foco, a que pede algo vem para a frente com o texto digitado',
      '["1 Errada dois, 1 Carta de prova 1, 1 Carta de prova 46, 1 Carta de prova 47",false,"1 Pela meta"]',
      await run(state),
    );
    await press('Voltar ao texto');
  };

  // Mais cópias do que cabem numa linha: o banco recusa, e a conferência continua ali.
  const failToAdd = async () => {
    await until('o texto', `document.querySelector('dialog[open] textarea')`);
    await run(`ui.type(document.querySelector('dialog[open] textarea'), '4294967295 Opt')`);
    await press('Conferir');
    await until('a conferência', 'ui.total()');
    await press('Somar ao deck');
    await until('o aviso de falha', `document.querySelector('.check-failed').textContent.trim()`);
    const after = `JSON.stringify([ui.names(), document.querySelector('.check-failed').textContent.trim()])`;
    expect(
      'a soma que não cabe devolve a conferência',
      '["4294967295 Opt","A lista não foi gravada. O que você conferiu continua aqui."]',
      await run(after),
    );
    await press('Voltar ao texto');
    await press('Cancelar');
    await press('Fechar');
    await until('as janelas fechadas', `!document.querySelector('dialog[open]')`);
    expect('e não muda o deck', deck(3, 2), await run('ui.deck()'));
  };

  const found = `[...document.querySelectorAll('dialog[open] .found-cards .card-open')]
    .find((card) => card.querySelector('.card-name').textContent.trim() === 'Opt')`;
  const findOpt = async () => {
    await run(`document.querySelector('[aria-label="Adicionar carta"]').click()`);
    const field = `document.querySelector('dialog[open] input[aria-label="Nome da carta"]')`;
    await until('o campo da busca', field);
    await run(`ui.type(${field}, 'Opt')`);
    await until('a carta achada', found);
  };

  // A edição escolhida sem rede fica, mesmo que a busca de depois não a traga.
  const keepEdition = async () => {
    const list = `document.querySelector('.card-choice select')`;
    const isIdle = `${list}?.options.length > 1 && !document.querySelector('.card-choice').textContent.includes('Procurando')`;
    await findOpt();
    await run(`${found}.click()`);
    await until('as edições', isIdle);
    await press('Cancelar');
    await until('a escolha fechada', `!document.querySelector('.card-choice')`);
    await run('globalThis.isOffline = true');
    await run(`${found}.click()`);
    await until('o erro da busca', `${isIdle} && ui.button('Tentar de novo')`);
    const code = await run(`(() => {
      const list = ${list};
      list.selectedIndex = list.selectedIndex ? 0 : 1;
      list.dispatchEvent(new Event('change', { bubbles: true }));
      return list.selectedOptions[0].text.match(/TDC|WOC|XLN/)[0];
    })()`);
    await run(`globalThis.isOffline = false; globalThis.withheld = '${code.toLowerCase()}'`);
    await press('Tentar de novo');
    await until('a busca voltou', `${isIdle} && !ui.button('Tentar de novo')`);
    expect('a edição escolhida fica no deck', code, await run(`${list}.selectedOptions[0].text.match(/TDC|WOC|XLN/)[0]`));
    await run('globalThis.withheld = null');
    await press('Cancelar');
    await until('a escolha fechada', `!document.querySelector('.card-choice')`);
    await press('Fechar');
    await until('a busca fechada', `!document.querySelector('dialog[open]')`);
  };

  // A carta da busca, com dois cliques na mesma hora.
  const addTwice = async () => {
    // Depois das outras buscas, ela pode vir na edição em português.
    const copies = `[...document.querySelectorAll('.deck-cards .card-row')]
      .filter((row) => ['Opt', 'Optar'].includes(row.querySelector('.card-name').textContent.trim()))
      .reduce((sum, row) => sum + Number(row.querySelector('.card-quantity')?.textContent.match(/\\d+/)?.[0] ?? 1), 0)`;
    const before = await run(copies);
    await findOpt();
    const size = (width, height) => send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: true });
    await size(360, 740);
    await run(`${found}.click()`);
    const add = `document.querySelector('.card-choice button[type="submit"]')`;
    await until('"Adicionar"', `${add} && !${add}.disabled`);
    // Abre no alto, e o foco começa no nome da carta. Dali, o Tab vai à primeira lista.
    const start = `(() => { const active = document.activeElement; return [active.className || active.tagName, active.ariaLabel, active.closest('dialog')?.scrollTop].join(); })()`;
    expect('a janela abre no nome da carta', 'card-choice,Opt,0', await run(start));
    for (const type of ['keyDown', 'keyUp']) await send('Input.dispatchKeyEvent', { type, key: 'Tab', code: 'Tab', windowsVirtualKeyCode: 9 });
    expect('e o Tab vai à edição', true, await run(`document.activeElement === document.querySelector('.card-choice select')`));
    await send('Emulation.clearDeviceMetricsOverride');
    await run(`{ const add = ${add}; writes = 0; add.click(); add.click(); }`);
    await until('a carta gravada', `writes && !document.querySelector('.card-choice')
      && !document.querySelector('.deck-cards .card-note')`);
    expect('dois cliques seguidos põem a carta da busca uma vez', 1, await run('writes'));
    await run('globalThis.isOld = true');
    await send('Page.reload');
    await until('o deck recarregado', `!globalThis.isOld && globalThis.ui?.deck()`);
    expect('e no banco há uma cópia a mais', before + 1, await run(copies));
  };

  // Duas mudanças num deck, o banco sem responder, e o site já em outra montagem: a janela
  // aberta noutro deck só deixa recarregar depois das duas. A página acabou de recarregar, e
  // o arquivo da lista ainda não veio.
  const leaveWriting = async () => {
    await run('held = []');
    for (const name of ['Opt', 'Contramágica']) {
      await run(`document.querySelector('[aria-label^="Quantidade de ${name}:"]').click()`);
      await until('a quantidade', `document.querySelector('dialog[open] .stepper')`);
      await run(`document.querySelector('dialog[open] [aria-label="Uma a mais"]').click()`);
      await run(`document.querySelector('dialog[open] form').requestSubmit()`);
      await until('a janela fechada', `!document.querySelector('dialog[open]')`);
    }
    hasMoved = true;
    await run('history.back()');
    await until('a lista de decks', `document.querySelector('.fab[data-new-deck]')`);
    await run(`document.querySelector('.fab').click()`);
    await until('o nome do deck', `document.querySelector('dialog[open] input')`);
    await run(`ui.type(document.querySelector('dialog[open] input'), 'Outro')`);
    await run(`document.querySelector('dialog[open] input').form.requestSubmit()`);
    await until('o outro deck', `!document.querySelector('.card-row') && document.querySelector('[aria-label="Menu do deck"]')`);
    await run(`document.querySelector('[aria-label="Menu do deck"]').click()`);
    await press('Importar lista');
    await until('"Recarregar"', `ui.button('Recarregar')`);
    expect('"Recarregar" espera o que falta gravar em outro deck', true, await run(`ui.button('Recarregar').disabled`));
    // A primeira sai, e a segunda, que esperava por ela, é pedida.
    await run('held.shift()()');
    await until('a segunda mudança pedida', 'held.length === 1');
    expect('também a segunda mudança', true, await run(`ui.button('Recarregar').disabled`));
    await run('held.shift()()');
    await until('"Recarregar" depois das duas', `!ui.button('Recarregar').disabled`);
    console.log('passou "Recarregar" liberado depois das duas');
  };

  // Depois da falha, "Tentar de novo" só existe enquanto a lista é a que falhou.
  const changeAfterFailing = async () => {
    const fail = async () => {
      await run('falls = true');
      await press('Somar ao deck');
      await until('o aviso de falha', `document.querySelector('.check-failed').textContent.trim()`);
    };
    // Fechada a janela da lista, aparece a da falha.
    const close = async () => {
      await run(`document.querySelector('dialog[open]').dispatchEvent(new Event('cancel', { cancelable: true }))`);
      await until('a janela da falha', `ui.button('Fechar')`);
    };
    const canRetry = `Boolean(ui.button('Tentar de novo'))`;

    await paste('1 Opt\n1 Errada um');
    await fail();
    await run(`{
      const field = ui.row('1 Errada um').querySelector('input');
      ui.type(field, '1 Brainstorm');
      field.form.requestSubmit();
    }`);
    await until('a linha corrigida', `ui.total().includes('2 entram')`);
    await close();
    expect('corrigida depois da falha, a lista antiga não se repete', false, await run(canRetry));
    await press('Fechar');
    await until('as janelas fechadas', `!document.querySelector('dialog[open]')`);
    expect('e o deck não mudou', deck(3, 2), await run('ui.deck()'));

    await run(`document.querySelector('[aria-label="Menu do deck"]').click()`);
    await press('Importar lista');
    await until('a conferência', 'ui.total()');
    expect('a lista corrigida continua lá', '1 Brainstorm, 1 Opt', await run('ui.names()'));
    await fail();
    await close();
    await press('Tentar de novo');
    const both = deck(3, 3, 2);
    await saved('repetida sem mudança', both, 'Lista somada ao deck. O deck tem agora 10 cartas.');

    await paste('1 Opt');
    await fail();
    await press('Voltar ao texto');
    await press('Cancelar');
    await until('a janela da falha', `ui.button('Fechar')`);
    expect('de volta ao texto, a lista antiga não se repete', false, await run(canRetry));
    await press('Fechar');
    await until('as janelas fechadas', `!document.querySelector('dialog[open]')`);
    expect('e o deck continua igual', both, await run('ui.deck()'));
  };

  const newDeck = async (name) => {
    await until('a lista de decks', `document.querySelector('.fab[data-new-deck]')`);
    await run(`document.querySelector('.fab').click()`);
    await until('o nome do deck', `document.querySelector('dialog[open] input')`);
    await run(`ui.type(document.querySelector('dialog[open] input'), '${name}')`);
    await run(`document.querySelector('dialog[open] input').form.requestSubmit()`);
    await until('o deck aberto', `document.querySelector('.deck-layout') && !document.querySelector('dialog[open]')`);
  };

  // Mil linhas num deck com limite, e cem delas pedem mais do que cabe: um aviso só, que se abre.
  const cutTheList = async () => {
    await newDeck('Com limite');
    await run('history.back()');
    await until('o deck na lista', `document.querySelector('[aria-label="Menu de Com limite"]')`);
    await run(`document.querySelector('[aria-label="Menu de Com limite"]').click()`);
    await press('Definir formato');
    const modern = `[...document.querySelectorAll('dialog[open] button')].find((one) => one.textContent.trim() === 'Modern')`;
    await until('os formatos', modern);
    await run(`${modern}.click()`);
    await until('a janela fechada', `!document.querySelector('dialog[open]')`);
    await run(`document.querySelector('.deck-link').click()`);
    // Longe das outras provas, que contam com cartas que o aparelho ainda não viu.
    await paste(Array.from({ length: BIG }, (_, at) => `${at % 10 ? 1 : 6} Carta de prova ${at + 5001}`).join('\n'));
    await until('a lista pronta', `ui.button('Somar ao deck') && !ui.button('Somar ao deck').disabled`);
    await press('Somar ao deck');
    const summary = `document.querySelector('dialog[open] .over-limit-more summary')?.textContent.trim()`;
    await until('o aviso do que ficou de fora', summary);
    expect('um aviso só, com a conta', '100 cartas passaram do limite: 200 cópias ficaram de fora', await run(summary));
    expect('as cartas, ao abrir', 100, await run(`document.querySelectorAll('dialog[open] .over-limit li').length`));
    expect(
      'e quanto entrou de cada uma',
      'Carta de prova 5001: entraram 4, e 2 ficaram de fora. O limite é 4.',
      await run(`document.querySelector('dialog[open] .over-limit li').textContent.trim()`),
    );
    expect(
      'a tela do deck não diz que entrou tudo',
      'A lista entrou até o limite de cópias do formato. O deck tem agora 1300 cartas.',
      await run(`document.querySelector('.deck-done').textContent.trim()`),
    );
    await press('Entendi');
    await run('globalThis.isOld = true');
    await send('Page.reload');
    const copies = `[...document.querySelectorAll('.deck-cards .card-row')]
      .reduce((sum, row) => sum + Number(row.querySelector('.card-quantity')?.textContent ?? 1), 0)`;
    await until('a lista cortada no banco', `!globalThis.isOld && document.querySelectorAll('.deck-cards .card-row').length === ${BIG}`);
    expect('no banco, só o que cabe', 1300, await run(copies));
    await run('history.back()');
  };

  await cutTheList();
  await newDeck('Prova');

  await run('isOffline = true');
  await paste(LIST);
  const none = '5 linhas lidas: 0 entram no deck, com 0 cartas. 5 ficam de fora.';
  expect('sem rede, nenhuma entra e nenhuma some', none, await run('ui.total()'));
  expect('sem carta, não se grava', true, await run(`ui.button('Somar ao deck').disabled`));

  await run('isOffline = false');
  await press('sem resposta');
  const four = '5 linhas lidas: 4 entram no deck, com 8 cartas. 1 fica de fora.';
  await until('as linhas com a rede de volta', `ui.total() === '${four}'`);
  expect(
    'procurar de novo traz para a frente as que pedem algo',
    '1 Cancel, 1 Carta Que Nao Existe, 4 Opt, 2 Contramágica, 1 Kodama\'s Reach',
    await run('ui.names()'),
  );
  const notice = await run(`ui.row('1 Cancel').querySelector('.check-notice').textContent`);
  expect('a edição trocada diz a pedida', true, notice.startsWith('A lista pede a edição ZZZ 9,'));

  await run(`{
    const field = ui.row('1 Carta Que Nao Existe').querySelector('input');
    ui.type(field, '1 Brainstorm');
    field.form.requestSubmit();
  }`);
  const five = '5 linhas lidas: 5 entram no deck, com 9 cartas.';
  await until('a linha corrigida', `ui.total() === '${five}'`);
  expect('a linha corrigida entra', five, await run('ui.total()'));

  await press('Somar ao deck');
  await saved('a lista somada', deck(2, 4), 'Lista somada ao deck. O deck tem agora 9 cartas.');

  await paste('3 Opt\n1 Contramágica');
  const isDone = `writes && !document.querySelector('dialog[open], .deck-cards .card-note')
    && document.querySelector('.deck-done').textContent.trim()`;
  // Dois cliques na mesma hora, antes de o botão se desligar.
  await run(`{ const add = ui.button('Somar ao deck'); writes = 0; add.click(); add.click(); }`);
  await until('a janela fechada, sem nada por gravar', isDone);
  expect('dois cliques seguidos somam uma vez', 1, await run('writes'));
  const more = 'Lista somada ao deck. O deck tem agora 13 cartas.';
  await saved('somada de novo, nas mesmas linhas', deck(3, 7), more);

  await paste('2 Opt');
  await press('Deixar com a quantidade da lista');
  await until('a pergunta', 'ui.question()');
  expect(
    'a troca diz o que sai e o que entra',
    'Das cartas da lista, 5 cópias saem do deck e nenhuma cópia entra. As cartas que não estão na lista ficam como estão.',
    await run('ui.question()'),
  );
  const confirm = `[...document.querySelectorAll('dialog[open] button')].find((button) => button.textContent.trim() === 'Trocar')`;
  await run(`{ const swap = ${confirm}; writes = 0; swap.click(); swap.click(); }`);
  await until('a janela fechada, sem nada por gravar', isDone);
  expect('com dois cliques, a pergunta da troca só responde uma vez', 1, await run('writes'));
  const less = 'Quantidades trocadas pelas da lista. O deck tem agora 8 cartas.';
  await saved('a quantidade trocada', deck(3, 2), less);

  await paste('2 Opt (XLN) 65');
  await press('Deixar com a quantidade da lista');
  await until('a pergunta', 'ui.question()');
  expect(
    'a troca de edição é dita',
    'Das cartas da lista, nenhuma cópia sai do deck e nenhuma cópia entra. 2 cópias mudam de edição ou de acabamento. As cartas que não estão na lista ficam como estão.',
    await run('ui.question()'),
  );
  await run(`${confirm}.click()`);
  await saved('a edição trocada', deck(3, 2), less);
  const meta = `[...document.querySelectorAll('.deck-cards .card-row')].find((row) => row.textContent.includes('Opt')).querySelector('.card-meta').textContent`;
  expect('a edição é a da lista', true, (await run(meta)).includes('XLN'));
  expect('e o idioma dela', true, /EN\s*inglês/.test(await run(meta)));

  await editTwo();
  await searchAgain();
  await failToAdd();
  await changeAfterFailing();

  // A lista de uma coleção, com o processador quatro vezes mais lento, como o de um celular.
  await send('Emulation.setCPUThrottlingRate', { rate: 4 });
  await run('ui.longest()');
  await paste(Array.from({ length: BIG }, (_, at) => `1 Carta de prova ${at + 1}`).join('\n'));
  await until('todas as linhas', `document.querySelectorAll('.check-row').length === ${BIG}`);
  await sleep(1000);
  const checking = await run('ui.longest()');
  const all = `${BIG} linhas lidas: ${BIG} entram no deck, com ${BIG} cartas.`;
  expect('a lista grande entra inteira', all, await run('ui.total()'));
  await press('Somar ao deck');
  const rows = `document.querySelectorAll('.deck-cards .card-row').length`;
  await until('a lista grande no deck', `${rows} === ${BIG + 5}`);
  await until('o fim da gravação', `!document.querySelector('.deck-cards .card-note')`);
  await sleep(1000);
  const adding = await run('ui.longest()');
  await run('globalThis.isOld = true');
  await send('Page.reload');
  await until('a lista grande no banco', `!globalThis.isOld && ${rows} === ${BIG + 5}`);
  await sleep(1000);
  const opening = await run('ui.longest()');
  console.log(`tarefa mais longa com ${BIG} linhas: ${checking} ms na conferência, ${adding} ms no somar, ${opening} ms ao abrir o deck`);
  await send('Emulation.setCPUThrottlingRate', { rate: 1 });
  await keepEdition();
  await addTwice();
  await leaveWriting();
  hasRun = true;
}

try {
  await withChrome(dist, prove, answer);
  if (!hasRun) throw new Error('não rodou');
  if (errors.length) throw new Error(`erros no console: ${errors.join('; ')}`);
} catch (error) {
  console.log(`FALHOU ${error.message}`);
  process.exitCode = 1;
}
