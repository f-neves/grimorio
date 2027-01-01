// A coleção na tela do Android: um backup inventado, de 6 mil linhas ou das que se pedir, entra pela tela, e a lista é
// conferida contra o arquivo, até a última linha, com a letra do Android em três tamanhos, com a
// lista em movimento, girando o aparelho e voltando de segundo plano. Depois as marcas da linha a
// 360 px, e as fichas das cartas chegando aos poucos com a lista e a carta ampliada abertas.
//
// O modo avião fica ligado do começo ao fim. As fichas vêm de uma rede de mentira: a depuração do
// WebView segura os pedidos ao Scryfall antes de eles saírem, e quem responde é este roteiro.
//
//   node tools/ci/app-collection.mjs <novo.apk> <pasta de saída> [linhas]
//
// Os toques são dedos do Android (`input`), e não eventos na página.
import { readFileSync } from 'node:fs';
import { DatabaseSync } from 'node:sqlite';
import { sleep } from './chrome.mjs';
import * as device from './app-device.mjs';
import * as files from './app-files.mjs';

const { apart, back, click, dialogs, offline, pid, press, prove, run, shell, shot, start, stop, until } = device;
const [apk, out, lines] = process.argv.slice(2);
const FILE = 'ensaio-colecao.db';
/**
 * Com mais do que as 5 mil que o banco manda de uma vez, a lista vem em partes e pode chegar velha:
 * é o que se força aqui, com uma escrita no meio. Com até 5 mil não há como forçar, e só se vê a
 * lista se refazer se a tela a relê sozinha enquanto as fichas chegam.
 */
const LINES = Number(lines || 6_000);
const CAN_AGE = LINES > 5_000;
const DISTINCT = LINES - 200;
/** O tipo de cada carta inventada, e o trecho dela na lista, na ordem da tela. */
const TYPES = [
  ['Criaturas', 'Creature \u2014 Elf'], ['Planeswalkers', 'Legendary Planeswalker \u2014 Jace'], ['Batalhas', 'Battle \u2014 Siege'],
  ['Mágicas instantâneas', 'Instant'], ['Feitiços', 'Sorcery'], ['Artefatos', 'Artifact'], ['Encantamentos', 'Enchantment'], ['Terrenos', 'Land'],
];
const OTHERS = 'Outros';
const UNSURE = 'Podem servir ao filtro, mas faltam dados delas';
/** O id de uma carta, a partir do lugar dela no arquivo, e o caminho de volta. */
const idOf = (i) => `${String(i).padStart(8, '0')}-0000-4000-8000-000000000000`;
const placeOf = (id) => Number(id.slice(0, 8));
/** As últimas 200 repetem o nome das primeiras, noutro local. */
const numberOf = (i) => (i > DISTINCT ? i - DISTINCT : i);
const isMarked = (i) => i % 500 === 251;
/** O nome de cada carta do arquivo, pelo lugar nele. */
const names = new Map();
const PLACES = ['Caixa azul', 'Fichário', 'Caixa de troca com um nome bem comprido, que não cabe na linha'];

// --- O arquivo ---

function makeFile() {
  const db = new DatabaseSync(files.local(FILE));
  db.exec(readFileSync(new URL('../../crates/grimorio-store/tests/backup-antigo/esquema.sql', import.meta.url), 'utf8'));
  db.exec(`PRAGMA user_version = 31;
    INSERT INTO decks (id, name, created_at) VALUES (1, 'Azul', 2);
    INSERT INTO deck_cards (deck_id, name, scryfall_id, quantity, added_at) VALUES (1, 'Opt', NULL, 1, 5);`);
  PLACES.forEach((name, at) => db.prepare('INSERT INTO locations (id, name, created_at, sort_order) VALUES (?, ?, 1, ?)').run(at + 1, name, at));
  const add = db.prepare(`INSERT INTO collection
    (name, match_key, scryfall_id, set_code, collector_number, finish, condition, quantity, location_id, proxy, for_trade, tags, tags_src, added_at)
    VALUES (?, ?, ?, 'tst', ?, ?, ?, ?, ?, ?, ?, ?, 'manual', 5)`);
  db.exec('BEGIN');
  for (let i = 1; i <= LINES; i += 1) {
    const n = numberOf(i);
    const end = [n % 7 ? '' : ' de nome muito comprido, que não cabe na largura da tela de um celular', n % 11 ? '' : ' Ágil Çãõ gjpq'].join('');
    const name = `Carta ${String(n).padStart(5, '0')}${isMarked(i) ? ' marcada' : ''}${end}`;
    names.set(i, name);
    const at = i > DISTINCT ? (n + 1) % 4 : n % 4;
    const isKnown = i % 25 > 0;
    if (isMarked(i)) {
      // Tudo o que uma linha pode ter, no local de nome comprido. Metade com Foil, metade com Etched.
      add.run(name, name.toLowerCase(), idOf(i), String(i), i % 1000 === 251 ? 'foil' : 'etched', 'DMG', i === 251 ? 120 : 3, 3, 1, 1, '["ramp","draw","removal","combo"]');
      continue;
    }
    add.run(name, name.toLowerCase(), isKnown ? idOf(i) : null, isKnown ? String(i) : null,
      i % 9 ? 'nonfoil' : 'foil', i % 13 ? 'NM' : 'SP', 1 + (i % 4), at || null, i % 50 ? 0 : 1, i % 17 ? 0 : 1, i % 3 ? null : '["ramp","draw","removal","combo"]');
  }
  db.exec('COMMIT');
  db.close();
}
const grouped = (count) => String(count).replace(/\B(?=(\d{3})+$)/g, '.');
const counted = (count, one, many) => `${grouped(count)} ${count === 1 ? one : many}`;
/** O que o arquivo tem num lugar: os números, como a tela os escreve, e os nomes na ordem. */
function facts(where) {
  const db = new DatabaseSync(files.local(FILE));
  const get = (sql) => db.prepare(`SELECT ${sql} AS n FROM collection WHERE ${where}`).get().n ?? 0;
  const [copies, proxies] = [get('sum(quantity * (proxy = 0))'), get('sum(quantity * proxy)')];
  const cards = get('count(DISTINCT CASE WHEN proxy = 0 THEN name END)');
  const pending = get('sum(scryfall_id IS NULL)');
  const rows = db.prepare(`SELECT name FROM collection WHERE ${where} ORDER BY name`).all();
  db.close();
  return {
    totals: counted(copies, 'carta', 'cartas') + (proxies ? ` · ${counted(proxies, 'proxy', 'proxies')}` : ''),
    different: counted(cards, 'carta diferente', 'cartas diferentes'),
    pending: counted(pending, 'item sem edição definida', 'itens sem edição definida'),
    copies: copies + proxies,
    names: rows.map(({ name }) => name),
    quantity: copies + proxies,
  };
}

