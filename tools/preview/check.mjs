// Confere a prévia publicada: o site é o desta montagem e cada tipo de endereço
// responde com o código e os cabeçalhos certos.
//
//   node tools/preview/check.mjs <endereço> <dist>
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { gunzipSync } from 'node:zlib';

const [origin, dist] = process.argv.slice(2);
// Sem página segura, o navegador não dá o crypto.subtle, e o deck não abre.
if (!/^(https:\/\/|http:\/\/(127\.0\.0\.1|localhost)[:/])/.test(`${origin}/`)) throw new Error(`o endereço não é https: ${origin}`);
// A rede do Cloudflare leva alguns segundos para trocar de versão.
const DEADLINE = Date.now() + 60_000;

const NO_CACHE = 'no-cache';
const FOREVER = 'public, max-age=31536000, immutable';
const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.wasm': 'application/wasm', '.svg': 'image/svg+xml', '.json': 'application/json' };

const typeOf = (file) => TYPES[file.slice(file.lastIndexOf('.'))];
const page = { file: 'index.html', status: 200, cache: NO_CACHE };
// Sem resumo no nome, então recarregar tem de buscá-los de novo (CONTRACTS.md).
const WORKER = ['store-worker-loader.js', 'store-worker.js', 'store-worker_bg.wasm'];
// O índice de nomes, que o aplicativo baixa de outra origem.
const MANIFEST = 'cartas-1.json';
const cases = { '/': page, '/colecao': page, '/deck/qualquer': page, '/nao/existe': page };
for (const file of readdirSync(dist)) {
  if (file === 'index.html' || !typeOf(file)) continue;
  cases[`/${file}`] = { file, status: 200, cache: FOREVER };
}
for (const file of WORKER) cases[`/${file}`] = { file, status: 200, cache: NO_CACHE };
const index = JSON.parse(readFileSync(join(dist, MANIFEST), 'utf8'));
if (index.format !== 1) throw new Error(`o índice é do formato ${index.format}`);
cases[`/${MANIFEST}`] = { file: MANIFEST, status: 200, cache: NO_CACHE, isShared: true };
cases[`/${index.file}`] = { file: index.file, status: 200, cache: FOREVER, isShared: true };
cases['/ausente.wasm'] = { status: 404, cache: 'no-store' };
cases['/store-worker-ausente.js'] = { status: 404, cache: 'no-store' };

async function problems() {
  const found = [];
  for (const [path, { file, status, cache, isShared }] of Object.entries(cases)) {
    const response = await fetch(origin + path, { redirect: 'manual', signal: AbortSignal.timeout(10_000) });
    const body = Buffer.from(await response.arrayBuffer());
    const expect = (what, ok, seen) => ok || found.push(`${path}: ${what}, veio ${seen}`);
    const header = (name) => response.headers.get(name);
    expect(`esperava ${status}`, response.status === status, response.status);
    expect(`esperava cache "${cache}"`, header('cache-control') === cache, header('cache-control'));
    expect('esperava noindex', header('x-robots-tag') === 'noindex', header('x-robots-tag'));
    const allowed = header('access-control-allow-origin');
    expect(isShared ? 'esperava CORS liberado' : 'esperava sem CORS', allowed === (isShared ? '*' : null), allowed);
    if (!file) continue;
    const type = typeOf(file);
    if (type) expect(`esperava ${type}`, header('content-type')?.startsWith(type), header('content-type'));
    const built = readFileSync(join(dist, file));
    // O .gz pode chegar já aberto, se o servidor disser que é só compressão.
    const isSame = body.equals(built) || (file.endsWith('.gz') && body.equals(gunzipSync(built)));
    expect(`esperava o ${file} desta montagem`, isSame, 'outro conteúdo');
  }
  return found;
}

let found;
do {
  found = await problems().catch((error) => [`${error.message} ${error.cause?.message ?? ''}`]);
  if (!found.length) break;
  await new Promise((ok) => setTimeout(ok, 3_000));
} while (Date.now() < DEADLINE);
for (const problem of found) console.error(problem);
if (found.length) process.exit(1);
console.log(`${Object.keys(cases).length} endereços conferidos em ${origin}, com o índice de nomes de ${index.updated_at.slice(0, 10)}`);
