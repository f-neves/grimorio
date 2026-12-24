// Só para o diagnóstico: o roteiro muitas vezes, metade delas com o depurador ligado.
import { spawnSync } from 'node:child_process';
const failed = [0, 0];
const begun = Date.now();
let round = 0;
while (round < 30 && failed[0] + failed[1] < 6 && Date.now() - begun < 9 * 60_000) {
  round += 1;
  const debug = round % 2 === 0;
  const env = { ...process.env, ...(debug ? { DIAG_DEBUGGER: '1' } : {}) };
  const start = Date.now();
  const { status, stdout, stderr } = spawnSync(process.execPath, ['tools/ci/backup-uma.mjs', process.argv[2]], { encoding: 'utf8', env });
  console.log(`DIAG ${round} ${debug ? 'depurador' : 'livre'} saída ${status} em ${Date.now() - start} ms`);
  if (status !== 0) {
    failed[Number(debug)] += 1;
    console.log(stdout.split('\n').slice(-140).join('\n'), stderr);
  }
}
console.log(`DIAG falhas: ${failed[0]} livres e ${failed[1]} com depurador, em ${round} voltas`);
