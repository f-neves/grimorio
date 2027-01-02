// Mudanças da coleção feitas ao mesmo tempo, com o banco de verdade e as respostas dele seguradas
// por aqui: as gravações passam por `gate`, que diz quando cada uma vai e como volta.
//
// node tools/ci/collection-race.mjs <dist> [sementes ou pedaços do nome de um caso]
// node tools/ci/collection-race.mjs <dist> parte=<nome>    só os grupos dela (collection-parts.mjs)
//
// Primeiro um roteiro por caso, e depois sequências sorteadas de toques. A cada passo a conta é a
// do banco: cada linha, com o local e o número. A semente repete um sorteio, sem os roteiros, e o
// nome, um roteiro, sem os sorteios.
import { existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { errorIn, openTab, sleep, withChrome } from './chrome.mjs';
import { DRAWS, groupsOf } from './collection-parts.mjs';

const SCHEMA = new URL('../../crates/grimorio-store/tests/backup-antigo/esquema.sql', import.meta.url);
const [dist = 'dist', ...options] = process.argv.slice(2);
const onlyPart = options.find((one) => one.startsWith('parte='))?.slice('parte='.length);
const chosen = options.filter((one) => !one.startsWith('parte='));
// No CI, sempre os mesmos sorteios: um achado novo não pode parar o PR de outro assunto.
const wanted = chosen.filter((one) => Number.isNaN(Number(one)));
const seeds = chosen.length ? chosen.filter((one) => !wanted.includes(one)).map(Number) : [22, 104, 105, 205];
const STEPS = 100;
/** O máximo que se escreve num campo de quantidade. */
const MOST = 9999;

const work = mkdtempSync(join(tmpdir(), 'corrida-'));
process.on('exit', () => rmSync(work, { recursive: true, force: true }));

/** Um backup com estas linhas: nome, cópias, local e, se houver, a edição. Sem ela, nada se pede à internet. */
function backup(name, lines) {
  const file = join(work, `mtgdecks-backup-${name}.db`);
  const db = new DatabaseSync(file);
  db.exec(readFileSync(SCHEMA, 'utf8'));
  db.exec(`PRAGMA user_version = 31;
    INSERT INTO locations (id, name, created_at, sort_order) VALUES (1, 'Caixa A', 1, 0), (2, 'Caixa B', 2, 1);`);
  const put = db.prepare(`INSERT INTO collection (name, match_key, edition_status, quantity, added_at, location_id, scryfall_id)
    VALUES (?, ?, ?, ?, ?, ?, ?)`);
  lines.forEach(([name, copies, place, print = null], at) => put.run(name, `${name.toLowerCase()} ${place}`, print ? 'defined' : 'pending', copies, at + 1, place, print));
  db.close();
  return file;
}

/** Roda na página. */
function page() {
  const { postMessage } = Worker.prototype;
  const WRITE = /^\{"Collection":\{"(add_card|set_quantity|move_cards|move_copies|remove_cards|restore|edit_cards|edit_copies|tag_cards|set_proxy|set_for_trade|(?:create|rename|reorder|delete)_locations?)"|^\{"Imports":\{"import_csv"/;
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
    /** Quantas das próximas leituras de cartas falham. */
    blind: 0,
    /** Quantas linhas vêm em cada parte de uma leitura. Zero: o que a página pediu. */
    most: 0,
    /** Conta à página que o banco está assim, como o worker conta. */
    tell: (status) => hear({ data: JSON.stringify({ Status: status }) }),
    /** As partes seguintes, que esperam por aqui. */
    parts: [],
    /** A conferência da fila, a única que lê a coleção inteira, espera em `looks`? */
    holdsLooks: false,
    looks: [],
    look() {
      gate.holdsLooks = false;
      while (gate.looks.length) gate.looks.shift()();
    },
    part: () => gate.parts.shift()?.(),
    stalls: '',
    stalled: [],
    free() {
      gate.stalls = '';
      while (gate.stalled.length) gate.stalled.shift()();
    },
    /** Solta a primeira: "ok", "perdida" (entra, e a resposta não volta), "falha" (não entra) ou
     * "cai" (não entra, e não se sabe), "cega" (entra, a resposta não volta, e a leitura que a confere falha). */
    let(how = 'ok') {
      if (how === 'cega') gate.blind = 1;
      gate.held.shift()?.(how);
    },
    open() {
      gate.isShut = false;
      gate.most = 0;
      while (gate.held.length) gate.let();
      while (gate.parts.length) gate.part();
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
    if (call.startsWith('{"Parts":{"begin"')) gate.began = call;
    if (gate.blind && call.startsWith('{"Parts":{"begin"')) {
      gate.blind -= 1;
      setTimeout(() => answer(id, '{"Err":{"Failed":"leitura negada pela prova"}}'));
      return undefined;
    }
    if (gate.holdsLooks && call.startsWith('{"Parts":{"begin"') && call.includes('"Everywhere"')) {
      gate.looks.push(() => postMessage.apply(this, args));
      return undefined;
    }
    // A leitura que não responde: a que começa assim espera, até o `free`.
    if (gate.stalls && call.startsWith(gate.stalls)) {
      gate.stalled.push(() => postMessage.apply(this, args));
      return undefined;
    }
    // A leitura dos locais que não vem.
    if (gate.noShelves && call.startsWith('{"Collection":{"shelves"')) {
      setTimeout(() => answer(id, '{"Err":{"Failed":"leitura negada pela prova"}}'));
      return undefined;
    }
    if (gate.most && /^\{"Parts":\{"(begin|next)"/.test(call)) {
      const some = [[id, call.replace(/"most":\d+/, `"most":${gate.most}`)], ...args.slice(1)];
      if (call.startsWith('{"Parts":{"begin"')) return postMessage.apply(this, some);
      gate.parts.push(() => postMessage.apply(this, some));
      return undefined;
    }
    if (!WRITE.test(call)) return postMessage.apply(this, args);
    gate.asked += 1;
    const go = (how) => {
      if (how === 'falha') return answer(id, '{"Err":"NoSpace"}');
      if (how === 'cai') return answer(id, '{"Err":"Interrupted"}');
      if (how === 'perdida' || how === 'cega') lost.add(id);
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
  // Quantas vezes a página disse que nada foi mudado, e quantas eram no último toque: daqui de fora
  // não se sabe se a recusa que chegou com a resposta do toque veio antes ou depois dele.
  const { error } = console;
  let refusals = 0;
  console.error = (...args) => {
    if (args.join(' ').includes(': Nada foi mudado')) refusals += 1;
    error.apply(console, args);
  };
  globalThis.ui = {
    refusals: () => refusals,
    atTap: 0,
    text,
    top,
    /** Sem o ponto dos milhares. */
    bar: () => text((top() ?? document).querySelector('.undo-bar')).replace(/(?<=\d)\.(?=\d{3})/g, ''),
    screen: () => text(document.querySelector('main')),
    line: (name) => all('.line').find((line) => text(line.querySelector('.card-name')) === name),
    /** O botão, onde o dedo alcança: com uma janela aberta, só os dela. */
    find: (label) => [...(top() ?? document).querySelectorAll('button, a')]
      .find((one) => (text(one) === label || one.ariaLabel === label) && one.checkVisibility()),
    /** Quantas cópias a tela diz que "Remover" leva: as da carta aberta, ou as marcadas. */
    amount: () => {
      const field = top()?.querySelector('.line-steps input');
      const words = field?.value ?? text(document.querySelector('.pick-bar [role=status]'));
      return (words.replaceAll('.', '').match(/\d+/g) ?? []).reduce((sum, one) => sum + Number(one), 0);
    },
    key: (name) => ui.line(name)?.dataset.key,
    isOn: (label) => !!isOn(ui.find(label)),
    /** Toca, se o botão está lá e não está parado. */
    press: (label) => {
      const one = ui.find(label);
      if (!isOn(one)) return false;
      ui.atTap = refusals;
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
        // A lista que acabou de abrir ainda se mede, e se desenha de novo.
        for (let left = 10; left && !signs().length; left -= 1) {
          ui.line(name)?.querySelector('button.card-quantity')?.click();
          await frame();
        }
      }
      const one = signs().find((one) => one.ariaLabel === label);
      if (!isOn(one)) return false;
      ui.atTap = refusals;
      one.click();
      return true;
    },
    type: (count) => {
      const field = top().querySelector('.line-steps input');
      field.focus();
      field.select();
      document.execCommand('insertText', false, count);
    },
    /** O campo da carta aberta ou, sem ela, o desta linha. */
    field: (name) => (top() ?? ui.line(name))?.querySelector('.line-steps input'),
    /** Escreve onde o foco está, um algarismo por vez, como o teclado. */
    write: (text) => document.execCommand('insertText', false, text),
    /** Abre o campo da linha e escreve por cima do número. */
    writeIn: async (name, text) => {
      const frame = () => new Promise(requestAnimationFrame);
      document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
      await frame();
      ui.line(name)?.querySelector('button.card-quantity')?.click();
      for (let left = 10; left && !ui.field(name); left -= 1) await frame();
      const field = ui.field(name);
      if (!field) return false;
      field.focus();
      field.select();
      return ui.write(text);
    },
    /** Escreve mais, no fim do que há no campo. */
    more: (text, name) => {
      const field = ui.field(name);
      if (!field) return false;
      field.focus();
      field.setSelectionRange(field.value.length, field.value.length);
      return ui.write(text);
    },
    /** O que se escreve, se ainda não se gravou nem se largou. */
    writing: () => document.querySelector('.line-steps input[data-keeps-focus]')?.value ?? null,
    /** O toque fora de tudo. */
    outside: () => {
      document.querySelector('h1').dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
      document.activeElement.blur();
    },
    /** Muda a busca da lista sem toque nem foco, como a ficha que chega muda a lista. */
    search: (words) => {
      const field = document.querySelector('main input[type=search]');
      field.value = words;
      field.dispatchEvent(new Event('input', { bubbles: true }));
    },
    viewed: () => text(document.querySelector('.card-steps [role=status]')).split(',')[0],
    /** A carta aberta e o local que ela diz: é o que a distingue no banco. */
    shown: () => `${ui.viewed()}, ${text(top()?.querySelector('.card-change .deck-hint')).match(/[Ee]m (Caixa [AB])/)?.[1] ?? 'Sem local'}`,
    names: (selector) => all(selector).map(text).join(', '),
    focused: () => text(document.activeElement),
    /** O número da carta aberta. */
    count: () => Number(top()?.querySelector('.line-steps input')?.value),
    /** As linhas da tela, com a quantidade de cada uma. */
    lines: () => all('.line').map((line) =>
      `${text(line.querySelector('.card-name'))} ${line.querySelector('.line-steps input')?.value ?? text(line.querySelector('.card-quantity'))}`).sort().join(' | '),
    /** As mesmas, pela chave e com o local, que só a lista de toda a coleção diz. */
    keyed: () => all('.line').map((line) => [line.dataset.key,
      line.querySelector('.line-steps input')?.value ?? text(line.querySelector('.card-quantity')),
      text(line.querySelector('.line-place'))].join(' ').trim()).sort().join(' | '),
    /** Toca na linha desta carta com este número. */
    touch: (name, copies) => {
      const line = all('.line').find((line) => text(line.querySelector('.card-name')) === name && text(line.querySelector('.card-quantity')) === String(copies));
      const one = line?.querySelector('.card-open');
      if (!one) return false;
      one.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
      one.dispatchEvent(new MouseEvent('click', { bubbles: true, detail: 1 }));
      return true;
    },
    /** A página espera uma resposta, ou relê? */
    isBusy: () => /Gravando…|Lendo de novo…/.test(document.body.textContent),
  };
  const reopen = () => {
    for (const Status of ['Opening', 'Ready']) hear({ data: JSON.stringify({ Status }) });
  };
  /** Outra aba fica com o banco, muda estas linhas, por chave, e o devolve. `tap` é o toque que vem
   * junto com ele, antes de qualquer leitura. */
  globalThis.takeOver = async (lines, tap) => {
    hear({ data: JSON.stringify({ Status: { InOtherTab: 'NotAsked' } }) });
    for (const [card, quantity] of lines) await ask({ Collection: { set_quantity: { card, quantity } } });
    for (const Status of ['Opening', 'Ready']) hear({ data: JSON.stringify({ Status }) });
    tap?.();
  };
  /** Outra aba fica com o banco, até o `back`. */
  globalThis.lend = () => hear({ data: JSON.stringify({ Status: { InOtherTab: 'NotAsked' } }) });
  globalThis.back = () => { for (const Status of ['Opening', 'Ready']) hear({ data: JSON.stringify({ Status }) }); };
  /** Muda uma linha sem a página pedir, e avisa a página de que o banco reabriu. Com `isQuiet`, não
   * avisa: a página ainda mostra o de antes. */
  globalThis.change = async (name, quantity, isQuiet) => {
    const line = JSON.parse(await inBank()).find((line) => line[0] === name);
    await ask({ Collection: { set_quantity: { card: line[3], quantity } } });
    if (!isQuiet) reopen();
  };
  /** O mesmo, com os locais. */
  globalThis.places = async (call, isQuiet) => {
    const { Ok } = await ask({ Collection: call });
    if (!isQuiet) reopen();
    return Ok?.id;
  };
  /** O que as cartas são, no banco: nome, cópias, local e tudo o que não é o comum. */
  globalThis.looks = async () => JSON.stringify((await everything()).cards.map((card) => [
    card.name, card.quantity, card.place, card.condition, card.finish, card.proxy && 'proxy', card.for_trade && 'troca',
    card.printing && `${card.printing.set_code} ${card.printing.collector_number}`, ...(card.tags ?? []),
  ].filter((part) => part && !['NearMint', 'Nonfoil'].includes(part)).join(' ')));
  /** As linhas do banco, de todos os locais: nome, cópias, local e chave. */
  globalThis.inBank = async () => JSON.stringify((await everything()).cards.map(({ id, name, quantity, place }) => [name, quantity, place, id]));
  const everything = async () => {
    const reply = await ask({ Parts: { begin: { read: (next += 1), place: 'Everywhere', most: 5000 } } });
    if (!reply.Ok || reply.Ok.has_more) throw new Error(`leitura: ${JSON.stringify(reply).slice(0, 300)}`);
    const { Ok: shelves } = await ask({ Collection: { shelves: {} } });
    const names = new Map(shelves.locations.map(({ id, name }) => [id, name]));
    return { cards: reply.Ok.cards.map((card) => ({ ...card, place: names.get(card.location) ?? 'Sem local' })) };
  };
}

const failures = [];
const errors = [];
/** Quantas vezes a página disse que algo não deu certo. */
let told = 0;
/** E quantas delas foi por a linha não estar mais como estava, ou não se poder conferir. */
let refused = 0;
/** O pedaço da busca de cartas não chega, por ordem do caso. */
let isCut = false;

async function enter(browser, origin, file) {
  browser.listen((message) => {
    const error = errorIn(message);
    if (/Não consegui/.test(error)) told += 1;
    if (/: Nada foi mudado/.test(error)) refused += 1;
    // As falhas pedidas daqui também vão para o console.
    if (error && !/Não consegui|scryfall/.test(error) && !(isCut && /Failed to fetch|split-(deck|edit|data)/.test(error))) errors.push(error);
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
      // As partes da leitura também esperam por aqui.
      await until(name, `(gate.part(), ${isThere} && !document.querySelector('.loading'))`);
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
    /** O Enter do teclado, no que tem o foco. */
    async enter() {
      await send('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13, text: '\r' });
      await send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13 });
      await quiet();
    },
    /** Desce uma tecla, ou a repete, sem a soltar. */
    async hold(key, code, autoRepeat = false) {
      await send('Input.dispatchKeyEvent', { type: 'keyDown', key, code: key, windowsVirtualKeyCode: code, autoRepeat, ...(key === 'Enter' && { text: '\r' }) });
    },
    async escape() {
      for (const type of ['keyDown', 'keyUp']) await send('Input.dispatchKeyEvent', { type, key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
      await quiet();
    },
    /** Toca com o dedo no meio deste elemento. Com `types`, só desce ou só solta. */
    async touch(one, types = ['mousePressed', 'mouseReleased']) {
      const at = JSON.parse(await run(`(() => { const box = ${one}.getBoundingClientRect(); return JSON.stringify([box.x + box.width / 2, box.y + box.height / 2]); })()`));
      const where = { x: at[0], y: at[1], button: 'left', clickCount: 1 };
      for (const type of types) await send('Input.dispatchMouseEvent', { type, ...where });
      await quiet();
    },
    /** Solta a primeira que está presa, depois que ela chega. */
    async release(how = 'ok') {
      await until('uma gravação presa', 'gate.held.length');
      await run(`gate.let('${how}')`);
      await sleep(400);
    },
    /** Outra aba de verdade fica com o banco, faz estes pedidos e fecha. */
    async elsewhere(...calls) {
      const other = await openTab(browser, `${origin}/colecao`, `(${page})();`);
      await other.until('o aviso de outra aba', `document.querySelector('[data-other-tab] button')`);
      await other.run(`document.querySelector('[data-other-tab] button').click()`);
      await other.until('o banco na outra aba', `document.querySelector('.deck-tile')`);
      for (const call of calls) await other.send('Runtime.evaluate', { expression: `places(${JSON.stringify(call)}, true)`, awaitPromise: true });
      await other.send('Page.close').catch(() => {});
      await until('o banco de volta', `!document.querySelector('[data-other-tab]')`, 20_000);
      await sleep(800);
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
    /** A chave da linha com este nome neste local. */
    async key(name, place) {
      return JSON.parse(await run('inBank()')).find((line) => line[0] === name && line[2] === place)?.[3];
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
        await run(`(ui.find('Fechar') ?? ui.find('Cancelar') ?? ui.find('Voltar'))?.click()`);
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
    /** O mesmo, com as marcas, a edição e as etiquetas. */
    async looks(...names) {
      const lines = JSON.parse(await run('looks()'));
      return lines.filter((line) => names.some((name) => line.startsWith(`${name} `))).sort().join(', ');
    },
    async total(...names) {
      const lines = JSON.parse(await run('inBank()'));
      return lines.filter(([name]) => !names.length || names.includes(name)).reduce((sum, [, copies]) => sum + copies, 0);
    },
    /** A tela diz o mesmo que o banco? Pela chave de cada linha, com o número e o local. */
    async same(what, place) {
      const lines = JSON.parse(await run('inBank()'));
      const isAll = place === 'Toda a coleção';
      const here = lines.filter((line) => isAll || line[2] === place);
      const plain = ([, copies, where, key]) => `${key} ${copies} ${isAll && where !== 'Sem local' ? where : ''}`.trim();
      expect(`${what}: a tela é o banco`, here.map(plain).sort().join(' | '), await run('ui.keyed()'));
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
/** As dos outros casos, para todas caberem na tela de uma vez. */
const MORE = [
  ['Onze', 3, 1], ['Quinze', 2, 1], ['Quinze', 3, 2], ['Dezesseis', 3, 1], ['Dezessete', 2, 1], ['Dezessete', 3, null],
  ['Dezoito', 1, 1], ['Dezenove A', 1, 1], ['Dezenove B', 1, 1], ['Vinte A', 1, 1], ['Vinte B', 1, 1],
  ['Trinta', 2, 1], ['Trinta', 3, 2], ['Quarenta', 3, 1],
];

const LAST = [
  ['Quarenta', 3, 1], ['Cinquenta', 4, 1], ['Cinquenta', 1, 2], ['Sessenta A', 1, 1], ['Sessenta B', 1, 1],
  ['Setenta A', 1, 1], ['Setenta B', 1, 1], ['Oitenta', 1, 1], ['Noventa', 90, 1],
  ['Cem A', 1, 1], ['Cem B', 1, 1], ['Cem C', 1, 1],
];

/** Escolhe quantas cópias vão, na janela de mover. */
const part = (count) => `(() => {
  const field = ui.top().querySelector('.stepper input');
  // A carta de uma cópia só, e várias cartas, não têm quantas escolher.
  if (!field) return;
  field.value = '${count}';
  field.dispatchEvent(new Event('input', { bubbles: true }));
})()`;
const moveTo = async (t, place, count, tell) => {
  if (!(await t.press('Mover'))) return false;
  await t.sleep(400);
  const most = Number(await t.run(`ui.top().querySelector('.stepper input')?.value`));
  if (count) await t.run(part(count));
  const done = await t.press(place);
  if (done) tell?.(most);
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
    await t.run(`places({ create_location: { name: 'Caixa M' } }, true).then((id) => { globalThis.box = id; })`);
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
    await t.run(`change('Treze', 4, true)`);
    await t.must('Excluir');
    await says('4 cartas ficam');
    expect('nada pedido', '', await t.waiting());
    await t.must('Excluir');
    await t.release('falha');
    await says('Nada foi mudado');
    await t.must('Excluir');
    // Quem pediu sai da tela, e enquanto não há resposta nada mais se pede.
    await t.until('o banco demora: dá para sair', `ui.press('Voltar')`, 15_000);
    await t.until('fechou', '!ui.top()');
    await t.place('Caixa A');
    expect('a quantidade não sai', false, await t.sign('Um', 'Uma a mais'));
    await t.release('perdida');
    await t.until('a tela livre', `!ui.screen().includes('Lendo de novo') && !document.querySelector('.loading')`);
    expect('entrou: nada a avisar', false, await t.run('!!ui.top()'));
    expect('no banco', 'Treze 4 Sem local', await t.bank('Treze'));
    await t.run('gate.open()');
    await t.same('no fim', 'Caixa A');
  },
  'a janela de mover fecha quando o banco sai e volta, e a página diz': async (t) => {
    await t.view('Dez');
    expect('a janela', true, await t.press('Mover'));
    await t.sleep(400);
    await t.run(`change('Dez', 6)`);
    await t.sleep(1000);
    expect('fechou, e a carta fica', 'Dez', await t.run(`ui.top().querySelector('.places') ? 'mover' : ui.viewed()`));
    expect('diz', true, await t.run(`ui.text(ui.top()).includes('A coleção pode ter mudado: abra de novo')`));
    expect('nada saiu', 'Dez 6 Caixa A', await t.bank('Dez'));
    await moveTo(t, 'Caixa B');
    await t.settle();
    await t.closeAll();
    await t.closeAll();
    expect('aberta de novo, move as seis', 'Dez 6 Caixa B', await t.bank('Dez'));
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
  'o número digitado não passa para a outra carta, nem se grava': async (t) => {
    await t.view('Nove A');
    const before = refused;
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
    await t.closeAll();
    expect('diz', 1, refused - before);
    expect('nenhuma', 'Nove A 1 Caixa A, Nove B 1 Caixa A', await t.bank('Nove A', 'Nove B'));
  },
};

const later = {
  'a falha que se repete espera a mudança em curso, e confere antes de gravar': async (t) => {
    await t.place('Toda a coleção');
    await t.until('a linha', `ui.touch('Quinze', 3)`);
    await t.sleep(500);
    await t.shut();
    await t.must('Uma a mais');
    await t.release('falha');
    for (let step = 0; step < 60 && (await t.run('ui.shown()')) !== 'Quinze, Caixa A'; step += 1) {
      await t.run(`dispatchEvent(new KeyboardEvent('keydown', { key: ${step < 30} ? 'ArrowRight' : 'ArrowLeft', bubbles: true }))`);
      await t.sleep(60);
    }
    expect('a outra', 'Quinze, Caixa A', await t.run('ui.shown()'));
    expect('mover saiu', true, await moveTo(t, 'Caixa B'));
    await t.run(`ui.press('Fechar')`);
    await t.until('a falha', `ui.find('Tentar de novo')`);
    const before = told;
    await t.must('Tentar de novo');
    expect('uma por vez', 1, await t.run('gate.held.length'));
    await t.release('cega');
    await t.sleep(1200);
    await t.settle();
    await t.sleep(500);
    expect('as cinco, sem o número velho por cima', 'Quinze 5 Caixa B', await t.bank('Quinze'));
    expect('diz por que não repetiu', true, told > before + 1 && (await t.run('ui.text(ui.top())')).includes('mudaram'));
    await t.closeAll();
    await t.same('no fim', 'Toda a coleção');
    await t.place('Caixa A');
  },
  'a falha que se repete depois de o banco mudar por fora não grava o número velho': async (t) => {
    await t.shut();
    await t.sign('Dezoito', 'Uma a mais');
    await t.release('falha');
    await t.run('gate.open()');
    await t.run(`change('Dezoito', 7)`);
    await t.sleep(1000);
    await t.must('Tentar de novo');
    await t.settle();
    expect('o de fora fica', 'Dezoito 7 Caixa A', await t.bank('Dezoito'));
    expect('diz por quê', true, (await t.run('ui.text(ui.top())')).includes('mudaram'));
    await t.closeAll();
    await t.same('no fim', 'Caixa A');
  },
  'a falha que se repete sem poder conferir não grava, e pode ser repetida': async (t) => {
    await t.shut();
    await t.sign('Onze', 'Uma a mais');
    await t.release('falha');
    await t.run('gate.open()');
    await t.run('gate.blind = 1');
    await t.must('Tentar de novo');
    await t.sleep(600);
    expect('não gravou', 'Onze 3 Caixa A', await t.bank('Onze'));
    await t.must('Tentar de novo');
    await t.settle();
    expect('agora sim', 'Onze 4 Caixa A', await t.bank('Onze'));
    await t.closeAll();
    await t.same('no fim', 'Caixa A');
  },
  'a ampliada que mudou de local não fica com o número velho': async (t) => {
    await t.view('Dezesseis');
    await moveTo(t, 'Caixa B');
    await t.settle();
    await t.shut();
    await t.must('Uma a mais');
    await t.release('cega');
    await t.settle();
    await t.until('a página parada', '!ui.isBusy()');
    await t.run(`ui.shown().startsWith('Dezesseis') && ui.press('Uma a menos')`);
    await t.settle();
    await t.closeAll();
    expect('uma a mais, uma a menos', 'Dezesseis 3 Caixa B', await t.bank('Dezesseis'));
  },
  'desfazer o segundo movimento volta à linha do primeiro': async (t) => {
    await t.view('Dezessete');
    await moveTo(t, 'Caixa B');
    await t.settle();
    await moveTo(t, 'Sem local');
    await t.settle();
    expect('juntou', 5, await t.run('ui.count()'));
    await t.must('Desfazer');
    await t.settle();
    await t.sleep(500);
    expect('a linha', 'Dezessete, Caixa B', await t.run('ui.shown()'));
    expect('o número', 2, await t.run('ui.count()'));
    await t.must('Uma a mais');
    await t.settle();
    await t.closeAll();
    expect('mudou a que se vê', 'Dezessete 3 Caixa B, Dezessete 3 Sem local', await t.bank('Dezessete'));
  },
  'a conferência que consegue ler solta os botões': async (t) => {
    await t.shut();
    await t.sign('Dezenove A', 'Uma a mais');
    await t.sign('Dezenove B', 'Uma a mais');
    await t.run('gate.let("cega"); gate.blind = 2;');
    await t.sleep(1000);
    await t.release('perdida');
    await t.settle();
    await t.closeAll();
    await t.sleep(500);
    expect('parou de ler', false, await t.run('ui.isBusy()'));
    expect('outro toque', true, await t.sign('Dezenove A', 'Uma a mais'));
    await t.settle();
    expect('os três', 'Dezenove A 3 Caixa A, Dezenove B 2 Caixa A', await t.bank('Dezenove A', 'Dezenove B'));
    await t.same('no fim', 'Caixa A');
  },
  'sair e voltar não perde o desfazer do último toque': async (t) => {
    // Com a página recém-aberta, a lista ainda não se desenhou.
    await t.until('a linha', `ui.line('Vinte A')`);
    await t.shut();
    await t.sign('Vinte A', 'Uma a mais');
    await t.sign('Vinte B', 'Uma a mais');
    await t.place('Caixa B');
    await t.place('Caixa A');
    await t.sign('Vinte B', 'Uma a mais');
    await t.settle();
    await t.sleep(300);
    expect('a barra', true, await t.run(`ui.bar().includes('Vinte B') && ui.bar().includes('Desfazer')`));
    await t.must('Desfazer');
    await t.settle();
    expect('desfez os dois', 'Vinte A 2 Caixa A, Vinte B 1 Caixa A', await t.bank('Vinte A', 'Vinte B'));
    await t.same('no fim', 'Caixa A');
  },
  'a marcada que muda de número sai da seleção': async (t) => {
    await t.place('Toda a coleção');
    await t.until('a linha', `ui.touch('Trinta', 2)`);
    await t.sleep(500);
    await t.shut();
    await moveTo(t, 'Caixa B');
    await t.press('Fechar');
    await t.sleep(400);
    await t.press('Selecionar várias');
    await t.run(`ui.touch('Trinta', 3)`);
    await t.run(`ui.touch('Quarenta', 3)`);
    await t.sleep(200);
    expect('marcadas', 6, await t.run('ui.amount()'));
    await t.settle();
    await t.sleep(300);
    expect('ficou a que não mudou', 3, await t.run('ui.amount()'));
    expect('remover', true, await t.press('Remover'));
    await t.settle();
    await t.closeAll();
    expect('só a que a barra dizia', 'Trinta 5 Caixa B', await t.bank('Trinta', 'Quarenta'));
    await t.same('no fim', 'Toda a coleção');
    await t.place('Caixa A');
  },
};

/** O banco que sai e volta, e as leituras que demoram. */
const last = {
  'a aba que retoma o banco não remove o que ainda não releu': async (t) => {
    await t.place('Toda a coleção');
    await t.until('a lista', `ui.press('Selecionar várias')`);
    await t.until('a linha', `ui.touch('Quarenta', 3)`);
    await t.sleep(200);
    expect('marcadas', 3, await t.run('ui.amount()'));
    await t.run(`takeOver([['${await t.key('Quarenta', 'Caixa A')}', 7]], () => ui.press('Remover'))`);
    await t.sleep(1200);
    expect('as sete ficam', 'Quarenta 7 Caixa A', await t.bank('Quarenta'));
    expect('ela saiu da seleção', 0, await t.run('ui.amount()'));
    await t.closeAll();
    await t.same('no fim', 'Toda a coleção');
    await t.place('Caixa A');
  },
  'a aba que retoma o banco não move sobre as contas velhas': async (t) => {
    await t.view('Cinquenta');
    await t.press('Mover');
    await t.sleep(400);
    await t.run(part(1));
    await t.shut();
    const lines = [[await t.key('Cinquenta', 'Caixa A'), 5], [await t.key('Cinquenta', 'Caixa B'), 0]];
    await t.run(`takeOver(${JSON.stringify(lines)}, () => ui.press('Caixa B'))`);
    await t.sleep(1200);
    // Se ela saiu, a resposta se perde, e repetir move outra.
    if (await t.run('gate.held.length')) {
      await t.release('perdida');
      await t.sleep(500);
      await t.run(`ui.press('Fechar')`);
      await t.sleep(800);
      await t.press('Tentar de novo');
      await t.settle();
      await t.closeAll();
      expect('uma só', 'Cinquenta 1 Caixa B, Cinquenta 4 Caixa A', await t.bank('Cinquenta'));
    }
    expect('nada saiu', 'Cinquenta 5 Caixa A', await t.bank('Cinquenta'));
    expect('a janela fechou', false, await t.run(`!!ui.top().querySelector('.places')`));
    await moveTo(t, 'Caixa B', 1);
    await t.settle();
    await t.closeAll();
    await t.closeAll();
    expect('aberta de novo, move uma', 'Cinquenta 1 Caixa B, Cinquenta 4 Caixa A', await t.bank('Cinquenta'));
    await t.same('no fim', 'Caixa A');
  },
  'a leitura que espera a da ampliada não traz de volta o número velho': async (t) => {
    await t.view('Sessenta A');
    await moveTo(t, 'Caixa B');
    await t.settle();
    await t.shut();
    await t.must('Uma a mais');
    // A falha faz a lista ser relida, e depois dela a ampliada, que está em outro local.
    await t.run('gate.most = 5');
    await t.release('falha');
    const begun = `gate.began.includes('Everywhere') && gate.parts.length`;
    for (let left = 20; left && !(await t.run(begun)); left -= 1) {
      await t.run('gate.part()');
      await t.sleep(100);
    }
    expect('a leitura da ampliada começou', true, !!(await t.run(begun)));
    await t.closeAll();
    await t.closeAll();
    expect('o toque', true, await t.sign('Sessenta B', 'Uma a mais'));
    await t.release();
    await t.settle();
    await t.sleep(800);
    await t.closeAll();
    expect('no banco', 'Sessenta B 2 Caixa A', await t.bank('Sessenta B'));
    await t.same('no fim', 'Caixa A');
  },
  'a que se recusa leva junto o toque seguinte na mesma linha': async (t) => {
    await t.shut();
    // Os sinais podem levar mais de um quadro a aparecer.
    for (const [name, label] of [['Oitenta', 'Uma a mais'], ['Noventa', 'Uma a menos']]) {
      let done = false;
      for (let left = 10; left && !done; left -= 1) done = await t.sign(name, label);
      expect(`o toque em ${name}`, true, done);
    }
    const key = await t.key('Noventa', 'Caixa A');
    const before = await t.run('ui.refusals()');
    // A primeira entra e perde a resposta. Enquanto se confere, outra aba muda a segunda.
    await t.run(`gate.holdsLooks = true; gate.let('perdida')`);
    await t.until('a conferência presa', 'gate.looks.length');
    await t.run(`takeOver([['${key}', 7]])`);
    // O toque cai antes da recusa, que só sai com a conferência. Antes dele a tela relê a lista.
    let isIn = false;
    for (let left = 100; left && !isIn; left -= 1) {
      isIn = await t.run(`ui.sign('Noventa', 'Uma a menos')`);
      if (!isIn) await t.sleep(50);
    }
    expect('o toque entrou', true, isIn);
    expect('antes da recusa', before, await t.run('ui.refusals()'));
    await t.run('gate.look()');
    await t.until('a recusa', `ui.refusals() > ${before}`);
    await t.settle();
    await t.sleep(500);
    await t.closeAll();
    expect('as sete ficam', 'Noventa 7 Caixa A, Oitenta 2 Caixa A', await t.bank('Oitenta', 'Noventa'));
    await t.same('no fim', 'Caixa A');
  },
  'o número escrito não se grava antes da releitura, e só vale sobre o que se via': async (t) => {
    const enter = `ui.field().dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }))`;
    const before = refused;
    await t.view('Cem A');
    await t.run(`ui.type('9')`);
    await t.run(`gate.most = 2; takeOver([], () => ${enter})`);
    expect('continua no campo', '9', await t.run('ui.writing()'));
    await t.settle();
    await t.sleep(500);
    expect('não vale sozinho', 'Cem A 1 Caixa A', await t.bank('Cem A'));
    await t.enter();
    await t.settle();
    expect('vale com outro Enter', 'Cem A 9 Caixa A', await t.bank('Cem A'));
    await t.run(`ui.type('5')`);
    await t.run(`gate.most = 2; takeOver([['${await t.key('Cem A', 'Caixa A')}', 7]], () => ${enter})`);
    await t.settle();
    await t.sleep(800);
    expect('ainda se escreve', '5', await t.run('ui.writing()'));
    await t.must('Gravar quantidade');
    await t.settle();
    expect('o número mudou: diz', 1, refused - before);
    expect('e não grava', 'Cem A 7 Caixa A', await t.bank('Cem A'));
    expect('mostra o de agora', 7, await t.run('ui.count()'));
    // Com uma mudança que vai sozinha a caminho.
    await t.shut();
    await moveTo(t, 'Caixa B', 2);
    await t.run(`ui.type('4')`);
    expect('"Gravar" parado', false, await t.press('Gravar quantidade'));
    await t.settle();
    await t.sleep(800);
    await t.must('Gravar quantidade');
    await t.settle();
    await t.closeAll();
    await t.closeAll();
    expect('mover mudou o número: não grava', 'Cem A 2 Caixa B, Cem A 5 Caixa A', await t.bank('Cem A'));
    expect('e diz', 2, refused - before);
    await t.same('no fim', 'Caixa A');
  },
  'o número escrito na linha fica até a mudança de outra acabar': async (t) => {
    await t.shut();
    await t.view('Cem B');
    await moveTo(t, 'Caixa B');
    await t.closeAll();
    expect('escreveu', true, await t.run(`ui.writeIn('Cem C', '6')`));
    await t.run('ui.outside()');
    await t.sleep(300);
    expect('o toque fora não o larga', '6', await t.run('ui.writing()'));
    expect('"Gravar" parado', false, await t.press('Gravar quantidade'));
    await t.settle();
    await t.sleep(500);
    expect('nem o grava', 'Cem B 1 Caixa B, Cem C 1 Caixa A', await t.bank('Cem B', 'Cem C'));
    await t.must('Gravar quantidade');
    await t.settle();
    expect('os dois', 'Cem B 1 Caixa B, Cem C 6 Caixa A', await t.bank('Cem B', 'Cem C'));
    await t.same('no fim', 'Caixa A');
  },
  'a leitura de antes de repetir aparece na tela': async (t) => {
    await t.view('Setenta A');
    await t.shut();
    await t.must('Uma a mais');
    await t.release('falha');
    await t.run(`dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true }))`);
    await t.sleep(400);
    expect('a outra', 'Setenta B, Caixa A', await t.run('ui.shown()'));
    await t.must('Uma a mais');
    await t.run('gate.let("cega"); gate.blind = 2;');
    await t.sleep(1000);
    await t.run(`ui.press('Fechar')`);
    await t.until('as falhas', `ui.find('Tentar de novo')`);
    await t.must('Tentar de novo');
    await t.sleep(500);
    expect('a tela já tem o que se leu', true, (await t.run('ui.lines()')).includes('Setenta B 2'));
    await t.release();
    await t.settle();
    await t.closeAll();
    expect('solta os botões', false, await t.run('ui.isBusy()'));
    expect('no banco', 'Setenta A 2 Caixa A, Setenta B 2 Caixa A', await t.bank('Setenta A', 'Setenta B'));
    await t.same('no fim', 'Caixa A');
  },
};

/** As de editar. Uma tem as edições nas respostas gravadas do Scryfall. */
const COLOSSUS = 'Darksteel Colossus';
const EDITED = [
  ['Alfa', 4, 1], ['Beta', 4, 1], ['Gama', 3, 1], ['Delta', 2, 1], ['Epsilon', 1, 1], ['Zeta', 2, 1],
  ['Eta', 3, 1], ['Teta', 3, 1], ['Teta', 1, 2], [COLOSSUS, 3, 1],
  ['Junta', 4, 1], ['Marca', 4, 1], ['Quatro', 5, 1],
];

/** Abre "Editar", escolhe o que mudar, quantas cópias e o valor. */
const edit = async (t, what, value, count) => {
  if (!(await t.press('Editar'))) return false;
  await t.until(what, `ui.top()?.querySelector('.action-label')`);
  await t.run(`[...ui.top().querySelectorAll('.action')].find((one) => ui.text(one.querySelector('.action-label')) === '${what}').click()`);
  await t.sleep(200);
  if (count) await t.run(part(count));
  if (!value) return true;
  const done = await t.press(value);
  await t.sleep(400);
  return done;
};
const says = (t, text) => t.until(text, `ui.text(ui.top()).includes(${JSON.stringify(text)})`);

const editing = {
  'editar parte das cópias sem resposta não edita outra': async (t) => {
    await t.view('Alfa');
    await t.shut();
    expect('saiu', true, await edit(t, 'Condição', 'SP · Pouco usada', 1));
    expect('o pedido', 'edit_copies', await t.waiting());
    expect('nada mais sai', false, (await t.press('Uma a mais')) || (await t.press('Editar')));
    await t.release('perdida');
    await t.settle();
    await t.sleep(500);
    expect('entrou: nada a avisar', '', await t.run(`ui.find('Tentar de novo') ? 'avisou' : ''`));
    expect('uma, uma vez', 'Alfa 1 Caixa A SlightlyPlayed, Alfa 3 Caixa A', await t.looks('Alfa'));
    // Sem poder conferir, não oferece repetir: seria mais uma.
    await t.shut();
    expect('saiu outra', true, await edit(t, 'Condição', 'SP · Pouco usada', 1));
    await t.release('cega');
    await t.settle();
    await t.sleep(800);
    await t.run(`ui.press('Fechar')`);
    await t.sleep(500);
    expect('não oferece repetir', false, await t.press('Tentar de novo'));
    await t.closeAll();
    expect('mais uma, e só', 'Alfa 2 Caixa A, Alfa 2 Caixa A SlightlyPlayed', await t.looks('Alfa'));
    await t.same('no fim', 'Caixa A');
  },
  'a edição que falha se repete uma vez só': async (t) => {
    await t.view('Beta');
    await t.shut();
    expect('saiu', true, await edit(t, 'Acabamento', 'Foil', 3));
    await t.release('falha');
    expect('nada mudou', 'Beta 4 Caixa A', await t.looks('Beta'));
    await t.sleep(500);
    await t.run(`ui.press('Fechar')`);
    await t.sleep(500);
    await t.must('Tentar de novo');
    await t.release('perdida');
    await t.settle();
    await t.closeAll();
    expect('três', 'Beta 1 Caixa A, Beta 3 Caixa A Foil', await t.looks('Beta'));
    await t.same('no fim', 'Caixa A');
  },
  'a linha que se junta a outra ao editar continua aberta, e o desfazer as separa': async (t) => {
    const both = 'Gama 1 Caixa A Damaged ramp, Gama 2 Caixa A';
    await t.view('Gama');
    expect('uma danificada', true, await edit(t, 'Condição', 'DMG · Danificada', 1));
    await t.settle();
    await t.closeAll();
    // A etiqueta de uma não pode sumir ao se juntarem.
    await t.run(`[...document.querySelectorAll('.line')].find((line) => ui.text(line).includes('Gama') && ui.text(line).includes('DMG')).querySelector('.card-open')
      .dispatchEvent(new MouseEvent('click', { bubbles: true }))`);
    await t.until('a ampliada', `ui.top()?.querySelector('.card-change')`);
    await t.sleep(300);
    expect('as etiquetas', true, await edit(t, 'Etiquetas', 'Ramp'));
    await t.must('Gravar');
    await t.settle();
    await t.closeAll();
    expect('duas linhas', both, await t.looks('Gama'));
    await t.run(`ui.touch('Gama', 2)`);
    await t.until('a ampliada', `ui.top()?.querySelector('.card-change')`);
    await t.sleep(300);
    await t.shut();
    expect('as duas', true, await edit(t, 'Condição', 'DMG · Danificada'));
    expect('a linha inteira', 'edit_cards', await t.waiting());
    await t.release();
    await t.settle();
    expect('uma linha', 'Gama 3 Caixa A Damaged ramp', await t.looks('Gama'));
    expect('continua aberta, com as três', 'Gama 3', await t.run('`${ui.viewed()} ${ui.count()}`'));
    await t.must('Desfazer');
    await t.settle();
    expect('separadas de novo', both, await t.looks('Gama'));
    expect('a ampliada volta', 'Gama 2', await t.run('`${ui.viewed()} ${ui.count()}`'));
    // E sem a resposta.
    await t.shut();
    await edit(t, 'Condição', 'DMG · Danificada');
    await t.release('perdida');
    await t.settle();
    await t.sleep(500);
    expect('entrou: nada a avisar', false, await t.run(`!!ui.find('Tentar de novo')`));
    expect('uma linha, sem dobrar', 'Gama 3 Caixa A Damaged ramp', await t.looks('Gama'));
    await t.closeAll();
    await t.same('no fim', 'Caixa A');
  },
  'várias de uma vez: proxy, troca e etiquetas, com o desfazer': async (t) => {
    const pick = async (...names) => {
      await t.press('Selecionar várias');
      for (const name of names) await t.run(`ui.touch('${name}', ${name === 'Delta' ? 2 : 1})`);
      await t.sleep(200);
    };
    const start = 'Delta 2 Caixa A, Epsilon 1 Caixa A';
    const looks = () => t.looks('Delta', 'Epsilon');
    await pick('Delta', 'Epsilon');
    expect('proxy', true, await edit(t, 'Proxy', 'É proxy'));
    await t.settle();
    expect('viram proxy, e mais nada', 'Delta 2 Caixa A proxy, Epsilon 1 Caixa A proxy', await looks());
    await t.must('Desfazer');
    await t.settle();
    expect('voltam', start, await looks());
    await pick('Epsilon');
    expect('troca', true, await edit(t, 'Para troca', 'Pôr para troca'));
    await t.settle();
    await pick('Epsilon');
    await edit(t, 'Etiquetas', 'Compra');
    await t.must('Gravar');
    await t.settle();
    expect('uma com marca e etiqueta', 'Delta 2 Caixa A, Epsilon 1 Caixa A troca draw', await looks());
    // Só uma das duas tem: o primeiro toque põe nas duas, e a outra marca fica.
    await pick('Delta', 'Epsilon');
    await edit(t, 'Etiquetas');
    const pressed = () => t.run(`ui.find('Compra').getAttribute('aria-pressed')`);
    expect('em algumas', 'mixed', await pressed());
    await t.press('Compra');
    expect('em todas', 'true', await pressed());
    await t.shut();
    await t.must('Gravar');
    expect('o pedido', 'tag_cards', await t.waiting());
    await t.release('perdida');
    await t.settle();
    expect('nas duas', 'Delta 2 Caixa A draw, Epsilon 1 Caixa A troca draw', await looks());
    expect('entrou: nada a avisar', false, await t.run(`!!ui.find('Tentar de novo')`));
    await t.closeAll();
    await t.same('no fim', 'Caixa A');
  },
  'a carta que mudou com a janela aberta não se edita sem ser vista': async (t) => {
    await t.view('Zeta');
    await edit(t, 'Condição');
    await t.shut();
    await t.run(`takeOver([['${await t.key('Zeta', 'Caixa A')}', 5]], () => ui.press('MP · Usada'))`);
    await t.sleep(1200);
    expect('nada saiu', '', await t.waiting());
    expect('a janela fechou', false, await t.run(`!!ui.find('MP · Usada')`));
    await says(t, 'A coleção pode ter mudado: abra de novo');
    expect('aberta de novo', true, await edit(t, 'Condição', 'MP · Usada', 1));
    await t.settle();
    await t.closeAll();
    await t.closeAll();
    expect('uma das cinco', 'Zeta 1 Caixa A ModeratelyPlayed, Zeta 4 Caixa A', await t.looks('Zeta'));
    await t.same('no fim', 'Caixa A');
  },
  'dois toques seguidos no menu de editar não escolhem o valor': async (t) => {
    const before = await t.looks('Gama');
    await t.view('Gama');
    const labels = `[...ui.top().querySelectorAll('.action')]`;
    const covered = `(() => { const box = ${labels}.find((one) => ui.text(one).startsWith('Condição')).getBoundingClientRect(); return JSON.stringify([box.x + box.width / 2, box.y + box.height / 2]); })()`;
    const open = async () => {
      expect('abriu', true, await t.press('Editar'));
      await t.until('o menu', `ui.top()?.querySelector('.action-label')`);
      await t.sleep(300);
    };
    await open();
    const [x, y] = JSON.parse(await t.run(covered));
    // O segundo toque cai em cada altura da janela nova, e nenhum escolhe.
    for (const down of [0, -60, 60, 120]) {
      for (const at of [y, y + down]) {
        await t.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x, y: at }] });
        await t.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
      }
      await t.sleep(400);
      expect(`a ${down} px, os valores esperam`, true, await t.run(`!!ui.find('MP · Usada')`));
      await t.press('Cancelar');
      await t.sleep(400);
      if (down !== 120) await open();
    }
    await t.settle();
    await t.closeAll();
    expect('a carta fica', before, await t.looks('Gama'));
  },
  'a carta que já está em outro local se edita onde está': async (t) => {
    await t.view('Teta');
    await moveTo(t, 'Caixa B', 1);
    await t.settle();
    await moveTo(t, 'Caixa B');
    await t.settle();
    expect('juntas', 'Teta 4 Caixa B', await t.looks('Teta'));
    expect('proxy', true, await edit(t, 'Proxy', 'É proxy', 1));
    await t.settle();
    expect('uma', 'Teta 1 Caixa B proxy, Teta 3 Caixa B', await t.looks('Teta'));
    await t.must('Desfazer');
    await t.settle();
    await t.closeAll();
    expect('de volta', 'Teta 4 Caixa B', await t.looks('Teta'));
    await t.same('no fim', 'Caixa A');
  },
  'com filtro, a carta que se junta a outra continua a mesma': async (t) => {
    await t.view('Junta');
    expect('duas usadas', true, await edit(t, 'Condição', 'SP · Pouco usada', 2));
    await t.settle();
    await t.closeAll();
    // Uma linha pelas marcas dela.
    const open = (...marks) => t.until(marks.join(), `(() => {
      const wanted = ${JSON.stringify(marks)};
      const line = [...document.querySelectorAll('.line')].find((line) => ui.text(line).includes('Junta') && ['SP', 'Proxy'].every((mark) => ui.text(line).includes(mark) === wanted.includes(mark)));
      const one = !ui.top() && line?.querySelector('.card-open');
      if (!one) return false;
      one.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
      one.dispatchEvent(new MouseEvent('click', { bubbles: true, detail: 1 }));
      return true;
    })()`);
    for (const marks of [[], ['SP']]) {
      await open(...marks);
      await t.sleep(300);
      expect('uma proxy', true, await edit(t, 'Proxy', 'É proxy', 1));
      await t.settle();
      await t.closeAll();
    }
    const four = ['Junta 1 Caixa A', 'Junta 1 Caixa A SlightlyPlayed', 'Junta 1 Caixa A SlightlyPlayed proxy', 'Junta 1 Caixa A proxy'].join(', ');
    expect('quatro linhas', four, await t.looks('Junta'));
    await t.until('os filtros', `ui.press('Só proxies') || (ui.press('Filtros e ordem'), false)`);
    await t.until('só as duas', `document.querySelectorAll('.line').length === 2`);
    const names = await t.run(`JSON.stringify([...document.querySelectorAll('.line')].map(ui.text))`);
    // Antes a da última linha, e depois a que ficou sozinha.
    const last = JSON.parse(names)[1].includes('SP') ? ['SP', 'Proxy'] : ['Proxy'];
    const other = last.length === 2 ? ['Proxy'] : ['SP', 'Proxy'];
    for (const marks of [last, other]) {
      const kind = marks.length === 2 ? 'Junta 3 Caixa A SlightlyPlayed' : 'Junta 3 Caixa A';
      await open(...marks);
      await t.sleep(300);
      expect('de verdade', true, await edit(t, 'Proxy', 'É carta de verdade'));
      await t.settle();
      expect('continua nela, com as duas', 'Junta 2', await t.run('`${ui.viewed()} ${ui.count()}`'));
      await t.must('Desfazer');
      await t.settle();
      expect('volta com ela', 'Junta 1', await t.run('`${ui.viewed()} ${ui.count()}`'));
      expect('desfez', true, (await t.looks('Junta')).includes(marks.length === 2 ? 'Junta 1 Caixa A SlightlyPlayed proxy' : 'Junta 1 Caixa A proxy'));
      expect('de novo', true, await edit(t, 'Proxy', 'É carta de verdade'));
      await t.settle();
      await t.press('Uma a mais');
      await t.settle();
      expect('o toque é na que está à vista', true, (await t.looks('Junta')).split(', ').includes(kind));
      await t.closeAll();
      await t.sleep(400);
      expect('o foco vai à barra', true, await t.run(`!!document.activeElement.closest('.undo-bar')`));
    }
    expect('no banco', 'Junta 3 Caixa A, Junta 3 Caixa A SlightlyPlayed', await t.looks('Junta'));
    await t.run(`(ui.find('Limpar filtros') ?? ui.find('Só proxies'))?.click()`);
    await t.place('Caixa B');
    await t.place('Caixa A');
  },
  'as setas não trocam a carta por trás de outra janela': async (t) => {
    const arrow = async (key, code) => {
      for (const type of ['keyDown', 'keyUp']) await t.send('Input.dispatchKeyEvent', { type, key, code: key, windowsVirtualKeyCode: code });
      await t.sleep(300);
    };
    await t.view('Beta');
    // O lugar na lista, e não o nome: pode haver duas linhas de Beta.
    const spot = () => t.run(`ui.text(document.querySelector('.card-steps [role=status]'))`);
    const start = await spot();
    const both = async (what) => {
      await arrow('ArrowRight', 39);
      await arrow('End', 35);
      expect(what, start, await spot());
      await t.press('Cancelar');
      await t.sleep(400);
    };
    await t.press('Editar');
    await t.until('o menu', `ui.top()?.querySelector('.action-label')`);
    await both('com "Editar" aberta');
    await t.press('Mover');
    await t.until('os locais', `ui.top()?.querySelector('.places')`);
    await t.run(`ui.find('Cancelar').focus()`);
    await both('com "Mover" aberta');
    await arrow('ArrowRight', 39);
    expect('sozinha, ela anda', true, (await spot()) !== start);
    await t.closeAll();
  },
  'dois toques rápidos no botão que fecha a janela não caem no que está por baixo': async (t) => {
    await t.run(`globalThis.under = 0; document.addEventListener('click', (event) => { if (!event.target.closest('dialog.sheet')) under += 1; })`);
    /** Dois toques com o dedo no mesmo ponto: o segundo quando a janela já fechou. */
    const twice = async (what, one) => {
      const [x, y] = JSON.parse(await t.run(`(() => { const box = (${one}).getBoundingClientRect(); return JSON.stringify([box.x + box.width / 2, box.y + box.height / 2]); })()`));
      const tap = async () => {
        await t.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x, y }] });
        await t.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
      };
      const [open, asked] = [await t.run(`document.querySelectorAll('dialog[open]').length`), await t.run('gate.asked')];
      await tap();
      await t.until(`${what}: fechou`, `document.querySelectorAll('dialog[open]').length < ${open}`);
      await t.run('under = 0');
      await tap();
      await t.sleep(400);
      expect(`${what}: o segundo não cai na página`, 0, await t.run('under'));
      expect(`${what}: a ampliada fica`, open - 1, await t.run(`document.querySelectorAll('dialog[open]').length`));
      return (await t.run('gate.asked')) - asked;
    };
    await t.view('Alfa');
    await edit(t, 'Etiquetas', 'Compra');
    expect('uma gravação', 1, await twice('"Gravar"', `ui.find('Gravar')`));
    await t.settle();
    await t.sleep(600);
    await edit(t, 'Condição');
    // As opções só valem depois de uma pausa: o menu estava no mesmo lugar.
    await t.sleep(700);
    await twice('uma opção', `ui.find('SP · Pouco usada')`);
    await t.settle();
    await t.press('Mover');
    await t.until('os locais', `ui.top()?.querySelector('.places')`);
    await t.sleep(700);
    expect('um movimento', 1, await twice('"Mover"', `ui.find('Caixa B')`));
    await t.settle();
    // Depois da pausa, o toque vale; e o do teclado vale sempre.
    await t.sleep(700);
    await t.touch(`ui.find('Editar')`);
    await t.until('o menu', `ui.top()?.querySelector('.action-label')`);
    await t.touch(`ui.find('Cancelar')`);
    await t.run(`ui.find('Editar').focus()`);
    await t.enter();
    await t.until('o teclado abre já', `ui.top()?.querySelector('.action-label')`);
    await t.press('Cancelar');
    await t.closeAll();
    await t.run(`document.querySelector('a[href="/colecao"]').click()`);
    await t.menu('Caixa B', 'Renomear');
    await t.sleep(700);
    const [x, y] = JSON.parse(await t.run(`(() => { const box = ui.find('Cancelar').getBoundingClientRect(); return JSON.stringify([box.x + box.width / 2, box.y + box.height / 2]); })()`));
    await t.touch(`ui.find('Cancelar')`);
    await t.until('fechou', '!ui.top()');
    for (const type of ['mousePressed', 'mouseReleased']) await t.send('Input.dispatchMouseEvent', { type, x, y, button: 'left', clickCount: 1 });
    await t.sleep(600);
    expect('a tela dos locais fica', '/colecao', await t.run('location.pathname'));
    await t.place('Caixa A');
  },
  'linhas de mesmo nome sem ficha não trocam de edição juntas': async (t) => {
    await t.place('Toda a coleção');
    await t.until('a linha', `ui.line('Marca')`);
    const pick = (count) => t.run(`(() => {
      const lines = [...document.querySelectorAll('.line')].filter((line) => ui.text(line.querySelector('.card-name')) === 'Marca').slice(0, ${count});
      for (const line of lines) {
        const one = line.querySelector('.card-open');
        one.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
        one.dispatchEvent(new MouseEvent('click', { bubbles: true, detail: 1 }));
      }
      return lines.length;
    })()`);
    await t.view('Marca');
    await moveTo(t, 'Caixa B', 1);
    await t.settle();
    await t.closeAll();
    for (const count of [2, 1]) {
      await t.press('Selecionar várias');
      expect('marcadas', count, await pick(count));
      await t.press('Editar');
      await t.until('o menu', `ui.top()?.querySelector('.action-label')`);
      expect(`com ${count}, edição`, count === 1, await t.run(`ui.text(ui.top()).includes('Edição')`));
      expect(`com ${count}, por quê`, count > 1, await t.run(`ui.text(ui.top()).includes('ainda não foi identificada')`));
      await t.press('Cancelar');
      await t.sleep(400);
      await t.run('history.back()');
      await t.sleep(400);
    }
    await t.place('Caixa A');
  },
  'a janela avisa que a cópia fica com as etiquetas da outra linha': async (t) => {
    await t.view('Marca');
    await edit(t, 'Condição', 'SP · Pouco usada', 1);
    await t.settle();
    await edit(t, 'Etiquetas', 'Compra');
    await t.must('Gravar');
    await t.settle();
    await edit(t, 'Condição');
    const warns = () => t.run(`ui.text(ui.top()).includes('Se mudar só parte das cópias, elas ficam com as etiquetas da linha a que se juntam. SP · Pouco usada: sem etiquetas.')`);
    expect('desde que a janela abre', true, await warns());
    await t.run(part(1));
    await t.sleep(200);
    expect('com qualquer número', true, await warns());
    expect('só na que já existe', false, await t.run(`ui.text(ui.top()).includes('MP · Usada:')`));
    await t.press('Cancelar');
    await t.closeAll();
  },
  'o "− n +" não sai de baixo do dedo quando o número muda': async (t) => {
    await t.view('Quatro');
    await edit(t, 'Acabamento', 'Foil', 1);
    await t.settle();
    await edit(t, 'Etiquetas', 'Compra');
    await t.must('Gravar');
    await t.settle();
    for (const letter of [1, 2]) {
      await t.run(`document.documentElement.style.fontSize = '${letter * 100}%'`);
      await edit(t, 'Acabamento');
      await t.sleep(700);
      const spots = () => t.run(`JSON.stringify([...ui.top().querySelectorAll('.stepper button')].map((one) => { const box = one.getBoundingClientRect(); return [box.x, box.y, box.width, box.height].map(Math.round); }))`);
      const before = await spots();
      const [[left, high, width, height]] = JSON.parse(before);
      const where = [{ x: left + width / 2, y: high + height / 2 }];
      expect(`letra ${letter}: quatro`, '4', await t.run(`ui.top().querySelector('.stepper input').value`));
      for (let taps = 3; taps; taps -= 1) {
        await t.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: where });
        await t.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
        await t.sleep(100);
      }
      await t.sleep(300);
      expect(`letra ${letter}: três toques`, '1', await t.run(`ui.top().querySelector('.stepper input').value`));
      expect(`letra ${letter}: no mesmo lugar`, before, await spots());
      await t.press('Cancelar');
      await t.sleep(400);
    }
    await t.run(`document.documentElement.style.fontSize = ''`);
    await t.closeAll();
  },
  'a janela diz a regra das etiquetas da carta que já está em outro local': async (t) => {
    await t.view('Gama');
    expect('moveu', true, await moveTo(t, 'Caixa B'));
    await t.settle();
    await edit(t, 'Condição');
    const text = () => t.run('ui.text(ui.top())');
    const rule = 'Se mudar só parte das cópias e já houver uma linha igual em Caixa B, elas ficam com as etiquetas dela.';
    expect('desde que a janela abre', true, (await text()).includes(rule));
    await t.run(part(1));
    await t.sleep(200);
    expect('uma, com a regra', true, (await text()).includes(rule));
    await t.press('Cancelar');
    await t.sleep(400);
    await t.must('Desfazer');
    await t.settle();
    await edit(t, 'Condição');
    await t.run(part(1));
    await t.sleep(200);
    expect('de volta, sem a regra', false, (await text()).includes('já houver'));
    await t.press('Cancelar');
    await t.closeAll();
  },
  'depois de mover a carta ampliada, fechar leva o foco à barra': async (t) => {
    await t.view('Gama');
    expect('moveu', true, await moveTo(t, 'Caixa B'));
    await t.settle();
    await t.closeAll();
    await t.sleep(400);
    expect('o foco', true, await t.run(`!!document.activeElement.closest('.undo-bar')`));
    await t.must('Desfazer');
    await t.settle();
  },
  'um toque fora dos botões, antes de a janela fechar, não solta o toque que sobra': async (t) => {
    await t.view('Gama');
    await edit(t, 'Condição');
    await t.sleep(700);
    // O histórico demora a voltar, e a janela fica aberta até lá.
    await t.run(`(() => {
      const { back, go } = history;
      history.back = () => setTimeout(() => back.call(history), 150);
      history.go = (steps) => setTimeout(() => go.call(history, steps), 150);
      globalThis.restore = () => { delete history.back; delete history.go; };
      globalThis.under = 0;
      document.addEventListener('click', (event) => { if (!event.target.closest('dialog.sheet')) under += 1; });
    })()`);
    const at = async (one) => JSON.parse(await t.run(`(() => { const box = (${one}).getBoundingClientRect(); return JSON.stringify([box.x + box.width / 2, box.y + box.height / 2]); })()`));
    const tap = async ([x, y]) => {
      await t.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x, y }] });
      await t.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
    };
    const [cancel, title] = [await at(`ui.find('Cancelar')`), await at(`ui.top().querySelector('.dialog-title')`)];
    await tap(cancel);
    await tap(title);
    await t.until('fechou', `!ui.top()?.matches('.sheet')`);
    expect('os dois foram na janela', 0, await t.run('under'));
    await tap(cancel);
    await t.sleep(400);
    await t.run('restore()');
    expect('o terceiro não cai na página', 0, await t.run('under'));
    await t.sleep(600);
    await t.closeAll();
  },
  'depois da última cópia, os toques que seguem não mexem na carta de baixo nem prendem a página': async (t) => {
    const start = await t.looks('Epsilon');
    /** Tira a última e continua tocando, até algo abrir. Diz a que horas cada toque veio. */
    const pound = async (gap, times) => {
      await t.until('os sinais', `(() => { const line = ui.line('Epsilon'); const one = line?.querySelector('.card-quantity'); one?.click(); return !!one; })()`);
      // No meio da tela: embaixo, a barra do desfazer tomaria o lugar da linha.
      await t.run(`ui.line('Epsilon').scrollIntoView({ block: 'center' })`);
      await t.sleep(300);
      // Todo toque, antes de a página o ver.
      await t.run(`(() => {
        const one = ui.line('Epsilon').querySelector('[aria-label="Uma a menos"]').getBoundingClientRect();
        globalThis.spot = [one.x + one.width / 2, one.y + one.height / 2];
        globalThis.taps = [];
        globalThis.heard = (event) => taps.push([Math.round(performance.now()), event.target.closest('.line')?.querySelector('.card-name').textContent ?? '']);
        addEventListener('click', heard, true);
      })()`);
      const [x, y] = JSON.parse(await t.run('JSON.stringify(spot)'));
      const from = Date.now();
      for (let at = 0; at < times && !(await t.run('!!ui.top() || !!document.querySelector(".line-steps") && !ui.line("Epsilon")')); at += 1) {
        for (const type of ['mousePressed', 'mouseReleased']) await t.send('Input.dispatchMouseEvent', { type, x, y, button: 'left', clickCount: 1 });
        await t.sleep(Math.max(0, from + (at + 1) * gap - Date.now()));
      }
      await t.sleep(200);
      return JSON.parse(await t.run(`(() => { removeEventListener('click', heard, true); return JSON.stringify(taps.map(([time, line]) => [time - taps[0][0], line])); })()`));
    };
    const back = async () => {
      await t.sleep(700);
      await t.closeAll();
      await t.run('document.body.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true }))');
      await t.must('Desfazer');
      await t.settle();
      expect('voltou', start, await t.looks('Epsilon'));
    };
    const quick = await pound(100, 30);
    expect('trinta toques', 30, quick.length);
    expect('no mesmo lugar, em cima de outra carta', true, quick.some(([, line]) => line && line !== 'Epsilon'));
    expect(`nada se abre em ${quick.at(-1)[0]} ms`, false, await t.run('!!ui.top() || !!document.querySelector(".line-steps")'));
    expect('a carta saiu', false, await t.run(`!!ui.line('Epsilon')`));
    await back();
    const slow = await pound(250, 40);
    const [last, before] = [slow.at(-1)[0], slow.at(-2)[0]];
    // O teto conta de quando a resposta chegou, um pouco depois do primeiro toque.
    expect(`o primeiro toque depois do teto vale, e nenhum antes: ${before} e ${last} ms`, true, before < 3900 && last >= 3500 && slow.length < 40);
    await back();
  },
  'a edição vem da internet, e o resto da carta fica': async (t) => {
    await t.view('Eta');
    await edit(t, 'Edição');
    await says(t, 'Sem internet');
    expect('sem rede, nada a gravar', false, await t.press('Gravar'));
    await t.closeAll();
    await t.view(COLOSSUS);
    await edit(t, 'Condição', 'HP · Muito usada');
    await t.settle();
    await t.run(`(${fakeScryfall})(${JSON.stringify([...PRINTS, STRANGE])})`);
    await edit(t, 'Edição');
    await t.until('as edições', `ui.top()?.querySelectorAll('select')[0]?.options.length > 3`);
    expect('a de outra carta fica de fora', false, await t.run(`ui.text(ui.top().querySelector('select')).includes('XYZ')`));
    await t.run(part(2));
    const pick = (at, text) => t.run(`(() => {
      const list = ui.top().querySelectorAll('select')[${at}];
      list.selectedIndex = [...list.options].findIndex((one) => one.text.includes('${text}'));
      list.dispatchEvent(new Event('change', { bubbles: true }));
      return list.selectedIndex;
    })()`);
    expect('a de M10', true, (await pick(0, 'M10')) >= 0);
    await t.sleep(200);
    expect('foil', true, (await pick(1, 'Foil')) >= 0);
    await t.shut();
    await t.must('Gravar');
    await t.release('perdida');
    await t.settle();
    await t.sleep(500);
    expect('duas com edição', `${COLOSSUS} 1 Caixa A HeavilyPlayed, ${COLOSSUS} 2 Caixa A HeavilyPlayed Foil m10 208`, await t.looks(COLOSSUS));
    await t.closeAll();
    await t.same('no fim', 'Caixa A');
  },
  'repetir a busca de edições não desfaz o que se escolheu': async (t) => {
    await t.run(`(${fakeScryfall})(${JSON.stringify(PRINTS)})`);
    // A linha com mais de uma cópia.
    const open = async () => {
      await t.until('a linha', `(() => {
        const line = [...document.querySelectorAll('.line')].find((line) => ui.text(line.querySelector('.card-name')) === '${COLOSSUS}' && ui.text(line.querySelector('.card-quantity')) !== '1');
        const one = !ui.top() && line?.querySelector('.card-open');
        if (!one) return false;
        one.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
        one.dispatchEvent(new MouseEvent('click', { bubbles: true, detail: 1 }));
        return true;
      })()`);
      await t.sleep(300);
      await edit(t, 'Edição');
      await t.until('as edições', `ui.top()?.querySelectorAll('select')[0]?.options.length > 3`);
    };
    const pick = async (at, text) => {
      expect(text, true, await t.run(`(() => {
        const list = ui.top().querySelectorAll('select')[${at}];
        list.selectedIndex = [...list.options].findIndex((one) => one.text.includes('${text}'));
        list.dispatchEvent(new Event('change', { bubbles: true }));
        return list.selectedIndex >= 0;
      })()`));
      await t.sleep(200);
    };
    await open();
    await pick(0, 'FDN');
    await t.must('Gravar');
    await t.settle();
    await t.closeAll();
    const lines = (await t.looks(COLOSSUS)).split(', ').length;
    await t.run('globalThis.isOffline = true');
    await open();
    await t.until('o erro', `ui.isOn('Tentar de novo')`);
    await pick(0, 'M10');
    await pick(1, 'Foil');
    await t.run(part(1));
    const chosen = () => t.run(`[...ui.top().querySelectorAll('select')].map((list) => list.selectedOptions[0].text).concat(ui.top().querySelector('.stepper input').value).map((text) => text.match(/M10|Foil|^\\d+$/)?.[0]).join(' ')`);
    expect('o que se escolheu', 'M10 Foil 1', await chosen());
    // A busca volta sem a edição que se escolheu.
    await t.run(`globalThis.isOffline = false; globalThis.withheld = 'm10'`);
    await t.must('Tentar de novo');
    await t.until('a busca voltou', `!ui.find('Tentar de novo') && ui.top()?.querySelectorAll('select').length === 2`);
    expect('fica', 'M10 Foil 1', await chosen());
    await t.run('globalThis.withheld = null');
    await t.must('Gravar');
    await t.settle();
    expect('só uma mudou', lines + 1, (await t.looks(COLOSSUS)).split(', ').length);
    await t.closeAll();
  },
  'com a janela da edição cheia, "Gravar" fica à vista': async (t) => {
    await t.run(`(${fakeScryfall})(${JSON.stringify(PRINTS)})`);
    await t.view(COLOSSUS);
    await edit(t, 'Edição');
    await t.until('as edições', `ui.top()?.querySelectorAll('select')[0]?.options.length > 3`);
    const seen = (tops) => t.run(`(() => {
      const dialog = ui.top();
      return ${tops}.every((top) => {
        dialog.scrollTop = top;
        return ['Cancelar', 'Gravar'].every((label) => {
          const box = ui.find(label).getBoundingClientRect();
          return box.bottom <= innerHeight && ui.find(label).contains(document.elementFromPoint(box.x + box.width / 2, box.bottom - 2));
        });
      });
    })()`);
    for (const [width, height, letter] of [[390, 700, 1], [360, 640, 1], [360, 640, 2], [740, 340, 1]]) {
      await t.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 2, mobile: true });
      await t.run(`document.documentElement.style.fontSize = '${letter * 100}%'`);
      await t.sleep(300);
      expect(`${width} por ${height}, letra ${letter}`, true, await seen('[0, dialog.scrollHeight]'));
      // Pelo teclado, o campo não fica atrás dos botões.
      const covered = await t.run(`(() => {
        ui.top().scrollTop = 0;
        return [...ui.top().querySelectorAll('select, input')].filter((one) => {
          one.focus();
          const box = one.getBoundingClientRect();
          return !one.contains(document.elementFromPoint(box.x + 8, box.bottom - 4));
        }).length;
      })()`);
      expect(`${width} por ${height}, letra ${letter}: campos tapados`, 0, covered);
    }
    // Deitado e com a letra dobrada só cabe o título: aí se rola até eles.
    await t.send('Emulation.setDeviceMetricsOverride', { width: 740, height: 340, deviceScaleFactor: 2, mobile: true });
    await t.sleep(300);
    await t.run(`document.documentElement.style.fontSize = '200%'`);
    await t.sleep(300);
    expect('deitado com letra 2, no fim', true, await seen('[dialog.scrollHeight]'));
    await t.run(`document.documentElement.style.fontSize = ''`);
    await t.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await t.closeAll();
    await t.closeAll();
  },
  'sem rede, a busca de edições só se pede de novo com um toque': async (t) => {
    // A página carrega já sem o pedaço da busca.
    isCut = true;
    await t.send('Network.setBlockedURLs', { urls: ['*scryfall.*', '*split-deck*'] });
    await t.send('Page.reload', { ignoreCache: true });
    await t.sleep(1500);
    await t.until('a lista', `globalThis.ui && ui.line('Eta')`, 60_000);
    await t.sleep(1000);
    await t.view('Eta');
    await edit(t, 'Edição');
    await t.until('o erro', `ui.isOn('Tentar de novo')`);
    await t.sleep(500);
    const asked = () => t.run(`performance.getEntriesByType('resource').length`);
    const before = await asked();
    for (let left = 15; left; left -= 1) {
      expect('o erro fica', true, await t.run(`ui.isOn('Tentar de novo')`));
      await t.sleep(100);
    }
    expect('nada se pede sozinho', before, await asked());
    await t.send('Network.setBlockedURLs', { urls: ['*scryfall.*'] });
    await t.must('Tentar de novo');
    await t.until('a busca veio', `ui.text(ui.top()).includes('Sem internet')`);
    isCut = false;
    await t.closeAll();
    await t.closeAll();
  },
  '"Mover" se pede antes do toque, e sem o pedaço espera e se pede de novo': async (t) => {
    const reload = async () => {
      await t.send('Page.reload', { ignoreCache: true });
      await t.sleep(1500);
      await t.until('a lista', `globalThis.ui && ui.line('Eta')`, 60_000);
      await t.sleep(500);
    };
    const hasAsked = `performance.getEntriesByType('resource').some(({ name }) => name.includes('split-edit'))`;
    await reload();
    expect('só a lista: não se pede', false, await t.run(hasAsked));
    await t.press('Selecionar várias');
    expect('nada marcado: não se pede', false, await t.run(hasAsked));
    await t.until('a marca', `ui.touch('Eta', 3)`);
    await t.until('com a primeira marcada, se pede', hasAsked);
    await reload();
    await t.view('Eta');
    await t.until('com a carta ampliada, se pede', hasAsked);
    // Agora ele não chega.
    isCut = true;
    await t.send('Network.setBlockedURLs', { urls: ['*scryfall.*', '*split-edit*'] });
    await reload();
    await t.view('Eta');
    await t.sleep(1000);
    expect('a falha antes do toque não se diz', false, await t.run(`!!ui.find('Tentar de novo')`));
    const asked = await t.run('gate.asked');
    await t.must('Mover');
    await t.until('o erro na janela', `ui.isOn('Tentar de novo') && ui.text(ui.top().querySelector('h2')) === 'Mover Eta'`);
    await t.must('Cancelar');
    expect('a carta continua aberta', 'Eta', await t.run('ui.viewed()'));
    await t.must('Mover');
    await t.until('o erro de novo', `ui.isOn('Tentar de novo')`);
    await t.send('Network.setBlockedURLs', { urls: ['*scryfall.*'] });
    await t.must('Tentar de novo');
    await t.until('os locais', `ui.top()?.querySelector('.places')`);
    isCut = false;
    expect('nada foi ao banco', asked, await t.run('gate.asked'));
    await t.must('Caixa B');
    await t.settle();
    expect('moveu', 'Eta 3 Caixa B', await t.bank('Eta'));
    await t.must('Desfazer');
    await t.settle();
    expect('voltou', 'Eta 3 Caixa A', await t.bank('Eta'));
    await t.closeAll();
    await t.same('no fim', 'Caixa A');
  },
};

