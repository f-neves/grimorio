// A tela da câmera, com o leitor e a gravação de mentira da montagem de desenvolvimento
// (crates/grimorio-web/src/memory/scan.rs). Nenhuma câmera, e nada toca na coleção.
//
//   tools/ci/dev-page.sh <pasta>
//   node tools/ci/scan.mjs <pasta> [pedaços do nome de um caso]
//
// Com `CAPTURES=<pasta>`, guarda ali uma imagem de cada tamanho de tela.
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { errorIn, openTab, sleep, withChrome } from './chrome.mjs';

const [dist = 'dist', ...wanted] = process.argv.slice(2);
const captures = process.env.CAPTURES;
/** Depois de um botão mudar, o toque só vale passado este tempo (`SETTLE_MS` da tela). */
const SETTLED = 550;

const print = (name, number, more = {}) => ({
  card: 1, oracle_id: name, name, set: 'abc', number, set_name: 'Edição inventada', released_at: '2009-07-17',
  kind: 'Regular', printed_set: 'abc', printed_number: number, printed_total: null, has_token: false,
  has_named_token: false, titles: [], langs: [], finishes: ['Nonfoil', 'Foil'], ...more,
});
const decision = (outcome, more = {}) => ({
  outcome, why: 'FooterAndName', is_final: true, by_choice: false, lang: null, maybe_foil: false,
  maybe_token: false, name_distance: 0, ...more,
});
const enter = (name, number) => decision({ Enter: print(name, number) });

const LANG = { lang: 'pt', is_known: true };
const doubt = (name, ...numbers) => decision({ AskPrint: { prints: numbers.map((number) => print(name, number)), has_more: false } });

const TAP = { x: 0, y: 0 };

/** O que os casos fazem com a tela. */
async function screen(browser, origin, { storage = {}, width = 360, height = 740, letter = 1 } = {}) {
  const set = Object.entries(storage).map(([key, value]) => `sessionStorage.setItem(${JSON.stringify(key)}, ${JSON.stringify(value)});`);
  const tab = await openTab(browser, 'about:blank');
  await tab.send('Runtime.enable');
  await tab.send('Log.enable');
  await tab.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 2, mobile: true });
  await tab.send('Emulation.setTouchEmulationEnabled', { enabled: true });
  await tab.send('Page.addScriptToEvaluateOnNewDocument', {
    source: `if (!sessionStorage.length) { ${set.join(' ')} sessionStorage.setItem('prova', '1'); }
      document.addEventListener('DOMContentLoaded', () => {
        const style = document.createElement('style');
        style.textContent = 'html { font-size: ${100 * letter}% }';
        document.head.append(style);
      });
      globalThis.leitor = (...events) => events.forEach((event) => dispatchEvent(new CustomEvent('leitor', { detail: JSON.stringify(event) })));
      globalThis.botao = (label, most = 'button') => [...document.querySelectorAll(most)].find((one) => one.textContent.trim() === label && !one.classList.contains('away'));
      globalThis.linha = (name) => [...document.querySelectorAll('.scan-line')].find((one) => one.querySelector('h3').textContent === name);
      globalThis.texto = (where) => document.querySelector(where)?.textContent.trim() ?? '';`,
  });
  await tab.send('Page.navigate', { url: `${origin}/camera` });
  const t = {
    ...tab,
    read: (...events) => tab.run(`leitor(${events.map((event) => JSON.stringify(event)).join(', ')})`),
    says: (what, where = '.scan-told') => tab.until(`"${what}" em ${where}`, `texto(${JSON.stringify(where)}).includes(${JSON.stringify(what)})`),
    title: (what) => t.says(what, '.scan-title'),
    /** O que a câmera lê, com uma pergunta embaixo. */
    hint: (what) => t.says(what, '.scan-hint'),
    foot: (what) => t.until(`o pé "${what}"`, `texto('.scan-count') === ${JSON.stringify(what)}`),
    gone: (what) => tab.until(`sem ${what}`, `!document.querySelector(${JSON.stringify(what)})`),
    set: (key, value) => tab.run(`sessionStorage.setItem(${JSON.stringify(key)}, ${JSON.stringify(value)})`),
    async batch() {
      return JSON.parse((await tab.run(`sessionStorage.getItem('leva-gravada')`)) ?? '{"cards":[]}');
    },
    /** As cópias de cada carta que entrou. */
    async kept() {
      const { cards } = await t.batch();
      const entered = cards.filter(({ card }) => card.state.In);
      return Object.fromEntries(entered.map(({ no, card }) => [`${no} ${card.name}`, card.copies]));
    },
    /** Uma carta como está guardada. */
    async card(no) {
      return (await t.batch()).cards.find((one) => one.no === no)?.card;
    },
    async asked() {
      return ((await tab.run(`sessionStorage.getItem('leitor-pedidos')`)) ?? '').trim().split(' ').filter((one) => one !== 'set_area');
    },
    /** Espera a gravação chegar a isto. */
    async will(what, read, expected) {
      const until = Date.now() + 3000;
      let got = await read();
      while (JSON.stringify(got) !== JSON.stringify(expected) && Date.now() < until) {
        await sleep(50);
        got = await read();
      }
      same(what, got, expected);
    },
    async place(what) {
      const place = JSON.parse(await tab.run(`(() => { const one = ${what}; if (!one) return 'null';
        const { x, y, width, height } = one.getBoundingClientRect(); return JSON.stringify({ x, y, width, height }); })()`));
      if (!place) throw new Error(`não achei ${what}`);
      return place;
    },
    async down(what) {
      await tab.run(`${what}?.scrollIntoView({ block: 'nearest' })`);
      const { x, y, width, height } = await t.place(what);
      Object.assign(TAP, { x: x + width / 2, y: y + height / 2 });
      await tab.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ ...TAP }] });
    },
    up: () => tab.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] }),
    /** Um toque, sem esperar nada antes. */
    async quick(what) {
      await t.down(what);
      await t.up();
    },
    /** Um toque de quem viu o botão. */
    async tap(label, most) {
      const what = `botao(${JSON.stringify(label)}${most ? `, ${JSON.stringify(most)}` : ''})`;
      await tab.until(`o botão ${label}`, what);
      await sleep(SETTLED);
      await t.quick(what);
    },
    async start() {
      await t.tap('Iniciar');
      await tab.until('a leitura', `botao('Pausar')`);
    },
  };
  return t;
}

