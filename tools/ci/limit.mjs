// O limite de cópias do formato nas telas do deck, na montagem de desenvolvimento: o banco de
// mentira corta pela mesma conta do de verdade (`grimorio_core::deck_limit`).
//
//   tools/ci/dev-page.sh <pasta>
//   node tools/ci/limit.mjs <pasta> [pedaços do nome de um caso]
//
// Com `CAPTURES=<pasta>`, guarda ali as imagens.
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { closingTabs, errorIn, openTab, sleep, withChrome } from './chrome.mjs';

const [dist = 'dist', ...wanted] = process.argv.slice(2);
const captures = process.env.CAPTURES;

// Os decks de exemplo: Burn é Modern, com 4 Lightning Bolt. Talrand é Commander, também com 4, que
// já passam do limite.
const MODERN = 'exemplo-2';
const COMMANDER = 'exemplo-3';
const BOLT = 'Lightning Bolt';
const FULL = 'O deck aceita até 4 cópias desta carta, somando todas as edições. Não cabe mais nenhuma.';
const ONE = 'O deck aceita até 1 cópia desta carta. Não cabe mais nenhuma.';

function tools() {
  const text = (node) => node?.textContent.replace(/\s+/g, ' ').trim() ?? '';
  const top = () => [...document.querySelectorAll('dialog[open]')].at(-1);
  globalThis.ui = {
    text,
    top,
    all: (what) => [...(top()?.querySelectorAll(what) ?? [])],
    button: (label) => ui.all('button').find((one) => text(one.querySelector('.action > span') ?? one).startsWith(label)),
    plus: () => top()?.querySelector('[aria-label="Uma a mais"]'),
    field: () => top()?.querySelector('[aria-label="Quantidade"]'),
    submit: () => top()?.querySelector('button[type="submit"]'),
    hints: () => ui.all('.deck-hint').map(text).filter(Boolean).join(' '),
    // Quanto cabe da carta.
    room: () => ui.all('.deck-hint').map(text).find((one) => one.startsWith('O deck aceita')) ?? '',
    question: () => text(top()?.querySelector('.dialog-message')),
    notice: () => (text(top()?.querySelector('h2')) === 'Limite de cópias' ? ui.all('.dialog-message, .over-limit li').map(text).join(' | ') : ''),
    // Zona, cópias e nome das linhas desta carta.
    lines: (name) =>
      [...document.querySelectorAll('.deck-cards .card-row')]
        .filter((row) => text(row.querySelector('.card-name')) === name)
        .map((row) => `${text(row.closest('section').querySelector('.rule-label')).split(' · ')[0]}: ${text(row.querySelector('.card-quantity')) || '1'}`)
        .sort()
        .join('; '),
    row: (name, zone = '') =>
      [...document.querySelectorAll('.deck-cards .card-row')].find(
        (row) => text(row.querySelector('.card-name')) === name && text(row.closest('section').querySelector('.rule-label')).startsWith(zone),
      ),
    type(field, value) {
      field.value = value;
      field.dispatchEvent(new Event('input', { bubbles: true }));
    },
    pick(label, option) {
      const list = ui.all('.field-label').find((one) => text(one.querySelector('span')) === label).querySelector('select');
      list.selectedIndex = [...list.options].findIndex((one) => one.text === option);
      list.dispatchEvent(new Event('change', { bubbles: true }));
    },
  };
}

function same(what, got, expected) {
  if (got !== expected) throw new Error(`${what}:\n    veio ${got}\n    era  ${expected}`);
}