const TYPED = [
  ['Alfa', 3, 1], ['Beta', 6000, 1], ['Beta', 6000, 2], ['Gama', 1, 1], ['Delta', 1, 1], ['Epsilon', 1, 1],
  ['Zeta', 2, 1], ['Eta', 3, 1], ['Teta', 9998, 1], ['Iota', 1, 1], ['Capa', 1, 1], ['Lambda', 4, 1],
  ['Mi', 1, 1], ['Mi', 2, 2], ['Ni', 1, 1], ['Xi', 2, 1], ['Omicron', 1, 1],
  ['Rho', 2, 1], ['Rho', 3, 2],
];

/** O número escrito, que só vale com "Gravar" ou Enter. */
const typing = {
  'a resposta que chega no meio do número não o encerra': async (t) => {
    await t.view('Alfa');
    await t.shut();
    await moveTo(t, 'Caixa B');
    await t.run(`ui.type('0')`);
    await t.release();
    await t.settle();
    expect('continua no campo', '0', await t.run('ui.field()?.value'));
    await t.run(`ui.more('5')`);
    await t.run('document.activeElement.blur()');
    await t.settle();
    expect('sair do campo não grava', 'Alfa 3 Caixa B', await t.bank('Alfa'));
    await t.must('Gravar quantidade');
    await t.settle();
    await t.closeAll();
    expect('vale o número inteiro', 'Alfa 5 Caixa B', await t.bank('Alfa'));
    await t.same('no fim', 'Caixa A');
  },
  'o sinal de mais nunca diminui': async (t) => {
    await t.view('Beta');
    expect('juntou', true, await moveTo(t, 'Caixa B'));
    await t.settle();
    await t.until('as duas juntas', 'ui.count() === 12000');
    await t.must('Uma a mais');
    await t.settle();
    expect('acima do máximo', 'Beta 12000 Caixa B', await t.bank('Beta'));
    await t.must('Uma a menos');
    await t.settle();
    expect('o de menos tira uma', 'Beta 11999 Caixa B', await t.bank('Beta'));
    await t.closeAll();
    for (let left = 3; left; left -= 1) await t.sign('Teta', 'Uma a mais');
    await t.settle();
    expect('até o máximo', 'Teta 9999 Caixa A', await t.bank('Teta'));
    await t.same('no fim', 'Caixa A');
  },
  'o botão que o dedo segura enquanto a gravação falha não apaga a carta': async (t) => {
    // Escrito, e com o dedo no primeiro botão.
    await t.view('Gama');
    await t.shut();
    const first = `ui.top().querySelector('.line-steps button')`;
    await t.run(`ui.type('9')`);
    await t.touch(first, ['mousePressed']);
    if (await t.run('gate.held.length')) await t.release('falha');
    await t.touch(first, ['mouseReleased']);
    await t.settle();
    await t.closeAll();
    await t.closeAll();
    expect('fica', 'Gama 1 Caixa A', await t.bank('Gama'));
    // Pelo sinal: o dedo desceu sobre 2, e solta sobre 1.
    await t.view('Delta');
    await t.shut();
    await t.must('Uma a mais');
    await t.touch(first, ['mousePressed']);
    await t.release('falha');
    await t.touch(first, ['mouseReleased']);
    await t.settle();
    await t.closeAll();
    await t.closeAll();
    expect('fica também', 'Delta 1 Caixa A', await t.bank('Delta'));
    await t.same('no fim', 'Caixa A');
  },
  'com outra mudança a caminho, Enter não grava e a página diz por quê': async (t) => {
    await t.view('Lambda');
    await t.shut();
    await moveTo(t, 'Caixa B');
    await t.run(`ui.type('9')`);
    await t.enter();
    await t.sleep(600);
    expect('por quê', 'Gravando…', await t.run(`ui.text(ui.top().querySelector('.steps-why'))`));
    expect('continua no campo', '9', await t.run('ui.writing()'));
    await t.run(`ui.type('8')`);
    await t.escape();
    expect('Escape larga', null, await t.run('ui.writing()'));
    expect('e não fecha a carta', 'Lambda', await t.run('ui.viewed()'));
    expect('mostra o de agora', 4, await t.run('ui.count()'));
    await t.run(`ui.type('9')`);
    await t.settle();
    await t.enter();
    await t.settle();
    await t.closeAll();
    expect('vale depois', 'Lambda 9 Caixa B', await t.bank('Lambda'));
    await t.same('no fim', 'Caixa A');
  },
  'o que não é um número de 0 a 9999 não se grava, e continua no campo': async (t) => {
    await t.view('Zeta');
    await t.run(`ui.type('12000')`);
    expect('"Gravar" parado', false, await t.press('Gravar quantidade'));
    await t.enter();
    expect('por quê', 'De 0 a 9999', await t.run(`ui.text(ui.top().querySelector('.steps-why'))`));
    expect('continua', '12000', await t.run('ui.writing()'));
    // Dois toques seguidos em "Cancelar": o segundo não pode cair no "−".
    const cancel = `ui.top().querySelector('.line-steps button')`;
    await t.touch(cancel, ['mousePressed', 'mouseReleased', 'mousePressed', 'mouseReleased']);
    await t.settle();
    expect('largou', null, await t.run('ui.writing()'));
    await t.sleep(700);
    // E em "Gravar", que dá lugar ao "+".
    await t.run(`ui.type('7')`);
    const save = `[...ui.top().querySelectorAll('.line-steps button')].at(-1)`;
    await t.touch(save, ['mousePressed', 'mouseReleased', 'mousePressed', 'mouseReleased']);
    await t.settle();
    expect('sete, e só', 'Zeta 7 Caixa A', await t.bank('Zeta'));
    await t.closeAll();
    await t.same('no fim', 'Caixa A');
  },
  'o dedo que desceu numa carta e sobe em outra não muda nenhuma': async (t) => {
    const start = await t.bank();
    await t.view('Eta');
    const less = `ui.top().querySelector('.line-steps button')`;
    await t.touch(less, ['mousePressed']);
    await t.hold('ArrowRight', 39);
    await t.until('outra carta', `ui.viewed() !== 'Eta'`);
    await t.touch(less, ['mouseReleased']);
    await t.settle();
    await t.sleep(300);
    expect('nada mudou', start, await t.bank());
    // O dedo sai do botão, a carta muda, e o leitor de tela toca, sem dedo.
    const from = await t.run('ui.viewed()');
    await t.touch(less, ['mousePressed']);
    await t.touch('document.querySelector(".card-change .deck-hint")', ['mouseReleased']);
    await t.hold('ArrowLeft', 37);
    await t.until('outra carta', `ui.viewed() !== '${from}'`);
    const other = await t.run('ui.viewed()');
    const count = await t.run('ui.count()');
    await t.must('Uma a mais');
    await t.settle();
    expect('o toque sem dedo vale', count + 1, await t.run('ui.count()'));
    await t.must('Uma a menos');
    await t.settle();
    expect(`${other} volta`, start, await t.bank());
    await t.closeAll();
    await t.same('no fim', 'Caixa A');
  },
  '"Gravar" espera a quantidade que ainda se grava': async (t) => {
    await t.shut();
    await t.sign('Gama', 'Uma a mais');
    expect('escreveu', true, await t.run(`ui.writeIn('Gama', '9')`));
    await t.enter();
    await t.sleep(600);
    expect('continua no campo', '9', await t.run('ui.writing()'));
    expect('por quê', 'Gravando…', await t.run(`ui.text(ui.line('Gama').querySelector('.steps-why'))`));
    await t.release('falha');
    await t.until('o aviso', `ui.find('Tentar de novo')`);
    await t.must('Tentar de novo');
    await t.settle();
    await t.sleep(400);
    expect('só o sinal', 'Gama 2 Caixa A', await t.bank('Gama'));
    expect('o que se escrevia', '9', await t.run('ui.writing()'));
    await t.run(`ui.field('Gama').focus()`);
    await t.enter();
    await t.settle();
    expect('e agora o número', 'Gama 9 Caixa A', await t.bank('Gama'));
    await t.same('no fim', 'Caixa A');
  },
  'a pausa depois de "Cancelar" é só dos sinais daquela linha, e acaba': async (t) => {
    const buttons = `ui.top().querySelectorAll('.line-steps button')`;
    await t.view('Zeta');
    await t.run(`ui.type('9')`);
    await t.touch(`${buttons}[0]`);
    // Quem toca sem parar acaba por somar.
    for (let left = 6; left; left -= 1) {
      await t.sleep(250);
      await t.touch(`[...${buttons}].at(-1)`);
    }
    await t.settle();
    const count = await t.run('ui.count()');
    expect('somou', true, count > 2);
    await t.run(`ui.type('9')`);
    await t.touch(`${buttons}[0]`);
    await t.touch(`[...ui.top().querySelectorAll('button')].find((one) => ui.text(one) === 'Mover')`);
    await t.until('a janela de mover', `ui.top().querySelector('.places')`);
    await t.closeAll();
    await t.closeAll();
    expect('fica o que se somou', `Zeta ${count} Caixa A`, await t.bank('Zeta'));
    await t.same('no fim', 'Caixa A');
  },
  'a carta que se junta a outra entre dois toques em "Cancelar" não muda': async (t) => {
    const first = `ui.top().querySelector('.line-steps button')`;
    await t.view('Rho');
    await t.shut();
    expect('mover saiu', true, await moveTo(t, 'Caixa B'));
    await t.run(`ui.type('9')`);
    await t.touch(first);
    await t.release();
    await t.until('as duas juntas', 'ui.count() === 5');
    await t.touch(first);
    await t.settle();
    await t.sleep(300);
    expect('as cinco ficam', 'Rho 5 Caixa B', await t.bank('Rho'));
    await t.closeAll();
    await t.same('no fim', 'Caixa A');
  },
  'a tecla segurada em "Cancelar" e em "Gravar" não passa ao sinal': async (t) => {
    const press = async (at) => {
      await t.run(`[...ui.top().querySelectorAll('.line-steps button')].at(${at}).focus()`);
      await t.hold('Enter', 13);
      for (let left = 4; left; left -= 1) {
        await t.sleep(150);
        await t.hold('Enter', 13, true);
      }
      await t.send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13 });
      await t.settle();
    };
    await t.view('Delta');
    await t.run(`ui.type('5')`);
    await press(0);
    expect('largou', null, await t.run('ui.writing()'));
    expect('nada mudou', 'Delta 1 Caixa A', await t.bank('Delta'));
    await t.run(`ui.type('5')`);
    await press(-1);
    expect('cinco, e só', 'Delta 5 Caixa A', await t.bank('Delta'));
    await t.enter();
    await t.settle();
    expect('outro Enter soma', 'Delta 6 Caixa A', await t.bank('Delta'));
    await t.closeAll();
    await t.same('no fim', 'Caixa A');
  },
  'a linha que some da lista no meio do número diz que ele não valeu': async (t) => {
    const before = refused;
    expect('escreveu', true, await t.run(`ui.writeIn('Epsilon', '9')`));
    await t.run(`ui.search('Gama')`);
    await t.until('a linha fora da lista', `!ui.line('Epsilon')`);
    await t.sleep(800);
    await t.closeAll();
    expect('diz', 1, refused - before);
    await t.run(`ui.search('')`);
    await t.until('a linha de volta', `ui.line('Epsilon')`);
    await t.place('Caixa B');
    await t.settle();
    expect('nem depois de sair da tela', 'Epsilon 1 Caixa A', await t.bank('Epsilon'));
    await t.place('Caixa A');
    await t.same('no fim', 'Caixa A');
  },
  'o aviso que abre no meio do número não o encerra': async (t) => {
    await t.shut();
    await t.sign('Iota', 'Uma a mais');
    expect('escreveu', true, await t.run(`ui.writeIn('Eta', '0')`));
    await t.release('falha');
    await t.until('o aviso', `ui.find('Tentar de novo')`);
    await t.settle();
    expect('nada se gravou', 'Eta 3 Caixa A', await t.bank('Eta'));
    await t.press('Fechar');
    await t.sleep(400);
    expect('o que se escrevia', '0', await t.run(`ui.field('Eta')?.value`));
    await t.run(`ui.more('6', 'Eta')`);
    await t.enter();
    await t.settle();
    expect('Enter grava', 'Eta 6 Caixa A', await t.bank('Eta'));
    await t.same('no fim', 'Caixa A');
  },
  'o banco que vai para outra aba no meio do número não o encerra': async (t) => {
    await t.view('Capa');
    await t.run(`ui.type('0')`);
    await t.run('takeOver([])');
    await t.settle();
    await t.sleep(500);
    expect('nada se gravou', 'Capa 1 Caixa A', await t.bank('Capa'));
    expect('o que se escrevia', '0', await t.run('ui.field()?.value'));
    await t.run(`ui.more('4')`);
    await t.enter();
    await t.settle();
    await t.closeAll();
    expect('vale o número inteiro', 'Capa 4 Caixa A', await t.bank('Capa'));
    // Na linha, com o toque no botão que traz o banco de volta.
    expect('escreveu', true, await t.run(`ui.writeIn('Capa', '0')`));
    await t.run('lend()');
    const use = `[...document.querySelectorAll('button')].find((one) => ui.text(one) === 'Usar nesta aba')`;
    await t.until('a cobertura', use);
    await t.run(`${use}.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }))`);
    await t.sleep(200);
    await t.run('back()');
    await t.settle();
    await t.sleep(500);
    expect('a linha fica', 'Capa 4 Caixa A', await t.bank('Capa'));
    expect('e o que se escrevia', '0', await t.run(`ui.field('Capa')?.value`));
    await t.run(`ui.more('5', 'Capa')`);
    await t.enter();
    await t.settle();
    expect('vale o da linha', 'Capa 5 Caixa A', await t.bank('Capa'));
    await t.same('no fim', 'Caixa A');
  },
  'a linha que se junta a outra no meio do número não o grava': async (t) => {
    await t.view('Mi');
    await t.shut();
    await moveTo(t, 'Caixa B');
    await t.run(`ui.type('0')`);
    const before = refused;
    await t.release();
    await t.settle();
    await t.sleep(300);
    if (await t.run('ui.isOn("Gravar quantidade")')) await t.press('Gravar quantidade');
    await t.settle();
    await t.closeAll();
    await t.closeAll();
    expect('diz', 1, refused - before);
    expect('as três ficam', 'Mi 3 Caixa B', await t.bank('Mi'));
    await t.same('no fim', 'Caixa A');
  },
  'a linha que muda de lugar no meio do número leva o campo e o foco': async (t) => {
    const sort = (label) => t.run(`(() => {
      const list = [...document.querySelectorAll('select')].find((list) => [...list.options].some((one) => one.text === '${label}'));
      list.selectedIndex = [...list.options].findIndex((one) => one.text === '${label}');
      list.dispatchEvent(new Event('change', { bubbles: true }));
    })()`);
    // A de uma cópia só fica no fim, e tem de estar à vista.
    const tall = (height) => t.send('Emulation.setDeviceMetricsOverride', { width: 390, height, deviceScaleFactor: 2, mobile: true });
    await tall(2000);
    await sort('Mais cópias primeiro');
    await t.sleep(400);
    const at = () => t.run(`Number(ui.line('Ni').getAttribute('aria-posinset'))`);
    const from = await at();
    await t.shut();
    // Passa as de uma e de duas cópias.
    for (let left = 2; left; left -= 1) expect('o toque', true, await t.sign('Ni', 'Uma a mais'));
    expect('escreveu', true, await t.run(`ui.writeIn('Ni', '0')`));
    await t.settle();
    await t.sleep(700);
    expect('nada se gravou', 'Ni 3 Caixa A', await t.bank('Ni'));
    expect('andou', true, (await at()) < from);
    expect('o que se escrevia', '0', await t.run(`ui.field('Ni')?.value`));
    expect('o foco', true, await t.run(`document.activeElement === ui.field('Ni')`));
    await t.run(`ui.write('5')`);
    await t.enter();
    await t.settle();
    expect('vale o número inteiro', 'Ni 5 Caixa A', await t.bank('Ni'));
    await sort('Mais recentes');
    await tall(844);
    await t.same('no fim', 'Caixa A');
  },
  'largar o número escrito para fazer outra coisa diz que ele não valeu': async (t) => {
    const start = await t.bank();
    let before = refused;
    const told = async (what, count) => {
      await t.sleep(400);
      await t.closeAll();
      await t.closeAll();
      expect(`${what}: diz`, count, refused - before);
      expect(`${what}: não grava`, null, await t.run('ui.writing()'));
      before = refused;
    };
    const open = async (text) => {
      await t.view('Xi');
      await t.run(`ui.type('${text}')`);
    };
    await open('9');
    await told('fechar', 1);
    await open('2');
    await told('o mesmo número', 0);
    await open('9');
    await t.press('Mover');
    await told('mover', 1);
    await open('9');
    await t.press('Editar');
    await told('editar', 1);
    await open('9');
    await t.press('Cancelar a escrita');
    await told('cancelar', 0);
    const line = async () => expect('escreveu', true, await t.run(`ui.writeIn('Xi', '9')`));
    await line();
    await t.run(`ui.line('Omicron').querySelector('button.card-quantity').click()`);
    await told('outra linha', 1);
    await line();
    await t.run(`ui.view('Omicron')`);
    await told('abrir uma carta', 1);
    await line();
    await t.press('Selecionar várias');
    await told('marcar', 1);
    await line();
    await t.escape();
    await told('Escape', 0);
    expect('Escape não fecha a linha', true, await t.run(`!!ui.field('Xi')`));
    await line();
    await t.place('Caixa B');
    await told('sair da tela', 1);
    await t.settle();
    expect('nada mudou', start, await t.bank());
    await t.place('Caixa A');
    await t.same('no fim', 'Caixa A');
  },
};

