// Confere a prévia publicada: o site é o desta montagem e cada tipo de endereço
// responde com o código e os cabeçalhos certos.
//
//   node tools/preview/check.mjs <endereço> <dist> [saída do wrangler]
//
// Sai com 1 se o site publicado está errado, e com 2 se não deu para conferir: rede, limite
// de pedidos ou endereço que não é o que o wrangler publicou. Só o primeiro caso escreve
// `verdict=wrong` na saída do passo, e só com ele o job volta à versão anterior.
import { appendFileSync, existsSync, readFileSync, readdirSync } from 'node:fs';
import { extname, join } from 'node:path';
import { gunzipSync } from 'node:zlib';
import { NAMES, PRINTS } from './indexes.mjs';
import { securityHeaders } from './security.mjs';

const [address, dist, published] = process.argv.slice(2);
// A rede do Cloudflare leva alguns segundos para trocar de versão, e um tropeço não conta.
const DEADLINE = Date.now() + 120_000;
const PAUSE = 5_000;

const NO_CACHE = 'no-cache';
const FOREVER = 'public, max-age=31536000, immutable';
const WEEK = 'public, max-age=604800';
// O do Cloudflare para arquivo sem regra: as licenças.
const DEFAULT_CACHE = 'public, max-age=0, must-revalidate';
const TYPES = {
  '.html': 'text/html',
  '.js': 'text/javascript',
  '.css': 'text/css',
  '.wasm': 'application/wasm',
  '.svg': 'image/svg+xml',
  '.json': 'application/json',
  '.woff2': 'font/woff2',
  '.txt': 'text/plain',
};
// Respostas da rede do Cloudflare, e não do site: recusa, limite e falha no caminho.
const isFromNetwork = (status) => [403, 408, 429, 502, 503, 504].includes(status) || status >= 520;

function giveUp(reason) {
  console.log(`::error::Não deu para conferir a prévia, e ela ficou como está: ${reason}`);
  process.exit(2);
}

const isLocal = /^http:\/\/(127\.0\.0\.1|localhost):\d+$/.test(address);
const origin = isLocal ? address : URL.parse(address)?.origin;
// Sem página segura, o navegador não dá o crypto.subtle, e o deck não abre.
if (!isLocal && !origin?.startsWith('https://')) giveUp(`o endereço não é https: ${address}`);
if (published) {
  const lines = readFileSync(published, 'utf8').split('\n').filter(Boolean).map((line) => JSON.parse(line));
  const targets = lines.find(({ type }) => type === 'deploy')?.targets ?? [];
  if (!targets.includes(origin)) giveUp('o wrangler não publicou no endereço de PREVIEW_URL');
}

const security = securityHeaders(readFileSync(join(dist, 'index.html'), 'utf8'));
const page = { file: 'index.html', cache: NO_CACHE };
// Sem resumo no nome, então recarregar tem de buscá-los de novo (CONTRACTS.md).
const WORKER = ['store-worker-loader.js', 'store-worker.js', 'store-worker_bg.wasm'];
const cases = { '/': page, '/colecao': page, '/deck/qualquer': page, '/nao/existe': page };
for (const entry of readdirSync(dist, { recursive: true })) {
  const file = entry.replaceAll('\\', '/');
  if (file === 'index.html' || !TYPES[extname(file)]) continue;
  const cache = file.startsWith('fonts/') ? WEEK : extname(file) === '.txt' ? DEFAULT_CACHE : FOREVER;
  cases[`/${file}`] = { file, cache };
}
for (const file of WORKER) cases[`/${file}`] = { file, cache: NO_CACHE };
// Os índices de cartas, que o aplicativo baixa de outra origem. O de impressões pode faltar.
const indexes = [];
for (const { what, format, manifest } of [NAMES, PRINTS]) {
  if (manifest === PRINTS.manifest && !existsSync(join(dist, manifest))) continue;
  const index = JSON.parse(readFileSync(join(dist, manifest), 'utf8'));
  if (index.format !== format) giveUp(`o índice ${what} é do formato ${index.format}`);
  cases[`/${manifest}`] = { file: manifest, cache: NO_CACHE, isShared: true };
  cases[`/${index.file}`] = { file: index.file, cache: FOREVER, isShared: true };
  indexes.push(`o índice ${what} de ${index.updated_at.slice(0, 10)}`);
}
cases['/esquema.json'] = { file: 'esquema.json', cache: NO_CACHE };
cases['/ausente.wasm'] = { cache: 'no-store' };
cases['/store-worker-ausente.js'] = { cache: 'no-store' };