async function screen(browser, origin, deck, { storage = {}, width = 360, height = 740, letter = 1 } = {}) {
  const set = Object.entries({ 'busca-fonte': 'internet', ...storage });
  const script = `if (location.protocol === 'http:' && !sessionStorage.length) for (const [key, value] of ${JSON.stringify(set)}) sessionStorage.setItem(key, value);
    document.addEventListener('DOMContentLoaded', () => {
      const style = document.createElement('style');
      style.textContent = 'html { font-size: ${100 * letter}% }';
      document.head.append(style);
    });
    (${tools})();`;
  const tab = await openTab(browser, 'about:blank', script);
  const { run, until, send } = tab;
  await send('Runtime.enable');
  await send('Log.enable');
  await tab.drawCards();
  await send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 2, mobile: width < 700 });
  await send('Page.navigate', { url: `${origin}/${deck ? `deck/${deck}` : ''}` });
  const t = {
    ...tab,
    set: (key, value) => run(`sessionStorage.setItem('${key}', '${value}')`),
    async is(what, expression, expected) {
      try {
        await until(what, `(${expression}) === ${JSON.stringify(expected)}`, 5000);
      } catch {
        same(what, await run(expression), expected);
      }
    },
    lines: (name, expected) => t.is(`as linhas de ${name}`, `ui.lines(${JSON.stringify(name)})`, expected),
    async press(label) {
      const what = `ui.button(${JSON.stringify(label)})`;
      await until(`"${label}"`, `${what} && !${what}.disabled`);
      await run(`${what}.click()`);
    },
    closed: () => until('nenhuma janela', `!document.querySelector('dialog[open]')`),
    async notice(expected) {
      await until('o aviso do limite', 'ui.notice()');
      same('o aviso', await run('ui.notice()'), expected);
      await t.press('Entendi');
      await t.closed();
    },
    /** Nada ficou por gravar, e nenhum aviso veio. */
    async quiet() {
      await until('o fim da gravação', `!document.querySelector('.card-note')`);
      await sleep(300);
      same('sem aviso', await run('ui.notice()'), '');
    },
    async quantity(name, zone = '') {
      const button = `ui.row(${JSON.stringify(name)}, '${zone}')?.querySelector('button.card-quantity')`;
      await until(name, button);
      await run(`${button}.click()`);
      await until('a quantidade', 'ui.field()');
    },
    async menu(name, zone) {
      await until(name, `ui.row(${JSON.stringify(name)}, ${JSON.stringify(zone)})?.querySelector('.card-menu')`);
      await run(`ui.row(${JSON.stringify(name)}, ${JSON.stringify(zone)}).querySelector('.card-menu').click()`);
      await until('o menu', `ui.button('Remover do deck')`);
    },
    /** Abre a busca e escolhe a carta. */
    async find(name) {
      if (!(await run(`Boolean(document.querySelector('.search-row input[aria-label="Nome da carta"]'))`))) {
        await until('o botão de adicionar', `document.querySelector('[aria-label="Adicionar carta"]')`);
        await run(`document.querySelector('[aria-label="Adicionar carta"]').click()`);
        await until('a busca', `ui.top()?.querySelector('input[aria-label="Nome da carta"]')`);
      }
      await run(`ui.type(ui.top().querySelector('input[aria-label="Nome da carta"]'), ${JSON.stringify(name)})`);
      const found = `ui.all('.found-cards .card-open').find((one) => ui.text(one.querySelector('.card-name')) === ${JSON.stringify(name)})`;
      await until(`${name} achada`, found);
      await run(`${found}.click()`);
      await until('a escolha', `ui.top()?.querySelector('.card-choice') && !ui.hints().includes('Procurando')`);
    },
    async add(copies, zone) {
      if (zone) await run(`ui.pick('Zona', '${zone}')`);
      await run(`ui.type(ui.field(), '${copies}')`);
      await until('"Adicionar"', '!ui.submit().disabled');
      await run('ui.submit().click()');
      await until('a escolha fechada', `!document.querySelector('.card-choice')`);
    },
    said: (expected) => t.is('a linha da busca', `ui.text(document.querySelector('.added'))`, expected),
    async leaveSearch() {
      await t.press('Fechar');
      await until('a busca fechada', `!document.querySelector('.found-cards')`);
    },
    async paste(list) {
      await until('o menu do deck', `document.querySelector('[aria-label="Menu do deck"]')`);
      await run(`document.querySelector('[aria-label="Menu do deck"]').click()`);
      await t.press('Importar lista');
      await until('o campo', `ui.top()?.querySelector('textarea')`);
      await run(`ui.type(ui.top().querySelector('textarea'), ${JSON.stringify(list)})`);
      await t.press('Conferir');
      await until('a conferência', `document.querySelector('.check-list')`);
    },
    async key(key, code, text) {
      const more = { key, code: key === ' ' ? 'Space' : key, windowsVirtualKeyCode: code };
      await send('Input.dispatchKeyEvent', { type: 'keyDown', text, ...more });
      await send('Input.dispatchKeyEvent', { type: 'keyUp', ...more });
    },
    /** Nada passa da largura, e os botões da janela têm a altura do dedo. */
    async fits() {
      same('o que não cabe', await run(`(() => {
        const wrong = [];
        if (document.documentElement.scrollWidth > innerWidth) wrong.push('a página');
        for (const one of ui.all('button, summary, li, p, input')) {
          const { left, right, height } = one.getBoundingClientRect();
          if (!height) continue;
          if (left < -1 || right > innerWidth + 1) wrong.push(ui.text(one) || one.ariaLabel);
          if (one.matches('button, summary') && height < 44) wrong.push('baixo: ' + ui.text(one) + ' ' + height);
        }
        return wrong.join('; ');
      })()`), '');
    },
    async shoot(name) {
      if (!captures) return;
      await sleep(400);
      const { data } = await send('Page.captureScreenshot', { format: 'png' });
      mkdirSync(captures, { recursive: true });
      writeFileSync(join(captures, `${name}.png`), Buffer.from(data, 'base64'));
    },
  };
  return t;
}

