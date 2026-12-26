// Mudanças da coleção feitas ao mesmo tempo, com o banco de verdade e as respostas dele seguradas
// por aqui: as gravações passam por `gate`, que diz quando cada uma vai e como volta.
//
// node tools/ci/collection-race.mjs <dist> [sementes]
//
// Primeiro um roteiro por caso, e depois sequências sorteadas de toques. A cada passo a conta é a
// do banco: todas as cópias, em todos os locais. A semente repete um sorteio, sem os roteiros.
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { errorIn, openTab, sleep, withChrome } from './chrome.mjs';

const SCHEMA = new URL('../../crates/grimorio-store/tests/backup-antigo/esquema.sql', import.meta.url);
const [dist = 'dist', ...chosen] = process.argv.slice(2);
// No CI, sempre os mesmos sorteios: um achado novo não pode parar o PR de outro assunto.
const seeds = chosen.length ? chosen.map(Number) : [22, 104, 105];
const STEPS = 100;

const work = mkdtempSync(join(tmpdir(), 'corrida-'));
process.on('exit', () => rmSync(work, { recursive: true, force: true }));

/** Um backup com estas linhas: nome, cópias e local. Todas sem edição, que não pede internet. */
function backup(name, lines) {
  const file = join(work, `mtgdecks-backup-${name}.db`);
  const db = new DatabaseSync(file);
  db.exec(readFileSync(SCHEMA, 'utf8'));
  db.exec(`PRAGMA user_version = 31;
    INSERT INTO locations (id, name, created_at, sort_order) VALUES (1, 'Caixa A', 1, 0), (2, 'Caixa B', 2, 1);`);
  const put = db.prepare(`INSERT INTO collection (name, match_key, edition_status, quantity, added_at, location_id)
    VALUES (?, ?, 'pending', ?, ?, ?)`);
  lines.forEach(([name, copies, place], at) => put.run(name, `${name.toLowerCase()} ${place}`, copies, at + 1, place));
  db.close();
  return file;
}