/** Os trechos da coleção inteira, com todas as fichas: o título, os números e os nomes na ordem. */
function sections() {
  const type = `CASE WHEN scryfall_id IS NULL THEN -1 ELSE CAST(substr(name, 7, 5) AS INTEGER) % ${TYPES.length} END`;
  const all = TYPES.map(([title], at) => ({ title, ...facts(`${type} = ${at}`) }));
  const parts = [...all, { title: OTHERS, ...facts(`${type} = -1`) }];
  // A coleção mostra o nome impresso, que fica no lugar dele: "Zzz" vem depois de toda "Carta".
  if (net.named) {
    const { names: mine } = parts[numberOf(net.named.i) % TYPES.length];
    mine.splice(mine.indexOf(names.get(net.named.i)), 1);
    mine.push(net.named.name);
  }
  return parts;
}

// --- A rede de mentira ---

/** As cartas de que a ficha já foi mandada, pelo lugar no arquivo. */
const answered = new Set();
/** O que a rede de mentira viu, e como ela responde: `pace` é a espera de cada lote, em ms, e `named`, a carta que vem com nome impresso. */
const net = { pace: 0, batches: 0, printed: null, named: null, unknown: [], strays: new Set() };
const HEADERS = { 'access-control-allow-origin': '*', 'access-control-allow-headers': '*', 'access-control-allow-methods': '*' };

function cardOf(i) {
  const n = numberOf(i);
  if (net.printed) net.named = { i, name: net.printed };
  net.printed = null;
  const printed = net.named?.i === i ? { lang: 'pt', printed_name: net.named.name } : { lang: 'en' };
  return {
    object: 'card', id: idOf(i), oracle_id: `${String(n).padStart(8, '0')}-0000-4000-9000-000000000000`, name: names.get(i), ...printed,
    layout: 'normal', set: 'tst', set_name: 'Ensaio', collector_number: String(i), released_at: '2026-01-01',
    finishes: ['nonfoil', 'foil', 'etched'], games: ['paper'], cmc: n % 7, type_line: TYPES[n % TYPES.length][1],
    oracle_text: 'Texto inventado.', mana_cost: '{1}{U}', colors: ['U'], color_identity: ['U'], image_uris: {},
  };
}
/** Uma imagem que diz de que carta é. */
const picture = (i) => `<svg xmlns="http://www.w3.org/2000/svg" width="488" height="680"><rect width="488" height="680" fill="hsl(${(i * 47) % 360} 60% 35%)"/><text x="244" y="360" font-size="110" fill="#fff" text-anchor="middle">${i}</text></svg>`;

async function answer({ requestId, request }) {
  const reply = (status, type, body) => device.send('Fetch.fulfillRequest', {
    requestId, responseCode: status, body: Buffer.from(body).toString('base64'),
    responseHeaders: Object.entries({ ...HEADERS, 'content-type': type }).map(([name, value]) => ({ name, value })),
  });
  if (request.method === 'OPTIONS') return reply(204, 'text/plain', '');
  const image = /^https:\/\/cards\.scryfall\.io\/(\w+)\/front\/.\/.\/(.+)\.jpg/.exec(request.url);
  if (image) {
    const i = placeOf(image[2]);
    if (!answered.has(i)) net.strays.add(`${image[1]} da ${i}`);
    return reply(200, 'image/svg+xml', picture(i));
  }
  if (!request.url.endsWith('/cards/collection') || !request.postData) {
    net.unknown.push(`${request.method} ${request.url}`);
    return reply(404, 'application/json', '{"object":"error","status":404}');
  }
  await sleep(net.pace);
  const asked = JSON.parse(request.postData).identifiers.map(({ id }) => placeOf(id));
  const body = { object: 'list', data: asked.map(cardOf), not_found: [], has_more: false };
  asked.forEach((i) => answered.add(i));
  net.batches += 1;
  return reply(200, 'application/json', JSON.stringify(body));
}
device.listeners.add(({ method, params }) => {
  // Fechado o aplicativo, o pedido que ficou não é de ninguém.
  if (method === 'Fetch.requestPaused') answer(params).catch((error) => console.log(`  rede de mentira: ${error.message}`));
});
/** Abre o aplicativo com a rede de mentira no lugar do Scryfall. */
async function startFed(pace) {
  Object.assign(net, { pace, batches: 0 });
  await stop();
  await device.launch();
  await device.send('Fetch.enable', { patterns: [{ urlPattern: 'https://api.scryfall.com/*' }, { urlPattern: 'https://cards.scryfall.io/*' }] });
  await until('a tela Decks não apareceu', async () => (await device.isReady()) && (await device.path()) === '/');
}
/**
 * Abre a coleção inteira com as fichas chegando. O banco muda sem parar: uma linha recebe a
 * quantidade que já tem, por quatro pedidos que se revezam. Assim há sempre uma escrita entre as
 * partes de uma leitura, ela chega velha, e a tela relê no meio das fichas.
 */
