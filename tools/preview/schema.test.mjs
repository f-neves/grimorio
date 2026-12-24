// Quando a prévia pode voltar à versão anterior: node --test tools/preview/schema.test.mjs
import assert from 'node:assert/strict';
import { mkdtempSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { decide, lastMigration, liveMigration } from './schema.mjs';

/** O que um site que responde assim, uma resposta por pedido, diz do banco dele. */
async function live(...answers) {
  const server = createServer((_, response) => {
    const [status, body] = answers.length > 1 ? answers.shift() : answers[0];
    response.writeHead(status).end(body);
  });
  await new Promise((ok) => server.listen(0, '127.0.0.1', ok));
  try {
    return await liveMigration(`http://127.0.0.1:${server.address().port}`, 3, 1);
  } finally {
    server.close();
  }
}

test('só volta com a mesma última migração', () => {
  assert.equal(decide(6, 6).canReturn, true);
  assert.match(decide(6, 7).reason, /até a migração 6, e o desta, até a 7/);
  assert.equal(decide(7, 6).canReturn, false);
  assert.equal(decide(null, 6).canReturn, false);
});

test('lê a do site no ar, e não inventa a que não veio', async () => {
  assert.equal(await live([200, '{"migration":6}']), 6);
  assert.equal(await live([503, 'fora'], [200, '{"migration":6}']), 6);
  assert.equal(await live([404, 'Arquivo ausente']), null);
  assert.equal(await live([200, '<!doctype html>']), null);
  assert.equal(await live([500, '{"migration":6}']), null);
});

test('a última é a de maior número, sem contar os dados de teste', () => {
  const folder = mkdtempSync(join(tmpdir(), 'migracoes-'));
  for (const name of ['0002.sql', '0010.sql', '0009.sql', 'dados', '0011.txt']) writeFileSync(join(folder, name), '');
  assert.equal(lastMigration(folder), 10);
  assert.ok(lastMigration() >= 6);
});