/** Roda na página. */
function page() {
  const { postMessage } = Worker.prototype;
  const WRITE = /^\{"Collection":\{"(set_quantity|move_cards|move_copies|remove_cards|restore|(?:create|rename|reorder|delete)_locations?)"/;
  const lost = new Set();
  const replies = new Map();
  let next = 3_000_000_000;
  let bank;
  const gate = {
    /** Fechada, cada gravação espera em `held`. */
    isShut: false,
    held: [],
    /** Quantas chegaram à porta. */
    asked: 0,
    /** Solta a primeira: "ok", "perdida" (entra, e a resposta não volta) ou "falha" (não entra). */
    let(how = 'ok') {
      gate.held.shift()?.(how);
    },
    open() {
      gate.isShut = false;
      while (gate.held.length) gate.let();
    },
  };
  /** Quem ouve o banco, na página: por ele passa toda resposta. */
  let hear;
  const answer = (id, text) => hear({ data: [id, text] });
  const { set } = Object.getOwnPropertyDescriptor(Worker.prototype, 'onmessage');
  Object.defineProperty(Worker.prototype, 'onmessage', {
    set(handler) {
      hear = handler;
      set.call(this, (event) => {
        const [id, text] = Array.isArray(event.data) ? event.data : [];
        if (replies.has(id)) replies.get(id)(text);
        else if (lost.delete(id)) answer(id, '{"Err":"Interrupted"}');
        else handler(event);
      });
    },
  });
  Worker.prototype.postMessage = function (...args) {
    const [id, call] = Array.isArray(args[0]) ? args[0] : [];
    if (typeof call !== 'string') return postMessage.apply(this, args);
    bank = this;
    if (!WRITE.test(call)) return postMessage.apply(this, args);
    gate.asked += 1;
    const go = (how) => {
      if (how === 'falha') return answer(id, '{"Err":"NoSpace"}');
      if (how === 'perdida') lost.add(id);
      return postMessage.apply(this, args);
    };
    go.call = call;
    if (gate.isShut) gate.held.push(go);
    else go('ok');
    return undefined;
  };
  const ask = (call) => new Promise((ok) => {
    const id = (next += 1);
    replies.set(id, (text) => { replies.delete(id); ok(JSON.parse(text)); });
    postMessage.call(bank, [id, JSON.stringify(call)]);
  });
  const text = (node) => node?.textContent.replace(/\s+/g, ' ').trim() ?? '';
  const all = (selector) => [...document.querySelectorAll(selector)];
  const isOn = (one) => one && !one.disabled && one.getAttribute('aria-disabled') !== 'true';
  const top = () => all('dialog[open]').at(-1);
  globalThis.gate = gate;
  globalThis.ui = {
    text,
    top,
    bar: () => text((top() ?? document).querySelector('.undo-bar')),
    screen: () => text(document.querySelector('main')),
    line: (name) => all('.line').find((line) => text(line.querySelector('.card-name')) === name),
    /** O botão, onde o dedo alcança: com uma janela aberta, só os dela. */
    find: (label) => [...(top() ?? document).querySelectorAll('button, a')]
      .find((one) => (text(one) === label || one.ariaLabel === label) && one.checkVisibility()),
    /** Quantas cópias a tela diz que "Remover" leva: as da carta aberta, ou as marcadas. */
    amount: () => {
      const field = top()?.querySelector('.line-steps input');
      const words = field?.value ?? text(document.querySelector('.pick-bar [role=status]'));
      return (words.match(/\d+/g) ?? []).reduce((sum, one) => sum + Number(one), 0);
    },
    key: (name) => ui.line(name)?.dataset.key,
    /** Toca, se o botão está lá e não está parado. */
    press: (label) => {
      const one = ui.find(label);
      if (!isOn(one)) return false;
      one.click();
      return true;
    },
    view: (name) => {
      const button = ui.line(name)?.querySelector('.card-open');
      if (!button || top()) return false;
      button.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
      button.dispatchEvent(new MouseEvent('click', { bubbles: true, detail: 1 }));
      return true;
    },
    /** Abre o "− n +" da linha e toca num dos sinais. */
    sign: async (name, label) => {
      const frame = () => new Promise(requestAnimationFrame);
      const signs = () => [...(ui.line(name)?.querySelectorAll('.line-steps button') ?? [])];
      if (!ui.line(name) || top()) return false;
      if (!signs().length) {
        document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
        await frame();
        ui.line(name).querySelector('button.card-quantity')?.click();
        await frame();
      }
      const one = signs().find((one) => one.ariaLabel === label);
      if (!isOn(one)) return false;
      one.click();
      return true;
    },
    type: (count) => {
      const field = top().querySelector('.line-steps input');
      field.focus();
      field.select();
      document.execCommand('insertText', false, count);
    },
    viewed: () => text(document.querySelector('.card-steps [role=status]')).split(',')[0],
    /** A carta aberta e o local que ela diz: é o que a distingue no banco. */
    shown: () => `${ui.viewed()}, ${text(top()).match(/[Ee]m (Caixa [AB])/)?.[1] ?? 'Sem local'}`,
    names: (selector) => all(selector).map(text).join(', '),
    focused: () => text(document.activeElement),
    /** As linhas da tela, com a quantidade de cada uma. */
    lines: () => all('.line').map((line) =>
      `${text(line.querySelector('.card-name'))} ${line.querySelector('.line-steps input')?.value ?? text(line.querySelector('.card-quantity'))}`).sort().join(' | '),
  };
  const reopen = () => {
    for (const Status of ['Opening', 'Ready']) hear({ data: JSON.stringify({ Status }) });
  };
  /** Muda uma linha sem a página pedir, e avisa a página de que o banco reabriu. */
  globalThis.change = async (name, quantity) => {
    const line = JSON.parse(await inBank()).find((line) => line[0] === name);
    await ask({ Collection: { set_quantity: { card: line[3], quantity } } });
    reopen();
  };
  /** O mesmo, com os locais. */
  globalThis.places = async (call) => {
    const { Ok } = await ask({ Collection: call });
    reopen();
    return Ok?.id;
  };
  /** As linhas do banco, de todos os locais: nome, cópias, local e chave. */
  globalThis.inBank = async () => {
    const reply = await ask({ Parts: { begin: { read: (next += 1), place: 'Everywhere', most: 5000 } } });
    if (!reply.Ok || reply.Ok.has_more) throw new Error(`leitura: ${JSON.stringify(reply).slice(0, 300)}`);
    const { Ok: shelves } = await ask({ Collection: { shelves: {} } });
    const names = new Map(shelves.locations.map(({ id, name }) => [id, name]));
    return JSON.stringify(reply.Ok.cards.map(({ id, name, quantity, location }) => [name, quantity, names.get(location) ?? 'Sem local', id]));
  };
}

const failures = [];
const errors = [];

async function enter(browser, origin, file) {
  browser.listen((message) => {
    const error = errorIn(message);
    // As falhas pedidas daqui também vão para o console.
    if (error && !/Não consegui|scryfall/.test(error)) errors.push(error);
  });
  const { until, send } = await openTab(browser, `${origin}/configuracoes`, `(${page})();`);
  /** Também espera o que a página responde depois. */
  const run = async (expression) => {
    const { result, exceptionDetails: wrong } = await send('Runtime.evaluate', { expression, awaitPromise: true });
    if (wrong) throw new Error(`${expression.slice(0, 200)}: ${wrong.exception?.description ?? wrong.text}`);
    return result.value;
  };
  await send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
  await send('Emulation.setFocusEmulationEnabled', { enabled: true });
  for (const area of ['Runtime', 'Log', 'Network']) await send(`${area}.enable`);
  await send('Network.setBlockedURLs', { urls: ['*scryfall.*'] });
  const bring = `[...document.querySelectorAll('.menu-row')].find((row) => ui.text(row).startsWith('Trazer meus dados'))`;
  await until('o botão de trazer', bring);
  await run(`${bring}.click()`);
  await until('a janela', `ui.find('Escolher arquivo')`);
  const { result } = await send('Runtime.evaluate', { expression: `document.querySelector('[data-backup-field]')` });
  await send('DOM.setFileInputFiles', { files: [file], objectId: result.objectId });
  for (const label of ['Trazer ', 'Ver minha coleção']) {
    const button = `[...document.querySelectorAll('dialog[open] :is(button, a)')].find((one) => ui.text(one).startsWith('${label}') && !one.disabled)`;
    await until(`"${label}"`, button, 60_000);
    await run(`${button}.click()`);
  }
  await until('os locais', `document.querySelector('.deck-tile')`, 60_000);
  const quiet = () => sleep(150);
  const tools = {
    run, until, send, sleep,
    /** Vai a um lugar da coleção, sem recarregar a página. */
    async place(name) {
      const isThere = `ui.text(document.querySelector('h1')) === '${name}'`;
      if (await run(isThere)) return;
      if (!(await run(`!!document.querySelector('.deck-tile')`))) {
        await run(`document.querySelector('a[href="/colecao"]').click()`);
        await until('os locais', `document.querySelector('.deck-tile')`);
      }
      await run(`[...document.querySelectorAll('.deck-tile a')].find((one) => ui.text(one).includes('${name}')).click()`);
      await until(name, `${isThere} && !document.querySelector('.loading')`);
      await quiet();
    },
    async press(label) {
      const done = await run(`ui.press(${JSON.stringify(label)})`);
      await quiet();
      return done;
    },
    async must(label) {
      await until(`"${label}" pronto`, `ui.press(${JSON.stringify(label)})`);
      await sleep(400);
    },
    async sign(name, label) {
      const done = await run(`ui.sign('${name}', '${label}')`);
      await quiet();
      return done;
    },
    async view(name) {
      await until(name, `ui.view('${name}')`);
      await until('a ampliada', `document.querySelector('dialog[open] .card-change')`);
      await sleep(300);
    },
    /** Solta a primeira que está presa, depois que ela chega. */
    async release(how = 'ok') {
      await until('uma gravação presa', 'gate.held.length');
      await run(`gate.let('${how}')`);
      await sleep(400);
    },
    shut: () => run('gate.isShut = true'),
    /** O que está preso, na ordem. */
    waiting: () => run(`gate.held.map(({ call }) => Object.keys(JSON.parse(call).Collection)[0]).join()`),
    /** Abre o menu de um local e escolhe. */
    async menu(name, label) {
      await until(`o menu de ${name}`, `ui.press('Menu de ${name}')`);
      await until(label, `ui.press('${label}')`);
      await sleep(200);
    },
    /** Solta tudo e espera a página parar. */
    async settle() {
      await run('gate.open()');
      let last = -1;
      for (let calm = 0; calm < 3;) {
        const asked = await run('gate.asked');
        calm = asked === last ? calm + 1 : 0;
        last = asked;
        await sleep(250);
      }
    },
    async closeAll() {
      for (let left = 6; left && (await run('!!ui.top()')); left -= 1) {
        await run(`(ui.find('Fechar') ?? ui.find('Cancelar')).click()`);
        await sleep(400);
      }
      if (await run(`!!document.querySelector('.pick-bar')`)) await run(`ui.press('Cancelar')`);
      await sleep(300);
    },
    /** As linhas do banco com um destes nomes: "Um 4 Caixa A". */
    async bank(...names) {
      const lines = JSON.parse(await run('inBank()'));
      const mine = lines.filter(([name]) => !names.length || names.includes(name));
      return mine.map((line) => line.slice(0, 3).join(' ')).sort().join(', ');
    },
    async total(...names) {
      const lines = JSON.parse(await run('inBank()'));
      return lines.filter(([name]) => !names.length || names.includes(name)).reduce((sum, [, copies]) => sum + copies, 0);
    },
    /** A tela diz o mesmo que o banco? */
    async same(what, place) {
      const lines = JSON.parse(await run('inBank()'));
      const here = lines.filter((line) => place === 'Toda a coleção' || line[2] === place);
      expect(`${what}: a tela é o banco`, here.map(([name, copies]) => `${name} ${copies}`).sort().join(' | '), await run('ui.lines()'));
    },
  };
  return tools;
}

function expect(what, wanted, found) {
  if (wanted !== found) throw new Error(`${what}:\n    esperava ${wanted}\n    veio     ${found}`);
}

const CARDS = [
  ['Um', 4, 1], ['Dois', 4, 1], ['Dois', 1, 2], ['Tres', 1, 1], ['Quatro A', 1, 1], ['Quatro B', 1, 1],
  ['Cinco', 2, 1], ['Cinco', 3, 2], ['Seis', 1, 1], ['Sete', 1, 1], ['Oito', 1, 1], ['OITO', 2, 2],
  ['Nove A', 1, 1], ['Nove B', 1, 1], ['Dez', 4, 1], ['Onze', 3, 1], ['Doze', 2, 1], ['Treze', 2, 1],
];

/** Escolhe quantas cópias vão, na janela de mover. */
const part = (count) => `(() => {
  const field = ui.top().querySelector('.stepper input');
  // A carta de uma cópia só, e várias cartas, não têm quantas escolher.
  if (!field) return;
  field.value = '${count}';
  field.dispatchEvent(new Event('input', { bubbles: true }));
})()`;
const moveTo = async (t, place, count) => {
  if (!(await t.press('Mover'))) return false;
  await t.sleep(400);
  if (count) await t.run(part(count));
  const done = await t.press(place);
  await t.sleep(400);
  return done;
};

const cases = {
  'mover parte e somar antes da resposta não cria cópias': async (t) => {
    await t.view('Um');
    await t.shut();
    expect('mover saiu', true, await moveTo(t, 'Caixa B', 2));
    const isMore = await t.press('Uma a mais');
    await t.settle();
    await t.closeAll();
    expect('as cópias', 4 + Number(isMore), await t.total('Um'));
    await t.same('no fim', 'Caixa A');
  },
  'a resposta perdida de mover parte não move duas vezes': async (t) => {
    await t.view('Dois');
    await t.shut();
    await t.must('Uma a mais');
    // Aberta antes da resposta, se a tela deixa.
    const isEarly = await t.press('Mover');
    await t.sleep(400);
    if (isEarly) {
      await t.run(part(1));
      await t.press('Caixa B');
      await t.release();
    } else {
      await t.release();
      expect('mover saiu', true, await moveTo(t, 'Caixa B', 1));
    }
    await t.release('perdida');
    await t.settle();
    await t.sleep(500);
    await t.run(`ui.press('Fechar')`);
    await t.sleep(800);
    await t.press('Tentar de novo');
    await t.settle();
    await t.closeAll();
    expect('uma foi, uma vez', 'Dois 2 Caixa B, Dois 4 Caixa A', await t.bank('Dois'));
    await t.same('no fim', 'Caixa A');
  },
  'a falha no meio de dois toques não grava por cima do segundo': async (t) => {
    await t.shut();
    await t.sign('Tres', 'Uma a mais');
    await t.sign('Tres', 'Uma a mais');
    await t.release('falha');
    await t.settle();
    const bar = await t.run('ui.top() ? "" : ui.bar()');
    if (bar.includes('Tres')) expect('a barra parte do número do banco', true, bar.includes('de 1 para'));
    const before = await t.total('Tres');
    const isAgain = await t.press('Tentar de novo');
    await t.settle();
    await t.closeAll();
    expect('repetir só vale se nada entrou depois', true, before === 1 || !isAgain);
    await t.same('no fim', 'Caixa A');
  },
  'tocar em uma linha, em outra e de novo na primeira soma os três': async (t) => {
    await t.shut();
    await t.sign('Quatro A', 'Uma a mais');
    await t.sign('Quatro B', 'Uma a mais');
    await t.sign('Quatro A', 'Uma a mais');
    // Fechado o "− n +", a linha continua dizendo o número pedido.
    expect('a linha B', true, (await t.run('ui.lines()')).includes('Quatro A 3 | Quatro B 2'));
    await t.settle();
    expect('três toques', 'Quatro A 3 Caixa A, Quatro B 2 Caixa A', await t.bank('Quatro A', 'Quatro B'));
    await t.same('no fim', 'Caixa A');
  },
  'remover pela seleção só leva o que a tela mostrava': async (t) => {
    await t.place('Toda a coleção');
    const line = (copies) => `[...document.querySelectorAll('.line')].find((line) => ui.text(line.querySelector('.card-name')) === 'Cinco' && ui.text(line.querySelector('.card-quantity')) === '${copies}')`;
    const touch = (copies) => t.run(`(() => { const one = ${line(copies)}.querySelector('.card-open');
      one.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
      one.dispatchEvent(new MouseEvent('click', { bubbles: true, detail: 1 })); })()`);
    await touch(2);
    await t.sleep(400);
    await t.shut();
    await moveTo(t, 'Caixa B');
    await t.press('Fechar');
    await t.sleep(400);
    await t.press('Selecionar várias');
    await touch(3);
    await t.sleep(200);
    const isRemoved = await t.press('Remover');
    await t.settle();
    await t.closeAll();
    // As 2 que chegaram depois não estavam marcadas.
    expect('as que não estavam marcadas ficam', true, !isRemoved && (await t.total('Cinco')) === 5);
    await t.same('no fim', 'Toda a coleção');
    await t.place('Caixa A');
  },
  'a última cópia tirada depois de mover fecha a carta': async (t) => {
    await t.view('Seis');
    await moveTo(t, 'Caixa B');
    await t.settle();
    await t.must('Uma a menos');
    await t.settle();
    await t.sleep(600);
    expect('fora do banco', '', await t.bank('Seis'));
    expect('fechou', false, await t.run('!!ui.top()'));
    expect('o foco', 'Desfazer', await t.run('ui.focused()'));
  },
  'o nome de um local vai pela mesma fila, sozinho': async (t) => {
    const waiting = () => t.waiting();
    const name = async (menu, text) => {
      await t.menu(menu, 'Renomear');
      await t.until('o campo', `ui.top()?.querySelector('.place-form input')`);
      await t.run(`(() => {
        const field = ui.top().querySelector('input');
        field.value = '${text}';
        field.dispatchEvent(new Event('input', { bubbles: true }));
        field.form.requestSubmit();
      })()`);
      await t.sleep(200);
    };
    const shelves = () => t.run(`document.querySelector('a[href="/colecao"]').click()`);
    await t.shut();
    await t.sign('Treze', 'Uma a mais');
    await shelves();
    await name('Caixa B', 'Caixa Z');
    expect('espera a quantidade', 'set_quantity', await waiting());
    await t.release();
    expect('sai depois dela', 'rename_location', await waiting());
    // Quem pediu sai da tela, e enquanto não há resposta nada mais se pede.
    await t.closeAll();
    await t.place('Caixa A');
    expect('a quantidade não sai', false, await t.sign('Treze', 'Uma a mais'));
    await t.view('Treze');
    expect('mover não sai', false, await t.press('Mover'));
    await t.release('perdida');
    expect('entrou: nada a avisar', true, await t.press('Mover'));
    await t.until('o nome novo', `ui.find('Caixa Z')`);
    await t.closeAll();
    // A falha, com a janela aberta, não apaga o que se digitou.
    await shelves();
    await name('Caixa Z', 'Caixa B');
    await t.release('falha');
    expect('diz por quê', true, await t.run(`ui.text(ui.top()).includes('Nada foi mudado') && ui.top().querySelector('input').value === 'Caixa B'`));
    await t.run('gate.open(); ui.top().querySelector("form").requestSubmit()');
    await t.until('o nome de antes', `!ui.top() && ui.find('Menu de Caixa B')`);
    await t.place('Caixa A');
    expect('no banco', 'Treze 3 Caixa A', await t.bank('Treze'));
  },
  'criar em "Mover", ordenar e excluir, com respostas que faltam': async (t) => {
    const says = (text) => t.until(text, `ui.text(ui.top()).includes(${JSON.stringify(text)})`);
    const inside = async (what, wanted) => expect(what, wanted, await t.run(`ui.names('dialog[open] .order-name')`));
    const tiles = (wanted) => t.until(wanted, `!ui.top() && ui.names('.deck-tile .deck-name') === 'Toda a coleção, Sem local, ${wanted}'`);
    const shelves = () => t.run(`document.querySelector('a[href="/colecao"]').click()`);
    await t.view('Treze');
    await t.press('Mover');
    await t.must('Novo local…');
    await t.until('o campo', `ui.top()?.querySelector('.place-form input')`);
    await t.run(`(() => {
      const field = ui.top().querySelector('input');
      field.value = 'Caixa N';
      field.dispatchEvent(new Event('input', { bubbles: true }));
    })()`);
    await t.must('Criar e mover');
    await t.until('a carta, ainda aberta, no local novo', `ui.viewed() === 'Treze' && ui.text(ui.top()).includes('Agora em Caixa N')`);
    expect('no banco', 'Treze 3 Caixa N', await t.bank('Treze'));
    await t.closeAll();

    await shelves();
    await t.menu('Caixa N', 'Ordenar locais');
    await inside('sem os lugares fixos', 'Caixa A, Caixa B, Caixa N');
    const step = async (label, wanted) => {
      expect(label, true, await t.press(label));
      await inside(label, wanted);
      expect('o foco segue o local', label, await t.run('document.activeElement.ariaLabel'));
    };
    await step('Subir Caixa N', 'Caixa A, Caixa N, Caixa B');
    await step('Subir Caixa N', 'Caixa N, Caixa A, Caixa B');
    expect('o primeiro não sobe', false, await t.press('Subir Caixa N'));
    const asked = await t.run('gate.asked');
    await t.press('Cancelar');
    await tiles('Caixa A, Caixa B, Caixa N');
    expect('cancelar não grava', asked, await t.run('gate.asked'));

    // Pela alça, com o dedo.
    await t.menu('Caixa N', 'Ordenar locais');
    const [x, from, to] = JSON.parse(await t.run(`JSON.stringify((() => {
      const boxes = [...ui.top().querySelectorAll('.grip')].map((one) => one.getBoundingClientRect());
      const middle = (box) => box.y + box.height / 2;
      return [boxes[2].x + boxes[2].width / 2, middle(boxes[2]), middle(boxes[0])];
    })())`));
    const touch = (type, y) => t.send('Input.dispatchTouchEvent', { type, touchPoints: y === undefined ? [] : [{ x, y }] });
    await touch('touchStart', from);
    for (let part = 1; part <= 6; part += 1) await touch('touchMove', from + ((to - from) * part) / 6);
    await touch('touchEnd');
    await t.sleep(200);
    await inside('arrastado', 'Caixa N, Caixa A, Caixa B');
    await t.shut();
    await t.must('Salvar');
    expect('um pedido só', 'reorder_locations', await t.waiting());
    expect('parado enquanto grava', false, await t.press('Descer Caixa N'));
    await t.release('perdida');
    await tiles('Caixa N, Caixa A, Caixa B');

    await t.menu('Caixa N', 'Ordenar locais');
    await t.press('Descer Caixa N');
    await t.must('Salvar');
    await t.release('falha');
    await says('Nada foi mudado');
    // Um local nasce por fora: a lista nova aparece, com a ordem escolhida, e nada se pede.
    await t.run(`places({ create_location: { name: 'Caixa M' } }).then((id) => { globalThis.box = id; })`);
    await t.must('Salvar');
    await says('Os locais mudaram');
    await inside('a lista nova', 'Caixa A, Caixa N, Caixa B, Caixa M');
    expect('nada pedido', '', await t.waiting());
    await t.press('Cancelar');
    await tiles('Caixa N, Caixa A, Caixa B, Caixa M');
    await t.run('places({ delete_location: { location: box } })');
    await tiles('Caixa N, Caixa A, Caixa B');

    await t.menu('Caixa N', 'Excluir local');
    await says('3 cartas ficam em "Sem local". Isto não tem desfazer.');
    await t.run(`change('Treze', 4)`);
    await t.must('Excluir');
    await says('4 cartas ficam');
    expect('nada pedido', '', await t.waiting());
    await t.must('Excluir');
    await t.release('falha');
    await says('Nada foi mudado');
    await t.must('Excluir');
    // Quem pediu sai da tela, e enquanto não há resposta nada mais se pede.
    await t.closeAll();
    await t.place('Caixa A');
    expect('a quantidade não sai', false, await t.sign('Um', 'Uma a mais'));
    await t.release('perdida');
    await t.until('a tela livre', `!ui.screen().includes('Lendo de novo') && !document.querySelector('.loading')`);
    expect('entrou: nada a avisar', false, await t.run('!!ui.top()'));
    expect('no banco', 'Treze 4 Sem local', await t.bank('Treze'));
    await t.run('gate.open()');
    await t.same('no fim', 'Caixa A');
  },
  'a janela de mover confere as cópias na hora de enviar': async (t) => {
    await t.view('Dez');
    expect('a janela', true, await t.press('Mover'));
    await t.sleep(400);
    // Muda por fora, e a página relê com a janela aberta.
    await t.run(`change('Dez', 6)`);
    await t.sleep(1000);
    await t.press('Caixa B');
    await t.sleep(500);
    expect('não moveu, e diz por quê', true, await t.run(`ui.text(ui.top()).includes('Quantas das 6') && ui.focused().startsWith('As cartas mudaram')`));
    expect('no banco', 'Dez 6 Caixa A', await t.bank('Dez'));
    await t.press('Caixa B');
    await t.settle();
    await t.closeAll();
    expect('o outro toque move as seis', 'Dez 6 Caixa B', await t.bank('Dez'));
  },
  'o desfazer de antes não leva o da mudança que está indo': async (t) => {
    await t.sign('Sete', 'Uma a mais');
    await t.settle();
    await t.shut();
    await t.sign('Sete', 'Uma a mais');
    await t.press('Desfazer');
    await t.settle();
    await t.sleep(500);
    await t.closeAll();
    expect('o banco', 'Sete 3 Caixa A', await t.bank('Sete'));
    expect('a barra', true, await t.run(`ui.bar().includes('para 3') && ui.bar().includes('Desfazer')`));
  },
  'a carta sem edição que se junta a outra de nome em outra caixa de letra continua aberta': async (t) => {
    await t.view('Oito');
    await moveTo(t, 'Caixa B');
    await t.settle();
    await t.sleep(500);
    expect('juntou', 3, await t.total('Oito', 'OITO'));
    expect('aberta', true, await t.run(`/^oito$/i.test(ui.viewed())`));
    expect('as três', '3', await t.run(`ui.top().querySelector('.line-steps input').value`));
    await t.closeAll();
  },
  'o número digitado vale para a carta em que se digitou': async (t) => {
    await t.view('Nove A');
    await t.run(`ui.type('9')`);
    const key = async (key, code) => {
      for (const type of ['keyDown', 'keyUp']) await t.send('Input.dispatchKeyEvent', { type, key, code: key, windowsVirtualKeyCode: code });
      await t.sleep(200);
    };
    await key('ArrowRight', 39);
    expect('a seta no campo não troca de carta', 'Nove A', await t.run('ui.viewed()'));
    // Passar com o dedo não tira o foco do campo.
    await t.run(`(() => {
      const stage = document.querySelector('.card-stage');
      const { left, top, width } = stage.getBoundingClientRect();
      const move = (type, x) => stage.dispatchEvent(new PointerEvent(type, { bubbles: true, isPrimary: true, pointerId: 1, pointerType: 'touch', clientX: left + x, clientY: top + 60 }));
      move('pointerdown', width * 0.8); move('pointermove', width * 0.5); move('pointermove', width * 0.1); move('pointerup', width * 0.1);
    })()`);
    await t.sleep(500);
    expect('passou', 'Nove B', await t.run('ui.viewed()'));
    await key('Tab', 9);
    await t.settle();
    await t.closeAll();
    expect('só a primeira', 'Nove A 9 Caixa A, Nove B 1 Caixa A', await t.bank('Nove A', 'Nove B'));
  },
};

/** O mesmo sorteio para a mesma semente. */
function dice(seed) {
  let state = seed >>> 0;
  return (sides) => {
    state = (Math.imul(state, 1_664_525) + 1_013_904_223) >>> 0;
    return Math.floor((state / 2 ** 32) * sides);
  };
}

/**
 * A conta das cópias pelo que a pessoa fez, e não pelo que a página pediu: cada toque num sinal é
 * uma cópia, e "Remover" leva as que a tela mostrava. Solta as gravações e confere cada uma.
 */
function ledger(t, start) {
  /** Os toques que a página aceitou e ainda não valeram: a linha, e um a mais ou a menos. */
  let taps = [];
  const failed = new Map();
  let removing = 0;
  /** O que havia antes da última que entrou, se não foi de quantidade: é a isto que o desfazer volta. */
  let past = null;
  let copies = start;
  const lines = async () => JSON.parse(await t.run('inBank()'));
  const sum = (lines) => lines.reduce((sum, [, copies]) => sum + copies, 0);
  return {
    tap: (key, by) => taps.push({ key, by }),
    remove: (count) => { removing = count; },
    copies: () => copies,
    async release(how) {
      const call = await t.run('gate.held[0]?.call');
      if (!call) return false;
      const [[what, args]] = Object.entries(JSON.parse(call).Collection);
      const before = await lines();
      const id = args.card ?? '';
      let by = 0;
      if (what === 'set_quantity') {
        const wanted = args.quantity - before.find((line) => line[3] === id)[1];
        const mine = taps.filter(({ key }) => key === id);
        // O pedido leva os toques até ali, na ordem, e a que falhou e se repetiu, se é o caso.
        const upTo = (count) => mine.slice(0, count).reduce((sum, tap) => sum + tap.by, 0);
        const counts = mine.map((_, at) => at + 1);
        const again = failed.get(id);
        let count = counts.find((count) => upTo(count) === wanted);
        if (count === undefined && again !== undefined) count = [0, ...counts].find((count) => upTo(count) + again === wanted);
        expect(`${call}: a mudança é a dos toques`, true, count !== undefined);
        const used = mine.slice(0, count);
        by = wanted;
        failed.delete(id);
        // As seguintes da mesma linha caem com a que falha.
        const gone = how === 'falha' ? mine : used;
        taps = taps.filter((tap) => !gone.includes(tap));
        if (how === 'falha') failed.set(id, by);
      }
      if (what === 'remove_cards') {
        const leaving = before.filter((line) => args.cards.includes(line[3]));
        expect(`${what}: as que a tela mostrava`, removing, sum(leaving));
        by = -removing;
      }
      await t.run(`gate.let('${how}')`);
      const now = await lines();
      const after = sum(now);
      const plain = (lines) => lines.map((line) => line.slice(0, 3).join(' ')).sort().join(', ');
      if (what === 'restore' && past && how !== 'falha') expect('o desfazer volta ao que era', plain(past), plain(now));
      if (how !== 'falha') past = ['set_quantity', 'restore'].includes(what) ? null : before;
      if (how === 'falha') by = 0;
      // Só o banco sabe quantas o desfazer devolve.
      if (what === 'restore') by = after - copies;
      copies += by;
      expect(`${what} (${how}): as cópias de todos os locais`, copies, after);
      return what;
    },
  };
}

/** Toques sorteados, sem esperar as respostas, que se soltam, se perdem ou falham à sorte. */
async function draw(t, seed) {
  const roll = dice(seed);
  const pick = (list) => list[roll(list.length)];
  const story = [];
  const counted = {};
  const places = ['Caixa A', 'Caixa B', 'Sem local', 'Toda a coleção'];
  let place = 'Caixa A';
  const book = ledger(t, await t.total());
  const release = async (how) => {
    const what = await book.release(how);
    if (what) story.push(`  ${what}: ${how}`);
    if (what) counted[`${what} ${how}`] = (counted[`${what} ${how}`] ?? 0) + 1;
    await sleep(what ? 50 + roll(300) : 0);
    return what;
  };
  /** Um toque, e se a página o aceitou. */
  const act = async (text, run) => {
    const done = await run();
    if (done) story.push(text);
    if (done) counted[text.split(':')[0]] = (counted[text.split(':')[0]] ?? 0) + 1;
    return done;
  };
  try {
    await t.shut();
    for (let step = 0; step < STEPS; step += 1) {
      const names = await t.run(`[...document.querySelectorAll('.line .card-name')].map(ui.text).join('|')`);
      const name = pick(names.split('|'));
      const label = pick(['Uma a mais', 'Uma a mais', 'Uma a menos']);
      const by = label === 'Uma a mais' ? 1 : -1;
      const isIn = await t.run('!!ui.top()');
      const what = roll(12);
      if (what < 3 && name && !isIn) {
        const key = await t.run(`ui.key('${name}')`);
        if (await act(`${label}: ${name}`, () => t.sign(name, label))) book.tap(key, by);
      } else if (what < 6 && name && !isIn) {
        await act(`abre: ${name}`, () => t.run(`ui.view('${name}')`));
        await sleep(300);
      } else if (what < 6 && isIn) {
        // Duas cartas podem ter toques à espera ao mesmo tempo: o toque é da que está aberta.
        const shown = await t.run('ui.shown()');
        const key = JSON.parse(await t.run('inBank()')).find(([name, , where]) => `${name}, ${where}` === shown)?.[3];
        if (await act(`${label}: ${shown}, na ampliada`, () => t.press(label))) {
          expect('a carta aberta está no banco', true, key !== undefined);
          book.tap(key, by);
        }
      } else if (what < 8) {
        const to = pick(places.slice(0, 3));
        const count = pick(['', '1', '1']);
        await act(`mover: ${count || 'todas'} para ${to}`, () => moveTo(t, to, count));
        await t.run(`ui.top()?.querySelector('.places') && ui.press('Cancelar')`);
        await sleep(300);
      } else if (what === 8) {
        const amount = await t.run('ui.amount()');
        if (await act(`remover: ${amount}`, () => t.press('Remover'))) book.remove(amount);
        await sleep(300);
      } else if (what === 9) {
        await act('desfazer:', () => t.press('Desfazer'));
      } else if (what === 10 && !isIn) {
        if (await act('seleciona:', () => t.press('Selecionar várias'))) await t.press('Todas');
      } else if (!(await act('repete:', () => t.press('Tentar de novo')))) {
        await t.closeAll();
      }
      if (roll(4) > 0) await release(pick(['ok', 'ok', 'ok', 'falha', 'perdida']));
      if (roll(8) === 0) {
        await t.closeAll();
        place = pick(places);
        await act(`vai: ${place}`, async () => (await t.place(place), true));
      }
    }
    for (let calm = 0; calm < 3;) {
      calm = (await release('ok')) ? 0 : calm + 1;
      await sleep(300);
    }
    await t.closeAll();
    await sleep(1000);
    await t.same('no fim', place);
    expect('as cópias', book.copies(), await t.total());
    expect('a página parou', false, await t.run(`ui.screen().includes('Gravando…')`));
  } catch (error) {
    error.message += `\n    ${story.join('\n    ')}`;
    throw error;
  }
  return Object.entries(counted).map(([what, times]) => `${times} ${what}`).join(', ');
}

/** Poucas linhas de muitas cópias, e pares que se juntam ao mudar de local. */
const DRAWN = [['Um', 6, 1], ['Dois', 5, 1], ['DOIS', 4, 2], ['Tres', 3, 1], ['Tres', 5, 2], ['Quatro', 1, 1], ['Cinco', 8, 2]];

try {
  await withChrome(dist, async (browser, origin) => {
    const t = await enter(browser, origin, backup('casos', CARDS));
    await t.place('Caixa A');
    for (const [name, prove] of chosen.length ? [] : Object.entries(cases)) {
      try {
        await prove(t);
        console.log(`passou ${name}`);
      } catch (error) {
        console.log(`FALHOU ${name}\n  ${error.message}`);
        failures.push(name);
        await t.settle();
        await t.closeAll();
        await t.place('Caixa A').catch(() => {});
      }
    }
  });
  for (const seed of failures.length ? [] : seeds) {
    await withChrome(dist, async (browser, origin) => {
      const t = await enter(browser, origin, backup(`sorteio-${seed}`, DRAWN));
      await t.place('Caixa A');
      try {
        console.log(`passou o sorteio ${seed}: ${await draw(t, seed)}`);
      } catch (error) {
        throw new Error(`sorteio ${seed}: ${error.message}`);
      }
    });
  }
  if (failures.length) throw new Error(`${failures.length} casos`);
  if (errors.length) throw new Error(`erros no console: ${errors.join('; ')}`);
} catch (error) {
  console.log(`FALHOU ${error.message}`);
  process.exitCode = 1;
}
