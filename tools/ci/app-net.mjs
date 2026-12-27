// O Scryfall de mentira dos roteiros do Android: responde pela depuração do WebView, com o modo avião
// ligado, só pelas cartas que o roteiro dá. Para o resto, continua sem internet.
import * as device from './app-device.mjs';

const HEADERS = { 'access-control-allow-origin': '*', 'access-control-allow-headers': '*', 'access-control-allow-methods': '*' };
const IMAGE = '<svg xmlns="http://www.w3.org/2000/svg" width="488" height="680"><rect width="488" height="680" fill="#357"/></svg>';
const plain = (text) => text.toLowerCase();

/** Cada carta tem `name`, `oracle` e `editions`, a que o nome acha por último. `counts` são os pedidos que ela conheceu. */
export function fakeNet(cards) {
  const counts = { names: 0, editions: 0, records: 0, unknown: [] };
  const cardOf = ({ name, oracle }, edition) => ({
    object: 'card', oracle_id: oracle, name, lang: 'en', layout: 'normal', games: ['paper'], cmc: 2, type_line: 'Instant', oracle_text: 'Texto inventado.',
    mana_cost: '{1}{U}', colors: ['U'], color_identity: ['U'], image_uris: {}, ...edition,
  });
  async function answer({ requestId, request }) {
    const reply = (type, body, status = 200) => device.send('Fetch.fulfillRequest', {
      requestId, responseCode: status, body: Buffer.from(body).toString('base64'),
      responseHeaders: Object.entries({ ...HEADERS, 'content-type': type }).map(([name, value]) => ({ name, value })),
    });
    if (request.method === 'OPTIONS') return reply('text/plain', '', 204);
    const list = (data) => reply('application/json', JSON.stringify({ object: 'list', data, not_found: [], has_more: false }));
    const first = (card) => cardOf(card, card.editions.at(-1));
    const url = new URL(request.url);
    if (url.host === 'cards.scryfall.io') return reply('image/svg+xml', IMAGE);
    const asked = url.pathname === '/cards/collection' && request.postData ? JSON.parse(request.postData).identifiers : [];
    const byName = asked.map(({ name }) => cards.find((card) => name && plain(card.name) === plain(name)));
    if (asked.length && byName.every(Boolean)) {
      counts.names += 1;
      return list(byName.map(first));
    }
    // As fichas que o aplicativo pede por trás, só as das cartas que têm `isKnown`.
    const byId = asked.map(({ id }) => cards.find((card) => card.isKnown && card.editions.some((edition) => edition.id === id)));
    if (asked.length && byId.every(Boolean)) {
      counts.records += 1;
      return list(byId.map((card, at) => cardOf(card, card.editions.find(({ id }) => id === asked[at].id))));
    }
    // A edição que uma linha de CSV escreve.
    const byNumber = asked.map(({ set, collector_number: number }) => cards.find((card) => number && card.isKnown && card.editions.some((edition) => edition.set === set && edition.collector_number === number)));
    if (asked.length && byNumber.every(Boolean)) {
      counts.editions += 1;
      return list(byNumber.map((card, at) => cardOf(card, card.editions.find(({ collector_number: number }) => number === asked[at].collector_number))));
    }
    if (url.pathname === '/cards/search') {
      const query = url.searchParams.get('q');
      const card = cards.find(({ oracle }) => query.includes(`oracleid:${oracle}`));
      if (card && url.searchParams.get('unique') === 'prints') {
        counts.editions += 1;
        return list(card.editions.map((edition) => cardOf(card, edition)));
      }
      const words = [...query.matchAll(/name:(\S+)/g)].map(([, word]) => plain(word));
      const found = words.length ? cards.filter(({ name }) => words.every((word) => plain(name).includes(word))) : [];
      if (found.length) {
        counts.names += 1;
        return list(found.map(first));
      }
    }
    // As fichas que o aplicativo pede por trás são pelo id.
    if (!asked.length || !asked.every(({ id }) => id)) counts.unknown.push(`${request.method} ${request.url} ${request.postData ?? ''}`);
    return device.send('Fetch.failRequest', { requestId, errorReason: 'InternetDisconnected' });
  }
  device.listeners.add(({ method, params }) => {
    // Fechado o aplicativo, o pedido que ficou não é de ninguém.
    if (method === 'Fetch.requestPaused') answer(params).catch((error) => console.log(`  rede de mentira: ${error.message}`));
  });
  return {
    counts,
    /** Vale até o aplicativo fechar. */
    connect: () => device.send('Fetch.enable', { patterns: [{ urlPattern: 'https://api.scryfall.com/*' }, { urlPattern: 'https://cards.scryfall.io/*' }] }),
    /** Todo pedido foi um que ela conhece. */
    isKnown() {
      if (counts.unknown.length) throw new Error(`pedidos que a rede de mentira não conhece: ${[...new Set(counts.unknown)].slice(0, 3).join(' ; ')}`);
    },
  };
}
