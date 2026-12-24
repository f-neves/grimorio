// Só para o diagnóstico: o roteiro muitas vezes, inteiro e com partes tiradas.
import { spawnSync } from 'node:child_process';
const [, , dist, minutes, wanted = 'inteiro,aba,largado,aba+largado'] = process.argv;
const kinds = wanted.split(',');
const tally = Object.fromEntries(kinds.map((kind) => [kind, { turns: 0, failed: 0 }]));
const end = Date.now() + Number(minutes) * 60_000;
let shown = 0;
for (let round = 0; Date.now() < end; round += 1) {
  const kind = kinds[round % kinds.length];
  const env = { ...process.env, DIAG_SEM: kind === 'inteiro' ? '' : kind, DIAG_LIMIT: '10', ...(round === 0 ? { DIAG_READ: '1' } : {}) };
  const start = Date.now();
  const { status, stdout, stderr } = spawnSync(process.execPath, ['tools/ci/backup-uma.mjs', dist], { encoding: 'utf8', env });
  tally[kind].turns += 1;
  if (round === 0) console.log(stdout.split('\n').filter((line) => /^(BANCO|Chrome)/.test(line)).join('\n'));
  if (status === 0) continue;
  tally[kind].failed += 1;
  shown += 1;
  console.log(`TRAVOU sem ${kind}, volta ${round + 1}, em ${Date.now() - start} ms`);
  console.log(stdout.slice(-30_000), stderr);
}
for (const [kind, count] of Object.entries(tally)) console.log(`DIAG ${kind === 'inteiro' ? kind : `sem ${kind}`}: ${JSON.stringify(count)}`);