function same(what, got, expected) {
  const [one, other] = [JSON.stringify(got), JSON.stringify(expected)];
  if (one !== other) throw new Error(`${what}: veio ${one}, e era ${other}`);
}

const CASES = {
  async 'uma carta, do nome ao entrou, sem nada sair do lugar'(open) {
    const t = await open({ storage: { 'banco-espera': '600' } });
    await t.title('Pronto para ler');
    await t.until('a pausa', `texto('.scan-hint').includes('Pausada')`);
    await t.start();
    await t.title('Ponha a carta na moldura');
    same('pedidos antes da carta', await t.asked(), ['status', 'open', 'start']);
    await t.read({ leu: 1, nome: 'Raposa do Vale' });
    await t.title('Raposa do Vale');
    await t.says('Vendo a edição…');
    const before = await t.place(`document.querySelector('.scan-acts')`);
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.says('Gravando…');
    same('gravada antes da resposta', await t.kept(), {});
    await t.says('✓ Entrou. ABC 146 · 2009 · comum');
    same('os botões', await t.place(`document.querySelector('.scan-acts')`), before);
    same('gravada', await t.kept(), { '1 Raposa do Vale': 1 });
    await t.until('a frase falada', `texto('.scan-page > .unseen') === 'Raposa do Vale, ABC 146, entrou.'`);
    await t.until('a conta', `texto('.scan-count') === 'Leva · 1'`);
  },

  async 'cópias a mais, desfazer e pôr de volta, com toques seguidos'(open) {
    const t = await open({ storage: { 'banco-espera': '150' } });
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.tap('+1 cópia');
    await t.quick(`botao('+1 cópia')`);
    await t.quick(`botao('+1 cópia')`);
    await t.says('4 cópias');
    same('quatro', await t.kept(), { '1 Raposa do Vale': 4 });
    // O dedo que sobra não refaz o que se desfez.
    const { x, y } = await t.place(`botao('Desfazer')`);
    await t.tap('Desfazer');
    for (let at = 0; at < 3; at += 1) await t.quick(`document.elementFromPoint(${x + 5}, ${y + 5})`);
    await t.says('Desfeita. Não está na coleção.');
    await sleep(SETTLED);
    same('nenhuma', await t.kept(), { '1 Raposa do Vale': 0 });
    await t.tap('Pôr de volta');
    await t.says('✓ Entrou.');
    same('uma', await t.kept(), { '1 Raposa do Vale': 1 });
    // O Enter segurado soma uma vez só.
    await sleep(SETTLED);
    await t.run(`botao('+1 cópia').focus()`);
    const key = { key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13, text: '\r' };
    await t.send('Input.dispatchKeyEvent', { type: 'keyDown', ...key });
    for (let at = 0; at < 5; at += 1) await t.send('Input.dispatchKeyEvent', { type: 'keyDown', autoRepeat: true, ...key });
    await t.send('Input.dispatchKeyEvent', { type: 'keyUp', ...key });
    await t.says('2 cópias');
    await sleep(500);
    same('duas', await t.kept(), { '1 Raposa do Vale': 2 });
  },

  async 'o que começa numa carta e termina noutra não vale'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.says('✓ Entrou.');
    await sleep(SETTLED);
    // O dedo, por mais que demore.
    await t.down(`botao('Desfazer')`);
    await t.read({ leu: 2, decisao: enter('Coruja do Lago', '12') });
    await t.title('Coruja do Lago');
    await sleep(5500);
    await t.up();
    // O que desce logo depois da troca ia para a outra.
    await sleep(SETTLED);
    await t.read({ leu: 3, decisao: enter('Lobo da Neblina', '88') });
    await t.title('Lobo da Neblina');
    await t.quick(`botao('Desfazer', '.scan-acts button')`);
    // O Espaço, que só vale quando sobe.
    await sleep(SETTLED);
    await t.run(`botao('Desfazer', '.scan-acts button').focus()`);
    const space = { key: ' ', code: 'Space', windowsVirtualKeyCode: 32 };
    await t.send('Input.dispatchKeyEvent', { type: 'keyDown', text: ' ', ...space });
    await t.read({ leu: 4, decisao: enter('Ponte Antiga', '201') });
    await t.title('Ponte Antiga');
    await sleep(SETTLED);
    await t.send('Input.dispatchKeyEvent', { type: 'keyUp', ...space });
    await sleep(300);
    same('todas', await t.kept(), { '1 Raposa do Vale': 1, '2 Coruja do Lago': 1, '3 Lobo da Neblina': 1, '4 Ponte Antiga': 1 });
    // Sem troca, vale.
    await t.run(`botao('Desfazer', '.scan-acts button').focus()`);
    await t.send('Input.dispatchKeyEvent', { type: 'keyDown', text: ' ', ...space });
    await t.send('Input.dispatchKeyEvent', { type: 'keyUp', ...space });
    await t.says('Desfeita.');
    // O botão sumiu com o foco nele: o foco vai para o nome da carta.
    await t.until('o foco à vista', `document.activeElement.matches('.scan-title')`);
  },

  async 'a resposta velha fica com a carta dela'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, nome: 'Raposa do Vale' }, { leu: 2, nome: 'Coruja do Lago' });
    await t.title('Coruja do Lago');
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.until('a que entrou', `linha('Raposa do Vale').textContent.includes('✓ Entrou.')`);
    await t.title('Coruja do Lago');
    await t.says('Vendo a edição…');
    // Repetida, ou outra para a mesma carta, não muda nada.
    await t.read({ leu: 1, decisao: enter('Ponte Antiga', '201') }, { leu: 1, nome: 'Ponte Antiga' });
    await t.read({ leu: 2, decisao: { ...enter('Coruja do Lago', '12'), is_final: false } });
    await sleep(200);
    same('gravadas', await t.kept(), { '1 Raposa do Vale': 1 });
  },

  async 'troca no meio da leitura'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, nome: 'Raposa do Vale' });
    await t.until('a moldura cheia', `document.querySelector('.scan-frame.seen')`);
    await t.read({ saiu: 1 });
    // Do nome se sabe: falta a edição.
    await t.title('Raposa do Vale: de que edição?');
    await t.gone('.scan-frame.seen');
    await t.foot('Leva · 01 pergunta');
    // A resposta atrasada ainda vale, e não põe carta na câmera vazia.
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.says('✓ Entrou.');
    await sleep(200);
    await t.gone('.scan-frame.seen');
    same('gravada', await t.kept(), { '1 Raposa do Vale': 1 });
  },

  async 'a pergunta fica parada, e a câmera segue'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, decisao: enter('Ponte Antiga', '201') });
    await t.read({ leu: 2, decisao: doubt('Raposa do Vale', '146', '149', '152') });
    await t.title('Raposa do Vale: qual destas?');
    await t.says('A 2ª desta leva, depois de Ponte Antiga.', '.scan-place');
    await t.until('a mais provável', `document.querySelector('.scan-option.likely').textContent.includes('ABC 146')`);
    // Outra pergunta e outra certa, com o dedo já na opção: ele vale para a dele.
    await sleep(SETTLED);
    const second = `document.querySelectorAll('.scan-option')[1]`;
    const before = await t.place(second);
    await t.down(second);
    await t.read({ leu: 3, decisao: doubt('Coruja do Lago', '12', '15') }, { leu: 4, decisao: enter('Lobo da Neblina', '88') });
    await t.hint('✓ Lobo da Neblina');
    await t.foot('Leva · 22 perguntas');
    same('a opção', await t.place(second), before);
    await t.up();
    await t.title('Coruja do Lago: qual destas?');
    await t.will('a escolhida', async () => (await t.card(2)).state.In?.print.number, '149');
    same('nada entrou sozinho nela', (await t.card(2)).auto, null);
    // O dedo que sobra cai na pergunta nova e não responde.
    for (let at = 0; at < 3; at += 1) await t.quick(second);
    await sleep(300);
    await t.title('Coruja do Lago: qual destas?');
    // Também as perguntas se guardam.
    same('guardada', (await t.card(3)).state.Ask.prints.length, 2);
    // Outra pergunta na fila: "Depois" troca as duas de lugar.
    await t.read({ leu: 5, decisao: doubt('Raposa do Vale', '146', '149') });
    await t.foot('Leva · 32 perguntas');
    await t.tap('Depois');
    await t.title('Raposa do Vale: qual destas?');
    await t.tap('Deixar de fora');
    await t.title('Coruja do Lago: qual destas?');
    await t.will('de fora', async () => (await t.card(5)).state, { Out: 'Dropped' });
    await sleep(SETTLED);
    await t.quick(`document.querySelector('.scan-option')`);
    await t.foot('Leva · 4');
    same('todas', await t.kept(), { '1 Ponte Antiga': 1, '2 Raposa do Vale': 1, '3 Coruja do Lago': 1, '4 Lobo da Neblina': 1 });
  },

  async 'comum ou foil, e ficha'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, decisao: { ...enter('Raposa do Vale', '146'), maybe_foil: true } });
    await t.says('Qual é a sua?', '.scan-question');
    await t.tap('Foil');
    await t.says('✓ Entrou. ABC 146 · 2009 · foil');
    same('foil', (await t.card(1)).state.In.finish, 'Foil');
    // A estrela lida junto com a dúvida da edição: pergunta uma, e depois a outra.
    await t.read({ leu: 2, decisao: { ...doubt('Coruja do Lago', '12', '15'), maybe_foil: true } });
    await t.title('Coruja do Lago: qual destas?');
    await sleep(SETTLED);
    await t.quick(`document.querySelectorAll('.scan-option')[1]`);
    await t.title('Coruja do Lago, ABC 15');
    await t.tap('Comum');
    await t.says('✓ Entrou. ABC 15 · 2009 · comum');
    await t.read({ leu: 3, decisao: { ...enter('Lobo da Neblina', '88'), maybe_token: true } });
    await t.tap('É uma ficha');
    await t.says('É uma ficha. Não entra na coleção.');
    same('entraram', await t.kept(), { '1 Raposa do Vale': 1, '2 Coruja do Lago': 1 });
  },

  async 'a mesma carta de novo não soma sozinha'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.says('✓ Entrou.');
    // A do meio fica só no nome, e a seguinte também não entra.
    await t.read({ saiu: 1 }, { leu: 2, nome: 'Raposa do Vale' }, { leu: 3, decisao: enter('Raposa do Vale', '146') });
    await t.title('Vi Raposa do Vale outra vez.');
    same('uma', await t.kept(), { '1 Raposa do Vale': 1 });
    await t.tap('É a mesma');
    await t.says('Não somei.');
    await t.read({ leu: 2, decisao: enter('Raposa do Vale', '146') });
    await t.tap('É a mesma');
    // De novo três vezes: a pergunta é uma só.
    for (const leu of [4, 5, 6]) await t.read({ leu, nome: 'Raposa do Vale' }, { leu, decisao: enter('Raposa do Vale', '146') }, { saiu: leu });
    await t.title('Vi Raposa do Vale mais 3 vezes.');
    await t.foot('Leva · 11 pergunta');
    // Outra carta passa, e as respostas continuam ali.
    await t.read({ leu: 7, decisao: enter('Coruja do Lago', '12') });
    await t.hint('✓ Coruja do Lago');
    await t.tap('2');
    await t.title('Coruja do Lago');
    await t.will('três', t.kept, { '1 Raposa do Vale': 1, '4 Raposa do Vale': 2, '7 Coruja do Lago': 1 });
    // Com outra no meio, é cópia nova.
    await t.read({ leu: 8, decisao: enter('Raposa do Vale', '146') });
    await t.says('✓ Entrou.');
    same('mais uma', (await t.kept())['8 Raposa do Vale'], 1);
  },

  async 'corrigir pela lista, com todas as edições'(open) {
    const editions = ['146', '149', '152', '301'].map((number) => print('Raposa do Vale', number));
    const t = await open({ storage: { 'leitor-edicoes': JSON.stringify(editions), 'banco-falha': 'printings' } });
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.tap('+1 cópia');
    await t.says('2 cópias');
    await t.tap('Corrigir');
    await t.says('Não consegui ler as edições.', '.scan-question');
    await t.tap('Tentar de novo');
    await t.until('as quatro', `document.querySelectorAll('.scan-option').length === 4`);
    await t.tap('Voltar', '.scan-question button');
    await t.says('✓ Entrou. ABC 146');
    // Pela lista.
    await sleep(SETTLED);
    await t.quick(`document.querySelector('.scan-count')`);
    await t.says('Leva · 2 cópias', 'h1');
    same('a câmera parou', (await t.asked()).at(-1), 'pause');
    await t.tap('Corrigir');
    await t.until('as edições', `document.querySelectorAll('.scan-option').length === 4`);
    await sleep(SETTLED);
    await t.quick(`document.querySelectorAll('.scan-option')[3]`);
    await t.says('✓ Entrou. ABC 301 · 2009 · comum · 2 cópias');
    const { state, auto, copies } = await t.card(1);
    same('a correção', [state.In.print.number, auto.print.number, copies], ['301', '146', 2]);
    // O acabamento também se corrige, e a edição nova fica com ele.
    await t.tap('Corrigir');
    await t.tap('É foil');
    await t.says('✓ Entrou. ABC 301 · 2009 · foil · 2 cópias');
    await t.tap('Corrigir');
    await t.until('as edições', `document.querySelectorAll('.scan-option').length === 4`);
    await sleep(SETTLED);
    await t.quick(`document.querySelectorAll('.scan-option')[1]`);
    await t.says('✓ Entrou. ABC 149 · 2009 · foil · 2 cópias');
    // De uma dúvida: a certa não estava entre as três.
    await t.start();
    await t.read({ leu: 2, decisao: enter('Ponte Antiga', '201') }, { leu: 3, decisao: doubt('Raposa do Vale', '146', '149') });
    await t.tap('Outra edição');
    await t.until('as edições', `document.querySelectorAll('.scan-option').length === 4`);
    await sleep(SETTLED);
    await t.quick(`document.querySelectorAll('.scan-option')[2]`);
    await t.says('✓ Entrou. ABC 152');
  },

  async 'a lista, o que falta e o fim da leva'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') }, { leu: 2, decisao: doubt('Coruja do Lago', '12', '15') });
    // A pergunta empurrou a linha da Raposa: o dedo que ia a outro lugar não a desfaz.
    await t.title('Coruja do Lago: qual destas?');
    await t.quick(`linha('Raposa do Vale').querySelector('button')`);
    await t.read({ leu: 3, decisao: decision('NoAnswer') }, { leu: 4, nome: 'Lobo da Neblina' });
    await t.foot('Leva · 11 pergunta · 1 pendente');
    await sleep(SETTLED);
    await t.quick(`document.querySelector('.scan-count')`);
    await t.says('resolva o que falta', '.scan-foot p');
    // A que esperava resposta também está ali.
    same('por resolver', await t.run(`document.querySelectorAll('.scan-list section')[0].querySelectorAll('.scan-line').length`), 3);
    await t.tap('Deixar de fora');
    await t.until('duas', `document.querySelectorAll('.scan-list section')[0].querySelectorAll('.scan-line').length === 2`);
    await sleep(SETTLED);
    await t.quick(`[...linha('Coruja do Lago').querySelectorAll('button')].find((one) => one.textContent === 'Responder')`);
    await t.title('Coruja do Lago: qual destas?');
    await sleep(SETTLED);
    await t.quick(`document.querySelector('.scan-option')`);
    await t.title('Lobo da Neblina: de que edição?');
    await t.tap('Deixar de fora');
    await t.foot('Leva · 2');
    await sleep(SETTLED);
    await t.set('banco-falha', 'close_batch');
    await t.quick(`document.querySelector('.scan-count')`);
    await t.tap('Terminar a leva');
    await t.says('A leva não terminou.', '.scan-foot p');
    same('continua', Object.keys(await t.kept()).length, 2);
    await t.tap('Terminar a leva');
    await t.title('Pronto para ler');
    await t.foot('Leva · 0');
    // A leva nova conta do 1.
    await t.start();
    await t.read({ leu: 1, decisao: enter('Ponte Antiga', '201') });
    await t.says('✓ Entrou.');
    same('a nova', await t.kept(), { '1 Ponte Antiga': 1 });
  },

  async 'a linha mexida na coleção, e a que sumiu'(open) {
    const t = await open({ storage: { 'banco-linha': 'mexida' } });
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.says('✓ Entrou.');
    await t.tap('Desfazer');
    await t.says('agora são 5', '.scan-question');
    await t.tap('Deixar como está');
    await t.says('✓ Entrou.');
    same('fica', await t.kept(), { '1 Raposa do Vale': 1 });
    await t.tap('Desfazer');
    await t.tap('Tirar assim mesmo');
    await t.says('Desfeita.');
    same('saiu', await t.kept(), { '1 Raposa do Vale': 0 });
    await t.set('banco-linha', 'sumiu');
    await t.read({ leu: 2, decisao: enter('Coruja do Lago', '12') });
    await t.says('✓ Entrou.');
    await t.tap('Desfazer');
    await t.says('já não estão na coleção', '.scan-question');
    await t.tap('Acertar a leva');
    await t.says('Desfeita.');
    same('acertada', await t.kept(), { '1 Raposa do Vale': 0, '2 Coruja do Lago': 0 });
  },

  async 'a carta que mudou fora desta tela'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.says('✓ Entrou.');
    await t.run(`(() => { const leva = JSON.parse(sessionStorage.getItem('leva-gravada'));
      leva.cards[0].rev = 7; leva.cards[0].card.copies = 3; sessionStorage.setItem('leva-gravada', JSON.stringify(leva)); })()`);
    await t.tap('Desfazer');
    await t.says('Ela já tinha mudado, e mostro como está. ✓ Entrou. ABC 146 · 2009 · comum · 3 cópias');
    await t.tap('Desfazer');
    await t.says('Desfeita.');
    same('agora sim', await t.kept(), { '1 Raposa do Vale': 0 });
  },

  async 'o que se grava é a carta inteira'(open) {
    const t = await open({ storage: { 'banco-espera': '500' } });
    await t.start();
    await t.read({ leu: 1, decisao: decision({ Enter: print('Raposa do Vale', '146', { langs: [{ lang: 'pt', id: 'x' }] }) }, { lang: LANG }) });
    await t.says('Gravando…');
    // Desfazer antes da resposta: só se diz desfeita quando o banco responde.
    await t.tap('Desfazer');
    await t.says('Desfazendo…');
    same('ainda não desfeita', await t.run(`texto('.scan-told').includes('Desfeita')`), false);
    await t.says('Desfeita. Não está na coleção.');
    same('zero', await t.kept(), { '1 Raposa do Vale': 0 });
    const { state, auto, name } = await t.card(1);
    same('a carta', [name, state.In.print.set, state.In.print.number, state.In.finish, state.In.lang], ['Raposa do Vale', 'abc', '146', 'Nonfoil', 'pt']);
    same('o que entrou sozinho', auto, state.In);
    // Um idioma que o índice não tem: em inglês, só com a pessoa dizendo.
    await t.set('banco-espera', '0');
    await t.read({ leu: 2, decisao: { ...enter('Coruja do Lago', '12'), lang: { lang: 'es', is_known: false } } });
    await t.title('Coruja do Lago: é esta?');
    await t.says('Li espanhol no rodapé', '.scan-question p');
    await sleep(SETTLED);
    await t.quick(`document.querySelector('.scan-option')`);
    await t.says('✓ Entrou.');
    same('em inglês', (await t.card(2)).state.In.lang, 'en');
  },

  async 'falha ao gravar, e tentar'(open) {
    const t = await open({ storage: { 'banco-falha': 'keep', 'banco-erro': 'NoSpace' } });
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.says('Não foi gravada. Falta espaço');
    same('nada', await t.kept(), {});
    // A seguinte entra, e a que falhou continua à vista.
    await t.read({ leu: 2, decisao: enter('Coruja do Lago', '12') });
    await t.says('✓ Entrou.');
    for (let at = 3; at < 7; at += 1) await t.read({ leu: at, decisao: enter(`Carta ${at}`, `${at}`) });
    await t.title('Carta 6');
    await t.until('a que falhou', `linha('Raposa do Vale').textContent.includes('Não foi gravada')`);
    await t.tap('Tentar');
    await t.until('a conta', `texto('.scan-count') === 'Leva · 6'`);
    same('entrou', (await t.kept())['1 Raposa do Vale'], 1);
    // O banco grava e cai antes de responder: repetir não soma.
    await t.set('banco-falha', 'keep');
    await t.set('banco-erro', 'Interrupted');
    await t.set('banco-entrou', 'keep');
    await t.read({ leu: 7, decisao: enter('Ponte Antiga', '201') });
    await t.says('Não sei se foi gravada.');
    same('já no banco', (await t.kept())['7 Ponte Antiga'], 1);
    await t.tap('Tentar', '.scan-acts button');
    await t.says('✓ Entrou.');
    same('uma só', (await t.kept())['7 Ponte Antiga'], 1);
  },

  async 'fechar e voltar'(open) {
    const t = await open({ storage: { 'banco-espera': '900' } });
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') }, { leu: 2, nome: 'Coruja do Lago' });
    await t.title('Coruja do Lago');
    // Sai com uma gravação a caminho.
    await t.run(`document.querySelector('[aria-label="Voltar"]').click()`);
    await t.until('os menus', `texto('h1') === 'Menus'`);
    same('a câmera', (await t.asked()).at(-1), 'close');
    await t.until('as duas gravadas', `JSON.parse(sessionStorage.getItem('leva-gravada')).cards.length === 2`);
    await t.read({ leu: 3, decisao: enter('Lobo da Neblina', '88') });
    await t.run(`history.pushState(null, '', '/camera'); dispatchEvent(new PopStateEvent('popstate'))`);
    await t.title('Coruja do Lago: de que edição?');
    await t.until('a que entrou', `linha('Raposa do Vale').textContent.includes('✓ Entrou.')`);
    // O leitor conta do começo outra vez, e a leva não.
    await t.start();
    await t.read({ leu: 1, decisao: enter('Ponte Antiga', '201') });
    await t.until('a terceira', `JSON.parse(sessionStorage.getItem('leva-gravada')).cards.length === 3`);
    same('gravadas', await t.kept(), { '1 Raposa do Vale': 1, '3 Ponte Antiga': 1 });
    // O aplicativo fecha de vez: a leva vem do banco, com a pergunta.
    await t.send('Page.reload');
    await t.title('Coruja do Lago: de que edição?');
    await t.foot('Leva · 21 pergunta');
    await t.tap('Deixar de fora');
    await t.title('Ponte Antiga');
    await t.start();
    await t.read({ leu: 1, decisao: enter('Lobo da Neblina', '88') });
    await t.says('✓ Entrou.');
    same('a quarta', (await t.kept())['4 Lobo da Neblina'], 1);
  },

  async 'a leva guardada não vem'(open) {
    const t = await open({ storage: { 'banco-falha': 'open_batch' } });
    await t.says('Não consegui ler a leva guardada.');
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await sleep(200);
    same('sem a leva não se lê', await t.kept(), {});
    await t.tap('Tentar de novo');
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.says('✓ Entrou.');
  },

  async 'parar sozinho'(open) {
    const t = await open();
    await t.start();
    await t.read({ parou: 'Parei por causa de uma ligação.' });
    await t.says('Parei por causa de uma ligação.', '.scan-hint');
    await t.start();
    // Outro aplicativo na frente.
    const hide = (state) => t.run(`Object.defineProperty(document, 'visibilityState', { configurable: true, value: '${state}' });
      document.dispatchEvent(new Event('visibilitychange', { bubbles: true }))`);
    await hide('hidden');
    await hide('visible');
    await t.says('Parei porque você saiu desta tela.', '.scan-hint');
    same('a câmera', (await t.asked()).at(-1), 'pause');
    await t.tap('Iniciar');
    await t.tap('Pausar');
    await t.says('Pausada.', '.scan-hint');
  },

  async 'quando falta a câmera'(open) {
    const t = await open({ storage: { 'leitor-estado': 'pergunta' } });
    await t.says('O Grimório precisa da câmera', '.scan-cannot');
    await t.set('leitor-estado', 'negada');
    await t.tap('Permitir a câmera');
    await t.tap('Abrir as configurações do Android');
    same('as configurações', (await t.asked()).at(-1), 'open_settings');
    // Volta delas com a permissão dada.
    await t.set('leitor-estado', '');
    await t.run(`document.dispatchEvent(new Event('visibilitychange', { bubbles: true }))`);
    await t.title('Pronto para ler');
    const none = await open({ storage: { 'leitor-estado': 'sem-camera' } });
    await none.says('Este aparelho não tem câmera', '.scan-cannot');
    const busy = await open({ storage: { 'leitor-estado': 'ocupada' } });
    await busy.says('Outro aplicativo está usando a câmera', '.scan-cannot');
    await busy.set('leitor-estado', '');
    await busy.tap('Tentar de novo');
    await busy.title('Pronto para ler');
  },

  async 'cabe em pé e deitado, com letra 1,0 e 2,0'(open) {
    const sizes = [[360, 740], [740, 340], [1280, 800]];
    for (const [width, height] of sizes) {
      for (const letter of [1, 2]) {
        const name = `${width}x${height}-letra${letter}`;
        const t = await open({ width, height, letter, storage: { 'banco-falha': 'keep', 'banco-erro': 'NoSpace' } });
        await t.title('Pronto para ler');
        await shoot(t, `${name}-inicio`);
        await t.start();
        await t.read({ leu: 1, decisao: enter('Lobo da Neblina Que Nunca Dorme', '88') });
        await t.says('Não foi gravada.');
        await t.read({ leu: 2, decisao: enter('Ponte Antiga', '201') }, { leu: 3, nome: 'Raposa do Vale' });
        await t.says('Vendo a edição…');
        const before = await t.place(`document.querySelector('.scan-acts')`);
        await t.read({ leu: 3, decisao: enter('Raposa do Vale', '146') });
        await t.says('✓ Entrou.');
        same(`${name}, os botões`, await t.place(`document.querySelector('.scan-acts')`), before);
        await shoot(t, `${name}-entrou`);
        const wrong = JSON.parse(await t.run(`(() => {
          const wrong = [];
          const inside = (one, box) => one.left >= box.left - 1 && one.right <= box.right + 1 && one.top >= box.top - 1 && one.bottom <= box.bottom + 1;
          const page = { left: 0, top: 0, right: innerWidth, bottom: innerHeight };
          const root = document.scrollingElement;
          if (root.scrollWidth > innerWidth || root.scrollHeight > innerHeight) wrong.push('a página rola: ' + root.scrollWidth + ' x ' + root.scrollHeight);
          for (const what of ['.scan-frame', '.scan-foot', '.scan-count', '.scan-foot .primary', '.scan-title']) {
            if (!inside(document.querySelector(what).getBoundingClientRect(), page)) wrong.push(what + ' fora da tela');
          }
          const body = document.querySelector('.scan-body');
          if (body.scrollWidth > body.clientWidth) wrong.push('o painel rola para o lado');
          const box = body.getBoundingClientRect();
          // Deitado e com a letra dobrada, "Corrigir" fica para quem rola.
          const least = ${letter > 1 && height < 540} ? 2 : 3;
          for (const button of [...document.querySelectorAll('.scan-acts button')].slice(0, least)) {
            if (!inside(button.getBoundingClientRect(), box)) wrong.push('só aparece rolando: ' + button.textContent);
          }
          for (const button of document.querySelectorAll('.scan-page button:not(.away)')) {
            if (button.scrollWidth > button.clientWidth) wrong.push('o texto não cabe em ' + button.textContent);
            if (button.getBoundingClientRect().height < 44) wrong.push('baixo demais: ' + button.textContent);
          }
          body.scrollTop = body.scrollHeight;
          const last = [...document.querySelectorAll('.scan-line')].at(-1).getBoundingClientRect();
          if (last.bottom > box.bottom + 1) wrong.push('a última linha não se alcança');
          const frame = document.querySelector('.scan-frame').getBoundingClientRect();
          if (frame.height < 60) wrong.push('a moldura tem ' + frame.height + ' px');
          return JSON.stringify(wrong);
        })()`));
        if (wrong.length) throw new Error(`${name}: ${wrong.join('; ')}`);
        // O nome comprido na carta da câmera, a pergunta e a lista.
        await t.read({ leu: 4, decisao: enter('Lobo da Neblina Que Nunca Dorme', '88') });
        await t.title('Lobo da Neblina Que');
        await t.says('✓ Entrou.');
        await shoot(t, `${name}-comprido`);
        await reach(t, `${name}, nome comprido`, '.scan-body', '.scan-card + .scan-acts .button:not(.away)');
        await t.read({ leu: 5, decisao: doubt('Raposa do Vale Que Corre Até o Mar', '146', '149', '152') });
        await t.title('qual destas?');
        await shoot(t, `${name}-pergunta`);
        await reach(t, `${name}, pergunta`, '.scan-body', '.scan-question button:not(.away)');
        await sleep(SETTLED);
        await t.quick(`document.querySelector('.scan-count')`);
        await t.until('a lista', `document.querySelector('.scan-list')`);
        await shoot(t, `${name}-lista`);
        await reach(t, `${name}, lista`, '.scan-list', '.scan-list button:not(.away)');
      }
    }
  },
};

