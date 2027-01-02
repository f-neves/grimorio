// A câmera no Android: o catálogo baixado do site com um toque e o ensaio, na tela do aplicativo, e, na
// de medida, a permissão negada e dada, o APK com as redes, os quadros que chegam ao leitor, o giro, a
// pausa e a volta. O emulador precisa ter câmera traseira.
//
//   node tools/ci/app-camera.mjs <novo.apk> <pasta de saída>
//
// A câmera do emulador não mostra carta nenhuma: prova-se o caminho, e não a leitura. As cartas do
// ensaio são ditas à tela no lugar do leitor, com impressões que saem do índice de verdade.
import { sleep } from './chrome.mjs';
import * as device from './app-device.mjs';
import { decision } from './scan-page.mjs';

const { PACKAGE, adb, at, back, click, consoleErrors, pid, prove, run, shell, shot, start, stop, until } = device;
const [apk, out] = process.argv.slice(2);
const CAMERA = 'android.permission.CAMERA';

const state = () => run(`document.getElementById('state')?.textContent ?? ''`);
const press = (id) => click(id, `document.getElementById('${id}')`);
const says = (text) => until(`a tela não disse "${text}"`, async () => (await state()).includes(text), 30_000);
/** Quantos quadros o leitor já leu nesta medida. */
const frames = async () => Number((await run(`document.getElementById('numbers').innerText.match(/(\\d+) quadros/)?.[1] ?? '0'`)));
const isClear = () => run(`document.body.classList.contains('is-open')`);
/** Quem está com a câmera aberta, segundo o Android. */
const holds = () => shell('dumpsys media.camera').includes(`Client Package Name: ${PACKAGE}`);

async function measure() {
  // O atalho recarrega a página, e a tela de antes pode ser esta mesma.
  await run('window.isOld = true');
  shell(`am start -a ${PACKAGE}.MEASURE -n ${PACKAGE}/.MainActivity`);
  await until('a tela de medida não abriu', () => run(`!window.isOld && location.pathname === '/medida.html' && !!document.getElementById('start')`));
}
async function reads() {
  await says('Lendo');
  const before = await frames();
  await until('os quadros não chegam ao leitor', async () => (await frames()) > before + 3, 60_000);
}

/** Toda tabela do banco de verdade, linha por linha. O aplicativo precisa estar parado. */
function bank(name) {
  const db = device.copyDatabase(name);
  const tables = db.prepare("SELECT name FROM sqlite_schema WHERE type = 'table'").all();
  const all = tables.map(({ name }) => [name, JSON.stringify(db.prepare(`SELECT * FROM "${name}"`).all())]);
  db.close();
  return Object.fromEntries(all);
}
let before;
const title = () => run(`document.querySelector('.scan-title')?.textContent.trim() ?? ''`);
/** O toque que cai logo depois de o botão mudar não vale. */
async function tap(label) {
  await until(`não achei "${label}"`, () => run(`!!button('${label}')`));
  await sleep(600);
  await device.press(label);
}
/** A carta que fica em dúvida. É outra que a primeira: duas iguais seguidas perguntam se são a mesma. */
const DOUBTED = 'Cultivate';
/** As edições dela, do índice baixado. */
let offers;
/** A edição como a tela a escreve. */
const written = ({ printed_set, printed_number }) => `${printed_set.toUpperCase()} ${printed_number}`;
/** O que a tela diz da carta de agora. */
const told = () => run(`document.querySelector('.scan-told')?.textContent ?? ''`);
const copies = (count) => until(`a leva não tem ${count}`, () => run(`/^Leva · ${count}(?!\\d)/.test(document.querySelector('.scan-count')?.textContent ?? '')`));
const say = (event) => run(`window.say(${JSON.stringify(event)})`);
/** O caminho da pessoa até a câmera: a aba Menus, e nela Ler cartas. */
async function toReader() {
  const link = (path) => `[...document.querySelectorAll('a[href="${path}"]')].find((one) => one.getClientRects().length)`;
  await click('a aba dos menus', link('/menus'));
  await click('Ler cartas', link('/camera'));
  await until('a tela da câmera não abriu', () => run(`location.pathname === '/camera' && !!document.querySelector('.scan-page h2')`));
}
const indexSays = () => run(`document.getElementById('index').textContent`);

