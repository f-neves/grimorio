// Confere a prévia publicada: o site é o desta montagem e cada tipo de endereço
// responde com o código e os cabeçalhos certos.
//
//   node tools/preview/check.mjs <endereço> <dist>
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';

const [origin, dist] = process.argv.slice(2);
// A rede do Cloudflare leva alguns segundos para trocar de versão.
const DEADLINE = Date.now() + 60_000;

const NO_CACHE = 'no-cache';
const FOREVER = 'public, max-age=31536000, immutable';
const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.wasm': 'application/wasm', '.svg': 'image/svg+xml' };

const typeOf = (file) => TYPES[file.slice(file.lastIndexOf('.'))];
const page = { file: 'index.html', status: 200, cache: NO_CACHE };
// Sem resumo no nome, então recarregar tem de buscá-los de novo (CONTRACTS.md).
const WORKER = ['store-worker-loader.js', 'store-worker.js', 'store-worker_bg.wasm'];
const cases = { '/': page, '/colecao': page, '/deck/qualquer': page, '/nao/existe': page };
for (const file of readdirSync(dist)) {
  if (file === 'index.html' || !typeOf(file)) continue;
  cases[`/${file}`] = { file, status: 200, cache: FOREVER };
}
for (const file of WORKER) cases[`/${file}`] = { file, status: 200, cache: NO_CACHE };
cases['/ausente.wasm'] = { status: 404, cache: 'no-store' };
cases['/store-worker-ausente.js'] = { status: 404, cache: 'no-store' };

async function problems() {
  const found = [];
  for (const [path, { file, status, cache }] of Object.entries(cases)) {
    const response = await fetch(origin + path, { redirect: 'manual', signal: AbortSignal.timeout(10_000) });
    const body = Buffer.from(await response.arrayBuffer());
    const expect = (what, ok, seen) => ok || found.push(`${path}: ${what}, veio ${seen}`);
    const header = (name) => response.headers.get(name);
    expect(`esperava ${status}`, response.status === status, response.status);
    expect(`esperava cache "${cache}"`, header('cache-control') === cache, header('cache-control'));
    expect('esperava noindex', header('x-robots-tag') === 'noindex', header('x-robots-tag'));
    if (!file) continue;
    expect(`esperava ${typeOf(file)}`, header('content-type')?.startsWith(typeOf(file)), header('content-type'));
    expect(`esperava o ${file} desta montagem`, body.equals(readFileSync(join(dist, file))), 'outro conteúdo');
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
console.log(`${Object.keys(cases).length} endereços conferidos em ${origin}`);
