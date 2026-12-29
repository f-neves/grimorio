import assert from 'node:assert/strict';
import test from 'node:test';
import { decide, ours } from './runs.mjs';

const REPO = 'dona/grimorio';
const run = (id, changes = {}) => ({
  id,
  path: '.github/workflows/ci.yml',
  event: 'push',
  head_branch: 'main',
  head_repository: { full_name: REPO },
  status: 'completed',
  conclusion: 'success',
  ...changes,
});
const ids = (runs) => ours(runs, REPO, 'ci.yml', ['push']).map(({ id }) => id);

test('só valem as rodadas do main deste repositório, da mais nova para a mais velha', () => {
  const others = [
    run(9, { head_repository: { full_name: 'fulano/grimorio' } }),
    run(8, { event: 'pull_request' }),
    run(7, { head_branch: 'ramo' }),
    run(6, { path: '.github/workflows/card-index.yml' }),
    run(5, { head_repository: null }),
  ];
  assert.deepEqual(ids([run(1), ...others, run(3), run(2, { path: '.github/workflows/ci.yml@main' })]), [3, 2, 1]);
});

test('da mesma rodada vale a cópia lida por último, a de quem chamou', () => {
  const [found, ...rest] = ours([run(1, { status: 'in_progress', conclusion: null }), run(1)], REPO, 'ci.yml', ['push']);
  assert.equal(found.status, 'completed');
  assert.equal(rest.length, 0);
});

test('só publica o topo do main com o CI verde', () => {
  assert.equal(decide('a', 'a', run(1)).publish, true);
  for (const [top, found] of [['b', run(1)], ['a', undefined], ['a', run(1, { status: 'in_progress', conclusion: null })]]) {
    const { publish, fails } = decide(top, 'a', found);
    assert.ok(!publish && !fails);
  }
  for (const conclusion of ['failure', 'cancelled', 'timed_out']) {
    const { publish, fails } = decide('a', 'a', run(1, { conclusion }));
    assert.ok(!publish && fails, conclusion);
  }
});