async function openBusy() {
  await startFed(2_500);
  await openCollection();
  await openPlace('/colecao/todas');
  if (CAN_AGE) {
    await run(`(() => {
      const line = document.querySelector('.line');
      const quantity = Number(line.querySelector('.card-quantity').textContent);
      const call = JSON.stringify({ Collection: { set_quantity: { card: line.dataset.key, quantity } } });
      window.writes = 0;
      const write = async () => {
        for (;;) {
          const answer = await __TAURI_INTERNALS__.invoke('store_call', { call });
          if (!('Ok' in JSON.parse(answer))) throw new Error('a escrita de ensaio falhou: ' + answer);
          writes += 1;
          await new Promise((ok) => setTimeout(ok, 20));
        }
      };
      for (let at = 0; at < 4; at += 1) write();
    })()`);
    await until('a escrita de ensaio não andou', () => run('writes > 8'), 20_000);
    back();
    await until('os locais não voltaram', () => run(`!!document.querySelector('a.deck-link[href="/colecao/todas"]')`), 30_000);
    await openPlace('/colecao/todas');
  }
  if (reached() > DISTINCT - 1_500) throw new device.Unproven('as fichas acabaram antes da hora');
  await until('nenhum pedido chegou à rede de mentira', () => net.batches > 0, 60_000);
}
/** Quantas cópias ainda estão sem ficha, pelo que já foi mandado. */
function lacking() {
  const db = new DatabaseSync(files.local(FILE), { readOnly: true });
  const rows = db.prepare('SELECT scryfall_id AS id, quantity FROM collection').all();
  db.close();
  return rows.filter(({ id }) => !id || !answered.has(placeOf(id))).reduce((sum, { quantity }) => sum + quantity, 0);
}
/** A última carta mandada, das que têm nome só delas. Os lotes vêm na ordem do arquivo. */
const reached = () => Math.max(0, ...[...answered].filter((i) => i <= DISTINCT));

// --- A tela ---

