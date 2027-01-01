// As peças dos roteiros da câmera: as cartas inventadas, os eventos do leitor de mentira e a tela.
import { openTab, sleep } from './chrome.mjs';

/** Depois de um botão mudar, o toque só vale passado este tempo (`SETTLE_MS` da tela). */
export const SETTLED = 550;

/** O id diz a edição, o número e o idioma: é dele que o banco tira o idioma da carta. */
const id = (set, number, lang) => `${set}${number}${lang}`;

export const print = (name, number, { langs = [], set = 'abc', finishes = ['Nonfoil', 'Foil'], ...more } = {}) => ({
  card: 1, oracle_id: name, name, set, number, set_name: 'Edição inventada', released_at: '2009-07-17',
  kind: 'Regular', printed_set: 'abc', printed_number: number, printed_total: null, has_token: false,
  has_named_token: false, titles: [], has_english_pt: false, finishes,
  look: { frame: 'Y2003', border: 'Black', is_full_art: false, is_showcase: false, is_extended: false, promo: null },
  modern_footer: 'Yes',
  langs: ['en', ...langs.filter((lang) => lang !== 'en')].map((lang) => ({ lang, id: id(set, number, lang), finishes })), ...more,
});
/** O que o leitor diz do idioma quando nem o nome nem o rodapé dizem: o único que a impressão tem
 * ou, se são dois, nenhum, com os dois. */
const unsaid = ({ Enter, AskProxy, AskPrint }) => {
  // A certa pode estar fora da lista.
  if (AskPrint) return { maybe_langs: ['en', 'pt'] };
  const own = (Enter ?? AskProxy)?.langs.map(({ lang }) => lang);
  const langs = own ? ['en', 'pt'].filter((lang) => own.includes(lang)) : [];
  return langs.length === 1 ? { lang: { lang: langs[0], is_known: true } } : { maybe_langs: langs };
};
export const decision = (outcome, { lang, maybe_langs, ...more } = {}) => ({
  outcome, card: null, why: 'FooterAndName', is_final: true, by_choice: false, is_first_likely: false, lang: null, maybe_langs: [], title: null,
  maybe_foil: false, is_foil: false, maybe_token: false, name_distance: 0, proxies: [], ...more,
  ...(lang ? { lang } : maybe_langs ? { maybe_langs } : unsaid(outcome)),
});
export const enter = (name, number) => decision({ Enter: print(name, number) });

export const LANG = { lang: 'pt', is_known: true };
export const doubt = (name, ...numbers) => decision({ AskPrint: { prints: numbers.map((number) => print(name, number)), has_more: false } });

/** O que o banco guarda da carta escolhida, com o idioma, que ele só tem no id. */
const entered = (entry) => entry && {
  print: { name: entry.name, oracle_id: entry.print.oracle_id, set: entry.print.set, number: entry.print.number },
  finish: entry.finish, lang: entry.print.id.slice(-2), condition: entry.condition, proxy: entry.proxy, location: entry.location ?? null,
};

/** Em que pé a carta está, pelo que se gravou dela. */
function state({ step, entry, reading: { asking, options = [] } }) {
  if (step === 'Unread') return 'Unread';
  if (step === 'In') return entry ? { In: entered(entry) } : { Out: 'Dropped' };
  const prints = entry ? [entered(entry).print] : options.map(([set, number]) => ({ set, number }));
  const open = asking.what ? { Ask: { asked: asking.what, prints } } : { Twin: entered(entry) };
  return step === 'Same' ? { Same: open } : open;
}

/** A leva gravada, um `BatchRead`, do jeito que os roteiros a conferem. */
export const stored = (read) => read && {
  id: read.batch.id,
  defaults: { location: null, ...read.batch.defaults },
  cards: read.cards.map((one) => ({
    no: one.no,
    rev: one.rev,
    card: { name: one.name, copies: one.copies, auto: entered(one.auto), same_as: one.reading.same_as, defaults: one.reading.defaults, is_likely: !!one.reading.is_first_likely, state: state(one) },
  })),
};

const TAP = { x: 0, y: 0 };