const ANSWERS = new URL('../../crates/grimorio-scryfall/tests/respostas/', import.meta.url);
const PRINTS = readdirSync(ANSWERS).flatMap((file) => JSON.parse(readFileSync(new URL(file, ANSWERS), 'utf8')).body?.data ?? [])
  .filter((card) => card.name === COLOSSUS && card.lang === 'en');
/** Uma edição de outra carta, que a busca não devia trazer. */
const STRANGE = { ...PRINTS[0], id: '11111111-1111-4111-8111-111111111111', oracle_id: '22222222-2222-4222-8222-222222222222', set: 'xyz', collector_number: '999' };

/** Roda na página, no lugar do `fetch` do Scryfall: só há uma carta. */
function fakeScryfall(prints) {
  const { fetch } = globalThis;
  globalThis.fetch = async (address, init) => {
    if (!String(address).startsWith('https://api.scryfall.com/')) return fetch(address, init);
    if (globalThis.isOffline) throw new TypeError('Failed to fetch');
    // `withheld` é a edição que a busca deixa de trazer.
    const asked = init?.body ? JSON.parse(init.body).identifiers : null;
    const data = asked ? asked.map(({ id }) => prints.find((card) => !id || card.id === id)).filter(Boolean) : prints.filter(({ set }) => set !== globalThis.withheld);
    const body = { data, has_more: false, not_found: [] };
    return new Response(JSON.stringify(body), { headers: { 'content-type': 'application/json' } });
  };
}
/** As de pôr uma carta. A do Colosso não tem edição, e por isso não é igual a nenhuma que entra. */
const ADDED = [['Alfa', 2, 1], ['Beta', 1, 2], [COLOSSUS, 3, 1]];

/** A lista da janela com este nome. */
const listOf = (label) => `[...ui.top().querySelectorAll('label')].find((one) => ui.text(one.querySelector('span')) === '${label}').querySelector('select')`;
const choose = async (t, label, text) => {
  expect(`${label}: ${text}`, true, await t.run(`(() => {
    const list = ${listOf(label)};
    list.selectedIndex = [...list.options].findIndex((one) => one.text.includes('${text}'));
    list.dispatchEvent(new Event('change', { bubbles: true }));
    return list.selectedIndex >= 0;
  })()`));
  await t.sleep(200);
};
const chosenIn = (t, label) => t.run(`${listOf(label)}.selectedOptions[0].text`);
/** Abre a busca, pelo "+" do lugar ou pelo menu do "+" dos locais. */
const startAdding = async (t) => {
  await t.run(`(${fakeScryfall})(${JSON.stringify([...PRINTS, STRANGE])})`);
  if (await t.run(`!!document.querySelector('.deck-tile')`)) await t.must('Adicionar');
  await t.must('Adicionar carta');
  await t.until('o campo da busca', `ui.top()?.querySelector('[aria-label="Nome da carta"]')`);
};
/** Procura a carta, se ainda não está na tela, e a abre com a edição de M10. */
const findCard = async (t) => {
  await t.run(`(() => {
    const field = ui.top().querySelector('[aria-label="Nome da carta"]');
    if (field.value) return;
    field.value = '${COLOSSUS}';
    field.dispatchEvent(new Event('input', { bubbles: true }));
  })()`);
  await t.until('a carta', `(() => {
    const web = ui.find('Procurar também na internet');
    const card = ui.top()?.querySelector('.card-row .card-open');
    if (!card) web?.click();
    return !!card;
  })()`, 30_000);
};
const pickCard = async (t) => {
  await findCard(t);
  await t.run(`ui.top().querySelector('.card-row .card-open').click()`);
  await t.until('as edições', `ui.top()?.querySelector('.card-choice') && ${listOf('Edição')}.options.length > 3`);
  await choose(t, 'Edição', 'M10');
};
/** Quantas cópias da edição de M10 há, com estas marcas depois do nome. */
const copiesOf = async (t, marks) => {
  const lines = JSON.parse(await t.run('looks()'));
  const mine = lines.map((line) => line.match(/^Darksteel Colossus (\d+) (.*) m10 208$/)).filter((line) => line?.[2] === marks);
  return mine.reduce((sum, [, copies]) => sum + Number(copies), 0);
};
const isFinder = `!!ui.top()?.querySelector('.search-row') && document.querySelectorAll('dialog[open]').length === 1`;