/** O que está errado num endereço. Se não deu para saber, lança. */
async function wrongIn(path, { file, cache, isShared }) {
  const headers = { 'User-Agent': 'grimorio-preview-check' };
  const response = await fetch(origin + path, { redirect: 'manual', headers, signal: AbortSignal.timeout(20_000) });
  if (isFromNetwork(response.status)) throw new Error(`resposta ${response.status}`);
  const body = Buffer.from(await response.arrayBuffer());
  const found = [];
  const expect = (what, ok, seen) => ok || found.push(`${path}: ${what}, veio ${seen}`);
  const header = (name) => response.headers.get(name);
  const same = (name, value) => expect(`esperava ${name} "${value}"`, header(name) === value, header(name));
  const status = file ? 200 : 404;
  expect(`esperava ${status}`, response.status === status, response.status);
  same('Cache-Control', cache);
  same('X-Robots-Tag', 'noindex');
  same('Strict-Transport-Security', 'max-age=31536000');
  same('X-Content-Type-Options', 'nosniff');
  same('Referrer-Policy', 'no-referrer');
  same('Access-Control-Allow-Origin', isShared ? '*' : null);
  if (!file) {
    same('Content-Security-Policy', "default-src 'none'; frame-ancestors 'none'");
    return found;
  }
  for (const [name, value] of Object.entries(security)) same(name, value);
  const type = TYPES[extname(file)];
  if (type) expect(`esperava ${type}`, header('Content-Type')?.startsWith(type), header('Content-Type'));
  const built = readFileSync(join(dist, file));
  // O .gz pode chegar já aberto, se o servidor disser que é só compressão.
  const isSame = body.equals(built) || (file.endsWith('.gz') && body.equals(gunzipSync(built)));
  expect(`esperava o ${file} desta montagem`, isSame, 'outro conteúdo');
  return found;
}

let wrong = [];
let repeated;
let unknown;
for (;;) {
  const before = wrong;
  wrong = [];
  unknown = [];
  for (const [path, expected] of Object.entries(cases)) {
    try {
      wrong.push(...(await wrongIn(path, expected)));
    } catch (error) {
      unknown.push(`${path}: ${error.message} ${error.cause?.message ?? ''}`);
    }
    // Fora do ar, os outros endereços só gastariam o prazo.
    if (unknown.length > 2) break;
  }
  // Uma ponta da rede com a versão velha acerta na volta seguinte: só conta o que se repete.
  repeated = wrong.filter((problem) => before.includes(problem));
  if (!wrong.length && !unknown.length) break;
  if (Date.now() > DEADLINE) break;
  await new Promise((ok) => setTimeout(ok, PAUSE));
}
for (const problem of [...wrong, ...unknown]) console.error(problem);
if (repeated.length) {
  console.log(`::error::A prévia publicada está errada: ${repeated[0]}`);
  if (process.env.GITHUB_OUTPUT) appendFileSync(process.env.GITHUB_OUTPUT, 'verdict=wrong\n');
  process.exit(1);
}
if (wrong.length || unknown.length) giveUp([...wrong, ...unknown][0]);
console.log(`${Object.keys(cases).length} endereços conferidos em ${origin}, com ${indexes.join(' e ')}`);
