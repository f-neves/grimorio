// A leva da câmera em toques e leituras sorteados, com o banco de mentira lento, com falhas e com
// recarregar no meio. A cada passo, o que a tela diz é o que o banco tem.
//
// node tools/ci/scan-race.mjs <pasta> [sementes]
//
// A semente repete as escolhas; o tempo de cada resposta varia um pouco de uma vez para outra.
import { errorIn, sleep, withChrome } from './chrome.mjs';
import { SETTLED, decision, print, same, screen, stored } from './scan-page.mjs';

const [dist = 'dist', ...seeds] = process.argv.slice(2);
const STEPS = Number(process.env.STEPS ?? 60);
// A "xyz 146" tem o número da "abc 146": só a edição as separa.
const CARDS = [['Raposa do Vale', '146'], ['Raposa do Vale', '149'], ['Coruja do Lago', '12'], ['Lobo da Neblina', '88'], ['Raposa do Vale', '146', 'xyz']];
// A que a busca acha.
const FOUND = ['Shock', '156'];
/** A impressão inteira. O id curto não vira endereço de imagem: nada se pede à internet. */
const whole = ([name, number, set = 'abc']) => print(name, number, {
  set, printed_set: set, oracle_id: `${name} ${set}`, langs: ['pt'],
});
const PRINTS = [...CARDS, FOUND].map(whole);
/** A edição e o número, que dizem qual é a impressão. */
const key = ({ set, number }) => `${set} ${number}`;
const LEFT_OUT = ['Undo', 'Drop(Dropped)', 'Drop(Token)', 'Again(0)'];
/** A pergunta que se guarda: da edição, do acabamento ou das cópias. */
const isAsk = ({ Ask, Twin }) => !!(Ask || Twin);
const PLACES = { azul: 'Fichário azul', caixa: 'Caixa da estante' };
const CODES = { NearMint: 'NM', SlightlyPlayed: 'SP' };
const PERMITS = ['Tirar assim mesmo', 'Corrigir assim mesmo', 'Acertar a leva', 'Pôr de novo'];

