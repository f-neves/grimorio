// Passar de uma carta para outra com o dedo, no Android: a carta ampliada, o arrastar para os
// lados e o gesto de voltar do sistema, que sai da borda da tela.
//
//   node tools/ci/app-swipe.mjs <novo.apk> <pasta de saída>
//
// O dedo é o do Android (`input swipe`). Só os dois arrastos colados vêm da depuração do WebView:
// entre dois do Android passa tempo demais.
import { sleep } from './chrome.mjs';
import * as device from './app-device.mjs';

const { ask, back, click, consoleErrors, dialogs, path, prove, run, send, shell, shot, start, stop, until } = device;
const [apk, out] = process.argv.slice(2);

const OPT = 'bbc99a51-1501-4525-a3cc-f48249b64bed';
const DELVER = '6904ea20-e504-47da-95a0-08739fdde260';
// Id que não vira endereço de imagem: a carta diz que não a tem, e se passa por ela.
const card = (name, id, has_back = false) => ({
  name, zone: 'Main', quantity: 1, finish: 'Nonfoil', proxy: false,
  printing: { Asked: { id, oracle_id: `o${name}`, set_code: 'tst', collector_number: '1', lang: 'en', name, printed_name: null, type_line: 'Instant', oracle_text: '', mana_cost: '', mana_value: 1, colors: [], color_identity: [], layout: has_back ? 'transform' : 'normal', has_back } },
});
const CARDS = [card('Carta A', OPT), card('Carta B', 'çb'), card('Carta C', DELVER, true), card('Carta D', 'çd'), card('Carta E', 'çe')];
const LAST = CARDS.length;
let deck = '';
/** Os nomes, na ordem das linhas. */
let names = [];
/** Do ponto da página, em px do CSS, para o da tela do aparelho. */
let toScreen;
let screen;

const spot = () => run(`Number(/(\\d+) de \\d+$/.exec(document.querySelector('.card-steps [role=status]')?.textContent.trim())?.[1] ?? 0)`);
/** Abre a carta de um lugar e passa a anotar os toques e os lugares por onde a tela passa. */
async function open(place) {
  await click(`a linha ${place}`, `document.querySelectorAll('.card-row .card-open')[${place - 1}]`);
  await until('a carta ampliada não abriu', async () => (await spot()) === place, 10_000);
  await run(`(() => {
    window.places = [];
    const status = document.querySelector('.card-steps [role=status]');
    let last = ${place};
    new MutationObserver(() => {
      const now = Number(/(\\d+) de \\d+$/.exec(status.textContent.trim())?.[1] ?? 0);
      if (now !== last) places.push(last = now);
    }).observe(status, { childList: true, subtree: true, characterData: true });
    if (!window.touches) {
      window.touches = [];
      for (const type of ['pointerdown', 'pointerup', 'pointercancel']) addEventListener(type, (e) => touches.push({ type, x: e.clientX, y: e.clientY, time: e.timeStamp }), true);
    }
  })()`);
  // A janela chega deslizando, e a medida da carta tem de ser a dela parada.
  await sleep(600);
}
const stage = () => run(`(({ left, top, width, height }) => ({ left, top, width, height }))(document.querySelector('.card-stage').getBoundingClientRect())`);
const touches = () => run('touches.splice(0)');
const swipe = (from, to, ms) => `input swipe ${[...from, ...to].map(Math.round).join(' ')} ${ms}`;
/** O arrasto do dedo, em partes da carta a partir de um ponto dela. O padrão é o meio. */
async function drag(dx, dy, ms, at = [0.5, 0.5]) {
  const { left, top, width, height } = await stage();
  const from = [left + width * at[0], top + height * at[1]];
  return swipe(toScreen(...from), toScreen(from[0] + dx * width, from[1] + dy * height), ms);
}
/** Faz o gesto e confere por onde a tela passou, e que ela continua na carta certa. */
async function passes(what, gesture, ...expected) {
  const from = await spot();
  await run('places.splice(0)');
  await gesture();
  const end = expected.at(-1) ?? from;
  if (expected.length) await until(`${what}: não chegou à carta ${end}`, async () => (await spot()) === end, 5_000).catch(async (error) => {
    throw new Error(`${error.message}; está na ${await spot()}, e passou por ${JSON.stringify(await run('places'))}`);
  });
  // Tempo para uma troca a mais aparecer.
  await sleep(700);
  if ((await dialogs()) !== 1 || (await path()) !== `/deck/${deck}`) throw new Error(`${what}: a carta ampliada fechou, em ${await path()}`);
  const seen = (await run('places')).join();
  if (seen !== expected.join() || (await spot()) !== end) throw new Error(`${what}: da ${from}, devia passar por "${expected}", e passou por "${seen}"`);
  const title = await run(`document.querySelector('dialog[open]').ariaLabel`);
  if (title !== names[end - 1]) throw new Error(`${what}: a carta ${end} é "${names[end - 1]}", e a janela diz "${title}"`);
  const stuck = await run(`document.querySelector('.card-stage').classList.contains('dragging')`);
  if (stuck) throw new Error(`${what}: a carta ficou presa no meio do arrasto`);
}
const finger = (...args) => async () => shell(await drag(...args));
/** Fechou, no mesmo deck, com o foco na linha da carta em que se parou. */
async function closedAt(what, place) {
  await until(`${what}: a carta ampliada não fechou`, async () => (await dialogs()) === 0, 5_000).catch(async (error) => {
    throw new Error(`${error.message}; está na carta ${await spot()}, e a página viu ${JSON.stringify(await touches())}`);
  });
  await sleep(700);
  if ((await path()) !== `/deck/${deck}`) throw new Error(`${what}: saiu do deck, para ${await path()}`);
  const passed = (await run('places')).join();
  if (passed) throw new Error(`${what}: trocou de carta antes de fechar, por "${passed}"`);
  const focused = await run(`[...document.querySelectorAll('.card-row')].indexOf(document.activeElement?.closest('.card-row')) + 1`);
  if (focused !== place) throw new Error(`${what}: o foco devia estar na linha ${place}, e está na ${focused}`);
}
/** A imagem vem da rede, e aqui só se prova o dedo. */
const forgetImages = () => {
  const strange = consoleErrors.splice(0).filter((error) => !error.includes('https://cards.scryfall.io/'));
  if (strange.length) throw new Error(`no console: ${strange.join(' | ')}`);
};

