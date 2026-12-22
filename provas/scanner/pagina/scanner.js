const { invoke, Channel } = window.__TAURI__.core;
const call = (command, args) => invoke(`plugin:card-scanner|${command}`, args);
const $ = (id) => document.getElementById(id);

const TIMEOUT_MS = 10_000;
const GOAL = 20;
const MESSAGES = {
  prompt: 'O scanner precisa da câmera. Toque em "Abrir scanner" para permitir.',
  'prompt-with-rationale': 'Sem a câmera não há leitura. Toque em "Abrir scanner" e escolha permitir.',
  denied: 'O Android não pergunta mais. Abra os ajustes, entre em Permissões e libere a câmera.',
};

const state = { device: {}, ready: null, frames: [], trials: [], trial: null, last: null, camera: '', run: 0 };

const median = (list) => {
  if (!list.length) return NaN;
  const s = [...list].sort((a, b) => a - b);
  const m = s.length >> 1;
  return s.length % 2 ? s[m] : (s[m - 1] + s[m]) / 2;
};
const fixed = (n, digits = 0) => (Number.isFinite(n) ? n.toFixed(digits) : '-');
/** Só as letras, sem acento: o leitor oscila entre "ã" e "à" na mesma carta parada. */
const letters = (name) => (name ?? '').normalize('NFD').replace(/[^\p{L}]/gu, '').toLowerCase();

const wasRead = (frame) => frame.name !== undefined;
const hasCard = (frame) => Boolean(frame.quad);

/** Quadros por segundo só entre vizinhos que servem, sem contar o tempo com a câmera parada. */
function rate(frames, fits) {
  let count = 0;
  let time = 0;
  for (let i = 1; i < frames.length; i++) {
    const [a, b] = [frames[i - 1], frames[i]];
    if (fits(a) && fits(b) && b.seq === a.seq + 1 && b.run === a.run) {
      count++;
      time += b.endMs - a.endMs;
    }
  }
  return { fps: (count * 1000) / time, count };
}

function show(screen) {
  for (const id of ['home', 'scanner', 'result']) $(id).hidden = id !== screen;
  document.documentElement.classList.toggle('scanning', screen === 'scanner');
}

function explain(permission) {
  $('message').textContent = MESSAGES[permission] ?? '';
  $('settings').hidden = permission !== 'denied';
}

async function open() {
  let { camera } = await call('check_permissions');
  if (camera !== 'granted') ({ camera } = await call('request_permissions', { permissions: ['camera'] }));
  if (camera !== 'granted') return explain(camera);
  explain('granted');
  const channel = new Channel();
  channel.onmessage = receive;
  try {
    state.device = await call('open', { channel });
  } catch (error) {
    $('message').textContent = `Não abriu: ${error?.message ?? error}`;
    return;
  }
  history.pushState({ scanner: true }, '');
  show('scanner');
}

async function close() {
  clearTrial();
  await call('close');
  show('home');
}

function receive(data) {
  if (data.type === 'camera' && data.state !== 'OPEN') state.run++;
  if (data.type === 'ready') state.ready = data;
  if (data.type === 'camera') state.camera = `${data.state}${data.error ? ` erro ${data.error}` : ''}`;
  if (data.type === 'frame') onFrame(data);
  $('camera').textContent = `câmera ${state.camera} · modelo ${state.ready ? `${state.ready.firstReadMs} ms` : 'preparando'}`;
}

function onFrame(frame) {
  frame.run = state.run;
  state.frames.push(frame);
  if (state.frames.length > 6000) state.frames.shift();
  const recent = state.frames.slice(-30);
  const middle = (key) => fixed(median(recent.map((f) => f[key]).filter(Number.isFinite)));
  const all = recent.length > 1 ? ((recent.length - 1) * 1000) / (recent.at(-1).endMs - recent[0].endMs) : NaN;
  $('name').textContent = frame.quad ? frame.name || '(sem texto)' : 'procurando a carta';
  $('numbers').textContent =
    `${fixed(all, 1)} quadros/s · com leitura ${fixed(rate(recent, wasRead).fps, 1)}\n` +
    `cópia ${middle('copyMs')} · contorno ${middle('findMs')} · recorte ${middle('cropMs')} · texto ${middle('ocrMs')} · total ${middle('totalMs')} ms` +
    (frame.ocrError ? `\n${frame.ocrError}` : '');
  drawQuad(frame);
  measure(frame);
  state.last = frame;
}

/** A prévia preenche a tela pelo centro, na mesma proporção do quadro analisado. */
function drawQuad({ quad, width, height }) {
  const scale = Math.max(innerWidth / width, innerHeight / height);
  const dx = (innerWidth - width * scale) / 2;
  const dy = (innerHeight - height * scale) / 2;
  const points = [];
  for (let i = 0; i < (quad?.length ?? 0); i += 2) points.push(`${quad[i] * scale + dx},${quad[i + 1] * scale + dy}`);
  $('quad').setAttribute('points', points.join(' '));
}