function dice(seed) {
  let state = seed;
  const roll = () => {
    state = (state + 0x6d2b79f5) | 0;
    let t = Math.imul(state ^ (state >>> 15), 1 | state);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  return { roll, chance: (part) => roll() < part, one: (list) => list[Math.floor(roll() * list.length)] };
}

/** Roda na página, de uma vez só: nada muda no meio. */
const LOOK = `JSON.stringify({
  path: location.pathname,
  foot: [...document.querySelectorAll('.scan-count span')].map((one) => one.textContent),
  told: document.querySelector('.scan-question') ? '' : texto('.scan-told'),
  finish: !!botao('Terminar a leva'),
  running: !!botao('Pausar'),
  ready: !!botao('Iniciar'),
  buttons: [...document.querySelectorAll('.scan-page button:not(.away)')].filter((one) => one.getAttribute('aria-disabled') !== 'true').length,
  asking: document.querySelectorAll('.scan-question button:not(.away)').length,
  sent: JSON.parse(sessionStorage.getItem('banco-a-caminho') ?? '[]'),
  refused: JSON.parse(sessionStorage.getItem('banco-recusou') ?? '[]'),
  ending: !!sessionStorage.getItem('banco-terminando'),
  opening: !!sessionStorage.getItem('banco-abrindo'),
  list: !!document.querySelector('.scan-list'),
    stuck: texto('.scan-cannot h2'),
  strip: texto('.scan-strip'),
  permit: ['Tirar assim mesmo', 'Corrigir assim mesmo', 'Acertar a leva', 'Pôr de novo'].some((label) => botao(label)),
  fails: sessionStorage.getItem('banco-falha') ?? '',
  permits: (sessionStorage.getItem('banco-permissoes') ?? '').split(' ').filter(Boolean).map(Number),
  acts: JSON.parse(sessionStorage.getItem('acoes') ?? '[]'),
  batch: JSON.parse(sessionStorage.getItem('leva-gravada') ?? 'null'),
})`;

/** Guarda os toques que a tela aceitou, com o número da carta e a opção escolhida, e quando ela
 * soube que a leva acabou. */
const TAPS = `{
  const log = console.log;
  console.log = (...said) => {
    const found = /^câmera: (\\d+) (\\w+(?:\\(\\w+\\))?)/.exec(said[0].replace(/TakeAnyway.*/, 'TakeAnyway'));
    if (!found) return log(...said);
    const acts = JSON.parse(sessionStorage.getItem('acoes') ?? '[]');
    const part = (what) => what.exec(said[0])?.[1];
    if (found[2] === 'Copies') {
      // De cada leitura da pergunta, se é outra cópia, e as outras com que ela se comparava.
      const [, list, copies] = /Copies\\(\\[(.*)\\], (\\d+)\\)/.exec(said[0]);
      const asked = list.split('SeenCard ').slice(1);
      asked.forEach((one, at) => {
        const [no, ...others] = [...one.matchAll(/no: (\\d+)/g)].map(([, no]) => Number(no));
        acts.push([no, 'Again(' + (at < Number(copies) ? 1 : 0) + ')', others]);
      });
      sessionStorage.setItem('acoes', JSON.stringify(acts));
      return;
    }
    // A impressão, o acabamento e o idioma.
    const pick = /^Pick/.test(found[2]) && [part(/[ {]set: "([^"]*)"/) + ' ' + part(/[ {]number: "([^"]*)"/), part(/\\}, finish: (\\w+)/), part(/, lang: Some\\("(\\w+)"\\), condition/)];
    acts.push([Number(found[1]), found[2], ...(pick ? [pick] : [])]);
    sessionStorage.setItem('acoes', JSON.stringify(acts));
  };
}`;

async function race(browser, origin, seed) {
  const { roll, chance, one } = dice(seed);
  const t = await screen(browser, origin, { storage: { 'leitor-edicoes': JSON.stringify(PRINTS) } });
  await t.send('Page.addScriptToEvaluateOnNewDocument', { source: TAPS });
  await t.run(TAPS);
  const log = [];
  /** O que o leitor contou de cada carta da leva, pelo número dela. */
  let cards = new Map();
  /** A conta do leitor começa depois desta. */
  let base = 0;
  let last = 0;
  /** Decisões que ainda não chegaram. */
  let late = [];
  let batchId = null;
  /** Quantos toques e licenças houve antes desta leva. */
  let before = { acts: 0, permits: 0 };
  /** Outra janela terminou a leva: até tocar em algo, a tela não sabe. */
  let isEnded = false;
  /** Quantas cópias cada carta já tinha, e até que toque isso valia. */
  let known = new Map();
  let habits = [];
  /** O banco mudou por fora da tela: até recarregar, ela não sabe. */
  let isStale = false;
  /** Uma resposta se perdeu, e a tela pode não saber o que entrou. */
  let isUnsure = false;
  /** Houve linha mexida, e a pergunta dela não se guarda. */
  let hasBlocks = false;
  /** O banco disse que uma linha sumiu: ela conta zero, e a leva guardada ainda não o sabe. */
  let hasGone = false;
  /** As que o banco já teve. */
  let inBank = new Set();
  /** Até que toque cada número foi de uma leitura que se perdeu. */
  let lost = new Map();
  /** De cada uma que a pessoa disse ser a mesma, o que a outra era. */
  let sames = new Map();
  /** Até que toque isso já se anotou. */
  let noted = 0;
  /** As que mudaram por fora da tela. */
  let outside = new Set();

  const look = async () => {
    const seen = JSON.parse(await t.run(LOOK));
    seen.batch = stored(seen.batch);
    if (seen.batch && seen.batch.id !== batchId) {
      if (batchId !== null) log.push('(leva nova)');
      if (batchId !== null && !seen.acts.slice(before.acts).some(([no, act]) => !no && act === 'Terminou')) throw new Error('a leva mudou sem a tela dizer que a outra terminou');
      [cards, base, last, late, isStale, isUnsure, hasBlocks, isEnded, known, inBank, hasGone, lost, sames, outside] = [new Map(), 0, 0, [], false, false, false, false, new Map(), new Set(), false, new Map(), new Map(), new Set()];
      batchId = seen.batch.id;
      before = { acts: seen.acts.length, permits: seen.permits.length };
      noted = seen.acts.length;
    }
    noteSames(seen);
    for (const { no } of seen.batch?.cards ?? []) inBank.add(no);
    return seen;
  };

  /** As cópias da carta, só pelo que se respondeu: a que passou é uma, até alguém dizer outra coisa. */
  const expected = (seen, no) => {
    const from = known.get(no) ?? { at: before.acts, copies: 1 };
    let { copies, isOut = false } = from;
    for (const [one, act] of seen.acts.slice(from.at)) {
      if (one !== no) continue;
      const again = /^Again\((\d+)\)/.exec(act);
      // "Deixar como está" volta ao que o banco tem.
      if (act === 'LeaveIt') return null;
      if (act === 'AddOne') copies += 1;
      else if (act === 'Undo') copies = 0;
      else if (act === 'Redo') copies = Math.max(copies, 1);
      else if (again) [copies, isOut] = again[1] === '0' ? [0, true] : [Math.max(copies, 1), false];
      else if (act.startsWith('Drop')) [copies, isOut] = [0, true];
      else if (act.startsWith('Pick') && isOut) [copies, isOut] = [1, false];
    }
    return copies;
  };

  /** A edição e o acabamento que se escolheram por último, se alguém escolheu. */
  const chosen = (seen, no) => {
    const from = known.get(no) ?? { at: before.acts };
    const own = seen.acts.slice(from.at).filter((one) => one[0] === no);
    // "Falta" é a edição que não valeu: o acabamento dela se pergunta antes.
    const picks = own.filter(([, act], at) => act.startsWith('Pick') && own[at + 1]?.[1] !== 'Falta');
    // O acabamento é o da edição que se escolheu, por mais que se tenha feito no meio.
    let [edition, trying] = [from.edition, undefined];
    for (const [at, [, act, pick]] of own.entries()) {
      if (act === 'PickFinish' && (trying ?? edition)) same(`a edição da ${no}, entre a escolha e o acabamento`, pick[0], trying ?? edition);
      if (act.startsWith('Pick') && own[at + 1]?.[1] === 'Falta') trying = pick[0];
      else if (act.startsWith('Pick')) [edition, trying] = [pick[0], undefined];
      else if (['Back', 'Fix', 'Wide'].includes(act)) trying = undefined;
      else if (act === 'LeaveIt') [edition, trying] = [];
    }
    return picks.at(-1)?.[2] ?? from.pick;
  };

  /** A marca de proxy que a pessoa pôs, ou tirou, por último. Sem toque nela, não se sabe por aqui. */
  const marked = (seen, no) => {
    const from = known.get(no) ?? { at: before.acts };
    let { proxy } = from;
    for (const [one, act] of seen.acts.slice(from.at)) {
      if (one !== no) continue;
      if (act.startsWith('Proxy')) proxy = act === 'Proxy(true)';
      else if (act === 'LeaveIt') proxy = undefined;
    }
    return proxy;
  };

  /** De quais a pessoa disse que esta é outra cópia, só pelos toques. O número de uma leitura que se
   * perdeu passou para outra carta, e o que se disse antes não vale para ela. */
  const compared = (seen, no) => seen.acts.flatMap(([one, act, others], at) => {
    if (at < before.acts || one !== no || act !== 'Again(1)' || at < (lost.get(no) ?? 0)) return [];
    return others.filter((other) => at >= (lost.get(other) ?? 0));
  });

  /** Que carta ela é, pelo que está guardado: o nome e a impressão, se já se sabe. */
  const identity = ({ name, state }) => {
    const own = state.Same ?? state;
    const print = (own.In ?? own.Twin)?.print ?? (own.Ask?.asked === 'Finish' && own.Ask.prints.length === 1 ? own.Ask.prints[0] : undefined);
    return { name, print: print && key(print) };
  };

  /** Anota, na hora do toque, que carta era cada uma das outras. */
  const noteSames = (seen) => {
    const states = new Map((seen.batch?.cards ?? []).map(({ no, card }) => [no, card]));
    for (const [no, act, others] of seen.acts.slice(noted)) {
      if (act !== 'Again(0)') continue;
      const olds = others.filter((other) => states.has(other)).map((other) => [other, identity(states.get(other))]);
      sames.set(no, [...(sames.get(no) ?? []), ...olds]);
    }
    noted = seen.acts.length;
  };

  /** As duas podem ser a mesma carta, pelo que o leitor disse e pelo que se escolheu. */
  const isTwin = (one, other) => one.keys.some((key) => other.keys.includes(key))
    || (one.name === other.name && (one.isVague || other.isVague || !one.keys.length || !other.keys.length));

  /** A que ela é: a própria ou, se é a mesma de outra, a do fim da corrente. */
  const rootOf = (states, no) => {
    for (let turn = 0; turn <= states.size; turn += 1) {
      const card = states.get(no);
      if (!card?.state.Same) return no;
      ({ no } = card.same_as);
    }
    throw new Error(`a corrente da ${no} dá volta`);
  };

  /** Duas que podem ser a mesma carta estão na coleção, e ninguém disse que são duas? */
  const unasked = (seen, kept) => {
    const states = new Map(kept.map(({ no, card }) => [no, card]));
    const run = kept.map(({ no, card }) => {
      const read = cards.get(no);
      const print = card.state.In?.print;
      return { no, name: card.name, isVague: read?.isVague, keys: [...(read?.keys ?? []), ...(print ? [key(print)] : [])], isSame: !!card.state.Same, isIn: !!print && card.copies > 0 };
    });
    const told = (one, other) => compared(seen, one).some((no) => rootOf(states, no) === other);
    const pairs = [];
    for (const [at, now] of run.entries()) {
      if (!now.isIn) continue;
      const near = [];
      for (const old of run.slice(0, at).reverse()) {
        if (!old.name && !old.keys.length) continue;
        const root = old.isSame && run.find(({ no }) => no === rootOf(states, old.no));
        if (root && isTwin(now, root)) {
          near.push(root);
          continue;
        }
        if (!isTwin(now, old)) break;
        near.push(old);
      }
      // Sem a câmera ficar vazia, valem todas, com outra no meio ou não.
      const from = cards.get(now.no)?.from ?? Infinity;
      for (const old of run.slice(0, at).filter(({ no }) => no >= from)) {
        const root = run.find(({ no }) => no === rootOf(states, old.no)) ?? old;
        if (isTwin(now, old) || isTwin(now, root)) near.push(root);
      }
      for (const old of near) {
        if (old.no !== now.no && old.isIn && !told(now.no, old.no) && !told(old.no, now.no)) pairs.push([old.no, now.no]);
      }
    }
    return pairs;
  };

  const checkRepeats = (seen, kept) => {
    const [pair] = unasked(seen, kept);
    if (pair) throw new Error(`a ${pair[1]} pode ser a ${pair[0]} outra vez, e as duas entraram sem ninguém dizer`);
    // A que é a mesma de outra só fica assim enquanto a outra tem cópia, ou ainda pode ter.
    const states = new Map(kept.map(({ no, card }) => [no, card]));
    for (const { no, card } of kept) {
      if (!card.state.Same) continue;
      const root = states.get(rootOf(states, no));
      if (!root || !(isAsk(root.state) || (root.state.In && root.copies))) throw new Error(`a ${no} é a mesma da ${card.same_as.no}, que não está na coleção`);
      // E enquanto a outra é a carta que a pessoa viu, ou a impressão que chegou depois é uma das desta.
      const other = states.get(card.same_as.no);
      const now = identity(other);
      const mine = [...(cards.get(no)?.keys ?? []), ...[identity(card).print].filter(Boolean)];
      const isStill = ([of, was]) => {
        if (of !== card.same_as.no) return false;
        if (was.print) return was.print === now.print;
        if (was.name && was.name !== now.name) return false;
        return !now.print || mine.includes(now.print) || (!mine.length && !cards.get(no)?.isVague && card.name === now.name);
      };
      const was = sames.get(no) ?? [];
      if (was.length && !was.some(isStill)) throw new Error(`a ${no} é a mesma da ${card.same_as.no}, que era ${JSON.stringify(was)} e agora é ${JSON.stringify(now)}`);
    }
  };

  /** O que a carta guardada já diz da escolha. A metade que falta, a pergunta ainda faz. */
  const picked = ({ state }) => {
    if (state.In) return [key(state.In.print), state.In.finish];
    return state.Twin ? [key(state.Twin.print), state.Twin.finish] : undefined;
  };

  /** Daqui em diante, isto é o que se sabe de cada carta. */
  const settleCard = (seen, { no, card }) => known.set(no, {
    at: seen.acts.length, copies: isAsk(card.state) || card.state === 'Unread' ? 1 : card.copies, isOut: !!(card.state.Out || card.state.Same), pick: picked(card), proxy: card.state.In?.proxy,
    edition: picked(card)?.[0] ?? (card.state.Ask?.asked === 'Finish' && card.state.Ask.prints.length === 1 ? key(card.state.Ask.prints[0]) : undefined),
  });
  /** Só das que podiam estar por gravar: das outras, vale o que se respondeu. */
  const settleCopies = (seen, kept, nos) => {
    for (const one of kept) if (nos.has(one.no)) settleCard(seen, one);
  };

  const check = (seen) => {
    if (seen.stuck) {
      if (seen.running || seen.ready || seen.foot.length || seen.asking) throw new Error(`"${seen.stuck}", e a tela segue`);
      return;
    }
    if (batchId && !seen.batch) {
      // Terminada no banco: ou a tela espera a resposta, ou já abre outra.
      const isKnown = seen.ending || seen.opening || isEnded || seen.acts.slice(before.acts).some(([no]) => !no);
      if (!isKnown && seen.path === '/camera' && (seen.running || seen.ready)) throw new Error('dá para ler numa leva que terminou');
      return;
    }
    const kept = seen.batch?.cards ?? [];
    const acts = (no, ...names) => seen.acts.slice(before.acts).filter((one) => one[0] === no && names.some((name) => one[1].startsWith(name))).length;
    const permits = seen.permits.slice(before.permits);
    for (const no of new Set(permits)) {
      const sent = permits.filter((one) => one === no).length;
      if (sent > acts(no, 'TakeAnyway')) throw new Error(`${sent} pedidos da ${no} com licença, e ${acts(no, 'TakeAnyway')} respostas`);
    }
    if (seen.ending && (seen.running || seen.ready)) throw new Error('dá para ler com a leva terminando');
    for (const { no, card } of kept) {
      const entered = card.state.In;
      const read = cards.get(no);
      if (!entered) continue;
      if (!read) throw new Error(`a carta ${no}, ${card.name}, entrou sem ter passado`);
      const { name, oracle_id, set, number } = PRINTS.find((one) => key(one) === key(entered.print));
      same(`a impressão da ${no}`, entered.print, { name, oracle_id, set, number });
      if (entered.print.name !== read.name && !acts(no, 'Pick') && !known.get(no)?.pick) throw new Error(`a ${no} era ${read.name}, e entrou ${entered.print.name}`);
      // O que não se leu é o do padrão da leva, que aqui não muda de idioma.
      const lang = read.isEarly && entered.lang === 'en' ? 'en' : (read.lang ?? 'en');
      same(`o idioma da ${no}`, entered.lang, lang);
      if (key(entered.print) !== read.key && !acts(no, 'Pick')) throw new Error(`a edição da ${no} mudou sem ninguém escolher`);
      // A faixa dizia para onde ela ia quando passou, e corrigir não muda isso.
      const words = [PLACES[entered.location] ?? 'sem local', CODES[entered.condition]].filter(Boolean).join(' · ');
      const terms = read.strips.map((strip) => strip.split(' · ').filter((part) => !/^(comum|proxies$)/.test(part)).join(' · '));
      if (!terms.includes(words)) throw new Error(`a ${no} entrou em "${words}", e a faixa dizia "${read.strips.join('" ou "')}"`);
      // A marca de proxy é a da faixa, ou uma que a pessoa pôs só nela.
      const isProxy = [...read.strips.map((strip) => strip.endsWith('proxies')), ...['true', 'false'].filter((to) => acts(no, `Proxy(${to})`)).map((to) => to === 'true')];
      if (!isProxy.includes(entered.proxy)) throw new Error(`a ${no} entrou com a marca de proxy em ${entered.proxy}, sem ninguém dizer`);
      const isMixed = read.strips.every((strip) => strip.includes('comum ou foil'));
      const isAsked = entered.finish !== 'Nonfoil' || isMixed || (read.maybeFoil && !read.isEarly);
      if (isAsked && !acts(no, 'PickFinish')) throw new Error(`o acabamento da ${no} entrou sem ninguém dizer`);
      if (!card.copies && !acts(no, 'Undo')) throw new Error(`a ${no} saiu sem ninguém desfazer`);
    }
    if (seen.finish) {
      same('pedidos a caminho com "Terminar" à vista', seen.sent, []);
      if (!isStale && !isUnsure && !hasBlocks) checkRepeats(seen, kept);
      if (!isStale) same('perguntas com "Terminar" à vista', kept.filter(({ card }) => isAsk(card.state) || card.state === 'Unread').map(({ no }) => no), []);
    }
    const current = kept.at(-1);
    if (current && !isStale && /^✓ Entrou|^Desfeita/.test(seen.told)) {
      if (seen.sent.includes(current.no)) throw new Error(`a tela diz "${seen.told}" com um pedido a caminho`);
      same(`"${seen.told}"`, current.card.copies > 0, seen.told.startsWith('✓'));
    }
    if (!seen.foot.length || seen.sent.length || seen.opening || seen.ending || isStale) return;
    const [copies, left] = seen.foot;
    if (isUnsure && !seen.fails && !left.includes('pendente')) isUnsure = false;
    if (isUnsure) return;
    const inside = kept.reduce((sum, { card }) => sum + card.copies, 0);
    if (hasGone) same('as cópias, sem as que sumiram', Number(copies.replace('Leva · ', '')) <= inside, true);
    else same('as cópias', copies, `Leva · ${inside}`);
    if (left.includes('pendente')) return;
    const asks = kept.filter(({ card }) => isAsk(card.state)).length;
    const shown = Number(/^(\d+) pergunta/.exec(left)?.[1] ?? 0);
    if (!hasBlocks && !shown) checkRepeats(seen, kept);
    // Com uma linha mexida por responder, o banco ainda tem o de antes.
    if (!hasBlocks || (!shown && !asks)) {
      let total = 0;
      for (const { no, card } of kept) {
        const isOpen = isAsk(card.state) || card.state === 'Unread';
        let copies = isOpen ? 0 : expected(seen, no);
        if (copies === null) {
          copies = card.copies;
          settleCard(seen, { no, card });
        }
        const pick = card.state.In && chosen(seen, no);
        if (pick) same(`a edição, o acabamento e o idioma da ${no}, pela escolha`, [key(card.state.In.print), card.state.In.finish, card.state.In.lang].slice(0, pick.length), pick);
        const proxy = card.state.In && marked(seen, no);
        if (proxy !== undefined) same(`a marca de proxy da ${no}, pelo toque`, card.state.In.proxy, proxy);
        same(`as cópias da ${no}, pelas respostas`, card.copies, copies);
        total += copies;
      }
      if (!hasGone) same('o total, pelas respostas', copies, `Leva · ${total}`);
    }
    // Nenhuma se perde: cada leitura tem a sua linha.
    if (!seen.fails) {
      const isKept = new Map(kept.map((one) => [one.no, one.card]));
      for (const no of cards.keys()) if (!isKept.has(no)) throw new Error(`a carta ${no} sumiu`);
      // De cada carta que passou, ao menos uma cópia, se a pessoa não a tirou.
      let run = [];
      for (const [no, read] of [...cards].filter(([, one]) => one.isNamed).concat([[Infinity, {}]])) {
        if (run.length && run[0][1].name !== read.name) {
          const states = run.map(([one]) => isKept.get(one)).filter(Boolean);
          const isOpen = states.some(({ state }) => isAsk(state) || state.Same || state === 'Unread') || run.some(([one, { isLate }]) => isLate || acts(one, ...LEFT_OUT));
          const nos = run.map(([one]) => one);
          if (!isOpen && !states.some(({ copies }) => copies)) throw new Error(`${run[0][1].name} passou (${nos}), e não há nenhuma cópia`);
          run = [];
        }
        run.push([no, read]);
      }
    }
    // As seguidas se perguntam juntas, e a que já entrou também pode ter pergunta.
    const isTold = asks ? shown > 0 && shown <= kept.length : !shown || hasBlocks || unasked(seen, kept).length > 0;
    if (!isTold) throw new Error(`a tela tem ${shown} perguntas, e o banco ${asks}`);
  };

  /** Uma carta passa. A decisão pode vir depois da saída, ou de outras. */
  const pass = async ({ repeat = 0.6, clear = false, star = false, early = false, doubt = false, blank = false, glimpse = false, held = false, lang: spoken, set: fixed } = {}) => {
    last += 1;
    const no = base + last;
    const old = cards.get(no - 1);
    const card = fixed ? whole(fixed) : old && chance(repeat) ? PRINTS.find((one) => key(one) === old.key) : whole(one(CARDS));
    const { name } = card;
    const isAgain = old?.key === key(card);
    const language = spoken !== undefined ? spoken : isAgain && chance(0.6) ? old.lang : one([null, 'en', 'en', 'pt']);
    const read = { name, key: key(card), keys: [], lang: language, maybeFoil: star || (!clear && !doubt && chance(0.1)), isEarly: false, isLate: false, isNamed: true, isVague: false, strips: [] };
    cards.set(no, read);
    const lang = read.lang && { lang: read.lang, is_known: true };
    const other = PRINTS.find((one) => one.name === name && key(one) !== key(card));
    const more = { lang, maybe_foil: read.maybeFoil, maybe_token: !clear && !star && !doubt && !blank && chance(0.05) };
    const isSet = clear || star || doubt || blank;
    const kind = blank ? 0 : doubt ? 0.2 : isSet ? 1 : roll();
    let said = decision({ Enter: card }, more);
    const hasMore = !isSet && chance(0.3);
    if (kind < 0.12) {
      // O idioma e a estrela podem se ler sem o nome.
      said = decision('NoAnswer', { lang, maybe_foil: read.maybeFoil });
      read.isNamed = false;
    } else if (kind < 0.3 && other) {
      said = decision({ AskPrint: { prints: [card, other], has_more: hasMore } }, more);
    }
    // Até a decisão chegar, só o nome se sabe.
    const keys = said.outcome.Enter ? [key(card)] : (said.outcome.AskPrint?.prints ?? []).map(key);
    const isVague = !!said.outcome.AskPrint?.has_more;
    const events = [];
    // Desde quando a câmera não fica vazia.
    if (chance(0.5)) {
      const desde = Math.max(1, last - Math.floor(roll() * 4));
      read.from = base + desde;
      events.push({ leu: last, desde });
    }
    if (held) {
      // Ainda nem o nome é certo, e a próxima já passa.
      Object.assign(read, { isNamed: false, from: undefined, isLate: true, late: { keys, isVague } });
      late.push({ leu: last, decisao: said });
      log.push(`lê ${no}: ${name}, por decidir`);
      read.strips = [await t.run(`texto('.scan-strip')`)].filter(Boolean);
      await t.read({ leu: last, decisao: { ...said, is_final: false } });
      return;
    }
    if (glimpse) {
      // Só uma resposta que ainda podia mudar, e a carta sai.
      read.isNamed = false;
      read.from = undefined;
      log.push(`lê ${no}: ${name}, de passagem`);
      const shown = await t.run(`texto('.scan-strip')`);
      await t.read({ leu: last, decisao: { ...said, is_final: false } }, { saiu: last });
      read.strips = [shown].filter(Boolean);
      return;
    }
    if (early || (!blank && chance(0.7))) events.push({ leu: last, nome: name });
    const answer = { leu: last, decisao: said };
    if (early || (!isSet && chance(0.3))) {
      if (!events.some(({ nome }) => nome)) events.push({ leu: last, nome: name });
      read.isEarly = true;
      events.push({ saiu: last });
      if (early || chance(0.8)) {
        read.isLate = true;
        late.push(answer);
        read.late = { keys, isVague };
      }
    } else {
      Object.assign(read, { keys, isVague });
      events.push(answer);
      if (chance(0.5)) events.push({ saiu: last });
    }
    if (events.some(({ nome }) => nome)) read.isNamed = true;
    log.push(`lê ${no}: ${name} ${key(card)} ${JSON.stringify(said.outcome).slice(0, 10)} ${read.lang} ${read.maybeFoil ? 'foil? ' : ''}${events.map((event) => Object.keys(event).at(-1)).join('+')}`);
    const strip = () => t.run(`texto('.scan-strip')`);
    const shown = await strip();
    await t.read(...events);
    read.strips = [...new Set([shown, await strip()])].filter(Boolean);
  };

  const tap = async (seen, box = seen.asking && chance(0.6) ? '.scan-question' : '.scan-page') => {
    const all = `[...document.querySelectorAll('${box} button:not(.away)')].filter((one) => one.getAttribute('aria-disabled') !== 'true')`;
    if (chance(0.75)) await sleep(SETTLED);
    const what = `${all}[Math.floor(${roll()} * ${all}.length)]`;
    await touch(what);
  };

  const touch = async (what) => {
    const label = await t.run(`${what}?.textContent.trim() ?? ''`);
    if (!label) return;
    log.push(`toca "${label}"`);
    try {
      await t.quick(what);
      if (chance(0.2)) await t.quick(what);
    } catch (error) {
      // O botão sumiu antes do dedo.
      if (!error.message.startsWith('não achei')) throw error;
    }
  };

  const setLine = async (line) => {
    log.push(`linha ${line || 'em paz'}`);
    if (line) hasBlocks = true;
    if (line === 'sumiu') hasGone = true;
    await t.set('banco-linha', line);
  };

  const slow = async (wait) => {
    log.push(`banco em ${wait} ms`);
    await t.set('banco-espera', wait);
  };

  const fail = async (call, error = one(['NoSpace', 'Interrupted']), entered = error === 'Interrupted' && chance(0.5) ? call : '') => {
    log.push(`falha ${call}: ${error}${entered && ', mas entra'}`);
    if (error === 'Interrupted') isUnsure = true;
    await t.set('banco-erro', error);
    await t.set('banco-entrou', entered);
    await t.set('banco-falha', call);
  };

  const begin = async () => {
    await sleep(SETTLED);
    await touch(`botao('Iniciar')`);
  };

  /** Toca neste botão, se está à vista, e confere logo depois. */
  const press = async (label) => {
    await sleep(SETTLED);
    await touch(`botao(${JSON.stringify(label)})`);
    await sleep(50);
    const seen = await look();
    check(seen);
    return seen;
  };

  /** Responde ao que se pergunta, para chegar à carta da câmera ou ao fim da leva. */
  const settle = async () => {
    let seen = await look();
    for (let turn = 0; seen.asking && turn < 10; turn += 1) {
      const labels = ['Deixar de fora', 'É a mesma', 'É a mesma: tirar as 2', 'É outra: somar 1', 'É outra cópia', 'Nenhuma', '2', 'Comum', 'Foil', 'Voltar', 'Deixar como está', ...PERMITS];
      const shown = JSON.parse(await t.run(`JSON.stringify(${JSON.stringify(labels)}.filter((label) => botao(label, '.scan-question button')))`));
      if (!shown.length) return seen;
      seen = await press(one(shown));
    }
    return seen;
  };

  /** Uma carta certa na câmera, sem pergunta. */
  const clear = async () => {
    let seen = await settle();
    if (seen.list) {
      await t.run('history.back()');
      await t.until('a câmera', `document.querySelector('.scan-camera')`);
      seen = await look();
    }
    if (seen.ending || seen.path !== '/camera') return seen;
    if (!seen.running) await press('Iniciar');
    if (!(await look()).running) return seen;
    await pass({ repeat: 0, clear: true });
    await sleep(100);
    return look();
  };

  /** Das edições ou da busca, acha a carta e escolhe a primeira edição. */
  const search = async () => {
    await sleep(SETTLED);
    if (await t.run(`!!botao('É outra carta', '.scan-question button')`)) await press('É outra carta');
    if (!(await t.run(`!!document.querySelector('.scan-hunt input')`))) return;
    await t.type(FOUND[0]);
    await t.pickFound(FOUND[0]);
    await t.until('a edição', `document.querySelector('.scan-option')`);
    await sleep(SETTLED);
    await touch(`document.querySelector('.scan-option')`);
    await sleep(100);
  };

  /** O que as pessoas fazem em seguida, e o acaso quase nunca. */
  const HABITS = [
    /** A mesma carta outra vez, e a primeira corrigida para outra antes da resposta. */
    async () => {
      await calm();
      if (!(await clear()).running) return;
      await pass({ repeat: 1, clear: true });
      await sleep(100);
      if (!(await look()).running) return;
      await sleep(SETTLED);
      await touch(`document.querySelector('.scan-count')`);
      await sleep(SETTLED);
      await touch(`[...document.querySelectorAll('.scan-line button')].find((one) => one.textContent === 'Corrigir')`);
      await search();
      check(await look());
      await calm();
      check(await look());
    },
    /** A mesma duas vezes, com a primeira noutra edição, e uma terceira. */
    async () => {
      await calm();
      if (!(await clear()).running) return;
      await pass({ repeat: 0, doubt: true });
      await pass({ repeat: 1, clear: true });
      await sleep(SETTLED);
      await touch(`document.querySelectorAll('.scan-option')[1]`);
      await sleep(100);
      if ((await look()).running) await pass({ repeat: 1, clear: true, lang: one(['en', 'pt']) });
      await calm();
      check(await look());
    },
    /** A que não se leu é a de antes, e se acha pela busca. */
    async () => {
      await calm();
      if (!(await clear()).running) return;
      for (let turn = 0; turn < 2 && (await look()).running; turn += 1) {
        await pass({ repeat: 1, blank: true });
        await press('Buscar nome');
        await search();
        await sleep(SETTLED);
        const finish = one(['Comum', 'Foil']);
        if (await t.run(`!!botao('${finish}', '.scan-question button')`)) await press(finish);
        await calm();
        check(await look());
      }
      await settle();
    },
    /** Duas edições da mesma, e a segunda se corrige para a da primeira. */
    async () => {
      await calm();
      if (!(await clear()).running) return;
      for (const set of [CARDS[0], CARDS[1]]) {
        await pass({ clear: true, set });
        await calm();
        await settle();
      }
      if ((await look()).asking) return;
      await press('Corrigir');
      await sleep(SETTLED);
      if (await t.run(`!!botao('Voltar', '.scan-question button')`)) await touch(`document.querySelector('.scan-option')`);
      await calm();
      check(await look());
      if (chance(0.5)) await reload();
      await settle();
      check(await look());
    },
    /** A volta de uma volta, com outras no meio. */
    async () => {
      await reload();
      if (!(await clear()).running) return;
      const start = last;
      const first = cards.get(base + last);
      for (let turn = 0; turn < 2 && (await look()).running; turn += 1) {
        const set = one(CARDS.filter(([name]) => name !== first.name));
        await pass({ clear: true, set });
        await settle();
        // A do meio também pode se ler duas vezes.
        if (chance(0.5) && (await look()).running) {
          await pass({ clear: true, set });
          await sleep(100);
          await press('É a mesma');
        }
        if (!(await look()).running) return;
        last += 1;
        const no = base + last;
        const desde = start;
        cards.set(no, { ...first, keys: [first.key], from: base + desde, strips: [await t.run(`texto('.scan-strip')`)].filter(Boolean) });
        log.push(`lê ${no}: a volta da ${base + desde}`);
        const lang = first.lang && { lang: first.lang, is_known: true };
        await t.read({ leu: last, desde }, { leu: last, decisao: decision({ Enter: PRINTS.find((one) => key(one) === first.key) }, { lang }) });
        await sleep(100);
        await calm();
        check(await look());
        await press('É a mesma');
        check(await look());
      }
    },
    /** A mesma carta, muitas vezes. */
    async () => {
      if (!(await look()).running) await press('Iniciar');
      for (let turn = 0; turn < 5 && (await look()).running; turn += 1) {
        await pass({ repeat: 0.85 });
        await sleep(roll() * 150);
        if (late.length && chance(0.7)) await answerLate();
        check(await look());
      }
    },
    settle,
    /** Marca como proxy e se arrepende, com o banco devagar. */
    async () => {
      await slow(one(['0', '300', '1500']));
      for (const label of ['Proxy', one(['Proxy', '+1 cópia', 'Desfazer']), 'Proxy']) await press(label);
    },
    /** Desfaz e se arrepende, com o banco devagar. */
    async () => {
      await slow('0');
      await clear();
      await slow(one(['300', '1500']));
      for (const label of ['Desfazer', 'Pôr de volta', one(['Desfazer', '+1 cópia'])]) await press(label);
    },
    /** A primeira se decide depois da segunda, que veio noutro idioma. */
    async () => {
      if (!(await clear()).running) return;
      await pass({ repeat: 0, early: true, lang: null });
      await pass({ repeat: 1, clear: true, lang: 'pt' });
      await answerLate(late.length - 1);
      await sleep(100);
      for (let turn = 0; turn < 3 && (await press('É a mesma')).asking; turn += 1);
    },
    /** A que se deu como a mesma, e a edição da primeira chega depois, ou se corrige. */
    async () => {
      await calm();
      if (!(await clear()).running) return;
      const [first, other] = chance(0.5) ? [CARDS[0], CARDS[1]] : [CARDS[1], CARDS[0]];
      const isEarly = chance(0.5);
      await pass(isEarly ? { early: true, clear: true, set: first } : { clear: true, set: first });
      await pass({ clear: true, set: isEarly && chance(0.7) ? other : first });
      await sleep(100);
      // A pergunta da edição da primeira vem antes.
      if (isEarly) await press('Depois');
      await press('É a mesma');
      if (isEarly && late.length) await answerLate(late.length - 1);
      if (!isEarly) {
        await sleep(SETTLED);
        await touch(`document.querySelector('.scan-count')`);
        await sleep(SETTLED);
        // A da outra não tem "Corrigir": o primeiro que há é o desta.
        await touch(`[...document.querySelectorAll('.scan-line button')].find((one) => one.textContent === 'Corrigir')`);
        await sleep(SETTLED);
        if (await t.run(`!!botao('Voltar', '.scan-question button')`)) await touch(`document.querySelectorAll('.scan-option')[${chance(0.5) ? 0 : 1}]`);
        await sleep(100);
      }
      await calm();
      check(await look());
      await settle();
      await calm();
      check(await look());
    },
    /** A outra não chega ao banco, e o número dela passa para a carta seguinte. */
    async () => {
      await reload();
      if (!(await clear()).running) return;
      await pass({ held: true, clear: true, set: CARDS[0], lang: null });
      await calm();
      await fail('keep', 'Interrupted', '');
      await pass({ clear: true, set: CARDS[0], lang: null });
      await sleep(100);
      await answerLate(late.length - 1);
      await sleep(100);
      await press('É outra: somar 1');
      await reload();
      await press('Iniciar');
      if (!(await look()).running) return;
      await pass({ clear: true, set: CARDS[0], lang: null });
      await calm();
      check(await look());
    },
    /** As edições abertas enquanto a decisão chega, e a carta passa de novo. */
    async () => {
      const seen = await clear();
      if (!seen.running) return;
      await pass({ repeat: 1, early: true });
      await press('Ver as edições');
      await answerLate(late.length - 1);
      if (chance(0.7)) await pass({ repeat: 1, clear: true });
      await sleep(SETTLED);
      if (await t.run(`!!botao('Voltar', '.scan-question button')`)) await touch(`document.querySelector('.scan-option')`);
      await sleep(100);
      check(await look());
    },
    /** Tira uma cópia de uma linha mexida, com o banco falhando. */
    async () => {
      await slow('0');
      await setLine('');
      await clear();
      await setLine(one(['mexida', 'sumiu']));
      const seen = await press('Desfazer');
      if (seen.permit && chance(0.8)) await fail('keep');
      await settle();
      await press('Tentar');
      await settle();
      await setLine('');
    },
    /** Termina a leva, e nem espera. */
    async () => {
      await slow('0');
      await setLine('');
      const seen = await clear();
      if (!seen.foot.length) return;
      await touch(`document.querySelector('.scan-count')`);
      for (let turn = 0; turn < 4 && !(await look()).finish; turn += 1) {
        // O que falta gravar ou ler se resolve ali.
        const what = `[...document.querySelectorAll('.scan-list section button')].find((one) => ['Tentar', 'Deixar de fora'].includes(one.textContent.trim()))`;
        await sleep(SETTLED);
        if (await t.run(`!!${what}`)) await touch(what);
      }
      if (!(await look()).finish) return;
      await slow(one(['300', '1500']));
      const kind = roll();
      if (kind < 0.2) await fail('close_batch');
      // Termina, ou não, e a resposta não chega.
      else if (kind < 0.7) await fail('close_batch', 'Interrupted', one(['close_batch', '']));
      await press('Terminar a leva');
      if (kind >= 0.2 && kind < 0.7) {
        await calm({ keepsFailure: true });
        const stuck = async () => same('a tela parada', (await look()).stuck, 'Não sei se a leva terminou');
        await stuck();
        if (chance(0.3)) {
          await reload();
          return;
        }
        if (chance(0.5)) {
          await t.go('/menus');
          await comeBack();
          await stuck();
        }
        await press('Tentar de novo');
        await calm();
        await t.until('a leva nova', `document.querySelector('.scan-count')`);
        await clear();
        check(await look());
        return;
      }
      if (chance(0.7)) await t.run(`if (document.querySelector('.scan-list')) history.back()`);
      await sleep(100);
      check(await look());
    },
    /** Outra janela termina a leva. */
    async () => {
      await calm();
      const seen = await clear();
      if (!seen.running) return;
      await calm();
      log.push('outra janela termina a leva');
      isEnded = true;
      await t.run(`sessionStorage.removeItem('leva-gravada')`);
      await pass({ repeat: 0, clear: true });
      const { name } = cards.get(base + last);
      await sleep(150);
      const { stuck } = await look();
      // Com pergunta, nada se grava ainda.
      if (stuck) {
        same('a leva acabou', stuck, 'Esta leva já terminou');
        const told = await t.run(`texto('.scan-cannot p')`);
        if (!told.includes(name)) throw new Error(`${name} se perdeu calada: "${told}"`);
        await press('Recarregar');
      } else await reload({ isSudden: true });
      await calm();
    },
    /** Muda para onde as próximas vão, e corrige uma de antes. */
    async () => {
      await clear();
      const seen = await settle();
      // Com uma pergunta na tela, a faixa não aparece.
      if (!seen.strip || seen.asking || seen.list || seen.stuck) return;
      await slow('0');
      await sleep(SETTLED);
      await touch(`document.querySelector('.scan-strip')`);
      await sleep(100);
      if (!(await t.run(`document.querySelectorAll('.scan-terms select').length === 4`))) return;
      const pick = (at, option) => t.run(`(() => { const one = document.querySelectorAll('.scan-terms select')[${at}];
        one.selectedIndex = ${option}; one.dispatchEvent(new Event('change', { bubbles: true })); })()`);
      await pick(0, Math.floor(roll() * 3));
      await pick(1, Math.floor(roll() * 2));
      await pick(2, chance(0.3) ? 2 : 0);
      if (chance(0.5)) await t.run(`document.querySelector('.scan-terms input[type=checkbox]').click()`);
      log.push('muda os padrões');
      if (chance(0.3)) await fail('set_defaults');
      await press('Gravar');
      await sleep(100);
      if (await t.run(`!!document.querySelector('.scan-terms')`)) await t.run('history.back()');
      await sleep(100);
      if (chance(0.3)) await reload();
      await settle();
      await press('Corrigir');
      await sleep(SETTLED);
      if (await t.run(`!!botao('Voltar', '.scan-question button')`)) await touch(`document.querySelector('.scan-option')`);
      await sleep(100);
      check(await look());
    },
    /** Uma não se grava, a lista se abre, e a página recarrega. */
    async () => {
      await calm();
      if (!(await clear()).running) return;
      await fail('keep', 'NoSpace', '');
      await pass({ repeat: 0, clear: true });
      await sleep(100);
      if ((await look()).running) await pass({ repeat: 0, clear: true });
      await sleep(SETTLED);
      await touch(`document.querySelector('.scan-count')`);
      await reload();
    },
    /** A estrela lida, e a edição trocada. */
    async () => {
      const seen = await clear();
      if (!seen.running) return;
      await pass({ repeat: 0, star: true });
      await sleep(100);
      await press('Outra edição');
      await sleep(SETTLED);
      if (await t.run(`!!botao('Voltar', '.scan-question button')`)) await touch(`document.querySelector('.scan-option')`);
      await sleep(50);
      check(await look());
    },
  ];

  const answerLate = async (at = Math.floor(roll() * late.length)) => {
    const [answer] = late.splice(at, 1);
    const read = cards.get(base + answer.leu);
    Object.assign(read, { isLate: false, ...read.late });
    log.push(`a decisão atrasada da ${base + answer.leu}`);
    await t.read(answer);
  };

  const calm = async ({ keepsFailure = false } = {}) => {
    await t.set('banco-espera', '0');
    if (!keepsFailure) await t.set('banco-falha', '');
    await t.until('o banco em dia', `sessionStorage.getItem('banco-a-caminho') === '[]' && !sessionStorage.getItem('banco-terminando') && !sessionStorage.getItem('banco-abrindo')`);
    await sleep(60);
  };

  /** Responde a tudo o que falta: a leva tem de poder terminar. */
  const resolve = async () => {
    for (let turn = 0; turn < 60; turn += 1) {
      const seen = await look();
      check(seen);
      if (seen.finish || !seen.batch?.cards.length) return;
      if (seen.asking) await settle();
      else if (!seen.list) {
        await sleep(SETTLED);
        await touch(`document.querySelector('.scan-count')`);
      } else {
        const what = `[...document.querySelectorAll('.scan-list section button')].find((one) => ['Tentar', 'Deixar de fora', 'Responder'].includes(one.textContent.trim()))`;
        await sleep(SETTLED);
        await touch(what);
      }
      await calm();
    }
    throw new Error('no fim, a leva não pode terminar');
  };

  const comeBack = async () => {
    await t.go('/camera');
    await t.until('a tela', `document.querySelector('.scan-count, .scan-cannot')`);
    // Quem esperava a decisão ficou sem ela, e a conta recomeça.
    for (const { leu } of late) Object.assign(cards.get(base + leu), { isEarly: true, isLate: false });
    late = [];
    [base, last] = [base + last, 0];
  };

  /** Com `isSudden`, no meio do que houver: um pedido a caminho, ou uma falha por vir. */
  const reload = async ({ isSudden = false } = {}) => {
    if (!isSudden) await calm();
    const old = await look();
    check(old);
    // Some com a página só o que não se gravou: o pedido recusado ou a caminho.
    const open = new Set([...old.refused, ...old.sent, ...outside]);
    log.push(isSudden ? 'recarrega no meio' : 'recarrega');
    await t.run('globalThis.isOld = true');
    await t.send('Page.reload');
    const isNew = '!globalThis.isOld';
    const isGone = await t.run(`sessionStorage.getItem('banco-linha') === 'sumiu'`);
    await t.until('a tela', `${isNew} && document.querySelector('.scan-count')?.textContent.startsWith('Leva')`);
    await t.until('a leva', `${isNew} && botao('Iniciar')`);
    const { id } = await t.batch();
    // A que terminou sem resposta, ou por outra janela, fica para trás.
    if (id !== batchId) batchId = null;
    const seen = await look();
    late = [];
    const saved = (seen.batch?.cards ?? []).map(({ no }) => no);
    [base, last] = [Math.max(0, ...saved), 0];
    // A que nunca chegou ao banco se perdeu com a página, e só a que ela não disse que gravou.
    for (const no of [...cards.keys()].filter((one) => !saved.includes(one))) {
      if (inBank.has(no)) throw new Error(`a carta ${no} estava no banco, e sumiu ao recarregar`);
      if (!open.has(no)) throw new Error(`a carta ${no} sumiu ao recarregar, e nenhum pedido dela falhou`);
      log.push(`perdeu-se a ${no}, ${cards.get(no).name}, que não se gravou`);
      cards.delete(no);
      known.delete(no);
      sames.delete(no);
      lost.set(no, seen.acts.length);
    }
    settleCopies(seen, seen.batch?.cards ?? [], open);
    outside = new Set();
    if (isGone) same('sem as linhas, já ao abrir', seen.foot[0], 'Leva · 0');
    [isStale, isUnsure, hasBlocks, hasGone] = [false, false, false, isGone];
    await t.set('banco-linha', '');
    check(seen);
  };

  try {
    await t.until('"Iniciar"', `botao('Iniciar')`);
    // O "Voltar" do alto tem para onde ir.
    await t.go('/menus');
    await t.gone('.scan-page');
    await t.go('/camera');
    await t.until('"Iniciar"', `botao('Iniciar')`);
    for (let step = 0; step < STEPS; step += 1) {
      const seen = await look();
      if (seen.path !== '/camera') {
        log.push('volta à tela');
        await comeBack();
        continue;
      }
      check(seen);
      if (chance(0.3)) {
        // Todos passam, cada vez noutra ordem.
        if (!habits.length) habits = [...HABITS];
        await habits.splice(Math.floor(roll() * habits.length), 1)[0]();
        continue;
      }
      const kind = roll();
      if (kind < 0.35 && seen.running) {
        // Cartas iguais costumam vir juntas.
        do await pass({ glimpse: chance(0.05) }); while (chance(0.5));
      }
      else if (kind < 0.35 && seen.ready) {
        await begin();
      } else if (kind < 0.5 && late.length) {
        await answerLate();
      } else if (kind < 0.8) await tap(seen);
      else if (kind < 0.87) {
        await slow(one(['0', '200', '700']));
      } else if (kind < 0.9) {
        await fail(one(['keep', 'keep', 'close_batch']));
      } else if (kind < 0.93) {
        await setLine(one(['mexida', 'sumiu', '', '']));
      } else if (kind < 0.95 && seen.batch?.cards.length && !seen.sent.length) {
        const { no, card } = one(seen.batch.cards);
        if (card.copies) {
          log.push(`a ${no} muda por fora`);
          isStale = true;
          outside.add(no);
          await t.change(no, 1 + Math.floor(roll() * 3));
        }
      } else if (kind < 0.97) {
        log.push('sai da tela');
        await t.go('/menus');
      } else await reload({ isSudden: chance(0.5) });
      if (chance(0.5)) await sleep(roll() * 300);
    }
    if ((await look()).path !== '/camera') await comeBack();
    await reload();
    // Com tudo respondido, nenhuma dúvida ficou calada.
    for (let turn = 0; turn < 8 && (await settle()).asking; turn += 1);
    await calm();
    check(await look());
    await resolve();
    const count = (what) => log.filter((one) => one.startsWith(what)).length;
    if (process.env.LOG) console.log(log.join('\n'));
    return `${count('lê')} cartas, ${count('toca')} toques, ${count('(leva nova)')} levas terminadas, ${count('muda os padrões')} trocas de padrões, ${count('recarrega')} vezes recarregada`;
  } catch (error) {
    throw new Error(`${error.message}\n  ${(process.env.LOG ? log : log.slice(-25)).join('\n  ')}`);
  }
}

let failed = 0;
await withChrome(dist, async (browser, origin) => {
  const errors = [];
  browser.listen((message) => {
    const error = errorIn(message);
    // As imagens das cartas são de fora, e aqui nenhuma vem.
    if (error && !error.includes('cards.scryfall.io')) errors.push(error);
  });
  for (const seed of seeds.length ? seeds.map(Number) : [1, 2, 3, 4]) {
    errors.length = 0;
    try {
      const told = await race(browser, origin, seed);
      if (errors.length) throw new Error(`erros no console: ${errors.join(' | ')}`);
      console.log(`ok     semente ${seed}: ${told}`);
    } catch (error) {
      failed += 1;
      console.log(`FALHOU semente ${seed}\n  ${error.message}`);
    }
  }
});
if (failed) process.exitCode = 1;