const text = (find) => run(`document.querySelector(${JSON.stringify(find)})?.innerText.replace(/\\s+/g, ' ').trim() ?? ''`);
function same(what, found, expected) {
  if (found !== expected) throw new Error(`${what}: a tela diz "${found}", e o arquivo dá "${expected}"`);
}
async function openCollection() {
  await click('a aba Coleção', `document.querySelector('.tabs a[href="/colecao"]')`);
  await until('os locais não apareceram', () => run(`!!document.querySelector('a.deck-link[href="/colecao/todas"]')`), 30_000);
}
async function openPlace(address) {
  await click(address, `document.querySelector('a.deck-link[href="${address}"]')`);
  await until('nenhuma linha apareceu', () => run(`!!document.querySelector('.line')`), 60_000);
  await install();
}
/** O que a página precisa para olhar as linhas. */
const install = () => run(`(() => {
  window.frame = () => new Promise((ok) => requestAnimationFrame(ok));
  // As linhas na página: o lugar, o nome, e o que há de errado com a altura delas.
  window.lines = () => {
    const wrong = [];
    const rows = [...document.querySelectorAll('.lines .line')].map((row) => {
      const { top, bottom } = row.getBoundingClientRect();
      return { row, top, bottom, list: row.closest('[data-list]').dataset.list, place: Number(row.ariaPosInSet), name: row.querySelector('.card-name').textContent };
    }).sort((a, b) => a.top - b.top);
    rows.forEach(({ row, top, bottom, name, place, list }, at) => {
      const next = rows[at + 1];
      if (next && next.top < bottom - 0.5) wrong.push(name + ': a seguinte começa ' + (bottom - next.top).toFixed(1) + ' px antes do fim dela');
      if (next && next.list === list && next.place === place + 1 && next.top > bottom + 0.5) wrong.push(name + ': buraco de ' + (next.top - bottom).toFixed(1) + ' px embaixo');
      const button = row.querySelector('.card-open');
      const box = button.getBoundingClientRect();
      if (box.bottom > bottom + 0.5) wrong.push(name + ': o botão passa da linha');
      if (button.scrollHeight > button.clientHeight + 1) wrong.push(name + ': o conteúdo tem ' + button.scrollHeight + ' px, e o botão ' + button.clientHeight);
      let end = box.top;
      for (const part of row.querySelectorAll('.card-name, .card-meta, .line-tags')) {
        const { top, bottom } = part.getBoundingClientRect();
        if (top < end - 0.5) wrong.push(name + ': "' + part.className + '" em cima do texto anterior');
        if (bottom > box.bottom + 0.5 || top < box.top - 0.5) wrong.push(name + ': "' + part.className + '" fora do botão');
        if (part.scrollHeight > part.clientHeight + 1) wrong.push(name + ': "' + part.className + '" cortado, ' + part.scrollHeight + ' px em ' + part.clientHeight);
        end = bottom;
      }
    });
    return { rows, wrong };
  };
  // As marcas que não estão inteiras à vista. A reticência também tapa um pedaço do que cabe.
  window.hidden = (row) => [...row.querySelectorAll('.card-finish')].flatMap((mark) => {
    const name = mark.textContent;
    const [box, more] = mark.getClientRects();
    if (!box || more || box.width < 1) return [name + ' partida ou sem tamanho'];
    for (let around = mark.parentElement; around !== row.parentElement; around = around.parentElement) {
      const { overflowX, textOverflow, fontSize } = getComputedStyle(around);
      const edge = around.getBoundingClientRect();
      const dots = overflowX !== 'visible' && textOverflow === 'ellipsis' && around.scrollWidth > around.clientWidth ? parseFloat(fontSize) : 0;
      if (box.left < edge.left - 0.5 || box.right > edge.right - dots + 0.5 || box.top < edge.top - 0.5 || box.bottom > edge.bottom + 0.5)
        return [name + ' passa de "' + around.className + '"'];
    }
    const isCovered = [box.left + 1, (box.left + box.right) / 2, box.right - 1].some((x) => document.elementFromPoint(x, (box.top + box.bottom) / 2) !== mark);
    return isCovered ? [name + ' coberta'] : [];
  });
  window.headings = () => [...document.querySelectorAll('.deck-cards h2')].map((title) => title.textContent.replace(/\\s+/g, ' ').trim());
  // Segue a linha que está sob o cabeçalho, quadro a quadro, depois de cada um ser pintado.
  window.follow = () => {
    const line = document.elementFromPoint(innerWidth / 2, 110).closest('.line');
    const { key } = line.dataset;
    const top = line.getBoundingClientRect().top;
    const begin = performance.now();
    const track = window.track = { name: line.querySelector('.card-name').textContent, isOn: true, off: 0, longest: 0, moved: 0, states: [], lists: [] };
    let since = null;
    const { port1, port2 } = new MessageChannel();
    port1.onmessage = () => {
      const now = performance.now();
      const row = document.querySelector('[data-key="' + key + '"]');
      const away = row ? Math.abs(row.getBoundingClientRect().top - top) : Infinity;
      if (away > 1) {
        since ??= now;
        track.off += 1;
        track.moved = Math.max(track.moved, away === Infinity ? 99999 : Math.round(away));
        track.longest = Math.max(track.longest, Math.round(now - since));
      } else since = null;
      const list = row?.closest('[data-list]').dataset.list;
      if (list && track.lists.at(-1) !== list) track.lists.push(list);
      const titles = headings();
      if (track.states.at(-1)?.titles.join() !== titles.join()) track.states.push({ ms: Math.round(now - begin), titles });
      if (track.isOn) requestAnimationFrame(() => port2.postMessage(0));
    };
    port2.postMessage(0);
    return track.name;
  };
  window.seen ??= {};
  // Desce a lista, uma janela por vez, durante alguns segundos. Diz se chegou ao fim.
  window.walk = async () => {
    const page = document.scrollingElement;
    const stop = performance.now() + 15_000;
    for (;;) {
      await frame(); await frame();
      const { rows, wrong } = lines();
      if (wrong.length) return { wrong: wrong.slice(0, 5) };
      for (const { place, list, name, row } of rows) seen[list + ' ' + place] = [name, Number(row.querySelector('.card-quantity').textContent)];
      if (page.scrollTop + innerHeight >= page.scrollHeight - 1) return { isDone: true };
      if (performance.now() > stop) return {};
      page.scrollTo({ top: page.scrollTop + innerHeight * 1.5, behavior: 'instant' });
    }
  };
})()`);
/** Percorre a lista inteira e compara com o arquivo. */
const walkAll = (names, copies) => walkSections([{ title: OTHERS, names }], copies);
async function walkSections(parts, copies) {
  await run('(window.seen = {}, document.scrollingElement.scrollTo({ top: 0, behavior: "instant" }), true)');
  let step = {};
  while (!step.isDone) {
    step = await run('await walk()');
    if (step.wrong) throw new Error(`linhas erradas: ${step.wrong.join('; ')}`);
  }
  const seen = await run('seen');
  for (const { title, names } of parts) {
    const at = names.findIndex((name, at) => seen[`${title} ${at + 1}`]?.[0] !== name);
    if (at >= 0) throw new Error(`em "${title}", o lugar ${at + 1} devia ser "${names[at]}", e é "${seen[`${title} ${at + 1}`]?.[0] ?? 'nada'}"`);
  }
  const names = parts.flatMap((part) => part.names);
  const found = Object.values(seen);
  if (found.length !== names.length) throw new Error(`a lista tem ${found.length} linhas, e o arquivo ${names.length}`);
  same('a soma das cópias das linhas', found.reduce((sum, [, count]) => sum + count, 0), copies);
  // A última linha inteira na tela.
  const last = await run(`(({ rows }) => ({ name: rows.at(-1).name, bottom: rows.at(-1).bottom, window: innerHeight }))(lines())`);
  if (last.name !== names.at(-1) || last.bottom > last.window + 1) throw new Error(`no fim, a última é "${last.name}", até ${last.bottom} de ${last.window}`);
}
const middle = () => run(`(() => { const page = document.scrollingElement; page.scrollTo({ top: page.scrollHeight / 2, behavior: 'instant' }); })()`);
/** O que está na tela, com a lista parada. */
async function settled() {
  let last = '';
  await until('a lista não parou', async () => {
    const now = await run('Math.round(document.scrollingElement.scrollTop)');
    const isStill = now === last;
    last = now;
    if (!isStill) await sleep(300);
    return isStill;
  }, 20_000);
  return run(`(() => {
    const { rows, wrong } = lines();
    const [first] = rows.filter(({ top }) => top >= 110);
    return { wrong, first: first?.name, place: first?.place, at: Math.round(first?.top ?? 0), scroll: Math.round(document.scrollingElement.scrollTop), window: innerWidth + 'x' + innerHeight };
  })()`);
}
async function whole(what) {
  const now = await settled();
  if (now.wrong.length) throw new Error(`${what}: ${now.wrong.slice(0, 5).join('; ')}`);
  if (!now.first) throw new Error(`${what}: nenhuma linha na tela`);
  return now;
}
async function closeCard() {
  back();
  await until('a carta não fechou', async () => (await dialogs()) === 0, 10_000);
}