function startTrial() {
  clearTrial();
  state.trial = { start: performance.now(), first: null, previous: null };
  state.trial.timer = setTimeout(() => finish(null), TIMEOUT_MS);
  $('trial').textContent = 'lendo...';
  $('still').hidden = true;
}

function clearTrial() {
  clearTimeout(state.trial?.timer);
  state.trial = null;
  $('still').hidden = false;
  $('right').hidden = $('wrong').hidden = true;
}

/** Só vale quadro capturado depois do toque, e o nome só fecha quando sai igual duas vezes seguidas. */
function measure(frame) {
  const trial = state.trial;
  if (!trial || trial.name !== undefined) return;
  const now = performance.now();
  if (now - frame.ageMs < trial.start) return;
  const read = letters(frame.name);
  const valid = read.length >= 3;
  if (valid && trial.first === null) trial.first = now - trial.start;
  if (valid && read === trial.previous) finish(frame.name, now - trial.start);
  trial.previous = read;
}

function finish(name, ms = null) {
  const trial = state.trial;
  clearTimeout(trial.timer);
  Object.assign(trial, { name, ms });
  if (name === null) {
    record(false);
    $('trial').textContent = `Não leu em ${TIMEOUT_MS / 1000} s. ${progress()}`;
    return;
  }
  $('trial').textContent = `Leu "${name}" em ${fixed(ms)} ms. O nome está certo?`;
  $('right').hidden = $('wrong').hidden = false;
}

function record(right) {
  const { name, first, ms } = state.trial;
  state.trials.push({ name, first, ms, right });
  clearTrial();
  $('trial').textContent = progress();
}

const progress = () => state.trials.length >= GOAL ? 'Pronto, 20 cartas. Toque em "Resultado".' : `${state.trials.length} de ${GOAL} cartas. Ponha a próxima e toque em "Carta parada".`;

function report() {
  const { device, ready, trials, frames } = state;
  const last = frames.at(-1) ?? {};
  const read = frames.filter((f) => f.name !== undefined);
  const searched = rate(frames, hasCard);
  const speed = rate(frames, wasRead);
  const stage = (key) => fixed(median(read.map((f) => f[key])), 1);
  // Carta não lida ou com nome errado conta como tempo infinito, para a mediana não esconder falha.
  const times = trials.map((t) => (t.right ? t.ms : Infinity));
  const middle = median(times);
  const lines = [
    'PROVA DO SCANNER',
    `${device.device} · Android ${device.android} · modelo ${device.mlkit}`,
    navigator.userAgent.match(/Chrome\/\S+/)?.[0] ?? '',
    `quadro ${last.width}x${last.height}`,
    `primeira leitura do modelo: ${ready?.firstReadMs} ms em ${ready?.attempts} tentativa(s)${ready?.error ? ` (${ready.error})` : ''}`,
    `quadros por segundo com busca do contorno, carta na mira: ${fixed(searched.fps, 1)} (${searched.count} quadros)`,
    `quadros por segundo com leitura do nome: ${fixed(speed.fps, 1)} (${speed.count} quadros)`,
    `mediana por etapa, ms: cópia ${stage('copyMs')}, contorno ${stage('findMs')}, recorte ${stage('cropMs')}, texto ${stage('ocrMs')}, total ${stage('totalMs')}`,
    `cartas: ${trials.length}, certas: ${trials.filter((t) => t.right).length}`,
    `mediana até o nome (duas leituras iguais): ${Number.isFinite(middle) ? `${fixed(middle)} ms` : 'mais da metade falhou'}`,
    `mediana até a primeira leitura, só cartas certas: ${fixed(median(trials.filter((t) => t.right).map((t) => t.first)))} ms`,
    '',
    ...trials.map((t, i) => `${i + 1}. ${t.right ? 'certa' : t.name === null ? 'não leu' : 'ERRADA'} | ${fixed(t.first)} | ${fixed(t.ms)} ms | ${t.name ?? ''}`),
  ];
  return lines.join('\n');
}

async function copy() {
  const text = $('text');
  try {
    await navigator.clipboard.writeText(text.value);
  } catch {
    text.select();
    document.execCommand('copy');
  }
  $('copy').textContent = 'Copiado';
}

$('open').onclick = open;
$('settings').onclick = () => call('open_app_settings');
$('still').onclick = startTrial;
$('right').onclick = () => record(true);
$('wrong').onclick = () => record(false);
$('close').onclick = () => history.back();
$('report').onclick = () => {
  clearTrial();
  $('text').value = report();
  $('copy').textContent = 'Copiar resultado';
  show('result');
};
$('copy').onclick = copy;
$('back').onclick = () => show('scanner');
addEventListener('popstate', close);

// Ao voltar dos ajustes do Android, a mensagem acompanha a permissão de agora.
document.addEventListener('visibilitychange', async () => {
  if (document.hidden || $('home').hidden) return;
  const { camera } = await call('check_permissions');
  explain(camera);
});