const addingCards = {
  'a carta entra no local aberto, e a janela fica para a próxima': async (t) => {
    const start = await t.bank();
    await startAdding(t);
    await pickCard(t);
    expect('começa no que está aberto', 'Caixa A', await chosenIn(t, 'Local'));
    expect('a de outra carta fica de fora', false, await t.run(`ui.text(${listOf('Edição')}).includes('XYZ')`));
    await choose(t, 'Condição', 'SP');
    await t.must('Proxy');
    await choose(t, 'Local', 'Caixa B');
    await t.run(part(2));
    await t.must('Adicionar');
    await t.settle();
    expect('no banco', 2, await copiesOf(t, 'Caixa B SlightlyPlayed proxy'));
    expect('a busca continua', true, await t.run(isFinder));
    expect('diz o que entrou e onde', true, (await t.run('ui.bar()')).startsWith(`${COLOSSUS}: 2 proxies em Caixa B`));
    // O local fica, e o resto volta ao começo.
    await pickCard(t);
    expect('o local fica', 'Caixa B', await chosenIn(t, 'Local'));
    expect('a condição volta', true, (await chosenIn(t, 'Condição')).startsWith('NM'));
    expect('a quantidade volta', '1', await t.run(`ui.top().querySelector('.stepper input').value`));
    expect('o proxy volta', 'false', await t.run(`ui.find('Proxy').getAttribute('aria-pressed')`));
    await t.press('Cancelar');
    await t.sleep(400);
    await t.must('Desfazer');
    await t.settle();
    expect('desfeito', start, await t.bank());
    await t.closeAll();
    await t.same('no fim', 'Caixa A');
  },
  'nos locais e em "Toda a coleção" começa em "Sem local", à vista': async (t) => {
    await t.place('Toda a coleção');
    await startAdding(t);
    await pickCard(t);
    expect('em "Toda a coleção"', 'Sem local', await chosenIn(t, 'Local'));
    await t.closeAll();
    await t.run(`document.querySelector('a[href="/colecao"]').click()`);
    await t.until('os locais', `document.querySelector('.deck-tile')`);
    await startAdding(t);
    await pickCard(t);
    expect('nos locais', 'Sem local', await chosenIn(t, 'Local'));
    await t.must('Adicionar');
    await t.settle();
    expect('no banco', 1, await copiesOf(t, 'Sem local'));
    expect('a barra', true, (await t.run('ui.bar()')).startsWith(`${COLOSSUS}: 1 cópia sem local`));
    await t.must('Desfazer');
    await t.settle();
    expect('desfeito', 0, await copiesOf(t, 'Sem local'));
    await t.closeAll();
    await t.place('Caixa A');
  },
  'a que soma a uma linha igual diz com quantas ficou': async (t) => {
    await startAdding(t);
    await pickCard(t);
    await t.must('Adicionar');
    await t.settle();
    expect('a primeira não soma', false, (await t.run('ui.bar()')).includes('iguais'));
    await pickCard(t);
    await t.run(part(2));
    await t.must('Adicionar');
    await t.settle();
    expect('a segunda diz', true, (await t.run('ui.bar()')).includes('Com as iguais, agora são 3'));
    expect('três', 3, await copiesOf(t, 'Caixa A'));
    await t.must('Desfazer');
    await t.settle();
    expect('desfaz só a segunda', 1, await copiesOf(t, 'Caixa A'));
    await t.closeAll();
    await t.same('no fim', 'Caixa A');
  },
  'a resposta perdida de adicionar não põe duas vezes': async (t) => {
    const before = await copiesOf(t, 'Caixa A');
    await startAdding(t);
    await pickCard(t);
    await t.shut();
    await t.must('Adicionar');
    expect('o pedido', 'add_card', await t.waiting());
    await t.release('perdida');
    await t.settle();
    await t.sleep(500);
    expect('entrou: nada a avisar', false, await t.run(`!!ui.find('Tentar de novo')`));
    expect('uma', before + 1, await copiesOf(t, 'Caixa A'));
    // Sem poder conferir, não oferece repetir: seria mais uma.
    await pickCard(t);
    await t.shut();
    await t.must('Adicionar');
    await t.release('cega');
    await t.settle();
    await t.sleep(800);
    await t.run(`ui.press('Fechar')`);
    await t.sleep(500);
    expect('não oferece repetir', false, await t.press('Tentar de novo'));
    await t.closeAll();
    expect('mais uma, e só', before + 2, await copiesOf(t, 'Caixa A'));
    await t.same('no fim', 'Caixa A');
  },
  'a carta que não entrou se repete uma vez só, com o que se escolheu': async (t) => {
    await startAdding(t);
    await pickCard(t);
    await choose(t, 'Acabamento', 'Foil');
    await choose(t, 'Condição', 'MP');
    await choose(t, 'Local', 'Caixa B');
    await t.run(part(3));
    await t.shut();
    await t.must('Adicionar');
    await t.release('falha');
    expect('nada entrou', 0, await copiesOf(t, 'Caixa B ModeratelyPlayed Foil'));
    await t.sleep(500);
    await t.until('"Tentar de novo"', `ui.press('Tentar de novo') || (ui.press('Fechar'), false)`);
    await t.release('perdida');
    await t.settle();
    await t.sleep(500);
    expect('três, com tudo', 3, await copiesOf(t, 'Caixa B ModeratelyPlayed Foil'));
    await t.closeAll();
    await t.same('no fim', 'Caixa A');
  },
  'o local que some com a janela aberta não vira outro calado': async (t) => {
    await t.run(`places({ create_location: { name: 'Caixa T' } }).then((id) => { globalThis.box = id; }); 0`);
    await t.until('o local', 'globalThis.box');
    await t.sleep(500);
    await startAdding(t);
    await pickCard(t);
    await t.must('Adicionar');
    await t.settle();
    await pickCard(t);
    await choose(t, 'Local', 'Caixa T');
    await t.press('Cancelar');
    await t.sleep(400);
    // Os locais de agora vêm com a resposta do desfazer.
    await t.run('places({ delete_location: { location: box } }, true).then(() => 0)');
    await t.must('Desfazer');
    await t.settle();
    await pickCard(t);
    const asked = await t.run('gate.asked');
    await says(t, 'O local escolhido não existe mais');
    expect('pede outro', 'Escolha o local', await chosenIn(t, 'Local'));
    await t.settle();
    expect('não grava', false, await t.press('Adicionar'));
    expect('nada foi ao banco', asked, await t.run('gate.asked'));
    await choose(t, 'Local', 'Caixa B');
    const before = await copiesOf(t, 'Caixa B');
    await t.must('Adicionar');
    await t.settle();
    expect('no que se escolheu', before + 1, await copiesOf(t, 'Caixa B'));
    await t.closeAll();
    await t.same('no fim', 'Caixa A');
  },
  'três toques seguidos em "Adicionar" põem uma carta e não abrem outra': async (t) => {
    const thrice = async (one, gap) => {
      const [x, y] = JSON.parse(await t.run(`(() => { const box = (${one}).getBoundingClientRect(); return JSON.stringify([box.x + box.width / 2, box.y + box.height / 2]); })()`));
      const sent = [];
      for (let left = 3; left; left -= 1) {
        for (const type of ['touchStart', 'touchEnd']) sent.push(t.send('Input.dispatchTouchEvent', { type, touchPoints: type === 'touchEnd' ? [] : [{ x, y }] }));
        await t.sleep(gap);
      }
      await Promise.all(sent);
      await t.sleep(400);
    };
    await startAdding(t);
    for (const gap of [12, 100, 180, 250]) {
      const [before, asked] = [await copiesOf(t, 'Caixa A'), await t.run('gate.asked')];
      await pickCard(t);
      await t.sleep(700);
      await thrice(`ui.find('Adicionar')`, gap);
      await t.settle();
      expect(`${gap} ms: um pedido`, asked + 1, await t.run('gate.asked'));
      expect(`${gap} ms: uma carta`, before + 1, await copiesOf(t, 'Caixa A'));
      expect(`${gap} ms: só a busca aberta`, true, await t.run(isFinder));
      await t.sleep(700);
    }
    await t.closeAll();
    await t.sleep(700);
    await thrice(`document.querySelector('.fab')`, 100);
    expect('o "+" abre uma', true, await t.run(isFinder));
    await t.closeAll();
    await t.same('no fim', 'Caixa A');
  },
  'o Enter segurado abre a carta e não a põe': async (t) => {
    await startAdding(t);
    await findCard(t);
    const asked = await t.run('gate.asked');
    await t.run(`ui.top().querySelector('.card-row .card-open').focus()`);
    await t.hold('Enter', 13);
    for (let left = 15; left; left -= 1) {
      await t.sleep(100);
      await t.hold('Enter', 13, true);
    }
    await t.send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13 });
    await t.sleep(400);
    expect('nada se pede', asked, await t.run('gate.asked'));
    expect('a escolha espera', true, await t.run(`!!ui.top()?.querySelector('.card-choice')`));
    await t.closeAll();
  },
  'o acabamento que a edição não tem se diz, e volta com a que o tem': async (t) => {
    await startAdding(t);
    await pickCard(t);
    await choose(t, 'Acabamento', 'Foil');
    await choose(t, 'Edição', 'FDN');
    await says(t, 'Esta edição não existe em Foil. O acabamento passou a Comum.');
    await choose(t, 'Edição', 'M10');
    expect('o que se escolheu', 'Foil', await chosenIn(t, 'Acabamento'));
    await t.closeAll();
  },
  'a 360 px, também com a letra dobrada, o local e "Adicionar" ficam à vista': async (t) => {
    await t.send('Emulation.setDeviceMetricsOverride', { width: 360, height: 740, deviceScaleFactor: 2, mobile: true });
    try {
      for (const size of ['', '200%']) {
        await t.run(`document.documentElement.style.fontSize = '${size}'`);
        await startAdding(t);
        await pickCard(t);
        await t.sleep(300);
        expect(`abre no nome da carta, letra ${size || 'comum'}`, 0, await t.run('ui.top().scrollTop'));
        expect('o foco começa nele', `card-choice ${COLOSSUS}`, await t.run('`${document.activeElement.className} ${document.activeElement.ariaLabel}`'));
        const seen = (one) => t.run(`(() => {
          const one = ${one};
          const box = one.getBoundingClientRect();
          const hit = document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2);
          return box.top >= 0 && box.left >= 0 && box.bottom <= innerHeight && box.right <= innerWidth && one.contains(hit);
        })()`);
        expect(`o local, letra ${size || 'comum'}`, true, await seen(listOf('Local')));
        expect(`"Adicionar", letra ${size || 'comum'}`, true, await seen(`ui.find('Adicionar')`));
        expect(`nada passa da beira, letra ${size || 'comum'}`, true, await t.run('document.documentElement.scrollWidth <= innerWidth && ui.top().scrollWidth <= ui.top().clientWidth'));
        // Pelo teclado, nenhum campo para atrás do pé.
        const covered = await t.run(`(() => {
          ui.top().scrollTop = 0;
          return [...ui.top().querySelectorAll('select, input')].filter((one) => {
            one.focus();
            const box = one.getBoundingClientRect();
            return !one.contains(document.elementFromPoint(box.x + 8, box.bottom - 4));
          }).length;
        })()`);
        expect(`campos tapados, letra ${size || 'comum'}`, 0, covered);
        await t.closeAll();
      }
    } finally {
      await t.run(`document.documentElement.style.fontSize = ''`);
      await t.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    }
  },
};

/** Toca com o dedo neste ponto da tela, `times` vezes. */
const tapAt = async (t, [x, y], times = 1, gap = 0) => {
  const sent = [];
  for (let left = times; left; left -= 1) {
    for (const type of ['mousePressed', 'mouseReleased']) sent.push(t.send('Input.dispatchMouseEvent', { type, x, y, button: 'left', clickCount: 1 }));
    if (left > 1) await t.sleep(gap);
  }
  await Promise.all(sent);
};
/** O mesmo com um dedo: o `mousedown` e o clique vêm juntos, quando ele sobe. */
const fingers = async (t, [x, y], times, gap) => {
  const sent = [];
  for (let left = times; left; left -= 1) {
    sent.push(t.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x, y }] }));
    sent.push(t.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] }));
    if (left > 1) await t.sleep(gap);
  }
  await Promise.all(sent);
};
/** Conta em `lists` as listas que abrem, também as que abrem por um instante. Uma vez por página. */
const countLists = (t) => t.run(`if (globalThis.lists === undefined) window.addEventListener('mousedown', () => setTimeout(() => { if (document.querySelector('select:open')) lists += 1; }), true); globalThis.lists = 0;`);
const middleOf = async (t, one) => JSON.parse(await t.run(`(() => { const box = (${one}).getBoundingClientRect(); return JSON.stringify([box.x + box.width / 2, box.y + box.height / 2]); })()`));
const FOUND = `ui.top().querySelector('.card-row .card-open')`;
const isProxy = `ui.find('Proxy').getAttribute('aria-pressed')`;
const copiesAsked = `ui.top().querySelector('.stepper input').value`;
const LOST = 'A coleção pode ter mudado: abra de novo';
const UNSURE = 'Não se sabe se a carta entrou';

Object.assign(addingCards, {
  'deitado com o teclado aberto, o campo cabe, e a carta achada se alcança': async (t) => {
    await t.send('Emulation.setDeviceMetricsOverride', { width: 850, height: 155, deviceScaleFactor: 2, mobile: true });
    for (const size of ['100%', '200%']) {
      await t.run(`document.documentElement.style.fontSize = '${size}'`);
      await startAdding(t);
      const isInside = (one) => t.run(`(() => { const box = ${one}.getBoundingClientRect(); const dialog = ui.top().getBoundingClientRect(); return box.top >= dialog.top && box.bottom <= Math.min(innerHeight, dialog.bottom); })()`);
      expect(`letra ${size}: o campo inteiro`, true, await isInside(`ui.top().querySelector('[aria-label="Nome da carta"]')`));
      await t.run(`(() => { const field = ui.top().querySelector('[aria-label="Nome da carta"]'); field.value = '${COLOSSUS}'; field.dispatchEvent(new Event('input', { bubbles: true })); })()`);
      await t.until('a carta', `(${FOUND} || ui.find('Procurar também na internet')?.click(), ${FOUND})`, 20_000);
      await t.sleep(300);
      // Com o dedo, como a pessoa faz.
      for (let left = 12; left && !(await isInside(FOUND)); left -= 1) {
        await t.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x: 425, y: 120 }] });
        for (let up = 5; up <= 40; up += 5) {
          await t.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [{ x: 425, y: 120 - up }] });
          await t.sleep(16);
        }
        await t.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
        await t.sleep(300);
      }
      const shown = await t.run(`(() => { const box = ${FOUND}.getBoundingClientRect(); return ${FOUND}.contains(document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2)); })()`);
      expect(`letra ${size}: a carta à vista`, true, shown);
      await t.sleep(500);
      await tapAt(t, await middleOf(t, FOUND));
      await t.until('a escolha', `ui.top()?.querySelector('.card-choice')`);
      await t.closeAll();
    }
    await t.run(`document.documentElement.style.fontSize = ''`);
    await t.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
  },
  'com algo escolhido, o toque fora não fecha a escolha': async (t) => {
    await startAdding(t);
    const outside = async () => {
      for (const type of ['mousePressed', 'mouseReleased']) await t.send('Input.dispatchMouseEvent', { type, x: 195, y: 6, button: 'left', clickCount: 1 });
      await t.sleep(400);
    };
    const isChoosing = `!!ui.top()?.querySelector('.card-choice')`;
    const pickIt = async () => {
      await findCard(t);
      await t.sleep(700);
      await tapAt(t, await middleOf(t, FOUND));
      await t.until('a escolha', isChoosing);
      await t.sleep(800);
    };
    await pickIt();
    await outside();
    expect('sem mexer em nada, fecha', false, await t.run(isChoosing));
    for (const [what, change] of [
      ['a condição', () => choose(t, 'Condição', 'SP')],
      ['o proxy', () => t.must('Proxy')],
      ['a quantidade', () => t.run(`(() => { const field = ui.top().querySelector('.stepper input'); field.focus(); field.select(); document.execCommand('insertText', false, '3'); })()`)],
    ]) {
      await pickIt();
      await change();
      await outside();
      expect(`${what}: continua aberta`, true, await t.run(isChoosing));
      await t.escape();
      await t.sleep(400);
      expect(`${what}: o Voltar fecha`, false, await t.run(isChoosing));
    }
    await t.closeAll();
  },
  'logo que a escolha abre, o toque em "Proxy" e no sinal de mais vale': async (t) => {
    await startAdding(t);
    await findCard(t);
    for (const gap of [100, 400]) {
      for (const [what, one, wanted, found] of [['"Proxy"', `ui.find('Proxy')`, 'true', isProxy], ['o sinal de mais', `ui.top().querySelector('.stepper [aria-label="Uma a mais"]')`, '2', copiesAsked]]) {
        await t.sleep(700);
        await tapAt(t, await middleOf(t, FOUND));
        await t.sleep(gap);
        // À vista, como quem rolou até ele.
        await t.run(`(${one}).scrollIntoView({ block: 'center' })`);
        await tapAt(t, await middleOf(t, one));
        await t.sleep(200);
        expect(`${what} a ${gap} ms`, wanted, await t.run(found));
        await t.sleep(700);
        await t.press('Cancelar');
        await t.sleep(400);
      }
    }
    await t.closeAll();
  },
  'três toques no mesmo ponto da carta não marcam nada na escolha': async (t) => {
    // Alta, para "Proxy" ficar à vista sem rolar: a escolha abre sempre no alto.
    await t.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 1300, deviceScaleFactor: 1, mobile: true });
    await startAdding(t);
    await pickCard(t);
    // A carta fica onde "Proxy" vai estar.
    const spot = await middleOf(t, `ui.find('Proxy')`);
    await t.press('Cancelar');
    await t.sleep(400);
    const row = await middleOf(t, FOUND);
    await t.run(`ui.top().querySelector('.card-row').style.marginTop = '${spot[1] - row[1]}px'`);
    for (const gap of [100, 180, 250]) {
      await t.sleep(700);
      await tapAt(t, spot, 3, gap);
      await t.sleep(50);
      expect(`${gap} ms: a escolha está aberta`, true, await t.run(`!!ui.top()?.querySelector('.card-choice')`));
      expect(`${gap} ms: nada marcado`, 'false 1', await t.run('`${' + isProxy + '} ${' + copiesAsked + '}`'));
      // Passada a pausa, o mesmo ponto vale: era mesmo em "Proxy" que os toques caíam.
      await t.sleep(700);
      await tapAt(t, spot);
      await t.sleep(200);
      expect(`${gap} ms: depois, vale`, 'true', await t.run(isProxy));
      await t.press('Cancelar');
      await t.sleep(400);
    }
    await t.closeAll();
    await t.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
  },
  'o dedo que sobra na carta não abre "Local" nem chama o teclado': async (t) => {
    await t.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 1300, deviceScaleFactor: 1, mobile: true });
    await countLists(t);
    for (const [what, find] of [['Local', listOf('Local')], ['Condição', listOf('Condição')], ['a quantidade', `ui.top().querySelector('.stepper input')`]]) {
      const isList = what !== 'a quantidade';
      await startAdding(t);
      await pickCard(t);
      const spot = await middleOf(t, find);
      const value = await t.run(`${find}.value`);
      await t.press('Cancelar');
      await t.sleep(400);
      const row = await middleOf(t, FOUND);
      await t.run(`ui.top().querySelector('.card-row').style.marginTop = '${spot[1] - row[1]}px'`);
      for (const [times, gap] of [[2, 12], [3, 12], [2, 100], [3, 100], [2, 250], [3, 250]]) {
        const where = `${what}, ${times} toques a ${gap} ms`;
        await t.sleep(700);
        await t.run('lists = 0');
        await fingers(t, spot, times, gap);
        await t.sleep(100);
        expect(`${where}: a escolha está aberta`, true, await t.run(`!!ui.top()?.querySelector('.card-choice')`));
        expect(`${where}: nenhuma lista abriu`, 0, await t.run('lists'));
        expect(`${where}: o foco fica no começo`, 'FORM', await t.run('document.activeElement.tagName'));
        expect(`${where}: o valor`, value, await t.run(`${find}.value`));
        // Passada a pausa, o mesmo toque vale.
        await t.sleep(700);
        await fingers(t, spot, 1, 0);
        await t.sleep(100);
        expect(`${where}: depois, vale`, true, await t.run(`document.activeElement === ${find}`));
        if (isList) {
          expect(`${where}: depois, a lista abre`, 1, await t.run('lists'));
          await t.escape();
        }
        await t.press('Cancelar');
        await t.sleep(400);
      }
      // Em outro ponto, o toque vale na hora.
      await t.run(`ui.top().querySelector('.card-row').style.marginTop = ''`);
      await t.sleep(700);
      await t.run('lists = 0');
      await fingers(t, await middleOf(t, FOUND), 1, 0);
      await t.until('a escolha', `ui.top()?.querySelector('.card-choice')`);
      await fingers(t, await middleOf(t, find), 1, 0);
      await t.sleep(100);
      expect(`${what}: em outro ponto, vale`, true, await t.run(`document.activeElement === ${find}`));
      if (isList) {
        expect(`${what}: em outro ponto, a lista abre`, 1, await t.run('lists'));
        await t.escape();
      }
      await t.closeAll();
    }
    // Do mesmo ponto, e dentro da pausa, o dedo ainda rola a janela.
    await t.send('Emulation.setDeviceMetricsOverride', { width: 360, height: 640, deviceScaleFactor: 1, mobile: true });
    await startAdding(t);
    await findCard(t);
    await t.sleep(700);
    const [x, y] = await middleOf(t, FOUND);
    await fingers(t, [x, y], 1, 0);
    const start = Date.now();
    await t.until('a escolha', `ui.top()?.querySelector('.card-choice')`);
    await t.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x, y }] });
    expect('ainda na pausa', true, Date.now() - start < 550);
    for (let up = 20; up <= 160; up += 20) {
      await t.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [{ x, y: y - up }] });
      await t.sleep(20);
    }
    await t.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
    await t.sleep(300);
    expect('rolou', true, await t.run('ui.top().scrollTop > 50'));
    await t.closeAll();
    await t.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
  },
  'o dedo que sobra em "Mover", em "Editar" e no menu de um local não toca na janela nova': async (t) => {
    const before = await t.bank();
    const log = `if (!globalThis.taps) { globalThis.taps = []; document.addEventListener('focusin', ({ target }) => taps.push(target.tagName)); document.addEventListener('click', () => taps.push('clique')); } taps.length = 0;`;
    const clicks = `taps.filter((one) => one === 'clique').length`;
    for (const [width, height] of [[360, 740], [390, 844], [1280, 800]]) {
      await t.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: width < 700 });
      for (const what of ['Mover', 'Editar']) {
        for (const [times, gap] of [[2, 12], [3, 12], [2, 120], [3, 120], [3, 250]]) {
          await t.view('Alfa');
          await t.sleep(400);
          const spot = await middleOf(t, `ui.find('${what}')`);
          await t.run(log);
          await fingers(t, spot, times, gap);
          await t.sleep(200);
          const where = `${what}, ${width} px, ${times} toques a ${gap} ms`;
          expect(`${where}: a janela`, `${what} Alfa`, await t.run(`ui.text(ui.top().querySelector('h2'))`));
          expect(`${where}: só o primeiro clique passa`, 1, await t.run(clicks));
          expect(`${where}: nenhum campo`, false, await t.run(`taps.some((one) => ['INPUT', 'SELECT'].includes(one))`));
          await t.closeAll();
          await t.settle();
          expect(`${where}: nada mudou`, before, await t.bank());
          await t.sleep(700);
        }
      }
      // A própria carta, que abre a ampliada.
      const row = await middleOf(t, `[...document.querySelectorAll('.card-line .card-open')].find((one) => ui.text(one).includes('Alfa'))`);
      await t.run(log);
      await fingers(t, row, 3, 120);
      await t.sleep(300);
      expect(`a carta, ${width} px`, 1, await t.run(clicks));
      await t.closeAll();
      await t.settle();
      expect(`a carta, ${width} px: nada mudou`, before, await t.bank());
      await t.run(`document.querySelector('a[href="/colecao"]').click()`);
      await t.until('os locais', `document.querySelector('.deck-tile .deck-menu')`);
      await t.sleep(700);
      const menu = await middleOf(t, `document.querySelector('.deck-tile .deck-menu')`);
      await t.run(log);
      await fingers(t, menu, 3, 120);
      await t.sleep(300);
      expect(`o menu do local, ${width} px`, 1, await t.run(clicks));
      await t.closeAll();
      await t.sleep(700);
      await t.place('Caixa A');
    }
    await t.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
  },
  'o dedo que sobra no menu de "Editar" não abre a lista nem chama o teclado': async (t) => {
    await t.run(`(${fakeScryfall})(${JSON.stringify([...PRINTS, STRANGE])})`);
    await countLists(t);
    for (const [what, find] of [['Edição', listOf('Edição')], ['Condição', `ui.top().querySelector('.stepper input')`]]) {
      const isList = what === 'Edição';
      await t.view(COLOSSUS);
      await t.press('Editar');
      await t.until('o menu', `ui.top()?.querySelector('.action-label')`);
      await t.sleep(700);
      const row = await middleOf(t, `[...ui.top().querySelectorAll('.action')].find((one) => ui.text(one.querySelector('.action-label')) === '${what}')`);
      await t.run('lists = 0');
      const start = Date.now();
      await fingers(t, row, 1, 0);
      // Os casos de antes podem ter deixado outra carta com este nome: a janela pergunta qual é.
      await t.until(what, `(() => { try { return !!${find}; } catch { [...ui.top().querySelectorAll('button')].find((one) => ui.text(one).includes('Artifact Creature'))?.click(); return false; } })()`);
      const spot = await middleOf(t, find);
      // As edições podem demorar mais que a pausa: a hora que vai com o toque é a de 100 ms depois do outro.
      const [x, y] = spot;
      const timestamp = (start + 100) / 1000;
      await t.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x, y }], timestamp });
      await t.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [], timestamp });
      await t.sleep(100);
      expect(`${what}: nenhuma lista abriu`, 0, await t.run('lists'));
      expect(`${what}: o campo fica sem o foco`, false, await t.run(`document.activeElement === ${find}`));
      await t.sleep(700);
      await fingers(t, spot, 1, 0);
      await t.sleep(100);
      expect(`${what}: depois, vale`, true, await t.run(`document.activeElement === ${find}`));
      if (isList) {
        expect(`${what}: depois, a lista abre`, 1, await t.run('lists'));
        await t.escape();
      }
      await t.closeAll();
      await t.sleep(700);
    }
  },
  'o dedo que sobra não vale, por mais que a página demore a vê-lo': async (t) => {
    const before = await t.bank();
    await t.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
    await t.run(`globalThis.passed = 0; document.addEventListener('click', () => { passed += 1; }); 0`);
    const label = (what) => `[...ui.top().querySelectorAll('.action')].find((one) => ui.text(one.querySelector('.action-label')) === '${what}')`;
    for (const what of ['Mover', 'Editar', 'Condição']) {
      const isInMenu = what === 'Condição';
      await t.view('Alfa');
      if (isInMenu) {
        await t.press('Editar');
        await t.until('o menu', label(what));
      }
      await t.sleep(700);
      const spot = await middleOf(t, isInMenu ? label(what) : `ui.find('${what}')`);
      // A página para por 700 ms logo depois do clique que abre, e o segundo toque cai aos 200.
      await t.run(`passed = 0; window.addEventListener('click', () => { const end = performance.now() + 700; while (performance.now() < end); }, { once: true }); 0`);
      await fingers(t, spot, 2, 200);
      await t.sleep(300);
      expect(`${what}: só o que abre vale`, 1, await t.run('passed'));
      expect(`${what}: a janela`, isInMenu ? 'Editar Alfa' : `${what} Alfa`, await t.run(`ui.text(ui.top().querySelector('h2'))`));
      await t.sleep(700);
      await fingers(t, spot, 1, 0);
      await t.sleep(100);
      expect(`${what}: depois da pausa, vale`, 2, await t.run('passed'));
      await t.closeAll();
      await t.settle();
      expect(`${what}: nada mudou`, before, await t.bank());
      await t.sleep(700);
    }
    await t.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
  },
  'o dedo que sobra em "Edição" não fecha a janela que encolheu': async (t) => {
    // A busca não responde: a janela fica pequena, e o ponto do toque, fora dela.
    await t.run(`globalThis.fetched = fetch; globalThis.fetch = (address, init) => String(address).startsWith('https://api.scryfall.com/') ? new Promise(() => {}) : fetched(address, init); 0`);
    let wasOut = false;
    for (const [width, height] of [[360, 740], [390, 844]]) {
      await t.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: true });
      for (const [times, gap] of [[2, 14], [3, 14], [2, 120], [3, 120], [3, 250], [2, 460]]) {
        await t.view('Alfa');
        await t.press('Editar');
        await t.until('o menu', `ui.top()?.querySelector('.action-label')`);
        await t.sleep(700);
        const spot = await middleOf(t, `[...ui.top().querySelectorAll('.action')].find((one) => ui.text(one.querySelector('.action-label')) === 'Edição')`);
        await fingers(t, spot, times, gap);
        await t.sleep(300);
        const where = `${width} px, ${times} toques a ${gap} ms`;
        expect(`${where}: a janela`, 'Editar Alfa', await t.run(`ui.text(ui.top().querySelector('h2'))`));
        expect(`${where}: já não é o menu`, false, await t.run(`!!ui.top().querySelector('.action-label')`));
        wasOut ||= await t.run(`(() => { const box = ui.top().getBoundingClientRect(); return ${spot[1]} < box.top || ${spot[1]} > box.bottom; })()`);
        await t.closeAll();
        await t.sleep(700);
      }
    }
    expect('algum toque caiu fora da janela', true, wasOut);
    await t.run('globalThis.fetch = fetched; 0');
    await t.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
  },
  'o banco que sai e volta fecha a janela de adicionar, com a escolha, e a página diz': async (t) => {
    const lose = async (what, tap = '') => {
      const asked = await t.run('gate.asked');
      await t.run(`takeOver([]${tap})`);
      await t.sleep(1200);
      expect(`${what}: a página diz`, true, await t.run(`ui.text(ui.top()).includes('${LOST}')`));
      expect(`${what}: só o aviso aberto`, 1, await t.run(`document.querySelectorAll('dialog[open]').length`));
      await t.closeAll();
      expect(`${what}: nada pedido`, asked, await t.run('gate.asked'));
    };
    await startAdding(t);
    await lose('só a busca');
    await startAdding(t);
    await pickCard(t);
    await lose('com a escolha');
    await startAdding(t);
    await pickCard(t);
    await lose('com um toque em "Adicionar"', `, () => ui.press('Adicionar')`);
    await t.run(`document.querySelector('a[href="/colecao"]').click()`);
    await t.until('os locais', `document.querySelector('.deck-tile')`);
    await startAdding(t);
    await pickCard(t);
    await lose('nos locais');
    // Aberta de novo, ela põe.
    const before = await copiesOf(t, 'Sem local');
    await startAdding(t);
    await pickCard(t);
    await t.must('Adicionar');
    await t.settle();
    expect('aberta de novo, põe', before + 1, await copiesOf(t, 'Sem local'));
    await t.must('Desfazer');
    await t.settle();
    await t.closeAll();
    await t.place('Caixa A');
  },
  'a carta que falhou antes de o banco sair não se oferece para repetir': async (t) => {
    const start = await t.bank();
    const fail = async () => {
      await startAdding(t);
      await pickCard(t);
      await t.shut();
      await t.must('Adicionar');
      await t.waiting();
    };
    const unsure = async (what) => {
      await t.settle();
      for (let left = 4; left && !(await t.run(`ui.text(ui.top()).includes('${UNSURE}')`)); left -= 1) {
        await t.press('Fechar');
        await t.sleep(400);
      }
      expect(`${what}: diz que não se sabe`, true, await t.run(`ui.text(ui.top()).includes('${UNSURE}')`));
      expect(`${what}: não oferece repetir`, false, await t.run(`!!ui.find('Tentar de novo')`));
      await t.closeAll();
      expect(`${what}: nada entrou`, start, await t.bank());
    };
    // Com o aviso já na tela.
    await fail();
    await t.release('falha');
    await t.press('Fechar');
    await t.until('oferece', `ui.find('Tentar de novo')`);
    await t.run('takeOver([])');
    await t.sleep(1000);
    await unsure('com o aviso aberto');
    // Com ele à espera da busca fechar.
    await fail();
    await t.release('falha');
    await t.run('takeOver([])');
    await t.sleep(1000);
    await unsure('com o aviso à espera');
    // Com o pedido ainda no banco.
    await fail();
    await t.run('takeOver([])');
    await t.sleep(1000);
    await t.release('falha');
    await unsure('com o pedido a caminho');
    await t.same('no fim', 'Caixa A');
  },
  'sem conseguir ler o local, a carta não vai, e pode ser repetida': async (t) => {
    const before = await copiesOf(t, 'Caixa A');
    await startAdding(t);
    await pickCard(t);
    const [asked, told] = [await t.run('gate.asked'), refused];
    await t.run('gate.blind = 1');
    await t.must('Adicionar');
    await t.sleep(500);
    expect('nada foi ao banco', asked, await t.run('gate.asked'));
    expect('diz', 1, refused - told);
    await t.press('Fechar');
    await t.until('o motivo', `ui.text(ui.top()).includes('não consegui ler a coleção')`);
    await t.must('Tentar de novo');
    await t.settle();
    expect('repetida, entra uma vez', before + 1, await copiesOf(t, 'Caixa A'));
    await t.closeAll();
    await t.same('no fim', 'Caixa A');
  },
  'a escolha aberta pelo teclado não herda o ponto do toque anterior': async (t) => {
    await t.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 1300, deviceScaleFactor: 1, mobile: true });
    await startAdding(t);
    await pickCard(t);
    const spot = await middleOf(t, `ui.find('Proxy')`);
    await t.press('Cancelar');
    await t.sleep(400);
    const row = await middleOf(t, FOUND);
    await t.run(`ui.top().querySelector('.card-row').style.marginTop = '${spot[1] - row[1]}px'`);
    // Tudo tem de caber na pausa do primeiro toque.
    let took = Infinity;
    for (let left = 6; left && took > 500; left -= 1) {
      await t.sleep(700);
      const from = Date.now();
      await tapAt(t, spot);
      await t.run(`(async () => {
        const until = async (is) => { while (!is()) await new Promise(requestAnimationFrame); };
        await until(() => ui.top().querySelector('.card-choice') && ui.find('Cancelar'));
        ui.find('Cancelar').click();
        await until(() => !document.querySelector('.card-choice'));
        ${FOUND}.click();
        await until(() => ui.top().querySelector('.card-choice') && ui.find('Proxy'));
      })()`);
      await tapAt(t, spot);
      took = Date.now() - from;
      await t.sleep(200);
      if (took <= 500) expect(`o toque vale, a ${took} ms do primeiro`, 'true', await t.run(isProxy));
      await t.press('Cancelar');
      await t.sleep(400);
    }
    expect('coube na pausa', true, took <= 500);
    await t.closeAll();
    await t.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
  },
  'a edição escolhida fica, mesmo que a segunda busca não a traga': async (t) => {
    const before = await copiesOf(t, 'Caixa A Foil');
    await startAdding(t);
    await pickCard(t);
    await t.press('Cancelar');
    await t.sleep(400);
    await t.run('globalThis.isOffline = true');
    await pickCard(t);
    await choose(t, 'Acabamento', 'Foil');
    await t.run(`globalThis.isOffline = false; globalThis.withheld = 'm10'`);
    await t.must('Tentar de novo');
    await t.until('a busca voltou', `!ui.find('Tentar de novo') && !ui.text(ui.top()).includes('Procurando')`);
    expect('a edição', true, (await chosenIn(t, 'Edição')).includes('M10'));
    expect('o acabamento', 'Foil', await chosenIn(t, 'Acabamento'));
    await t.must('Adicionar');
    await t.settle();
    await t.run('globalThis.withheld = null');
    expect('no banco', before + 1, await copiesOf(t, 'Caixa A Foil'));
    await t.closeAll();
    await t.same('no fim', 'Caixa A');
  },
  'abrir a busca pelo "+" larga o número escrito e fecha o campo': async (t) => {
    const start = await t.bank();
    const before = refused;
    expect('escreveu', true, await t.run(`ui.writeIn('Alfa', '9')`));
    await startAdding(t);
    expect('o campo fechou', false, await t.run(`!!ui.line('Alfa').querySelector('.line-steps')`));
    await t.closeAll();
    await t.closeAll();
    expect('diz', 1, refused - before);
    expect('nada mudou', start, await t.bank());
    await t.same('no fim', 'Caixa A');
  },
});

const SHELVED = [['Alfa', 1, 1], ['Beta', 2, 1], ['Gama', 3, 2], ['Delta', 1, 2]];

/** Escreve o nome no campo da janela e o manda. */
const named = async (t, text) => {
  await t.until('o campo', `ui.top()?.querySelector('.place-form input')`);
  await t.run(`(() => {
    const field = ui.top().querySelector('.place-form input');
    field.value = '${text}';
    field.dispatchEvent(new Event('input', { bubbles: true }));
    field.form.requestSubmit();
  })()`);
};

/** Um local só deste caso, com três cartas: os outros casos mudam o nome dos seus. */
const shelfOf = async (t, name) => {
  const location = await t.run(`places({ create_location: { name: '${name}' } })`);
  for (const [card, quantity] of [['Urze', 2], ['Vime', 1]]) {
    for (const [line, , , id] of JSON.parse(await t.run('inBank()'))) {
      if (line === card) await t.run(`places(${JSON.stringify({ remove_cards: { cards: [id] } })}, true)`);
    }
    await t.run(`places(${JSON.stringify({ add_card: { card: { name: card, quantity, location, finish: 'Nonfoil', condition: 'NearMint', for_trade: false, proxy: false, printing: null } } })})`);
  }
  await t.sleep(1000);
};
/** O que há neste local, no banco: "Urze 2, Vime 1". */
const within = async (t, name) => JSON.parse(await t.run('inBank()')).filter(([, , place]) => place === name).map(([card, copies]) => `${card} ${copies}`).sort().join(', ');
/** Com `CAPTURES`, guarda a janela a 360 e 390 px, com a letra dobrada e no desktop. */
const pictures = async (t, name) => {
  if (!process.env.CAPTURES) return;
  for (const [width, height, mobile, size] of [[360, 740, true, '200%'], [360, 740, true, ''], [1280, 800, false, ''], [390, 844, true, '']]) {
    await t.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: mobile ? 2 : 1, mobile });
    await t.run(`document.documentElement.style.fontSize = '${size}'`);
    await t.sleep(400);
    const { data } = await t.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(join(process.env.CAPTURES, `${name}-${width}${size && '-letra-2'}.png`), Buffer.from(data, 'base64'));
  }
};

