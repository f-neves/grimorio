// Os roteiros da página de desenvolvimento, repartidos entre as máquinas do trabalho "Câmera".
//
//   tools/ci/dev-page.sh <pasta>
//   node tools/ci/scan-parts.mjs <parte> <pasta>
//
// Cada roteiro roda inteiro, com todos os casos dele. O scan-parts.test.mjs confere que nenhum roteiro
// ficou sem parte, e que o ci.yml roda todas.
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

export const PARTS = {
  casos: ['scan.mjs', 'scan-sight.mjs', 'scan-send.mjs', 'limit.mjs'],
  sorteios: ['scan-race.mjs'],
};

/** Roda os roteiros da parte. O que falha não para os outros. Devolve os que falharam. */
export function runPart(part, dist, run) {
  if (!Object.hasOwn(PARTS, part)) throw new Error(`não há a parte "${part}": ${Object.keys(PARTS).join(', ')}`);
  return PARTS[part].filter((script) => !run(script, dist));
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [part, dist] = process.argv.slice(2);
  if (!dist) throw new Error('uso: scan-parts.mjs <parte> <pasta>');
  const failed = runPart(part, dist, (script) => {
    const begin = Date.now();
    console.log(`::group::${script}`);
    const { status } = spawnSync(process.execPath, [fileURLToPath(new URL(script, import.meta.url)), dist], { stdio: 'inherit' });
    console.log('::endgroup::');
    console.log(`${status === 0 ? 'passou' : '::error::FALHOU'} ${script} (${Math.round((Date.now() - begin) / 1000)} s)`);
    return status === 0;
  });
  if (failed.length) process.exitCode = 1;
}
