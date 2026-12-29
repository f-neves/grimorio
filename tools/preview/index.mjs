// Põe no site o índice de nomes e o de impressões da última rodada boa do workflow "Índice de
// nomes" no main. Sem rodada boa ou com arquivo que não confere, falha: o site não sai sem o
// de nomes. O de impressões pode faltar, se a rodada é de antes dele ou de outro formato.
//
//   node tools/preview/index.mjs <pasta do site>
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { appendFileSync, copyFileSync, existsSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { gunzipSync } from 'node:zlib';
import { NAMES, PRINTS, warnIfOld } from './indexes.mjs';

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
function verified(folder, index) {
  const manifest = JSON.parse(readFileSync(join(folder, index.manifest), 'utf8'));
  const { format, file, bytes, opened_bytes: openedBytes, sha256, updated_at: updatedAt } = manifest;
  const expect = (what, ok) => {
    if (!ok) throw new Error(`o arquivo ${index.what} não confere: ${what}`);
  };
  expect(`formato ${format}`, format === index.format);
  // O cache é para sempre, então o nome tem de mudar com o conteúdo.
  expect(`nome ${file} sem a soma do conteúdo`, file === `${index.prefix}-${sha256.slice(0, 16)}.db.gz`);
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
  for (const index of [NAMES, PRINTS]) {
    if (index === PRINTS && !existsSync(join(folder, index.manifest))) {
      console.log(`::warning::O site sai sem o índice de impressões: a rodada ${run} não tem o ${index.manifest}`);
      continue;
    }
    const { file, updated_at: updatedAt } = verified(folder, index);
    for (const name of [file, index.manifest]) copyFileSync(join(folder, name), join(site, name));
    const text = `Índice ${index.what} com os dados de ${updatedAt.slice(0, 10)}, da rodada ${run}`;
    console.log(text);
    if (process.env.GITHUB_STEP_SUMMARY) appendFileSync(process.env.GITHUB_STEP_SUMMARY, `${text}\n\n`);
    warnIfOld(index, updatedAt, 'a rodada semanal está falhando?');
  }
} catch (error) {
  console.log(`::error::O site não foi publicado, por causa dos índices de cartas: ${error.message.trim().replaceAll('\n', ' ')}`);
  process.exitCode = 1;
} finally {
  rmSync(folder, { recursive: true, force: true });
}