const isOff = (what) => `${what}.getAttribute('aria-disabled')`;

const CASES = {
  async 'adicionar: no limite o "+" para, e diz por quê'(open) {
    const t = await open(MODERN);
    await t.find('Sol Ring');
    await t.is('quanto cabe', 'ui.room()', 'O deck aceita até 4 cópias desta carta, somando todas as edições. Cabem mais 3.');
    for (let at = 0; at < 5; at += 1) await t.run('ui.plus().click()');
    same('o "+" para no que cabe', await t.run('ui.field().value'), '3');
    same('e fica apagado', await t.run(isOff('ui.plus()')), 'true');
    await t.run(`ui.type(ui.field(), '4')`);
    await t.is('acima do que cabe não se adiciona', 'ui.submit().disabled', true);
    await t.add(3);
    await t.said('Sol Ring adicionada. Deck principal: 4.');
    await t.find('Sol Ring');
    await t.is('não cabe mais', 'ui.room()', FULL);
    same('apagado', await t.run('ui.submit().disabled'), true);
    // O maybeboard não conta.
    await t.run(`ui.pick('Zona', 'Maybeboard')`);
    await t.is('sem limite', 'ui.room()', '');
    await t.add(9);
    await t.said('Sol Ring adicionada. Maybeboard: 9.');
    await t.leaveSearch();
    await t.quiet();
    same('no deck', await t.run(`ui.lines('Sol Ring')`).then((lines) => lines.includes('Maybeboard: 9') && lines.includes(': 4')), true);
  },

  async 'adicionar: outra janela somou antes'(open) {
    const t = await open(MODERN);
    await t.find('Sol Ring');
    await t.set('banco-antes', 'Sol Ring:2');
    await t.add(3);
    await t.said('Sol Ring: entrou 1, e 2 ficaram de fora. O limite é 4.');
    await t.leaveSearch();
    // A linha some com a carta seguinte: o aviso fica para quando a busca fecha.
    await t.notice('Nem tudo entrou em "Burn", por causa do limite de cópias do formato. | Sol Ring: entrou 1, e 2 ficaram de fora. O limite é 4.');
    await t.is('quatro', `ui.text(ui.row('Sol Ring').querySelector('.card-quantity'))`, '4');
  },

  async 'adicionar: outra janela encheu o deck, e a tela mostra o número novo'(open) {
    const t = await open(MODERN);
    await t.until('uma', `ui.row('Sol Ring')`);
    await t.find('Sol Ring');
    await t.set('banco-antes', 'Sol Ring:3');
    await t.add(1);
    await t.said('Sol Ring: não entrou nenhuma, e 1 ficou de fora. O limite é 4.');
    await t.leaveSearch();
    await t.notice('Nem tudo entrou em "Burn", por causa do limite de cópias do formato. | Sol Ring: não entrou nenhuma, e 1 ficou de fora. O limite é 4.');
    await t.is('quatro', `ui.text(ui.row('Sol Ring').querySelector('.card-quantity'))`, '4');
  },

  async 'adicionar: terreno básico, Relentless Rats e Seven Dwarves'(open) {
    for (const deck of [MODERN, COMMANDER]) {
      const t = await open(deck);
      await t.find('Mountain');
      await t.is('básico sem limite', 'ui.room()', '');
      await t.add(30);
      await t.until('gravada', `ui.text(document.querySelector('.added')).startsWith('Mountain adicionada')`);
      await t.find('Relentless Rats');
      await t.is('ratos sem limite', 'ui.room()', '');
      await t.add(20);
      await t.said('Relentless Rats adicionada. Deck principal: 20.');
      await t.find('Seven Dwarves');
      await t.is('sete anões', 'ui.room()', 'O deck aceita até 7 cópias desta carta, somando todas as edições. Cabem mais 7.');
      await t.add(7);
      await t.said('Seven Dwarves adicionada. Deck principal: 7.');
      await t.leaveSearch();
      await t.quiet();
    }
  },

  async 'quantidade: até onde cabe, e a que já passava só diminui'(open) {
    const t = await open(COMMANDER);
    await t.quantity(BOLT);
    await t.is('o motivo', 'ui.room()', ONE);
    same('o "+" apagado', await t.run(isOff('ui.plus()')), 'true');
    await t.fits();
    await t.shoot('quantidade-360');
    await t.run('ui.plus().click()');
    same('e parado', await t.run('ui.field().value'), '4');
    await t.run(`ui.type(ui.field(), '5')`);
    await t.is('aumentar não se salva', 'ui.submit().disabled', true);
    await t.run(`ui.type(ui.field(), '3')`);
    await t.is('diminuir sim', 'ui.submit().disabled', false);
    await t.run('ui.submit().click()');
    await t.closed();
    await t.is('três', `ui.text(ui.row('${BOLT}').querySelector('.card-quantity'))`, '3');
    // Continua acima, e ninguém repete o aviso por diminuir.
    await t.quiet();
  },

  async 'quantidade: outra janela somou antes'(open) {
    const t = await open(MODERN);
    await t.find('Sol Ring');
    await t.add(2, 'Sideboard');
    await t.leaveSearch();
    await t.quiet();
    // Uma no principal e duas aqui: ainda cabe uma, até a outra janela pôr a dela.
    await t.quantity('Sol Ring', 'Sideboard');
    await t.run('ui.plus().click(); ui.plus().click()');
    same('três', await t.run('ui.field().value'), '3');
    await t.set('banco-antes', 'Sol Ring:1');
    await t.run('ui.submit().click()');
    await t.notice('Nem tudo entrou em "Burn", por causa do limite de cópias do formato. | Sol Ring: não entrou nenhuma, e 1 ficou de fora. O limite é 4.');
    await t.is('duas', `ui.text(ui.row('Sol Ring', 'Sideboard').querySelector('.card-quantity'))`, '2');
  },

  async 'mover: sem lugar, a opção fica apagada e diz por quê'(open) {
    const t = await open(MODERN);
    await t.find(BOLT);
    await t.add(2, 'Maybeboard');
    await t.leaveSearch();
    await t.quiet();
    await t.menu(BOLT, 'Maybeboard');
    const main = `ui.button('Mover para Deck principal')`;
    same('apagada', await t.run(isOff(main)), 'true');
    same('com o motivo', await t.run(`ui.text(${main})`), 'Mover para Deck principal Não cabe mais nenhuma: o limite é 4.');
    await t.fits();
    await t.shoot('mover-360');
    await t.run(`${main}.click()`);
    await sleep(300);
    same('nada acontece', await t.run(`Boolean(${main})`), true);
  },

  async 'mover: vai o que cabe, e o resto continua no maybeboard'(open) {
    const t = await open(MODERN);
    await t.find('Sol Ring');
    await t.add(5, 'Maybeboard');
    await t.leaveSearch();
    await t.quiet();
    await t.set('banco-espera', '600');
    await t.menu('Sol Ring', 'Maybeboard');
    await t.press('Mover para Deck principal');
    // Antes da resposta, a tela já mostra o que o banco vai deixar.
    await t.until('a linha dividida, ainda por gravar', `ui.text(ui.row('Sol Ring', 'Maybeboard')?.querySelector('.card-quantity')) === '2' && document.querySelector('.card-note')`);
    same('o que se fala', await t.run(`[...document.querySelectorAll('[role="status"]')].some((one) => ui.text(one).endsWith('Deck principal, só o que cabe'))`), true);
    await t.notice('Nem tudo entrou em "Burn", por causa do limite de cópias do formato. | Sol Ring: entraram 3, e 2 continuam no maybeboard. O limite é 4.');
    same('duas lá', await t.run(`ui.text(ui.row('Sol Ring', 'Maybeboard').querySelector('.card-quantity'))`), '2');
  },

  async 'mover: a linha dividida espera a resposta, e se falha volta inteira'(open) {
    const t = await open(MODERN);
    await t.find('Sol Ring');
    await t.add(5, 'Maybeboard');
    await t.leaveSearch();
    await t.quiet();
    await t.set('banco-espera', '1500');
    await t.set('banco-falha', 'move_cards');
    await t.menu('Sol Ring', 'Maybeboard');
    await t.press('Mover para Deck principal');
    const row = `ui.row('Sol Ring', 'Maybeboard')`;
    const count = `ui.text(${row}?.querySelector('.card-quantity'))`;
    await t.until('dividida, ainda por gravar', `${count} === '2'`);
    await t.closed();
    for (const button of ['.card-quantity', '.card-menu']) {
      same(`${button} apagado`, await t.run(isOff(`${row}.querySelector('${button}')`)), 'true');
      await t.run(`${row}.querySelector('${button}').click()`);
      await sleep(100);
      same(`${button} não abre nada`, await t.run(`Boolean(ui.top())`), false);
    }
    await t.is('inteira de novo', count, '5');
    await t.until('a falha', `ui.text(ui.top()).includes('Não consegui mover')`);
    await t.press('Fechar');
    await t.closed();
    await t.quantity('Sol Ring', 'Maybeboard');
    same('com as cinco', await t.run('ui.field().value'), '5');
    await t.run('ui.plus().click(); ui.submit().click()');
    await t.closed();
    await t.is('seis', count, '6');
  },

  async 'lista: até três cartas direto, e mais que isso num resumo'(open) {
    const t = await open(MODERN);
    await t.paste(`2 ${BOLT}\n9 Sol Ring\n30 Mountain\n20 Relentless Rats\n9 Seven Dwarves`);
    await t.press('Somar ao deck');
    await t.until('o aviso', 'ui.notice()');
    await t.fits();
    await t.shoot('aviso-360');
    await t.notice(
      `Nem tudo entrou em "Burn", por causa do limite de cópias do formato. | ${BOLT}: não entrou nenhuma, e 2 ficaram de fora. O limite é 4. | Sol Ring: entraram 3, e 6 ficaram de fora. O limite é 4. | Seven Dwarves: entraram 7, e 2 ficaram de fora. O limite é 7.`,
    );
    await t.is('a linha do deck', `ui.text(document.querySelector('.deck-done')).startsWith('A lista entrou até o limite de cópias do formato.')`, true);
  },

  async 'lista: a troca avisa antes, e o resumo se abre pelo teclado'(open) {
    const t = await open(MODERN, { letter: 2 });
    await t.until('a letra', `getComputedStyle(document.documentElement).fontSize === '32px'`);
    await t.paste(`9 ${BOLT}\n9 Sol Ring\n9 Seven Dwarves\n9 Shock`);
    await t.press('Deixar com a quantidade da lista');
    await t.is('a pergunta', 'ui.question()', 'Das cartas da lista, nenhuma cópia sai do deck e 14 cópias entram. Pelo limite de cópias, 17 cópias ficam de fora. As cartas que não estão na lista ficam como estão.');
    await t.press('Trocar');
    const summary = `ui.top()?.querySelector('.over-limit-more summary')`;
    await t.until('o resumo', summary);
    same('o resumo', await t.run(`ui.text(${summary})`), '4 cartas passaram do limite: 17 cópias ficaram de fora');
    await t.run(`${summary}.focus()`);
    await t.key('Enter', 13, '\r');
    await t.is('aberto', `${summary}.parentElement.open`, true);
    await t.fits();
    await t.shoot('resumo-letra-2');
    same('as quatro', await t.run(`ui.all('.over-limit li').length`), 4);
    await t.press('Entendi');
    await t.closed();
  },

  async 'lista: a troca conta o que cabe, e o que já passava se diz à parte'(open) {
    const t = await open(COMMANDER);
    await t.paste('4 Shock');
    await t.press('Deixar com a quantidade da lista');
    await t.is('a pergunta', 'ui.question()', 'Das cartas da lista, nenhuma cópia sai do deck e 1 cópia entra. Pelo limite de cópias, 3 cópias ficam de fora. As cartas que não estão na lista ficam como estão.');
    await t.press('Cancelar');
    await t.is('só a conferência', `Boolean(ui.button('Trocar'))`, false);
    // Sem formato só vale o limite escrito na própria carta.
    const free = await open('exemplo-6');
    await free.paste('9 Seven Dwarves\n4 Shock');
    await free.press('Deixar com a quantidade da lista');
    await free.is('sem formato', 'ui.question()', 'Das cartas da lista, nenhuma cópia sai do deck e 11 cópias entram. Pelo limite de cópias, 2 cópias ficam de fora. As cartas que não estão na lista ficam como estão.');
    const other = await open(COMMANDER);
    await other.paste(`3 ${BOLT}\n4 Shock`);
    await other.press('Deixar com a quantidade da lista');
    await other.is('a que sai também', 'ui.question()', 'Das cartas da lista, 1 cópia sai do deck e 1 cópia entra. Pelo limite de cópias, 3 cópias ficam de fora. As cartas que não estão na lista ficam como estão.');
    await other.press('Trocar');
    await other.notice(`Nem tudo entrou em "Talrand", por causa do limite de cópias do formato. | Shock: entrou 1, e 3 ficaram de fora. O limite é 1. | Estas já passavam do limite, e continuam acima dele: | ${BOLT}: 3 de 1`);
  },

  async 'lista: não cabia nada'(open) {
    const t = await open(MODERN);
    await t.paste(`1 ${BOLT}`);
    await t.press('Somar ao deck');
    await t.notice(`Nem tudo entrou em "Burn", por causa do limite de cópias do formato. | ${BOLT}: não entrou nenhuma, e 1 ficou de fora. O limite é 4.`);
    await t.is('quatro', `ui.text(ui.row('${BOLT}').querySelector('.card-quantity'))`, '4');
  },

  async 'o banco cai depois de gravar, e o corte se diz do mesmo jeito'(open) {
    const fall = async (t, call) => {
      await t.set('banco-falha', call);
      await t.set('banco-erro', 'Interrupted');
      await t.set('banco-entrou', call);
    };
    const t = await open(MODERN);
    await t.paste('9 Sol Ring');
    await fall(t, 'add_cards');
    await t.press('Somar ao deck');
    await t.notice('Nem tudo entrou em "Burn", por causa do limite de cópias do formato. | Sol Ring: entraram 3, e 6 ficaram de fora. O limite é 4.');
    // Não cabia nada, e a resposta se perdeu: não é "não sei se gravou".
    await t.paste('1 Sol Ring');
    await fall(t, 'add_cards');
    await t.press('Somar ao deck');
    await t.notice('Nem tudo entrou em "Burn", por causa do limite de cópias do formato. | Sol Ring: não entrou nenhuma, e 1 ficou de fora. O limite é 4.');
    const other = await open(MODERN);
    await other.find('Sol Ring');
    await other.add(5, 'Maybeboard');
    await other.leaveSearch();
    await other.quiet();
    await fall(other, 'move_cards');
    await other.menu('Sol Ring', 'Maybeboard');
    await other.press('Mover para Deck principal');
    await other.notice('Nem tudo entrou em "Burn", por causa do limite de cópias do formato. | Sol Ring: entraram 3, e 2 continuam no maybeboard. O limite é 4.');
    same('duas lá', await other.run(`ui.text(ui.row('Sol Ring', 'Maybeboard').querySelector('.card-quantity'))`), '2');
  },

  async 'o banco cai, e outra janela mexeu: não se sabe'(open) {
    const t = await open(MODERN);
    await t.paste('9 Sol Ring');
    await t.set('banco-antes', 'Sol Ring:1');
    await t.set('banco-falha', 'add_cards');
    await t.set('banco-erro', 'Interrupted');
    await t.press('Somar ao deck');
    await t.is('não diz que gravou', `ui.text(document.querySelector('.check-failed'))`, 'Não dá para saber se a lista entrou. Olhe o deck antes de gravar de novo.');
    same('nem o que ficou de fora', await t.run('ui.notice()'), '');
  },

  async 'trocar o formato nunca se recusa, e diz as que passam'(open) {
    const t = await open('');
    await t.until('os decks', `document.querySelector('[aria-label="Menu de Burn"]')`);
    await t.run(`document.querySelector('[aria-label="Menu de Burn"]').click()`);
    await t.press('Definir formato');
    await t.press('Commander');
    await t.notice(`Nada foi cortado de "Burn". Estas cartas têm mais cópias do que o formato aceita: | ${BOLT}: 4 de 1`);
  },

  async 'as telas a 390 px e no desktop'(open) {
    for (const [name, width, height] of [['390', 390, 844], ['desktop', 1280, 800]]) {
      const t = await open(COMMANDER, { width, height });
      await t.find('Sol Ring');
      await t.is('o motivo', 'ui.room()', ONE);
      await t.fits();
      await t.run(`ui.field().scrollIntoView({ block: 'center' })`);
      await t.shoot(`adicionar-${name}`);
      await t.press('Cancelar');
      await t.until('a escolha fechada', `!document.querySelector('.card-choice')`);
      await t.leaveSearch();
      await t.closed();
      await t.paste('9 Sol Ring\n9 Shock\n9 Counterspell');
      await t.press('Somar ao deck');
      await t.until('o aviso', 'ui.notice()');
      await t.fits();
      await t.shoot(`aviso-${name}`);
    }
  },
};

const chosen = Object.entries(CASES).filter(([name]) => !wanted.length || wanted.some((one) => name.includes(one)));
if (!chosen.length) throw new Error('nenhum caso com esse nome');
let failed = 0;
await withChrome(dist, async (browser, origin) => {
  const errors = [];
  browser.listen((message) => {
    const error = errorIn(message);
    // A queda de propósito vai ao console.
    if (error && !error.includes('Não consegui')) errors.push(error);
  });
  for (const [name, run] of chosen) {
    errors.length = 0;
    try {
      await closingTabs((keep) => run(async (deck, options) => keep(await screen(browser, origin, deck, options))));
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
