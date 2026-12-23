// Antes de publicar: o endereço em que o Cloudflare vai pôr a prévia é o de PREVIEW_URL?
// O nome público da conta já foi tirado do e-mail do dono. O registro do CI é público, então
// nome diferente do esperado para tudo, e não é escrito.
//
//   node tools/preview/account.mjs <endereço esperado>
//
// Usa CLOUDFLARE_API_TOKEN e CLOUDFLARE_ACCOUNT_ID, como o wrangler.
import { readFileSync } from 'node:fs';
import { join } from 'node:path';

const API = process.env.CLOUDFLARE_API_BASE_URL ?? 'https://api.cloudflare.com/client/v4';
const { CLOUDFLARE_API_TOKEN: token, CLOUDFLARE_ACCOUNT_ID: account } = process.env;

function refuse(reason) {
  console.log(`::error::Nada foi publicado: ${reason}`);
  process.exitCode = 1;
}

async function main() {
  if (!token) return refuse('falta o segredo CLOUDFLARE_API_TOKEN no ambiente previa');
  if (!account) return refuse('falta o segredo CLOUDFLARE_ACCOUNT_ID no ambiente previa');
  // Espaço, quebra de linha ou letra com acento, que vieram junto ao copiar.
  if (!/^[\x21-\x7e]+$/.test(token)) return refuse('CLOUDFLARE_API_TOKEN tem caractere inválido. Confira o token: copie de novo e troque o segredo');
  if (!/^[0-9a-f]{32}$/.test(account)) return refuse('CLOUDFLARE_ACCOUNT_ID não tem o formato de um número de conta');
  const config = readFileSync(join(import.meta.dirname, 'wrangler.jsonc'), 'utf8');
  const worker = /^\s*"name": "([^"]+)"/m.exec(config)[1];
  let response;
  try {
    const headers = { Authorization: `Bearer ${token}` };
    response = await fetch(`${API}/accounts/${account}/workers/subdomain`, { headers, signal: AbortSignal.timeout(20_000) });
  } catch {
    return refuse('o Cloudflare não respondeu. Rode este job de novo');
  }
  const { result } = await response.json().catch(() => ({}));
  if ([400, 401, 403].includes(response.status)) {
    return refuse(`o Cloudflare recusou o token (${response.status}). Ele vence em 90 dias: crie outro e troque o segredo no ambiente previa`);
  }
  if (!response.ok || !result?.subdomain) return refuse(`o Cloudflare não disse o nome da conta (${response.status})`);
  if (`https://${worker}.${result.subdomain}.workers.dev` !== process.argv[2]) {
    return refuse('o nome público da conta no Cloudflare não é o de PREVIEW_URL. Confira o Subdomain no painel');
  }
  console.log('O nome público da conta é o esperado');
}
await main();
