// A tela de medida do leitor de cartas, só do pacote de teste. Mostra números: nem imagem, nem o que
// se leu. Abre pelo atalho do ícone.
const tauri = window.__TAURI_INTERNALS__;
const by = (id) => document.getElementById(id);
const ask = (command, args = {}) => tauri.invoke(command, args);

const PARTS = {
  copying: 'Cópia',
  color: 'Cor',
  outline: 'Contorno',
  name: 'Nome',
  foot: 'Rodapé',
  maker: 'Linha da direita',
  decide: 'Decisão',
  whole: 'Quadro inteiro',
};
const STATES = {
  ask: 'O Android não deixou usar a câmera.',
  denied: 'A câmera está bloqueada para este aplicativo, nas configurações do Android.',
  none: 'Este aparelho não tem câmera traseira.',
  busy: 'A câmera não abriu.',
};

// Os de `CONTROL_AF_MODE`, do Android.
const MODES = { 0: 'parado', 1: 'no toque', 3: 'contínuo de vídeo', 4: 'contínuo de foto' };
// Abaixo disto a carta está fora de foco, nas fotos do celular em que se mediu.
const SHARP = 0.4;

const LEFT = 'Parado: o aplicativo saiu da frente.';

let isRunning = false;
let visit = 0;
let isClosing = false;
let channel = null;
let data;

function reset() {
  data = {
    began: performance.now(),
    ended: null,
    parts: Object.fromEntries(Object.keys(PARTS).map((part) => [part, []])),
    frames: 0,
    outlines: 0,
    feet: 0,
    small: 0,
    heights: [],
    // A nitidez dos quadros que deram rodapé, e a dos que não deram.
    sharp: { yes: [], no: [] },
    seen: 0,
    // Da chegada do primeiro quadro da carta à resposta, contado no leitor.
    answers: [],
    kinds: { Enter: 0, Ask: 0, NoAnswer: 0 },
    loads: [],
    lens: {},
  };
}

const sorted = (list) => [...list].sort((a, b) => a - b);
const at = (list, part) => (list.length ? sorted(list)[Math.min(list.length - 1, Math.floor(list.length * part))] : null);
const show = (number, digits = 0) => (number === null || number === undefined ? '·' : number.toFixed(digits).replace('.', ','));

function hear(event) {
  const [kind, body] = Object.entries(event)[0];
  if (kind === 'Stopped') return finish(body);
  if (kind === 'Unbroken') data.seen += 1;
  if (kind === 'Took') data.answers.push(body.time);
  if (kind === 'Hint' && body === 'TooFar') data.small += 1;
  if (kind === 'Decision') {
    const outcome = body.decision.outcome;
    const name = typeof outcome === 'string' ? outcome : Object.keys(outcome)[0];
    data.kinds[name.startsWith('Enter') ? 'Enter' : name.startsWith('Ask') ? 'Ask' : 'NoAnswer'] += 1;
  }
  if (kind !== 'Measure') return;
  data.frames += 1;
  for (const part of Object.keys(PARTS)) if (body[part] !== null) data.parts[part].push(body[part]);
  if (body.has_foot) data.feet += 1;
  if (!body.has_outline) return;
  data.outlines += 1;
  data.heights.push(body.height * 100);
  if (body.sharpness !== null) data.sharp[body.has_foot ? 'yes' : 'no'].push(body.sharpness);
}

function draw() {
  const seconds = ((data.ended ?? performance.now()) - data.began) / 1000;
  const row = (name, ...cells) => `<tr><th>${name}</th>${cells.map((cell) => `<td>${cell}</td>`).join('')}</tr>`;
  const times = Object.entries(PARTS).map(([part, name]) => row(name, ...[0.5, 0.95].map((share) => show(at(data.parts[part], share), part === 'copying' ? 1 : 0))));
  const { Enter, Ask, NoAnswer } = data.kinds;
  const [first, last] = [data.loads[0], data.loads.at(-1)];
  const load = (one) => (one ? `${show((one.memory ?? 0) / 1024)} MB, bateria a ${show(one.heat.battery, 1)} °C, aperto por calor ${one.heat.status ?? '·'}` : '·');
  const sharp = [...data.sharp.yes, ...data.sharp.no];
  const percent = (part, all) => (all ? `${show((part / all) * 100)}%` : '·');
  const { lens } = data;
  by('numbers').innerHTML = `
    <p>${show(seconds)} s, ${data.frames} quadros, ${show(data.frames / Math.max(seconds, 1), 1)} por segundo</p>
    <table><tr><th>Em milissegundos</th><th>mediana</th><th>pior de 20</th></tr>${times.join('')}
    ${row('Da carta à resposta', show(at(data.answers, 0.5)), show(at(data.answers, 0.95)))}</table>
    <p>Cartas: ${data.seen}. Entraram ${Enter}, perguntaram ${Ask}, sem resposta ${NoAnswer}.</p>
    <p>Quadros com contorno ${data.outlines}, com rodapé ${data.feet}. Avisos de carta longe: ${data.small}.</p>
    <p>Altura da carta no quadro: ${show(at(data.heights, 0.5))}%, a menor de 20 ${show(at(data.heights, 0.05))}%.</p>
    <p>Nitidez com rodapé ${show(at(data.sharp.yes, 0.5), 2)}, sem rodapé ${show(at(data.sharp.no, 0.5), 2)}.</p>
    <p>Quadros nítidos: ${percent(sharp.filter((one) => one >= SHARP).length, sharp.length)} dos que mostram uma carta.</p>
    <p>Foco ${MODES[lens.mode] ?? '·'}, ${{ true: 'no centro', false: 'na imagem toda' }[lens.is_centered] ?? 'sem dizer onde'}, a ${show(lens.diopters, 1)} dioptrias. Zoom ${show(lens.zoom, 2)}, pedido ${show(lens.zoom_asked, 2)}.</p>
    <p>Em foco em ${percent(lens.focused, lens.frames)} dos quadros da câmera. Perdeu o foco <b id="losses">${lens.losses ?? '·'}</b> vezes. Voltou em ${show(lens.back)} ms, a pior de 20 em ${show(lens.back_late)} ms.</p>
    <p>No começo: ${load(first)}.</p><p>Agora: ${load(last)}. Máximo de memória ${show((last?.most ?? 0) / 1024)} MB.</p>`;
}

