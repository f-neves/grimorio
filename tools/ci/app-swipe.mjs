// Passar de uma carta para outra com o dedo, no Android: a carta ampliada, o arrastar para os
// lados e o gesto de voltar do sistema, que sai da borda da tela.
//
//   node tools/ci/app-swipe.mjs <novo.apk> <pasta de saída>
//
// O dedo é o do Android: `input swipe` nos arrastos demorados, e `input motionevent` nos rápidos,
// que o outro, com o emulador lento, pode mandar sem movimento nenhum. Só os dois arrastos colados
// vêm da depuração do WebView: entre dois do Android passa tempo demais.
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
      for (const type of ['pointerdown', 'pointermove', 'pointerup', 'pointercancel']) addEventListener(type, (e) => touches.push({ type, x: e.clientX, y: e.clientY, time: e.timeStamp }), true);
    }
  })()`);
  // A janela chega deslizando, e a medida da carta tem de ser a dela parada.
  await sleep(600);
}
const stage = () => run(`(({ left, top, width, height }) => ({ left, top, width, height }))(document.querySelector('.card-stage').getBoundingClientRect())`);
const touches = () => run('touches.splice(0)');
/** O que a página viu do dedo, em poucas palavras. */
function told(seen) {
  const parts = [];
  let start;
  let moves = [];
  for (const { type, x, time } of seen) {
    if (type === 'pointerdown') [start, moves] = [{ x, time }, []];
    if (type === 'pointermove') moves.push(Math.round(x - (start?.x ?? 0)));
    if (type === 'pointerdown') parts.push(`desceu aos ${Math.round(time - seen[0].time)} ms`);
    if (type !== 'pointerup' && type !== 'pointercancel') continue;
    parts.push(`${moves.length} movimentos${moves.length ? `, até ${moves.at(-1)} px` : ''}`);
    parts.push(`${type === 'pointerup' ? 'subiu' : 'o sistema tomou o dedo'} a ${Math.round(x - (start?.x ?? 0))} px, ${Math.round(time - (start?.time ?? time))} ms depois`);
    moves = [];
  }
  if (moves.length) parts.push(`${moves.length} movimentos, e o dedo não subiu`);
  return parts.join('; ') || 'nada';
}
const swipe = (from, to, ms) => `input swipe ${[...from, ...to].map(Math.round).join(' ')} ${ms}`;
/** O arrasto do dedo, em partes da carta a partir de um ponto dela. O padrão é o meio. */
async function drag(dx, dy, ms, at = [0.5, 0.5]) {
  const { left, top, width, height } = await stage();
  const from = [left + width * at[0], top + height * at[1]];
  return swipe(toScreen(...from), toScreen(from[0] + dx * width, from[1] + dy * height), ms);
}
/**
 * Um arrasto rápido para o lado, com os movimentos mandados um a um, nas partes de `moves`. O `input swipe` só os manda
 * enquanto o prazo não passa, e espera a resposta de cada evento: se a da descida demora, o dedo
 * sobe longe sem ter andado, o que nenhum dedo faz.
 */
async function quick(dx, moves) {
  const { left, top, width, height } = await stage();
  const at = (part) => toScreen(left + width * (0.5 + dx * part), top + height / 2).map(Math.round).join(' ');
  const steps = [['DOWN', 0], ...moves.map((part) => ['MOVE', part]), ['UP', 1]];
  return steps.map(([action, part]) => `input motionevent ${action} ${at(part)}`).join('; ');
}
/**
 * Faz o gesto e confere por onde a tela passou, e que ela continua na carta certa. O gesto
 * pode devolver ele mesmo a lista dos lugares.
 */
async function passes(what, gesture, ...places) {
  const from = await spot();
  const { left, top, width, height } = await stage();
  await touches();
  await run('places.splice(0)');
  const answer = await gesture();
  const expected = Array.isArray(answer) ? answer : places;
  // Sem isto, "não troca" passaria com o dedo fora da carta.
  const downs = (await run('touches')).filter(({ type }) => type === 'pointerdown');
  const isInside = ({ x, y }) => x >= left && x <= left + width && y >= top && y <= top + height;
  if (!downs.length || !downs.every(isInside)) throw new Error(`${what}: o dedo não desceu na carta, e sim em ${JSON.stringify(downs)} (não é defeito do aplicativo)`);
  const end = expected.at(-1) ?? from;
  if (expected.length) await until(`${what}: não chegou à carta ${end}`, async () => (await spot()) === end, 5_000).catch(async (error) => {
    throw new Error(`${error.message}; está na ${await spot()}, e passou por ${JSON.stringify(await run('places'))}. A página viu: ${told(await run('touches'))}`);
  });
  // Tempo para uma troca a mais aparecer.
  await sleep(700);
  if ((await dialogs()) !== 1 || (await path()) !== `/deck/${deck}`) throw new Error(`${what}: a carta ampliada fechou, em ${await path()}`);
  const seen = (await run('places')).join();
  if (seen !== expected.join() || (await spot()) !== end) throw new Error(`${what}: da ${from}, devia passar por "${expected}", e passou por "${seen}". A página viu: ${told(await run('touches'))}`);
  const title = await run(`document.querySelector('dialog[open]').ariaLabel`);
  if (title !== names[end - 1]) throw new Error(`${what}: a carta ${end} é "${names[end - 1]}", e a janela diz "${title}"`);
  const stuck = await run(`document.querySelector('.card-stage').classList.contains('dragging')`);
  if (stuck) throw new Error(`${what}: a carta ficou presa no meio do arrasto`);
}
const finger = (...args) => async () => void shell(await drag(...args));
/**
 * O que depende da pressa da máquina, em até três vezes. `attempt` devolve quanto levou. Sem
 * conseguir, avisa que o caso não foi provado, e não reprova.
 */
async function inTime(what, limit, attempt) {
  const seen = [];
  while (seen.length < 3) {
    const took = await attempt(seen.length);
    if (took < limit) return `${what}: ${took} ms`;
    seen.push(took);
  }
  console.log(`::warning::Passar cartas: não foi provado "${what}". O emulador levou ${seen.join(', ')} ms, e tinha de levar menos de ${limit}`);
  return `${what}: NÃO PROVADO, em ${seen.join(', ')} ms`;
}
/** Fechou, no mesmo deck, com o foco na linha da carta em que se parou. */
async function closedAt(what, place) {
  await until(`${what}: a carta ampliada não fechou`, async () => (await dialogs()) === 0, 5_000).catch(async (error) => {
    throw new Error(`${error.message}; está na carta ${await spot()}, e a página viu: ${told(await touches())}`);
  });
  await sleep(700);
  if ((await path()) !== `/deck/${deck}`) throw new Error(`${what}: saiu do deck, para ${await path()}`);
  const passed = (await run('places')).join();
  if (passed) throw new Error(`${what}: trocou de carta antes de fechar, por "${passed}"`);
  const focused = await run(`[...document.querySelectorAll('.card-row')].indexOf(document.activeElement?.closest('.card-row')) + 1`);
  if (focused !== place) throw new Error(`${what}: o foco devia estar na linha ${place}, e está na ${focused}`);
}
/** Um toque no meio da tela diz onde a página está nela. Ele não aperta nada. */
async function calibrate(isLying) {
  const [short, long] = shell('wm size').match(/(\d+)x(\d+)/).slice(1).map(Number);
  screen = isLying ? { width: long, height: short } : { width: short, height: long };
  const middle = [screen.width / 2, screen.height / 2];
  await run(`addEventListener('click', (event) => { event.stopImmediatePropagation(); event.preventDefault(); }, { capture: true, once: true })`);
  await touches();
  shell(`input tap ${middle.join(' ')}`);
  const { x, y } = await until('a página não viu o toque', () => run(`touches.find(({ type }) => type === 'pointerdown')`), 5_000);
  const scale = await run('devicePixelRatio');
  toScreen = (px, py) => [middle[0] + (px - x) * scale, middle[1] + (py - y) * scale];
  await sleep(500);
  const { left, width } = await stage();
  return `a carta tem ${Math.round(width)} px de ${Math.round(screen.width / scale)}, a ${Math.round(toScreen(left, 0)[0] / scale)} da borda`;
}
const turn = (to) => shell(`settings put system accelerometer_rotation 0; settings put system user_rotation ${to}`);
/** Gira a tela para outra posição: 0 é em pé, e 1 e 3 são deitada, para um lado e para o outro. */
async function rotate(to) {
  const before = await run('screen.orientation.angle');
  turn(to);
  await until('a tela não girou (não é defeito do aplicativo)', () => run(`screen.orientation.angle !== ${before} && (innerWidth > innerHeight) === ${to !== 0}`), 20_000);
  // Os gestos do Android e a carta se ajeitam.
  let last = '';
  await until('a carta não parou no lugar depois do giro', async () => {
    await sleep(500);
    const now = JSON.stringify(await stage());
    const isStill = now === last;
    last = now;
    return isStill;
  }, 10_000);
  return calibrate(to !== 0);
}
/** O gesto de voltar a partir de uma borda da tela. Devolve o que a página viu dele. */
async function backFrom(side) {
  const place = await spot();
  const { top, height } = await stage();
  const y = toScreen(0, top + height / 2)[1];
  await run('places.splice(0)');
  await touches();
  shell(swipe([side === 'esquerda' ? 1 : screen.width - 2, y], [screen.width / 2, y], 200));
  await closedAt(`da borda ${side}`, place);
  return (await touches()).map(({ type }) => type).filter((type) => type !== 'pointermove').join(', ') || 'nada';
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
    const note = await calibrate(false);
    await shot('ampliada');
    forgetImages();
    return note;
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
  'um puxão curto e rápido troca': async () => {
    // Menos de 1/4 da carta, que devagar não basta. Rápido é menos de 250 ms com o dedo na tela.
    const LIMIT = 250;
    const flick = (side, dx, to) => inTime(`puxão para a ${side}`, LIMIT, async () => {
      let took;
      await passes(`um puxão para a ${side}`, async () => {
        shell(await quick(dx, [1]));
        const [down, up] = await until('o dedo não subiu', async () => {
          const seen = (await run('touches')).filter(({ type }) => type !== 'pointermove');
          return seen.length === 2 && seen[1].type === 'pointerup' && seen;
        }, 5_000);
        took = Math.round(up.time - down.time);
        return took < LIMIT ? [to] : [];
      });
      return took;
    });
    const from = await spot();
    const notes = [await flick('esquerda', -0.18, from + 1)];
    if ((await spot()) === from) await passes('para a esquerda', finger(-0.4, 0, 400), from + 1);
    notes.push(await flick('direita', 0.18, from));
    if ((await spot()) !== from) await passes('para a direita', finger(0.4, 0, 400), from);
    forgetImages();
    return notes.join('; ');
  },
  'dois arrastos seguidos andam duas cartas, uma de cada vez': async () => {
    const gaps = async () => {
      const seen = await touches();
      const downs = seen.filter(({ type }) => type === 'pointerdown');
      const ups = seen.filter(({ type }) => type === 'pointerup');
      if (downs.length !== 2 || ups.length !== 2) throw new Error(`a página devia ver dois arrastos inteiros, e viu: ${told(seen)}`);
      return Math.round(downs[1].time - ups[0].time);
    };
    await passes('dois do Android', async () => {
      const one = await quick(-0.4, [0.3, 0.7, 1]);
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
    const notes = [`do fim de um ao começo do outro, dois do Android: ${apart} ms`];
    for (const [side, dx, to] of [['direita', 0.4, 2], ['esquerda', -0.4, 4]]) {
      notes.push(await inTime(`colados para a ${side}`, 200, async (tries) => {
        // De novo do começo, com o dedo devagar.
        if (tries) for (const place of [3, 6 - to]) await passes('de volta', finger(-dx, 0, 400), place);
        await passes(`dois colados, para a ${side}`, () => glued(dx), 3, to);
        return gaps();
      }));
    }
    forgetImages();
    return notes.join('; ');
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
    for (const side of ['esquerda', 'direita']) {
      notes.push(`${side}: a página viu ${await backFrom(side)}`);
      await shot(`voltou-${side}`);
      await open(3);
    }
    forgetImages();
    return notes.join('; ');
  },
  'com o celular deitado, arrastar da beira da carta troca, e o gesto de voltar fecha': async () => {
    const notes = [];
    try {
      for (const to of [1, 3]) {
        const place = await rotate(to);
        await shot(`deitada-${to}`);
        const { width } = await stage();
        const inside = 4 / width;
        await passes('deitado, da beira esquerda', finger(0.6, 0, 300, [inside, 0.5]), 2);
        await passes('deitado, da beira direita', finger(-0.6, 0, 300, [1 - inside, 0.5]), 3);
        notes.push(`${place}, e no gesto de voltar a página viu ${await backFrom('esquerda')}`);
        await open(3);
      }
    } catch (error) {
      // Só gira: medir aqui esconderia o erro.
      turn(0);
      throw error;
    }
    await rotate(0);
    forgetImages();
    return notes.join('; para o outro lado, ');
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