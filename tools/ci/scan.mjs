// A tela da câmera, com o leitor e a gravação de mentira da montagem de desenvolvimento
// (crates/grimorio-web/src/memory/scan.rs). Nenhuma câmera, e nada toca na coleção.
//
//   tools/ci/dev-page.sh <pasta>
//   node tools/ci/scan.mjs <pasta> [pedaços do nome de um caso]
//
// Com `CAPTURES=<pasta>`, guarda ali uma imagem de cada tamanho de tela.
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { closingTabs, errorIn, sleep, withChrome } from './chrome.mjs';
import { LANG, SETTLED, decision, doubt, enter, print, same, screen } from './scan-page.mjs';

const [dist = 'dist', ...wanted] = process.argv.slice(2);
const captures = process.env.CAPTURES;

/** Um sinal de proxy do leitor. */
const sign = (number, sign = 'Certain', clue = 'ModernFooter') => ({ set: 'abc', number, sign, clue });

/** O estado do catálogo muda. */
const index = (t, state) => t.run(`dispatchEvent(new CustomEvent('indice', { detail: ${JSON.stringify(JSON.stringify(state))} }))`);

const CASES = {
  async 'uma carta, do nome ao entrou, sem nada sair do lugar'(open) {
    const t = await open({ storage: { 'banco-espera': '600' } });
    await t.title('Pronto para ler');
    await t.until('a pausa', `texto('.scan-hint').includes('Pausada')`);
    await t.start();
    await t.title('Mostre uma carta');
    same('pedidos antes da carta', await t.asked(), ['status', 'open', 'start']);
    await t.read({ leu: 1, nome: 'Raposa do Vale' });
    await t.title('Raposa do Vale');
    await t.says('Ainda não é certo. Lendo…');
    same('o nome ainda não é certo', await t.run(`!!document.querySelector('.scan-title.maybe')`), true);
    const before = await t.place(`document.querySelector('.scan-acts')`);
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.says('Gravando…');
    same('gravada antes da resposta', await t.kept(), {});
    await t.says('✓ Entrou. ABC 146 · 2009 · inglês · comum');
    same('agora é certo', await t.run(`!!document.querySelector('.scan-title.maybe')`), false);
    same('os botões', await t.place(`document.querySelector('.scan-acts')`), before);
    same('gravada', await t.kept(), { '1 Raposa do Vale': 1 });
    await t.until('a frase falada', `texto('.scan-page > .unseen') === 'Raposa do Vale, ABC 146, inglês, entrou.'`);
    await t.until('a conta', `texto('.scan-count') === 'Leva · 1'`);
  },

  async 'cópias a mais, cancelar e desfazer, com toques seguidos'(open) {
    const t = await open({ storage: { 'banco-espera': '150' } });
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.says('✓ Entrou.');
    same('nada para desfazer', await t.run(`!!botao('Desfazer')`), false);
    await t.more();
    await t.tap('+');
    await t.quick(`botao('+')`);
    await t.quick(`botao('+')`);
    await t.told('4 cópias');
    await t.will('quatro', t.kept, { '1 Raposa do Vale': 4 });
    // Um gesto, o último.
    await t.tap('Desfazer');
    await t.told('3 cópias');
    await t.until('nada mais para desfazer', `!botao('Desfazer')`);
    await t.tap('−');
    await t.told('2 cópias');
    await t.tap('−');
    await t.until('uma só', `texto('.scan-more [role=status]').endsWith('comum')`);
    // A última sai em "Cancelar leitura".
    same('sem "−"', await t.run(`!!botao('−')`), false);
    // O Enter segurado soma uma vez só.
    await sleep(SETTLED);
    await t.run(`botao('+').focus()`);
    const key = { key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13, text: '\r' };
    await t.send('Input.dispatchKeyEvent', { type: 'keyDown', ...key });
    for (let at = 0; at < 5; at += 1) await t.send('Input.dispatchKeyEvent', { type: 'keyDown', autoRepeat: true, ...key });
    await t.send('Input.dispatchKeyEvent', { type: 'keyUp', ...key });
    await t.told('2 cópias');
    await sleep(500);
    same('duas', await t.kept(), { '1 Raposa do Vale': 2 });
    await t.resume();
    // O dedo que sobra não refaz o que se cancelou.
    const { x, y } = await t.place(`botao('Cancelar leitura')`);
    await t.tap('Cancelar leitura');
    for (let at = 0; at < 3; at += 1) await t.quick(`document.elementFromPoint(${x + 5}, ${y + 5})`);
    await t.says('Cancelada. ABC 146');
    await sleep(SETTLED);
    same('nenhuma', await t.kept(), { '1 Raposa do Vale': 0 });
    await t.tap('Desfazer');
    await t.says('✓ Entrou. ABC 146 · 2009 · inglês · comum · 2 cópias');
    same('como estava', await t.kept(), { '1 Raposa do Vale': 2 });
  },

  async 'o que começa numa carta e termina noutra não vale'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.says('✓ Entrou.');
    await sleep(SETTLED);
    // O dedo, por mais que demore.
    await t.down(`botao('Cancelar leitura')`);
    await t.read({ leu: 2, decisao: enter('Coruja do Lago', '12') });
    await t.title('Coruja do Lago');
    await sleep(5500);
    await t.up();
    // O que desce logo depois da troca ia para a outra.
    await sleep(SETTLED);
    await t.read({ leu: 3, decisao: enter('Lobo da Neblina', '88') });
    await t.title('Lobo da Neblina');
    await t.quick(`botao('Cancelar leitura', '.scan-acts button')`);
    // O Espaço, que só vale quando sobe.
    await sleep(SETTLED);
    await t.run(`botao('Cancelar leitura', '.scan-acts button').focus()`);
    const space = { key: ' ', code: 'Space', windowsVirtualKeyCode: 32 };
    await t.send('Input.dispatchKeyEvent', { type: 'keyDown', text: ' ', ...space });
    await t.read({ leu: 4, decisao: enter('Ponte Antiga', '201') });
    await t.title('Ponte Antiga');
    await sleep(SETTLED);
    await t.send('Input.dispatchKeyEvent', { type: 'keyUp', ...space });
    await sleep(300);
    same('todas', await t.kept(), { '1 Raposa do Vale': 1, '2 Coruja do Lago': 1, '3 Lobo da Neblina': 1, '4 Ponte Antiga': 1 });
    // Sem troca, vale.
    await t.run(`botao('Cancelar leitura', '.scan-acts button').focus()`);
    await t.send('Input.dispatchKeyEvent', { type: 'keyDown', text: ' ', ...space });
    await t.send('Input.dispatchKeyEvent', { type: 'keyUp', ...space });
    await t.says('Cancelada.');
    // O botão sumiu com o foco nele: o foco vai para o nome da carta.
    await t.until('o foco à vista', `document.activeElement.matches('.scan-title')`);
  },

  async 'a resposta velha fica com a carta dela'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, nome: 'Raposa do Vale' }, { leu: 2, nome: 'Coruja do Lago' });
    await t.title('Coruja do Lago');
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.will('a que entrou', t.kept, { '1 Raposa do Vale': 1 });
    await t.title('Coruja do Lago');
    await t.says('Ainda não é certo. Lendo…');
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
    await t.says('Ficou para conferir: falta a edição.');
    await t.gone('.scan-frame.seen');
    await t.foot('Leva · 0');
    await t.waits(1);
    // A resposta atrasada ainda vale, e não põe carta na câmera vazia.
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.says('✓ Entrou.');
    await sleep(200);
    await t.gone('.scan-frame.seen');
    same('gravada', await t.kept(), { '1 Raposa do Vale': 1 });
  },

  async 'nenhuma pergunta sobe sobre a câmera, e em "Para conferir" um toque responde'(open) {
    const t = await open();
    const buttons = () => t.run(`JSON.stringify([...document.querySelectorAll('.scan-view, .scan-title, .scan-acts button, .scan-foot button')].map((one) => { const { x, y, width, height } = one.getBoundingClientRect(); return [x, y, width, height]; }))`);
    await t.start();
    await t.read({ leu: 1, decisao: enter('Ponte Antiga', '201') });
    await t.says('✓ Entrou.');
    await t.until('as fontes', `document.fonts.status === 'loaded' && document.fonts.size`);
    const before = await buttons();
    await t.read({ leu: 2, decisao: doubt('Raposa do Vale', '146', '149', '152') });
    await t.title('Raposa do Vale');
    await t.says('Ficou para conferir: falta a edição.');
    await t.waits(1);
    await t.read({ leu: 3, decisao: doubt('Coruja do Lago', '12', '15') }, { leu: 4, decisao: enter('Lobo da Neblina', '88') });
    await t.says('✓ Entrou.');
    await t.waits(2);
    await t.foot('Leva · 2');
    same('nada subiu', await t.run(`!!document.querySelector('.scan-question')`), false);
    same('nada andou', await buttons(), before);
    same('segue lendo', await t.run(`!!botao('Pausar')`), true);
    same('guardada', (await t.card(3)).state.Ask.prints.length, 2);
    await shoot(t, 'camera-com-duvidas');
    // Aberta, a pergunta fica parada enquanto o que se lia ainda chega.
    await t.ask('Raposa do Vale');
    same('a câmera parou', (await t.asked()).at(-1), 'pause');
    await t.title('Raposa do Vale: qual destas?');
    await t.says('A 2ª desta leva, depois de Ponte Antiga.', '.scan-place');
    same('sem palpite entre várias', await t.run(`!!document.querySelector('.scan-option.likely')`), false);
    await sleep(SETTLED);
    const second = `document.querySelectorAll('.scan-question .scan-option')[1]`;
    const place = await t.place(second);
    await t.down(second);
    await t.read({ leu: 5, decisao: doubt('Raposa do Vale', '146', '149') });
    await sleep(200);
    same('a opção', await t.place(second), place);
    await t.up();
    await t.says('Para conferir · 2', 'h1');
    await t.will('a escolhida', async () => (await t.card(2)).state.In?.print.number, '149');
    same('nada entrou sozinho nela', (await t.card(2)).auto, null);
    // O dedo que sobra cai na lista e não responde.
    const { x, y } = place;
    for (let at = 0; at < 3; at += 1) await t.quick(`document.elementFromPoint(${x + 20}, ${y + 20})`);
    await sleep(300);
    await t.will('as outras esperam', t.asks, [3, 5]);
    // Um toque na linha basta.
    await sleep(SETTLED);
    await t.quick(`conferir('Coruja do Lago').querySelectorAll('.scan-option')[0]`);
    await t.will('a da linha', async () => (await t.card(3)).state.In?.print.number, '12');
    await t.ask('Raposa do Vale');
    await t.tap('Cancelar leitura', '.scan-question button');
    await t.says('Para conferir · 0', 'h1');
    await t.says('Nada para conferir.', '.scan-list .scan-place');
    await t.will('de fora', async () => (await t.card(5)).state, { Out: 'Dropped' });
    await t.resume();
    await t.foot('Leva · 4');
    same('todas', await t.kept(), { '1 Ponte Antiga': 1, '2 Raposa do Vale': 1, '3 Coruja do Lago': 1, '4 Lobo da Neblina': 1 });
  },

  async 'comum ou foil, e ficha'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, decisao: { ...enter('Raposa do Vale', '146'), maybe_foil: true } });
    await t.says('Ficou para conferir: comum ou foil?');
    // A estrela lida junto com a dúvida da edição: pergunta uma, e depois a outra.
    await t.read({ leu: 2, decisao: { ...doubt('Coruja do Lago', '12', '15'), maybe_foil: true } });
    await t.read({ leu: 3, decisao: { ...enter('Lobo da Neblina', '88'), maybe_token: true } });
    await t.answer('Raposa do Vale', 'Foil');
    await t.will('foil', async () => (await t.card(1)).state.In?.finish, 'Foil');
    await t.ask('Coruja do Lago');
    await t.title('Coruja do Lago: qual destas?');
    await t.option(1);
    await t.title('Coruja do Lago, ABC 15');
    await t.tap('Comum', '.scan-question button');
    await t.answer('Lobo da Neblina', 'É uma ficha');
    await t.says('Para conferir · 0', 'h1');
    await t.will('entraram', t.kept, { '1 Raposa do Vale': 1, '2 Coruja do Lago': 1 });
    await t.resume();
    await t.says('É uma ficha. Não entra na coleção.');
  },

  async 'a mesma carta de novo não soma sozinha'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.says('✓ Entrou.');
    // A do meio fica só no nome, e a seguinte também não entra.
    await t.read({ saiu: 1 }, { leu: 2, nome: 'Raposa do Vale' }, { leu: 3, decisao: enter('Raposa do Vale', '146') });
    await t.says('Ficou para conferir: outra cópia ou a mesma?');
    same('uma', await t.kept(), { '1 Raposa do Vale': 1 });
    await t.answer('Raposa do Vale', 'A mesma');
    await t.resume();
    await t.says('Não somei.');
    await t.read({ leu: 2, decisao: enter('Raposa do Vale', '146') });
    await t.answer('Raposa do Vale', 'A mesma');
    await t.resume();
    // De novo três vezes: a pergunta é uma só.
    for (const leu of [4, 5, 6]) await t.read({ leu, nome: 'Raposa do Vale' }, { leu, decisao: enter('Raposa do Vale', '146') }, { saiu: leu });
    await t.waits(1);
    await t.foot('Leva · 1');
    // Outra carta passa, e a pergunta continua lá.
    await t.read({ leu: 7, decisao: enter('Coruja do Lago', '12') });
    await t.title('Coruja do Lago');
    await t.ask('Raposa do Vale');
    await t.title('Vi Raposa do Vale mais 3 vezes.');
    await t.tap('2');
    await t.will('três', t.kept, { '1 Raposa do Vale': 1, '4 Raposa do Vale': 1, '5 Raposa do Vale': 1, '7 Coruja do Lago': 1 });
    await t.resume();
    // Com outra no meio, é cópia nova.
    await t.read({ leu: 8, decisao: enter('Raposa do Vale', '146') });
    await t.says('✓ Entrou.');
    same('mais uma', (await t.kept())['8 Raposa do Vale'], 1);
  },

  async 'corrigir pela lista, com todas as edições'(open) {
    const editions = ['146', '149', '152', '301'].map((number) => print('Raposa do Vale', number));
    const t = await open({ storage: { 'leitor-edicoes': JSON.stringify(editions), 'banco-falha': 'printings' } });
    const all = () => t.until('as quatro', `document.querySelectorAll('.scan-option').length === 4`);
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.more();
    await t.tap('+');
    await t.told('2 cópias');
    await t.tap('Outra edição');
    await t.says('Não consegui ler as edições.', '.scan-question');
    await t.tap('Tentar de novo');
    await all();
    await t.tap('Voltar', '.scan-question button');
    await t.told('✓ Entrou. ABC 146');
    await t.resume();
    // Pela lista.
    await t.list();
    await t.says('Leva · 2 cópias', 'h1');
    same('a câmera parou', (await t.asked()).at(-1), 'pause');
    await t.more();
    await t.tap('Outra edição');
    await all();
    await t.option(3);
    await t.told('✓ Entrou. ABC 301 · 2009 · inglês · comum · 2 cópias');
    const corrected = async () => { const { state, auto, copies } = await t.card(1); return [state.In.print.number, auto.print.number, copies]; };
    await t.will('a correção', corrected, ['301', '146', 2]);
    // O acabamento também se corrige, e a edição nova fica com ele.
    await t.tap('Foil');
    await t.told('✓ Entrou. ABC 301 · 2009 · inglês · foil · 2 cópias');
    await t.tap('Outra edição');
    await all();
    await t.option(1);
    await t.told('✓ Entrou. ABC 149 · 2009 · inglês · foil · 2 cópias');
    // "Desfazer" volta só o último.
    await t.tap('Desfazer');
    await t.told('✓ Entrou. ABC 301 · 2009 · inglês · foil · 2 cópias');
    // Dali se volta à lista.
    await t.tap('Voltar', '.scan-foot button');
    await t.says('Leva · 2 cópias', 'h1');
    await t.run('history.back()');
    // De uma dúvida: a certa não estava entre as duas.
    await t.start();
    await t.read({ leu: 2, decisao: enter('Ponte Antiga', '201') }, { leu: 3, decisao: doubt('Raposa do Vale', '146', '149') });
    await t.ask('Raposa do Vale');
    await t.tap('Outra edição');
    await all();
    await t.option(2);
    await t.says('Para conferir · 0', 'h1');
    await t.will('a de fora', async () => (await t.card(3)).state.In?.print.number, '152');
  },

  async 'o voltar do aparelho fecha uma coisa por vez'(open) {
    const editions = ['146', '149'].map((number) => print('Shock', number));
    const t = await open({ storage: { 'leitor-edicoes': JSON.stringify(editions) } });
    const back = () => t.run('history.back()');
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.more();
    await t.tap('Outra edição');
    await t.title('Raposa do Vale: todas as edições');
    await back();
    await t.says('Mais opções', 'h1');
    // Da busca às edições: o voltar devolve a busca, com o que se escreveu, e depois a carta.
    await t.tap('É outra carta');
    await t.type('shock');
    await t.pickFound('Shock');
    await t.title('Shock: todas as edições');
    await back();
    await t.title('Que carta é?');
    same('o que se escreveu', await t.run(`document.querySelector('.scan-hunt input').value`), 'shock');
    await back();
    await t.says('Mais opções', 'h1');
    await back();
    await t.says('✓ Entrou.');
    await t.hint('Parei enquanto você via a carta.');
    await t.start();
    // A pergunta, "Para conferir", a lista e os padrões também, e o seguinte é que sai.
    await t.read({ leu: 2, decisao: doubt('Coruja do Lago', '12', '15') });
    await t.ask('Coruja do Lago');
    await back();
    await t.says('Para conferir · 1', 'h1');
    await back();
    await t.title('Coruja do Lago');
    await t.list();
    await back();
    await t.title('Coruja do Lago');
    await sleep(SETTLED);
    await t.quick(`document.querySelector('.scan-strip')`);
    await t.says('Esta leva', 'h1');
    await back();
    await t.title('Coruja do Lago');
    same('nada mudou', await t.kept(), { '1 Raposa do Vale': 1 });
    same('a câmera aberta', (await t.asked()).includes('close'), false);
  },

  async 'buscar a carta certa'(open) {
    const editions = ['146', '149'].map((number) => print('Shock', number));
    const t = await open({ storage: { 'leitor-edicoes': JSON.stringify(editions), 'busca-erro': 'Offline' } });
    await t.start();
    // A que não se leu.
    await t.read({ leu: 1, decisao: decision('NoAnswer') });
    await t.title('Ainda não li o nome');
    await t.answer('Carta sem nome lido', 'Buscar nome');
    await t.type('zzz');
    await t.says('Não achei nenhuma carta com esse nome.', '.scan-question p[role=status]');
    await t.until('tentar de novo', `botao('Tentar de novo')`);
    await t.type('shock');
    await t.pickFound('Shock');
    await t.option(1);
    await t.says('Para conferir · 0', 'h1');
    await t.will('achada', async () => (await t.card(1)).state.In?.print.number, '149');
    // Na dúvida, com o nome errado.
    await t.resume();
    await t.read({ leu: 2, decisao: doubt('Coruja do Lago', '12', '15') });
    await t.ask('Coruja do Lago');
    await t.tap('É outra carta');
    await t.type('shock');
    await t.pickFound('Shock');
    await t.option(0);
    await t.resume();
    await t.foot('Leva · 2');
    // A que entrou errada: as cópias ficam, e o que o leitor disse também.
    await t.read({ leu: 3, decisao: enter('Lobo da Neblina', '88') });
    await t.more();
    await t.tap('+');
    await t.told('2 cópias');
    await t.tap('Outra edição');
    await t.until('o acabamento dela', `botao('É foil')`);
    await t.tap('É outra carta');
    await t.type('shock');
    await t.pickFound('Shock');
    await t.until('as edições', `document.querySelectorAll('.scan-option').length === 2`);
    same('o acabamento da outra', await t.run(`!!botao('É foil')`), false);
    await t.option(1);
    await t.told('✓ Entrou. ABC 149 · 2009 · inglês · comum · 2 cópias');
    await t.will('as três', t.kept, { '1 Shock': 1, '2 Shock': 1, '3 Shock': 2 });
    const { auto, state } = await t.card(3);
    same('a correção', [auto.print.name, state.In.print.name], ['Lobo da Neblina', 'Shock']);
    // Pela lista.
    await t.resume();
    await t.read({ leu: 4, decisao: decision('NoAnswer') });
    await t.list();
    await t.tap('Buscar nome');
    await t.title('Que carta é?');
    same('a busca começa vazia', await t.run(`document.querySelector('.scan-hunt input').value`), '');
  },

  async 'os padrões da leva'(open) {
    const t = await open({ storage: { 'banco-falha': 'set_defaults', 'banco-erro': 'NoSpace' } });
    const strip = () => t.run(`texto('.scan-strip')`);
    const openTerms = async () => {
      await sleep(SETTLED);
      await t.quick(`document.querySelector('.scan-strip')`);
      await t.until('os locais', `document.querySelectorAll('.scan-terms select').length === 4`);
    };
    const choose = (label, option) => t.run(`(() => {
      const one = [...document.querySelectorAll('.scan-terms label')].find((one) => one.textContent.includes(${JSON.stringify(label)})).querySelector('select');
      one.selectedIndex = [...one.options].findIndex((one) => one.textContent.includes(${JSON.stringify(option)}));
      one.dispatchEvent(new Event('change', { bubbles: true })); })()`);
    const tick = (label) => t.run(`[...document.querySelectorAll('.scan-terms label')].find((one) => one.textContent.includes(${JSON.stringify(label)})).querySelector('input').click()`);
    const limits = async () => JSON.parse(await t.run(`sessionStorage.getItem('leitor-limites')`));
    await t.until('a faixa', `texto('.scan-strip') === 'sem local · foil automática · NM'`);
    await t.start();
    same('os limites', [(await limits()).set, (await limits()).finish], [null, null]);
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.says('✓ Entrou.');
    await t.tap('Pausar');
    await openTerms();
    same('a câmera parou', (await t.asked()).at(-1), 'pause');
    await choose('Local', 'Caixa da estante');
    same('de fábrica', await t.run(`[...document.querySelectorAll('.scan-terms select')].map((one) => one.selectedOptions[0].textContent).find((one) => one.startsWith('Auto'))`), 'Automático: pergunto só na dúvida');
    await shoot(t, 'padroes-automatico');
    await choose('Condição', 'SP');
    await choose('Acabamento', 'Misturadas');
    await tick('São proxies');
    const set = (code) => t.run(`(() => { const one = document.querySelector('.scan-terms input[type=text]'); one.value = '${code}'; one.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    await set('Edição!');
    await t.says('O código da edição tem', '.scan-foot p');
    await t.tap('Gravar');
    await sleep(200);
    same('nada gravado', (await t.batch()).defaults.location, null);
    await set('ABC');
    await t.tap('Gravar');
    // Falhou, e o que se escolheu continua ali.
    await t.says('Não gravei. Falta espaço', '.scan-foot p');
    // O dedo que sobra não acerta o botão de baixo.
    const { x, y } = await t.place(`botao('Gravar')`);
    await t.tap('Gravar');
    for (let at = 0; at < 3; at += 1) await t.quick(`document.elementFromPoint(${x + 5}, ${y + 5})`);
    await t.until('a faixa nova', `document.querySelector('.scan-strip')`);
    same('a faixa', await strip(), 'só ABC · Caixa da estante · comum ou foil · SP · proxies');
    await sleep(300);
    same('ainda parada', (await t.asked()).at(-1), 'pause');
    await t.start();
    same('os limites novos', [(await limits()).set, (await limits()).finish], ['abc', null]);
    // Misturadas: pergunta. E a de antes fica como estava.
    await t.read({ leu: 2, decisao: enter('Coruja do Lago', '12') });
    await t.answer('Coruja do Lago', 'Foil');
    await t.resume();
    await t.says('✓ Entrou. ABC 12 · 2009 · inglês · foil · SP · proxy');
    const [one, two] = [(await t.card(1)).state.In, (await t.card(2)).state.In];
    same('a de antes', [one.location, one.condition, one.proxy], [null, 'NearMint', false]);
    same('a de agora', [two.location, two.condition, two.proxy], ['caixa', 'SlightlyPlayed', true]);
    // Corrigir a de antes, até depois de recarregar, não a leva para os padrões de agora.
    await t.set('leitor-edicoes', JSON.stringify([print('Raposa do Vale', '146'), print('Raposa do Vale', '149')]));
    await t.run('globalThis.isOld = true');
    await t.send('Page.reload');
    await t.until('a leva', `!globalThis.isOld && botao('Iniciar')`);
    await sleep(SETTLED);
    await t.quick(`document.querySelector('.scan-count')`);
    await t.inLine('Raposa do Vale', 'Mais opções');
    await t.tap('Outra edição');
    await t.until('as edições', `document.querySelectorAll('.scan-option').length === 2`);
    await sleep(SETTLED);
    await t.quick(`document.querySelectorAll('.scan-option')[1]`);
    await t.will('só a edição', async () => {
      const { print: { number }, location, condition, proxy } = (await t.card(1)).state.In;
      return [number, location, condition, proxy];
    }, ['149', null, 'NearMint', false]);
    // A leva seguinte guarda o lugar, e não a edição travada.
    await t.tap('Voltar', '.scan-foot button');
    await t.tap('Terminar a leva');
    await t.until('a faixa da outra', `texto('.scan-strip') === 'Caixa da estante · comum ou foil · SP · proxies'`);
  },

  async 'a leva que prometia não ter promos vale como as outras'(open) {
    const defaults = { location: null, condition: 'NearMint', finish: 'Nonfoil', lang: 'en', proxy: false, no_promos: true, set: null };
    const t = await open({ storage: { 'leva-gravada': JSON.stringify({ batch: { id: 'uma', opened_at: 0, closed_at: null, defaults, is_place_lost: false }, cards: [] }) } });
    await t.until('a faixa', `texto('.scan-strip') === 'sem local · comum · NM · inglês'`);
    await t.start();
    same('o leitor', 'no_promos' in JSON.parse(await t.run(`sessionStorage.getItem('leitor-limites')`)), false);
    await t.tap('Pausar');
    await sleep(SETTLED);
    await t.quick(`document.querySelector('.scan-strip')`);
    await t.until('os padrões', `document.querySelector('.scan-terms input[type=checkbox]')`);
    same('sem a opção', await t.run(`document.querySelectorAll('.scan-terms input[type=checkbox]').length`), 1);
    await t.tap('Gravar');
    await t.until('a faixa outra vez', `document.querySelector('.scan-strip')`);
    same('no banco', (await t.batch()).defaults.no_promos, false);
  },

  async 'cada opção diz se é promocional ou reimpressão'(open) {
    for (const [name, width, height, letter] of [['360', 360, 780, 1], ['letra-2', 360, 740, 2], ['deitada', 740, 360, 1]]) {
      const t = await open({ width, height, letter });
      await t.start();
      const prints = [print('Raposa do Vale', '146'), print('Raposa do Vale', '146', { set: 'pabc', kind: 'Promo' }), print('Raposa do Vale', '146', { set: 'plst', kind: 'Reprint' })];
      await t.read({ leu: 1, decisao: decision({ AskPrint: { prints, has_more: false } }) });
      await t.ask('Raposa do Vale');
      await t.title('Raposa do Vale: qual destas?');
      const kinds = await t.run(`JSON.stringify([...document.querySelectorAll('.scan-question .scan-option')].map((one) => one.querySelector('b + b')?.textContent ?? ''))`);
      same(`${name}, os rótulos`, JSON.parse(kinds), ['', 'Promocional', 'Reimpressão marcada']);
      // Nenhuma palavra se parte no meio.
      const lines = await t.run(`JSON.stringify([...document.querySelectorAll('.scan-option b + b')].map((one) => Math.round(one.offsetHeight / parseFloat(getComputedStyle(one).lineHeight))))`);
      const most = JSON.parse(lines);
      if (most[0] !== 1 || most[1] > 2) throw new Error(`${name}: o rótulo se parte, em ${most} linhas`);
      await shoot(t, `promos-${name}`);
    }
  },

  async 'o local excluído no meio da leva'(open) {
    const defaults = { location: 'caixa', condition: 'NearMint', finish: 'Nonfoil', lang: 'en', proxy: false, no_promos: false, set: null };
    const t = await open({ storage: { 'leva-gravada': JSON.stringify({ batch: { id: 'uma', opened_at: 0, closed_at: null, defaults, is_place_lost: false }, cards: [] }) } });
    await t.until('a faixa', `texto('.scan-strip') === 'Caixa da estante · comum · NM · inglês'`);
    await t.start();
    await t.set('local-excluido', 'caixa');
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') }, { leu: 2, decisao: enter('Coruja do Lago', '12') });
    await t.waits(2);
    await t.says('Ficou para conferir: a coleção mudou.');
    await t.ask('Raposa do Vale');
    await t.title('Raposa do Vale está sem lugar');
    same('nada entrou', await t.kept(), {});
    await t.tap('Escolher o local');
    await t.says('O local desta leva foi excluído.', '.scan-terms p:not(.unseen)');
    await t.run(`(() => { const one = document.querySelector('.scan-terms select'); one.selectedIndex = 1; one.dispatchEvent(new Event('change', { bubbles: true })); })()`);
    await t.tap('Gravar');
    await t.will('as duas', t.kept, { '1 Raposa do Vale': 1, '2 Coruja do Lago': 1 });
    same('no lugar novo', (await t.card(2)).state.In.location, 'azul');
    // Outra vez, e quem grava sai da tela antes da resposta.
    await t.resume();
    await t.set('local-excluido', 'azul');
    await t.read({ leu: 3, decisao: enter('Lobo da Neblina', '88') });
    await t.ask('Lobo da Neblina');
    await t.tap('Escolher o local');
    await t.until('os locais', `document.querySelector('.scan-terms select')`);
    await t.run(`(() => { const one = document.querySelector('.scan-terms select'); one.selectedIndex = 0; one.dispatchEvent(new Event('change', { bubbles: true })); })()`);
    await t.set('banco-espera', '1200');
    await t.tap('Gravar');
    await t.run('history.back()');
    await sleep(200);
    await t.go('/menus');
    await t.gone('.scan-page');
    await t.set('banco-espera', '0');
    await t.will('a que esperava', async () => (await t.kept())['3 Lobo da Neblina'], 1);
    // Excluído com a tela fechada: "Iniciar" pergunta antes.
    await t.run(`(() => { const leva = JSON.parse(sessionStorage.getItem('leva-gravada')); leva.batch.defaults.location = 'azul'; sessionStorage.setItem('leva-gravada', JSON.stringify(leva)); })()`);
    await t.go('/camera');
    await t.set('local-excluido', 'azul');
    await t.send('Page.reload');
    await t.until('a faixa', `texto('.scan-strip') === 'local excluído · comum · NM · inglês'`);
    await t.tap('Iniciar');
    await t.says('Esta leva', 'h1');
  },

  async 'a lista, o que falta e o fim da leva, com e sem o que se confere'(open) {
    const t = await open();
    const finishes = () => t.run(`!!botao('Terminar a leva')`);
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') }, { leu: 2, decisao: doubt('Coruja do Lago', '12', '15') });
    await t.read({ leu: 3, decisao: decision('NoAnswer') }, { leu: 4, nome: 'Lobo da Neblina' }, { saiu: 4 });
    await t.waits(3);
    await t.foot('Leva · 1');
    await t.list();
    await t.says('3 cartas por conferir não entram se terminar agora.', '.scan-foot p');
    same('só sem elas', await finishes(), false);
    await shoot(t, 'fim-com-duvidas');
    same('por resolver', await t.run(`document.querySelectorAll('.scan-list section')[0].querySelectorAll('.scan-line').length`), 3);
    await t.inLine('Carta sem nome lido', 'Cancelar leitura');
    await t.until('duas', `document.querySelectorAll('.scan-list section')[0].querySelectorAll('.scan-line').length === 2`);
    await t.inLine('Coruja do Lago', 'Conferir');
    await t.title('Coruja do Lago: qual destas?');
    await t.option(0);
    await t.says('Leva · 2 cópias', 'h1');
    await t.says('1 carta por conferir não entra se terminar agora.', '.scan-foot p');
    // Terminar sem a que falta: se o fim falha, ela já ficou de fora, e a tela o diz.
    await t.set('banco-erro', 'NoSpace');
    await t.set('banco-falha', 'close_batch');
    await t.tap('Terminar sem elas');
    await t.says('A leva não terminou.', '.scan-foot p');
    await t.will('de fora', async () => (await t.card(4)).state, { Out: 'Dropped' });
    same('continua', Object.keys(await t.kept()).length, 2);
    await t.tap('Terminar a leva');
    await t.title('Pronto para ler');
    await t.foot('Leva · 0');
    // A leva nova conta do 1.
    await t.start();
    await t.read({ leu: 1, decisao: enter('Ponte Antiga', '201') });
    await t.says('✓ Entrou.');
    same('a nova', await t.kept(), { '1 Ponte Antiga': 1 });
    // Sem falha, um toque termina, e só o que entrou fica gravado.
    await t.read({ leu: 2, decisao: doubt('Coruja do Lago', '12', '15') });
    const { id } = await t.batch();
    await t.list();
    await t.tap('Terminar sem elas');
    await t.title('Pronto para ler');
    await t.foot('Leva · 0');
    same('outra leva', (await t.batch()).id !== id, true);
  },

  async 'a linha mexida na coleção, e a que sumiu'(open) {
    const t = await open({ storage: { 'banco-linha': 'mexida' } });
    const cancel = async (name, what) => {
      await t.tap('Cancelar leitura', '.scan-acts button');
      await t.waits(1);
      await t.ask(name);
      await t.says(what, '.scan-question');
    };
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.says('✓ Entrou.');
    await cancel('Raposa do Vale', 'agora são 5');
    await t.tap('Deixar como está');
    await t.resume();
    await t.says('✓ Entrou.');
    same('fica', await t.kept(), { '1 Raposa do Vale': 1 });
    await cancel('Raposa do Vale', 'agora são 5');
    await t.tap('Tirar assim mesmo');
    await t.resume();
    await t.says('Cancelada.');
    same('saiu', await t.kept(), { '1 Raposa do Vale': 0 });
    await t.set('banco-linha', 'sumiu');
    await t.read({ leu: 2, decisao: enter('Coruja do Lago', '12') });
    await t.says('✓ Entrou.');
    await cancel('Coruja do Lago', 'já não estão na coleção');
    await t.tap('Acertar a leva');
    await t.resume();
    await t.says('Cancelada.');
    same('acertada', await t.kept(), { '1 Raposa do Vale': 0, '2 Coruja do Lago': 0 });
    // Quem quer mais cópias as põe de novo, todas: as de antes não estão mais lá.
    await t.read({ leu: 3, decisao: enter('Lobo da Neblina', '88') });
    await t.says('✓ Entrou.');
    await t.more();
    await t.tap('+');
    await t.tap('Conferir');
    await t.says('Posso pôr 2 como novas', '.scan-question');
    await shoot(t, 'linha-que-sumiu');
    await t.tap('Pôr de novo');
    await t.told('✓ Entrou. ABC 88 · 2009 · inglês · comum · 2 cópias');
    same('de novo', (await t.kept())['3 Lobo da Neblina'], 2);
    same('uma licença por resposta', await t.run(`sessionStorage.getItem('banco-permissoes')`), '1 2 3 ');
  },

  async 'a leva volta inteira do banco, com as impressões relidas do índice'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, decisao: decision({ Enter: print('Raposa do Vale', '146', { langs: ['pt'] }) }, { lang: LANG }) });
    await t.read({ leu: 2, decisao: { ...doubt('Coruja do Lago', '12', '13'), maybe_foil: true } });
    await t.ask('Coruja do Lago');
    await t.option(1);
    await t.title('Coruja do Lago, ABC 13');
    await t.will('sem o acabamento', async () => (await t.card(2)).state.Ask?.asked, 'Finish');
    same('nenhuma cópia', (await t.card(2)).copies, 0);
    // O índice não responde: a leva não abre, e nenhuma outra começa.
    const { id } = await t.batch();
    for (const [key, value] of [['falha', 'prints'], ['erro', 'Interrupted']]) await t.set(`banco-${key}`, value);
    await t.run('globalThis.isOld = true');
    await t.send('Page.reload');
    await t.until('a tela nova', `!globalThis.isOld && botao('Tentar de novo')`);
    await t.says('Não consegui ler a leva guardada.');
    await t.tap('Tentar de novo');
    // A pergunta volta de onde estava, e só a resposta põe a cópia.
    await t.foot('Leva · 1');
    await t.waits(1);
    await t.ask('Coruja do Lago');
    await t.title('Coruja do Lago, ABC 13');
    same('a mesma leva', (await t.batch()).id, id);
    await t.tap('Foil', '.scan-question button');
    await t.resume();
    await t.says('✓ Entrou. ABC 13 · 2009 · inglês · foil');
    same('em português', (await t.card(1)).state.In.lang, 'pt');
    same('as duas', await t.kept(), { '1 Raposa do Vale': 1, '2 Coruja do Lago': 1 });
  },

  async 'a linha que sumiu com a tela fechada'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.read({ leu: 2, decisao: enter('Coruja do Lago', '12') });
    await t.says('✓ Entrou.');
    await t.set('banco-linha', 'sumiu');
    await t.reload();
    // Já ao abrir ela não conta, e nada se pergunta por isso.
    await t.foot('Leva · 0');
    await t.says('Não está mais na coleção.');
    await sleep(SETTLED);
    await t.quick(`document.querySelector('.scan-count')`);
    await t.until('a lista', `document.querySelector('.scan-list')`);
    same('o grupo', await t.run(`texto('.scan-list h2')`), 'Fora da coleção');
    await shoot(t, 'sumiu-ao-abrir');
    await t.until('"Terminar a leva"', `botao('Terminar a leva')`);
    await t.inLine('Coruja do Lago', '+1 cópia');
    await t.inLine('Coruja do Lago', 'Conferir');
    await t.says('Posso pôr 2 como novas', '.scan-question');
    await t.tap('Pôr de novo');
    await t.until('de novo', `linha('Coruja do Lago').textContent.includes('✓ Entrou. ABC 12 · 2009 · inglês · comum · 2 cópias')`);
    await t.says('Leva · 2 cópias', 'h1');
    // Cancelada, a outra fica sem cópias também no banco.
    await t.inLine('Raposa do Vale', 'Cancelar leitura');
    await t.inLine('Raposa do Vale', 'Conferir');
    await t.says('Posso só acertar a leva', '.scan-question');
    await t.tap('Acertar a leva');
    await t.will('a cancelada', t.kept, { '1 Raposa do Vale': 0, '2 Coruja do Lago': 2 });
  },

  async 'a leva que não se lê só fecha com a pessoa mandando'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.says('✓ Entrou.');
    const { id } = await t.batch();
    const isBad = () => t.says('Não consigo ler esta leva', '.scan-cannot h2');
    await t.set('leva-ilegivel', 'sim');
    // Com a câmera lendo: ela para, e a tela diz o que não se gravou.
    await t.read({ leu: 2, decisao: enter('Coruja do Lago', '12') });
    await isBad();
    await t.says('As cartas que já entraram continuam na coleção. Não ficou gravado: Coruja do Lago.', '.scan-cannot');
    same('a câmera', (await t.asked()).at(-1), 'close');
    // O dedo que vinha para outro botão não a fecha.
    await t.run(`globalThis.botao('Fechar esta leva').click()`);
    await sleep(200);
    same('aberta', (await t.batch()).id, id);
    // Ao reabrir, ela continua lá, e não começa outra.
    await t.reload();
    await isBad();
    await t.says('As que esperavam a sua resposta não entram.', '.scan-cannot');
    await sleep(300);
    same('ainda aberta', (await t.batch()).id, id);
    const { length } = await t.asked();
    same('a câmera fechada', (await t.asked()).slice(-1), ['close']);
    await shoot(t, 'leva-que-nao-se-le');
    // Falhou ao fechar: continua ali, com o mesmo botão.
    for (const [key, value] of [['falha', 'close_batch'], ['erro', 'NoSpace']]) await t.set(`banco-${key}`, value);
    await t.tap('Fechar esta leva');
    await t.says('Não consegui fechar. Falta espaço', '.scan-cannot');
    same('nada mudou', [(await t.batch()).id, (await t.asked()).length], [id, length]);
    await t.set('banco-espera', '500');
    await sleep(SETTLED);
    // Três toques seguidos fecham uma vez, e não caem na tela nova.
    for (let turn = 0; turn < 3; turn += 1) await t.quick(`document.querySelector('.scan-cannot button')`);
    await t.says('Fechando…', '.scan-cannot');
    await t.set('banco-espera', '0');
    await t.start();
    await t.read({ leu: 1, decisao: enter('Lobo da Neblina', '88') });
    await t.says('✓ Entrou.');
    same('outra, vazia', [(await t.batch()).id !== id, await t.kept()], [true, { '1 Lobo da Neblina': 1 }]);
  },

  async 'os padrões de uma leva que não se lê'(open) {
    const t = await open();
    await t.title('Pronto para ler');
    await t.set('leva-ilegivel', 'sim');
    await sleep(SETTLED);
    await t.quick(`document.querySelector('.scan-strip')`);
    await t.until('os padrões', `document.querySelector('.scan-terms')`);
    await t.tap('Gravar');
    await t.says('Não consigo ler esta leva', '.scan-cannot h2');
    await t.tap('Fechar esta leva');
    await t.start();
  },

  async 'a coleção aberta lê de novo o que a câmera gravou depois'(open) {
    const t = await open({ storage: { 'colecao-linhas': '3' } });
    await t.start();
    await t.set('banco-espera', '4000');
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.until('o pedido a caminho', `sessionStorage.getItem('banco-a-caminho') === '[1]'`);
    // Só a gravação demora: a coleção abre antes dela.
    await t.set('banco-espera', '0');
    await t.go('/colecao/todas');
    await t.until('a coleção', `document.querySelectorAll('.lines .line').length === 3`);
    same('a gravação ainda não chegou', await t.kept(), {});
    await t.set('colecao-linhas', '4');
    await t.until('a carta nova', `document.querySelectorAll('.lines .line').length === 4`);
    same('na leva', await t.kept(), { '1 Raposa do Vale': 1 });
  },

  async 'a carta que o banco já não tem se grava de novo'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.says('✓ Entrou.');
    await t.run(`(() => { const leva = JSON.parse(sessionStorage.getItem('leva-gravada')); leva.cards = []; sessionStorage.setItem('leva-gravada', JSON.stringify(leva)); })()`);
    await t.more();
    await t.tap('+');
    await t.told('já não estava guardada');
    await t.run('history.back()');
    await t.says('já não estava guardada');
    await t.foot('Leva · 01 pendente');
    await t.tap('Tentar');
    await t.says('2 cópias');
    same('de novo', await t.kept(), { '1 Raposa do Vale': 2 });
  },

  async 'a leva seguinte, com o local excluído, espera outro'(open) {
    const defaults = { location: 'caixa', condition: 'NearMint', finish: 'Nonfoil', lang: 'en', proxy: false, no_promos: false, set: null };
    const batch = { id: 'uma', opened_at: 0, closed_at: null, defaults, is_place_lost: false };
    const t = await open({ storage: { 'leva-gravada': JSON.stringify({ batch, cards: [] }) } });
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.says('✓ Entrou.');
    await t.set('local-excluido', 'caixa');
    await sleep(SETTLED);
    await t.quick(`document.querySelector('.scan-count')`);
    await t.tap('Terminar a leva');
    await t.until('a faixa', `texto('.scan-strip').startsWith('local excluído')`);
    await t.tap('Iniciar');
    await t.says('Esta leva', 'h1');
  },

  async 'as fichas do que foi à coleção se pedem uma vez, no fim da leva e ao sair'(open) {
    const t = await open();
    const asked = async () => Number((await t.run(`sessionStorage.getItem('pergunta-fichas')`)) ?? 0);
    await t.start();
    await sleep(300);
    const first = await asked();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') }, { leu: 2, decisao: enter('Coruja do Lago', '12') });
    await t.says('✓ Entrou.');
    await t.will('as duas', async () => Object.keys(await t.kept()).length, 2);
    same('a cada carta, nada', (await asked()) - first, 0);
    await sleep(SETTLED);
    await t.quick(`document.querySelector('.scan-count')`);
    await t.tap('Terminar a leva');
    await t.will('no fim da leva', async () => (await asked()) - first, 1);
    // Ao sair sem nada novo, não se pede de novo.
    await t.until('"Iniciar"', `botao('Iniciar')`);
    await t.go('/menus');
    await t.gone('.scan-page');
    await sleep(300);
    same('sem carta nova', (await asked()) - first, 1);
    // Ao sair com a gravação a caminho, só depois dela.
    await t.go('/camera');
    await t.until('"Iniciar"', `botao('Iniciar')`);
    await t.start();
    await t.set('banco-espera', '1200');
    await t.read({ leu: 1, decisao: enter('Lobo da Neblina', '88') });
    await sleep(200);
    await t.go('/menus');
    await t.gone('.scan-page');
    same('ainda grava', (await asked()) - first, 1);
    await t.will('ao sair', async () => (await asked()) - first, 2);
  },

  async 'o ensaio diz o tempo todo que nada vai para a coleção'(open) {
    const t = await open({ storage: { 'leitor-ensaio': 'sim' } });
    const told = () => t.until('o aviso', `(() => { const one = document.querySelector('.scan-rehearsal')?.getBoundingClientRect();
      const under = document.querySelector('.screen-header').getBoundingClientRect().bottom;
      return texto('.scan-rehearsal') === 'Ensaio: nada vai à coleção.' && one.top >= under - 1 && one.bottom <= innerHeight; })()`);
    await told();
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.says('✓ Entrou.');
    await told();
    await shoot(t, 'ensaio');
    await t.tap('Pausar');
    await sleep(SETTLED);
    await t.quick(`document.querySelector('.scan-strip')`);
    await t.until('os padrões', `document.querySelector('.scan-terms')`);
    await told();
    await t.run('history.back()');
    await t.until('a câmera', `document.querySelector('.scan-count')`);
    await sleep(SETTLED);
    await t.quick(`document.querySelector('.scan-count')`);
    await t.says('Este ensaio some', '.scan-foot p');
    await told();
    await shoot(t, 'ensaio-lista');
    // Nada foi à coleção: não há ficha a pedir, nem ao sair.
    const asked = () => t.run(`sessionStorage.getItem('pergunta-fichas')`);
    const before = await asked();
    await t.go('/menus');
    await t.gone('.scan-page');
    await sleep(300);
    same('sem pedir fichas', await asked(), before);
  },

  async 'a carta que mudou fora desta tela'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.says('✓ Entrou.');
    await t.change(1, 3);
    await t.tap('Cancelar leitura');
    await t.says('Ela já tinha mudado, e mostro como está. ✓ Entrou. ABC 146 · 2009 · inglês · comum · 3 cópias');
    await t.tap('Cancelar leitura');
    await t.says('Cancelada.');
    same('agora sim', await t.kept(), { '1 Raposa do Vale': 0 });
  },

  async 'o que se grava é a carta inteira'(open) {
    const t = await open({ storage: { 'banco-espera': '2500' } });
    await t.start();
    await t.read({ leu: 1, decisao: decision({ Enter: print('Raposa do Vale', '146', { langs: ['pt'] }) }, { lang: LANG }) });
    await t.says('Gravando…');
    // Cancelar antes da resposta: só se diz cancelada quando o banco responde.
    await t.tap('Cancelar leitura');
    await t.says('Tirando…');
    same('a primeira ainda não respondeu', await t.kept(), {});
    same('ainda não cancelada', await t.run(`texto('.scan-told').includes('Cancelada')`), false);
    await t.set('banco-espera', '0');
    await t.says('Cancelada. ABC 146');
    same('zero', await t.kept(), { '1 Raposa do Vale': 0 });
    const { state, auto, name } = await t.card(1);
    same('a carta', [name, state.In.print.set, state.In.print.number, state.In.finish, state.In.lang], ['Raposa do Vale', 'abc', '146', 'Nonfoil', 'pt']);
    same('o que entrou sozinho', auto, state.In);
    // Um idioma que o índice não tem: em inglês, só com a pessoa dizendo.
    await t.set('banco-espera', '0');
    await t.read({ leu: 2, decisao: { ...enter('Coruja do Lago', '12'), lang: { lang: 'es', is_known: false } } });
    await t.says('Ficou para conferir: falta a edição.');
    await t.ask('Coruja do Lago');
    await t.title('Coruja do Lago: é esta?');
    await t.says('Idioma: espanhol.', '.scan-question p');
    await t.option(0);
    await t.resume();
    await t.says('✓ Entrou.');
    same('em inglês', (await t.card(2)).state.In.lang, 'en');
  },

  async 'as repetidas seguidas se respondem juntas, e não voltam do banco'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') }, { leu: 2, decisao: enter('Raposa do Vale', '146') });
    await t.read({ leu: 3, nome: 'Raposa do Vale' }, { saiu: 3 });
    // A terceira já está no banco, como pergunta, quando a resposta chega.
    await t.will('a pergunta guardada', async () => Object.keys((await t.card(3))?.state ?? {}), ['Ask']);
    await t.read({ leu: 3, decisao: enter('Raposa do Vale', '146') });
    await t.waits(1);
    await t.ask('Raposa do Vale');
    await t.title('Vi Raposa do Vale mais 2 vezes.');
    await t.tap('Nenhuma');
    await t.resume();
    await t.foot('Leva · 1');
    await t.will('nenhuma pergunta', t.asks, []);
    await t.send('Page.reload');
    await t.foot('Leva · 1');
  },

  async 'a repetida noutro idioma não entra pelo da primeira'(open) {
    const t = await open();
    await t.start();
    const langs = ['pt'];
    const read = (lang) => decision({ Enter: print('Raposa do Vale', '146', { langs }) }, { lang: { lang, is_known: true } });
    await t.read({ leu: 1, decisao: read('en') }, { leu: 2, decisao: read('en') }, { leu: 3, decisao: read('pt') });
    await t.waits(2);
    await t.answer('Raposa do Vale', 'Outra cópia');
    await t.until('a em português', `conferir('Raposa do Vale')?.textContent.includes('português')`);
    await t.answer('Raposa do Vale', 'Outra cópia');
    await t.resume();
    await t.foot('Leva · 3');
    const lang = async (no) => (await t.card(no)).state.In.lang;
    same('os idiomas', [await lang(1), await lang(2), await lang(3)], ['en', 'en', 'pt']);
  },

  async 'desfazer e pôr de volta com o banco lento'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.says('✓ Entrou.');
    await sleep(SETTLED);
    await t.set('banco-espera', '2500');
    await t.quick(`botao('Cancelar leitura')`);
    await t.says('Tirando…');
    await t.tap('Desfazer');
    // A retirada ainda corre.
    await sleep(100);
    same('nada se anuncia', await t.run(`texto('.scan-told')`), 'Gravando…');
    await sleep(SETTLED);
    await t.quick(`document.querySelector('.scan-count')`);
    await t.says('Gravando…', '.scan-foot p');
    same('não termina', await t.run(`!!botao('Terminar a leva')`), false);
    await t.set('banco-espera', '0');
    await t.until('terminar', `botao('Terminar a leva')`);
    same('voltou', await t.kept(), { '1 Raposa do Vale': 1 });
  },

  async 'a permissão de tirar vale para um pedido só'(open) {
    const t = await open({ storage: { 'banco-linha': 'mexida' } });
    await t.start();
    const cancel = async () => {
      await t.tap('Cancelar leitura', '.scan-acts button');
      await t.waits(1);
      await t.ask('Raposa do Vale');
      await t.says('agora são 5', '.scan-question');
    };
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await cancel();
    await t.change(1, 3);
    await t.tap('Tirar assim mesmo');
    await t.resume();
    await t.says('Ela já tinha mudado, e mostro como está. ✓ Entrou. ABC 146 · 2009 · inglês · comum · 3 cópias');
    await cancel();
    same('nada saiu', await t.kept(), { '1 Raposa do Vale': 3 });
    // A resposta que se perde também gasta a permissão.
    await t.set('banco-falha', 'keep');
    await t.set('banco-erro', 'Interrupted');
    await t.tap('Tirar assim mesmo');
    await t.resume();
    await t.says('Não sei se saiu da coleção.');
    await t.tap('Tentar');
    await t.waits(1);
    await t.ask('Raposa do Vale');
    await t.says('agora são 5', '.scan-question');
    await t.tap('Tirar assim mesmo');
    await t.resume();
    await t.says('Cancelada.');
  },

  async 'corrigir uma linha mexida, sem mudar a quantidade'(open) {
    const editions = [print('Raposa do Vale', '146'), print('Raposa do Vale', '149')];
    const t = await open({ storage: { 'leitor-edicoes': JSON.stringify(editions), 'banco-linha': 'mexida' } });
    const fix = async () => {
      await t.tap('Outra edição');
      await t.option(1);
      await t.tap('Conferir');
      await t.says('agora são 5', '.scan-question');
    };
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.more();
    await fix();
    await t.tap('Deixar como está');
    await t.told('✓ Entrou. ABC 146');
    await fix();
    await t.tap('Corrigir assim mesmo');
    await t.told('✓ Entrou. ABC 149');
    same('uma', await t.kept(), { '1 Raposa do Vale': 1 });
  },

  async 'terminar com o banco lento não toca na leva nova'(open) {
    const t = await open();
    const end = async (no) => {
      await t.start();
      await t.read({ leu: 1, decisao: enter('Raposa do Vale', no) });
      await t.says('✓ Entrou.');
      await sleep(SETTLED);
      await t.quick(`document.querySelector('.scan-count')`);
      await t.until('terminar', `botao('Terminar a leva')`);
      await t.set('banco-espera', '2500');
      await t.tap('Terminar a leva');
      await t.says('Terminando…', '.scan-foot p');
    };
    const next = async () => {
      // Enquanto ela termina, não se lê.
      await sleep(SETTLED);
      same('sem "Iniciar"', await t.run(`!!botao('Iniciar')`), false);
      await t.set('banco-espera', '0');
      await t.start();
      await t.read({ leu: 1, decisao: enter('Coruja do Lago', '12') });
      await t.title('Coruja do Lago');
      await t.says('✓ Entrou.');
      await sleep(300);
      same('a leva nova', await t.kept(), { '1 Coruja do Lago': 1 });
      await t.title('Coruja do Lago');
      same('a câmera aberta', (await t.asked()).filter((one) => one === 'open' || one === 'close').at(-1), 'open');
    };
    await end('146');
    await t.run('history.back()');
    await t.until('a câmera', `document.querySelector('.scan-camera')`);
    await next();
    // Saindo da tela, também.
    await t.read({ saiu: 1 });
    await sleep(SETTLED);
    await t.quick(`document.querySelector('.scan-count')`);
    await t.until('terminar', `botao('Terminar a leva')`);
    await t.set('banco-espera', '2500');
    await t.tap('Terminar a leva');
    await t.says('Terminando…', '.scan-foot p');
    await t.run('history.back()');
    await t.until('a câmera', `document.querySelector('.scan-camera')`);
    await t.go('/menus');
    await t.gone('.scan-page');
    await t.go('/camera');
    await t.until('a câmera', `document.querySelector('.scan-camera')`);
    await next();
  },

  async 'de duas iguais, uma sempre entra'(open) {
    const t = await open();
    await t.start();
    const fox = print('Raposa do Vale', '146', { langs: ['pt'] });
    // A decisão da primeira chega depois da segunda, e noutro idioma.
    await t.read({ leu: 1, nome: 'Raposa do Vale' }, { saiu: 1 });
    await t.read({ leu: 2, decisao: decision({ Enter: fox }, { lang: LANG }) });
    await t.read({ leu: 1, decisao: decision({ Enter: fox }, { lang: { lang: 'en', is_known: true } }) });
    await t.waits(1);
    await t.will('a primeira', t.kept, { '1 Raposa do Vale': 1 });
    await t.answer('Raposa do Vale', 'A mesma');
    await t.resume();
    await t.foot('Leva · 1');
    await t.will('nenhuma pergunta', t.asks, []);
  },

  async 'terminar sem resposta para a tela'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.says('✓ Entrou.');
    await sleep(SETTLED);
    await t.quick(`document.querySelector('.scan-count')`);
    await t.until('terminar', `botao('Terminar a leva')`);
    for (const [key, value] of [['erro', 'Interrupted'], ['entrou', 'close_batch'], ['falha', 'close_batch']]) await t.set(`banco-${key}`, value);
    await t.tap('Terminar a leva');
    const stuck = () => t.says('Não sei se a leva terminou', '.scan-cannot');
    const only = async () => same('um botão', JSON.parse(await t.run(`JSON.stringify([...document.querySelectorAll('.scan-page button')].map((one) => one.textContent))`)).filter((one) => one.trim()), ['Tentar de novo']);
    await stuck();
    await only();
    await t.will('a câmera fechada', async () => (await t.asked()).at(-1), 'close');
    await t.says('Não sei se a leva terminou', '.scan-page > .unseen');
    await shoot(t, 'fim-sem-resposta');
    // Sair e voltar mostra o mesmo, e a câmera não abre.
    await t.go('/menus');
    await t.gone('.scan-page');
    await t.go('/camera');
    await stuck();
    await only();
    same('ainda fechada', (await t.asked()).at(-1), 'close');
    await t.set('banco-falha', 'close_batch');
    await t.tap('Tentar de novo');
    await t.until('a falha', `!sessionStorage.getItem('banco-falha')`);
    await stuck();
    await t.tap('Tentar de novo');
    await t.title('Pronto para ler');
    await t.foot('Leva · 0');
    // Terminada por outra janela: diz o que não entrou.
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.says('✓ Entrou.');
    await t.run(`sessionStorage.removeItem('leva-gravada')`);
    await t.read({ leu: 2, decisao: enter('Coruja do Lago', '12') });
    await t.says('Esta leva já terminou', '.scan-cannot');
    await t.says('Não ficou gravado: Coruja do Lago.', '.scan-cannot');
    await t.tap('Recarregar');
    await t.title('Pronto para ler');
    await t.start();
    await t.read({ leu: 1, decisao: enter('Lobo da Neblina', '88') });
    await t.says('✓ Entrou.');
    same('a nova', await t.kept(), { '1 Lobo da Neblina': 1 });
  },

  async 'sair e voltar enquanto se pergunta de novo se a leva terminou'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.says('✓ Entrou.');
    await sleep(SETTLED);
    await t.quick(`document.querySelector('.scan-count')`);
    await t.until('terminar', `botao('Terminar a leva')`);
    for (const [key, value] of [['erro', 'Interrupted'], ['entrou', 'close_batch'], ['falha', 'close_batch']]) await t.set(`banco-${key}`, value);
    await t.tap('Terminar a leva');
    await t.says('Não sei se a leva terminou', '.scan-cannot');
    await t.set('banco-espera', '1500');
    await t.tap('Tentar de novo');
    await t.says('Perguntando de novo', '.scan-cannot');
    await t.go('/menus');
    await t.gone('.scan-page');
    await t.go('/camera');
    await t.says('Perguntando de novo', '.scan-cannot');
    // A resposta chega à tela que está aberta, e é ela que abre a câmera.
    await t.title('Pronto para ler');
    await t.gone('.scan-wait');
    same('a câmera', (await t.asked()).at(-1), 'open');
    await t.set('banco-espera', '0');
    await t.foot('Leva · 0');
    await t.start();
    await t.read({ leu: 1, decisao: enter('Coruja do Lago', '12') });
    await t.says('✓ Entrou.');
    same('a nova', await t.kept(), { '1 Coruja do Lago': 1 });
  },

  async 'a leva terminada por fora não manda passar de novo a que pode ter entrado'(open) {
    const t = await open();
    await t.start();
    for (const [key, value] of [['erro', 'Interrupted'], ['entrou', 'keep'], ['falha', 'keep']]) await t.set(`banco-${key}`, value);
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.says('Não sei se foi gravada.');
    await t.run(`sessionStorage.removeItem('leva-gravada')`);
    await t.read({ leu: 2, decisao: enter('Coruja do Lago', '12') });
    await t.says('Esta leva já terminou', '.scan-cannot');
    await t.says('Não ficou gravado: Coruja do Lago. Não sei se Raposa do Vale ficou gravada: confira na coleção antes de passar de novo.', '.scan-cannot');
    await shoot(t, 'leva-ja-terminada');
  },

  async 'recarregar não faz a repetida entrar sozinha'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, decisao: doubt('Raposa do Vale', '146', '149') });
    await t.read({ leu: 2, decisao: enter('Raposa do Vale', '146') });
    await t.waits(2);
    await t.ask('Raposa do Vale');
    await t.title('Raposa do Vale: qual destas?');
    await t.option(1);
    await t.will('a primeira', t.kept, { '1 Raposa do Vale': 1 });
    await t.reload();
    await t.waits(1);
    await t.foot('Leva · 1');
    same('só a primeira', await t.kept(), { '1 Raposa do Vale': 1 });
    // Noutro idioma, a terceira também pergunta.
    await t.start();
    await t.read({ leu: 1, decisao: decision({ Enter: print('Raposa do Vale', '146', { langs: ['pt'] }) }, { lang: LANG }) });
    await t.waits(2);
    same('ainda só a primeira', await t.kept(), { '1 Raposa do Vale': 1 });
    await t.answer('Raposa do Vale', 'Outra cópia');
    await t.says('Para conferir · 1', 'h1');
    await t.answer('Raposa do Vale', 'A mesma');
    await t.will('as duas', t.kept, { '1 Raposa do Vale': 1, '2 Raposa do Vale': 1 });
    await t.will('nenhuma pergunta', t.asks, []);
  },

  async 'a repetida que perdeu a de antes pergunta, e tem "Nenhuma"'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, nome: 'Raposa do Vale' });
    await t.read({ leu: 2, decisao: enter('Raposa do Vale', '146') });
    await t.waits(1);
    await t.read({ leu: 1, decisao: enter('Coruja do Lago', '12') });
    await t.will('só a coruja', t.kept, { '1 Coruja do Lago': 1 });
    await t.ask('Raposa do Vale');
    await t.title('Vi Raposa do Vale, ABC 146.');
    await shoot(t, 'sem-a-de-antes');
    await t.tap('Nenhuma');
    await t.will('nenhuma pergunta', t.asks, []);
    same('continua', await t.kept(), { '1 Coruja do Lago': 1 });
  },

  async 'a volta de uma carta, com outra no meio, pergunta'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.read({ leu: 2, decisao: enter('Coruja do Lago', '12') });
    await t.read({ leu: 3, desde: 1 });
    await t.read({ leu: 3, decisao: enter('Raposa do Vale', '146') });
    await t.says('Ficou para conferir: outra cópia ou a mesma?');
    await t.will('as duas', t.kept, { '1 Raposa do Vale': 1, '2 Coruja do Lago': 1 });
  },

  async 'com os padrões a caminho, "Iniciar" espera'(open) {
    const t = await open({ storage: { 'local-excluido': '' } });
    await t.until('a leva', `botao('Iniciar')`);
    await sleep(SETTLED);
    await t.quick(`document.querySelector('.scan-strip')`);
    await t.until('os padrões', `document.querySelectorAll('.scan-terms select').length === 4`);
    await t.run(`(() => { const one = document.querySelector('.scan-terms input[type=text]'); one.value = 'ABC'; one.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    await t.set('banco-espera', '1500');
    await t.tap('Gravar', '.scan-foot button');
    await t.run('history.back()');
    await t.hint('Gravando o que vale para esta leva');
    same('sem "Iniciar"', await t.run(`!!botao('Iniciar')`), false);
    // Noutra visita à tela, também.
    await t.go('/menus');
    await t.gone('.scan-page');
    await t.go('/camera');
    await t.hint('Gravando o que vale para esta leva');
    same('ainda sem', await t.run(`!!botao('Iniciar')`), false);
    await t.start();
    same('a faixa', (await t.run(`texto('.scan-strip')`)).startsWith('só ABC'), true);
    same('o leitor', JSON.parse(await t.run(`sessionStorage.getItem('leitor-limites')`)).set, 'abc');
  },

  async 'a resposta atrasada dos padrões troca "Tentar de novo" por "Recarregar"'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.says('✓ Entrou.');
    await t.tap('Pausar');
    await sleep(SETTLED);
    await t.quick(`document.querySelector('.scan-strip')`);
    await t.until('os padrões', `document.querySelectorAll('.scan-terms select').length === 4`);
    await t.set('banco-espera', '4000');
    await t.tap('Gravar', '.scan-foot button');
    await t.run('history.back()');
    await t.until('a câmera', `document.querySelector('.scan-camera')`);
    for (const [key, value] of [['espera', '0'], ['erro', 'Interrupted'], ['entrou', 'close_batch'], ['falha', 'close_batch']]) await t.set(`banco-${key}`, value);
    await sleep(SETTLED);
    await t.quick(`document.querySelector('.scan-count')`);
    await t.tap('Terminar a leva');
    await t.says('Não sei se a leva terminou', '.scan-cannot');
    await t.until('"Recarregar"', `botao('Recarregar')`);
    await t.says('Esta leva já terminou', '.scan-cannot');
    await t.tap('Recarregar');
    await t.title('Pronto para ler');
  },

  async 'o idioma e a estrela lidos valem para a carta achada pela busca'(open) {
    const langs = ['pt'];
    const t = await open({ storage: { 'leitor-edicoes': JSON.stringify([print('Shock', '156', { langs })]) } });
    await t.start();
    await t.read({ leu: 1, decisao: decision('NoAnswer', { lang: LANG, maybe_foil: true }) });
    await t.answer('Carta sem nome lido', 'Buscar nome');
    await t.type('shock');
    await t.pickFound('Shock');
    await t.until('a edição', `document.querySelectorAll('.scan-option').length === 1`);
    await t.option(0);
    await t.ask('Shock');
    await t.title('Shock, ABC 156');
    same('nada entrou', await t.kept(), {});
    await t.tap('Foil', '.scan-question button');
    await t.resume();
    await t.says('✓ Entrou. ABC 156 · 2009 · português · foil');
  },

  async 'a edição escolhida vale para uma leitura, e não cala a pergunta das cópias'(open) {
    const editions = [print('Raposa do Vale', '146'), print('Raposa do Vale', '149')];
    const t = await open({ storage: { 'leitor-edicoes': JSON.stringify(editions) } });
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.read({ leu: 2, decisao: doubt('Raposa do Vale', '146', '149') });
    await t.ask('Raposa do Vale');
    await t.tap('Outra edição');
    await t.until('as edições', `document.querySelectorAll('.scan-option').length === 2`);
    // A terceira chega com as edições da segunda abertas.
    await t.read({ leu: 3, decisao: enter('Raposa do Vale', '146') });
    await t.option(1);
    await t.title('Vi Raposa do Vale outra vez.');
    await t.says('ABC 149', '.scan-question');
    same('só a primeira', await t.kept(), { '1 Raposa do Vale': 1 });
    await t.tap('É outra: somar 1');
    await t.until('a terceira', `conferir('Raposa do Vale')?.textContent.includes('ABC 146')`);
    await t.answer('Raposa do Vale', 'Outra cópia');
    await t.will('três', t.kept, { '1 Raposa do Vale': 1, '2 Raposa do Vale': 1, '3 Raposa do Vale': 1 });
    const number = async (no) => (await t.card(no)).state.In.print.number;
    same('as edições', [await number(1), await number(2), await number(3)], ['146', '149', '146']);
  },

  async 'a decisão que chega com a pergunta aberta não a muda'(open) {
    const editions = [print('Raposa do Vale', '146'), print('Raposa do Vale', '149')];
    const t = await open({ storage: { 'leitor-edicoes': JSON.stringify(editions) } });
    await t.start();
    await t.read({ leu: 1, decisao: enter('Coruja do Lago', '12') });
    await t.read({ leu: 2, nome: 'Raposa do Vale' }, { saiu: 2 });
    await t.waits(1);
    await t.ask('Raposa do Vale');
    await t.tap('Ver as edições');
    await t.until('as edições', `document.querySelectorAll('.scan-option').length === 2`);
    // A decisão que chega com ela aberta não muda nada debaixo do dedo: vale o que a pessoa escolhe.
    await sleep(SETTLED);
    await t.down(`document.querySelectorAll('.scan-option')[1]`);
    await t.read({ leu: 2, decisao: enter('Raposa do Vale', '146') });
    await sleep(200);
    await t.title('Raposa do Vale: todas as edições');
    await t.up();
    await t.will('a da pessoa', async () => (await t.card(2)).state.In?.print.number, '149');
    await t.resume();
    // Pela busca, também. Ao voltar sem escolher, a pergunta continua.
    await t.read({ leu: 3, decisao: decision('NoAnswer') });
    await t.answer('Carta sem nome lido', 'Buscar nome');
    await t.type('shock');
    await t.read({ leu: 3, decisao: enter('Lobo da Neblina', '88') });
    await sleep(200);
    await t.title('Que carta é?');
    await t.tap('Voltar', '.scan-question button');
    await t.until('ainda espera', `conferir('Carta sem nome lido')`);
    await t.will('as duas', t.kept, { '1 Coruja do Lago': 1, '2 Raposa do Vale': 1 });
  },

  async 'corrigir para uma igual à vizinha pergunta as cópias'(open) {
    const editions = [print('Raposa do Vale', '146'), print('Raposa do Vale', '149')];
    const t = await open({ storage: { 'leitor-edicoes': JSON.stringify(editions) } });
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') }, { leu: 2, decisao: enter('Raposa do Vale', '149') });
    await t.says('✓ Entrou. ABC 149');
    await t.more();
    await t.tap('Outra edição');
    await t.option(0);
    await t.will('a edição nova', async () => (await t.card(2)).state.In?.print.number, '146');
    // A página fecha antes da resposta: a pergunta volta.
    await t.reload();
    await t.waits(1);
    await t.ask('Raposa do Vale');
    await t.title('Vi Raposa do Vale outra vez.');
    await t.says('Já está na coleção.', '.scan-question');
    await shoot(t, 'corrigida-igual');
    await t.tap('É a mesma');
    await t.will('uma', t.kept, { '1 Raposa do Vale': 1 });
    await t.run('history.back()');
    // Cancelar a primeira traz a pergunta da que era a mesma.
    await t.list();
    await t.tap('Cancelar leitura', '.scan-list button');
    await t.until('a pergunta', `document.querySelector('.scan-foot').textContent.includes('por conferir')`);
    await t.tap('Conferir', '.scan-foot button');
    await t.ask('Raposa do Vale');
    await t.title('Vi Raposa do Vale, ABC 146.');
    await t.tap('Somar 1');
    await t.will('a segunda', t.kept, { '1 Raposa do Vale': 0, '2 Raposa do Vale': 1 });
  },

  async 'o dedo não termina numa carta que mudou debaixo dele'(open) {
    const t = await open();
    /** Outra janela muda a carta: a edição, ou só a quantidade. */
    const change = (what) => t.run(`(() => { const leva = JSON.parse(sessionStorage.getItem('leva-gravada'));
      const [one] = leva.cards; one.rev += 5; ${what}; sessionStorage.setItem('leva-gravada', JSON.stringify(leva)); return one.rev; })()`);
    const turn = async (undo, add, what, now, left) => {
      const rev = await change(what);
      await t.set('banco-espera', '900');
      await t.tap(add);
      await sleep(SETTLED);
      await t.down(undo);
      await t.until('a outra', now);
      await t.up();
      // Nem o toque que cai logo depois de ela mudar.
      await t.quick(undo);
      await t.set('banco-espera', '0');
      await sleep(100);
      await t.until('o banco em dia', `sessionStorage.getItem('banco-a-caminho') === '[]'`);
      same('nada se gravou', (await t.batch()).cards[0].rev, rev);
      same('ela fica', await t.kept(), left);
    };
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.says('✓ Entrou.');
    const undo = `botao('Cancelar leitura')`;
    await t.more();
    await turn(undo, '+', `one.name = 'Coruja do Lago'; one.entry.name = 'Coruja do Lago'`, `texto('.scan-more h3') === 'Coruja do Lago'`, { '1 Coruja do Lago': 1 });
    await turn(undo, '+', `one.copies = 3`, `texto('.scan-more [role=status]').includes('3 cópias')`, { '1 Coruja do Lago': 3 });
    // Na lista, também.
    await t.resume();
    await t.list();
    await turn(undo, '+1 cópia', `one.copies = 2`, `texto('.scan-line').includes('2 cópias')`, { '1 Coruja do Lago': 2 });
    // Os toques seguidos da própria pessoa valem todos.
    await sleep(SETTLED);
    for (let turn = 0; turn < 3; turn += 1) await t.quick(`botao('+1 cópia')`);
    await t.will('as somadas', t.kept, { '1 Coruja do Lago': 5 });
  },

  async 'a pergunta diz quantas cópias saem'(open) {
    const editions = [print('Raposa do Vale', '146'), print('Raposa do Vale', '149')];
    const t = await open({ storage: { 'leitor-edicoes': JSON.stringify(editions) } });
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') }, { leu: 2, decisao: enter('Raposa do Vale', '149') });
    await t.says('✓ Entrou. ABC 149');
    await t.more();
    await t.tap('+');
    await t.will('duas', t.kept, { '1 Raposa do Vale': 1, '2 Raposa do Vale': 2 });
    await t.tap('Outra edição');
    await t.option(0);
    await t.tap('Conferir');
    await t.title('Vi Raposa do Vale outra vez.');
    await t.says('Já pus 2 cópias na coleção.', '.scan-question');
    await shoot(t, 'tirar-as-duas');
    await t.tap('É a mesma: tirar as 2');
    await t.will('uma', t.kept, { '1 Raposa do Vale': 1 });
  },

  async 'a que se deu como a mesma volta a perguntar se a outra é outra edição'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, nome: 'Raposa do Vale' }, { leu: 2, decisao: enter('Raposa do Vale', '146') });
    await t.answer('Raposa do Vale', 'A mesma');
    await t.will('só a primeira espera', t.asks, [1]);
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '149') });
    await t.will('a pergunta', t.asks, [2]);
    same('a 149', await t.kept(), { '1 Raposa do Vale': 1 });
  },

  async 'a carta que só passou fica na leva'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, decisao: { ...enter('Raposa do Vale', '146'), is_final: false } }, { saiu: 1 });
    await t.will('não reconhecida', async () => (await t.card(1))?.state, 'Unread');
    await t.read({ leu: 2, decisao: { ...enter('Raposa do Vale', '146'), is_final: false } });
    await sleep(100);
    await t.go('/menus');
    await t.gone('.scan-page');
    await t.will('a outra também', async () => (await t.card(2))?.state, 'Unread');
  },

  async 'o que entrou mais de uma vez se diz no fim'(open) {
    const t = await open();
    await t.start();
    const cards = [['Raposa do Vale', '146'], ['Coruja do Lago', '12'], ['Raposa do Vale', '146'], ['Lobo da Neblina', '88'], ['Raposa do Vale', '146']];
    for (const [at, [name, number]] of cards.entries()) await t.read({ leu: at + 1, decisao: enter(name, number) });
    await t.foot('Leva · 5');
    await sleep(SETTLED);
    await t.quick(`document.querySelector('.scan-count')`);
    await t.says('Entraram mais de uma vez: Raposa do Vale, ABC 146: 3.', '.scan-list');
    await t.until('terminar', `botao('Terminar a leva')`);
    await shoot(t, 'mais-de-uma-vez');
  },

  async 'os padrões sem resposta se releem antes de iniciar'(open) {
    const t = await open();
    await t.until('a leva', `botao('Iniciar')`);
    await sleep(SETTLED);
    await t.quick(`document.querySelector('.scan-strip')`);
    await t.until('os padrões', `document.querySelectorAll('.scan-terms select').length === 4`);
    await t.run(`(() => { const one = document.querySelector('.scan-terms input[type=text]'); one.value = 'ABC'; one.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    await t.set('banco-espera', '1500');
    for (const [key, value] of [['erro', 'Interrupted'], ['entrou', 'set_defaults'], ['falha', 'set_defaults']]) await t.set(`banco-${key}`, value);
    await t.tap('Gravar', '.scan-foot button');
    await t.says('Não sei se gravei', '.scan-foot p');
    await shoot(t, 'padroes-sem-resposta');
    same('nem se grava de novo', await t.run(`botao('Gravar').getAttribute('aria-disabled')`), 'true');
    await t.run('history.back()');
    await t.start();
    same('a faixa', (await t.run(`texto('.scan-strip')`)).startsWith('só ABC'), true);
    same('o leitor', JSON.parse(await t.run(`sessionStorage.getItem('leitor-limites')`)).set, 'abc');
  },

  async 'o nome da que saiu fica apagado, e a pergunta diz de que carta é'(open) {
    const whose = (t, what) => t.says(what, '.scan-whose');
    const faint = (t) => t.run(`!!document.querySelector('.scan-title.maybe')`);
    for (const [name, height, letter] of [['360x780', 780, 1], ['360x640', 640, 1], ['letra-2', 780, 2], ['360x640-letra-2', 640, 2]]) {
      const t = await open({ width: 360, height, letter });
      await t.start();
      await t.until('as fontes', `document.fonts.status === 'loaded' && document.fonts.size`);
      same(`${name}, sem carta`, await t.run(`texto('.scan-whose')`), '');
      await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
      await t.says('✓ Entrou.');
      await whose(t, 'Esta carta');
      same(`${name}, na câmera`, await faint(t), false);
      const places = () => t.run(`JSON.stringify([...document.querySelectorAll('.scan-view, .scan-title, .scan-told, .scan-acts button, .scan-foot button')].map((one) => { const { x, y, width, height } = one.getBoundingClientRect(); return [x, y, width, height]; }))`);
      const before = await places();
      await t.read({ saiu: 1 });
      await whose(t, 'Última carta');
      same(`${name}, saiu`, await faint(t), true);
      same(`${name}, nada andou`, await places(), before);
      await shoot(t, `saiu-${name}`);
      // Os botões ainda são dela.
      await t.tap('Cancelar leitura');
      await t.says('Cancelada.');
      await t.tap('Desfazer');
      await t.says('✓ Entrou.');
      // A pergunta diz de que carta é, e não anda quando outra passa.
      await t.read({ leu: 2, decisao: doubt('Guardião da Ponte', '10', '11', '12') });
      await t.title('Guardião da Ponte');
      await whose(t, 'Esta carta');
      await t.read({ leu: 3, nome: 'Coruja do Lago' });
      await t.title('Coruja do Lago');
      await t.ask('Guardião da Ponte');
      await t.title('Guardião da Ponte: qual destas?');
      await whose(t, 'Carta anterior');
      await shoot(t, `pergunta-${name}`);
    }
  },

  async 'sem o nome lido, "É outra carta" vem antes das opções'(open) {
    for (const [name, height, letter] of [['360x780', 780, 1], ['360x640', 640, 1], ['letra-2', 780, 2], ['360x640-letra-2', 640, 2]]) {
      const t = await open({ width: 360, height, letter });
      await t.start();
      await t.read({ leu: 1, decisao: { ...doubt('Guardião da Ponte', '10', '11'), why: 'NameNotRead' } });
      await t.ask('Guardião da Ponte');
      await t.title('Não li o nome. É uma destas?');
      same(`${name}, cada opção diz a carta`, await t.run(`document.querySelector('.scan-option').textContent.includes('Guardião da Ponte')`), true);
      const wrong = await t.run(`(() => { const [one, box] = [botao('É outra carta'), document.querySelector('.scan-list')].map((one) => one.getBoundingClientRect());
        return one.top >= box.top && one.bottom <= box.bottom ? '' : 'o botão vai de ' + one.top + ' a ' + one.bottom + ', e o painel, de ' + box.top + ' a ' + box.bottom; })()`);
      same(`${name}, à vista`, wrong, '');
      await shoot(t, `sem-nome-${name}`);
      if (letter === 1) {
        await t.tap('É outra carta');
        await t.title('Que carta é?');
      }
    }
  },

  async 'a carta com outro nome impresso mostra os dois'(open) {
    const titled = { titles: ['Sentinela da Aurora Que Não Se Apaga'] };
    const fox = (number, more = titled) => print('Raposa do Vale', number, { langs: ['pt'], ...more });
    for (const [name, height, letter] of [['360x780', 780, 1], ['360x640-letra-2', 640, 2]]) {
      const editions = [fox('146'), fox('149', {})];
      const t = await open({ width: 360, height, letter, storage: { 'leitor-edicoes': JSON.stringify(editions) } });
      await t.start();
      // O que se leu aparece antes de se saber a edição.
      await t.read({ leu: 1, nome: 'Raposa do Vale', impresso: 'Sentinela da Aurora Que Não Se Apaga' });
      await t.title('Sentinela da Aurora Que Não Se Apaga');
      await t.says('É a Raposa do Vale', '.scan-alias');
      await t.read({ leu: 1, decisao: decision({ Enter: fox('146') }, { lang: LANG }) });
      await t.title('Sentinela da Aurora Que Não Se Apaga');
      await t.says('É a Raposa do Vale', '.scan-alias');
      await t.says('✓ Entrou. ABC 146 · 2009 · português · comum');
      await t.until('a frase falada', `texto('.scan-page > .unseen').startsWith('Sentinela da Aurora Que Não Se Apaga, que é a Raposa do Vale, ABC 146')`);
      await t.will('o nome da coleção', t.kept, { '1 Raposa do Vale': 1 });
      await shoot(t, `dois-nomes-${name}`);
      await reach(t, `${name}, os botões`, '.scan-body', '.scan-card + .scan-alias, .scan-card + .scan-acts .button:not(.away)');
      await t.tap('Cancelar leitura');
      await t.says('Cancelada.');
      await t.says('É a Raposa do Vale', '.scan-alias');
      await t.tap('Desfazer');
      await t.says('✓ Entrou.');
      // Todas as edições são da carta de sempre, e só a que traz o outro nome o mostra.
      await t.more();
      await t.says('É a Raposa do Vale', '.scan-more');
      await t.tap('Outra edição');
      await t.title('Raposa do Vale: todas as edições');
      await t.until('as edições', `document.querySelectorAll('.scan-option').length === 2`);
      const shows = () => t.run(`[...document.querySelectorAll('.scan-option')].map((one) => one.textContent.includes('Sentinela da Aurora')).join()`);
      same(`${name}, as opções`, await shows(), 'true,false');
      await t.tap('Voltar');
      // Na lista, também depois de recarregar.
      await t.reload();
      await sleep(SETTLED);
      await t.quick(`document.querySelector('.scan-count')`);
      await t.until('a lista', `document.querySelector('.scan-list .scan-line')`);
      await t.until('os dois na lista', `linha('Sentinela da Aurora Que Não Se Apaga')?.textContent.includes('É a Raposa do Vale')`);
      await shoot(t, `dois-nomes-lista-${name}`);
      await t.run('history.back()');
      await t.start();
      // Na pergunta: no título se todas o trazem, e na opção se só uma.
      await t.read({ leu: 1, decisao: decision({ AskPrint: { prints: [fox('146'), fox('150')], has_more: false } }) });
      await t.ask('Sentinela da Aurora Que Não Se Apaga');
      await t.title('Sentinela da Aurora Que Não Se Apaga: qual destas?');
      await t.says('É a Raposa do Vale', '.scan-alias');
      await shoot(t, `dois-nomes-pergunta-${name}`);
      await t.tap('Cancelar leitura', '.scan-question button');
      await t.resume();
      await t.read({ leu: 2, decisao: decision({ AskPrint: { prints: [fox('146'), fox('149', {})], has_more: false } }) });
      await t.ask('Raposa do Vale');
      await t.title('Raposa do Vale: qual destas?');
      same(`${name}, uma só o traz`, await shows(), 'true,false');
      await shoot(t, `dois-nomes-opcao-${name}`);
      await reach(t, `${name}, pergunta`, '.scan-list', '.scan-question button:not(.away)');
    }
  },

  async 'a imagem fica das que se conferiu, corrigiu ou releu, e a pessoa apaga todas'(open) {
    const editions = [print('Raposa do Vale', '146'), print('Raposa do Vale', '149')];
    const t = await open({ storage: { 'leitor-edicoes': JSON.stringify(editions) } });
    const images = async () => Object.fromEntries(Object.entries(JSON.parse(await t.run(`sessionStorage.getItem('leitor-imagens') ?? '{}'`))).map(([no, { why, right }]) => [no, right ? `${why} ${right}` : why]));
    const terms = async () => { await t.tap('Pausar'); await sleep(SETTLED); await t.quick(`document.querySelector('.scan-strip')`); await t.says('Esta leva', 'h1'); };
    await t.start();
    // A que entrou certa não se guarda.
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.says('✓ Entrou. ABC 146');
    same('a certa', await images(), {});
    // Corrigida, fica com o que a pessoa disse. Desfeita, sai.
    const fix = async () => { await t.more(); await t.tap('Outra edição'); await t.option(1); };
    await fix();
    await t.will('a corrigida', images, { 1: 'Corrected Raposa do Vale abc 149 en' });
    await t.resume();
    await t.tap('Desfazer');
    await t.will('desfeita', images, {});
    // A dúvida fica, com a resposta ou sem ela.
    await t.read({ saiu: 1 }, { leu: 2, decisao: doubt('Coruja do Lago', '12', '15') });
    await t.waits(1);
    await t.will('a dúvida', images, { 2: 'Doubt' });
    await t.ask('Coruja do Lago');
    await t.option(1);
    await t.will('respondida', images, { 2: 'Doubt Coruja do Lago abc 15 en' });
    await t.resume();
    // A que o leitor resolve sozinho sai.
    await t.read({ saiu: 2 }, { leu: 3, decisao: doubt('Ponte Antiga', '201', '202') });
    await t.waits(1);
    await t.will('outra dúvida', async () => Object.keys(await images()), ['2', '3']);
    await t.read({ leu: 3, decisao: enter('Ponte Antiga', '201') });
    await t.waits(0);
    await t.will('resolvida', async () => Object.keys(await images()), ['2']);
    await t.tap('Ler de novo');
    await t.will('relida', async () => (await images())[3], 'Reread');
    // Cheio: diz uma vez, e a leitura segue.
    await t.set('leitor-imagem', 'Full');
    await t.read({ leu: 4, decisao: doubt('Guardião da Ponte', '10', '11') });
    await t.until('o espaço', `document.querySelector('.scan-advice').textContent.startsWith('O espaço das imagens encheu.')`);
    await t.until('e some', `!document.querySelector('.scan-advice').textContent`);
    await t.read({ saiu: 4 }, { leu: 5, decisao: doubt('Espada', '80', '81') });
    await t.waits(2);
    await sleep(300);
    same('uma vez só', await t.run(`document.querySelector('.scan-advice').textContent`), '');
    await t.set('leitor-imagem', '');
    await terms();
    await t.says('Corrigidas ou relidas: 1. Em dúvida: 1. Ocupam 0,9 de 100 MB.', '.scan-images [role="status"]');
    await t.run(`document.querySelector('.scan-images').scrollIntoView({ block: 'end' })`);
    await shoot(t, 'imagens');
    // O toque que sobra não apaga.
    await sleep(SETTLED);
    await t.quick(`botao('Apagar as imagens')`);
    await t.quick(`botao('Não apagar') ?? botao('Apagar as imagens')`);
    await t.until('a pergunta', `botao('Apagar todas') || botao('Apagar as imagens')`);
    same('ainda há', Object.keys(await images()).length, 2);
    if (!(await t.run(`!!botao('Apagar todas')`))) await t.tap('Apagar as imagens');
    await t.until('a pergunta', `botao('Apagar todas')`);
    await shoot(t, 'imagens-apagar');
    await t.tap('Apagar todas');
    await t.says('Nenhuma imagem guardada.', '.scan-images [role="status"]');
    same('nenhuma', await images(), {});
    await t.until('sem botão', `!botao('Apagar as imagens') && !botao('Apagar todas')`);
  },

  async 'as imagens cabem na tela, com o que faltou de espaço e a pergunta'(open) {
    for (const [name, width, height, letter] of [['360', 360, 740, 1], ['390', 390, 844, 1], ['letra-2', 360, 740, 2], ['desktop', 1280, 800, 1]]) {
      const t = await open({ width, height, letter });
      await t.until('as fontes', `document.fonts.status === 'loaded' && document.fonts.size`);
      await t.start();
      const view = await t.place(`document.querySelector('.scan-view')`);
      let reading = 0;
      for (const [answer, text] of [['Full', 'O espaço das imagens encheu.'], ['NoSpace', 'O celular está com pouco espaço']]) {
        await t.set('leitor-imagem', answer);
        reading += 1;
        await t.read({ leu: reading, decisao: doubt(`Carta ${reading}`, '10', '11') });
        await t.until(answer, `document.querySelector('.scan-advice').textContent.startsWith(${JSON.stringify(text)}) && document.querySelector('.scan-advice').textContent`);
        await shoot(t, `imagens-${name}-${answer}`);
        same(`${name}, ${answer}: a câmera`, await t.place(`document.querySelector('.scan-view')`), view);
        await t.read({ saiu: reading });
        await t.until('some', `!document.querySelector('.scan-advice').textContent`);
      }
      await t.set('leitor-imagem', '');
      await t.read({ leu: 3, decisao: doubt('Coruja do Lago', '12', '15') });
      await t.waits(3);
      await t.tap('Pausar');
      await sleep(SETTLED);
      await t.quick(`document.querySelector('.scan-strip')`);
      await t.says('Esta leva', 'h1');
      const fits = async (label) => {
        const wrong = await t.run(`(() => { const last = document.querySelector('.scan-images'); last.scrollIntoView({ block: 'end' });
          const wide = document.documentElement.scrollWidth > innerWidth || last.scrollWidth > last.clientWidth;
          const small = [...last.querySelectorAll('button')].filter((one) => { const box = one.getBoundingClientRect(); return box.height < 40 || box.left < 0 || box.right > innerWidth; });
          return [wide && 'largo demais', ...small.map((one) => one.textContent)].filter(Boolean).join('; '); })()`);
        if (wrong) throw new Error(`${name}, ${label}: ${wrong}`);
        await shoot(t, `imagens-${name}-${label}`);
      };
      await t.until('a contagem', `document.querySelector('.scan-images [role="status"]')?.textContent.startsWith('Corrigidas ou relidas: 0. Em dúvida: 1.')`);
      await fits('contagem');
      await t.tap('Apagar as imagens');
      await t.until('a pergunta', `botao('Apagar todas')`);
      await sleep(200);
      await fits('apagar');
    }
  },

  async 'opções de cartas diferentes dizem cada uma o seu nome'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, nome: 'Raposa do Vale' });
    const prints = [print('Raposa do Vale', '146'), print('Coruja do Lago', '12')];
    await t.read({ leu: 1, decisao: decision({ AskPrint: { prints, has_more: false } }) });
    await t.check();
    await t.until('os nomes nos atalhos', `['Raposa do Vale', 'Coruja do Lago'].every((name) => document.querySelector('.scan-check').textContent.includes(name))`);
    await t.run('history.back()');
    await t.ask('Carta sem nome lido');
    await t.title('Não sei que carta é. É uma destas?');
    same('os nomes', JSON.parse(await t.run(`JSON.stringify([...document.querySelectorAll('.scan-option')].map((one) => one.textContent.includes('Raposa do Vale') ? 'Raposa' : one.textContent.includes('Coruja do Lago') ? 'Coruja' : ''))`)), ['Raposa', 'Coruja']);
    await t.option(1);
    await t.resume();
    await t.title('Coruja do Lago');
    await t.will('a escolhida', t.kept, { '1 Coruja do Lago': 1 });
  },

  async 'corrigir para uma edição sem a comum pergunta o acabamento'(open) {
    const editions = [print('Raposa do Vale', '146'), print('Raposa do Vale', '149', { finishes: ['Foil', 'Etched'] })];
    const t = await open({ storage: { 'leitor-edicoes': JSON.stringify(editions) } });
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.more();
    await t.tap('+');
    await t.told('2 cópias');
    await t.tap('Outra edição');
    await t.until('as edições', `document.querySelectorAll('.scan-option').length === 2`);
    await sleep(SETTLED);
    await t.quick(`document.querySelectorAll('.scan-option')[1]`);
    await t.title('Raposa do Vale, ABC 149');
    same('nada mudou', (await t.card(1)).state.In.print.number, '146');
    await shoot(t, 'acabamento-na-correcao');
    await t.tap('Etched');
    await t.told('✓ Entrou. ABC 149 · 2009 · inglês · etched · 2 cópias');
    const { state, copies } = await t.card(1);
    same('a correção', [state.In.print.number, state.In.finish, copies], ['149', 'Etched', 2]);
  },

  async 'a mesma edição, escolhida em "Outra edição", ainda pergunta o acabamento'(open) {
    const editions = [print('Raposa do Vale', '146'), print('Raposa do Vale', '149')];
    const t = await open({ storage: { 'leitor-edicoes': JSON.stringify(editions) } });
    await t.start();
    await t.read({ leu: 1, decisao: { ...enter('Raposa do Vale', '146'), maybe_foil: true } });
    await t.ask('Raposa do Vale');
    await t.tap('Outra edição');
    await t.until('as edições', `document.querySelectorAll('.scan-option').length === 2`);
    await sleep(SETTLED);
    await t.quick(`document.querySelectorAll('.scan-option')[0]`);
    await t.says('Qual é a sua?', '.scan-question');
    same('nada entrou', await t.kept(), {});
    await t.tap('Foil', '.scan-question button');
    await t.resume();
    await t.says('✓ Entrou. ABC 146 · 2009 · inglês · foil');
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
    await t.until('a pendente', `texto('.scan-count').endsWith('1 pendente')`);
    await t.tap('Pausar');
    await t.until('a que falhou', `linha('Raposa do Vale').textContent.includes('Não foi gravada')`);
    await t.tap('Tentar');
    await t.until('a conta', `texto('.scan-count') === 'Leva · 6'`);
    await t.start();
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

  async 'a pergunta que não ficou guardada'(open) {
    const t = await open({ storage: { 'banco-falha': 'keep', 'banco-erro': 'NoSpace' } });
    await t.start();
    await t.read({ leu: 1, decisao: doubt('Raposa do Vale', '146', '149') });
    await t.foot('Leva · 01 pendente');
    await t.ask('Raposa do Vale');
    await t.says('Isto ainda não ficou guardado. Falta espaço', '.scan-question');
    same('nada no banco', await t.asks(), []);
    await t.run('history.back()');
    await sleep(200);
    await t.run('history.back()');
    await t.list();
    await t.tap('Tentar');
    await t.will('guardada', t.asks, [1]);
    await t.run('history.back()');
    await t.foot('Leva · 0');
    await t.ask('Raposa do Vale');
    same('sem o aviso', await t.run(`texto('.scan-question').includes('guardado')`), false);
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
    await t.title('Coruja do Lago');
    await t.until('a que entrou', `linha('Raposa do Vale').textContent.includes('✓ Entrou.')`);
    // O leitor conta do começo outra vez, e a leva não.
    await t.start();
    await t.read({ leu: 1, decisao: enter('Ponte Antiga', '201') });
    await t.until('a terceira', `JSON.parse(sessionStorage.getItem('leva-gravada')).cards.length === 3`);
    same('gravadas', await t.kept(), { '1 Raposa do Vale': 1, '3 Ponte Antiga': 1 });
    // O aplicativo fecha de vez: a leva vem do banco, com a pergunta.
    await t.send('Page.reload');
    await t.foot('Leva · 2');
    await t.waits(1);
    await t.ask('Coruja do Lago');
    await t.title('Coruja do Lago: de que edição?');
    await t.tap('Cancelar leitura', '.scan-question button');
    await t.says('Para conferir · 0', 'h1');
    await t.run('history.back()');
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

  async 'sem o catálogo: o tamanho, o toque, o andamento e a câmera'(open) {
    const t = await open({ letter: 2, storage: { indice: '{"passo":"parado"}' } });
    await t.title('Falta o catálogo de cartas');
    await t.says('Vendo se ele já está no aparelho', '.scan-cannot');
    same('nada para tocar', await t.run(`!!botao('Baixar')`), false);
    same('só procura o catálogo', await t.asked(), ['watch']);
    await index(t, { passo: { oferece: null } });
    await t.until('sem o tamanho ainda', `botao('Baixar') && !texto('.scan-cannot').includes('MB')`);
    await index(t, { passo: { oferece: 6400000 } });
    await t.says('São 6,4 MB.', '.scan-cannot');
    await shoot(t, 'catalogo-oferecido-letra-2');
    same('nada se baixa sem o toque', await t.asked(), ['watch']);
    await sleep(SETTLED);
    const button = `botao('Baixar')`;
    const { x, y, width, height } = await t.place(button);
    for (let i = 0; i < 3; i += 1) {
      await t.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x: x + width / 2, y: y + height / 2 }] });
      await t.up();
    }
    await t.says('Começando a baixar', '.scan-cannot');
    same('três toques, um pedido', await t.asked(), ['watch', 'download']);
    await index(t, { passo: { baixa: [2100000, 6400000] } });
    await t.says('Baixando: 2,1 de 6,4 MB', '.scan-cannot');
    same('a barra', await t.run(`(() => { const one = document.querySelector('progress'); return [one.value, one.max].join(' de '); })()`), '2100000 de 6400000');
    same('o que se fala', await t.run(`texto('.scan-page > .unseen')`), 'Baixando o catálogo.');
    await shoot(t, 'catalogo-baixando-letra-2');
    await index(t, { passo: { baixa: [6400000, 6400000] } });
    await t.says('Conferindo o que chegou', '.scan-cannot');
    same('a câmera ainda não', await t.asked(), ['watch', 'download']);
    await index(t, { passo: 'parado', pronto: '2026-12-20' });
    await t.title('Pronto para ler');
    same('o que se fala no fim', await t.run(`texto('.scan-page > .unseen')`), 'O catálogo está pronto.');
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.says('✓ Entrou.');
  },

  async 'o catálogo que não vem: cada motivo, e tentar de novo'(open) {
    const t = await open({ storage: { indice: '{"passo":{"oferece":6400000}}' } });
    await t.says('São 6,4 MB.', '.scan-cannot');
    await shoot(t, 'catalogo-oferecido');
    for (const [why, text] of [
      ['Offline', 'Confira a internet'], ['NotPublished', 'ainda não foi publicado'], ['Broken', 'chegou com defeito'],
      ['NoSpace', 'Não há espaço'], ['qualquer', 'Não consegui guardar'],
    ]) {
      await index(t, { passo: { falha: why } });
      await t.says(text, '.scan-cannot');
      await t.until('a falha falada', `texto('.scan-page > .unseen').includes(${JSON.stringify(text)})`);
      if (why === 'Offline') await shoot(t, 'catalogo-falha');
      await t.tap('Tentar de novo');
      await t.says('Começando a baixar', '.scan-cannot');
      same('o foco não se perde', await t.run(`document.activeElement !== document.body`), true);
    }
    same('um pedido por toque', (await t.asked()).filter((one) => one === 'download').length, 5);
    same('nenhuma câmera', (await t.asked()).includes('open'), false);
  },

  async 'com um catálogo em uso, o que se passa com o seguinte não interrompe'(open) {
    const t = await open({ storage: { indice: '{"passo":{"falha":"Offline"},"pronto":"2026-12-20"}' } });
    await t.title('Pronto para ler');
    same('nada a dizer', await t.run(`texto('.scan-page > .unseen')`), '');
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.says('✓ Entrou.');
    for (const passo of [{ baixa: [10, 6400000] }, { falha: 'Broken' }, 'parado']) {
      await index(t, { passo, pronto: '2026-12-20' });
      await sleep(100);
      same('segue lendo', await t.run(`!!botao('Pausar') && texto('.scan-told').startsWith('✓ Entrou.')`), true);
    }
    same('procura uma vez, e a câmera não reabre', (await t.asked()).filter((one) => ['watch', 'open', 'close'].includes(one)), ['watch', 'open']);
    // Só a câmera aberta manda procurar.
    await t.go('/menus');
    await t.gone('.scan-page');
    await index(t, { passo: { falha: 'Offline' }, pronto: '2026-12-20' });
    await t.go('/camera');
    await t.until('a câmera, parada', `botao('Iniciar')`);
    same('de novo ao voltar', (await t.asked()).filter((one) => one === 'watch').length, 2);
  },

  async 'com a data do celular antes da do catálogo, a tela diz por que pergunta mais'(open) {
    const LATE = 'Confira a data do celular';
    const t = await open({ storage: { indice: '{"passo":"parado","pronto":"2099-01-01"}' } });
    await t.title('Pronto para ler');
    await t.hint(LATE);
    await t.start();
    await t.read({ leu: 1, decisao: doubt('Raposa do Vale', '146', '149') });
    await t.ask('Raposa do Vale');
    await t.title('Raposa do Vale: qual destas?');
    await t.until('o porquê, com a pergunta', `texto('.scan-page').includes('${LATE}')`);
    await index(t, { passo: 'parado', pronto: '2020-01-01' });
    await t.until('a data certa, sem aviso', `!texto('.scan-page').includes('${LATE}')`);
  },

  async 'proxy numa carta só, em "Mais opções"'(open) {
    const t = await open({ storage: { 'banco-espera': '150' } });
    const proxies = async () => (await t.batch()).cards.map(({ card }) => card.state.In.proxy);
    const marked = () => t.run(`[...document.querySelectorAll('.scan-more .scan-on')].some((one) => one.textContent === 'Proxy')`);
    await t.start();
    await t.read({ leu: 1, decisao: enter('Coruja do Lago', '12') });
    await t.says('✓ Entrou.');
    await t.read({ leu: 2, decisao: enter('Raposa do Vale', '146') });
    await t.says('✓ Entrou.');
    await t.more();
    same('desmarcado', await marked(), false);
    const mark = `botao('Proxy', '.scan-more button')`;
    const before = await t.place(mark);
    await t.tap('Proxy', '.scan-more button');
    await t.again(mark);
    await t.told('✓ Entrou. ABC 146 · 2009 · inglês · comum · proxy');
    same('marcado', await marked(), true);
    same('o que se ouve', await t.run(`${mark}.getAttribute('aria-label')`), 'Proxy, é o que vale agora');
    same('o lugar', await t.place(mark), before);
    await t.will('só ela', proxies, [false, true]);
    // As cópias a mais também são.
    await t.tap('+');
    await t.told('comum · proxy · 2 cópias');
    await shoot(t, 'mais-opcoes');
    await t.tap('Original');
    await t.will('desmarcada', proxies, [false, false]);
    await t.tap('Desfazer');
    await t.will('de volta', proxies, [false, true]);
    same('o que o leitor deu', (await t.card(2)).auto.proxy, false);
    // Pela lista, só com o teclado. A tecla segurada não escolhe duas vezes.
    await t.resume();
    await t.list();
    await t.inLine('Coruja do Lago', 'Mais opções');
    await sleep(SETTLED);
    await t.run(`${mark}.focus()`);
    const key = { key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13, text: '\r' };
    await t.send('Input.dispatchKeyEvent', { type: 'keyDown', ...key });
    for (let at = 0; at < 5; at += 1) await t.send('Input.dispatchKeyEvent', { type: 'keyDown', autoRepeat: true, ...key });
    await t.send('Input.dispatchKeyEvent', { type: 'keyUp', ...key });
    await t.will('as duas', proxies, [true, true]);
    await sleep(100);
    same('o foco fica', await t.run(`document.activeElement === ${mark}`), true);
    same('as cópias', await t.kept(), { '1 Coruja do Lago': 1, '2 Raposa do Vale': 2 });
    // Cancelada, não há o que marcar. De volta, ela tem a marca que tinha.
    await t.tap('Cancelar leitura');
    await t.told('Cancelada.');
    same('sem o botão', await t.run(`!${mark}`), true);
    await t.tap('Pôr de volta');
    await t.told('comum · proxy');
  },

  async 'a cancelada volta como a linha estava na coleção'(open) {
    for (const letter of [1, 2]) {
      const t = await open({ letter, storage: { 'linha-proxy': 'sim', 'banco-espera': '100' } });
      await t.start();
      await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
      await t.says('✓ Entrou. ABC 146 · 2009 · inglês · comum');
      const row = `document.querySelector('.scan-acts')`;
      const before = (await t.place(row)).y;
      await t.tap('Cancelar leitura');
      await t.says('Cancelada. ABC 146 · 2009 · inglês · comum · proxy');
      same('os botões ficam no lugar', (await t.place(row)).y, before);
      await shoot(t, `cancelada-${letter}`);
      if (letter === 1) {
        await t.reload();
        await t.list();
        await t.until('ao reabrir', `linha('Raposa do Vale')?.textContent.includes('Cancelada. ABC 146 · 2009 · inglês · comum · proxy')`);
        // A resposta se perde, e o segundo pedido não soma.
        for (const [key, value] of [['erro', 'Interrupted'], ['entrou', 'keep'], ['falha', 'keep']]) await t.set(`banco-${key}`, value);
        await t.tap('Pôr de volta');
        await t.until('a dúvida', `linha('Raposa do Vale').textContent.includes('Não sei se foi gravada.')`);
        await t.tap('Tentar');
        await t.until('de volta', `linha('Raposa do Vale').textContent.includes('✓ Entrou. ABC 146 · 2009 · inglês · comum · proxy')`);
      } else {
        await t.tap('Desfazer');
        await t.says('✓ Entrou. ABC 146 · 2009 · inglês · comum · proxy');
      }
      same('uma, e proxy', [(await t.card(1)).copies, (await t.card(1)).state.In.proxy], [1, true]);
      await shoot(t, `de-volta-${letter}`);
    }
  },

  async 'a foil provada pela estrela entra sozinha, e a pessoa a corrige'(open) {
    const t = await open();
    const starred = (name, number, more = {}) => ({ ...enter(name, number), is_foil: true, maybe_foil: true, ...more });
    const finish = async (no) => (await t.card(no)).state.In?.finish;
    await t.start();
    // A leva de quem nunca escolheu: só a dúvida pergunta.
    await t.read({ leu: 1, decisao: starred('Raposa do Vale', '146') });
    await t.says('✓ Entrou. ABC 146 · 2009 · inglês · foil');
    await shoot(t, 'foil-automatica');
    await t.read({ leu: 2, decisao: enter('Coruja do Lago', '12') });
    await t.says('✓ Entrou. ABC 12 · 2009 · inglês · comum');
    const etched = print('Lobo da Neblina', '88', { finishes: ['Nonfoil', 'Etched'] });
    await t.read({ leu: 3, decisao: { ...decision({ Enter: etched }), is_foil: true, maybe_foil: true } });
    await t.says('✓ Entrou. ABC 88 · 2009 · inglês · etched');
    await t.read({ leu: 4, decisao: starred('Ponte Antiga', '201', { is_foil: false }) });
    await t.says('Ficou para conferir:');
    await t.waits(1);
    // Um toque a corrige, e a resposta que chega depois não a muda.
    await t.read({ leu: 5, decisao: starred('Garça do Brejo', '7') });
    await t.says('✓ Entrou. ABC 7 · 2009 · inglês · foil');
    await t.more();
    await t.tap('Comum');
    await t.will('comum', () => finish(5), 'Nonfoil');
    await t.resume();
    await t.read({ leu: 5, decisao: starred('Garça do Brejo', '7') });
    await sleep(300);
    same('a pessoa manda', await finish(5), 'Nonfoil');
    await t.list();
    await t.says('Raposa do Vale', '.scan-list');
    await shoot(t, 'foil-automatica-lista');
    await t.reload();
    same('reaberta', [await finish(1), await finish(3), await finish(5)], ['Foil', 'Etched', 'Nonfoil']);
    // Um sinal de proxy a desmente: sai da coleção e pergunta.
    await t.start();
    await t.read({ leu: 1, decisao: starred('Lontra Calma', '30') });
    await t.says('✓ Entrou. ABC 30 · 2009 · inglês · foil');
    await t.read({ leu: 1, proxy: sign('30', 'Doubt', 'Printed') });
    await t.waits(2);
    await t.will('nenhuma cópia', async () => (await t.card(6)).copies, 0);
    await t.answer('Lontra Calma', 'Comum');
    await t.will('comum', () => finish(6), 'Nonfoil');
    await shoot(t, 'foil-desmentida');
  },

  async 'a proxy que o leitor reconhece entra marcada, com o motivo'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, decisao: { ...enter('Raposa do Vale', '146'), proxies: [sign('146')] } });
    await t.says('✓ Entrou. ABC 146 · 2009 · inglês · comum · proxy');
    await t.says('Proxy: rodapé moderno em carta antiga.', '.scan-card ~ .scan-why');
    await t.until('a frase falada', `texto('.scan-page > .unseen') === 'Raposa do Vale, ABC 146, inglês, entrou. Proxy: rodapé moderno em carta antiga.'`);
    await shoot(t, 'proxy-certa');
    await t.more();
    await t.tap('Original');
    await t.resume();
    await t.until('sem a marca', `!texto('.scan-told').includes('proxy') && texto('.scan-told').startsWith('✓')`);
    same('nem o motivo', await t.run(`texto('.scan-why')`), '');
    same('uma cópia só', await t.kept(), { '1 Raposa do Vale': 1 });
    // Outro sinal, depois: a pessoa já disse.
    await t.read({ leu: 1, proxy: sign('146', 'Certain', 'Printed') });
    await sleep(300);
    same('a pessoa manda', (await t.card(1)).state.In.proxy, false);
    same('sem motivo', await t.run(`texto('.scan-why')`), '');
  },

  async 'o sinal de proxy que chega depois não move nada'(open) {
    for (const [name, width, height, letter] of [['360', 360, 740, 1], ['letra-2', 360, 740, 2], ['deitada', 740, 360, 1]]) {
      const t = await open({ width, height, letter });
      await t.start();
      await t.until('as fontes', `document.fonts.status === 'loaded' && document.fonts.size`);
      await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
      await t.says('✓ Entrou.');
      const places = () => t.run(`JSON.stringify([...document.querySelectorAll('.scan-view, .scan-acts button, .scan-foot button')].map((one) => { const { x, y, width, height } = one.getBoundingClientRect(); return [x, y, width, height]; }))`);
      const before = await places();
      await t.read({ leu: 1, proxy: sign('146', 'Doubt', 'Printed') });
      await t.says('Pode ser proxy: escrito na carta.', '.scan-why');
      same(`${name}, a sugestão não marca`, (await t.card(1)).state.In.proxy, false);
      same(`${name}, nada andou com a sugestão`, await places(), before);
      // De outra edição, não vale.
      await t.read({ leu: 1, proxy: sign('149', 'Certain', 'Printed') });
      await sleep(200);
      same(`${name}, a de outra edição`, (await t.card(1)).state.In.proxy, false);
      await t.read({ leu: 1, proxy: sign('146', 'Certain', 'Printed') });
      await t.says('Proxy: escrito na carta.', '.scan-why');
      await t.will(`${name}, marcada no banco`, async () => (await t.card(1)).state.In?.proxy, true);
      await t.says('✓ Entrou.');
      same(`${name}, uma cópia`, await t.kept(), { '1 Raposa do Vale': 1 });
      same(`${name}, nada andou`, await places(), before);
      await shoot(t, `proxy-depois-${name}`);
      // Na linha, depois de passar.
      await t.read({ saiu: 1 }, { leu: 2, decisao: enter('Coruja do Lago', '12') });
      await t.tap('Pausar');
      await t.until('o motivo na linha', `linha('Raposa do Vale')?.textContent.includes('Proxy: escrito na carta.')`);
    }
  },

  async 'proxy ou original: a câmera e os botões ficam no lugar'(open) {
    const lens = `document.querySelector('.scan-view')`;
    const pause = `document.querySelector('.scan-foot button:last-child')`;
    for (const [name, width, height, letter] of [['360', 360, 740, 1], ['390', 390, 844, 1], ['letra-2', 360, 740, 2], ['deitada', 740, 360, 1]]) {
      const t = await open({ width, height, letter });
      await t.start();
      await t.until('as fontes', `document.fonts.status === 'loaded' && document.fonts.size`);
      const before = [await t.place(lens), await t.place(pause)];
      await t.read({ leu: 1, decisao: decision({ AskProxy: print('Raposa do Vale', '146') }, { proxies: [sign('146', 'Doubt')] }) });
      await t.says('Ficou para conferir: proxy ou original?');
      await t.waits(1);
      same(`${name}, a câmera e o pé`, [await t.place(lens), await t.place(pause)], before);
      same(`${name}, nada entrou`, await t.kept(), {});
      await t.ask('Raposa do Vale');
      await t.title('Raposa do Vale: proxy ou original?');
      await t.says('Pode ser proxy: rodapé moderno em carta antiga.', '.scan-why');
      await t.run(`document.body.offsetHeight`);
      await sleep(100);
      await t.until('as fontes da pergunta', `document.fonts.status === 'loaded'`);
      await shoot(t, `proxy-pergunta-${name}`);
      const buttons = () => t.run(`JSON.stringify([...document.querySelectorAll('.scan-question button')].map((one) => { const { x, y, width } = one.getBoundingClientRect(); return [x, y, width]; }))`);
      const still = await buttons();
      // A certeza que chega com a pergunta aberta só muda o motivo.
      await t.read({ leu: 1, proxy: sign('146', 'Certain', 'Printed') });
      await t.says('Proxy: escrito na carta.', '.scan-why');
      await t.title('Raposa do Vale: proxy ou original?');
      same(`${name}, os botões da pergunta`, await buttons(), still);
      await t.tap(name === '390' ? 'Proxy' : 'Original', '.scan-question button');
      await t.resume();
      await t.says(name === '390' ? '✓ Entrou. ABC 146 · 2009 · inglês · comum · proxy' : '✓ Entrou. ABC 146 · 2009 · inglês · comum');
      same(`${name}, a marca`, (await t.card(1)).state.In.proxy, name === '390');
    }
  },

  async 'a pergunta de proxy vem depois da edição e do acabamento, também ao reabrir'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, decisao: { ...doubt('Raposa do Vale', '146', '149'), maybe_foil: true, proxies: [sign('146', 'Doubt'), sign('149')] } });
    await t.ask('Raposa do Vale');
    await t.title('Raposa do Vale: qual destas?');
    const notes = () => t.run(`[...document.querySelectorAll('.scan-option')].map((one) => one.querySelector('.scan-sign')?.textContent ?? '').join('|')`);
    same('cada opção diz o seu motivo', await notes(), 'Pode ser proxy: rodapé moderno em carta antiga.|Proxy: rodapé moderno em carta antiga.');
    await shoot(t, 'proxy-uma-das-edicoes');
    await t.option(0);
    await t.says('Qual é a sua?', '.scan-question');
    await t.tap('Foil', '.scan-question button');
    await t.title('Raposa do Vale: proxy ou original?');
    await t.will('a pergunta guardada', async () => (await t.card(1)).state.Ask?.asked, 'Proxy');
    await t.reload();
    await t.ask('Raposa do Vale');
    await t.title('Raposa do Vale: proxy ou original?');
    await t.says('ABC 146 · 2009 · inglês · foil', '.scan-question');
    // Três toques seguidos respondem uma vez.
    await sleep(SETTLED);
    const { x, y, width, height } = await t.place(`botao('Proxy', '.scan-question button')`);
    for (let i = 0; i < 3; i += 1) {
      await t.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x: x + width / 2, y: y + height / 2 }] });
      await t.up();
    }
    await t.says('Para conferir · 0', 'h1');
    await t.resume();
    await t.says('✓ Entrou. ABC 146 · 2009 · inglês · foil · proxy');
    same('uma cópia', await t.kept(), { '1 Raposa do Vale': 1 });
    await t.agree();
  },

  async 'o motivo que chega com as edições à vista não move nada'(open) {
    for (const [name, width, height, letter] of [['360', 360, 740, 1], ['letra-2', 360, 740, 2]]) {
      const t = await open({ width, height, letter });
      await t.start();
      await t.read({ leu: 1, decisao: doubt('Raposa do Vale', '146', '149') });
      await t.ask('Raposa do Vale');
      await t.title('Raposa do Vale: qual destas?');
      await t.until('as fontes', `document.fonts.status === 'loaded' && document.fonts.size`);
      await sleep(SETTLED);
      const places = () => t.run(`JSON.stringify([...document.querySelectorAll('.scan-question button')].map((one) => { const { x, y, width, height } = one.getBoundingClientRect(); return [x, y, width, height]; }))`);
      const before = await places();
      // O toque que já vinha era para a opção sem o aviso.
      await t.run(`setTimeout(() => { globalThis.hadSign = !!document.querySelector('.scan-sign'); document.querySelectorAll('.scan-option')[1].click(); }, 50);
        leitor(${JSON.stringify({ leu: 1, proxy: sign('149', 'Certain', 'Printed') })})`);
      await t.until('o motivo na opção', `document.querySelectorAll('.scan-option')[1].querySelector('.scan-sign')?.textContent === 'Proxy: escrito na carta.'`);
      same(`${name}, só nela`, await t.run(`document.querySelectorAll('.scan-sign').length`), 1);
      same(`${name}, nada andou`, await places(), before);
      await shoot(t, `proxy-na-opcao-${name}`);
      await sleep(SETTLED);
      same(`${name}, o aviso já estava lá`, await t.run('globalThis.hadSign'), true);
      same(`${name}, ainda pergunta`, await t.asks(), [1]);
      await t.quick(`document.querySelectorAll('.scan-option')[1]`);
      await t.resume();
      await t.says('✓ Entrou. ABC 149 · 2009 · inglês · comum · proxy');
      await t.says('Proxy: escrito na carta.', '.scan-why');
    }
  },

  async 'proxy na pergunta, antes de responder'(open) {
    const editions = ['146', '149', '152'].map((number) => print('Lobo da Neblina', number));
    const t = await open({ storage: { 'leitor-edicoes': JSON.stringify(editions) } });
    const mark = `botao('Proxy', '.scan-question button')`;
    const pressed = () => t.run(`${mark}.getAttribute('aria-pressed')`);
    const places = () => t.run(`JSON.stringify([...document.querySelectorAll('.scan-question button, .scan-question h2')].map((one) => { const { x, y, width } = one.getBoundingClientRect(); return [x, y, width]; }))`);
    const fonts = async () => {
      await t.run(`document.body.offsetHeight`);
      await sleep(100);
      await t.until('as fontes', `document.fonts.status === 'loaded'`);
    };
    await t.start();
    await t.read({ leu: 1, decisao: doubt('Raposa do Vale', '146', '149') });
    await t.ask('Raposa do Vale');
    await fonts();
    await sleep(SETTLED);
    // Pode estar mais abaixo na pergunta: rola-se até ela antes de medir.
    const reveal = () => t.run(`${mark}.scrollIntoView({ block: 'nearest' })`);
    await reveal();
    const before = await places();
    await t.quick(mark);
    await t.again(mark);
    same('marcada', await pressed(), 'true');
    same('nada andou', await places(), before);
    await shoot(t, 'proxy-edicao');
    await t.will('guardada com a pergunta', async () => (await t.batch()).cards[0].card.defaults?.proxy, true);
    same('nada entrou', await t.kept(), {});
    // A página fecha, e a marca volta com a pergunta. A da leva não mudou.
    await t.reload();
    await t.ask('Raposa do Vale');
    same('de volta', await pressed(), 'true');
    same('a leva', (await t.batch()).defaults.proxy, false);
    await t.option(1);
    await t.resume();
    await t.says('✓ Entrou. ABC 149 · 2009 · inglês · comum · proxy');
    // No acabamento, "Comum" e "Foil" ficam onde estão.
    await t.read({ leu: 1, decisao: { ...enter('Coruja do Lago', '12'), maybe_foil: true } });
    await t.ask('Coruja do Lago');
    await fonts();
    same('a seguinte não é', await pressed(), 'false');
    await reveal();
    const finish = await places();
    await t.tap('Proxy', '.scan-question button');
    same('nada andou', await places(), finish);
    await shoot(t, 'proxy-acabamento');
    await t.tap('Foil', '.scan-question button');
    await t.resume();
    await t.says('✓ Entrou. ABC 12 · 2009 · inglês · foil · proxy');
    // A marca segue até "Outra edição".
    await t.read({ leu: 2, decisao: doubt('Lobo da Neblina', '146', '149') });
    await t.ask('Lobo da Neblina');
    await t.tap('Proxy', '.scan-question button');
    await t.tap('Outra edição');
    await t.until('as edições', `document.querySelectorAll('.scan-option').length === 3`);
    await t.option(2);
    await t.resume();
    await t.says('✓ Entrou. ABC 152 · 2009 · inglês · comum · proxy');
  },

  async 'a marca que não se grava, a leva de proxies e a linha mexida'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.says('✓ Entrou.');
    await t.set('banco-falha', 'keep');
    await t.set('banco-erro', 'NoSpace');
    await t.more();
    await t.tap('Proxy', '.scan-more button');
    await t.told('A correção não foi gravada.');
    await t.resume();
    await t.says('A correção não foi gravada.');
    await t.tap('Tentar');
    await t.says('✓ Entrou. ABC 146 · 2009 · inglês · comum · proxy');
    // Mexida na coleção: pergunta, e deixar como está devolve a marca de antes.
    await t.set('banco-linha', 'mexida');
    await t.more();
    await t.tap('Original');
    await t.tap('Conferir');
    await t.title('Raposa do Vale: mexida na coleção');
    await t.tap('Deixar como está');
    await t.told('· proxy');
    await t.tap('Original');
    await t.tap('Conferir');
    await t.tap('Corrigir assim mesmo');
    await t.until('desmarcada', `texto('.scan-more [role=status]').endsWith('comum')`);
    await t.resume();
    await t.says('✓ Entrou. ABC 146 · 2009 · inglês · comum');
    same('desmarcada', (await t.card(1)).state.In.proxy, false);
    await t.set('banco-linha', '');
    // Na leva de proxies, desmarcar uma não muda a seguinte.
    await t.tap('Pausar');
    await sleep(SETTLED);
    await t.quick(`document.querySelector('.scan-strip')`);
    await t.until('os locais', `document.querySelectorAll('.scan-terms select').length === 4`);
    await t.run(`[...document.querySelectorAll('.scan-terms label')].find((one) => one.textContent.includes('São proxies')).querySelector('input').click()`);
    await t.tap('Gravar');
    await t.until('a faixa', `texto('.scan-strip').endsWith('proxies')`);
    await t.start();
    await t.read({ leu: 2, decisao: enter('Coruja do Lago', '12') });
    await t.says('· proxy');
    await t.more();
    await t.tap('Original');
    await t.will('desmarcada', async () => (await t.card(2)).state.In.proxy, false);
    await t.resume();
    await t.read({ leu: 3, decisao: enter('Lobo da Neblina', '88') });
    await t.says('✓ Entrou. ABC 88 · 2009 · inglês · comum · proxy');
    // Lida de novo, a proxy ainda pergunta se é a mesma.
    await t.read({ saiu: 3 }, { leu: 4, decisao: enter('Lobo da Neblina', '88') });
    await t.says('Ficou para conferir: outra cópia ou a mesma?');
  },

  async 'depois de "Ler de novo", a câmera que não vê nada pede a carta'(open) {
    const t = await open();
    await t.start();
    const again = async (leu, name, number) => {
      await t.read({ leu, decisao: enter(name, number) });
      await t.says('✓ Entrou.');
      await t.tap('Ler de novo');
      await t.says('Lendo de novo…');
    };
    const ASKS = 'Mostre a carta de novo.';
    const isAsking = () => t.run(`texto('.scan-told').includes('${ASKS}')`);
    // A leitura vem antes do tempo: a tela não pede nada, nem depois.
    await again(1, 'Coruja do Lago', '12');
    await t.read({ leu: 2, decisao: enter('Coruja do Lago', '12') });
    await t.says('✓ Entrou.');
    await sleep(4500);
    same('nada a pedir', await isAsking(), false);
    // Nunca vem: nada entra nem sai por causa do tempo.
    await t.tap('Ler de novo');
    await t.says('Lendo de novo…');
    await sleep(3000);
    same('ainda é cedo', await isAsking(), false);
    await t.says(ASKS);
    await shoot(t, 'mostre-de-novo');
    await t.will('o que ficou', t.kept, { '1 Coruja do Lago': 0, '2 Coruja do Lago': 0 });
    // Vem depois do tempo: vale como sempre.
    await t.read({ leu: 3, decisao: enter('Coruja do Lago', '12') });
    await t.says('✓ Entrou.');
    await t.will('a que voltou', t.kept, { '1 Coruja do Lago': 0, '2 Coruja do Lago': 0, '3 Coruja do Lago': 1 });
    // Parada, o tempo não corre. Ao voltar, conta do começo.
    await t.tap('Ler de novo');
    await t.says('Lendo de novo…');
    await t.tap('Pausar');
    await sleep(4500);
    same('parada', await t.run(`texto('.scan-told').includes('a carta de novo')`), false);
    await t.tap('Iniciar');
    await sleep(3000);
    same('conta do começo', await isAsking(), false);
    await t.says(ASKS);
    // O "Desfazer" antes do tempo também para o relógio.
    await again(4, 'Raposa do Vale', '146');
    await t.tap('Desfazer');
    await sleep(4500);
    same('desfeita', await isAsking(), false);
    // E a tela que fecha não deixa nada: o relógio dela não fala na seguinte.
    await t.tap('Ler de novo');
    await t.says('Lendo de novo…');
    await t.go('/menus');
    await t.gone('.scan-page');
    await sleep(4500);
  },
  async '"Ler de novo" tira só ela, e a leitura seguinte não pergunta se é a mesma'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, decisao: enter('Coruja do Lago', '12') }, { leu: 2, decisao: enter('Raposa do Vale', '146') });
    await t.says('✓ Entrou.');
    await t.tap('Ler de novo');
    await t.says('Lendo de novo…');
    await t.will('o pedido', async () => (await t.asked()).at(-1), 'reread:2');
    await t.will('só ela saiu', t.kept, { '1 Coruja do Lago': 1, '2 Raposa do Vale': 0 });
    await t.until('copiar', `botao('Copiar o que li')`);
    same('um pedido só', await t.run(`!!botao('Ler de novo')`), false);
    await shoot(t, 'ler-de-novo');
    await t.read({ leu: 3, decisao: enter('Raposa do Vale', '149') });
    await t.says('✓ Entrou. ABC 149');
    await t.waits(0);
    // A leitura nova já entrou: voltar a de antes poria a mesma carta duas vezes.
    same('sem desfazer', await t.run(`document.querySelector('.scan-undo').classList.contains('away')`), true);
    // A que ficou para conferir também.
    await t.read({ leu: 4, decisao: doubt('Lobo da Neblina', '88', '89') });
    await t.waits(1);
    await t.tap('Ler de novo');
    await t.waits(0);
    // Fora da câmera: a tela pede a carta. E se o leitor falha, há como tentar.
    await t.set('leitor-saiu', 'sim');
    await t.read({ leu: 5, decisao: enter('Ponte Antiga', '201') });
    await t.says('✓ Entrou.');
    await t.tap('Ler de novo');
    await t.says('Mostre a carta de novo.');
    await t.read({ leu: 6, decisao: enter('Espada', '7') });
    await t.says('✓ Entrou.');
    for (const [key, value] of [['falha', 'reread'], ['erro', 'Interrupted']]) await t.set(`banco-${key}`, value);
    await t.tap('Ler de novo');
    await t.says('Não consegui ler de novo.');
    await t.tap('Ler de novo');
    await t.says('Mostre a carta de novo.');
    await t.will('o que ficou', t.kept, { '1 Coruja do Lago': 1, '2 Raposa do Vale': 0, '3 Raposa do Vale': 1, '5 Ponte Antiga': 0, '6 Espada': 0 });
  },

  async 'a mesma resposta para o grupo, e um "Desfazer" volta todas'(open) {
    const t = await open();
    const two = (name, number) => ({ ...enter(name, number), maybe_foil: true });
    await t.start();
    await t.read({ leu: 1, decisao: two('Raposa do Vale', '146') }, { leu: 2, decisao: two('Coruja do Lago', '12') }, { leu: 3, decisao: two('Lobo da Neblina', '88') });
    await t.waits(3);
    await t.check();
    await t.tap('Todas foil (3)');
    await t.says('3 cartas respondidas. Desfazer volta todas.', '.scan-list .scan-place');
    await t.says('Para conferir · 0', 'h1');
    await t.will('as três', async () => [1, 2, 3].map((no) => no) && (await t.batch()).cards.map(({ card }) => card.state.In?.finish), ['Foil', 'Foil', 'Foil']);
    await shoot(t, 'grupo-respondido');
    await t.tap('Desfazer');
    await t.says('Para conferir · 3', 'h1');
    await t.will('todas esperam', t.asks, [1, 2, 3]);
    same('nada entrou', await t.kept(), {});
    // Recarregar não perde nenhuma.
    await t.reload();
    await t.waits(3);
  },

  async 'o "Desfazer" encostado não desfaz o gesto que veio depois'(open) {
    const t = await open();
    const undo = `botao('Desfazer')`;
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.says('✓ Entrou.');
    await t.tap('Cancelar leitura');
    await t.says('Cancelada.');
    await t.read({ saiu: 1 }, { leu: 2, decisao: enter('Coruja do Lago', '12') });
    await t.says('✓ Entrou.');
    await sleep(SETTLED);
    // O dedo encosta para desfazer a primeira, e a tecla cancela a segunda antes de ele soltar.
    await t.down(undo);
    await t.run(`botao('Cancelar leitura', '.scan-acts button').focus()`);
    const space = { key: ' ', code: 'Space', windowsVirtualKeyCode: 32 };
    await t.send('Input.dispatchKeyEvent', { type: 'keyDown', text: ' ', ...space });
    await t.send('Input.dispatchKeyEvent', { type: 'keyUp', ...space });
    await t.says('Cancelada.');
    await t.up();
    await sleep(300);
    same('nada voltou', await t.kept(), { '1 Raposa do Vale': 0, '2 Coruja do Lago': 0 });
    // Encostado de novo, vale para o de agora.
    await t.tap('Desfazer');
    await t.will('volta a segunda', t.kept, { '1 Raposa do Vale': 0, '2 Coruja do Lago': 1 });
  },

  async 'desfazer "Todas são outras cópias" volta o grupo inteiro'(open) {
    const t = await open();
    await t.start();
    for (const [leu, name, number] of [[1, 'Raposa do Vale', '146'], [2, 'Raposa do Vale', '146'], [3, 'Raposa do Vale', '146'], [4, 'Coruja do Lago', '12'], [5, 'Coruja do Lago', '12']]) {
      await t.read({ leu, decisao: enter(name, number) }, { saiu: leu });
    }
    await t.waits(2);
    const copies = async () => (await t.batch()).cards.reduce((sum, { card }) => sum + card.copies, 0);
    await t.will('uma de cada', copies, 2);
    await t.check();
    await t.tap('Todas são outras cópias (2)');
    await t.will('as cinco', copies, 5);
    await t.tap('Desfazer');
    await t.says('Para conferir · 2', 'h1');
    await t.will('como antes', copies, 2);
  },

  async 'na lista, o toque duplo em "Cancelar leitura" não leva a de baixo'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') }, { leu: 2, decisao: enter('Coruja do Lago', '12') });
    await t.says('✓ Entrou. ABC 12');
    await t.list();
    await sleep(SETTLED);
    const { x, y, width, height } = await t.place(`botao('Cancelar leitura', '.scan-list button')`);
    const at = { x: x + width / 2, y: y + height / 2, button: 'left', clickCount: 1 };
    const tap = async () => {
      for (const type of ['mousePressed', 'mouseReleased']) await t.send('Input.dispatchMouseEvent', { type, ...at });
    };
    await tap();
    await tap();
    await sleep(SETTLED);
    same('só a primeira saiu', await t.kept(), { '1 Raposa do Vale': 1, '2 Coruja do Lago': 0 });
  },

  async '"Terminar sem elas" termina também com a que era a mesma de uma delas'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, decisao: doubt('Raposa do Vale', '146', '149') }, { leu: 2, decisao: enter('Raposa do Vale', '146') });
    await t.waits(2);
    await t.check();
    await t.answer('Raposa do Vale', 'A mesma');
    await t.says('Para conferir · 1', 'h1');
    await t.run('history.back()');
    await t.list();
    await t.tap('Terminar sem elas');
    await t.title('Pronto para ler');
    await t.foot('Leva · 0');
  },

  async 'com o idioma em aberto a tela pergunta, e "Todas em" só responde às que o têm'(open) {
    const defaults = { location: null, condition: 'NearMint', finish: 'Nonfoil', lang: null, proxy: false, no_promos: false, set: null };
    const t = await open({ storage: { 'leva-gravada': JSON.stringify({ batch: { id: 'uma', opened_at: 0, closed_at: null, defaults, is_place_lost: false }, cards: [] }) } });
    const some = (name, number, langs, more = {}) => decision({ Enter: print(name, number, { langs }) }, more);
    await t.until('a leva', `botao('Iniciar')`);
    await t.start();
    await t.read({ leu: 1, decisao: some('Raposa do Vale', '146', ['pt']) }, { leu: 2, decisao: some('Coruja do Lago', '12', ['pt']) }, { leu: 3, decisao: some('Lobo da Neblina', '88', ['es'], { maybe_langs: ['en', 'es'] }) });
    // A que se leu na carta não pergunta.
    await t.read({ leu: 4, decisao: decision({ Enter: print('Ponte Antiga', '201', { langs: ['pt'] }) }, { lang: LANG }) });
    await t.says('✓ Entrou. ABC 201 · 2009 · português · comum');
    await t.waits(3);
    await t.check();
    await shoot(t, 'idioma-em-aberto');
    await t.tap('Todas em português (2)');
    await t.says('2 cartas respondidas.', '.scan-list .scan-place');
    await t.will('uma ainda espera', t.asks, [3]);
    same('em português', [(await t.card(1)).state.In.lang, (await t.card(2)).state.In.lang], ['pt', 'pt']);
    await t.answer('Lobo da Neblina', 'Espanhol');
    await t.will('em espanhol', async () => (await t.card(3)).state.In?.lang, 'es');
    // Corrige-se num toque, na mesma edição.
    await t.resume();
    await t.more();
    await t.tap('Inglês');
    await t.told('✓ Entrou. ABC 201 · 2009 · inglês · comum');
    await t.will('em inglês', async () => (await t.card(4)).state.In?.lang, 'en');
  },

  async 'a carta que diz outro idioma não entra calada'(open) {
    const t = await open();
    await t.start();
    // O nome em português, e a edição só em inglês: o leitor não diz nenhum dos dois.
    await t.read({ leu: 1, decisao: decision({ Enter: print('Raposa do Vale', '146') }, { maybe_langs: [] }) });
    await t.says('Ficou para conferir: falta a edição.');
    await t.check();
    await t.until('o aviso', `conferir('Raposa do Vale').textContent.includes('O que li nela é de outro idioma. Se escolher, ela entra como inglês.')`);
    await shoot(t, 'outro-idioma');
    await t.answer('Raposa do Vale', 'ABC 146 · 2009');
    await t.will('em inglês', async () => (await t.card(1)).state.In?.lang, 'en');
  },

  async 'a imagem da carta fica ao lado do nome, e nada anda quando ela vem'(open) {
    const t = await open();
    await t.start();
    const image = () => t.run(`document.querySelector('.scan-card .scan-thumb img')?.src ?? ''`);
    const title = () => t.place(`document.querySelector('.scan-card h2')`);
    const button = () => t.place(`document.querySelector('.scan-main')`);
    await t.read({ leu: 1, nome: 'Raposa do Vale' });
    await t.until('o nome', `document.querySelector('.scan-card h2').textContent === 'Raposa do Vale'`);
    const before = [await title(), await button()];
    await t.will('ainda sem imagem', image, '');
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.until('a imagem', `document.querySelector('.scan-card .scan-thumb img')?.src.startsWith('https://cards.scryfall.io/')`);
    await t.will('nada andou', async () => [await title(), await button()], before);
    await shoot(t, 'imagem-na-camera');
    // Entre duas edições, a imagem de uma delas passaria por palpite.
    await t.read({ leu: 2, decisao: doubt('Coruja do Lago', '12', '15') });
    await t.until('a outra', `document.querySelector('.scan-card h2').textContent === 'Coruja do Lago'`);
    await t.will('entre duas, nenhuma', image, '');
  },

  async 'a mais provável se destaca com texto, e só quando o leitor diz'(open) {
    const marked = (where) => `JSON.stringify([...document.querySelectorAll('${where} .scan-option')].map((one) => [one.classList.contains('likely'), one.textContent.includes('Mais provável')]))`;
    const marks = (count, is) => JSON.stringify(Array.from({ length: count }, (_, at) => [is && at === 0, is && at === 0]));
    const numbers = ['146', '149', '152', '153', '154', '155', '156', '157'];
    const editions = [...numbers, '301'].map((number) => print('Raposa do Vale', number));
    const many = (is_first_likely) => ({ ...decision({ AskPrint: { prints: editions.slice(0, 8), has_more: true } }), is_first_likely });
    for (const [width, height] of [[360, 740], [740, 340], [1280, 800]]) {
      for (const letter of [1, 2]) {
        const name = `${width}x${height}-letra${letter}`;
        const t = await open({ width, height, letter, storage: { 'leitor-edicoes': JSON.stringify(editions) } });
        const shown = async (is) => {
          await t.check();
          await t.until(`${name}, em "Conferir"`, `${marked('.scan-check')} === '${marks(3, is)}'`);
          await t.says('Mais de 8 edições possíveis', '.scan-check');
        };
        await t.start();
        await t.read({ leu: 1, decisao: many(true) });
        await shown(true);
        await shoot(t, `provavel-${name}-conferir`);
        await t.ask('Raposa do Vale');
        await t.until(`${name}, na pergunta`, `${marked('.scan-question')} === '${marks(8, true)}'`);
        await t.says('Há outras: depois destas, em "Outra edição".', '.scan-question');
        same(`${name}, nada vem marcado`, await t.run(`document.querySelectorAll('.scan-option[aria-pressed="true"], .scan-option[aria-checked="true"]').length`), 0);
        same(`${name}, nada rola de lado`, await t.run('document.scrollingElement.scrollWidth <= innerWidth'), true);
        await shoot(t, `provavel-${name}`);
        same(`${name}, nada entrou`, await t.kept(), {});
        // Em todas as edições a ordem é outra: nenhuma se destaca.
        await t.tap('Outra edição');
        await t.until(`${name}, todas`, `${marked('.scan-question')} === '${marks(9, false)}'`);
        if (width !== 360) continue;
        // Volta do banco com o destaque. O leitor recomeça a contar, e a resposta seguinte o tira.
        await t.reload();
        await shown(true);
        await t.resume();
        await t.read({ leu: 1, decisao: { ...doubt('Coruja do Lago', '12', '15'), is_first_likely: true } });
        await t.will('o palpite', async () => (await t.card(2))?.is_likely, true);
        await t.read({ leu: 1, decisao: doubt('Coruja do Lago', '12', '15') });
        await t.will('sem palpite', async () => (await t.card(2)).is_likely, false);
        await t.ask('Coruja do Lago');
        same(`${name}, sem palpite`, await t.run(marked('.scan-question')), marks(2, false));
        await shoot(t, `provavel-${name}-empate`);
        // De uma só, o texto também diz.
        await t.tap('Voltar', '.scan-question button');
        await t.resume();
        await t.read({ leu: 2, decisao: { ...doubt('Lobo da Neblina', '88'), is_first_likely: true } });
        await t.check();
        await t.until(`${name}, uma só`, `botao('Mais provável: ABC 88 · 2009')`);
        await t.run(`botao('Mais provável: ABC 88 · 2009').scrollIntoView({ block: 'center' })`);
        await shoot(t, `provavel-${name}-uma`);
      }
    }
  },

  async 'a decisão que melhora depois da pergunta entra uma vez'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, nome: 'Raposa do Vale' }, { leu: 1, decisao: decision('NoAnswer') });
    await t.waits(1);
    await t.read({ leu: 1, decisao: doubt('Raposa do Vale', '146', '149', '152') });
    await t.will('três', async () => (await t.card(1))?.state.Ask?.prints.length, 3);
    await t.read({ leu: 1, decisao: doubt('Raposa do Vale', '146', '149') });
    await t.will('duas', async () => (await t.card(1))?.state.Ask?.prints.length, 2);
    await t.waits(1);
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '149') });
    await t.says('✓ Entrou. ABC 149');
    await t.waits(0);
    await t.will('uma', t.kept, { '1 Raposa do Vale': 1 });
    // Cancelada, a melhora já não a põe na leva.
    await t.read({ leu: 2, decisao: doubt('Coruja do Lago', '12', '15') });
    await t.waits(1);
    await t.tap('Cancelar leitura');
    await t.says('Cancelada.');
    await t.read({ leu: 2, decisao: enter('Coruja do Lago', '12') });
    await sleep(200);
    same('continua fora', await t.kept(), { '1 Raposa do Vale': 1 });
  },

  async 'cabe em pé e deitado, com letra 1,0 e 2,0'(open) {
    const sizes = [[360, 740], [740, 340], [1280, 800]];
    for (const [width, height] of sizes) {
      for (const letter of [1, 2]) {
        const name = `${width}x${height}-letra${letter}`;
        // Com o aviso do ensaio, que toma uma linha: sem ele, sobra lugar.
        const t = await open({ width, height, letter, storage: { 'leitor-ensaio': 'sim', 'banco-falha': 'keep', 'banco-erro': 'NoSpace' } });
        await t.title('Pronto para ler');
        await shoot(t, `${name}-inicio`);
        // Com a letra de reserva, o "Ensaio" dobrado ocupa duas linhas.
        await t.until('as fontes', `document.fonts.status === 'loaded' && document.fonts.size`);
        const scene = `document.querySelector('.scan-view')`;
        const still = await t.place(scene);
        await t.start();
        await t.title('Mostre uma carta');
        await t.says('Não precisa encaixar na moldura: basta aparecer inteira e de perto.');
        await shoot(t, `${name}-sem-carta`);
        same(`${name}, a câmera`, await t.place(scene), still);
        // O aviso de longe vem por cima, e a frase some na primeira carta.
        await t.read({ aviso: 'TooFar' });
        await t.until('o aviso de longe', `document.querySelector('.scan-advice').textContent === 'Aproxime a carta.'`);
        await shoot(t, `${name}-sem-carta-longe`);
        await t.read({ aviso: null }, { leu: 1, decisao: enter('Lobo da Neblina Que Nunca Dorme', '88') });
        await t.says('Não foi gravada.');
        await t.read({ leu: 2, decisao: enter('Ponte Antiga', '201') }, { leu: 3, nome: 'Raposa do Vale' });
        await t.says('Ainda não é certo. Lendo…');
        const before = await t.place(`document.querySelector('.scan-acts')`);
        await t.read({ leu: 3, decisao: enter('Raposa do Vale', '146') });
        await t.says('✓ Entrou.');
        same(`${name}, os botões`, await t.place(`document.querySelector('.scan-acts')`), before);
        await shoot(t, `${name}-entrou`);
        if (letter === 1) {
          const tops = await t.run(`JSON.stringify([...new Set([...document.querySelectorAll('.scan-card + .scan-acts button')].map((one) => one.getBoundingClientRect().top))].length)`);
          same(`${name}, os quatro em duas filas`, tops, '2');
        }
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
          // Com a letra dobrada, "Desfazer" e "Mais opções" ficam para quem rola.
          const least = ${letter > 1} ? 2 : 4;
          for (const button of [...document.querySelectorAll('.scan-acts button')].slice(0, least)) {
            if (!inside(button.getBoundingClientRect(), box)) wrong.push('só aparece rolando: ' + button.textContent);
          }
          for (const button of document.querySelectorAll('.scan-page button:not(.away)')) {
            if (button.scrollWidth > button.clientWidth) wrong.push('o texto não cabe em ' + button.textContent);
            if (button.getBoundingClientRect().height < 44) wrong.push('baixo demais: ' + button.textContent);
          }
          body.scrollTop = body.scrollHeight;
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
        // Uma de cada espécie, para "Para conferir" cheia.
        const two = (one, no) => decision({ Enter: print(one, no, { langs: ['pt'] }) });
        await t.read({ leu: 5, decisao: doubt('Raposa do Vale Que Corre Até o Mar', '146', '149', '152', '301') }, { leu: 6, decisao: decision('NoAnswer') });
        for (const [leu, one] of [[7, 'Coruja do Lago Que Não Dorme'], [8, 'Ponte Antiga']]) await t.read({ leu, decisao: { ...two(one, `${leu}`), maybe_foil: true } });
        await t.read({ leu: 9, decisao: decision({ AskProxy: print('Guardião da Ponte', '10') }, { proxies: [sign('10', 'Doubt')] }) });
        await t.read({ leu: 10, decisao: enter('Espada', '7') }, { leu: 11, decisao: enter('Espada', '7') });
        await t.waits(6);
        await t.tap('Pausar');
        await t.until('a oferta', `botao('Conferir 6 cartas')`);
        await shoot(t, `${name}-pausa`);
        const over = await t.run(`(() => { const [one, camera] = ['.scan-offer', '.scan-camera'].map((what) => document.querySelector(what).getBoundingClientRect()); return one.top >= camera.top && one.bottom <= camera.bottom; })()`);
        same(`${name}, a oferta cabe na câmera`, over, true);
        await reach(t, `${name}, as que passaram`, '.scan-body', '.scan-body button:not(.away)');
        await t.check();
        await shoot(t, `${name}-conferir`);
        await reach(t, `${name}, para conferir`, '.scan-list', '.scan-list button:not(.away)');
        await t.ask('Raposa do Vale Que Corre Até o Mar');
        await t.title('qual destas?');
        await shoot(t, `${name}-pergunta`);
        await reach(t, `${name}, pergunta`, '.scan-list', '.scan-question button:not(.away)');
        await t.tap('É outra carta');
        await t.type('shock');
        await t.until('a achada', `document.querySelector('.scan-found button')`);
        await shoot(t, `${name}-busca`);
        await reach(t, `${name}, busca`, '.scan-list', '.scan-question button:not(.away)');
        await t.tap('Voltar', '.scan-question button');
        await t.tap('Voltar', '.scan-question button');
        await t.says('Para conferir', 'h1');
        await t.run('history.back()');
        await t.list();
        await shoot(t, `${name}-lista`);
        await reach(t, `${name}, lista`, '.scan-list', '.scan-list button:not(.away)');
        const foot = await t.run(`[...document.querySelectorAll('.scan-foot button:not(.away)')].filter((one) => one.scrollWidth > one.clientWidth || one.getBoundingClientRect().right > innerWidth).map((one) => one.textContent).join()`);
        same(`${name}, o pé da lista`, foot, '');
        await t.inLine('Lobo da Neblina Que Nunca Dorme', 'Mais opções');
        await shoot(t, `${name}-mais`);
        await reach(t, `${name}, mais opções`, '.scan-list', '.scan-list button:not(.away)');
        await t.run('history.back()');
        await sleep(200);
        await t.run('history.back()');
        await t.until('a faixa', `document.querySelector('.scan-strip')`);
        await sleep(SETTLED);
        await t.quick(`document.querySelector('.scan-strip')`);
        await t.until('os locais', `document.querySelectorAll('.scan-terms select').length === 4`);
        await shoot(t, `${name}-padroes`);
        await reach(t, `${name}, padrões`, '.scan-list', '.scan-list select, .scan-list label');
        await t.set('leva-ilegivel', 'sim');
        await t.reload();
        await t.says('Não consigo ler esta leva', '.scan-cannot h2');
        await shoot(t, `${name}-ilegivel`);
        await reach(t, `${name}, ilegível`, '.scan-cannot', '.scan-cannot button');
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
    if (document.querySelector('.scan-foot')?.getBoundingClientRect().bottom > innerHeight + 1) wrong.push('o pé sai da tela');
    const all = [...document.querySelectorAll('${buttons}')];
    if (!all.length) wrong.push('nenhum botão');
    for (const button of all) {
      button.scrollIntoView({ block: 'nearest' });
      const [one, page] = [button.getBoundingClientRect(), box.getBoundingClientRect()];
      if (one.left < page.left - 1 || one.right > page.right + 1) wrong.push('fora: ' + button.textContent);
      if (button.scrollWidth > button.clientWidth) wrong.push('não cabe: ' + button.textContent);
      if (one.height < 44) wrong.push('baixo demais: ' + button.textContent);
      if (one.height <= page.height && (one.top < page.top - 1 || one.bottom > page.bottom + 1)) wrong.push('não se alcança: ' + button.textContent);
      // O que é mais alto que o painel se vê inteiro rolando, e sobra lugar para o dedo.
      if (page.height < 44) wrong.push('o painel tem ' + page.height + ' px');
      for (const [block, edge] of [['start', 'top'], ['end', 'bottom']]) {
        button.scrollIntoView({ block });
        const at = button.getBoundingClientRect()[edge];
        if (at < page.top - 2 || at > page.bottom + 2) wrong.push('não se vê a ponta de ' + button.textContent);
      }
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
      await closingTabs(async (keep, screens) => {
        await run(async (options) => keep(await screen(browser, origin, options)));
        for (const t of screens) await t.agree();
      });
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