const everything = () => facts('1');

const height = () => Number(/(\d+)x(\d+)/.exec(shell('wm size'))[2]);
const width = () => Number(/(\d+)x(\d+)/.exec(shell('wm size'))[1]);
/** A soma dos números de um título de trecho. */
const sum = (title) => (title.match(/\d[\d.]*/g) ?? []).reduce((all, part) => all + Number(part.replaceAll('.', '')), 0);
const heading = async (title) => (await run('headings()')).find((text) => text.startsWith(title)) ?? '';
/** Rola até a carta de número `n` ficar no alto da tela, no trecho dado, onde os nomes vão em ordem. */
async function seek(title, n) {
  await run(`(() => { const list = document.querySelector('[data-list="${title}"]'); scrollBy({ top: list.getBoundingClientRect().top - 150, behavior: 'instant' }); })()`);
  for (let lap = 0; lap < 20; lap += 1) {
    await settled();
    const by = await run(`(() => {
      const rows = lines().rows.filter(({ list, top }) => list === '${title}' && top >= 110);
      if (!rows.length) return null;
      const by = ${n} - Number(/Carta (\\d+)/.exec(rows[0].name)[1]);
      if (Math.abs(by) > 3) scrollBy({ top: by * (rows[0].bottom - rows[0].top), behavior: 'instant' });
      return by;
    })()`);
    if (by !== null && Math.abs(by) <= 3) return;
  }
  throw new device.Unproven(`não cheguei à carta ${n} em "${title}"`);
}
/** Abre, com o dedo, uma carta cuja ficha ainda não veio. Diz o nome e o lugar dela no arquivo. */
async function openLacking(title, ahead) {
  await seek(title, reached() + ahead);
  for (const y of [0.45, 0.6, 0.7]) {
    shell(`input tap ${Math.round(width() / 2)} ${Math.round(height() * y)}`);
    await until('o toque não abriu a carta', async () => (await dialogs()) === 1, 10_000);
    const name = await run(`document.querySelector('dialog[open]').ariaLabel`);
    const i = Number(/Carta (\d+)/.exec(name)?.[1]);
    if (i > 200 && i % 25 && !answered.has(i)) return { name, i };
    await closeCard();
    await settled();
  }
  throw new device.Unproven('as cartas tocadas já tinham ficha, ou não têm edição');
}
/** Fica com a carta aberta até a ficha dela chegar e a lista atrás se refazer com ela. */
async function keepOpen({ name, i }, title) {
  let wanted = null;
  const begin = Date.now();
  for (;;) {
    const [now, open] = await run(`[document.querySelector('dialog[open]')?.ariaLabel ?? null, document.querySelectorAll('dialog[open]').length]`);
    const after = `${((Date.now() - begin) / 1000).toFixed(1)} s depois`;
    if (open !== 1) throw new Error(`a carta "${name}" fechou sozinha, ${after}`);
    if (now !== name) throw new Error(`a carta aberta era "${name}" e virou "${now}", ${after}, com ${answered.has(i) ? 'a ficha dela já mandada' : 'a ficha dela por vir'}`);
    if (wanted === null && answered.has(i)) wanted = lacking();
    if (wanted !== null && sum(await heading(title)) <= wanted) break;
    if (Date.now() - begin > 120_000) throw new device.Unproven(`a lista não se releu em 120 s com "${name}" aberta (${net.batches} lotes)`);
    await sleep(150);
  }
  // A releitura troca a ordem embaixo da janela: um instante a mais, para o que vier depois.
  await sleep(1_500);
  const later = await run(`document.querySelector('dialog[open]')?.ariaLabel ?? 'nenhuma'`);
  if (later !== name) throw new Error(`a carta aberta era "${name}" e virou "${later}" quando a lista se refez`);
  await until('a imagem da carta aberta não é a dela', () => run(`[...document.querySelectorAll('dialog[open] .card-frame[aria-hidden=false] img')].some((image) => image.src.includes('${idOf(i)}') && image.naturalWidth > 0)`), 15_000);
  return ((Date.now() - begin) / 1000).toFixed(0);
}
async function search(words) {
  await run(`(() => { const field = document.querySelector('input[type=search]'); field.value = ${JSON.stringify(words)}; field.dispatchEvent(new Event('input', { bubbles: true })); })()`);
}

