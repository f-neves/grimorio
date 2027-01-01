// A câmera atrás da página, com a montagem de desenvolvimento: o leitor de mentira pinta listras
// berrantes no fundo da raiz, no lugar que a tela disse, e aqui se contam os pontos dessa cor na
// captura. Fora do lugar da câmera não pode haver nenhum.
//
//   tools/ci/dev-page.sh <pasta>
//   node tools/ci/scan-sight.mjs <pasta> [pedaços do nome de um caso]
//
// Com `CAPTURES=<pasta>`, guarda ali uma imagem de cada tamanho de tela.
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { inflateSync } from 'node:zlib';
import { closingTabs, errorIn, sleep, withChrome } from './chrome.mjs';
import { SETTLED, doubt, enter, same, screen } from './scan-page.mjs';

const [dist = 'dist', ...wanted] = process.argv.slice(2);
const captures = process.env.CAPTURES;
const SCALE = 2;

/** Os pontos de uma captura: PNG de 8 bits, com ou sem transparência. */
function pixels(png) {
  const width = png.readUInt32BE(16);
  const height = png.readUInt32BE(20);
  const step = { 2: 3, 6: 4 }[png[25]];
  if (png[24] !== 8 || !step || png[28]) throw new Error('captura num PNG que não sei ler');
  const parts = [];
  for (let at = 8; at < png.length; at += png.readUInt32BE(at) + 12) {
    if (png.toString('latin1', at + 4, at + 8) === 'IDAT') parts.push(png.subarray(at + 8, at + 8 + png.readUInt32BE(at)));
  }
  const raw = inflateSync(Buffer.concat(parts));
  const line = width * step;
  const out = Buffer.alloc(line * height);
  for (let y = 0; y < height; y += 1) {
    const filter = raw[y * (line + 1)];
    for (let x = 0; x < line; x += 1) {
      const left = x >= step ? out[y * line + x - step] : 0;
      const up = y ? out[(y - 1) * line + x] : 0;
      const corner = y && x >= step ? out[(y - 1) * line + x - step] : 0;
      let add = 0;
      if (filter === 1) add = left;
      else if (filter === 2) add = up;
      else if (filter === 3) add = (left + up) >> 1;
      else if (filter === 4) {
        const guess = left + up - corner;
        const [a, b, c] = [Math.abs(guess - left), Math.abs(guess - up), Math.abs(guess - corner)];
        add = a <= b && a <= c ? left : b <= c ? up : corner;
      }
      out[y * line + x] = raw[y * (line + 1) + 1 + x] + add;
    }
  }
  return { width, height, step, out };
}

/** Quanto da câmera mostra a imagem, de 0 a 1, e quantos pontos dela há fora. */
async function look(t, name) {
  const { data } = await t.send('Page.captureScreenshot', { format: 'png' });
  const png = Buffer.from(data, 'base64');
  if (captures && name) {
    mkdirSync(captures, { recursive: true });
    writeFileSync(join(captures, `${name}.png`), png);
  }
  const { width, height, step, out } = pixels(png);
  const hole = JSON.parse(await t.run(`(() => { const one = document.querySelector('.scan-view')?.getBoundingClientRect();
    return JSON.stringify(one ? [one.left, one.top, one.right, one.bottom] : [0, 0, 0, 0]); })()`)).map((side) => side * SCALE);
  let [inside, outside] = [0, 0];
  for (let y = 0; y < height; y += 1) {
    for (let x = 0; x < width; x += 1) {
      const at = (y * width + x) * step;
      if (out[at] < 160 || out[at + 1] > 110 || out[at + 2] < 160) continue;
      // Um ponto cortado ao meio na beira ainda é dela.
      if (x >= hole[0] - 1 && x <= hole[2] + 1 && y >= hole[1] - 1 && y <= hole[3] + 1) inside += 1;
      else outside += 1;
    }
  }
  const area = (hole[2] - hole[0]) * (hole[3] - hole[1]);
  return { inside: area ? inside / area : 0, outside };
}

async function opaque(t, what) {
  await sleep(60);
  const { inside, outside } = await look(t);
  if (inside || outside) throw new Error(`${what}: a imagem aparece (${inside}, e ${outside} pontos fora)`);
}

