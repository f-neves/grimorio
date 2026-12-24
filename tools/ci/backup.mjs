// Só para o diagnóstico: o roteiro muitas vezes, metade delas com a máquina ocupada.
import { spawn, spawnSync } from 'node:child_process';
import { availableParallelism } from 'node:os';
let failed = 0;
for (let round = 1; round <= 30; round += 1) {
  const isBusy = round % 2 === 0;
  const load = isBusy
    ? Array.from({ length: availableParallelism() }, () => spawn(process.execPath, ['-e', 'for (;;);']))
    : [];
  const start = Date.now();
  const { status, stdout, stderr } = spawnSync(process.execPath, ['tools/ci/backup-uma.mjs', process.argv[2]], { encoding: 'utf8' });
  for (const child of load) child.kill('SIGKILL');
  const big = stdout.split('\n').find((line) => line.startsWith('o arquivo grande')) ?? '';
  console.log(`DIAG ${round} ${isBusy ? 'ocupada' : 'livre'} saída ${status} em ${Date.now() - start} ms ${big}`);
  if (status !== 0) {
    failed += 1;
    console.log(stdout.split('\n').slice(-60).join('\n'), stderr);
  }
}
console.log(`DIAG falhas: ${failed} de 30`);
process.exitCode = 1;