await prove(out, apart({
  [`o arquivo de ${LINES} linhas entra pela tela`]: offline(async () => {
    makeFile();
    const answer = device.install(apk);
    if (!/Success/.test(answer)) throw new Error(answer);
    // O modo avião fica até o fim: as edições são inventadas, e o Scryfall não as conhece.
    await device.airplane(true);
    await files.push(FILE);
    files.scan();
    await start();
    await files.bring();
    await files.choose(FILE);
    const { why, text: said } = await files.outcome();
    if (why) throw new Error(why);
    await click('"Só a coleção"', `[...document.querySelectorAll('dialog[open] .backup-choice')].find((choice) => choice.innerText.trim() === 'Só a coleção')`);
    const label = `Trazer ${grouped(everything().copies)} cartas da coleção`;
    await press(label);
    await until('a tela não terminou', () => run(`!!button('Trazer outro')`), 120_000);
    await shot('resumo');
    await stop();
    return said.split('\n')[0];
  }),
  'os totais dos locais e das listas são os do arquivo': offline(async () => {
    await start();
    await openCollection();
    const all = everything();
    same('o alto da tela', await text('.deck-hint'), `${all.totals} · ${all.different}`);
    same('o botão das sem edição', await text('a.chip'), all.pending);
    await shot('locais');
    const said = [];
    const tiles = await run(`[...document.querySelectorAll('.deck-tile')].map((tile) => ({ name: tile.querySelector('.deck-name').textContent, numbers: tile.querySelector('.deck-numbers').textContent, address: tile.querySelector('a').getAttribute('href') }))`);
    const wanted = [['Toda a coleção', '1'], ['Sem local', 'location_id IS NULL'], ...PLACES.map((name, at) => [name, `location_id = ${at + 1}`])];
    same('os locais', tiles.map(({ name }) => name).join(' | '), wanted.map(([name]) => name).join(' | '));
    for (const [at, [name, where]] of wanted.entries()) {
      const { totals, different, names, quantity } = facts(where);
      same(name, tiles[at].numbers, totals);
      await openPlace(tiles[at].address);
      same(`o alto de "${name}"`, await text('.deck-panel .deck-hint'), `${totals} · ${different}`);
      same(`o título do trecho de "${name}"`, (await text('.deck-cards h2')).toLowerCase(), `outros · ${totals}`);
      // A coleção inteira é percorrida nos passos seguintes, em cada tamanho de letra.
      if (at) await walkAll(names, quantity);
      said.push(`${name}: ${totals} · ${different}, ${names.length} linhas`);
      back();
      await until('os locais não voltaram', () => run(`!!document.querySelector('a.deck-link[href="/colecao/todas"]')`), 30_000);
    }
    return said.join('; ');
  }),
  ...Object.fromEntries(['1.0', '1.3', '2.0'].map((scale) => [`letra ${scale}: a lista inteira, sem linha cortada nem sobreposta`, offline(async () => {
    await stop();
    shell(`settings put system font_scale ${scale}`);
    await sleep(3_000);
    await start();
    await openCollection();
    await openPlace('/colecao/todas');
    const { names, quantity } = everything();
    await shot(`letra-${scale}-alto`);
    await walkAll(names, quantity);
    await shot(`letra-${scale}-fim`);
    const size = await run(`({ line: document.querySelector('.line').getBoundingClientRect().height, name: getComputedStyle(document.querySelector('.line .card-name')).fontSize })`);
    return `${names.length} linhas de ${size.line.toFixed(1)} px, com o nome em ${size.name}`;
  })])),
  'tocar com a lista em movimento nunca abre outra carta': offline(async () => {
    await stop();
    shell('settings put system font_scale 1.0');
    await sleep(3_000);
    await start();
    await openCollection();
    await openPlace('/colecao/todas');
    await run(`(() => {
      window.taps = [];
      let before = 0;
      let speed = 0;
      const watch = () => { speed = scrollY - before; before = scrollY; requestAnimationFrame(watch); };
      watch();
      for (const type of ['pointerdown', 'pointerup', 'pointercancel', 'click']) addEventListener(type, (event) => taps.push({
        type, y: Math.round(event.clientY), scroll: Math.round(scrollY), speed: Math.round(speed),
        under: document.elementFromPoint(event.clientX, event.clientY)?.closest('.line')?.querySelector('.card-name').textContent ?? '',
        name: event.target.closest?.('.line')?.querySelector('.card-name').textContent ?? '',
        gap: Math.max(0, ...[event.target.closest?.('.line')?.getBoundingClientRect()].filter(Boolean).flatMap(({ top, bottom }) => [top - event.clientY, event.clientY - bottom])) }), true);
    })()`);
    const [width, height] = shell('wm size').match(/(\d+)x(\d+)/).slice(1).map(Number);
    const x = Math.round(width / 2);
    const tally = { moving: 0, opened: 0, stopped: 0, edge: 0 };
    /** Quanto a página está abaixo do alto da tela, em px do aparelho, dito pelos toques. */
    let below;
    const scale = await run('devicePixelRatio');
    for (let lap = 0; lap < 36; lap += 1) {
      if (lap % 6 === 0) await middle();
      await settled();
      await run('(taps.splice(0), true)');
      const [from, to] = lap % 2 ? [0.4, 0.75] : [0.75, 0.4];
      // O arrasto, a espera que muda a cada volta, e o dedo no meio da lista que ainda corre.
      const y = Math.round(height * [0.45, 0.6][lap % 2]);
      shell(`input swipe ${x} ${Math.round(height * from)} ${x} ${Math.round(height * to)} ${[60, 90, 140][lap % 3]}; sleep 0.${lap % 5}; input tap ${x} ${y}`);
      await sleep(700);
      const taps = await run('taps');
      const down = taps.findLast(({ type }) => type === 'pointerdown');
      if (down) below = y - down.y * scale;
      const isMoving = Math.abs(down?.speed ?? 0) > 0;
      tally.moving += isMoving;
      if (await dialogs()) {
        const title = await run(`document.querySelector('dialog[open]').ariaLabel`);
        // Na divisa de duas linhas, o navegador dá o dedo, que é largo, à vizinha. Ela é a que recebeu
        // o toque desde que ele desceu, a até 8 px dele.
        const isEdge = title !== down.under && title === down.name && down.gap <= 8;
        tally.edge += isEdge;
        if (title !== down.under && !isEdge) throw new Error(`na volta ${lap + 1}, o dedo desceu em "${down.under}" e abriu "${title}": ${JSON.stringify(taps)}`);
        tally.opened += 1;
        await closeCard();
      } else if (isMoving) tally.stopped += 1;
    }
    if (!tally.moving) throw new device.Unproven('nenhum dos 36 toques pegou a lista andando');
    // Parada, o toque no meio de uma linha abre a carta dela, sem a folga da divisa.
    await settled();
    await run('(taps.splice(0), true)');
    const aimed = await run(`(() => {
      const far = ({ top, bottom }) => Math.abs((top + bottom) / 2 - innerHeight / 2);
      const [{ name, top, bottom }] = lines().rows.sort((a, b) => far(a) - far(b));
      return { name, y: (top + bottom) / 2 };
    })()`);
    shell(`input tap ${x} ${Math.round(aimed.y * scale + below)}`);
    await until('com a lista parada, o toque não abriu a carta', async () => (await dialogs()) === 1, 10_000);
    const [title, down] = await run(`[document.querySelector('dialog[open]').ariaLabel, taps.find(({ type }) => type === 'pointerdown')]`);
    if (down.under !== aimed.name) throw new Error(`o dedo devia descer em "${aimed.name}", e desceu em "${down.under}" (defeito do roteiro): ${JSON.stringify(down)}`);
    if (title !== aimed.name) throw new Error(`parada, o dedo em "${aimed.name}" abriu "${title}": ${JSON.stringify(down)}`);
    await closeCard();
    return `36 arrastos com um toque logo depois: ${tally.moving} pegaram a lista andando, e ${tally.stopped} deles só a pararam; ${tally.opened} toques abriram a carta que estava embaixo do dedo${tally.edge ? `, ${tally.edge} deles na divisa com a vizinha` : ''}`;
  }),
  'girar o aparelho com a lista aberta': offline(async () => {
    await middle();
    const before = await whole('de pé');
    const [process] = [pid(), await run('(window.isSame = true)')];
    shell('settings put system accelerometer_rotation 0');
    const said = [`de pé (${before.window}), a primeira à vista é a do lugar ${before.place}`];
    for (const [turn, what] of [[1, 'deitado'], [0, 'de pé outra vez']]) {
      shell(`settings put system user_rotation ${turn}`);
      await until('a tela não girou', () => run(`(innerWidth > innerHeight) === ${turn === 1}`), 15_000);
      await sleep(1_500);
      if (pid() !== process || !(await run('window.isSame === true'))) throw new Error('girar recomeçou o aplicativo');
      const now = await whole(what);
      await shot(turn ? 'deitado' : 'de-pe');
      said.push(`${what} (${now.window}), a ${now.place}`);
      if (Math.abs(now.place - before.place) > 20) throw new Error(`a lista saiu do lugar: ${said.join('; ')}`);
      if (turn) {
        const { names, quantity } = everything();
        const { scroll } = now;
        await walkAll(names, quantity);
        await run(`(document.scrollingElement.scrollTo({ top: ${scroll}, behavior: 'instant' }), true)`);
        await settled();
      }
    }
    return `${said.join('; ')}; deitado, a lista inteira também foi conferida`;
  }),
  'voltar de segundo plano com a lista aberta': offline(async () => {
    const before = await whole('antes');
    const process = pid();
    shell('input keyevent HOME');
    await until('o aplicativo não saiu da frente', () => !files.isFront(), 15_000);
    await sleep(20_000);
    files.reopen();
    await until('o aplicativo não voltou', () => files.isFront(), 15_000);
    const now = await whole('de volta');
    if (pid() !== process) throw new Error('o processo mudou');
    if (now.place !== before.place || Math.abs(now.at - before.at) > 1) throw new Error(`estava no lugar ${before.place}, a ${before.at} px, e voltou no ${now.place}, a ${now.at} px`);
    await shot('de-volta');
    return `20 s fora, e voltou no mesmo lugar, o ${now.place}`;
  }),
  ...Object.fromEntries(['1.0', '1.3', '2.0'].map((scale) => [`360 px, letra ${scale}: Proxy, acabamento, condição e Troca inteiros na mesma linha`, offline(async () => {
    await stop();
    shell(`settings put system font_scale ${scale}`);
    shell(`wm density ${Math.round((width() * 160) / 360)}`);
    try {
      await sleep(3_000);
      await start();
      await openCollection();
      await openPlace('/colecao/todas');
      same('a largura da tela', String(await run('innerWidth')), '360');
      await search('marcada');
      const wanted = facts("name LIKE '%marcada%'").names;
      // Com a letra grande, as últimas ficam longe da tela, e a lista só as desenha quando se rola.
      await until('a busca não achou as marcadas', async () => {
        const { names, total } = await run('(({ rows }) => ({ names: rows.map(({ name }) => name), total: Number(rows[0]?.row.ariaSetSize) }))(lines())');
        return total === wanted.length && names.join() === wanted.slice(0, names.length).join();
      }, 20_000);
      await settled();
      const found = await run(`(async () => {
        const found = [];
        for (let place = 1; place <= ${wanted.length}; place += 1) {
          const line = () => lines().rows.find((one) => one.place === place);
          line()?.row.scrollIntoView({ block: 'center', behavior: 'instant' });
          await frame(); await frame();
          const { row, name } = line() ?? {};
          if (!row) break;
          const marks = [...row.querySelectorAll('.card-finish')].map((mark) => mark.textContent.trim());
          found.push({ name, marks: marks.join(), hidden: hidden(row) });
        }
        return found;
      })()`);
      same('as marcadas, rolando', found.map(({ name }) => name).join(), wanted.join());
      await run(`(lines().rows[0].row.scrollIntoView({ block: 'center', behavior: 'instant' }), true)`);
      await shot(`marcas-360-letra-${scale}`);
      const { wrong } = await settled();
      const bad = found.flatMap(({ name, marks, hidden }) => [
        ...(/^(Foil|Etched),DMG,Proxy,Troca$/.test(marks) ? [] : [`${name} tem "${marks}"`]),
        ...(hidden.length ? [`${name}: ${hidden.join(', ')}`] : []),
      ]);
      if (bad.length || wrong.length) throw new Error(`${bad.length} de ${found.length} linhas: ${[...bad, ...wrong].slice(0, 4).join('; ')}`);
      return `${found.length} linhas com as quatro marcas, uma delas com 120 cópias`;
    } finally {
      await stop();
      shell('wm density reset');
      shell('settings put system font_scale 1.0');
      await sleep(3_000);
    }
  })])),
  'as fichas chegam com a lista aberta: os trechos se formam, e ela não sai do lugar': offline(async () => {
    await openBusy();
    await seek(OTHERS, reached() + 700);
    // Uma linha com edição, bem no ponto em que o aplicativo olha qual é a primeira à vista.
    await run(`(() => {
      const { top, bottom } = lines().rows.find(({ top, name }) => top >= 110 && Number(/Carta (\\d+)/.exec(name)[1]) % 25);
      scrollBy({ top: (top + bottom) / 2 - 110, behavior: 'instant' });
    })()`);
    await settled();
    const name = await run('follow()');
    await shot('fichas-comeco');
    const begin = Date.now();
    let track;
    // Para logo que basta: os passos seguintes precisam das fichas que ainda vêm.
    do {
      await sleep(500);
      track = await run('track');
    } while (Date.now() - begin < 150_000 && !(track.lists.length > 1 && track.states.length >= 4));
    await sleep(2_000);
    track = await run('(track.isOn = false, track)');
    await shot('fichas-meio');
    console.log(`  rede de mentira: ${net.batches} lotes, ${await run('window.writes ?? 0')} escritas de ensaio, aviso: "${await text('.old-notice')}"`);
    console.log(`  ${track.states.map(({ ms, titles }) => `${(ms / 1000).toFixed(1)} s: ${titles.join(' | ')}`).join('\n  ')}`);
    const all = everything().quantity;
    const lost = track.states.find(({ titles }) => titles.reduce((total, title) => total + sum(title), 0) !== all);
    if (lost) throw new Error(`os trechos não somam ${all}: ${lost.titles.join(' | ')}`);
    const { off, longest, moved, lists, states } = track;
    const jumped = `${off} quadros fora do lugar, o pior por ${moved} px, e no máximo ${longest} ms seguidos`;
    if (longest > 500) throw new Error(`"${name}" saiu do lugar: ${jumped}`);
    const { wrong } = await settled();
    if (wrong.length) throw new Error(`linhas erradas: ${wrong.slice(0, 4).join('; ')}`);
    const said = `${states.length - 1} releituras, de ${states[0].titles.length} a ${states.at(-1).titles.length} trechos; "${name}" foi de ${lists.join(' para ')}; ${jumped}`;
    // Sem escrita de ensaio, reler é com a tela: se ela não releu, é defeito dela.
    if (states.length < 4 || lists.length < 2) throw CAN_AGE ? new device.Unproven(said) : new Error(`a lista aberta não se refez a tempo: ${said}`);
    return said;
  }),
  'a carta ampliada é a mesma enquanto a lista atrás dela se refaz': offline(async () => {
    const card = await openLacking(OTHERS, 300);
    const time = await keepOpen(card, OTHERS);
    await shot('ampliada');
    await closeCard();
    return `"${card.name}" aberta por ${time} s, da falta da ficha até a imagem dela`;
  }),
  'a carta ampliada que deixa de caber na busca é a mesma, e o trecho das incertas não fecha': offline(async () => {
    await openBusy();
    await search('zzz');
    await until('as incertas não abriram', () => run(`!!document.querySelector('[data-list="${UNSURE}"] .line')`), 30_000);
    const card = await openLacking(UNSURE, 300);
    // A primeira carta do próximo lote é a que a busca procura.
    net.printed = 'Zzz impressa';
    const time = await keepOpen(card, UNSURE);
    const titles = await run('headings()');
    await shot('ampliada-incerta');
    if (titles.length !== 2) throw new Error(`devia haver uma carta certa e as incertas: ${titles.join(' | ')}`);
    same('o trecho das incertas, aberto', await run(`document.querySelector('.unsure').getAttribute('aria-expanded')`), 'true');
    await closeCard();
    return `"${card.name}" aberta por ${time} s; atrás dela, ${titles.join(' | ')}`;
  }),
  'com todas as fichas, cada trecho tem as cartas do arquivo': offline(async () => {
    await startFed(0);
    await openCollection();
    await openPlace('/colecao/todas');
    const parts = sections();
    const wanted = parts.map(({ title, totals }) => `${title} · ${totals}`).join(' | ');
    await until('os trechos não ficaram como o arquivo', async () => {
      const now = (await run('headings()')).join(' | ');
      if (now !== wanted) throw new Error(`a tela diz "${now}", e o arquivo dá "${wanted}"`);
      return true;
    }, 150_000);
    await walkSections(parts, everything().quantity);
    await shot('fichas-fim');
    return wanted;
  }),
  'sem ficha, nem a miniatura nem a carta ampliada pede imagem': () => {
    if (net.unknown.length) throw new Error(`pedidos que a rede de mentira não conhece: ${[...new Set(net.unknown)].slice(0, 5).join('; ')}`);
    const strays = [...net.strays].filter((stray) => /^(small|large) /.test(stray));
    if (strays.length) throw new Error(`${strays.length} imagens pedidas antes da ficha: ${strays.slice(0, 5).join('; ')}`);
    return `capas de local pedidas antes da ficha: ${net.strays.size}`;
  },
}));
