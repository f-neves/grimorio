// Põe no site o índice de nomes da última rodada boa do workflow "Índice de nomes" no
// main. Sem rodada boa ou com arquivo que não confere, falha: o site não sai sem índice.
//
//   node tools/preview/index.mjs <pasta do site>
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { appendFileSync, copyFileSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { gunzipSync } from 'node:zlib';

const MANIFEST = 'cartas-1.json';
// Com mais que isto, o aparelho já o recebe velho (CONTRACTS.md).
const OLD_DAYS = 30;

const site = process.argv[2];
const repo = process.env.GITHUB_REPOSITORY;
const gh = (...args) => execFileSync('gh', args, { encoding: 'utf8' });

function lastGoodRun() {
  const path = `repos/${repo}/actions/workflows/card-index.yml/runs?branch=main&status=success&per_page=50`;
  const { workflow_runs: runs } = JSON.parse(gh('api', path));
  // Um fork também pode ter um ramo chamado main.
  const isOurs = ({ event, head_repository: from }) =>
    from?.full_name === repo && ['schedule', 'workflow_dispatch'].includes(event);
  const run = runs.find(isOurs);
  if (!run) throw new Error('não há rodada boa no main. Rode o workflow "Índice de nomes" e publique de novo');
  return run.id;
}

/** O manifesto, se o arquivo é mesmo o que ele descreve. */
function verified(folder) {
  const manifest = JSON.parse(readFileSync(join(folder, MANIFEST), 'utf8'));
  const { format, file, bytes, opened_bytes: openedBytes, sha256, updated_at: updatedAt } = manifest;
  const expect = (what, ok) => {
    if (!ok) throw new Error(`o arquivo não confere: ${what}`);
  };
  expect(`formato ${format}`, format === 1);
  // O cache é para sempre, então o nome tem de mudar com o conteúdo.
  expect(`nome ${file} sem a soma do conteúdo`, file === `cartas-${sha256.slice(0, 16)}.db.gz`);
  expect(`data ${updatedAt}`, !Number.isNaN(Date.parse(updatedAt)));
  const packed = readFileSync(join(folder, file));
  const opened = gunzipSync(packed);
  expect('tamanho', packed.length === bytes && opened.length === openedBytes);
  expect('sha256', createHash('sha256').update(opened).digest('hex') === sha256);
  return manifest;
}

const folder = mkdtempSync(join(tmpdir(), 'grimorio-indice-'));
try {
  const run = lastGoodRun();
  gh('run', 'download', String(run), '--repo', repo, '--name', 'indice-de-nomes', '--dir', folder);
  const { file, updated_at: updatedAt } = verified(folder);
  for (const name of [file, MANIFEST]) copyFileSync(join(folder, name), join(site, name));
  const text = `Índice de nomes com os dados de ${updatedAt.slice(0, 10)}, da rodada ${run}`;
  console.log(text);
  if (process.env.GITHUB_STEP_SUMMARY) appendFileSync(process.env.GITHUB_STEP_SUMMARY, `${text}\n`);
  const days = Math.floor((Date.now() - Date.parse(updatedAt)) / 86_400_000);
  if (days > OLD_DAYS) console.log(`::warning::O índice de nomes tem ${days} dias: a rodada semanal está falhando?`);
} catch (error) {
  console.log(`::error::O site não foi publicado, por causa do índice de nomes: ${error.message.trim().replaceAll('\n', ' ')}`);
  process.exitCode = 1;
} finally {
  rmSync(folder, { recursive: true, force: true });
}