/** Cada botão se alcança rolando só o painel, e o texto dele cabe. */
async function reach(t, name, box, buttons) {
  const wrong = JSON.parse(await t.run(`(() => {
    const box = document.querySelector('${box}');
    const wrong = [];
    if (box.scrollWidth > box.clientWidth) wrong.push('rola para o lado');
    if (document.querySelector('.scan-foot').getBoundingClientRect().bottom > innerHeight + 1) wrong.push('o pé sai da tela');
    const all = [...document.querySelectorAll('${buttons}')];
    if (!all.length) wrong.push('nenhum botão');
    for (const button of all) {
      button.scrollIntoView({ block: 'nearest' });
      const [one, page] = [button.getBoundingClientRect(), box.getBoundingClientRect()];
      if (one.left < page.left - 1 || one.right > page.right + 1) wrong.push('fora: ' + button.textContent);
      if (button.scrollWidth > button.clientWidth) wrong.push('não cabe: ' + button.textContent);
      if (one.height < 44) wrong.push('baixo demais: ' + button.textContent);
      if (one.height <= page.height && (one.top < page.top - 1 || one.bottom > page.bottom + 1)) wrong.push('não se alcança: ' + button.textContent);
    }
    box.scrollTop = 0;
    return JSON.stringify(wrong);
  })()`));
  if (wrong.length) throw new Error(`${name}: ${wrong.join('; ')}`);
}

async function shoot(t, name) {
  if (!captures) return;
  await sleep(200);
  const { data } = await t.send('Page.captureScreenshot', { format: 'png' });
  mkdirSync(captures, { recursive: true });
  writeFileSync(join(captures, `${name}.png`), Buffer.from(data, 'base64'));
}

const chosen = Object.entries(CASES).filter(([name]) => !wanted.length || wanted.some((one) => name.includes(one)));
if (!chosen.length) throw new Error('nenhum caso com esse nome');
let failed = 0;
await withChrome(dist, async (browser, origin) => {
  const errors = [];
  browser.listen((message) => {
    const error = errorIn(message);
    if (error) errors.push(error);
  });
  for (const [name, run] of chosen) {
    errors.length = 0;
    try {
      await run((options) => screen(browser, origin, options));
      if (errors.length) throw new Error(`erros no console: ${errors.join(' | ')}`);
      console.log(`ok     ${name}`);
    } catch (error) {
      failed += 1;
      console.log(`FALHOU ${name}\n  ${error.message}`);
    }
  }
});
if (failed) {
  console.log(`${failed} de ${chosen.length} falharam`);
  process.exitCode = 1;
}
