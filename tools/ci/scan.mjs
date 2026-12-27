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
    title: (what) => t.says(what, '.scan-card h2'),
    set: (key, value) => tab.run(`sessionStorage.setItem(${JSON.stringify(key)}, ${JSON.stringify(value)})`),
    async kept() {
      return JSON.parse((await tab.run(`sessionStorage.getItem('leva-gravada')`)) ?? '{}');
    },
    async asked() {
      return ((await tab.run(`sessionStorage.getItem('leitor-pedidos')`)) ?? '').trim().split(' ');
    },
    async place(what) {
      const place = JSON.parse(await tab.run(`(() => { const one = ${what}; if (!one) return 'null';
        const { x, y, width, height } = one.getBoundingClientRect(); return JSON.stringify({ x, y, width, height }); })()`));
      if (!place) throw new Error(`não achei ${what}`);
      return place;
    },
    async down(what) {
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
    same('pedidos antes da carta', (await t.asked()).filter((one) => one !== 'set_area'), ['status', 'open', 'start']);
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
    await t.until('a frase falada', `texto('.scan > .unseen') === 'Raposa do Vale, ABC 146, entrou.'`);
    await t.until('a conta', `texto('.scan-foot p').startsWith('Leva · 1')`);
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

  async 'o toque vale para a carta em que o dedo desceu'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.says('✓ Entrou.');
    await sleep(SETTLED);
    // A carta troca com o dedo no botão.
    await t.down(`botao('Desfazer')`);
    await t.read({ leu: 2, decisao: enter('Coruja do Lago', '12') });
    await t.title('Coruja do Lago');
    await t.up();
    await t.until('a primeira desfeita', `linha('Raposa do Vale').textContent.includes('Desfeita')`);
    same('só ela', await t.kept(), { '1 Raposa do Vale': 0, '2 Coruja do Lago': 1 });
    // O dedo que desce logo depois da troca ia para a outra: não vale.
    await sleep(SETTLED);
    await t.read({ leu: 3, decisao: enter('Lobo da Neblina', '88') });
    await t.title('Lobo da Neblina');
    await t.quick(`botao('Desfazer', '.scan-acts button')`);
    await sleep(300);
    same('nada mais', await t.kept(), { '1 Raposa do Vale': 0, '2 Coruja do Lago': 1, '3 Lobo da Neblina': 1 });
    // Também quando a nova ainda não tem botão nenhum.
    await sleep(SETTLED);
    await t.down(`botao('Desfazer', '.scan-acts button')`);
    await t.read({ leu: 4, nome: 'Ponte Antiga' });
    await t.title('Ponte Antiga');
    await t.up();
    await t.until('a terceira desfeita', `linha('Lobo da Neblina').textContent.includes('Desfeita')`);
  },

  async 'a resposta velha fica com a carta dela'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, nome: 'Raposa do Vale' }, { leu: 2, nome: 'Coruja do Lago' });
    await t.title('Coruja do Lago');
    await t.until('a que saiu', `linha('Raposa do Vale').textContent.includes('Saiu antes')`);
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.until('a que entrou', `linha('Raposa do Vale').textContent.includes('✓ Entrou.')`);
    await t.title('Coruja do Lago');
    await t.says('Vendo a edição…');
    // Repetida, ou outra para a mesma carta, não muda nada.
    await t.read({ leu: 1, decisao: enter('Ponte Antiga', '201') }, { leu: 1, nome: 'Ponte Antiga' });
    await sleep(200);
    same('gravadas', await t.kept(), { '1 Raposa do Vale': 1 });
    await t.read({ leu: 2, decisao: { ...enter('Coruja do Lago', '12'), is_final: false } });
    await sleep(200);
    same('a que ainda pode mudar', await t.kept(), { '1 Raposa do Vale': 1 });
  },

  async 'troca no meio da leitura'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, nome: 'Raposa do Vale' });
    await t.until('a moldura cheia', `document.querySelector('.scan-frame.seen')`);
    await t.read({ saiu: 1 });
    await t.says('Saiu antes de eu ver a edição. Não entrou.');
    await t.until('a moldura vazia', `!document.querySelector('.scan-frame.seen')`);
    await t.until('a pendente', `texto('.scan-open') === '1 pendente'`);
    same('nada gravado', await t.kept(), {});
  },

  async 'a mesma carta de novo não soma sozinha'(open) {
    const t = await open();
    await t.start();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.says('✓ Entrou.');
    await t.read({ saiu: 1 }, { leu: 2, decisao: enter('Raposa do Vale', '146') });
    await t.says('É outra cópia?');
    same('uma', await t.kept(), { '1 Raposa do Vale': 1 });
    await t.tap('É a mesma');
    await t.says('Não somei.');
    await t.read({ leu: 3, decisao: enter('Raposa do Vale', '146') });
    await t.says('É outra cópia?');
    await t.tap('É outra: somar 1');
    await t.says('✓ Entrou.');
    same('duas', await t.kept(), { '1 Raposa do Vale': 1, '3 Raposa do Vale': 1 });
    // Com outra no meio, é cópia nova.
    await t.read({ leu: 4, decisao: enter('Coruja do Lago', '12') }, { leu: 5, decisao: enter('Raposa do Vale', '146') });
    await t.says('✓ Entrou.');
    same('três', (await t.kept())['5 Raposa do Vale'], 1);
  },

  async 'o que tem dúvida não entra, e diz por quê'(open) {
    const t = await open();
    await t.start();
    const prints = [print('Raposa do Vale', '146'), print('Raposa do Vale', '149')];
    const doubts = [
      [decision({ AskPrint: { prints, has_more: false } }), 'Pode ser ABC 146, ABC 149. Não entrou.'],
      [{ ...enter('Raposa do Vale', '146'), maybe_foil: true }, 'Não sei se é comum ou foil.'],
      [{ ...enter('Raposa do Vale', '146'), maybe_token: true }, 'Pode ser uma ficha.'],
      [decision('NoAnswer'), 'Continuo tentando.'],
    ];
    for (const [at, [decisao, text]] of doubts.entries()) {
      await t.read({ leu: at + 1, decisao });
      await t.says(text);
    }
    await t.title('Ainda não li o nome');
    await t.until('as quatro', `texto('.scan-open') === '4 pendentes'`);
    same('nada gravado', await t.kept(), {});
    // A que não se leu, e depois se leu.
    await t.read({ leu: 4, decisao: enter('Coruja do Lago', '12') });
    await t.says('✓ Entrou.');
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
    await t.until('a conta', `texto('.scan-foot p') === 'Leva · 6'`);
    same('entrou', (await t.kept())['1 Raposa do Vale'], 1);
    // O banco grava e cai antes de responder: repetir não soma.
    await t.set('banco-falha', 'keep');
    await t.set('banco-erro', 'Interrupted');
    await t.set('banco-entrou', 'keep');
    await t.read({ leu: 7, decisao: enter('Ponte Antiga', '201') });
    await t.says('Não sei se foi gravada.');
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
    await t.until('a gravação', `sessionStorage.getItem('leva-gravada')`);
    await t.read({ leu: 3, decisao: enter('Lobo da Neblina', '88') });
    await t.run(`history.pushState(null, '', '/camera'); dispatchEvent(new PopStateEvent('popstate'))`);
    await t.title('Coruja do Lago');
    await t.says('Saiu antes de eu ver a edição.');
    await t.until('a que entrou', `linha('Raposa do Vale').textContent.includes('✓ Entrou.')`);
    await t.until('a pausa', `botao('Iniciar')`);
    // O leitor conta do começo outra vez, e a leva não.
    await t.start();
    await t.read({ leu: 1, decisao: enter('Ponte Antiga', '201') });
    await t.says('✓ Entrou.');
    same('gravadas', await t.kept(), { '1 Raposa do Vale': 1, '3 Ponte Antiga': 1 });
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
          for (const what of ['.scan-frame', '.scan-foot', '.scan-foot .button', '.scan-card h2', '.scan-acts']) {
            if (!inside(document.querySelector(what).getBoundingClientRect(), page)) wrong.push(what + ' fora da tela');
          }
          const body = document.querySelector('.scan-body');
          if (body.scrollWidth > body.clientWidth) wrong.push('o painel rola para o lado');
          const box = body.getBoundingClientRect();
          if (!inside(document.querySelector('.scan-acts').getBoundingClientRect(), box)) wrong.push('os botões da carta só aparecem rolando');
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
      }
    }
  },
};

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