await prove(out, {
  'sem o índice, a câmera diz o que falta e não fica aberta': async () => {
    const answer = device.install(apk);
    if (!/Success/.test(answer)) throw new Error(answer);
    shell(`pm grant ${PACKAGE} ${CAMERA}`);
    await start();
    await measure();
    await until('a tela não disse que falta o índice', () => run(`/Falta o índice/.test(document.getElementById('index').textContent)`));
    await press('start');
    await says('Falta o índice');
    await until('a câmera ficou aberta', () => !holds());
    if (await isClear()) throw new Error('a página ficou transparente');
  },
  'com a permissão negada, a tela diz e não abre': async () => {
    await stop();
    shell(`pm revoke ${PACKAGE} ${CAMERA}`);
    shell(`pm set-permission-flags ${PACKAGE} ${CAMERA} user-fixed`);
    await start();
    await measure();
    await press('start');
    await until('a tela não falou da câmera', async () => /não deixou|bloqueada/.test(await state()), 30_000);
    if (holds()) throw new Error('a câmera abriu sem permissão');
    shell(`pm clear-permission-flags ${PACKAGE} ${CAMERA} user-fixed`);
  },
  'um toque baixa o catálogo, e a câmera abre com ele': async () => {
    await stop();
    shell(`pm grant ${PACKAGE} ${CAMERA}`);
    before = bank('antes');
    await start();
    // O número da abertura vem antes de o roteiro saber quem ouve o leitor.
    await run(`(() => { const all = __TAURI_INTERNALS__.callbacks; const set = all.set;
      all.set = (id, hear) => set.call(all, id, (raw) => { window.opening = raw?.message?.Opened ?? window.opening; return hear(raw); }); })()`);
    await toReader();
    await until('a tela não ofereceu o catálogo', () => run(`!!button('Baixar')`));
    if (holds()) throw new Error('a câmera abriu sem o catálogo');
    const from = Date.now();
    await tap('Baixar');
    await until('a câmera não abriu depois do catálogo', async () => (await title()) === 'Pronto para ler' && holds(), 180_000);
    return `${((Date.now() - from) / 1000).toFixed(1)} s do toque à câmera aberta`;
  },
  'no ensaio, a carta entra na leva, e outra fica para conferir sem parar a câmera': async () => {
    await until('a tela não diz que é ensaio', () => run(`/ensaio/i.test(document.querySelector('.scan-page').innerText)`));
    await tap('Iniciar');
    await until('a leitura não começou', () => run(`!!button('Pausar')`));
    // Com tudo respondido, só quem ouve o leitor continua registrado.
    await until('não sei quem ouve o leitor', () => run('__TAURI_INTERNALS__.callbacks.size === 1'));
    await run(`(() => { const all = __TAURI_INTERNALS__.callbacks; const [id, hear] = [...all].at(-1);
      let index = 0; const real = (raw) => hear('message' in raw ? { ...raw, index: index++ } : raw);
      // O leitor já pode ter dito algo: conta-se de onde a tela está.
      window.say = (...events) => events.forEach((message) => real({ message }));
      window.skip = () => { for (let at = 0; at < 500; at += 1) hear({ index: at, message: { Hint: null } }); index = 500; all.set(id, real); };
      window.skip(); })()`);
    const printings = async (name) => {
      const prints = await run(`__TAURI_INTERNALS__.invoke('camera_printings', { name: '${name}' })`);
      if (prints.length < 5) throw new Error(`o índice só tem ${prints.length} edições de ${name}`);
      return prints;
    };
    const prints = await printings('Sakura-Tribe Elder');
    // Três que se escrevem diferente na carta: a 211★ e a 211 a tela mostra iguais.
    const all = await printings(DOUBTED);
    offers = all.filter((print, at) => all.findIndex((one) => written(one) === written(print)) === at).slice(0, 3);
    if (offers.length !== 3) throw new Error(`${DOUBTED} só tem ${offers.length} edições que se distinguem`);
    await say({ Decision: { reading: 900001, decision: decision({ Enter: prints[0] }) } });
    await until('a carta não entrou', () => run(`document.querySelector('.scan-page').innerText.includes('✓ Entrou.')`), 20_000);
    // A marca chega depois de a carta entrar, e aparece nela.
    const mark = { set: prints[0].set, number: prints[0].number, sign: 'Certain', clue: 'Printed' };
    await say({ Proxy: { reading: 900001, mark } });
    await until('a carta não ficou marcada como proxy', () => run(`document.querySelector('.scan-page').innerText.includes('escrito na carta')`), 20_000);
    const waiting = () => run(`Number(document.querySelector('.scan-tocheck .scan-open').textContent)`);
    const had = await waiting();
    await say({ Decision: { reading: 900002, decision: decision({ AskPrint: { prints: offers, has_more: true } }) } });
    await until('a carta não ficou para conferir', async () => (await told()).includes('Ficou para conferir: falta a edição.'), 20_000);
    // O desenho do emulador também pode virar leitura sem nome: o contador sobe pelo menos um.
    if (!((await waiting()) > had)) throw new Error(`"Para conferir" não subiu de ${had}`);
    if (await run(`!!document.querySelector('.scan-question')`)) throw new Error('a pergunta subiu sobre a câmera');
    if (!(await run(`!!button('Pausar')`)) || !holds()) throw new Error('a dúvida parou a leitura');
    await copies(1);
    await shot('ensaio');
  },
  'em "Para conferir", um toque faz a carta entrar com a edição tocada': async () => {
    const asked = `[...document.querySelectorAll('.scan-list section')].filter((one) => one.querySelector('h2').textContent.startsWith('Falta a edição'))
      .flatMap((one) => [...one.querySelectorAll('.scan-check')]).filter((one) => one.querySelector('h3').textContent === '${DOUBTED}')`;
    await sleep(600);
    await click('Para conferir', `document.querySelector('.scan-tocheck')`);
    await until('"Para conferir" não abriu com a carta', () => run(`${asked}.length === 1`));
    const offered = await run(`${asked}[0].querySelectorAll('.scan-option').length`);
    if (offered !== 3) throw new Error(`a carta tem ${offered} opções, e não 3`);
    await shot('para-conferir');
    await sleep(600);
    // A segunda: a primeira poderia ser só o palpite.
    await click('a segunda opção', `${asked}[0].querySelectorAll('.scan-option')[1]`);
    await until('a carta respondida não saiu da lista', () => run(`${asked}.length === 0`));
    await tap('Voltar a ler');
    await copies(2);
    const code = written(offers[1]);
    await until(`a carta não entrou como ${code}`, async () => { const text = await told(); return text.includes('✓ Entrou.') && text.includes(`${code} ·`); }, 20_000);
    await until('a leitura não voltou', async () => holds() && (await run(`!!button('Pausar')`)));
    return code;
  },
  '"Ler de novo" tira a carta da leva, e a câmera segue lendo': async () => {
    // A leitura dita pelo roteiro não é do leitor: ele não a guarda, e diz para pôr a carta de novo.
    const answer = await run(`__TAURI_INTERNALS__.invoke('camera_reread', { reading: 900001, refused: ['chk', '239'] })`);
    if (answer.is_here !== false || answer.report !== '') throw new Error(`respondeu ${JSON.stringify(answer)}`);
    await tap('Ler de novo');
    await until('a tela não pediu a carta', async () => (await told()).includes('Mostre a carta de novo.'), 20_000);
    await copies(1);
    if (!holds()) throw new Error('a câmera fechou');
    if (!(await run(`!!button('Pausar')`))) throw new Error('a leitura parou');
  },
  'a imagem só se guarda das cartas em dúvida ou a pedido, fora da cópia do Android, e apaga': async () => {
    const ask = (command, args = {}) => run(`__TAURI_INTERNALS__.invoke('camera_${command}', ${JSON.stringify(args)})`);
    const folder = `/data/data/${PACKAGE}/no_backup/leituras`;
    const files = () => device.root(`ls ${folder} 2>/dev/null || true`).split('\n').filter(Boolean);
    // Parada, a tela não pede imagem nova no meio da conta.
    await tap('Pausar');
    await until('a leitura não parou', () => run(`!!button('Iniciar')`));
    await sleep(1_000);
    // O desenho do emulador pode ter virado leitura sem nome, que fica para conferir: a tela guarda a
    // imagem dela. De outra carta, nenhuma.
    const notes = files().filter((name) => name.endsWith('.json')).map((name) => JSON.parse(device.root(`cat ${folder}/${name}`)));
    const wrong = notes.filter((note) => note.why !== 'Doubt' || note.right);
    if (wrong.length) throw new Error(`guardou sem dúvida nem pedido: ${JSON.stringify(wrong)}`);
    const kept = await ask('kept_images');
    if (kept.corrected !== 0 || kept.doubts !== notes.length) throw new Error(`conta ${kept.corrected} e ${kept.doubts}, com ${notes.length} na pasta`);
    await ask('delete_images');
    if (files().length || (await ask('kept_images')).bytes !== 0) throw new Error('as da tela não se apagaram');
    const gate = () => run(`__TAURI_INTERNALS__.invoke('images_gate')`);
    if ((await gate()) !== 'Nothing') throw new Error(`sem imagem, o envio diz ${await gate()}`);
    // O desenho do emulador não é carta: as leituras dele servem, se vierem. O número é o do leitor.
    let reading = 0;
    const opening = await run('window.opening ?? 0');
    if (!(opening > 1e12)) throw new Error(`o leitor não disse o número da abertura: ${opening}`);
    for (let at = 1; at < 30 && !reading; at += 1) if ((await ask('keep_image', { opening, reading: at, why: 'Doubt', right: null })) === 'Saved') reading = at;
    const resume = async () => { await tap('Iniciar'); await until('a leitura não voltou', async () => holds() && (await run(`!!button('Pausar')`))); };
    if (!reading) { await resume(); return 'o emulador não deu leitura nenhuma: só se provou que nada se guarda sozinho'; }
    const names = files();
    if (names.length !== 2) throw new Error(`a pasta tem ${names.join(', ')}`);
    const image = names.find((name) => name.endsWith('.jpg'));
    const bytes = device.root(`od -An -tx1 -N3 ${folder}/${image}`).trim();
    if (bytes !== 'ff d8 ff') throw new Error(`a imagem começa com ${bytes}`);
    await ask('keep_image', { opening, reading, why: 'Corrected', right: { name: DOUBTED, print: null, lang: null, finish: null, is_proxy: false } });
    if (files().join() !== names.join()) throw new Error('a correção fez outra imagem');
    if (!device.root(`cat ${folder}/${image.replace('.jpg', '.json')}`).includes(DOUBTED)) throw new Error('a correção não ficou na nota');
    const { corrected, doubts, bytes: size, limit } = await ask('kept_images');
    if (corrected !== 1 || doubts !== 0 || !(size > 1000) || limit !== 100_000_000) throw new Error(`conta ${corrected} e ${doubts}, ${size} bytes, limite ${limit}`);
    // Sem código não sai nada, e sem Wi-Fi a tela sabe antes de o pedir.
    const wifi = await gate();
    if (!['Ready', 'NoWifi'].includes(wifi)) throw new Error(`com imagem, o envio diz ${wifi}`);
    const sent = await run(`__TAURI_INTERNALS__.invoke('images_send', { heard: '__CHANNEL__:' + __TAURI_INTERNALS__.transformCallback(() => {}) })`);
    if (sent.Failed !== 'NoCode') throw new Error(`sem código, o envio respondeu ${JSON.stringify(sent)}`);
    await run(`__TAURI_INTERNALS__.invoke('images_stop')`);
    if (wifi === 'Ready') {
      shell('svc wifi disable');
      await until('sem Wi-Fi, o envio diz que dá', async () => (await gate()) === 'NoWifi');
      shell('svc wifi enable');
      await until('o Wi-Fi não voltou', async () => (await gate()) === 'Ready', 60_000);
    }
    if (files().length !== 2) throw new Error('o envio mexeu na imagem');
    await ask('forget_image', { opening: opening - 1, reading });
    const late = await ask('keep_image', { opening: opening - 1, reading, why: 'Doubt', right: null });
    if (late !== 'NoFrame' || files().length !== 2) throw new Error(`o pedido de outra abertura mexeu na imagem: ${late}`);
    await ask('forget_image', { opening, reading });
    if (files().length) throw new Error('a esquecida ficou');
    await ask('keep_image', { opening, reading, why: 'Reread', right: null });
    const left = await ask('delete_images');
    if (left.corrected + left.doubts !== 0 || files().length) throw new Error('apagar deixou imagem');
    await resume();
    return `${notes.length} da tela; ${Math.round(size / 1000)} kB, e a câmera volta a ler; para o envio, ${wifi}`;
  },
  'a procura do código toma a câmera, sem perder a leva, e a devolve': async () => {
    // O ouvido da procura é do roteiro: a tela dela ainda não pede nada.
    const find = () => run(`(async () => { window.sought = []; let id; id = __TAURI_INTERNALS__.transformCallback((raw) => { if (raw.message !== undefined) window.sought.push(raw.message); });
      return __TAURI_INTERNALS__.invoke('camera_find', { area: { left: 0, top: 0, width: 300, height: 400 }, heard: '__CHANNEL__:' + id }); })()`);
    const sought = () => run('window.sought');
    const opening = await run('window.opening ?? 0');
    await tap('Pausar');
    await until('a leitura não parou', () => run(`!!button('Iniciar')`));
    await until('a câmera ficou aberta', () => !holds());
    const status = await find();
    if (status !== 'ready') throw new Error(`a procura respondeu ${status}`);
    await until('a procura não abriu a câmera', holds);
    // Passa do tempo sem quadro: se a procura não os recebe, ela para e o diz.
    await sleep(12_000);
    const heard = await sought();
    if (!holds() || heard.some((one) => one === 'Found' || one.Wrong || one.Stopped)) throw new Error(`a procura disse ${JSON.stringify(heard)}`);
    if (!heard.some((one) => one.Zoom)) throw new Error('a câmera da procura não contou o zoom');
    await run(`__TAURI_INTERNALS__.invoke('camera_find_stop')`);
    await until('desistir não soltou a câmera', () => !holds());
    await copies(1);
    // Por fora da tela: ela se crê em pausa, e o "Iniciar" dela só liga de novo a câmera aberta.
    await find();
    await until('a segunda procura não abriu a câmera', holds);
    shell('input keyevent KEYCODE_HOME');
    await until('o aplicativo atrás não soltou a câmera', () => !holds());
    shell(`am start -n ${PACKAGE}/.MainActivity`);
    await until('a procura não disse que parou', async () => (await sought()).some((one) => one.Stopped));
    if ((await run('window.opening ?? 0')) !== opening) throw new Error('a procura abriu outra leitura');
    return 'a câmera da procura recebe quadros, para a pedido e para com o aplicativo atrás';
  },
  'sair da câmera não recarrega a página nem deixa erro': async () => {
    await run('window.isSame = true');
    back();
    await until('a câmera ficou aberta', () => !holds());
    await until('o Voltar não saiu da câmera', async () => (await device.path()) !== '/camera');
    await sleep(3_000);
    if (!(await run('window.isSame === true'))) throw new Error('a página recarregou');
    // Nenhum erro se aceita aqui: o `prove` confere o console.
    await toReader();
    await until('a câmera não reabriu', async () => holds() && (await run(`!!button('Iniciar')`)));
    if (!(await run(`/^Leva · 1/.test(document.querySelector('.scan-count')?.textContent ?? '')`))) throw new Error('a leva do ensaio sumiu com o aplicativo aberto');
  },
  'o banco de verdade está como antes, e o ensaio some ao fechar': async () => {
    await stop();
    const after = bank('depois');
    const changed = Object.keys({ ...before, ...after }).filter((name) => before[name] !== after[name]);
    if (changed.length) throw new Error(`mudou no banco de verdade: ${changed.join(', ')}`);
    await start();
    await toReader();
    await until('a câmera não abriu', async () => (await title()) === 'Pronto para ler');
    if (!(await run(`/^Leva · 0/.test(document.querySelector('.scan-count')?.textContent ?? 'Leva · 0')`))) throw new Error('a leva do ensaio voltou');
    await stop();
    return `${Object.keys(after).length} tabelas iguais`;
  },
  'com o aplicativo fechado, o atalho abre a tela de medida, e os quadros chegam ao leitor': async () => {
    await stop();
    shell(`pm grant ${PACKAGE} ${CAMERA}`);
    shell(`am start -W -a ${PACKAGE}.MEASURE -n ${PACKAGE}/.MainActivity`);
    await device.launch();
    await until('o atalho não abriu a tela de medida', () => run(`location.pathname === '/medida.html' && !!document.getElementById('start')`));
    await until('a medida não achou o catálogo baixado', async () => /^Índice de [0-9]/.test(await indexSays()));
    await press('start');
    await reads();
    if (!holds()) throw new Error('o Android não vê a câmera aberta (o roteiro não mede nada)');
    // A imagem aparece atrás da página: a foto da tela fica para conferir.
    adb('shell', 'screencap -p /data/local/tmp/tela.png');
    adb('pull', '/data/local/tmp/tela.png', at('camera.png'));
  },
  'o foco mede o centro, o toque o leva a outro lugar, e ele volta': async () => {
    const lens = () => run(`__TAURI_INTERNALS__.invoke('camera_lens')`);
    // 4 é o contínuo de foto, e 1, o que procura uma vez e fica.
    const isFollowing = async () => { const now = await lens(); return now.is_centered === true && now.mode === 4; };
    await until('o foco não mede o centro', isFollowing);
    const touch = (part) => run(`(() => { const at = document.getElementById('place').getBoundingClientRect();
      return __TAURI_INTERNALS__.invoke('camera_focus', { left: at.left + at.width / 2, top: at.top + at.height * ${part} }); })()`);
    await touch(1.2);
    await sleep(1_000);
    if (!(await isFollowing())) throw new Error('o toque fora da imagem mudou o foco');
    await touch(0.3);
    await until('o toque não mudou o foco', async () => { const now = await lens(); return now.is_centered === false && now.mode === 1; }, 2_500);
    await until('o foco não voltou ao centro', isFollowing);
    await reads();
    const { zoom, diopters } = await lens();
    return `zoom ${zoom}, ${diopters} dioptrias`;
  },
  'o zoom muda com a câmera aberta, e a escolha fica para a próxima vez': async () => {
    const lens = () => run(`__TAURI_INTERNALS__.invoke('camera_lens')`);
    const ask = (zoom) => run(`__TAURI_INTERNALS__.invoke('camera_zoom', { zoom: ${zoom} })`);
    const isAt = (zoom) => async () => { const now = await lens(); return Math.abs(now.zoom - zoom) < 0.06 && Math.abs(now.zoom_asked - zoom) < 0.06 && now.is_centered === true; };
    const { zoom: start } = await lens();
    await ask(2);
    await until('o zoom de 2x não valeu', isAt(2));
    if (!holds()) throw new Error('a câmera fechou');
    await reads();
    await press('stop');
    await until('a medida não parou', () => run(`!document.getElementById('start').disabled`));
    await press('start');
    await reads();
    await until('a escolha não ficou guardada', isAt(2));
    await ask(start);
    await until('o zoom não voltou ao do começo', isAt(start));
    return `começa em ${start}x`;
  },
  'a lanterna acende, apaga na parada e não volta sozinha': async () => {
    const lit = async () => (await run(`__TAURI_INTERNALS__.invoke('camera_lens')`)).is_lit;
    const ask = (isOn) => run(`__TAURI_INTERNALS__.invoke('camera_torch', { is_on: ${isOn} })`);
    const has = await lit();
    // Sem lanterna na câmera, o pedido não faz nada nem falha.
    await ask(true);
    if (has === undefined) { await reads(); return 'esta câmera não tem lanterna: só se provou que o pedido não falha'; }
    await until('a lanterna não acendeu', lit);
    await reads();
    await ask(false);
    await until('a lanterna não apagou', async () => (await lit()) === false);
    await ask(true);
    await until('a lanterna não acendeu de novo', lit);
    await press('stop');
    await until('a câmera ficou aberta', () => !holds());
    await until('a medida não parou', () => run(`!document.getElementById('start').disabled`));
    await press('start');
    await reads();
    if (await lit()) throw new Error('a lanterna acendeu sozinha');
    return 'acende e apaga';
  },
  'o aviso de uma carta toca e vibra sem permissão nova nem erro': async () => {
    const ask = (what, sound, vibration) => run(`__TAURI_INTERNALS__.invoke('camera_signal', { what: '${what}', has_sound: ${sound}, has_vibration: ${vibration} })`);
    /** As faixas de som deste aplicativo que o Android conhece. */
    const tones = () => (shell('dumpsys audio').match(/type:\S*(ToneGenerator|TONE)\S*/gi) ?? []).length;
    for (const what of ['Entered', 'ToCheck']) { await ask(what, true, true); await sleep(600); }
    const heard = tones();
    await ask('Entered', false, false);
    if (/android\.permission\.VIBRATE/.test(shell(`dumpsys package ${PACKAGE}`))) throw new Error('o aplicativo pede a permissão de vibrar');
    await reads();
    return `${heard} faixas de som no Android`;
  },
  'girar não para a leitura': async () => {
    const own = pid();
    shell('settings put system accelerometer_rotation 0');
    try {
      // O 3 é o outro lado deitado: dele para o 1, a página não muda de tamanho.
      for (const side of [1, 3, 0]) {
        shell(`settings put system user_rotation ${side}`);
        await sleep(2_000);
        await reads();
        if (!(await run(`__TAURI_INTERNALS__.invoke('camera_lens')`)).is_centered) throw new Error('o foco saiu do centro ao girar');
      }
    } finally {
      shell('settings put system user_rotation 0');
    }
    if (pid() !== own) throw new Error('o aplicativo reabriu');
  },
  'sair da frente solta a câmera, e na volta ela lê de novo': async () => {
    shell('input keyevent HOME');
    await until('a câmera ficou aberta com o aplicativo atrás', () => !holds());
    await measure();
    await press('start');
    await reads();
  },
  'sair da frente enquanto a câmera abre não a deixa ligada': async () => {
    await press('stop');
    await until('a medida não parou', () => run(`!document.getElementById('start').disabled`));
    await press('start');
    shell('input keyevent HOME');
    await sleep(4_000);
    if (holds()) throw new Error('a câmera ficou aberta com o aplicativo atrás');
    await device.launch();
    await says('Parado');
    await sleep(3_000);
    if (holds()) throw new Error('a câmera abriu sozinha na volta');
    await press('start');
    await reads();
  },
  'parar fecha a câmera e a página volta a ser opaca': async () => {
    await press('stop');
    await until('a câmera ficou aberta', () => !holds());
    if (await isClear()) throw new Error('a página ficou transparente');
    await shot('parada');
  },
  'o Voltar com a câmera aberta sai da tela e solta a câmera': async () => {
    // Pelo atalho com o aplicativo fechado não há tela antes desta, e o Voltar sairia dele.
    await stop();
    await start();
    await measure();
    await press('start');
    await reads();
    back();
    await until('a câmera ficou aberta', () => !holds());
    if (!pid()) throw new Error('o aplicativo fechou');
    // A página seguinte abre e lê o banco.
    await until('a página seguinte não ficou pronta', async () => (await device.path()) !== '/medida.html' && (await device.isReady()));
    await click('a aba Coleção', `document.querySelector('.tabs a[href="/colecao"]')`);
    await until('a Coleção não leu o banco', async () => (await device.path()) === '/colecao' && (await device.isReady()));
    await sleep(1_000);
    // O que a câmera já tinha mandado à tela de medida pode cair nesta página antes de o Tauri existir
    // nela. Conferido acima que ela funciona, só este erro, inteiro, se aceita. Vale só para a tela de
    // medida, que troca de página: na do aplicativo, sair não recarrega.
    const isLate = (error) => error.includes("Cannot read properties of undefined (reading 'runCallback')");
    const others = consoleErrors.filter((error) => !isLate(error));
    const count = consoleErrors.length - others.length;
    consoleErrors.splice(0, consoleErrors.length, ...others);
    return `${count} mensagens da câmera chegaram depois da troca de página`;
  },
});