/** As janelas dos locais, com o banco que mudou por fora e com o dedo que não parou. */
const shelving = {
  '"Remover as cartas" diz quantas, tira só as deste local e se desfaz inteira': async (t) => {
    await t.run(`document.querySelector('a[href="/colecao"]').click()`);
    const all = async () => JSON.parse(await t.run('looks()')).sort().join(', ');
    const before = await all();
    const inside = async () => JSON.parse(await t.run('inBank()')).filter(([, , place]) => place === 'Caixa B').reduce((sum, [, copies]) => sum + copies, 0);
    const copies = await inside();
    await t.menu('Caixa B', 'Remover as cartas');
    const asks = await t.run('ui.text(ui.top())');
    expect('quantas', true, asks.includes(`Remover todas as cartas de "Caixa B"? ${copies} carta`));
    expect('como voltar', true, asks.includes('Dá para desfazer só até a próxima mudança, sem sair da tela Coleção.'));
    await pictures(t, 'remover');
    await t.must('Cancelar');
    expect('cancelar não tira', before, await all());
    await t.menu('Caixa B', 'Remover as cartas');
    await t.must('Remover');
    await t.until('a barra', `!ui.top() && ui.bar().includes('Fora da coleção: ${copies} carta') && ui.isOn('Desfazer')`);
    expect('vazio', 0, await inside());
    expect('o local fica', true, await t.run(`!!ui.find('Menu de Caixa B')`));
    await t.until('o menu', `ui.press('Menu de Caixa B')`);
    await t.until('as ações', `ui.find('Excluir local')`);
    expect('vazio não oferece', false, await t.run(`!!ui.find('Remover as cartas')`));
    await t.closeAll();
    await t.must('Desfazer');
    await t.until('desfeito', `ui.bar().includes('de volta em "Caixa B"')`);
    await t.settle();
    expect('tudo como antes', before, await all());
  },
  'três toques em "Remover as cartas" não removem, e três em "Remover" pedem uma vez': async (t) => {
    await t.run(`document.querySelector('a[href="/colecao"]').click()`);
    const before = await t.bank();
    for (const gap of [0, 120, 180]) {
      await t.until('o menu', `ui.press('Menu de Caixa B')`);
      await t.until('as ações', `ui.find('Remover as cartas')`);
      await t.sleep(700);
      await fingers(t, await middleOf(t, `ui.find('Remover as cartas')`), 3, gap);
      await t.sleep(900);
      expect(`${gap} ms: a pergunta espera`, true, await t.run(`ui.isOn('Remover')`));
      expect(`${gap} ms: nada saiu`, before, await t.bank());
      const asked = await t.run('gate.asked');
      await fingers(t, await middleOf(t, `ui.find('Remover')`), 3, gap);
      await t.until('a barra', `!ui.top() && ui.isOn('Desfazer')`, 10_000);
      await t.sleep(900);
      expect(`${gap} ms: um pedido só`, 1, (await t.run('gate.asked')) - asked);
      expect(`${gap} ms: a tela fica`, '/colecao', await t.run('location.pathname'));
      await t.must('Desfazer');
      await t.settle();
      expect(`${gap} ms: voltou`, before, await t.bank());
    }
  },
  'dois toques seguidos em "Excluir local" não excluem': async (t) => {
    await t.run(`document.querySelector('a[href="/colecao"]').click()`);
    const tap = async (x, y) => {
      await t.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x, y }] });
      await t.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
    };
    const box = async (label) => JSON.parse(await t.run(`(() => { const box = ui.find('${label}').getBoundingClientRect(); return JSON.stringify([box.left, box.top, box.right, box.bottom]); })()`));
    for (const width of [360, 390]) {
      await t.send('Emulation.setDeviceMetricsOverride', { width, height: 740, deviceScaleFactor: 2, mobile: true });
      await t.until('o menu', `ui.press('Menu de Caixa B')`);
      await t.until('as ações', `ui.find('Excluir local')`);
      await t.sleep(300);
      const first = await box('Excluir local');
      await t.press('Excluir local');
      await t.sleep(300);
      const second = await box('Excluir');
      await t.closeAll();
      const [left, top, right, bottom] = [Math.max(first[0], second[0]), Math.max(first[1], second[1]), Math.min(first[2], second[2]), Math.min(first[3], second[3])];
      expect(`a ${width} px os dois se cobrem`, true, right > left && bottom > top);
      const at = [(left + right) / 2, (top + bottom) / 2];
      await t.until('o menu', `ui.press('Menu de Caixa B')`);
      await t.until('as ações', `ui.find('Excluir local')`);
      await t.sleep(300);
      const asked = await t.run('gate.asked');
      await tap(...at);
      await tap(...at);
      await t.sleep(400);
      expect(`a ${width} px nada se pede`, asked, await t.run('gate.asked'));
      expect('pergunta', true, await t.run(`ui.text(ui.top()).includes('Isto não tem desfazer')`));
      await t.closeAll();
    }
    await t.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    // Com o teclado: a tecla segurada não passa ao botão que ganhar o foco.
    await t.until('o menu', `ui.press('Menu de Caixa B')`);
    await t.until('as ações', `ui.find('Renomear')`);
    await t.sleep(300);
    await t.run(`ui.find('Renomear').focus()`);
    await t.hold('Enter', 13);
    for (let left = 4; left; left -= 1) {
      await t.sleep(100);
      await t.hold('Enter', 13, true);
    }
    await t.send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13 });
    await t.sleep(400);
    expect('o nome espera', true, await t.run(`!!ui.top()?.querySelector('.place-form input')`));
    // O toque de depois da pausa vale.
    await t.sleep(400);
    await t.touch(`ui.find('Cancelar')`);
    await t.until('fechou', '!ui.top()');
    // Ele fechou a janela: o toque seguinte só vale depois de outra pausa.
    await t.sleep(700);
    expect('as cartas ficam', 'Alfa 1 Caixa A, Beta 2 Caixa A, Delta 1 Caixa B, Gama 3 Caixa B', await t.bank());
  },
  'os toques que sobram ao fechar uma janela não caem no que está por baixo': async (t) => {
    await t.run(`globalThis.under = 0; document.addEventListener('click', (event) => { if (!event.target.closest('dialog:not(.viewer)')) under += 1; })`);
    const spot = async (one, side) => JSON.parse(await t.run(`(() => { const box = (${one}).getBoundingClientRect(); return JSON.stringify([${side ? 'box.right - 30' : 'box.x + box.width / 2'}, box.y + box.height / 2]); })()`));
    /** Três toques com o dedo no mesmo ponto, com `gap` milissegundos entre eles. */
    const thrice = async ([x, y], gap) => {
      await t.run('under = 0');
      const sent = [];
      for (let left = 3; left; left -= 1) {
        sent.push(t.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x, y }] }));
        sent.push(t.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] }));
        await t.sleep(gap);
      }
      await Promise.all(sent);
    };
    const move = async (what, place, gap, side) => {
      await t.press('Mover');
      await t.until('os locais', `ui.top()?.querySelector('.places')`);
      await t.sleep(700);
      const [open, asked] = [await t.run(`document.querySelectorAll('dialog[open]').length`), await t.run('gate.asked')];
      await thrice(await spot(`ui.find('${place}')`, side), gap);
      await t.settle();
      await t.sleep(400);
      expect(`${what}, ${gap} ms: na página`, 0, await t.run('under'));
      expect(`${what}, ${gap} ms: pedidos`, 1, (await t.run('gate.asked')) - asked);
      expect(`${what}, ${gap} ms: janelas`, open - 1, await t.run(`document.querySelectorAll('dialog[open]').length`));
      expect(`${what}, ${gap} ms: "− n +" aberto`, 0, await t.run(`document.querySelectorAll('.line .line-steps').length`));
      expect(`${what}, ${gap} ms: as cópias`, 1, await t.total('Alfa'));
    };
    for (const gap of [12, 100, 180, 250]) {
      await t.place('Caixa A');
      await t.view('Alfa');
      await move('sobre a ampliada', 'Caixa B', gap, false);
      await t.closeAll();
      await t.place('Caixa B');
      await t.press('Selecionar várias');
      await t.until('a marca', `ui.touch('Alfa', 1)`);
      await move('sobre a lista', 'Caixa A', gap, true);
      await t.sleep(700);
    }
    // Depois da pausa o toque vale, e o do teclado vale sempre.
    await t.place('Caixa A');
    await t.view('Alfa');
    await t.touch(`ui.find('Mover')`);
    await t.until('o toque abre', `ui.top()?.querySelector('.places')`);
    await t.sleep(700);
    await t.touch(`ui.find('Cancelar')`);
    await t.until('fechou', `!ui.top()?.querySelector('.places')`);
    await t.run(`ui.find('Mover').focus()`);
    await t.enter();
    await t.until('o teclado abre já', `ui.top()?.querySelector('.places')`);
    await t.press('Cancelar');
    await t.closeAll();
    // A janela de um local, na tela dos locais.
    await t.run(`document.querySelector('a[href="/colecao"]').click()`);
    await t.menu('Caixa B', 'Renomear');
    await t.sleep(700);
    await thrice(await spot(`ui.find('Cancelar')`), 100);
    await t.sleep(600);
    expect('a janela do local: na página', 0, await t.run('under'));
    expect('a tela dos locais fica', '/colecao', await t.run('location.pathname'));
    await t.sleep(700);
  },
  'o nome que já existe no banco não se cria, e nada se move': async (t) => {
    await t.place('Caixa A');
    await t.run(`places({ create_location: { name: 'Fichário' } }, true)`);
    await t.view('Alfa');
    await t.press('Mover');
    await t.must('Novo local…');
    await named(t, 'FICHARIO');
    await t.settle();
    expect('diz de quem é', true, await t.run(`ui.text(ui.top()).includes('Já existe um local com este nome: "Fichário"')`));
    expect('com o que se escreveu', 'FICHARIO', await t.run(`ui.top().querySelector('.place-form input').value`));
    expect('não moveu', 'Alfa 1 Caixa A', await t.bank('Alfa'));
    await t.closeAll();
    await t.closeAll();
  },
  'o nome que mudou no banco não se troca sem ser visto': async (t) => {
    await t.run(`document.querySelector('a[href="/colecao"]').click()`);
    const id = await t.run(`places({ create_location: { name: 'Pasta' } })`);
    await t.menu('Pasta', 'Renomear');
    await t.until('o campo', `ui.top()?.querySelector('.place-form input')`);
    await t.run(`places({ rename_location: { location: '${id}', name: 'Pasta azul' } }, true)`);
    const asked = await t.run('gate.asked');
    await named(t, 'Pasta nova');
    await t.settle();
    expect('nada pedido', asked, await t.run('gate.asked'));
    expect('mostra o de agora', true, await t.run(`ui.text(ui.top()).includes('agora se chama "Pasta azul"')`));
    expect('com o que se escreveu', 'Pasta nova', await t.run(`ui.top().querySelector('.place-form input').value`));
    await t.must('Salvar');
    await t.until('o outro toque grava', `!ui.top() && ui.find('Menu de Pasta nova')`);
  },
  'o banco que sai e volta fecha as janelas em que se decide olhando': async (t) => {
    await t.run(`document.querySelector('a[href="/colecao"]').click()`);
    const says = 'A coleção pode ter mudado: abra de novo';
    const again = async (what) => {
      const asked = await t.run('gate.asked');
      await t.run('takeOver([])');
      await t.sleep(1000);
      expect(`${what}: a página diz`, true, await t.run(`ui.text(ui.top()).includes('${says}')`));
      await t.closeAll();
      expect(`${what}: fechou`, false, await t.run('!!ui.top()'));
      expect(`${what}: nada pedido`, asked, await t.run('gate.asked'));
    };
    await t.until('o menu', `ui.press('Menu de Caixa B')`);
    await t.until('as ações', `ui.find('Excluir local')`);
    await again('o menu');
    await t.menu('Caixa B', 'Excluir local');
    await again('excluir');
    await t.menu('Caixa B', 'Ordenar locais');
    await t.press('Subir Caixa B');
    await again('ordenar');
    // O nome continua no campo, e se confere na hora de gravar.
    await t.menu('Caixa B', 'Renomear');
    await t.until('o campo', `ui.top()?.querySelector('.place-form input')`);
    await t.run(`(() => { const field = ui.top().querySelector('input'); field.value = 'Caixa D'; field.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    await t.run('takeOver([])');
    await t.sleep(1000);
    expect('o nome fica', 'Caixa D', await t.run(`ui.top()?.querySelector('.place-form input')?.value`));
    await t.must('Salvar');
    await t.until('renomeado', `!ui.top() && ui.find('Menu de Caixa D')`);
  },
  'o local criado de dentro de "Mover", com o banco que saiu, não leva as cartas': async (t) => {
    const open = async () => {
      await t.view('Beta');
      await t.press('Mover');
      await t.must('Novo local…');
      await t.until('o campo', `ui.top()?.querySelector('.place-form input')`);
      await t.run('takeOver([])');
      await t.sleep(1000);
      expect('a do nome fica', true, await t.run(`!!ui.top()?.querySelector('.place-form input')`));
    };
    await t.place('Caixa A');
    await open();
    await named(t, 'Caixa N');
    await t.settle();
    await t.sleep(600);
    expect('fechou as duas', 'Beta', await t.run('ui.viewed()'));
    expect('diz', true, await t.run(`/"Caixa N": Local criado, e as cartas não foram movidas/.test(ui.text(ui.top()))`));
    expect('não moveu', 'Beta 2 Caixa A', await t.bank('Beta'));
    await t.closeAll();
    await t.closeAll();
    await open();
    await t.press('Cancelar');
    await t.sleep(600);
    expect('desistir também fecha a de mover', 'Beta', await t.run('ui.viewed()'));
    await t.closeAll();
    await t.closeAll();
    await t.view('Beta');
    await moveTo(t, 'Caixa N');
    await t.settle();
    expect('aberta de novo, move', 'Beta 2 Caixa N', await t.bank('Beta'));
    await t.closeAll();
  },
  'com os locais ainda por reler, não se escolhe para onde mover nem se abre o menu': async (t) => {
    const old = await t.run(`places({ create_location: { name: 'Destino' } })`);
    await t.place('Toda a coleção');
    await t.until('a linha', `ui.line('Gama')`);
    await t.run(`places({ rename_location: { location: '${old}', name: 'Antigo' } }, true)`);
    await t.run(`places({ create_location: { name: 'Destino' } }, true)`);
    await t.run('gate.noShelves = true');
    await t.run('takeOver([])');
    await t.sleep(1000);
    await t.view('Gama');
    expect('as cartas chegaram, os locais não: mover espera', false, await t.press('Mover'));
    expect('e editar', false, await t.press('Editar'));
    await t.closeAll();
    await t.run(`document.querySelector('a[href="/colecao"]').click()`);
    await t.sleep(400);
    await t.run('gate.noShelves = false');
    await t.until('os locais', `document.querySelector('.deck-tile') || (ui.press('Tentar de novo'), false)`);
    await t.run('gate.noShelves = true');
    await t.run('takeOver([])');
    await t.sleep(1000);
    expect('o menu espera', false, await t.press('Menu de Destino'));
    expect('nenhuma janela', false, await t.run('!!ui.top()'));
    await t.run('gate.noShelves = false');
    await t.must('Tentar de novo');
    await t.until('o menu volta', `ui.isOn('Menu de Destino')`);
    await t.place('Toda a coleção');
    await t.view('Gama');
    await moveTo(t, 'Destino');
    await t.settle();
    await t.closeAll();
    await t.closeAll();
    expect('foi ao que tem o nome agora', 'Gama 3 Destino', await t.bank('Gama'));
  },
  'o local criado depois de a janela fechar se diz, e que as cartas ficaram': async (t) => {
    await t.place('Toda a coleção');
    const before = await t.bank('Alfa');
    await t.view('Alfa');
    await t.press('Mover');
    await t.must('Novo local…');
    await t.until('o campo', `ui.top()?.querySelector('.place-form input')`);
    await t.run('takeOver([])');
    await t.sleep(1000);
    await t.shut();
    await named(t, 'Gaveta');
    await t.until('o pedido', 'gate.held.length');
    await t.press('Cancelar');
    await t.sleep(600);
    await t.settle();
    let said = '';
    for (let left = 5; left && (await t.run(`!!ui.top()`)); left -= 1) {
      said += await t.run('ui.text(ui.top())');
      await t.press('Fechar');
      await t.sleep(400);
    }
    expect('diz os dois', true, said.includes('"Gaveta": Local criado, e as cartas não foram movidas'));
    expect('não moveu', before, await t.bank('Alfa'));
    await t.run(`document.querySelector('a[href="/colecao"]').click()`);
    await t.until('ele existe', `ui.find('Menu de Gaveta')`);
  },
  'o Enter segurado ao salvar um nome não confirma o que apareceu depois': async (t) => {
    await t.run(`document.querySelector('a[href="/colecao"]').click()`);
    const id = await t.run(`places({ create_location: { name: 'Estojo' } })`);
    await t.menu('Estojo', 'Renomear');
    await t.until('o campo', `ui.top()?.querySelector('.place-form input')`);
    await t.run(`places({ rename_location: { location: '${id}', name: 'Estojo azul' } }, true)`);
    await t.run(`(() => { const field = ui.top().querySelector('input'); field.value = 'Estojo novo'; field.dispatchEvent(new Event('input', { bubbles: true })); field.focus(); })()`);
    const asked = await t.run('gate.asked');
    await t.hold('Enter', 13);
    for (let left = 10; left; left -= 1) {
      await t.sleep(80);
      await t.hold('Enter', 13, true);
    }
    const up = { type: 'keyUp', key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13 };
    await t.send('Input.dispatchKeyEvent', up);
    await t.sleep(400);
    expect('nada pedido', asked, await t.run('gate.asked'));
    expect('mostra o de agora', true, await t.run(`ui.text(ui.top()).includes('agora se chama "Estojo azul"')`));
    await t.hold('Enter', 13);
    await t.send('Input.dispatchKeyEvent', up);
    await t.until('apertado de novo, grava', `!ui.top() && ui.find('Menu de Estojo novo')`);
  },
  'o número escrito não se grava nem se perde calado com as janelas dos locais': async (t) => {
    await t.place('Caixa A');
    const before = refused;
    expect('escreveu', true, await t.run(`ui.writeIn('Alfa', '9')`));
    await t.run(`document.querySelector('a[href="/colecao"]').click()`);
    await t.until('os locais', `document.querySelector('.deck-tile')`);
    await t.sleep(400);
    expect('sair da tela diz', 1, refused - before);
    await t.closeAll();
    await t.menu('Caixa A', 'Renomear');
    await named(t, 'Caixa C');
    await t.until('renomeado', `!ui.top() && ui.find('Menu de Caixa C')`);
    expect('nada se gravou', 'Alfa 1 Caixa C', await t.bank('Alfa'));
  },
  'com mudanças na fila a pergunta espera, e mostra a conta de depois delas': async (t) => {
    const name = 'Fila';
    await shelfOf(t, name);
    for (const [what, taps, copies] of [['troca com o mesmo total', [['Urze', 'Uma a menos'], ['Vime', 'Uma a mais']], 3], ['uma a mais', [['Vime', 'Uma a mais']], 4]]) {
      await t.place(name);
      await t.shut();
      for (const tap of taps) expect(`${what}: ${tap}`, true, await t.sign(...tap));
      await t.run(`document.querySelector('a[href="/colecao"]').click()`);
      await t.menu(name, 'Remover as cartas');
      await t.sleep(700);
      expect(`${what}: espera`, 'true', await t.run(`ui.find('Espere…')?.getAttribute('aria-disabled')`));
      const asked = await t.run('gate.asked');
      await t.touch(`ui.find('Espere…')`);
      await t.settle();
      await says(t, `${copies} cartas saem`);
      await t.until(`${what}: dá para confirmar`, `ui.isOn('Remover')`);
      if (copies === 4) await says(t, 'Este local mudou enquanto isso. Confira.');
      expect(`${what}: o toque da espera não pediu nada`, asked + taps.length - 1, await t.run('gate.asked'));
      const before = await within(t, name);
      await t.must('Remover');
      await t.until('a barra', `!ui.top() && ui.bar().includes('Fora da coleção: ${copies} cartas') && ui.isOn('Desfazer')`);
      expect(`${what}: saíram`, '', await within(t, name));
      await t.must('Desfazer');
      await t.settle();
      expect(`${what}: voltaram`, before, await within(t, name));
    }
    expect('as duas mudanças entraram', 'Urze 1, Vime 3', await within(t, name));
  },
  'a pergunta que mudou pede um toque novo, do dedo e do teclado': async (t) => {
    const name = 'Dedo';
    await shelfOf(t, name);
    await t.run(`document.querySelector('a[href="/colecao"]').click()`);
    let copies = 2;
    for (const [action, label] of [['Remover as cartas', 'Remover'], ['Excluir local', 'Excluir']]) {
      for (const gap of [0, 60, 150, 300, 'Enter']) {
        const what = `${label}, ${gap}`;
        await t.menu(name, action);
        await t.sleep(700);
        copies += 1;
        await t.run(`change('Urze', ${copies}, true)`);
        const asked = await t.run('gate.asked');
        if (gap === 'Enter') {
          await t.run(`ui.find('${label}').focus()`);
          await t.enter();
          await t.enter();
        } else {
          await fingers(t, await middleOf(t, `ui.find('${label}')`), 2, gap);
        }
        await says(t, 'Este local mudou enquanto isso. Confira e toque de novo.');
        await says(t, `${copies + 1} cartas`);
        await t.sleep(700);
        expect(`${what}: nada pedido`, asked, await t.run('gate.asked'));
        expect(`${what}: o foco no texto`, true, await t.run(`document.activeElement.classList.contains('dialog-start')`));
        expect(`${what}: ainda pergunta`, true, await t.run(`ui.isOn('${label}')`));
        await t.closeAll();
      }
    }
    expect('todas lá', `Urze ${copies}, Vime 1`, await within(t, name));
    await t.run(`change('Urze', ${copies})`);
    await t.sleep(1000);
    await t.closeAll();
  },
  'depois de confirmar, a janela só fecha com a resposta ou se o banco demora, e a remoção segue': async (t) => {
    const name = 'Espera';
    await shelfOf(t, name);
    const shelves = () => t.run(`document.querySelector('a[href="/colecao"]').click()`);
    await shelves();
    const start = async () => {
      await t.menu(name, 'Remover as cartas');
      await t.sleep(700);
      await t.shut();
      await t.must('Remover');
      await t.until('o pedido', 'gate.held.length');
    };
    const isStuck = async (what) => {
      await t.sleep(500);
      expect(`${what}: a janela fica`, true, await t.run(`ui.text(ui.top()).includes('Gravando…')`));
      expect(`${what}: a tela fica`, '/colecao', await t.run('location.pathname'));
    };
    await start();
    expect('nada diz "Cancelar"', false, await t.run(`ui.text(ui.top()).includes('Cancelar')`));
    expect('fechar espera', false, await t.run(`ui.isOn('Voltar')`));
    await t.touch(`ui.find('Voltar')`);
    await isStuck('o botão');
    // O navegador só deixa segurar o primeiro Esc sem outro gesto.
    for (const time of [1, 2, 3]) {
      await t.escape();
      await isStuck(`Esc ${time}`);
    }
    for (const time of [1, 2]) {
      await t.run('history.back()');
      await isStuck(`voltar ${time}`);
    }
    await tapAt(t, [195, 12]);
    await isStuck('o toque fora');
    await t.release();
    await t.run('gate.open()');
    await t.until('a barra', `!ui.top() && ui.bar().includes('Fora da coleção: 3 cartas') && ui.isOn('Desfazer')`);
    await t.must('Desfazer');
    await t.settle();
    // O histórico ficou no lugar: a janela seguinte abre e fecha, e a tela é a mesma.
    await t.menu(name, 'Remover as cartas');
    await t.run('history.back()');
    await t.until('o voltar fecha a que não grava', '!ui.top()');
    expect('na mesma tela', '/colecao', await t.run('location.pathname'));
    // O banco não responde: dá para sair, e o que se pediu continua.
    await start();
    await t.until('dá para fechar', `ui.isOn('Voltar')`, 15_000);
    await says(t, 'Voltar não cancela: o pedido continua.');
    await pictures(t, 'demora');
    await t.must('Voltar');
    await t.until('fechou', '!ui.top()');
    await t.place('Toda a coleção');
    await t.settle();
    await t.until('a barra da outra tela diz', `ui.bar().includes('Fora da coleção: 3 cartas') && ui.isOn('Desfazer')`);
    expect('saíram', '', await within(t, name));
    await t.must('Desfazer');
    await t.settle();
    expect('voltaram', 'Urze 2, Vime 1', await within(t, name));
    await shelves();
  },
  'a leitura de antes de remover que não responde também solta a janela': async (t) => {
    const name = 'Trava';
    await shelfOf(t, name);
    await t.run(`document.querySelector('a[href="/colecao"]').click()`);
    for (const [what, call] of [['os locais', '{"Collection":{"shelves"'], ['as cartas', '{"Parts":{"begin"']]) {
      await t.menu(name, 'Remover as cartas');
      await t.sleep(700);
      const asked = await t.run('gate.asked');
      await t.run(`gate.stalls = ${JSON.stringify(call)}`);
      await t.must('Remover');
      await t.until(`${what}: a leitura presa`, 'gate.stalled.length');
      await t.escape();
      expect(`${what}: antes do prazo a janela fica`, true, await t.run(`ui.text(ui.top()).includes('Gravando…') && !ui.isOn('Voltar')`));
      await t.until(`${what}: dá para sair`, `ui.isOn('Voltar')`, 15_000);
      await says(t, 'Voltar não cancela: o pedido continua.');
      expect(`${what}: nada se gravou ainda`, asked, await t.run('gate.asked'));
      await t.must('Voltar');
      await t.until('fechou', '!ui.top()');
      await t.run('gate.free()');
      await t.until(`${what}: o pedido seguiu`, `ui.bar().includes('Fora da coleção: 3 cartas') && ui.isOn('Desfazer')`, 10_000);
      await t.must('Desfazer');
      await t.settle();
      expect(`${what}: voltaram`, 'Urze 2, Vime 1', await within(t, name));
    }
  },
  'remover pergunta de novo se o local mudou, e a resposta que falha ou se perde se diz': async (t) => {
    const name = 'Perda';
    await shelfOf(t, name);
    await t.run(`document.querySelector('a[href="/colecao"]').click()`);
    const before = await t.bank();
    await t.menu(name, 'Remover as cartas');
    await t.run(`change('Urze', 3, true)`);
    await t.shut();
    await t.must('Remover');
    await says(t, 'Este local mudou enquanto isso. Confira e toque de novo.');
    await says(t, '4 cartas saem');
    await pictures(t, 'mudou');
    expect('nada pedido', '', await t.waiting());
    await t.sleep(700);
    await t.must('Remover');
    expect('parado enquanto grava', 'true', await t.run(`ui.find('Gravando…').getAttribute('aria-disabled')`));
    await pictures(t, 'gravando');
    await t.release('falha');
    await says(t, 'Nada foi mudado');
    expect('todas lá', 'Urze 3, Vime 1', await within(t, name));
    await t.must('Remover');
    await t.release('perdida');
    await t.run('gate.isShut = false');
    // Entrou, e o desfazer se perdeu com a resposta.
    await t.until('a barra', `!ui.top() && ui.bar().includes('Fora da coleção: 4 cartas, de "${name}". O "Desfazer" se perdeu')`, 10_000);
    await pictures(t, 'perdeu');
    expect('sem desfazer', false, await t.run(`ui.isOn('Desfazer') ?? false`));
    expect('saíram', '', await within(t, name));
    expect('só elas', before.split(', ').filter((line) => !line.endsWith(` ${name}`)).join(', '), await t.bank());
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
 * O que o banco tem de ter, pelo que a pessoa fez, e não pelo que a página pediu: cada toque num
 * sinal é uma cópia, "Remover" leva as que a tela mostrava, e "Desfazer" volta ao que estava
 * guardado aqui. Solta as gravações e confere cada uma, pela chave, o local e o número.
 */
function ledger(t, start) {
  /** Os toques que a página aceitou e ainda não valeram: a linha, e um a mais ou a menos. */
  let taps = [];
  const failed = new Map();
  /** O que se acabou de pedir e vai sozinho, e o que cada pedido já visto queria: ele pode voltar. */
  let intent = null;
  let earlier = null;
  const intend = (one) => { [earlier, intent] = [intent, one]; };
  const intents = new Map();
  /** As linhas, por chave: `{ name, copies, place }`. */
  let lines = start;
  /** O que havia antes de cada mudança que ainda se pode desfazer, e de que linha ela era. */
  let steps = [];
  const plain = (lines) => [...lines].map(([key, { name, copies, place }]) => `${name} ${copies} ${place} ${key}`).sort().join('\n');
  const same = (one, other) => one.name.toLowerCase() === other.name.toLowerCase() && one.copies === other.copies && one.place === other.place;
  const put = (lines, key, line) => {
    if (line?.copies) lines.set(key, line);
    else lines.delete(key);
  };
  return {
    lines: () => lines,
    tap(key, by, isTyped) {
      // No máximo, o "+" não muda nada.
      if (!isTyped && by === 1 && this.number(key) >= MOST) return;
      taps.push({ key, by });
    },
    /** O número desta linha, com os toques que ainda não valeram. */
    number: (key) => taps.filter((tap) => tap.key === key).reduce((sum, tap) => sum + tap.by, lines.get(key)?.copies ?? 0),
    /** Estas linhas, pela chave. */
    remove: intend,
    /** Que linhas, para onde vão, e quantas cópias: vazio, todas. */
    move: (keys, place, count) => intend({ keys, place, count: Number(count) }),
    /** As linhas com toques que ainda não valeram, e quanto eles somam. */
    pending() {
      const sums = new Map();
      for (const { key, by } of taps) sums.set(key, (sums.get(key) ?? 0) + by);
      return sums;
    },
    /** Os primeiros toques nesta linha caíram, e a página disse. */
    fall(key, count) {
      const gone = taps.filter((tap) => tap.key === key).slice(0, count);
      taps = taps.filter((tap) => !gone.includes(tap));
    },
    taps: (key) => taps.filter((tap) => tap.key === key).length,
    /** A página não aceitou: continua valendo o de antes. */
    drop: () => { intent = earlier; },
    /** Outra aba deixou estas linhas com estes números. */
    outside(changes) {
      for (const [key, copies] of changes) {
        // Com o número que ela já tinha, nada mudou.
        if (lines.get(key)?.copies === copies) continue;
        put(lines, key, { ...lines.get(key), copies });
        for (const step of steps) {
          if (step.keys.includes(key)) step.isBroken = true;
          else put(step.before, key, { ...step.before.get(key), copies });
        }
      }
    },
    /** O toque em "Desfazer", com o que a barra dizia. */
    undo(bar) {
      const one = steps.at(-1);
      expect(`desfazer "${bar}": havia o quê`, true, one !== undefined);
      const first = Number(bar.match(/: de (\d+) para \d+/)?.[1]);
      const run = one.key ? steps.slice(steps.findLastIndex((step) => step.key !== one.key) + 1) : [one];
      // Os toques seguidos na mesma linha se desfazem de uma vez, até o número que a barra diz. Da
      // última cópia ela não diz quantas eram: vale um dos números que a linha teve.
      const from = first ? run.findLast((step) => step.before.get(one.key)?.copies === first) : one;
      const used = from ? run.slice(run.indexOf(from)) : run;
      const isBroken = used.some((step) => step.isBroken);
      expect(`desfazer "${bar}": o número de antes`, true, isBroken || from !== undefined);
      if (isBroken) return intend({ isBroken, back: [] });
      const keys = [...new Set([...from.before.keys(), ...lines.keys()])];
      const back = keys.filter((key) => JSON.stringify(from.before.get(key)) !== JSON.stringify(lines.get(key)));
      return intend({
        back: back.map((key) => [key, from.before.get(key)]),
        last: one.key && !first ? { key: one.key, any: run.map((step) => step.before.get(one.key).copies) } : null,
      });
    },
    /** Nenhum toque que a página aceitou ficou sem efeito nem explicação? */
    done() {
      const left = new Map();
      for (const { key, by } of taps) left.set(key, (left.get(key) ?? 0) + by);
      expect('os toques sem efeito', '', [...left].filter(([, by]) => by).map(([key, by]) => `${lines.get(key)?.name}: ${by}`).join(', '));
    },
    async release(how) {
      const call = await t.run('gate.held[0]?.call');
      if (!call) return false;
      const [[what, args]] = Object.entries(JSON.parse(call).Collection);
      const before = lines;
      const after = new Map(lines);
      /** As linhas de que a chave não se sabe, e quais pode ser. */
      const either = [];
      const id = args.card ?? '';
      const asked = intent ?? intents.get(call);
      intents.set(call, asked);
      intent = null;
      if (what === 'set_quantity') {
        const wanted = args.quantity - before.get(id).copies;
        const mine = taps.filter(({ key }) => key === id);
        // O pedido leva os toques até ali, na ordem, ou é a que falhou e se repetiu.
        const upTo = (count) => mine.slice(0, count).reduce((sum, tap) => sum + tap.by, 0);
        const counts = mine.map((_, at) => at + 1);
        let count = counts.find((count) => upTo(count) === wanted);
        if (count === undefined && failed.get(id) === wanted) count = 0;
        expect(`${call}: a mudança de ${before.get(id).name} ${before.get(id).copies} é a dos toques (${mine.map((tap) => tap.by)})`, true, count !== undefined);
        const used = mine.slice(0, count);
        failed.delete(id);
        // As seguintes da mesma linha caem com a que falha, ou com a que não se sabe se entrou.
        const gone = how === 'falha' || how === 'cega' ? mine : used;
        taps = taps.filter((tap) => !gone.includes(tap));
        if (how === 'falha') failed.set(id, wanted);
        put(after, id, { ...before.get(id), copies: args.quantity });
      } else if (what === 'remove_cards') {
        expect(`${what}: as que a tela mostrava`, [...asked].sort().join(), [...args.cards].sort().join());
        for (const key of args.cards) after.delete(key);
      } else if (what === 'restore') {
        for (const [key, line] of asked.back) put(after, key, line);
      } else {
        const some = args.copies ?? args.cards.map((card) => ({ card, quantity: before.get(card).copies }));
        const moved = asked.keys.filter((key) => before.get(key).place !== asked.place);
        expect(`${what}: as linhas em que se tocou`, moved.sort().join(), some.map(({ card }) => card).filter((card) => before.get(card).place !== asked.place).sort().join());
        for (const { card, quantity } of some) {
          const { name, place, copies } = before.get(card);
          if (place === asked.place) continue;
          expect(`${what}: quantas`, asked.count || copies, quantity);
          const twin = [...after].find(([, line]) => line.place === asked.place && line.name.toLowerCase() === name.toLowerCase());
          const isAll = copies === quantity;
          put(after, card, { name, place, copies: copies - quantity });
          // Ao se juntarem, o banco escolhe a chave de uma das duas. A parte que se separa ganha outra.
          if (twin) {
            put(after, twin[0], { ...twin[1], copies: twin[1].copies + quantity });
            either.push([twin[0], isAll ? [twin[0], card] : [twin[0]]]);
          } else if (isAll) put(after, card, { name, copies, place: asked.place });
          else {
            put(after, 'nova', { name, copies: quantity, place: asked.place });
            either.push(['nova', null]);
          }
        }
      }
      await t.run(`gate.let('${how}')`);
      const now = await bankOf(t);
      const wanted = how === 'falha' || asked?.isBroken ? before : after;
      const title = `${call} (${how}): o banco`;
      if (wanted === after && asked?.last && after.has(asked.last.key)) {
        const found = now.get(asked.last.key);
        expect(`${title}, a última cópia que voltou`, true, asked.last.any.includes(found?.copies));
        after.set(asked.last.key, { ...after.get(asked.last.key), copies: found.copies });
      }
      if (wanted === after) {
        for (const [key, allowed] of either) {
          const found = [...now].find(([other, line]) => (allowed ? allowed.includes(other) : !before.has(other)) && same(line, after.get(key)));
          expect(`${title}, a linha que recebeu\n${plain(now)}`, true, found !== undefined);
          after.delete(key);
          after.set(...found);
        }
      }
      expect(title, plain(wanted), plain(now));
      const keys = [...new Set([...before.keys(), ...now.keys()])].filter((key) => JSON.stringify(before.get(key)) !== JSON.stringify(now.get(key)));
      if (what === 'restore' && wanted === after) steps = [];
      else if (wanted === after) steps = [...steps, { before: new Map(before), keys, key: what === 'set_quantity' && id }];
      lines = now;
      return what;
    },
  };
}

/** As linhas do banco, por chave. */
const bankOf = async (t) => new Map(JSON.parse(await t.run('inBank()')).map(([name, copies, place, key]) => [key, { name, copies, place }]));

/** Toques sorteados, sem esperar as respostas, que se soltam, se perdem ou falham à sorte. */
async function draw(t, seed) {
  const roll = dice(seed);
  const pick = (list) => list[roll(list.length)];
  const story = [];
  const counted = {};
  const count = (what) => { counted[what] = (counted[what] ?? 0) + 1; };
  const places = ['Caixa A', 'Caixa B', 'Sem local', 'Toda a coleção'];
  let place = 'Caixa A';
  const book = ledger(t, await bankOf(t));
  /** A que se aceitou repetir com a fila ocupada: quantas gravações e avisos havia, sem os dela. */
  let owed = null;
  const heard = async () => (await t.run('gate.asked')) + told;
  /** Até a página gravar ou dizer por que não. */
  const answered = async (what, before) => {
    for (let tries = 30; tries; tries -= 1) {
      if ((await heard()) > before) return;
      await t.run('gate.part()');
      await sleep(100);
    }
    throw new Error(`${what}: nem gravou nem disse por quê`);
  };
  const release = async (how) => {
    const before = await heard();
    const what = await book.release(how);
    if (what) story.push(`  ${what}: ${how}`);
    if (what) count(`${what} ${how}`);
    await sleep(what ? 50 + roll(300) : 0);
    // A que falha, ou de que não se sabe, também dá um aviso, e não é o da que espera.
    if (what && owed !== null) owed += (how === 'falha' || how === 'cega' || (how === 'perdida' && what === 'restore') ? 1 : 0);
    // A repetida já pode ter ido, e ser a que se soltou agora.
    if (what && owed !== null && !(await t.run('gate.held.length'))) {
      const least = owed;
      owed = null;
      await answered('repetir, depois da que estava indo', least);
    }
    return what;
  };
  /** Um toque, e se a página o aceitou. */
  const act = async (text, run) => {
    const done = await run();
    if (done) story.push(text);
    if (done) count(text.split(':')[0]);
    return done;
  };
  /** Um toque que vai sozinho: ou a gravação sai logo, ou a página diz por que não. */
  const alone = async (text, run) => {
    const before = await heard();
    const done = await act(text, run);
    if (done) await answered(text, before);
    return done;
  };
  /** Escreve um número aos poucos, com respostas e leituras chegando no meio, e o grava ou larga.
   * Só vale o que se gravou, inteiro e sobre o que se via, ou a página diz que não valeu. */
  const write = async (name, key, isIn) => {
    const number = pick([roll(9) + 1, roll(9) + 1, 10 + roll(90), MOST - roll(3)]);
    const text = `${pick(['', '0'])}${number}`;
    const field = `ui.field('${name}')`;
    if (!key || (isIn && !(await t.run(`!!${field}`)))) return;
    const shown = book.number(key);
    const before = refused;
    const writing = () => t.run('ui.writing()');
    if (!(await t.run(isIn ? `(ui.type('${text[0]}'), true)` : `ui.writeIn('${name}', '${text[0]}')`))) return;
    const end = pick(['Gravar quantidade', 'Gravar quantidade', 'Enter', 'Enter', 'Cancelar a escrita', 'Escape']);
    story.push(`escreve: ${name} ${text}, sobre ${shown}, e "${end}"`);
    count('escreve');
    let last = text[0];
    /** Um aviso pode ter aberto por cima. Sem o campo, a página largou o que se escrevia. */
    const isOpen = async () => {
      if (!isIn && (await t.run('!!ui.top()'))) await t.press('Fechar');
      await sleep(300);
      return (await writing()) !== null;
    };
    for (const one of text.slice(1)) {
      if (roll(3)) await release(pick(['ok', 'ok', 'falha', 'perdida']));
      if (roll(2)) await t.run('gate.part()');
      if (roll(3) === 0) await t.run(pick(['document.activeElement.blur()', isIn ? 'document.activeElement.blur()' : 'ui.outside()']));
      if (!(await isOpen())) break;
      if (await t.run(`ui.more('${one}', '${name}')`)) last += one;
    }
    // Sem poder gravar, o que se escreve fica até poder.
    for (let left = 60; left && (await isOpen()); left -= 1) {
      expect('o que se escreve', last, await writing());
      const base = book.number(key);
      const was = refused;
      if (end === 'Enter') {
        await t.run(`${field}?.focus()`);
        await t.enter();
      } else if (end === 'Escape') {
        await t.run(`${field}?.focus()`);
        await t.escape();
      } else await t.press(end);
      if ((await writing()) === null) {
        await sleep(200);
        if (!end.startsWith('Ca') && end !== 'Escape' && refused === was) {
          expect('gravou sobre o que se via', shown, base);
          book.tap(key, number - base, true);
          count('escreve e grava');
        } else expect(`"${end}" diz`, end === 'Enter' || end.startsWith('Gravar'), refused > was);
        return;
      }
      // Um aviso que abriu agora fica por cima do campo.
      if (isIn || !(await t.run('!!ui.top()'))) expect(`"${end}" sempre larga`, false, end === 'Escape' || end.startsWith('Ca'));
      await t.run('gate.part()');
      await release('ok');
    }
    expect(`${last} em ${name} saiu do campo: a página diz`, true, refused > before || Number(last) === (book.lines().get(key)?.copies ?? null));
    count('escreve e a página larga');
  };
  /** Tudo o que espera anda. */
  const FLOW = 'gate.most = 0; while (gate.parts.length) gate.part();';
  /** Outra aba fica com o banco com a fila ocupada, e muda, se há, uma linha que espera a vez. */
  const busy = async (viewed) => {
    const going = JSON.parse(await t.run('gate.held[0].call')).Collection.set_quantity?.card;
    // Quase sempre, com um toque a mais noutra linha, que espera a vez.
    if (going && !(await t.run('!!ui.top()'))) {
      const names = await t.run(`[...document.querySelectorAll('.line .card-name')].map(ui.text).join('|')`);
      const name = pick(names.split('|'));
      const key = name && (await t.run(`ui.key('${name}')`));
      if (key && key !== going && (await act(`Uma a mais: ${name}`, () => t.sign(name, 'Uma a mais')))) book.tap(key, 1);
    }
    // As leituras param na primeira parte: a página ainda confere quando o banco troca de aba.
    await t.run('gate.most = 2');
    await book.release('perdida');
    const waiting = [...book.pending()].filter(([key, by]) => by && key !== going && book.lines().has(key)).map(([key]) => key);
    const key = pick(waiting.length ? waiting : [...book.lines().keys()]);
    // A que se soltou pode ter tirado todas.
    if (!key) return t.run(FLOW);
    const was = book.taps(key);
    const isWaiting = waiting.includes(key);
    // Um número a que os toques não chegam: a página não o confunde com o que havia.
    const copies = 40 + roll(50);
    const { name } = book.lines().get(key);
    const before = refused;
    const refusals = await t.run('ui.refusals()');
    const heardBefore = told;
    await t.run(`takeOver([['${key}', ${copies}]])`);
    book.outside([[key, copies]]);
    if (key === going) book.fall(key, was);
    story.push(`outra aba, com a fila ocupada: ${name} ${copies}${isWaiting ? ', que esperava' : ''}`);
    count('outra aba, com a fila ocupada');
    if (!isWaiting) {
      await t.run(FLOW);
      // Da que estava no banco já não se sabe se entrou: os toques seguintes caem até a página dizer.
      for (let left = 100; left && key === going && told === heardBefore; left -= 1) await sleep(50);
      // Se a página não sabe da que estava no banco, os toques seguintes na linha dela caem, e ela diz.
      for (let left = 100; left && key !== going && (await t.run('ui.isBusy() && !gate.held.length')); left -= 1) await sleep(50);
      if (going && key !== going && told > heardBefore) book.fall(going, book.taps(going));
      if (key === going) expect(`outra aba mudou ${name}, que estava no banco: a página diz`, true, told > heardBefore);
      return undefined;
    }
    let more = 0;
    for (let left = 200; left && refused === before; left -= 1) {
      await t.run('gate.part()');
      // As outras que esperavam vão antes dela.
      if (await t.run('gate.held.length')) await book.release('ok');
      const isOpen = await t.run('!!ui.top()');
      const mine = isOpen ? (await viewed())[0] : await t.run(`ui.key('${name}')`);
      if (mine === key && refused === before) {
        const done = await t.run(isOpen ? `ui.press('Uma a mais')` : `ui.sign('${name}', 'Uma a mais')`);
        // Depois da recusa, o toque já é sobre o número novo.
        if (done && (await t.run('ui.atTap')) === refusals) more += 1;
        else if (done) book.tap(key, 1);
      }
      await sleep(30);
    }
    expect(`outra aba mudou ${name}, que esperava: a página diz`, true, refused > before);
    if (more) count('toque enquanto confere');
    book.fall(key, was);
    return t.run(FLOW);
  };
  try {
    // Metade dos sorteios com a linha que muda de lugar a cada mudança.
    if (seed % 2) {
      await t.run(`(() => {
        const list = [...document.querySelectorAll('select')].find((list) => [...list.options].some((one) => one.text === 'Mais cópias primeiro'));
        list.selectedIndex = [...list.options].findIndex((one) => one.text === 'Mais cópias primeiro');
        list.dispatchEvent(new Event('change', { bubbles: true }));
      })()`);
    }
    await t.shut();
    for (let step = 0; step < STEPS; step += 1) {
      const names = await t.run(`[...document.querySelectorAll('.line .card-name')].map(ui.text).join('|')`);
      const name = pick(names.split('|'));
      const label = pick(['Uma a mais', 'Uma a mais', 'Uma a menos']);
      const by = label === 'Uma a mais' ? 1 : -1;
      const isIn = await t.run('!!ui.top()');
      /** A linha da carta aberta. */
      const viewed = async () => {
        const shown = await t.run('ui.shown()');
        return [...book.lines()].find(([, { name, place }]) => `${name}, ${place}` === shown) ?? [];
      };
      /** As linhas marcadas. */
      const picked = async () => JSON.parse(await t.run(`JSON.stringify([...document.querySelectorAll('.card-line.picked')].map((one) => one.closest('.line').dataset.key))`));
      // Parada, a carta aberta diz o número da linha dela.
      if (isIn && (await t.run(`!gate.held.length && !ui.isBusy() && !!ui.viewed() && !!ui.top().querySelector('.card-change')`))) {
        const [key, line] = await viewed();
        const field = await t.run('ui.count()');
        if (!(await t.run('ui.isBusy()'))) expect(`o número da carta aberta, ${await t.run('ui.shown()')} (${key})`, line?.copies, field);
      }
      const what = roll(14);
      if (what < 3 && name && !isIn) {
        const key = await t.run(`ui.key('${name}')`);
        if (await act(`${label}: ${name}`, () => t.sign(name, label))) book.tap(key, by);
      } else if (what < 6 && name && !isIn) {
        await act(`abre: ${name}`, () => t.run(`ui.view('${name}')`));
        await sleep(300);
      } else if (what < 6 && isIn) {
        // Duas cartas podem ter toques à espera ao mesmo tempo: o toque é da que está aberta.
        const [key, line] = await viewed();
        if (await act(`${label}: ${line?.name}, ${line?.place}, na ampliada`, () => t.press(label))) {
          expect('a carta aberta está no banco', true, key !== undefined);
          book.tap(key, by);
        }
      } else if (what < 8) {
        const to = pick(places.slice(0, 3));
        const count = pick(['', '1', '1']);
        const keys = isIn ? [(await viewed())[0]] : await picked();
        await alone(`mover: ${count || 'todas'} para ${to}`, () => moveTo(t, to, count, (most) => {
          // A carta de uma cópia só, e várias cartas, não têm quantas escolher.
          book.move(keys, to, most && Number(count) !== most ? count : '');
        }));
        await t.run(`ui.top()?.querySelector('.places') && ui.press('Cancelar')`);
        await sleep(300);
      } else if (what === 8) {
        // As marcadas, ou a da carta aberta.
        const keys = isIn ? [(await viewed())[0]] : await picked();
        const amount = await t.run('ui.amount()');
        book.remove(keys);
        if (await alone(`remover: ${amount}`, () => t.press('Remover'))) {
          expect('a barra e as linhas marcadas', amount, keys.reduce((sum, key) => sum + book.lines().get(key).copies, 0));
        } else book.drop();
        await sleep(300);
      } else if (what === 9) {
        const bar = await t.run('ui.bar()');
        await alone(`desfazer: ${bar}`, async () => {
          if (!(await t.run(`ui.isOn('Desfazer')`))) return false;
          book.undo(bar);
          return t.press('Desfazer');
        });
      } else if (what > 11 && owed === null) {
        if (isIn) await write((await viewed())[1]?.name, (await viewed())[0], true);
        else if (name && !(await t.run(`!!document.querySelector('.pick-bar')`))) await write(name, await t.run(`ui.key('${name}')`), false);
      } else if (what === 10 && !isIn) {
        if (await act('seleciona:', () => t.press('Selecionar várias'))) await t.press('Todas');
      } else {
        const isAlone = !(await t.run('gate.held.length'));
        const before = await heard();
        // Às vezes não dá para conferir.
        const isBlind = roll(4) === 0;
        if (isBlind && isAlone) await t.run('gate.blind = 1');
        if (await act(`repete: ${isBlind && isAlone ? 'sem poder conferir' : ''}`, () => t.press('Tentar de novo'))) {
          if (isAlone) await answered('repetir', before);
          else owed = before;
        } else await t.closeAll();
        await t.run('gate.blind = 0');
      }
      // As leituras vêm em partes, que chegam aos poucos.
      if (roll(6) === 0) await t.run('gate.most = gate.most ? 0 : 2');
      if (roll(2)) await t.run('gate.part()');
      // Outra aba muda uma linha, e o banco volta com um toque junto: ele não pode valer.
      if (roll(12) === 0 && !(await t.run('gate.held.length || ui.isBusy()')) && owed === null) {
        const key = pick([...book.lines().keys()]);
        const copies = 1 + roll(9);
        const tap = pick(['Uma a mais', 'Remover', 'Mover', 'Desfazer']);
        const asked = await t.run('gate.asked');
        await t.run(`takeOver([['${key}', ${copies}]], () => ui.press('${tap}'))`);
        book.outside([[key, copies]]);
        story.push(`outra aba: ${book.lines().get(key).name} ${copies}, e "${tap}"`);
        count('outra aba');
        await sleep(500);
        expect(`outra aba, e "${tap}" antes de reler`, asked, await t.run('gate.asked'));
      }
      // O mesmo com a fila ocupada: a que estava no banco entra, e a resposta dela se perde.
      // Com menos de três linhas a leitura vem inteira, e a página confere antes da troca.
      if (roll(5) === 0 && (await t.run('gate.held.length')) && owed === null && book.lines().size > 2) await busy(viewed);
      if (roll(4) > 0) await release(pick(['ok', 'ok', 'ok', 'falha', 'perdida', 'cega']));
      if (roll(8) === 0) {
        await t.closeAll();
        const from = place;
        place = pick(places);
        await act(`vai: ${place}`, async () => (await t.place(place), true));
        // Vai e volta já, com o que se pediu ainda sem resposta.
        if (roll(2)) {
          await act(`volta: ${from}`, async () => (await t.place(from), true));
          place = from;
        }
      }
    }
    await t.run('gate.most = 0; while (gate.parts.length) gate.part();');
    for (let calm = 0; calm < 3;) {
      calm = (await release('ok')) ? 0 : calm + 1;
      await sleep(300);
    }
    await t.closeAll();
    await sleep(1000);
    book.done();
    await t.same('no fim', place);
    expect('a página parou', false, await t.run('ui.isBusy()'));
  } catch (error) {
    error.message += `\n    ${story.join('\n    ')}`;
    throw error;
  }
  return Object.entries(counted).map(([what, times]) => `${times} ${what}`).join(', ');
}

/** Poucas linhas de muitas cópias, e pares que se juntam ao mudar de local. */
const DRAWN = [['Um', 6, 1], ['Dois', 5, 1], ['DOIS', 4, 2], ['Tres', 3, 1], ['Tres', 5, 2], ['Quatro', 1, 1], ['Cinco', 8, 2], ['Seis', 9998, 1], ['SEIS', 9997, 2]];

/** As de exportar. O Colosso chega com a edição e sem a ficha, que a rede não entrega antes do caso. */
const EXPORTED = [['Alfa', 2, 1], ['Beta, a "segunda"', 1, 1], ['=Gama', 1, 2], ['Ação', 3, null], [COLOSSUS, 3, 2, PRINTS[0].id]];
/** Põe a página para contar o que baixa: o nome, o tipo e o texto de cada arquivo. */
const watchFiles = (t) => t.run(`if (!globalThis.files) {
  globalThis.files = [];
  const blobs = new Map();
  const { createObjectURL } = URL;
  URL.createObjectURL = (blob) => { const url = createObjectURL(blob); blobs.set(url, blob); return url; };
  const { click } = HTMLAnchorElement.prototype;
  HTMLAnchorElement.prototype.click = function () {
    const blob = this.download && blobs.get(this.href);
    if (!blob) return click.call(this);
    const file = { name: this.download, mime: blob.type };
    files.push(file);
    // O \`text\` tiraria a marca de ordem de bytes.
    blob.arrayBuffer().then((bytes) => { file.text = new TextDecoder('utf-8', { ignoreBOM: true }).decode(bytes); });
    if (globalThis.keepsFiles) click.call(this);
  };
} files.length = 0;`);
const openExport = async (t) => {
  await t.must('Exportar');
  await t.until('a janela de exportar', `ui.top()?.querySelector('.file-said')`);
};
const fileSaid = `ui.text(ui.top()?.querySelector('.file-said'))`;
const exportButton = `[...ui.top().querySelectorAll('button')].at(-1)`;
const SENT = 'O arquivo foi para o navegador. Se não aparecer nos downloads, exporte de novo.';
/** Abre a janela e espera as cartas. */
const readyToExport = async (t) => {
  await watchFiles(t);
  await openExport(t);
  await t.until('as cartas lidas', `ui.isOn('Exportar') && ${fileSaid}.includes('linha')`);
};
const exported = async (t) => {
  await t.run(`${exportButton}.click()`);
  await t.until('o arquivo', 'files.at(-1)?.text !== undefined');
  return JSON.parse(await t.run('JSON.stringify(files.at(-1))'));
};
const today = () => { const now = new Date(); return [now.getFullYear(), now.getMonth() + 1, now.getDate()].map((one) => String(one).padStart(2, '0')).join('-'); };
/** As linhas do arquivo, com as cartas em ordem alfabética: a do arquivo é a do banco. */
const sorted = (text, isTable) => { const lines = text.split('\n'); return [...(isTable ? [lines.shift()] : []), ...lines.sort()].join('\n'); };
const HEADER = ['Name', 'Set code', 'Collector number', 'Foil', 'Quantity', 'Condition', 'Scryfall ID', 'Proxy', 'Language'];
const ID = PRINTS[0].id;
/** Atrasa cada pedido à rede em tantos ms. */
const slow = (t, latency) => t.send('Network.emulateNetworkConditions', { offline: false, latency, downloadThroughput: -1, uploadThroughput: -1 });
const exporting = {
  'exporta tudo nos três formatos, com o nome e o que cada um não leva': async (t) => {
    await t.place('Toda a coleção');
    await readyToExport(t);
    expect('quantas', '10 cartas em 5 linhas.', await t.run(fileSaid));
    expect('o que vai', 'Toda a coleção', await chosenIn(t, 'O que exportar'));
    const table = (by, beta) => sorted([`\uFEFF${HEADER.join(by)}`, ...[
      ['Alfa', '', '', '', 2, '', '', '', ''], [beta, '', '', '', 1, '', '', '', ''], ["'=Gama", '', '', '', 1, '', '', '', ''],
      ['Ação', '', '', '', 3, '', '', '', ''], [COLOSSUS, '', '', '', 3, '', ID, '', ''],
    ].map((cells) => cells.join(by))].join('\n'), true);
    const quoted = '"Beta, a ""segunda"""';
    const leaves = 'O arquivo não leva o local, as etiquetas nem a marca de troca de cada carta.';
    for (const [format, extension, mime, wanted, isTable, said] of [
      ['vírgula', 'csv', 'text/csv', table(',', quoted), true, leaves],
      ['Excel', 'csv', 'text/csv', table(';', quoted), true, leaves],
      ['Texto', 'txt', 'text/plain', sorted(`2 Alfa\n1 Beta, a "segunda"\n1 =Gama\n3 Ação\n3 ${COLOSSUS}`), false, 'O arquivo não leva o local, as etiquetas, a marca de troca nem o idioma de cada carta.'],
    ]) {
      await choose(t, 'Formato', format);
      expect(`${format}: diz antes`, true, await t.run(`ui.text(ui.top()).includes(${JSON.stringify(said)})`));
      const file = await exported(t);
      expect(`${format}: o nome`, `grimorio-toda-a-coleção-${today()}.${extension}`, file.name);
      expect(`${format}: o tipo`, mime, file.mime);
      expect(`${format}: o texto`, wanted, sorted(file.text, isTable));
      await t.until('diz que foi', `${fileSaid} === ${JSON.stringify(`${SENT} Formato: ${{ vírgula: 'CSV com vírgula', Excel: 'CSV com ponto e vírgula', Texto: 'texto' }[format]}. Nome sugerido: ${file.name}.`)} && ui.find('Fechar')`);
    }
    expect('três arquivos', 3, await t.run('files.length'));
    await t.closeAll();
  },
  'o navegador grava o arquivo inteiro': async (t) => {
    await t.place('Caixa A');
    await t.send('Browser.setDownloadBehavior', { behavior: 'allow', downloadPath: work });
    await readyToExport(t);
    await t.run('globalThis.keepsFiles = true');
    const { name, text } = await exported(t);
    await t.run('globalThis.keepsFiles = false');
    let found;
    for (let left = 50; left && found !== text; left -= 1) {
      await t.sleep(100);
      found = existsSync(join(work, name)) ? readFileSync(join(work, name), 'utf8') : 'nenhum arquivo';
    }
    expect('o arquivo gravado', text, found);
    await t.closeAll();
  },
  'exporta só o local aberto, outro escolhido, e o vazio não': async (t) => {
    await t.run(`places({ create_location: { name: 'Vazia' } })`);
    await t.place('Caixa A');
    await readyToExport(t);
    expect('começa no aberto', 'Caixa A', await chosenIn(t, 'O que exportar'));
    await choose(t, 'Formato', 'Texto');
    const file = await exported(t);
    expect('só as daqui', '1 Beta, a "segunda"\n2 Alfa', sorted(file.text));
    expect('o nome', `grimorio-caixa-a-${today()}.txt`, file.name);
    await choose(t, 'O que exportar', 'Sem local');
    await t.until('as sem local', `ui.isOn('Exportar')`);
    expect('as sem local', '3 Ação', (await exported(t)).text);
    await choose(t, 'O que exportar', 'Vazia');
    await t.until('diz que está vazio', `${fileSaid} === 'Nenhuma carta para exportar.'`);
    await t.run(`${exportButton}.click()`);
    await t.sleep(300);
    expect('nada saiu', 2, await t.run('files.length'));
    await t.closeAll();
  },
  'três toques e o Enter segurado baixam uma vez': async (t) => {
    await t.place('Caixa A');
    for (const gap of [14, 120, 250]) {
      await readyToExport(t);
      await t.sleep(700);
      await fingers(t, await middleOf(t, exportButton), 3, gap);
      await t.sleep(400);
      expect(`três toques a ${gap} ms`, 1, await t.run('files.length'));
      expect('a janela fica', true, await t.run(`!!ui.find('Fechar')`));
      await t.closeAll();
      await t.sleep(700);
      // O botão que abre: os que sobram caem na janela, e não a fecham.
      await watchFiles(t);
      await fingers(t, await middleOf(t, `ui.find('Exportar')`), 3, gap);
      await t.sleep(400);
      expect(`três toques a ${gap} ms no botão de abrir`, 'Exportar', await t.run(`ui.text(ui.top()?.querySelector('h2'))`));
      expect('nada saiu', 0, await t.run('files.length'));
      await t.closeAll();
      await t.sleep(700);
    }
    await readyToExport(t);
    await t.run(`${exportButton}.focus()`);
    await t.hold('Enter', 13);
    for (let left = 10; left; left -= 1) {
      await t.sleep(80);
      await t.hold('Enter', 13, true);
    }
    await t.send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13 });
    await t.sleep(300);
    expect('o Enter segurado', 1, await t.run('files.length'));
    await t.closeAll();
  },
  'a leitura que falha se repete com o que se escolheu, e o toque que sobra não exporta': async (t) => {
    await t.place('Caixa A');
    await readyToExport(t);
    await choose(t, 'Formato', 'Texto');
    await t.run('gate.blind = 1');
    await choose(t, 'O que exportar', 'Caixa B');
    await t.until('o erro', `${fileSaid}.startsWith('Não consegui ler a coleção.') && ui.find('Tentar de novo')`);
    await t.sleep(700);
    await fingers(t, await middleOf(t, exportButton), 3, 120);
    await t.until('as cartas lidas', `ui.isOn('Exportar')`);
    await t.sleep(300);
    expect('nada saiu', 0, await t.run('files.length'));
    expect('o local fica', 'Caixa B', await chosenIn(t, 'O que exportar'));
    expect('o formato fica', 'Texto, uma carta por linha', await chosenIn(t, 'Formato'));
    await t.sleep(700);
    expect('o arquivo', `1 =Gama\n3 ${COLOSSUS}`, sorted((await exported(t)).text));
    await t.closeAll();
  },
  'com uma mudança por gravar, espera, e leva o número novo': async (t) => {
    await t.place('Caixa A');
    await watchFiles(t);
    await t.shut();
    let isIn = false;
    for (let left = 10; left && !isIn; left -= 1) isIn = await t.sign('Alfa', 'Uma a mais');
    expect('o toque entrou', true, isIn);
    await t.until('a gravação presa', 'gate.held.length');
    await openExport(t);
    await t.run(`${exportButton}.click()`);
    await t.sleep(400);
    expect('nada saiu', 0, await t.run('files.length'));
    await t.settle();
    await t.until('as cartas lidas', `ui.isOn('Exportar')`);
    await choose(t, 'Formato', 'Texto');
    expect('o número novo', '1 Beta, a "segunda"\n3 Alfa', sorted((await exported(t)).text));
    await t.closeAll();
  },
  'enquanto relê, e se a releitura falha, o que se leu antes não sai': async (t) => {
    await t.place('Toda a coleção');
    await readyToExport(t);
    await choose(t, 'Formato', 'Texto');
    // Outro muda uma linha, e a leitura de toda a coleção fica presa.
    await t.run('gate.holdsLooks = true');
    await t.run(`change('Ação', 5)`);
    await t.until('a releitura presa', 'gate.looks.length');
    expect('parado', false, await t.run(`ui.isOn('Exportar')`));
    await t.run(`${exportButton}.click()`);
    await t.sleep(300);
    expect('nada saiu', 0, await t.run('files.length'));
    await t.run('gate.look()');
    await t.until('as cartas lidas', `ui.isOn('Exportar')`);
    expect('o número novo', true, (await exported(t)).text.includes('5 Ação'));
    // E agora toda releitura falha: a da lista, por baixo, e a da janela.
    await t.run('gate.blind = 99');
    await t.run(`change('Ação', 6)`);
    await t.until('"Tentar de novo"', `${exportButton}.textContent.includes('Tentar de novo')`);
    expect('nada mais saiu', 1, await t.run('files.length'));
    await t.run('gate.blind = 0');
    await t.run(`${exportButton}.click()`);
    await t.until('as cartas lidas', `ui.isOn('Exportar')`);
    await t.sleep(700);
    expect('nem ao tentar de novo', 1, await t.run('files.length'));
    expect('o número de depois', true, (await exported(t)).text.includes('6 Ação'));
    await t.closeAll();
  },
  'o local que some com a janela aberta não exporta outro': async (t) => {
    const id = await t.run(`places({ create_location: { name: 'Estojo' } })`);
    await t.place('Toda a coleção');
    await readyToExport(t);
    await choose(t, 'O que exportar', 'Estojo');
    await t.run(`places({ delete_location: { location: '${id}' } })`);
    await t.until('o local fora da lista', `![...${listOf('O que exportar')}.options].some((one) => one.text.includes('Estojo') && !one.disabled)`);
    await t.sleep(500);
    await t.run(`${exportButton}.click()`);
    await t.sleep(300);
    expect('nada saiu', 0, await t.run('files.length'));
    await choose(t, 'O que exportar', 'Caixa A');
    await t.until('as cartas lidas', `ui.isOn('Exportar')`);
    await t.closeAll();
  },
  'na primeira vez que abre, o foco espera na janela e passa ao que chegou': async (t) => {
    const focused = `(() => { const one = document.activeElement; return ui.top()?.contains(one) ? one.ariaLabel || ui.text(one.closest('label')?.querySelector('span')) || ui.text(one) || one.className : 'fora da janela'; })()`;
    const views = { Exportar: null, 'Adicionar carta': null, Mover: 'Alfa', Editar: 'Alfa' };
    for (const [label, card] of Object.entries(views)) {
      await t.send('Page.reload', { ignoreCache: true });
      await t.sleep(1500);
      await t.until('a lista', `globalThis.ui && ui.line('Alfa')`, 60_000);
      await t.sleep(500);
      await slow(t, 2500);
      if (card) await t.view(card);
      const title = await t.run(`ui.text(ui.top()?.querySelector('h2'))`);
      await t.until(`"${label}" pronto`, `ui.press('${label}')`);
      await t.until(`${label}: a espera`, `ui.text(ui.top()?.querySelector('h2')) !== ${JSON.stringify(title)} && ui.top()?.querySelector('.part-wait')`);
      expect(`${label}: o foco espera nela`, true, await t.run(`!!document.activeElement.closest('.part-wait')`));
      await t.until(`${label}: o conteúdo`, `ui.top() && !ui.top().querySelector('.part-wait')`, 30_000);
      await t.sleep(300);
      const first = await t.run(focused);
      await slow(t, 0);
      await t.run(`(ui.find('Cancelar') ?? ui.find('Fechar')).click()`);
      await t.sleep(400);
      await t.must(label);
      await t.until(`${label}: de novo`, `ui.top() && !ui.top().querySelector('.part-wait')`);
      await t.sleep(300);
      expect(`${label}: o mesmo da segunda vez`, await t.run(focused), first);
      expect(`${label}: na janela`, false, first === 'fora da janela');
      await t.closeAll();
    }
  },
  'com o banco em outra aba, ou voltando de lá, nada se exporta': async (t) => {
    await t.place('Toda a coleção');
    await readyToExport(t);
    await choose(t, 'Formato', 'Texto');
    const press = async (when) => {
      expect(`${when}: parado`, false, await t.run(`ui.isOn('Exportar')`));
      await t.run(`${exportButton}.click()`);
      await t.sleep(300);
      expect(`${when}: nada saiu`, 0, await t.run('files.length'));
    };
    const before = JSON.parse(await t.run('inBank()')).find(([name]) => name === 'Ação')[1];
    try {
      await t.run(`gate.tell({ InOtherTab: 'NotAsked' })`);
      await press('em outra aba');
      // A outra muda uma linha, e devolve o banco.
      await t.run(`change('Ação', ${before + 4}, true)`);
      await t.run(`gate.tell('Opening')`);
      await press('abrindo');
      await t.run('gate.holdsLooks = true');
      await t.run(`gate.tell('Ready')`);
      await t.until('a releitura presa', 'gate.looks.length');
      await press('relendo');
      await t.run('gate.look()');
      await t.until('as cartas lidas', `ui.isOn('Exportar')`);
      expect('o número de agora', true, (await exported(t)).text.includes(`${before + 4} Ação`));
    } finally {
      await t.run(`gate.look(), gate.tell('Ready')`);
    }
    await t.closeAll();
    await t.run(`change('Ação', ${before})`);
    await t.settle();
  },
  'o Enter segurado em "Tentar de novo" não exporta': async (t) => {
    await t.place('Caixa A');
    await watchFiles(t);
    await t.run('gate.blind = 1');
    await openExport(t);
    await t.until('"Tentar de novo"', `${exportButton}.textContent.includes('Tentar de novo')`);
    await t.run(`${exportButton}.focus()`);
    await t.hold('Enter', 13);
    for (let left = 15; left; left -= 1) {
      await t.sleep(80);
      await t.hold('Enter', 13, true);
    }
    expect('as cartas chegaram', true, await t.run(`ui.isOn('Exportar')`));
    expect('nada saiu', 0, await t.run('files.length'));
    await t.send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13 });
    await t.enter();
    await t.sleep(300);
    expect('apertado de novo, sai', 1, await t.run('files.length'));
    await t.closeAll();
  },
  'o que o navegador não baixou se exporta de novo': async (t) => {
    await t.place('Caixa A');
    await readyToExport(t);
    await exported(t);
    await t.until('o que se diz', `${fileSaid}.startsWith(${JSON.stringify(SENT)})`);
    expect('o botão vale', true, await t.run(`ui.isOn('Exportar')`));
    await t.sleep(700);
    await fingers(t, await middleOf(t, exportButton), 1, 0);
    await t.sleep(300);
    expect('outro igual', 2, await t.run('files.length'));
    await t.closeAll();
  },
  'proxy se conta à parte, e o nome com quebra de linha sai numa linha só': async (t) => {
    const id = await t.run(`places({ create_location: { name: 'Provas' } })`);
    const card = { location: id, finish: 'Nonfoil', condition: 'NearMint', for_trade: false, printing: null };
    const add = (more) => t.run(`places(${JSON.stringify({ add_card: { card: { ...card, ...more } } })})`);
    await add({ name: 'Opt\n2 Island', quantity: 2, proxy: true });
    await t.place('Provas');
    await readyToExport(t);
    expect('só proxies', '2 proxies em 1 linha.', await t.run(fileSaid));
    await add({ name: 'Cancel', quantity: 3, proxy: false });
    await t.until('as duas', `${fileSaid} === '3 cartas · 2 proxies em 2 linhas.'`);
    await choose(t, 'Formato', 'Texto');
    expect('uma linha cada', '2 Opt 2 Island [P]\n3 Cancel', sorted((await exported(t)).text));
    await t.closeAll();
    const mine = JSON.parse(await t.run('inBank()')).filter(([, , place]) => place === 'Provas').map(([, , , key]) => key);
    await t.run(`places(${JSON.stringify({ remove_cards: { cards: mine } })})`);
    await t.place('Caixa A');
    await t.run(`places({ delete_location: { location: '${id}' } })`);
    await t.settle();
  },
  'o Enter segurado que abre a janela atrasada não mexe no que chega': async (t) => {
    await t.place('Toda a coleção');
    await t.send('Page.reload', { ignoreCache: true });
    await t.sleep(1500);
    await t.until('a lista', `globalThis.ui && ui.line('Ação')`, 60_000);
    await t.sleep(500);
    await slow(t, 1500);
    await t.view('Ação');
    await t.run(`ui.find('Mover').focus()`);
    await t.hold('Enter', 13);
    await t.until('a espera', `ui.top()?.querySelector('.part-wait')`);
    const count = `ui.top()?.querySelector('.stepper input')?.value`;
    const copies = await t.total('Ação');
    for (let left = 40, after = 8; left && after; left -= 1) {
      await t.sleep(100);
      await t.hold('Enter', 13, true);
      if (await t.run(count)) after -= 1;
    }
    expect('a repetição não tira cópias', `${copies}`, await t.run(count));
    await t.send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13 });
    await slow(t, 0);
    await t.enter();
    expect('apertado ali, vale', `${copies - 1}`, await t.run(count));
    await t.closeAll();
  },
  'as cartas sem ficha se dizem, exportam assim mesmo, e a busca as completa': async (t) => {
    await t.place('Caixa B');
    await readyToExport(t);
    const note = `ui.text(ui.top().querySelector('.file-bare'))`;
    expect('o aviso', true, await t.run(`${note}.startsWith('1 linha está sem a ficha. Vai só com o nome e o id, sem coleção, número nem idioma.')`));
    await choose(t, 'Formato', 'Texto');
    expect('o aviso do texto', true, await t.run(`${note}.startsWith('1 linha está sem a ficha. Vai só com o nome, sem coleção nem número.')`));
    expect('sai assim mesmo', true, (await exported(t)).text.includes(`3 ${COLOSSUS}`));
    await t.run(`(${fakeScryfall})(${JSON.stringify(PRINTS)})`);
    await t.run('isOffline = true');
    await t.run(`ui.press('Buscar as fichas')`);
    await t.until('diz que não deu', `/Não consegui buscar todas|Não há mais fichas/.test(${note})`, 60_000);
    await t.run('isOffline = false');
    // Depois de uma falha, o banco pode não oferecer a mesma ficha logo: vale insistir.
    await t.until('o aviso some', `(ui.press('Buscar as fichas'), !ui.top().querySelector('.file-bare'))`, 90_000);
    await t.until('as cartas lidas', `ui.isOn('Exportar')`);
    const { set, collector_number: number } = PRINTS[0];
    expect('com a edição', `1 =Gama\n3 ${COLOSSUS} (${set.toUpperCase()}) ${number}`, sorted((await exported(t)).text));
    await t.closeAll();
  },
};

/** Os CSV que se importam, todos inventados. */
const BROUGHT = [['Alfa', 2, 1], ['Beta', 1, 2]];
const CSV_HEADER = 'Count,Name,Edition,Collector Number,Condition,Foil,Language,Proxy,Scryfall ID';
/** Cartas de mentira: a edição "tst" tem as de 1 a 9, e a "dup", duas da mesma. */
const printed = (set, number, name) => ({ ...PRINTS[0], set, collector_number: `${number}`, name, id: `${set === 'tst' ? '3' : '4'}${`${number}`.padStart(7, '0')}-1111-4111-8111-111111111111`, oracle_id: `5${`${number}`.padStart(7, '0')}-1111-4111-8111-111111111111` });
const PORTUGUESE = '80000000-1111-4111-8111-111111111111';
const CSV_PRINTS = [
  ...['Um', 'Dois', 'Três'].map((name, at) => printed('tst', at + 1, name)),
  printed('tst', 4, 'Quatro'), { ...printed('tst', 7, 'Sete'), lang: 'pt' },
  printed('tst', 8, 'Bilíngue'), { ...printed('tst', 8, 'Bilíngue'), id: PORTUGUESE, lang: 'pt' },
  { ...printed('dup', 1, 'Gêmea'), oracle_id: '66666666-1111-4111-8111-111111111111' }, { ...printed('dup', 2, 'Gêmea'), oracle_id: '66666666-1111-4111-8111-111111111111' },
];
/** Roda na página: responde às listas e às buscas por nome, e conta os pedidos. */
function csvScryfall(prints) {
  const { fetch } = globalThis;
  globalThis.csvAsked = 0;
  globalThis.fetch = async (address, init) => {
    if (!String(address).startsWith('https://api.scryfall.com/')) return fetch(address, init);
    if (globalThis.isOffline) throw new TypeError('Failed to fetch');
    globalThis.csvAsked += 1;
    if (globalThis.isSlow) await new Promise((ok) => { globalThis.freed = ok; });
    const asked = init?.body ? JSON.parse(init.body).identifiers : null;
    const find = (one) => prints.find((card) => (one.id ? card.id === one.id : one.name && !one.set ? card.name === one.name : card.set === one.set && card.collector_number === one.collector_number));
    const query = decodeURIComponent(String(address)).toLowerCase();
    const data = asked ? asked.map(find).filter(Boolean) : prints.filter((card) => query.includes(card.name.toLowerCase()) || query.includes(`oracleid:${card.oracle_id}`));
    const missed = asked ? asked.filter((one) => !find(one)) : [];
    return new Response(JSON.stringify({ data, has_more: false, not_found: missed }), { headers: { 'content-type': 'application/json' } });
  };
}
const csvFile = (name, content) => {
  const file = join(work, name);
  writeFileSync(file, content);
  return file;
};
const csv = (name, ...lines) => csvFile(name, [CSV_HEADER, ...lines].join('\n'));
const inWindow = 'ui.text(ui.top())';
const tells = (t, what, words) => t.until(what, `${inWindow}.includes(${JSON.stringify(words)})`, 20_000);
/** Abre a janela pelo "+" dos locais. */
const openImport = async (t) => {
  if (!(await t.run(`!!document.querySelector('.deck-tile')`))) {
    await t.run(`document.querySelector('a[href="/colecao"]').click()`);
    await t.until('os locais', `document.querySelector('.deck-tile')`);
  }
  await t.run(`globalThis.csvAsked === undefined && (${csvScryfall})(${JSON.stringify(CSV_PRINTS)})`);
  await t.until('o menu fechado', `!ui.top()`);
  await t.must('Adicionar');
  await t.must('Importar arquivo');
  await t.until('a escolha', `ui.find('Escolher arquivo')`, 20_000);
};
const giveFile = async (t, path) => {
  const { result } = await t.send('Runtime.evaluate', { expression: `document.querySelector('[data-csv-field]')` });
  await t.send('DOM.setFileInputFiles', { files: [path], objectId: result.objectId });
};
/** Até a tela do destino, sem nada por resolver. */
const toGoal = async (t, path) => {
  await openImport(t);
  await giveFile(t, path);
  await t.must('Continuar');
  await t.until('o destino', `ui.top()?.querySelector('select')`, 20_000);
};
const IMPORT_BUTTON = `[...ui.top().querySelectorAll('button')].find((one) => ui.text(one).startsWith('Importar '))`;
const pressImport = async (t) => {
  await t.run(`${IMPORT_BUTTON}.click()`);
  await t.sleep(300);
};
const nameField = `ui.top().querySelector('input[type=text]')`;
const setName = (t, name) => t.run(`(() => { const field = ${nameField}; field.value = ${JSON.stringify(name)}; field.dispatchEvent(new Event('input', { bubbles: true })); })()`);
const placesNow = (t) => t.run(`ui.names('.deck-tile .deck-name')`);
/** Sai de onde estiver, sem importar, e volta os locais e as cartas ao começo. */
const cleanUp = async (t, ...names) => {
  await t.settle();
  for (let left = 6; left && (await t.run('!!ui.top()')); left -= 1) {
    await t.run(`(ui.find('Largar') ?? ui.find('Fechar') ?? ui.find('Não importar') ?? ui.find('Cancelar') ?? ui.find('Voltar'))?.click()`);
    await t.sleep(400);
  }
  const mine = JSON.parse(await t.run('inBank()')).filter(([name]) => names.includes(name)).map(([, , , key]) => key);
  if (mine.length) await t.run(`places(${JSON.stringify({ remove_cards: { cards: mine } })})`);
  await t.sleep(400);
};

/** Importa o arquivo até a tela que diz como ficou, num local com o nome dele. */
const toEnd = async (t, path) => {
  await openImport(t);
  await giveFile(t, path);
  await t.must('Continuar');
  await t.until('as que faltam', `${inWindow}.includes('sem edição') && ui.isOn('Continuar')`, 20_000);
  await t.must('Continuar');
  await pressImport(t);
  await t.must('Importar');
  await tells(t, 'o fim', 'Na coleção');
};
/** Tudo do banco: a chave, a condição, o acabamento, a edição e as etiquetas também. */
const everyLine = async (t) => JSON.stringify([JSON.parse(await t.run('looks()')).sort(), JSON.parse(await t.run('inBank()')).map((line) => line.join(' ')).sort()]);
const looseRow = (name) => `[...ui.top().querySelectorAll('.check-row')].find((one) => ui.text(one).startsWith('${name}'))`;
const choiceOf = (name) => `${looseRow(name)}.querySelector('button')`;
const looseRows = (t) => t.run(`[...ui.top().querySelectorAll('.check-row')].map((one) => one.innerText.replace(/\\s+/g, ' ').trim()).join(' | ')`);
const rowTells = (t, name, words) => t.until(`${name}: ${words}`, `ui.text(${looseRow(name)} ?? document.createElement('i')).includes(${JSON.stringify(words)})`, 10_000);
const openChoice = async (t, name) => {
  await t.until('dá para escolher', `${choiceOf(name)}.getAttribute('aria-disabled') === 'false'`, 10_000);
  await t.run(`${choiceOf(name)}.focus(); ${choiceOf(name)}.click()`);
  await t.until(`as edições de ${name}`, `ui.top()?.querySelector('.card-choice') && ui.find('Gravar')`, 20_000);
  await t.sleep(700);
};
const setCopies = (t, count) => t.run(`(() => { const field = ui.top().querySelector('.stepper input'); field.value = '${count}'; field.dispatchEvent(new Event('input', { bubbles: true })); field.dispatchEvent(new Event('change', { bubbles: true })); })()`);
/** Com `CAPTURES`, guarda a tela a 360, a 390 e no desktop. */
const capture = async (t, name) => {
  if (!process.env.CAPTURES) return;
  for (const [width, height, mobile] of [[360, 740, true], [1280, 800, false], [390, 844, true]]) {
    await t.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: mobile ? 2 : 1, mobile });
    await t.run(`(ui.top()?.querySelector('.card-list') ?? ui.top())?.scrollIntoView({ block: 'center' })`);
    await t.sleep(500);
    const { data } = await t.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(join(process.env.CAPTURES, `${name}-${width}.png`), Buffer.from(data, 'base64'));
  }
};

const importing = {
  'o arquivo que não serve diz por quê, e deixa escolher outro': async (t) => {
    await openImport(t);
    for (const [name, content, why] of [
      ['planilha.xlsx', Buffer.from([0x50, 0x4b, 3, 4, 0, 0, 0]), 'não é um CSV'],
      ['vazio.csv', '', 'está vazio'],
      ['gastos.csv', 'Data,Valor\n1,2', 'não tem uma coluna com o nome das cartas'],
      ['titulos.csv', CSV_HEADER, 'só tem os títulos'],
    ]) {
      await giveFile(t, csvFile(name, content));
      await tells(t, why, why);
      expect(`${name}: escolher outro`, true, await t.run(`ui.isOn('Escolher arquivo')`));
    }
    await cleanUp(t);
  },
  'a nuvem que não responde não prende a página, e o arquivo grande demais para no limite': async (t) => {
    // No Android, perguntar o tamanho ou a data, e cortar, param a página até a nuvem responder.
    await t.run(`(() => {
      const [file, blob] = [File.prototype, Blob.prototype];
      const real = { size: Object.getOwnPropertyDescriptor(blob, 'size'), date: Object.getOwnPropertyDescriptor(file, 'lastModified'), slice: blob.slice, stream: blob.stream };
      globalThis.touched = [];
      globalThis.handed = 0;
      globalThis.dropped = 0;
      globalThis.isStopped = false;
      Object.defineProperty(file, 'size', { configurable: true, get() { touched.push('size'); return real.size.get.call(this); } });
      Object.defineProperty(file, 'lastModified', { configurable: true, get() { touched.push('lastModified'); return real.date.get.call(this); } });
      file.slice = function (...args) { touched.push('slice'); return real.slice.apply(this, args); };
      file.stream = function () {
        if (this.name === 'travado.csv') return new ReadableStream({ pull: () => new Promise(() => {}), cancel() { dropped += 1; } });
        if (this.name === 'cortado.csv') return new ReadableStream({ pull(to) { if (globalThis.isCut) return to.error(new Error('cortou')); globalThis.isCut = true; to.enqueue(new TextEncoder().encode('Name,Quantity\\nUm,1\\nDois,1\\n')); } });
        if (this.name !== 'enorme.csv') return real.stream.call(this);
        return new ReadableStream({ pull(to) { handed += 1; to.enqueue(new Uint8Array(1048576).fill(65)); }, cancel() { isStopped = true; } });
      };
      globalThis.restoreFiles = () => { delete file.size; delete file.slice; delete file.stream; Object.defineProperty(file, 'lastModified', real.date); };
    })()`);
    try {
      const good = csv('serve.csv', '1,Um,tst,1,NM,,,,');
      await openImport(t);
      await giveFile(t, csvFile('travado.csv', CSV_HEADER));
      await tells(t, 'a espera', 'Lendo o arquivo');
      await t.sleep(1000);
      await t.must('Cancelar');
      await t.until('a janela larga o arquivo', `!ui.text(ui.top() ?? document.body).includes('Lendo o arquivo')`, 5000);
      expect('a leitura foi cancelada', 1, await t.run('dropped'));
      await cleanUp(t);
      await openImport(t);
      await giveFile(t, csvFile('cortado.csv', CSV_HEADER));
      await tells(t, 'o que falha no meio', 'Não consegui ler este arquivo');
      await giveFile(t, csvFile('enorme.csv', CSV_HEADER));
      await tells(t, 'o limite', 'passa de 50 MB');
      expect('para de ler', true, await t.run('isStopped && handed < 60'));
      await giveFile(t, good);
      await tells(t, 'o que serve', 'O arquivo tem 1 carta, em 1 linha.');
      expect('o que a leitura perguntou ao arquivo', '', await t.run(`touched.join(' ')`));
    } finally {
      await t.run('restoreFiles()');
    }
    await cleanUp(t);
  },
  'o que não se leu aparece antes de gravar': async (t) => {
    await openImport(t);
    await giveFile(t, csvFile('lido.csv', 'Name,Quantity,Condition,Prateleira\nUm,2,Good,X\nDois,muitas,NM,\n'));
    await tells(t, 'o que entra', 'O arquivo tem 2 cartas, em 1 linha.');
    for (const words of ['1 linha não entra', 'Linha 3: Dois,muitas,NM,', 'não reconheci a condição', '1 coluna não foi lida', 'Prateleira']) await tells(t, words, words);
    await t.must('Escolher outro');
    await giveFile(t, csvFile('antiga.csv', 'Quantidade,Carta,Edição,Número,Acabamento\n1,Um,TST,1,\n'));
    await tells(t, 'a lista antiga', 'Ela não diz proxy, condição nem local');
    await cleanUp(t);
  },
  'importa num local novo com o nome do arquivo, desfaz, e o mesmo arquivo entra outra vez': async (t) => {
    const path = csv('Pasta azul.csv', '2,Um,tst,1,NM,,,,', '1,Dois,tst,2,LP,foil,,,', '3,Só nome,,,NM,,,1,');
    const before = await t.bank();
    for (const turn of ['primeira', 'segunda']) {
      await openImport(t);
      await giveFile(t, path);
      await t.must('Continuar');
      await tells(t, 'as sem edição', '1 linha sem edição');
      await t.must('Continuar');
      expect(`${turn}: o nome`, 'Pasta azul', await t.run(`${nameField}.value`));
      expect(`${turn}: o botão`, 'Importar 3 cartas e 3 proxies', await t.run(`ui.text(${IMPORT_BUTTON})`));
      if (turn === 'primeira') expect('o local ainda não nasceu', false, (await placesNow(t)).includes('Pasta azul'));
      await pressImport(t);
      await tells(t, 'a pergunta', 'mas nenhuma igual às deste arquivo');
      if (turn === 'primeira') expect('nem com a pergunta', false, (await placesNow(t)).includes('Pasta azul'));
      expect('nada entrou', before, await t.bank());
      await t.must('Importar');
      await tells(t, 'o fim', 'Na coleção: 3 cartas e 3 proxies, em "Pasta azul".');
      expect(`${turn}: no banco`, 'Dois 1 Pasta azul SlightlyPlayed Foil tst 2, Só nome 3 Pasta azul proxy, Um 2 Pasta azul tst 1', await t.looks('Um', 'Dois', 'Só nome'));
      await t.must('Fechar');
      await t.until('a barra', `ui.bar().includes('Importado: 3 cartas e 3 proxies, em "Pasta azul"') && ui.isOn('Desfazer')`);
      expect('o local', true, (await placesNow(t)).includes('Pasta azul'));
      if (turn === 'segunda') break;
      await t.must('Desfazer');
      await t.until('desfeito', `ui.bar().includes('Desfeito')`);
      expect('como antes', before, await t.bank());
    }
    await t.must('Desfazer');
    await t.settle();
    expect('no fim', before, await t.bank());
  },
  'o nome que já existe leva as cartas ao local que há, e trocar o destino não procura de novo': async (t) => {
    await toGoal(t, csv('outra.csv', '1,Um,tst,1,NM,,,,'));
    const asked = await t.run('csvAsked');
    await setName(t, 'caixa a');
    await tells(t, 'o aviso', 'Já existe um local chamado "Caixa A": as cartas vão para ele.');
    await setName(t, ' ');
    expect('sem nome não grava', 'true', await t.run(`${IMPORT_BUTTON}.getAttribute('aria-disabled')`));
    await choose(t, 'Para onde vão as cartas', 'Sem local');
    expect('o campo sai', false, await t.run(`!!${nameField}`));
    await choose(t, 'Para onde vão as cartas', 'Local novo');
    await setName(t, 'caixa a');
    expect('nada se pediu', asked, await t.run('csvAsked'));
    const places = (await placesNow(t)).split(', ').length;
    await pressImport(t);
    await t.must('Importar');
    await tells(t, 'o fim', 'Na coleção');
    expect('no banco', 'Um 1 Caixa A', await t.bank('Um'));
    await t.must('Fechar');
    await t.settle();
    expect('nenhum local a mais', places, (await placesNow(t)).split(', ').length);
    await cleanUp(t, 'Um');
  },
  'a pergunta diz quantas dobram, em qualquer local, e o destaque é o de não importar': async (t) => {
    await toGoal(t, csv('dobra.csv', '4,Um,tst,1,NM,,,,'));
    await choose(t, 'Para onde vão as cartas', 'Caixa B');
    await pressImport(t);
    await t.must('Importar');
    await tells(t, 'o fim', 'Na coleção');
    await t.must('Importar outro');
    await giveFile(t, csv('dobra2.csv', '4,Um,tst,1,NM,,,,', '2,Dois,tst,2,NM,,,,'));
    await t.must('Continuar');
    await t.until('o destino', `ui.top()?.querySelector('select')`);
    await pressImport(t);
    await tells(t, 'parte', '4 das 6 cópias deste arquivo já estão na sua coleção. Se continuar, elas ficam em dobro.');
    await t.must('Voltar');
    expect('volta ao destino', true, await t.run(`!!${IMPORT_BUTTON}`));
    await cleanUp(t);
    await toGoal(t, csv('dobra.csv', '4,Um,tst,1,NM,,,,'));
    await pressImport(t);
    await tells(t, 'tudo', 'As 4 cópias deste arquivo já estão na sua coleção.');
    expect('o destaque', 'Não importar', await t.run(`ui.names('dialog[open] .button.primary')`));
    await t.must('Não importar');
    await t.until('fechou', '!ui.top()');
    expect('nada entrou', 'Um 4 Caixa B', await t.bank('Um'));
    expect('nem o local', false, (await placesNow(t)).includes('dobra'));
    await cleanUp(t, 'Um');
  },
  'três toques seguidos não passam de um passo ao outro': async (t) => {
    const path = csv('toques.csv', '1,Um,tst,1,NM,,,,');
    for (const gap of [120, 250, 400]) {
      await openImport(t);
      await giveFile(t, path);
      await t.until('o conferido', `ui.isOn('Continuar')`);
      await t.sleep(700);
      await fingers(t, await middleOf(t, `ui.find('Continuar')`), 3, gap);
      await t.until('o destino', `ui.top()?.querySelector('select')`);
      await t.sleep(900);
      expect(`${gap} ms: parou no destino`, true, await t.run(`!!${IMPORT_BUTTON}`));
      await fingers(t, await middleOf(t, IMPORT_BUTTON), 3, gap);
      await tells(t, 'a pergunta', 'Sua coleção já tem cartas');
      await t.sleep(900);
      expect(`${gap} ms: a pergunta não se responde`, '', await t.bank('Um'));
      await fingers(t, await middleOf(t, `ui.find('Importar')`), 3, gap);
      await tells(t, 'o fim', 'Na coleção');
      await t.sleep(900);
      expect(`${gap} ms: uma vez só`, 'Um 1 toques', await t.bank('Um'));
      expect(`${gap} ms: a janela continua`, true, await t.run(`ui.isOn('Fechar')`));
      await cleanUp(t, 'Um');
    }
  },
  'o Enter segurado não passa de um passo ao outro': async (t) => {
    await openImport(t);
    await giveFile(t, csv('tecla.csv', '1,Um,tst,1,NM,,,,'));
    await t.until('o conferido', `ui.isOn('Continuar')`);
    await t.run(`ui.find('Continuar').focus()`);
    await t.hold('Enter', 13);
    for (let left = 15; left; left -= 1) {
      await t.sleep(80);
      await t.hold('Enter', 13, true);
    }
    await t.send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13 });
    expect('parou no destino', true, await t.run(`!!${IMPORT_BUTTON}`));
    await cleanUp(t);
  },
  'sem resposta depois de gravar, tentar de novo não soma outra vez': async (t) => {
    await toGoal(t, csv('perdida.csv', '2,Um,tst,1,NM,,,,'));
    await t.shut();
    await pressImport(t);
    await t.release();
    await t.must('Importar');
    // O local, a pergunta de novo e a gravação, cuja resposta se perde.
    await t.release();
    await t.release();
    await t.release('perdida');
    await t.run('gate.isShut = false');
    await tells(t, 'a dúvida', 'nada se soma outra vez');
    await t.must('Tentar de novo');
    await tells(t, 'já entrou', 'Já tinha entrado na primeira tentativa. Nada foi somado de novo.');
    expect('uma vez só', 'Um 2 perdida', await t.bank('Um'));
    await t.must('Fechar');
    await t.until('ainda se desfaz', `ui.isOn('Desfazer')`);
    await t.must('Desfazer');
    await t.settle();
    expect('desfeito', '', await t.bank('Um'));
  },
  'a que já tinha entrado, com o local excluído depois, diz que ele saiu': async (t) => {
    for (const what of ['local novo', 'local que havia']) {
      const name = what === 'local novo' ? 'saiu' : 'Azul que saiu';
      if (what !== 'local novo') await t.run(`places({ create_location: { name: '${name}' } })`);
      await t.sleep(500);
      await toGoal(t, csv('saiu.csv', '2,Um,tst,1,NM,,,,'));
      if (what !== 'local novo') await choose(t, 'Para onde vão as cartas', name);
      await t.shut();
      await pressImport(t);
      await t.release();
      await t.must('Importar');
      if (what === 'local novo') await t.release();
      await t.release();
      await t.release('perdida');
      await t.run('gate.isShut = false');
      await tells(t, 'a dúvida', 'nada se soma outra vez');
      await t.escape();
      await t.until('fechou', '!ui.top()');
      expect(`${what}: entrou`, `Um 2 ${name}`, await t.bank('Um'));
      await t.menu(name, 'Excluir local');
      await t.sleep(700);
      await t.must('Excluir');
      await t.until('excluído', `!ui.top() && !ui.find('Menu de ${name}')`);
      await t.must('Adicionar');
      await t.must('Importar arquivo');
      await t.must('Tentar de novo');
      await tells(t, 'já entrou', 'Já tinha entrado na primeira tentativa. Nada foi somado de novo.');
      await tells(t, 'onde estão', `Na coleção: 2 cartas. O local "${name}" não existe mais: o que estava nele foi para "Sem local".`);
      expect(`${what}: uma vez só`, 'Um 2 Sem local', await t.bank('Um'));
      await t.must('Fechar');
      await t.until('a barra', `ui.bar().includes('Importado: 2 cartas. O local "${name}" não existe mais')`);
      expect(`${what}: não volta a nascer`, false, (await placesNow(t)).includes(name));
      await cleanUp(t, 'Um');
    }
  },
  'o destino que mudou de nome recusa a importação e deixa o desfazer de outra mudança': async (t) => {
    const id = await t.run(`places({ create_location: { name: 'Destino' } })`);
    await t.sleep(500);
    await toGoal(t, csv('recusa.csv', '2,Um,tst,1,NM,,,,'));
    await choose(t, 'Para onde vão as cartas', 'Destino');
    await t.shut();
    await pressImport(t);
    await t.release();
    await t.must('Importar');
    await t.release();
    await t.release('falha');
    await t.run('gate.isShut = false');
    await tells(t, 'o erro', 'Nada foi mudado');
    await t.escape();
    await t.until('fechou', '!ui.top()');
    await t.menu('Destino', 'Renomear');
    await named(t, 'Outro nome');
    await t.until('renomeado', `!ui.top() && ui.find('Menu de Outro nome')`);
    const before = await t.bank();
    // Outra mudança, em outro local, com o desfazer dela na barra.
    await t.menu('Caixa B', 'Remover as cartas');
    await t.sleep(700);
    await t.must('Remover');
    await t.until('fora', `!ui.top() && ui.bar().includes('Fora da coleção')`);
    expect('gravou', false, before === (await t.bank()));
    await t.until('dá para desfazer', `ui.isOn('Desfazer')`);
    await t.must('Adicionar');
    await t.must('Importar arquivo');
    await t.must('Tentar de novo');
    await tells(t, 'o motivo', 'Nada foi importado. O local "Destino" agora se chama "Outro nome".');
    await t.until('o nome de agora na lista', `[...${listOf('Para onde vão as cartas')}.options].some((one) => one.text.includes('Outro nome'))`);
    await t.escape();
    await t.must('Largar');
    await t.until('fechou', '!ui.top()');
    await t.until('o desfazer fica', `ui.isOn('Desfazer')`);
    await t.must('Desfazer');
    await t.settle();
    expect('desfez a outra', before, await t.bank());
    await t.run(`places({ delete_location: { location: '${id}' } })`);
    await cleanUp(t, 'Um');
  },
  'o sim a uma pergunta vencida pergunta de novo, e o local que mudou de nome não recebe nada': async (t) => {
    const blue = await t.run(`places({ create_location: { name: 'Azul' } })`);
    const toQuestion = async () => {
      await toGoal(t, csv('vencida.csv', '2,Um,tst,1,NM,,,,'));
      await choose(t, 'Para onde vão as cartas', 'Azul');
      await pressImport(t);
      await tells(t, 'a pergunta', 'mas nenhuma igual às deste arquivo');
      await t.escape();
      await tells(t, 'a de largar', 'Largar este arquivo?');
    };
    await toQuestion();
    // Outra aba usa o banco, e as contas da pergunta ficam iguais.
    await t.run(`places({ create_location: { name: 'De outra aba' } })`);
    await t.sleep(800);
    await t.must('Continuar');
    await t.must('Importar');
    await tells(t, 'a pergunta, outra vez', 'A coleção pode ter mudado desde a sua resposta. Confira de novo.');
    expect('nada entrou', '', await t.bank('Um'));
    await t.escape();
    await t.elsewhere({ rename_location: { location: blue, name: 'Vermelho' } }, { create_location: { name: 'Azul' } });
    await t.must('Continuar');
    await t.must('Importar');
    await t.until('o sim ou o motivo', `/Confira de novo|agora se chama/.test(${inWindow})`);
    if (!(await t.run(`${inWindow}.includes('agora se chama')`))) await t.must('Importar');
    await tells(t, 'o nome novo', 'Nada foi importado. O local "Azul" agora se chama "Vermelho". Confira para onde vão as cartas.');
    expect('nada entrou no que mudou de nome', '', await t.bank('Um'));
    await t.until('o nome novo na lista', `[...${listOf('Para onde vão as cartas')}.options].some((one) => one.text.includes('Vermelho'))`);
    await choose(t, 'Para onde vão as cartas', 'Azul');
    await pressImport(t);
    await t.must('Importar');
    await tells(t, 'o fim', 'Na coleção: 2 cartas, em "Azul".');
    expect('no banco', 'Um 2 Azul', await t.bank('Um'));
    await t.must('Fechar');
    await cleanUp(t, 'Um');
  },
  'sem saber se entrou, dá para largar o arquivo, e o local que saiu solta a tentativa': async (t) => {
    for (const how of ['larga', 'repete']) {
      const id = await t.run(`places({ create_location: { name: 'Some' } })`);
      await t.sleep(500);
      await toGoal(t, csv('sem certeza.csv', '2,Um,tst,1,NM,,,,'));
      await choose(t, 'Para onde vão as cartas', 'Some');
      await t.shut();
      await pressImport(t);
      await t.release();
      await t.must('Importar');
      await t.release();
      await t.release('cai');
      await t.run('gate.isShut = false');
      await tells(t, 'a dúvida', 'nada se soma outra vez');
      await t.run(`places({ delete_location: { location: '${id}' } }, true)`);
      if (how === 'larga') {
        await tells(t, 'o que olhar', 'largue o arquivo e olhe na coleção se as cartas entraram');
        await t.must('Largar o arquivo');
        await t.until('fechou', '!ui.top()');
        await openImport(t);
        await cleanUp(t);
        continue;
      }
      await t.must('Tentar de novo');
      await tells(t, 'o motivo', 'Nada foi importado. O local "Some" não existe mais.');
      await t.until('a lista sem ele', `![...${listOf('Para onde vão as cartas')}.options].some((one) => one.text.includes('Some'))`);
      await choose(t, 'Para onde vão as cartas', 'Caixa A');
      await pressImport(t);
      await t.must('Importar');
      await tells(t, 'o fim', 'Na coleção: 2 cartas, em "Caixa A".');
      expect('no banco', 'Um 2 Caixa A', await t.bank('Um'));
      await t.must('Fechar');
      await cleanUp(t, 'Um');
    }
  },
  'a linha que não se leu faz o fim dizer "em parte", e o banco que sai leva o desfazer': async (t) => {
    await openImport(t);
    await giveFile(t, csvFile('parte.csv', 'Quantidade,Carta,Edição,Número\n1,Um,tst,1\nmuitas,Dois,tst,2\n,Terrenos,,\n'));
    await t.must('Continuar');
    await t.until('o destino', `ui.top()?.querySelector('select')`, 20_000);
    await pressImport(t);
    await t.must('Importar');
    await tells(t, 'o fim', 'Importado em parte');
    await tells(t, 'a linha', '1 linha do arquivo não entrou');
    await t.must('Fechar');
    await t.until('dá para desfazer', `ui.isOn('Desfazer')`);
    await t.run(`places({ create_location: { name: 'De outra aba' } })`);
    await t.until('o desfazer sai', `!ui.bar().includes('Desfazer') && ui.bar().includes('Importado em parte')`, 10_000);
    await cleanUp(t, 'Um');
    await openImport(t);
    await giveFile(t, csvFile('titulo.csv', 'Quantidade,Carta,Edição,Número\n1,Um,tst,1\n,Terrenos,,\n'));
    await t.must('Continuar');
    await t.until('o destino', `ui.top()?.querySelector('select')`, 20_000);
    await pressImport(t);
    await t.must('Importar');
    await tells(t, 'o fim', 'Na coleção: 1 carta');
    expect('o título não conta', false, await t.run(`${inWindow}.includes('em parte')`));
    await cleanUp(t, 'Um');
  },
  // As cartas daqui ficam guardadas no aparelho: a "Três" é da prova sem internet.
  'o acabamento, a quantidade e o id que não servem se dizem antes de gravar': async (t) => {
    const idOf = (number) => `30000000`.slice(0, 7) + `${number}-1111-4111-8111-111111111111`;
    await openImport(t);
    await giveFile(t, csv('calado.csv', '1,Um,tst,1,NM,brilhante,,,', '1 000,Quatro,tst,4,NM,,,,', '1,Quatro,tst,4,NM,,,talvez,', '1,Quatro,tst,4,NM,,,sim,', `1,Dois,,,NM,,,,${idOf(1)}`, `1,Siete,,,NM,,Portuguese,,${idOf(7)}`, '1,Nada,,,NM,,,,39999999-1111-4111-8111-111111111111'));
    await tells(t, 'o acabamento', '1 carta entra como comum: não reconheci o acabamento');
    await tells(t, 'qual', 'Um: "brilhante"');
    await tells(t, 'a proxy', '1 carta entra como real: não reconheci o que diz a coluna de proxy');
    await tells(t, 'qual', 'Quatro: "talvez"');
    await tells(t, 'a quantidade', 'Linha 3: 1 000,Quatro,tst,4,NM,,,, (a quantidade não é um número de cópias)');
    await t.must('Continuar');
    await tells(t, 'o id de outra', 'Dois. O id do arquivo é de outra: Um');
    await tells(t, 'o nome em outro idioma', '1 linha com um nome que não deu para conferir');
    await tells(t, 'o id que não há', 'Nada. O Scryfall não conhece o id do arquivo');
    await t.must('Continuar');
    await pressImport(t);
    await t.must('Importar');
    await tells(t, 'o fim', 'Importado em parte');
    expect('no banco', 'Dois 1 calado, Nada 1 calado, Quatro 1 calado proxy tst 4, Quatro 1 calado tst 4, Sete 1 calado tst 7, Um 1 calado tst 1', await t.looks('Um', 'Dois', 'Quatro', 'Sete', 'Siete', 'Nada'));
    await cleanUp(t, 'Um', 'Dois', 'Quatro', 'Sete', 'Siete', 'Nada');
  },
  'a inglesa e a portuguesa da mesma edição são duas linhas, e cada uma diz o idioma': async (t) => {
    const english = CSV_PRINTS.find((card) => card.name === 'Bilíngue').id;
    await openImport(t);
    await giveFile(t, csv('idiomas.csv', `2,Bilíngue,tst,8,NM,,,,${english}`, `1,Bilíngue,tst,8,NM,,,,${PORTUGUESE}`));
    await t.must('Continuar');
    await t.until('o destino', `ui.top()?.querySelector('select')`, 20_000);
    await pressImport(t);
    await t.must('Importar');
    await tells(t, 'o fim', 'Na coleção: 3 cartas');
    await t.must('Fechar');
    await t.place('Toda a coleção');
    const mine = `[...document.querySelectorAll('.line')].filter((line) => ui.text(line.querySelector('.card-name')) === 'Bilíngue')`;
    await t.until('as duas', `${mine}.length === 2`, 20_000);
    expect('à vista', 'EN,PT', await t.run(`${mine}.map((line) => ui.text(line.querySelector('.line-lang'))).sort().join()`));
    const spoken = await t.run(`${mine}.map((line) => line.querySelector('.card-open').getAttribute('aria-label')).sort().join(' | ')`);
    expect('para quem ouve', true, spoken.includes('TST 8 · inglês') && spoken.includes('TST 8 · português'));
    await capture(t, 'idiomas');
    // O filtro: só os idiomas que há, com o nome inteiro, junto com os outros filtros.
    const list = (label) => `[...document.querySelectorAll('.filters .field-label')].find((one) => ui.text(one.querySelector('span')) === '${label}')?.querySelector('select')`;
    const choose = (label, value) => t.run(`(() => { const one = ${list(label)}; one.value = '${value}'; one.dispatchEvent(new Event('change', { bubbles: true })); })()`);
    const seen = async (what, langs) => { await t.until(what, `${mine}.map((line) => ui.text(line.querySelector('.line-lang'))).sort().join() === '${langs}'`); };
    await t.until('os filtros', `document.querySelector('.filters.open') ? true : (ui.press('Filtros e ordem'), false)`);
    expect('os idiomas', 'Todos, inglês, português', await t.run(`[...${list('Idioma')}.options].map((one) => one.text).join(', ')`));
    await choose('Idioma', 'pt');
    await seen('só a portuguesa', 'PT');
    expect('o botão dos filtros marcado', true, await t.run(`document.querySelector('.filter-button').classList.contains('marked')`));
    expect('a lista fica no escolhido', 'pt', await t.run(`${list('Idioma')}.value`));
    await t.run(`${list('Idioma')}.scrollIntoView({ block: 'center' })`);
    await capture(t, 'filtro-idioma');
    await choose('Idioma', 'en');
    await seen('só a inglesa', 'EN');
    await choose('Edição', 'tst');
    await seen('com a edição', 'EN');
    await t.must('Limpar filtros');
    await seen('as duas de novo', 'EN,PT');
    expect('sem idioma', '', await t.run(`${list('Idioma')}.value`));
    await cleanUp(t, 'Bilíngue');
    await t.until('de um idioma só, a lista some', `!(${list('Idioma')})`, 10_000);
    await t.run(`ui.press('Filtros e ordem')`);
  },
  'criou o local e não gravou: tentar de novo usa o mesmo local': async (t) => {
    await toGoal(t, csv('mesmo local.csv', '2,Um,tst,1,NM,,,,'));
    await t.shut();
    await pressImport(t);
    await t.release();
    await t.must('Importar');
    await t.release();
    await t.release();
    await t.release('falha');
    await t.run('gate.isShut = false');
    await tells(t, 'o erro', 'Nada foi mudado');
    expect('nada entrou', '', await t.bank('Um'));
    await t.must('Tentar de novo');
    await tells(t, 'o fim', 'Na coleção');
    expect('no banco', 'Um 2 mesmo local', await t.bank('Um'));
    await t.must('Fechar');
    await t.settle();
    expect('um local só', 1, (await placesNow(t)).split(', ').filter((name) => name === 'mesmo local').length);
    await cleanUp(t, 'Um');
  },
  'sem internet, diz o que fica de fora, e depois tenta só essas': async (t) => {
    await openImport(t);
    await t.run('globalThis.isOffline = true');
    await giveFile(t, csv('sem rede.csv', '1,Só nome,,,NM,,,,', '2,Três,tst,3,NM,,,,', `1,Outra,tst,77,NM,,,,77777777-1111-4111-8111-111111111111`));
    await t.must('Continuar');
    await t.until('o que falta', `${inWindow}.includes('2 linhas ficam de fora')`, 60_000);
    await tells(t, 'o motivo', 'Três: TST 3 (sem internet)');
    await tells(t, 'a que tem id', '1 linha entra mesmo assim, sem conferir');
    await t.run(`ui.top().querySelector('input[type=checkbox]').click()`);
    await t.must('Continuar');
    await tells(t, 'a que sobra', '1 linha fica de fora.');
    await pressImport(t);
    await t.must('Importar');
    await tells(t, 'em parte', 'Importado em parte');
    expect('no banco', 'Outra 1 sem rede, Só nome 1 sem rede', await t.bank('Só nome', 'Outra', 'Três'));
    await t.run('globalThis.isOffline = false');
    await t.must('Tentar as que ficaram de fora');
    await t.until('o destino', `ui.top()?.querySelector('select')`, 20_000);
    expect('o mesmo local', 'sem rede', await chosenIn(t, 'Para onde vão as cartas'));
    await pressImport(t);
    await t.must('Importar');
    await tells(t, 'o fim', 'Na coleção: 2 cartas, em "sem rede".');
    expect('todas', 'Outra 1 sem rede, Só nome 1 sem rede, Três 2 sem rede', await t.bank('Só nome', 'Outra', 'Três'));
    await cleanUp(t, 'Só nome', 'Outra', 'Três');
  },
  'a edição que não se acha e a que é mais de uma ficam ditas': async (t) => {
    await openImport(t);
    await giveFile(t, csv('duvidas.csv', '1,Um,tst,99,NM,,,,', '1,Gêmea,dup,,NM,,,,', '1,Dois,tst,2,NM,,,,'));
    await t.must('Continuar');
    for (const words of ['não achei a que o arquivo diz', 'Um: TST 99', 'falta conferir a versão', 'Gêmea: DUP. Há mais de uma nesta coleção']) await tells(t, words, words);
    await cleanUp(t);
  },
  'a edição se escolhe no fim da importação, e o desfazer leva a importação inteira': async (t) => {
    const before = await everyLine(t);
    await toEnd(t, csv('escolher.csv', '2,Um,tst,99,NM,,,,', '1,Dois,tst,2,NM,,,,', '1,Gêmea,dup,,NM,,,,', '3,Nada,,,NM,,,,', '1,Um,tst,98,NM,,,,'));
    await tells(t, 'quantas faltam', '3 cartas entraram sem edição');
    expect('as linhas', 'Um: TST 99 Um: TST 98 3 cópias sem edição Escolher | Gêmea: DUP. Há mais de uma nesta coleção 1 cópia sem edição Escolher | Nada 3 cópias sem edição Escolher', await looseRows(t));
    await capture(t, 'fim');
    // Tela estreita e letra grande: nada passa da largura.
    await t.send('Emulation.setDeviceMetricsOverride', { width: 360, height: 740, deviceScaleFactor: 2, mobile: true });
    await t.run(`document.documentElement.style.fontSize = '200%'`);
    await t.sleep(300);
    expect('cabe na largura', true, await t.run(`ui.top().scrollWidth <= ui.top().clientWidth && [...ui.top().querySelectorAll('.check-row')].every((one) => one.scrollWidth <= one.clientWidth)`));
    if (process.env.CAPTURES) {
      const { data } = await t.send('Page.captureScreenshot', { format: 'png' });
      writeFileSync(join(process.env.CAPTURES, 'fim-360-letra-2.png'), Buffer.from(data, 'base64'));
    }
    await t.run(`document.documentElement.style.fontSize = ''`);
    await t.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await openChoice(t, 'Gêmea');
    await choose(t, 'Edição', 'DUP 2');
    await capture(t, 'escolha');
    await t.must('Gravar');
    await rowTells(t, 'Gêmea', 'agora DUP 2 · inglês, comum');
    expect('o botão fica, parado', 'Escolhida true', await t.run(`ui.text(${choiceOf('Gêmea')}) + ' ' + ${choiceOf('Gêmea')}.getAttribute('aria-disabled')`));
    expect('o foco não se perde', true, await t.run(`document.activeElement === ${choiceOf('Gêmea')}`));
    // Só parte das cópias: o que falta continua na tela.
    await openChoice(t, 'Um');
    await setCopies(t, 1);
    await t.must('Gravar');
    await rowTells(t, 'Um', '2 cópias sem edição');
    await openChoice(t, 'Um');
    await t.must('Gravar');
    await rowTells(t, 'Um', 'agora TST 1 · inglês, comum');
    await capture(t, 'depois');
    expect('no banco', 'Dois 1 escolher tst 2, Gêmea 1 escolher dup 2, Nada 3 escolher, Um 3 escolher tst 1', await t.looks('Um', 'Dois', 'Gêmea', 'Nada'));
    await tells(t, 'como desfazer', 'também as edições que você escolher aqui');
    await t.must('Fechar');
    await t.until('a barra', `ui.bar().includes('Importado: 8 cartas, em "escolher"') && ui.isOn('Desfazer')`);
    await t.must('Desfazer');
    await t.until('desfeito', `ui.bar().includes('Desfeito')`);
    await t.settle();
    expect('como antes', before, await everyLine(t));
  },
  'a edição escolhida que se junta à linha que já veio com ela diz isso, e a que falha se repete na janela ou depois dela': async (t) => {
    const before = await everyLine(t);
    for (const how of ['na janela', 'depois']) {
      await toEnd(t, csv('juntar.csv', '1,Um,tst,1,NM,,,,', '2,Um,tst,99,NM,,,,'));
      await openChoice(t, 'Um');
      await t.shut();
      await t.must('Gravar');
      await t.release('falha');
      await t.run('gate.isShut = false');
      await tells(t, 'o erro', 'Não consegui mudar a edição');
      expect(`${how}: nada mudou`, 'Um 1 juntar tst 1, Um 2 juntar', await t.looks('Um'));
      if (how === 'na janela') {
        await openChoice(t, 'Um');
        await t.must('Gravar');
        await rowTells(t, 'Um', 'agora TST 1 · inglês, comum');
        // O aviso da que falhou continua, e já não oferece repetir por cima da que entrou.
        await tells(t, 'o aviso', 'Os detalhes aparecem quando esta janela fechar.');
        await t.must('Fechar');
        await t.until('os detalhes', `ui.top() && !ui.text(ui.top()).includes('Importado')`);
        expect('repetir', false, await t.run(`!!ui.find('Tentar de novo')`));
        await t.must('Fechar');
      } else {
        await t.must('Fechar');
        await t.must('Tentar de novo');
        await t.settle();
      }
      expect(`${how}: juntas`, 'Um 3 juntar tst 1', await t.looks('Um'));
      await t.must('Desfazer');
      await t.until('desfeito', `ui.bar().includes('Desfeito')`);
      await t.settle();
      expect(`${how}: como antes`, before, await everyLine(t));
    }
  },
  'o banco que sai com o fim na tela leva o desfazer, e escolher lê de novo': async (t) => {
    await toEnd(t, csv('saiu.csv', '1,Um,tst,99,NM,,,,', '1,Gêmea,dup,,NM,,,,'));
    await openChoice(t, 'Um');
    expect('o que é', 'Comum, NM', await t.run(`ui.text(ui.top().querySelector('.deck-hint'))`));
    await t.must('Cancelar');
    const [key] = JSON.parse(await t.run('inBank()')).filter(([name]) => name === 'Um').map(([, , , id]) => id);
    await t.run(`places(${JSON.stringify({ remove_cards: { cards: [key] } })})`);
    await tells(t, 'o desfazer sai', 'Esta importação não dá para desfazer.');
    await t.until('dá para escolher', `${choiceOf('Um')}.getAttribute('aria-disabled') === 'false'`, 10_000);
    await t.run(`${choiceOf('Um')}.click()`);
    await rowTells(t, 'Um', 'não está mais entre as sem edição');
    await openChoice(t, 'Gêmea');
    await t.must('Gravar');
    await rowTells(t, 'Gêmea', 'agora DUP');
    await cleanUp(t, 'Um', 'Gêmea');
  },
  'três toques em "Escolher" abrem uma janela só, e três em "Gravar" não abrem outra': async (t) => {
    for (const gap of [0, 120, 300]) {
      await toEnd(t, csv('toques na escolha.csv', '2,Um,tst,99,NM,,,,', '1,Gêmea,dup,,NM,,,,'));
      await t.run(`${choiceOf('Um')}.scrollIntoView({ block: 'center' })`);
      await t.sleep(900);
      await fingers(t, await middleOf(t, choiceOf('Um')), 3, gap);
      await t.until('as edições', `ui.isOn('Gravar')`, 20_000);
      await t.sleep(900);
      expect(`${gap} ms: nada se grava`, 'Um 2 toques na escolha', await t.looks('Um'));
      await t.run(`ui.find('Gravar').scrollIntoView({ block: 'center' })`);
      await t.sleep(200);
      await fingers(t, await middleOf(t, `ui.find('Gravar')`), 3, gap);
      await rowTells(t, 'Um', 'agora TST 1');
      await t.sleep(900);
      expect(`${gap} ms: a do fim continua`, true, await t.run(`ui.isOn('Fechar') && !!${choiceOf('Gêmea')}`));
      expect(`${gap} ms: uma vez só`, 'Um 2 toques na escolha tst 1', await t.looks('Um'));
      await cleanUp(t, 'Um', 'Gêmea');
    }
  },
  'a escolha que falhou numa importação não se junta ao desfazer da seguinte': async (t) => {
    await toEnd(t, csv('primeira.csv', '2,Um,tst,99,NM,,,,'));
    await openChoice(t, 'Um');
    await t.shut();
    await t.must('Gravar');
    await t.release('falha');
    await t.run('gate.isShut = false');
    await tells(t, 'o erro', 'Não consegui mudar a edição');
    await t.must('Importar outro');
    await giveFile(t, csv('segunda.csv', '1,Dois,tst,2,NM,,,,'));
    await t.must('Continuar');
    await t.until('o destino', `ui.top()?.querySelector('select')`, 20_000);
    await pressImport(t);
    await t.must('Importar');
    await tells(t, 'o fim', 'Na coleção: 1 carta, em "segunda"');
    await t.must('Fechar');
    await t.must('Tentar de novo');
    await t.until('a barra é da escolha', `!ui.top() && ui.bar().includes('Um') && ui.isOn('Desfazer')`, 10_000);
    expect('escolhida', 'Dois 1 segunda tst 2, Um 2 primeira tst 1', await t.looks('Um', 'Dois'));
    await t.must('Desfazer');
    await t.settle();
    expect('só a escolha volta', 'Dois 1 segunda tst 2, Um 2 primeira', await t.looks('Um', 'Dois'));
    await cleanUp(t, 'Um', 'Dois');
  },
  'a mudança feita na lista não se junta ao desfazer da importação': async (t) => {
    await toGoal(t, csv('de longe.csv', '2,Um,tst,1,NM,,,,'));
    await pressImport(t);
    await t.shut();
    await t.must('Importar');
    // A pergunta se refaz com o local, e só então a gravação.
    await t.until('o pedido preso', 'gate.held.length');
    // A pessoa sai da tela antes da resposta, que chega na lista de outro local.
    await t.run(`[...document.querySelectorAll('.deck-tile a')].find((one) => ui.text(one).includes('Caixa A')).click()`);
    await t.until('a lista', `ui.text(document.querySelector('h1')) === 'Caixa A'`);
    await t.run('gate.open()');
    await t.until('a barra', `ui.bar().includes('Importado')`, 10_000);
    await t.settle();
    const [line] = JSON.parse(await t.run('inBank()')).filter(([, , place]) => place === 'Caixa A');
    const before = await t.looks(line[0]);
    await t.view(line[0]);
    expect('muda', true, await edit(t, 'Condição', 'DMG · Danificada', 1));
    await t.settle();
    await t.closeAll();
    expect('mudou', true, before !== await t.looks(line[0]));
    await t.must('Desfazer');
    await t.settle();
    expect('a mudança volta', before, await t.looks(line[0]));
    expect('a importação fica', 'Um 2 de longe tst 1', await t.looks('Um'));
    await cleanUp(t, 'Um');
  },
  'as do mesmo nome se dizem pela condição, e a escolha vai à linha certa': async (t) => {
    await toEnd(t, csv('gêmeas.csv', '1,Um,,,NM,,,,', '1,Um,,,DMG,,,,', '1,Nada,,,LP,foil,,,'));
    expect('as linhas', 'Um Comum NM 1 cópia sem edição Escolher | Um Comum DMG 1 cópia sem edição Escolher | Nada Foil SP 1 cópia sem edição Escolher', await looseRows(t));
    await capture(t, 'mesmo-nome');
    const second = `[...ui.top().querySelectorAll('.check-row button')][1]`;
    expect('o botão diz qual', 'Escolher: Um, Comum, DMG', await t.run(`${second}.getAttribute('aria-label')`));
    await t.until('dá para escolher', `${second}.getAttribute('aria-disabled') === 'false'`, 10_000);
    await t.run(`${second}.click()`);
    await t.until('as edições', `ui.top()?.querySelector('.card-choice') && ui.find('Gravar')`, 20_000);
    await t.sleep(700);
    expect('a janela diz qual', 'Comum, DMG', await t.run(`ui.text(ui.top().querySelector('.deck-hint'))`));
    await capture(t, 'mesmo-nome-escolha');
    await t.must('Gravar');
    await t.until('a segunda', `${second}.innerText.trim().toLowerCase() === 'escolhida'`, 10_000);
    const looks = await t.looks('Um');
    expect('só a danificada', true, looks.includes('Um 1 gêmeas Damaged tst 1') && looks.split(', ').includes('Um 1 gêmeas'));
    await cleanUp(t, 'Um', 'Nada');
  },
  'o banco que sai com a escolha aberta se lê de novo, e ela grava': async (t) => {
    await toEnd(t, csv('reabre.csv', '1,Gêmea,dup,,NM,,,,'));
    await openChoice(t, 'Gêmea');
    await choose(t, 'Edição', 'DUP 2');
    await t.run('takeOver([])');
    await t.sleep(1500);
    await t.until('dá para gravar', `ui.isOn('Gravar') && ui.find('Gravar').getAttribute('aria-disabled') !== 'true'`, 10_000);
    expect('a escolha fica', true, (await chosenIn(t, 'Edição')).includes('DUP 2'));
    await t.must('Gravar');
    await rowTells(t, 'Gêmea', 'agora DUP 2 · inglês, comum');
    expect('no banco', 'Gêmea 1 reabre dup 2', await t.looks('Gêmea'));
    await cleanUp(t, 'Gêmea');
  },
  'a escolha que ainda carrega não abre sobre outra etapa': async (t) => {
    await toEnd(t, csv('atrasada.csv', '1,Um,tst,99,NM,,,,'));
    await t.until('dá para escolher', `${choiceOf('Um')}.getAttribute('aria-disabled') === 'false'`, 10_000);
    await t.run(`${choiceOf('Um')}.click(); ui.find('Importar outro').click()`);
    await t.sleep(1500);
    expect('a etapa nova', true, await t.run(`ui.isOn('Escolher arquivo') && !document.querySelector('.edition-form')`));
    await cleanUp(t, 'Um');
  },
  'fechar no meio pergunta, e gravando a janela não fecha': async (t) => {
    await toGoal(t, csv('fechar.csv', '1,Um,tst,1,NM,,,,'));
    await t.escape();
    await tells(t, 'a pergunta', 'Largar este arquivo?');
    await t.must('Continuar');
    expect('o arquivo continua', true, await t.run(`!!${IMPORT_BUTTON}`));
    await t.shut();
    await pressImport(t);
    await t.escape();
    await t.sleep(400);
    await tells(t, 'gravando', 'Gravando');
    await t.release();
    await tells(t, 'a pergunta do banco', 'Sua coleção já tem cartas');
    await t.run('gate.isShut = false');
    await t.escape();
    await t.must('Largar');
    await t.until('fechou', '!ui.top()');
    expect('nada entrou', '', await t.bank('Um'));
    expect('nem o local', false, (await placesNow(t)).includes('fechar'));
  },
  'a busca das edições se cancela, e a resposta atrasada não troca o passo': async (t) => {
    await openImport(t);
    await t.run('globalThis.isSlow = true');
    await giveFile(t, csv('lenta.csv', '1,Três,tst,3,NM,,,,', '1,Um,tst,98,NM,,,,'));
    await t.must('Continuar');
    await tells(t, 'o andamento', 'Procurando as edições');
    await t.until('o pedido', 'globalThis.freed');
    await t.must('Cancelar');
    await t.run('globalThis.isSlow = false; freed()');
    await t.sleep(1500);
    expect('de volta ao conferido', true, await t.run(`ui.isOn('Continuar') && ${inWindow}.includes('O arquivo tem 2 cartas')`));
    await cleanUp(t);
  },
  'cabe em 360 px com letra grande': async (t) => {
    await t.send('Emulation.setDeviceMetricsOverride', { width: 360, height: 640, deviceScaleFactor: 2, mobile: true });
    await t.run(`document.documentElement.style.fontSize = '200%'`);
    const fits = async (what) => expect(`${what}: cabe`, true, await t.run(`(() => { const body = ui.top(); return body.scrollWidth <= body.clientWidth && [...body.querySelectorAll('button')].every((one) => one.getBoundingClientRect().right <= 361); })()`));
    await openImport(t);
    await fits('a escolha');
    await giveFile(t, csv(`${'nome comprido demais '.repeat(5)}.csv`, '1,Um,tst,99,NM,,,,', `1,${'Carta'.repeat(40)},,,NM,,,,`));
    await t.until('o conferido', `ui.isOn('Continuar')`);
    await fits('o conferido');
    await t.must('Continuar');
    await tells(t, 'o que falta', 'não achei');
    await fits('o que falta');
    await t.must('Continuar');
    await fits('o destino');
    await pressImport(t);
    await tells(t, 'a pergunta', 'Sua coleção já tem cartas');
    await fits('a pergunta');
    await t.run(`document.documentElement.style.fontSize = ''`);
    await t.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await cleanUp(t);
  },
  'o pedaço que não chega se diz, e se pede de novo com um toque': async (t) => {
    await openImport(t);
    await t.closeAll();
    for (const part of ['edit', 'data', 'deck']) {
      isCut = true;
      await t.send('Network.setBlockedURLs', { urls: ['*scryfall.*', `*split-${part}*`] });
      await t.send('Page.reload', { ignoreCache: true });
      await t.sleep(1000);
      await t.until('a tela', `globalThis.ui && document.querySelector('.deck-tile')`);
      await t.must('Adicionar');
      await t.must('Importar arquivo');
      await t.until(`${part}: o erro`, `ui.isOn('Tentar de novo')`, 20_000);
      expect(`${part}: nada a escolher`, false, await t.run(`!!ui.find('Escolher arquivo')`));
      await t.send('Network.setBlockedURLs', { urls: ['*scryfall.*'] });
      await t.must('Tentar de novo');
      await t.until(`${part}: veio`, `ui.isOn('Escolher arquivo')`, 20_000);
      isCut = false;
      expect(`${part}: o foco está na janela`, true, await t.run(`ui.top().contains(document.activeElement)`));
      await t.closeAll();
    }
  },
  '20 mil linhas entram, e se desfazem': async (t) => {
    const lines = Array.from({ length: 20_000 }, (_, at) => `1,Carta ${at},,,NM,,,,`);
    await openImport(t);
    const took = async (run, what, done) => {
      const start = Date.now();
      await run();
      await t.until(what, done, 60_000);
      return Date.now() - start;
    };
    const path = csv('grande.csv', ...lines);
    const read = await took(() => giveFile(t, path), 'lido', `ui.isOn('Continuar')`);
    const looked = await took(() => t.run(`ui.press('Continuar')`), 'procurado', `${inWindow}.includes('20.000 linhas sem edição')`);
    await t.must('Continuar');
    const asked = await took(() => t.run(`${IMPORT_BUTTON}.click()`), 'a pergunta', `${inWindow}.includes('Sua coleção já tem cartas') || ${inWindow}.includes('mas nenhuma igual')`);
    const wrote = await took(() => t.run(`ui.press('Importar')`), 'gravado', `${inWindow}.includes('Na coleção: 20.000 cartas')`);
    await t.must('Fechar');
    await t.until('dá para desfazer', `ui.isOn('Desfazer')`);
    const undone = await took(() => t.run(`ui.press('Desfazer')`), 'desfeito', `ui.bar().includes('Desfeito')`);
    console.log(`  20 mil linhas, em ms: ler ${read}, procurar ${looked}, perguntar ${asked}, gravar ${wrote}, desfazer ${undone}`);
    expect('nada ficou', '', await t.bank('Carta 1'));
  },
};

/** A carta em português, gravada com o nome em inglês, e a ficha que traz o impresso. */
const PRINTED = readdirSync(ANSWERS).flatMap((file) => JSON.parse(readFileSync(new URL(file, ANSWERS), 'utf8')).body?.data ?? [])
  .find((card) => card.name === COLOSSUS && card.printed_name);
/** Duas do mesmo tipo, que ficam na mesma parte da lista: o nome em inglês dela vem depois delas, e o impresso, no meio. */
const BESIDE = ['Alfa', 'Cuba'].map((name, at) => ({ ...PRINTED, id: `3333333${at}-3333-4333-8333-333333333333`, oracle_id: `4444444${at}-4444-4444-8444-444444444444`, name, printed_name: undefined, lang: 'en', collector_number: `90${at}` }));
const NAMED = [...BESIDE.map(({ id, name }) => [name, 1, 1, id]), [COLOSSUS, 2, 1, PRINTED.id], ['Zeta', 1, 1]];
const naming = {
  'a ficha que chega com a lista aberta troca o nome e o lugar da carta': async (t) => {
    const names = () => t.run(`ui.names('.line .card-name')`);
    const shown = PRINTED.printed_name;
    await t.until('a lista', `document.querySelectorAll('.line .card-name').length === 4`);
    expect('sem a ficha, o gravado', `Alfa, Cuba, ${COLOSSUS}, Zeta`, await names());
    await t.run(`globalThis.isSame = true; (${fakeScryfall})(${JSON.stringify([PRINTED, ...BESIDE])})`);
    await openExport(t);
    await t.until('as fichas', `(ui.press('Buscar as fichas'), !ui.top()?.querySelector('.file-bare') && ui.isOn('Exportar'))`, 90_000);
    await t.closeAll();
    await t.until('o nome impresso, na ordem dele', `ui.names('.line .card-name') === 'Alfa, ${shown}, Cuba, Zeta'`);
    expect('sem recarregar', true, await t.run('isSame'));
    const heard = await t.run(`[...document.querySelectorAll('.line .card-open')].map((one) => one.getAttribute('aria-label')).find((one) => one.startsWith('${shown}, 2 cópias')) ?? ''`);
    expect('a linha, a quem ouve', true, heard !== '');
    expect('o gravado não muda', true, (await t.bank(COLOSSUS)).startsWith(`${COLOSSUS} 2`));
    await t.view(shown);
    expect('a carta aberta', shown, await t.run('ui.viewed()'));
    await t.press('Editar');
    await t.until('o título da janela', `ui.text(ui.top()).includes('Editar ${shown}')`);
    await t.closeAll();
    await t.press('Selecionar várias');
    await t.run(`ui.touch('${shown}', 2)`);
    await t.sleep(200);
    await t.must('Remover');
    await t.settle();
    await t.until('o aviso', `ui.bar().includes('${shown}')`);
    await t.must('Desfazer');
    await t.settle();
    await t.until('a que voltou, no lugar', `ui.names('.line .card-name') === 'Alfa, ${shown}, Cuba, Zeta'`);
    await t.until('o aviso de desfeito', `ui.bar().includes('${shown}')`);
    // A busca acha pelos dois nomes, e mostra o impresso.
    for (const words of [shown, COLOSSUS]) {
      await t.run(`ui.search(${JSON.stringify(words)})`);
      await t.until(`achada por "${words}"`, `ui.names('.line .card-name') === '${shown}'`);
    }
    await t.run(`ui.search('')`);
  },
};

const GROUPS = [
  ['casos', CARDS, cases],
  ['outros', MORE, later],
  ['banco', LAST, last],
  ['editar', EDITED, editing],
  ['escrita', TYPED, typing],
  ['locais', SHELVED, shelving],
  ['adicionar', ADDED, addingCards],
  ['exportar', EXPORTED, exporting],
  ['importar', BROUGHT, importing],
  ['nomes', NAMED, naming],
];
const inPart = onlyPart === undefined ? null : groupsOf(onlyPart, GROUPS.map(([group]) => group));
let ran = 0;

try {
  for (const [group, cards, proofs] of GROUPS) {
    if (inPart && !inPart.includes(group)) continue;
    const mine = Object.entries(proofs).filter(([name]) => !chosen.length || wanted.some((part) => name.includes(part)));
    if (mine.length) await withChrome(dist, async (browser, origin) => {
      const t = await enter(browser, origin, backup(group, cards));
      await t.place('Caixa A');
      for (const [name, prove] of mine) {
        try {
          ran += 1;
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
  }
  for (const seed of failures.length || (inPart && !inPart.includes(DRAWS)) ? [] : seeds) {
    ran += 1;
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
  console.log(`${ran} casos e sorteios`);
  if (failures.length) throw new Error(`${failures.length} casos`);
  if (errors.length) throw new Error(`erros no console: ${errors.join('; ')}`);
} catch (error) {
  console.log(`FALHOU ${error.message}`);
  process.exitCode = 1;
}