/** O que os casos fazem com a tela. */
export async function screen(browser, origin, { storage = {}, width = 360, height = 740, letter = 1 } = {}) {
  const set = Object.entries(storage).map(([key, value]) => `sessionStorage.setItem(${JSON.stringify(key)}, ${JSON.stringify(value)});`);
  const tab = await openTab(browser, 'about:blank');
  await tab.send('Runtime.enable');
  await tab.send('Log.enable');
  await tab.drawCards();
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
      globalThis.conferir = (name) => [...document.querySelectorAll('.scan-check')].find((one) => one.querySelector('h3').textContent === name);
      globalThis.texto = (where) => document.querySelector(where)?.textContent.trim() ?? '';`,
  });
  await tab.send('Page.navigate', { url: `${origin}/camera` });
  const t = {
    ...tab,
    read: (...events) => tab.run(`leitor(${events.map((event) => JSON.stringify(event)).join(', ')})`),
    says: (what, where = '.scan-told') => tab.until(`"${what}" em ${where}`, `texto(${JSON.stringify(where)}).includes(${JSON.stringify(what)})`),
    title: (what) => t.says(what, '.scan-title'),
    /** O que se diz da carta em "Mais opções". */
    told: (what) => t.says(what, '.scan-more [role=status]'),
    hint: (what) => t.says(what, '.scan-hint'),
    foot: (what) => t.until(`o pé "${what}"`, `texto('.scan-count') === ${JSON.stringify(what)}`),
    /** Quantas esperam a pessoa. */
    waits: (count) => t.until(`${count} para conferir`, `texto('.scan-tocheck .scan-open') === '${count}'`),
    gone: (what) => tab.until(`sem ${what}`, `!document.querySelector(${JSON.stringify(what)})`),
    set: (key, value) => tab.run(`sessionStorage.setItem(${JSON.stringify(key)}, ${JSON.stringify(value)})`),
    async batch() {
      return stored(JSON.parse((await tab.run(`sessionStorage.getItem('leva-gravada')`)) ?? 'null')) ?? { cards: [] };
    },
    /** As cópias de cada carta que entrou. */
    async kept() {
      const { cards } = await t.batch();
      const entered = cards.filter(({ card }) => card.state.In);
      return Object.fromEntries(entered.map(({ no, card }) => [`${no} ${card.name}`, card.copies]));
    },
    /** As que esperam resposta, no banco. */
    async asks() {
      return (await t.batch()).cards.filter(({ card }) => card.state.Ask || card.state.Twin).map(({ no }) => no);
    },
    /** Muda uma carta por fora desta tela. */
    change: (no, copies) => tab.run(`(() => { const leva = JSON.parse(sessionStorage.getItem('leva-gravada'));
      const one = leva.cards.find((one) => one.no === ${no}); one.rev += 5; one.copies = ${copies};
      sessionStorage.setItem('leva-gravada', JSON.stringify(leva)); })()`),
    /** No fim, as contas do pé são as do banco. */
    async agree() {
      const foot = await tab.run(`document.querySelector('.scan-count') ? texto('.scan-count') : null`);
      if (foot === null || foot.includes('pendente')) return;
      await t.will('o pé e o banco', async () => {
        const foot = await tab.run(`[...document.querySelectorAll('.scan-count span')].map((one) => one.textContent)`.replace(/^/, 'JSON.stringify(') + ')');
        const [count, left] = JSON.parse(foot);
        const { cards } = await t.batch();
        const copies = cards.reduce((sum, { card }) => sum + card.copies, 0);
        const asks = (await t.asks()).length + cards.filter(({ card }) => card.state === 'Unread').length;
        // As repetidas seguidas se perguntam juntas, e a que já entrou também pode ter pergunta.
        const shown = Number(await tab.run(`texto('.scan-tocheck .scan-open')`));
        const agrees = asks ? shown >= 1 && shown <= cards.length : shown <= copies;
        return count === `Leva · ${copies}` && agrees ? 'iguais' : `pé "${count} ${left}", ${shown} para conferir, banco ${copies} e ${asks}`;
      }, 'iguais');
    },
    /** Fecha e abre a página. */
    async reload() {
      await tab.run('globalThis.isOld = true');
      await tab.send('Page.reload');
      await tab.until('a página nova', `!globalThis.isOld && document.querySelector('.scan-page h2')`);
    },
    /** Vai a outro endereço sem recarregar, como um toque no menu. */
    go: (path) => tab.run(`history.pushState(null, '', '${path}'); dispatchEvent(new PopStateEvent('popstate'))`),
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
    /** O dedo que sobra: toca de novo enquanto o botão ainda não vale. */
    async again(what) {
      const until = Date.now() + 200;
      while (Date.now() < until) await t.quick(what);
    },
    /** Um toque de quem viu o botão. */
    async tap(label, most) {
      const what = `botao(${JSON.stringify(label)}${most ? `, ${JSON.stringify(most)}` : ''})`;
      await tab.until(`o botão ${label}`, what);
      await sleep(SETTLED);
      await t.quick(what);
    },
    type: (text) => tab.until('a busca', `document.querySelector('.scan-hunt input')`).then(() => tab.run(`(() => {
      const one = document.querySelector('.scan-hunt input'); one.value = ${JSON.stringify(text)}; one.dispatchEvent(new Event('input', { bubbles: true })); })()`)),
    async pickFound(name) {
      const what = `[...document.querySelectorAll('.scan-found button')].find((one) => one.querySelector('b').textContent === ${JSON.stringify(name)})`;
      await tab.until(`${name} achada`, what);
      await sleep(SETTLED);
      await t.quick(what);
    },
    /** Abre "Para conferir". */
    async check() {
      if (await tab.run(`texto('h1').startsWith('Para conferir')`)) return;
      await tab.until('o pé', `document.querySelector('.scan-tocheck')`);
      await sleep(SETTLED);
      await t.quick(`document.querySelector('.scan-tocheck')`);
      await t.says('Para conferir', 'h1');
    },
    /** Abre a pergunta inteira desta carta. */
    async ask(name) {
      await t.check();
      const line = `conferir(${JSON.stringify(name)})`;
      const what = `(${line}?.querySelector('.scan-open-one') ?? [...${line}?.querySelectorAll('button') ?? []].find((one) => ['Ver todas', 'Ver as edições', 'Responder', 'Outro número'].includes(one.textContent)))`;
      await tab.until(`${name} para conferir`, what);
      await sleep(SETTLED);
      await t.quick(what);
      await tab.until('a pergunta', `document.querySelector('.scan-question')`);
    },
    /** Toca num botão da linha desta carta, em "Para conferir". */
    async answer(name, label) {
      await t.check();
      // Duas leituras da mesma carta podem esperar coisas diferentes: vale a que tem o botão.
      const what = `[...document.querySelectorAll('.scan-check')].filter((one) => one.querySelector('h3').textContent === ${JSON.stringify(name)}).flatMap((one) => [...one.querySelectorAll('button')]).find((one) => one.textContent.trim() === ${JSON.stringify(label)})`;
      await tab.until(`${label} em ${name}`, what);
      await sleep(SETTLED);
      await t.quick(what);
    },
    /** Escolhe esta edição, contada do zero, na pergunta aberta. */
    async option(at) {
      await tab.until(`a edição ${at}`, `document.querySelectorAll('.scan-question .scan-option')[${at}]`);
      await sleep(SETTLED);
      await t.quick(`document.querySelectorAll('.scan-question .scan-option')[${at}]`);
    },
    /** Abre a lista da leva. */
    async list() {
      await tab.until('o pé', `document.querySelector('.scan-count')`);
      await sleep(SETTLED);
      await t.quick(`document.querySelector('.scan-count')`);
      await t.says('Leva', 'h1');
    },
    /** Toca num botão da linha desta carta, na lista. */
    async inLine(name, label) {
      const what = `[...linha(${JSON.stringify(name)})?.querySelectorAll('button') ?? []].find((one) => one.textContent.trim() === ${JSON.stringify(label)})`;
      await tab.until(`${label} em ${name}`, what);
      await sleep(SETTLED);
      await t.quick(what);
    },
    async more() {
      await t.tap('Mais opções');
      await t.says('Mais opções', 'h1');
    },
    /** Volta a ler, de onde estiver. */
    async resume() {
      await t.tap('Voltar a ler');
      await tab.until('a leitura', `botao('Pausar')`);
    },
    async start() {
      await t.tap('Iniciar');
      await tab.until('a leitura', `botao('Pausar')`);
    },
  };
  return t;
}

export function same(what, got, expected) {
  const [one, other] = [JSON.stringify(got), JSON.stringify(expected)];
  if (one !== other) throw new Error(`${what}: veio ${one}, e era ${other}`);
}
