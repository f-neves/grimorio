// A última migração do banco de cada site. O navegador de quem abriu a versão nova já tem o banco
// migrado, e a versão anterior só o abre se a última migração das duas for a mesma.
//
//   node tools/preview/schema.mjs <pasta do site> <endereço da prévia>
//
// Põe `esquema.json` no site e lê o do que está no ar. Escreve na saída do passo `can_return` e,
// se for falso, `reason`. Sem saber o que está no ar, a volta não é segura.
import { appendFileSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const FILE = 'esquema.json';
const SOURCE = join(import.meta.dirname, '../../crates/grimorio-store/src');

/** A última que o programa aplica. Um arquivo que ele não inclui faria o site anunciar um banco que não tem. */
export function lastMigration(source = SOURCE) {
  const files = readdirSync(join(source, 'migrations')).filter((name) => /^\d+\.sql$/.test(name)).sort();
  const code = readFileSync(join(source, 'schema.rs'), 'utf8');
  const used = [...code.matchAll(/include_str!\("migrations\/(\d+\.sql)"\)/g)].map(([, name]) => name);
  if (!files.length || used.join() !== files.join()) throw new Error(`o schema.rs aplica ${used.join(', ')}, e na pasta há ${files.join(', ')}`);
  return Number.parseInt(files.at(-1), 10);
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
