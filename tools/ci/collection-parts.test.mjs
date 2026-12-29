// Nenhum caso das mudanças da coleção fica de fora: node --test tools/ci/collection-parts.test.mjs
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { DRAWS, PARTS, groupsOf } from './collection-parts.mjs';

const read = (path) => readFileSync(new URL(path, import.meta.url), 'utf8').replaceAll('\r', '');
const script = read('collection-race.mjs');
/** Cada grupo do roteiro, com o nome da lista de casos dele. */
const GROUPS = [.../\nconst GROUPS = \[\n(.*?)\n\];/s.exec(script)[1].matchAll(/^ {2}\['(.*?)', \w+, (\w+)\],$/gm)].map(([, group, list]) => [group, list]);

test('cada grupo está numa parte, e numa só', () => {
  const groups = GROUPS.map(([group]) => group);
  const run = Object.keys(PARTS).flatMap((part) => groupsOf(part, groups));
  assert.deepEqual(run.sort(), [...groups, DRAWS].sort());
  assert.throws(() => groupsOf('adicionar', [...groups, 'novo']), /não são os do roteiro/);
  assert.throws(() => groupsOf('adicionar', groups.slice(1)), /não são os do roteiro/);
  assert.throws(() => groupsOf('outra', groups), /não há a parte/);
});

test('cada lista de casos do roteiro está num grupo, e nenhum caso apaga outro de mesmo nome', () => {
  const lists = [...script.matchAll(/^const (\w+) = \{\n(.*?)^\};/gms)]
    .map(([, name, body]) => [name, [...body.matchAll(/^ {2}(['"`])(.*?)\1: async \(/gm)].map(([, , one]) => one)])
    .filter(([, cases]) => cases.length);
  assert.deepEqual(lists.map(([name]) => name).sort(), GROUPS.map(([, list]) => list).sort());
  for (const [name, cases] of lists) assert.deepEqual(cases.filter((one, at) => cases.indexOf(one) !== at), [], name);
});

test('o ci.yml roda todas as partes', () => {
  const job = /\n  changes:\n(.*?)(?=\n  [a-z-]+:\n|$)/s.exec(read('../../.github/workflows/ci.yml'))[1];
  assert.deepEqual(/\n +part: \[(.*)\]/.exec(job)[1].split(', '), Object.keys(PARTS));
  assert.match(job, /\n +run: node tools\/ci\/collection-race\.mjs crates\/grimorio-web\/dist "parte=\$PART"\n/);
});