/** Um canal do Tauri: as mensagens podem chegar fora de ordem. */
function listen(heard) {
  const early = new Map();
  let next = 0;
  channel = tauri.transformCallback((raw) => {
    if (!('message' in raw)) return;
    early.set(raw.index, raw.message);
    while (early.has(next)) {
      heard(early.get(next));
      early.delete(next);
      next += 1;
    }
  });
  return `__CHANNEL__:${channel}`;
}

function place() {
  const { left, top, width, height } = by('place').getBoundingClientRect();
  return { left, top, width, height };
}

async function start() {
  const own = (visit += 1);
  // Sair da frente, ou parar sozinho, enquanto abre: não se segue.
  const isOver = () => {
    if (own !== visit || isClosing) return true;
    if (document.hidden) finish(LEFT);
    return document.hidden;
  };
  by('start').disabled = true;
  say('Abrindo.');
  try {
    let status = await ask('camera_ask');
    if (isOver()) return;
    if (status === 'ready') {
      reset();
      const heard = listen((event) => own === visit && hear(event));
      document.body.classList.add('is-open');
      status = await ask('camera_open', { area: place(), heard, is_measuring: true, follow: by('follow').value });
      if (isOver()) return;
    }
    if (status === 'ready') {
      const limits = { mode: 'Printing', set: null, no_promos: false, finish: null, patience_ms: 2000 };
      status = await ask('camera_start', { limits });
    }
    if (isOver()) return;
    if (status !== 'ready') return finish(STATES[status] ?? status);
  } catch (why) {
    if (!isOver()) finish(String(why));
    return;
  }
  isRunning = true;
  by('stop').disabled = false;
  by('follow').disabled = true;
  say('Lendo. Siga com as cartas, uma por vez.');
}

async function finish(why) {
  if (isClosing) return;
  isClosing = true;
  isRunning = false;
  if (data) data.ended = performance.now();
  document.body.classList.remove('is-open');
  by('stop').disabled = true;
  by('follow').disabled = false;
  say(why);
  if (data) await look();
  // A carta que estava na câmera ainda tem a última palavra, que vem antes da resposta. A mensagem
  // comprida leva um instante a mais.
  await ask('camera_close').catch(() => {});
  await new Promise((done) => setTimeout(done, 200));
  visit += 1;
  if (channel !== null) tauri.unregisterCallback(channel);
  channel = null;
  if (data) draw();
  isClosing = false;
  by('start').disabled = false;
}

const say = (text) => (by('state').textContent = text);

function showIndex(date) {
  by('index').textContent = date ? `Índice de ${date.slice(0, 10).split('-').reverse().join('/')}.` : 'Falta o índice de cartas da câmera neste aparelho. Baixe o catálogo em Ler cartas, no menu do aplicativo.';
}

by('start').onclick = start;
by('stop').onclick = () => finish('Parado.');
addEventListener('resize', () => isRunning && ask('camera_area', place()));
addEventListener('scroll', () => isRunning && ask('camera_area', place()));
document.addEventListener('visibilitychange', () => document.hidden && isRunning && finish(LEFT));

/** O foco e o zoom. Com a câmera já fechada, ficam os últimos. */
async function look() {
  const lens = await ask('camera_lens').catch(() => ({}));
  if (lens?.frames) data.lens = lens;
}

let ticks = 0;
setInterval(async () => {
  if (!isRunning) return;
  if (ticks++ % 10 === 0) data.loads.push(await ask('camera_load').catch(() => ({ heat: {} })));
  await look();
  draw();
}, 1000);
ask('camera_index').then(showIndex, (why) => say(String(why)));
