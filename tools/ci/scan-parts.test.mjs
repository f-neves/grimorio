// Nenhum caso da câmera fica de fora: node --test tools/ci/scan-parts.test.mjs
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { test } from 'node:test';
import { PARTS, runPart } from './scan-parts.mjs';

const read = (path) => readFileSync(new URL(path, import.meta.url), 'utf8').replaceAll('\r', '');
const shared = Object.values(PARTS).flat();
/** O que não é roteiro: o que eles usam em comum, e a repartição. */
const HELPERS = ['scan-page.mjs', 'scan-parts.mjs', 'scan-parts.test.mjs'];

test('cada roteiro da página de desenvolvimento está numa parte, e numa só', () => {
  const scripts = readdirSync(new URL('.', import.meta.url)).filter(
    (name) => name.endsWith('.mjs') && !HELPERS.includes(name) && (name.startsWith('scan') || read(name).includes('tools/ci/dev-page.sh')),
  );
  assert.deepEqual([...shared].sort(), scripts.sort());
});

test('o ci.yml roda todas as partes', () => {
  const job = /\n  camera:\n(.*?)(?=\n  [a-z-]+:\n|$)/s.exec(read('../../.github/workflows/ci.yml'))[1];
  const parts = /\n +part: \[(.*)\]/.exec(job)[1].split(', ');
  assert.deepEqual(parts, Object.keys(PARTS));
  assert.match(job, /\n +run: node tools\/ci\/scan-parts\.mjs "\$PART" /);
});

test('dois casos com o mesmo nome: o segundo apagaria o primeiro', () => {
  for (const script of shared) {
    const names = [...read(script).matchAll(/^ {2}(?:async )?(['"`])(.*?)\1(?:\(|:)/gm)].map(([, , name]) => name);
    assert.deepEqual(names.filter((name, at) => names.indexOf(name) !== at), [], script);
  }
});

test('o que falha não para os outros, e reprova a parte', () => {
  const ran = [];
  const failed = runPart('casos', 'pasta', (script) => ran.push(script) > 1);
  assert.deepEqual(ran, PARTS.casos);
  assert.deepEqual(failed, [PARTS.casos[0]]);
  assert.throws(() => runPart('outra', 'pasta', () => true), /não há a parte/);
});
