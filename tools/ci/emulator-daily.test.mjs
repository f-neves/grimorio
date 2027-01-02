// A rodada diária do emulador: node --test tools/ci/emulator-daily.test.mjs
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { test } from 'node:test';
import { SCRIPTS, choose, wholeBuild } from './emulator-daily.mjs';

const REPO = 'dono/projeto';
const here = { full_name: REPO };
const jobs = (build, results = {}) => [
  { name: 'Montagem', steps: [{ name: 'Montagem', conclusion: 'success' }] },
  ...SCRIPTS.map(({ name }) => ({ name: `${name} · montagem ${build}`, steps: [{ name: 'Roteiro', conclusion: name in results ? results[name] : 'success' }] })),
];
/** Um GitHub com estas montagens e estas rodadas diárias, da mais nova para a mais velha. */
const github = (builds, runs) => (path) => {
  if (path.startsWith('actions/workflows/app.yml/')) return { workflow_runs: builds.map((run_number) => ({ run_number, head_repository: here })) };
  if (path === 'actions/runs/99') return { workflow_id: 7 };
  if (path.startsWith('actions/workflows/7/')) return { workflow_runs: [99, ...runs.keys()].map((id) => ({ id, head_repository: here })) };
  return { jobs: runs[Number(/^actions\/runs\/(\d+)\/jobs/.exec(path)[1])] };
};
const chosen = (builds, ...runs) => choose(github(builds, runs), { repo: REPO, run: '99', branch: 'main' });
const SKIPPED = [{ name: 'Montagem', steps: [] }, { name: 'Roteiros', steps: [] }];

test('roda a montagem nova, e pula a que já passou por todos, mesmo com falha', () => {
  assert.equal(chosen([12, 11]), 12);
  assert.equal(chosen([12, 11], jobs(11)), 12);
  assert.equal(chosen([12], jobs(12)), 0);
  assert.equal(chosen([12], jobs(12, { backup: 'failure' })), 0);
  assert.equal(chosen([12], SKIPPED, SKIPPED, jobs(12)), 0);
});

test('a rodada em que um roteiro não chegou a rodar não conta', () => {
  for (const conclusion of ['skipped', 'cancelled', null]) assert.equal(chosen([12], jobs(12, { salvar: conclusion })), 12);
  assert.equal(chosen([12], jobs(12).slice(0, -1)), 12);
  assert.equal(chosen([12], jobs(12, { salvar: 'skipped' }), jobs(12)), 0);
  assert.equal(wholeBuild(SKIPPED), 0);
});

test('sem montagem boa, é erro, e não uma rodada pulada', () => {
  assert.throws(() => chosen([]), /não há montagem boa/);
});

test('cada roteiro do emulator.yml roda a cada montagem, todo dia, ou está entre os que ficam no botão', () => {
  const workflow = readFileSync(new URL('../../.github/workflows/emulator.yml', import.meta.url), 'utf8');
  const options = /\n +options: \[(fumaça.*)\]/.exec(workflow)[1].split(', ');
  const always = ['tudo', 'fumaça', 'troca de versão', 'tela do deck', 'abertura presa', 'rede', 'saida', 'cabecalhos', 'passar cartas', 'busca', 'lista', 'câmera'];
  const byHand = ['salvar sem espaço em exFAT', 'WebView antigo', 'provas da página'];
  const daily = [...new Set(SCRIPTS.map(({ name }) => (name.startsWith('importar ') ? 'importar' : name)))];
  assert.deepEqual([...always, ...byHand, ...daily].sort(), options.sort());
  const parts = JSON.parse(/inputs\.script == 'importar' && '(\[.*?\])'/.exec(workflow)[1]);
  assert.deepEqual(SCRIPTS.map(({ name }) => name).filter((name) => name.startsWith('importar ')).sort(), parts.sort());
  for (const { file } of SCRIPTS) assert.ok(existsSync(new URL(file, import.meta.url)), file);
});