async function visible(t, what, name) {
  await sleep(60);
  const { inside, outside } = await look(t, name);
  if (outside) throw new Error(`${what}: ${outside} pontos da imagem fora da câmera`);
  // As listras são metade berrantes e metade brancas, e a moldura cobre um pouco.
  if (inside < 0.3) throw new Error(`${what}: só ${inside} da câmera mostra a imagem`);
}

const back = (t) => t.run('history.back()');
const VIEW = `document.querySelector('.scan-view')`;

/** O lugar que o leitor conhece é o da tela. */
async function agrees(t, what) {
  await t.will(what, async () => {
    const [left, top, width, height] = JSON.parse(await t.run(`sessionStorage.getItem('leitor-lugar')`)) ?? [];
    const { x, y, width: w, height: h } = await t.place(VIEW);
    const is = [[left, x], [top, y], [width, w], [height, h]].every(([one, other]) => Math.abs(one - other) < 0.1);
    return is ? 'igual' : `leitor ${[left, top, width, height]}, tela ${[x, y, w, h]}`;
  }, 'igual');
}

const resize = (t, width, height) => t.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: SCALE, mobile: true });

const CASES = {
  async 'a imagem só aparece na câmera, em cada tamanho'(open) {
    // O último número é a altura que a imagem tem de ter, com a faixa do ensaio à vista.
    for (const [name, width, height, letter, least] of [
      ['360', 360, 740, 1, 370], ['360x780', 360, 780, 1, 420], ['390', 390, 844, 1, 480], ['360x640', 360, 640, 1, 260], ['baixa', 360, 560, 1, 190], ['deitada', 740, 360, 1, 160],
      ['desktop', 1280, 800, 1, 270], ['letra-2', 360, 740, 2, 200], ['deitada-letra-2', 740, 360, 2, 160],
    ]) {
      const t = await open({ width, height, letter, storage: { 'leitor-ensaio': 'sim' } });
      await t.title('Pronto para ler');
      await opaque(t, `${name}, antes do Iniciar`);
      await t.start();
      await visible(t, name, `lendo-${name}`);
      await agrees(t, `${name}, o lugar`);
      const sizes = JSON.parse(await t.run(`(() => { const [view, frame] = ['.scan-view', '.scan-frame'].map((one) => document.querySelector(one).getBoundingClientRect());
        const root = document.scrollingElement;
        return JSON.stringify({ view: [view.width, view.height], frame: [frame.width, frame.height], rolls: root.scrollWidth > innerWidth || root.scrollHeight > innerHeight }); })()`));
      same(`${name}, a página rola`, sizes.rolls, false);
      // A imagem enche o lugar, no formato dela: 3 por 4 em pé, 4 por 3 deitada.
      const [w, h] = sizes.view;
      const photo = Math.max(h, width < height ? (w * 4) / 3 : (w * 3) / 4);
      const share = sizes.frame[1] / photo;
      console.log(`       ${name}: câmera ${sizes.view.map(Math.round).join(' x ')}, moldura ${sizes.frame.map(Math.round).join(' x ')}, ${Math.round(share * 100)}% da altura da imagem`);
      if (share < 0.8 || share > 0.85) throw new Error(`${name}: a moldura tem ${share} da imagem`);
      if (h < least) throw new Error(`${name}: a câmera tem ${h} de altura, e eram pelo menos ${least}`);
      if (sizes.frame[0] > w) throw new Error(`${name}: a moldura é mais larga que a câmera`);
      await t.read({ aviso: 'TwoCards' });
      await t.says('Deixe só uma carta.', '.scan-advice');
      await t.read({ leu: 1, nome: 'Raposa do Vale' }, { aviso: 'TwoCards' });
      await t.says('Deixe só uma carta.', '.scan-advice');
      await look(t, `aviso-${name}`);
      const place = () => t.run(`(() => { const [one, frame, camera] = ['.scan-advice', '.scan-frame', '.scan-camera'].map((one) => document.querySelector(one).getBoundingClientRect());
        return one.left < 0 || one.right > innerWidth || one.top < camera.top || one.bottom > camera.bottom || (one.bottom > frame.top && one.top < frame.bottom) ? 'aviso de ' + one.top + ' a ' + one.bottom + ', moldura de ' + frame.top + ' a ' + frame.bottom + ', câmera de ' + camera.top + ' a ' + camera.bottom : ''; })()`);
      await t.read({ lanterna: false });
      const before = await t.place(VIEW);
      // Os três com a letra de verdade: a de reserva tem outra largura.
      await t.until('as fontes', `document.fonts.status === 'loaded' && document.fonts.size`);
      for (const [hint, text] of [['TwoCards', 'Deixe só uma carta.'], ['Unsteady', 'Segure firme.'], ['TooDark', 'Está escuro. Acenda a lanterna.']]) {
        await t.read({ aviso: hint });
        await t.until(text, `texto('.scan-advice') === ${JSON.stringify(text)}`);
        await look(t, `aviso-${hint}-${name}`);
        const wrong = await place();
        if (wrong) throw new Error(`${name}, "${text}" fora do lugar: ${wrong}`);
      }
      same(`${name}, a câmera com o aviso`, await t.place(VIEW), before);
      await t.tap('Pausar');
      await t.until('a pausa', `botao('Iniciar')`);
      await opaque(t, `${name}, em pausa`);
    }
  },

  async 'a carta que fica para conferir não muda o lugar da câmera nem dos botões de baixo'(open) {
    for (const [name, width, height, letter] of [['360', 360, 740, 1], ['360x780', 360, 780, 1], ['360x640', 360, 640, 1], ['390', 390, 844, 1], ['letra-2', 360, 740, 2], ['deitada', 740, 360, 1]]) {
      const t = await open({ width, height, letter, storage: { 'leitor-ensaio': 'sim' } });
      await t.title('Pronto para ler');
      await t.until('as fontes', `document.fonts.status === 'loaded' && document.fonts.size`);
      const places = async () => [await t.place(VIEW), await t.place(`document.querySelector('.scan-foot button')`), await t.place(`document.querySelector('.scan-count')`)];
      const paused = await places();
      await t.start();
      const before = await places();
      same(`${name}, ao iniciar`, before, paused);
      await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
      await t.says('✓ Entrou.');
      await look(t, `entrou-${name}`);
      same(`${name}, com a carta`, await places(), before);
      await t.read({ leu: 2, decisao: doubt('Guardião da Ponte', '10', '11', '12') });
      await t.waits(1);
      await sleep(300);
      await look(t, `duvida-${name}`);
      same(`${name}, com a dúvida`, await places(), before);
    }
  },

  async 'os botões do zoom ficam fora da moldura, e o que vale enche'(open) {
    const at = (now, choices = [1, 1.5, 2, 3]) => ({ zoom: { now, start: 1.5, choices } });
    const zooms = async () => JSON.parse(await t.run(`JSON.stringify([...document.querySelectorAll('.scan-zooms .scan-zoom')].map((one) => [one.textContent, one.ariaPressed]))`));
    let t;
    for (const [name, width, height, letter] of [
      ['360', 360, 740, 1], ['360x700', 360, 700, 1], ['360x780', 360, 780, 1], ['360x900', 360, 900, 1], ['390', 390, 844, 1], ['360x640', 360, 640, 1], ['baixa', 360, 560, 1],
      ['letra-2', 360, 740, 2], ['360x780-letra-2', 360, 780, 2], ['deitada', 740, 360, 1], ['deitada-letra-2', 740, 360, 2], ['tablet', 800, 1280, 1],
    ]) {
      t = await open({ width, height, letter, storage: { 'leitor-ensaio': 'sim' } });
      await t.title('Pronto para ler');
      // A câmera liga antes do Iniciar, e os botões vêm com a imagem.
      await t.read(at(1.52));
      await sleep(60);
      same(`${name}, antes do Iniciar`, await zooms(), []);
      const before = await t.place(VIEW);
      await t.start();
      same(name, await zooms(), [['1×', 'false'], ['1,5×', 'true'], ['2×', 'false'], ['3×', 'false']]);
      same(`${name}, a câmera`, await t.place(VIEW), before);
      await visible(t, name, `zoom-${name}`);
      const wrong = await t.run(`(() => { const box = (one) => one.getBoundingClientRect();
        const [frame, camera] = ['.scan-frame', '.scan-camera'].map((one) => box(document.querySelector(one)));
        const all = [...document.querySelectorAll('.scan-zooms .scan-zoom')];
        const bad = all.filter((one) => { const [target, circle] = [box(one), box(one.firstElementChild)];
          return target.width < 40 || target.height < 40 || target.right > innerWidth || target.top < camera.top || target.bottom > camera.bottom || circle.left < frame.right + 4 || target.left < frame.right - 2
            || document.elementFromPoint(target.left + 20, target.top + 20)?.closest('button') !== one; });
        return bad.map((one) => one.textContent + ' ' + JSON.stringify(box(one)) + ', moldura até ' + frame.right).join('; '); })()`);
      if (wrong) throw new Error(`${name}, fora do lugar: ${wrong}`);
    }
    t = await open();
    await t.start();
    await t.read(at(1.5));
    await t.tap('2×');
    await t.until('o de 2', `botao('2×').ariaPressed === 'true' && botao('1,5×').ariaPressed === 'false'`);
    same('o pedido', await t.run(`sessionStorage.getItem('leitor-zoom')`), '2');
    same('não é toque na imagem', [(await t.asked()).includes('focus'), await t.run(`!!document.querySelector('.scan-tap')`)], [false, false]);
    // Uma dúvida não os cobre.
    await t.read({ leu: 1, decisao: doubt('Guardião da Ponte', '10', '11', '12') });
    await t.waits(1);
    await sleep(300);
    await t.tap('3×');
    await t.until('o de 3', `botao('3×').ariaPressed === 'true'`);
    await look(t, 'zoom-pergunta');
    // Uma lente que só tem um.
    await t.read(at(1, [1]));
    await t.until('sem o que escolher', `!document.querySelector('.scan-zooms')`);
    await t.read(at(1));
    await t.until('de volta', `botao('3×')`);
    await t.tap('Pausar');
    await t.until('em pausa', `!document.querySelector('.scan-zooms')`);
  },

  async 'a lanterna, o som e a vibração ficam do outro lado da moldura'(open) {
    let t;
    const names = async () => JSON.parse(await t.run(`JSON.stringify([...document.querySelectorAll('.scan-alerts button')].map((one) => [one.ariaLabel, one.ariaPressed]))`));
    const button = (name) => `document.querySelector('.scan-alerts [aria-label="${name}"]')`;
    const press = async (name) => { await sleep(SETTLED); await t.quick(button(name)); };
    const note = (text) => t.until(text || 'sem nota', `document.querySelector('.scan-advice').textContent === ${JSON.stringify(text)}`);
    for (const [name, width, height, letter] of [
      ['360', 360, 740, 1], ['360x700', 360, 700, 1], ['360x780', 360, 780, 1], ['360x900', 360, 900, 1], ['390', 390, 844, 1], ['360x640', 360, 640, 1], ['baixa', 360, 560, 1],
      ['letra-2', 360, 740, 2], ['360x780-letra-2', 360, 780, 2], ['deitada', 740, 360, 1], ['deitada-letra-2', 740, 360, 2], ['tablet', 800, 1280, 1],
    ]) {
      t = await open({ width, height, letter, storage: { 'leitor-ensaio': 'sim' } });
      await t.title('Pronto para ler');
      same(`${name}, antes do Iniciar`, await names(), []);
      // Com a letra de reserva, "Ensaio" ocupa duas linhas e a câmera fica mais embaixo.
      await t.until('as fontes', `document.fonts.status === 'loaded' && document.fonts.size`);
      const before = await t.place(VIEW);
      await t.start();
      await t.read({ zoom: { now: 1.5, start: 1.5, choices: [1, 1.5, 2, 3] } }, { lanterna: false });
      await t.until('a lanterna', button('Lanterna'));
      same(name, await names(), [['Som', 'false'], ['Vibração', 'false'], ['Lanterna', 'false']]);
      same(`${name}, a câmera`, await t.place(VIEW), before);
      await visible(t, name, `avisos-${name}`);
      const wrong = await t.run(`(() => { const box = (one) => one.getBoundingClientRect();
        const [frame, camera] = ['.scan-frame', '.scan-camera'].map((one) => box(document.querySelector(one)));
        const bad = [...document.querySelectorAll('.scan-alerts button')].filter((one) => { const [target, circle] = [box(one), box(one.firstElementChild)];
          return target.width < 48 || target.height < 48 || target.left < 0 || target.top < camera.top || target.bottom > camera.bottom || circle.right > frame.left - 4
            || document.elementFromPoint(target.left + 24, target.top + 24)?.closest('button') !== one; });
        return bad.map((one) => one.ariaLabel + ' ' + JSON.stringify(box(one)) + ', moldura de ' + frame.left).join('; '); })()`);
      if (wrong) throw new Error(`${name}, fora do lugar: ${wrong}`);
      if (['360', 'letra-2', 'deitada-letra-2', '390'].includes(name)) {
        await press('Vibração');
        await note('Vibração ligada. Se não vibrar, ligue a resposta ao toque no Android.');
        await look(t, `avisos-nota-${name}`);
        // A nota não tira nada do lugar nem cobre os botões de ler.
        same(`${name}, com a nota`, await t.place(VIEW), before);
        await press('Vibração');
        await note('Vibração desligada.');
      }
    }
    await t.run(`localStorage.removeItem('grimorio.camera.avisos')`);
  },

  async 'som e vibração avisam uma vez por carta, e a escolha fica no aparelho'(open) {
    let t = await open();
    const button = (name) => `document.querySelector('.scan-alerts [aria-label="${name}"]')`;
    const press = async (name) => { await sleep(SETTLED); await t.quick(button(name)); };
    const on = (name, is) => t.until(`${name} ${is}`, `${button(name)}?.ariaPressed === '${is}'`);
    const rung = async () => (await t.run(`sessionStorage.getItem('leitor-sinais') ?? ''`)).trim().split(' ').filter(Boolean);
    await t.start();
    // Desligados de fábrica: nada avisa.
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') }, { saiu: 1 });
    await t.says('✓ Entrou. ABC 146');
    await sleep(200);
    same('desligados', await rung(), []);
    // Ligar dá uma amostra só dele.
    await press('Som');
    await on('Som', true);
    same('a amostra', await rung(), ['Entered:som']);
    same('não é toque na imagem', [(await t.asked()).includes('focus'), await t.run(`!!document.querySelector('.scan-tap')`)], [false, false]);
    await t.read({ leu: 2, decisao: enter('Coruja do Lago', '12') });
    await t.will('a que entrou', rung, ['Entered:som', 'Entered:som']);
    await t.read({ saiu: 2 }, { leu: 3, decisao: doubt('Guardião da Ponte', '10', '11') });
    await t.waits(1);
    await t.will('a dúvida', async () => (await rung()).slice(2), ['ToCheck:som']);
    // A dúvida que o leitor resolve sozinho avisa que entrou.
    await t.read({ leu: 3, decisao: enter('Guardião da Ponte', '10') });
    await t.waits(0);
    await t.will('resolvida', async () => (await rung()).slice(3), ['Entered:som']);
    // O toque da pessoa não avisa.
    await t.tap('Cancelar leitura');
    await t.tap('Desfazer');
    await sleep(400);
    same('os toques', (await rung()).length, 4);
    await press('Vibração');
    await on('Vibração', true);
    same('a amostra da vibração', (await rung()).slice(4), ['Entered:vibra']);
    await press('Som');
    await on('Som', false);
    same('desligar não avisa', (await rung()).length, 5);
    // Recarregada, a escolha é a mesma.
    await t.run('location.reload()');
    await t.title('Guardião da Ponte');
    await t.start();
    await on('Vibração', true);
    await on('Som', false);
    await press('Vibração');
    await on('Vibração', false);
    same('guardada', await t.run(`localStorage.getItem('grimorio.camera.avisos')`), '');
  },

  async 'no escuro, o aviso leva ao botão da lanterna, e se ouve uma vez'(open) {
    const t = await open();
    await t.start();
    await t.run(`globalThis.ouvido = []; new MutationObserver(() => { const said = texto('.scan-page > [role=status]'); if (said) ouvido.push(said); })
      .observe(document.querySelector('.scan-page > [role=status]'), { childList: true, characterData: true, subtree: true })`);
    const wanted = () => t.run(`[...document.querySelectorAll('.scan-page .wanted')].map((one) => one.ariaLabel).join()`);
    await t.read({ lanterna: false }, { leu: 1, desde: 1 });
    for (let i = 0; i < 3; i += 1) {
      await t.read({ aviso: 'TooDark' });
      await t.says('Está escuro. Acenda a lanterna.', '.scan-advice');
      same('o botão', await wanted(), 'Lanterna');
      await t.read({ aviso: null });
      await t.until('sem aviso', `!texto('.scan-advice')`);
      same('sem aviso, sem destaque', await wanted(), '');
    }
    await t.read({ aviso: 'Unsteady' });
    await t.says('Segure firme.', '.scan-advice');
    same('a firmeza não é do botão', await wanted(), '');
    await t.read({ aviso: 'TooDark' });
    await t.says('Está escuro.', '.scan-advice');
    await sleep(SETTLED);
    await t.quick(`document.querySelector('.scan-alerts [aria-label="Lanterna"]')`);
    await t.read({ lanterna: true });
    await t.until('acesa, sem destaque', `!document.querySelector('.scan-page .wanted')`);
    await t.read({ aviso: null });
    await t.until('sem aviso', `!texto('.scan-advice')`);
    same('ouvido uma vez cada um', JSON.parse(await t.run('JSON.stringify(ouvido)')).filter((one) => !one.startsWith('Carta ')), ['Está escuro. Acenda a lanterna.', 'Segure firme.']);
    same('sem som nem vibração', (await t.run(`sessionStorage.getItem('leitor-sinais') ?? ''`)).trim(), '');
  },

  async 'a lanterna segue o que o leitor diz'(open) {
    const t = await open();
    const light = `document.querySelector('.scan-alerts [aria-label="Lanterna"]')`;
    const press = async () => { await sleep(SETTLED); await t.quick(light); };
    await t.start();
    same('sem lanterna', await t.run(`!!${light}`), false);
    const sound = await t.place(`document.querySelector('.scan-alerts [aria-label="Som"]')`);
    await t.read({ lanterna: false });
    await t.until('a lanterna', light);
    same('o som não anda', await t.place(`document.querySelector('.scan-alerts [aria-label="Som"]')`), sound);
    const asked = () => t.run(`sessionStorage.getItem('leitor-lanterna')`);
    await press();
    await t.will('o pedido', asked, 'true');
    // Só acende quando o aparelho diz que acendeu.
    same('ainda apagada', await t.run(`${light}.ariaPressed`), 'false');
    await t.read({ lanterna: true });
    await t.until('acesa', `${light}.ariaPressed === 'true'`);
    await look(t, 'lanterna-acesa');
    await press();
    await t.will('o outro pedido', asked, 'false');
    // O sistema também a apaga.
    await t.read({ lanterna: false });
    await t.until('apagada', `${light}.ariaPressed === 'false'`);
    await t.read({ lanterna: true });
    await t.until('acesa de novo', `${light}.ariaPressed === 'true'`);
    await t.tap('Pausar');
    await t.until('em pausa', `!${light}`);
    await t.read({ lanterna: false });
    await t.tap('Iniciar');
    await t.until('lendo', `botao('Pausar')`);
    // A pausa a apagou, e ela não volta acesa.
    await t.until('apagada depois da pausa', `${light}?.ariaPressed === 'false'`);
    // O Android parou a câmera, com a lanterna acesa: nada diz que ela se apagou.
    await t.read({ lanterna: true });
    await t.until('acesa outra vez', `${light}.ariaPressed === 'true'`);
    await t.read({ parou: 'A câmera parou.' });
    await t.until('parada', `botao('Iniciar') && !${light}`);
    await t.tap('Iniciar');
    await t.until('lendo de novo', `botao('Pausar')`);
    await sleep(300);
    same('não volta acesa', await t.run(`${light}?.ariaPressed ?? 'sem'`) === 'true', false);
    await t.read({ lanterna: false });
    await t.until('a câmera ligou', `${light}?.ariaPressed === 'false'`);
    await t.read({ lanterna: null });
    await t.until('câmera sem lanterna', `!${light}`);
  },

  async 'o toque na imagem foca ali, e só com a câmera à vista'(open) {
    const t = await open({ height: 780 });
    await t.title('Pronto para ler');
    const view = await t.place(VIEW);
    const [x, y] = [Math.round(view.x + 100), Math.round(view.y + 150)];
    const touch = async (x, y) => {
      await t.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x, y }] });
      await t.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
    };
    const focused = async () => (await t.asked()).filter((one) => one === 'focus').length;
    await touch(x, y);
    await sleep(100);
    same('parada', await focused(), 0);
    await t.start();
    await touch(x, y);
    await t.until('o sinal', `document.querySelector('.scan-tap')`);
    same('o ponto', JSON.parse(await t.run(`sessionStorage.getItem('leitor-foco')`)).map(Math.round), [x, y]);
    const ring = await t.place(`document.querySelector('.scan-tap')`);
    same('o sinal no ponto', [ring.x + ring.width / 2, ring.y + ring.height / 2].map((one, at) => Math.abs(one - [x, y][at]) < 2), [true, true]);
    await look(t, 'foco');
    // O segundo toque recomeça a conta do sinal.
    await sleep(500);
    await touch(x + 40, y + 40);
    await sleep(600);
    same('o segundo ainda se vê', await t.run(`!!document.querySelector('.scan-tap')`), true);
    await t.until('o sinal some', `!document.querySelector('.scan-tap')`);
    same('dois pedidos', await focused(), 2);
    // Fora da imagem não é com ela.
    const panel = await t.place(`document.querySelector('.scan-card')`);
    await touch(Math.round(panel.x + 20), Math.round(panel.y + 20));
    await sleep(100);
    same('no painel', await focused(), 2);
  },

  async 'sem câmera, com erro ou com outra coisa por cima, há fundo'(open) {
    for (const state of ['pergunta', 'negada', 'sem-camera', 'ocupada']) {
      const t = await open({ storage: { 'leitor-estado': state } });
      await t.until(state, `document.querySelector('.scan-cannot')`);
      await opaque(t, state);
    }
    const t = await open();
    await t.start();
    await visible(t, 'lendo');
    await t.read({ parou: 'A câmera caiu.' });
    await t.hint('A câmera caiu.');
    await opaque(t, 'parada sozinha');
    await t.start();
    await visible(t, 'lendo de novo');
    await sleep(SETTLED);
    await t.quick(`document.querySelector('.scan-count')`);
    await t.gone('.scan-view');
    await opaque(t, 'a lista');
    await back(t);
    await t.until('a câmera', VIEW);
    const goes = await t.run(`!!botao('Pausar')`);
    await (goes ? visible : opaque)(t, 'de volta da lista');
    if (!goes) await t.start();
    await sleep(SETTLED);
    await t.quick(`document.querySelector('.scan-strip')`);
    await t.gone('.scan-view');
    await opaque(t, 'os padrões');
    await back(t);
    await t.until('a câmera', VIEW);
    await opaque(t, 'de volta dos padrões, em pausa');
    await t.start();
    await visible(t, 'lendo depois dos padrões');
    await t.go('/menus');
    await t.gone('.scan-page');
    same('a marca, fora da tela', await t.run(`document.documentElement.hasAttribute('data-camera')`), false);
    same('a câmera, fora da tela', (await t.asked()).at(-1), 'close');
    await opaque(t, 'fora da tela');
    await t.go('/camera');
    await t.start();
    await visible(t, 'de volta à tela');
    await t.reload();
    await opaque(t, 'recarregada');
  },

  async 'o lugar se diz de novo quando muda, e só então'(open) {
    const t = await open();
    await t.start();
    const told = async () => ((await t.run(`sessionStorage.getItem('leitor-pedidos')`)) ?? '').split(' ').filter((one) => one === 'set_area').length;
    await agrees(t, 'ao começar');
    const still = await told();
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') });
    await t.says('✓ Entrou.');
    await sleep(200);
    same('avisos sem nada mudar', await told(), still);
    await resize(t, 740, 360);
    await t.until('deitada', 'innerWidth === 740');
    await agrees(t, 'deitada');
    await visible(t, 'deitada');
    await resize(t, 360, 740);
    await t.until('em pé', 'innerWidth === 360');
    await agrees(t, 'em pé');
    // O teclado, que encolhe a página.
    await resize(t, 360, 480);
    await agrees(t, 'com o teclado');
    await resize(t, 360, 740);
    await t.run(`document.documentElement.style.fontSize = '32px'`);
    await sleep(100);
    await agrees(t, 'letra 2,0');
    await visible(t, 'letra 2,0');
    await t.run(`document.documentElement.style.fontSize = ''`);
    // O cabeçalho cresce e o painel cede: a câmera desce, do mesmo tamanho.
    await sleep(200);
    const before = await t.place(VIEW);
    await t.run(`(() => { const [header, panel] = ['.scan-page .screen-header', '.scan-panel'].map((one) => document.querySelector(one));
      const grows = 90 - header.offsetHeight;
      header.style.minHeight = '90px';
      panel.style.flex = '1 1 ' + (panel.offsetHeight - grows) + 'px'; })()`);
    await sleep(100);
    const after = await t.place(VIEW);
    same('desceu, do mesmo tamanho', [after.y > before.y + 10, Math.abs(after.height - before.height) < 1], [true, true]);
    await agrees(t, 'mais embaixo');
    await visible(t, 'mais embaixo');
    // De um lado deitado para o outro, os números são os mesmos.
    const count = await told();
    await t.run(`dispatchEvent(new Event('orientationchange'))`);
    await sleep(100);
    same('o giro, no mesmo lugar', await told(), count + 1);
  },

  async 'o aviso vem, some, e se ouve uma vez por carta'(open) {
    const t = await open();
    await t.title('Pronto para ler');
    const shown = () => t.run(`texto('.scan-advice')`);
    await t.read({ aviso: 'TooFar' });
    await sleep(60);
    same('parada', await shown(), '');
    await t.start();
    await t.run(`globalThis.ouvido = []; new MutationObserver(() => { const said = texto('.scan-page > [role=status]'); if (said) ouvido.push(said); })
      .observe(document.querySelector('.scan-page > [role=status]'), { childList: true, characterData: true, subtree: true })`);
    const heard = async () => JSON.parse(await t.run('JSON.stringify(ouvido.splice(0))'));
    const buttons = () => t.run(`JSON.stringify([...document.querySelectorAll('.scan-page button')].map((one) => { const { x, y, width, height } = one.getBoundingClientRect(); return [x, y, width, height]; }))`);
    const before = await buttons();
    // Antes de a carta ter nome.
    await t.read({ aviso: 'TooFar' });
    await t.says('Aproxime a carta.', '.scan-advice');
    same('os botões', await buttons(), before);
    for (let i = 0; i < 3; i += 1) {
      await t.read({ aviso: null });
      await t.until('sem aviso', `!texto('.scan-advice')`);
      await t.read({ aviso: 'TooFar' });
      await t.says('Aproxime a carta.', '.scan-advice');
    }
    same('ouvido uma vez', await heard(), ['Aproxime a carta.']);
    await t.read({ aviso: 'TwoCards' });
    await t.says('Deixe só uma carta.', '.scan-advice');
    same('ouvido o outro', await heard(), ['Deixe só uma carta.']);
    // O primeiro evento da carta apaga, e o leitor o manda de novo: já se ouviu.
    await t.read({ leu: 1, desde: 1 });
    await t.until('sem aviso', `!texto('.scan-advice')`);
    await t.read({ aviso: 'TooFar' }, { leu: 1, nome: 'Raposa do Vale' });
    await t.says('Aproxime a carta.', '.scan-advice');
    await t.read({ saiu: 1 });
    await t.until('sem aviso, sem carta', `!texto('.scan-advice')`);
    await heard();
    // A seguinte ouve o seu.
    await t.read({ leu: 2, desde: 2 }, { aviso: 'TooFar' });
    await t.says('Aproxime a carta.', '.scan-advice');
    await t.until('o da segunda', `ouvido.includes('Aproxime a carta.')`);
    // A resposta atrasada da primeira não mexe no aviso da segunda.
    await t.read({ leu: 1, decisao: enter('Raposa do Vale', '146') }, { saiu: 1 });
    await sleep(200);
    same('o da segunda fica', await shown(), 'Aproxime a carta.');
    // Trocada sem a câmera ficar vazia.
    await heard();
    await t.read({ leu: 3, desde: 2 });
    await t.until('sem aviso, outra carta', `!texto('.scan-advice')`);
    await t.read({ aviso: 'TooFar' });
    await t.until('o da terceira', `ouvido.includes('Aproxime a carta.')`);
    await t.tap('Pausar');
    await t.until('sem aviso, em pausa', `!texto('.scan-advice')`);
  },
};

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
      await closingTabs((keep) => run(async (options) => keep(await screen(browser, origin, options))));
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