await prove(out, {
  'instala do zero, liga a navegação por gestos e abre a carta ampliada': async () => {
    const answer = device.install(apk);
    if (!/Success/.test(answer)) throw new Error(answer);
    shell('cmd overlay enable-exclusive --category com.android.internal.systemui.navbar.gestural');
    await until('a navegação por gestos não ligou (não é defeito do aplicativo)', () => shell('settings get secure navigation_mode') === '2', 20_000);
    // A barra de baixo se refaz.
    await sleep(3_000);
    await start();
    deck = (await ask({ create: { name: 'Dedo', format: null } })).id;
    await ask({ replace_cards: { deck, cards: CARDS } });
    await stop();
    await start();
    await click('o deck', `document.querySelector('a[href="/deck/${deck}"]')`);
    await until('o deck não abriu', async () => (await run(`document.querySelectorAll('.card-row').length`)) === LAST);
    names = await run(`[...document.querySelectorAll('.card-row .card-name')].map((e) => e.textContent)`);
    await open(1);
    // Um toque no meio da tela diz onde a página está nela.
    const [width, height] = shell('wm size').match(/(\d+)x(\d+)/).slice(1).map(Number);
    screen = { width, height };
    const middle = [width / 2, height / 2];
    await touches();
    shell(`input tap ${middle.join(' ')}`);
    const { x, y } = await until('a página não viu o toque', () => run(`touches.find(({ type }) => type === 'pointerdown')`), 5_000);
    const scale = await run('devicePixelRatio');
    toScreen = (px, py) => [middle[0] + (px - x) * scale, middle[1] + (py - y) * scale];
    await shot('ampliada');
    const { left, width: wide } = await stage();
    forgetImages();
    return `a carta tem ${Math.round(wide)} px de ${Math.round(width / scale)}, a ${Math.round(left)} da borda`;
  },
  'arrastar para a esquerda vai à próxima e para a direita volta, sem dar a volta nas pontas': async () => {
    await passes('na primeira, para a direita', finger(0.4, 0, 400));
    for (let place = 2; place <= LAST; place += 1) await passes('para a esquerda', finger(-0.4, 0, 400), place);
    await passes('na última, para a esquerda', finger(-0.4, 0, 400));
    for (let place = LAST - 1; place >= 1; place -= 1) await passes('para a direita', finger(0.4, 0, 400), place);
    forgetImages();
  },
  'tocar, arrastar na vertical, e pouco e devagar, não trocam': async () => {
    await passes('para a esquerda', finger(-0.4, 0, 400), 2);
    await passes('um toque', async () => {
      const { left, top, width, height } = await stage();
      shell(`input tap ${toScreen(left + width / 2, top + height / 2).map(Math.round).join(' ')}`);
    });
    await passes('para cima', finger(0, -0.35, 300));
    await passes('para baixo', finger(0, 0.35, 300));
    await passes('para cima, meio torto', finger(-0.2, -0.35, 300));
    await passes('pouco e devagar, para a esquerda', finger(-0.18, 0, 900));
    await passes('pouco e devagar, para a direita', finger(0.18, 0, 900));
    forgetImages();
  },
  'dois arrastos seguidos andam duas cartas, uma de cada vez': async () => {
    const gaps = async () => {
      const seen = await touches();
      const downs = seen.filter(({ type }) => type === 'pointerdown');
      const ups = seen.filter(({ type }) => type === 'pointerup');
      if (downs.length !== 2 || ups.length !== 2) throw new Error(`a página devia ver dois arrastos inteiros, e viu ${JSON.stringify(seen)}`);
      return Math.round(downs[1].time - ups[0].time);
    };
    await touches();
    await passes('dois do Android', async () => {
      const one = await drag(-0.4, 0, 80);
      shell(`${one}; ${one}`);
    }, 3, 4);
    const apart = await gaps();
    // O segundo dedo desce com a carta ainda deslizando, o que leva 200 ms.
    const glued = async (dx) => {
      const { left, top, width, height } = await stage();
      const [x, y] = [left + width / 2, top + height / 2];
      const touch = (type, points) => send('Input.dispatchTouchEvent', { type, touchPoints: points.map((px) => ({ x: px, y })) });
      for (let n = 0; n < 2; n += 1) {
        await touch('touchStart', [x]);
        for (const part of [0.25, 0.5, 0.75, 1]) await touch('touchMove', [x + dx * width * part]);
        await touch('touchEnd', []);
      }
    };
    await passes('dois colados, para a direita', () => glued(0.4), 3, 2);
    const close = await gaps();
    if (close >= 200) throw new Error(`o segundo arrasto só desceu ${close} ms depois do primeiro (não é defeito do aplicativo)`);
    await passes('dois colados, para a esquerda', () => glued(-0.4), 3, 4);
    await gaps();
    forgetImages();
    return `do fim de um ao começo do outro: ${apart} ms no Android, ${close} ms colados`;
  },
  'arrastar a partir da beira da carta troca, e não volta': async () => {
    // O lado em que o gesto de voltar e o de trocar começam no mesmo sentido.
    const { width } = await stage();
    const inside = 4 / width;
    await passes('da beira esquerda', finger(0.4, 0, 300, [inside, 0.5]), 3);
    await passes('da beira direita', finger(-0.4, 0, 300, [1 - inside, 0.5]), 4);
    forgetImages();
  },
  'o gesto de voltar, das duas bordas da tela, fecha a carta sem trocar, e o foco fica na linha dela': async () => {
    const notes = [];
    for (const [side, from] of [['esquerda', 1], ['direita', screen.width - 2]]) {
      const place = await spot();
      const { top, height } = await stage();
      const y = toScreen(0, top + height / 2)[1];
      await run('places.splice(0)');
      await touches();
      shell(swipe([from, y], [screen.width / 2, y], 200));
      await closedAt(`da borda ${side}`, place);
      notes.push(`${side}: a página viu ${(await touches()).map(({ type }) => type).join(', ') || 'nada'}`);
      await shot(`voltou-${side}`);
      await open(3);
    }
    forgetImages();
    return notes.join('; ');
  },
  'a tecla de voltar fecha a carta, e o seguinte sai do deck': async () => {
    // Um arrasto antes: o foco tem de ir para a carta em que se parou, e não para a que se abriu.
    const place = await spot();
    await passes('para a esquerda', finger(-0.4, 0, 400), place + 1);
    await run('places.splice(0)');
    back();
    await closedAt('a tecla', place + 1);
    back();
    await until('o segundo Voltar não foi para Decks', async () => (await path()) === '/', 10_000);
    forgetImages();
  },
});