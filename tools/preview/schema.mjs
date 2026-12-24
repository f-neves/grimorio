// A última migração do banco de cada site. O navegador de quem abriu a versão nova já tem o banco
// migrado, e a versão anterior só o abre se a última migração das duas for a mesma.
//
//   node tools/preview/schema.mjs <pasta do site> <endereço da prévia>
//
// Põe `esquema.json` no site e lê o do que está no ar. Escreve na saída do passo `can_return` e,
// se for falso, `reason`. Sem saber o que está no ar, a volta não é segura.
import { appendFileSync, readdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const FILE = 'esquema.json';
const MIGRATIONS = join(import.meta.dirname, '../../crates/grimorio-store/src/migrations');

export function lastMigration(folder = MIGRATIONS) {
  const numbers = readdirSync(folder).map((name) => Number(/^(\d+)\.sql$/.exec(name)?.[1] ?? 0));
  const last = Math.max(0, ...numbers);
  if (!last) throw new Error(`não há migração em ${folder}`);
  return last;
}

/** A do site no ar, ou nulo se ele não diz. */
export async function liveMigration(address, tries = 4, pause = 5_000) {
  for (let left = tries; left > 0; left -= 1) {
    try {
      const headers = { 'User-Agent': 'grimorio-preview-check' };
      const response = await fetch(new URL(`/${FILE}`, address), { headers, redirect: 'manual', cache: 'no-store', signal: AbortSignal.timeout(20_000) });
      if (response.status === 404) return null;
      const { migration } = await response.json();
      if (response.ok && Number.isInteger(migration)) return migration;
    } catch {}
    if (left > 1) await new Promise((ok) => setTimeout(ok, pause));
  }
  return null;
}

export function decide(live, mine) {
  if (live === mine) return { canReturn: true };
  if (live === null) return { canReturn: false, reason: 'não se sabe qual é o esquema do banco dela' };
  return { canReturn: false, reason: `o banco dela vai até a migração ${live}, e o desta, até a ${mine}` };
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [site, address] = process.argv.slice(2);
  const mine = lastMigration();
  writeFileSync(join(site, FILE), JSON.stringify({ migration: mine }));
  const { canReturn, reason = '' } = decide(await liveMigration(address), mine);
  console.log(canReturn ? `O site no ar e este têm a mesma última migração, a ${mine}` : `Se esta publicação sair errada, não volta à anterior: ${reason}`);
  if (process.env.GITHUB_OUTPUT) appendFileSync(process.env.GITHUB_OUTPUT, `can_return=${canReturn}\nreason=${reason}\n`);
}
