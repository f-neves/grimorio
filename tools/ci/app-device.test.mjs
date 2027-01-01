// A cópia de arquivos do aparelho, contra um adb de mentira: node --test tools/ci/app-device.test.mjs
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import test, { after } from 'node:test';

process.env.ANDROID_HOME ??= 'sem-android';
const { DATABASE, copyDatabase, pull } = await import('./app-device.mjs');
const work = mkdtempSync(join(tmpdir(), 'copia-'));
after(() => rmSync(work, { recursive: true, force: true }));

/** Um aparelho com estes arquivos. `cuts` é o que cada leitura entrega: um número de bytes, uma função, ou tudo. */
function phone(files, cuts = [], onRead = () => {}) {
  const calls = { reads: 0 };
  const call = (kind, command) => {
    const path = /(?:cat|stat -c %s) '([^']+)'|ls (\S+)/.exec(command);
    const data = files[path[1] ?? path[2]];
    if (kind === 'shell' && path[2]) return Buffer.from(data ? `${path[2]}\n` : '');
    if (!data) throw new Error(`No such file: ${command}`);
    if (kind === 'shell') return Buffer.from(`${data.length}\n${createHash('sha256').update(data).digest('hex')}  ${path[1]}\n`);
    const cut = cuts[calls.reads];
    calls.reads += 1;
    const found = typeof cut === 'function' ? cut(data) : data.subarray(0, cut ?? data.length);
    onRead(files);
    return found;
  };
  return { call, calls };
}
/** Um banco de 41 páginas ou mais, como o da rodada que falhou. */
function bank() {
  const file = join(work, 'banco.db');
  rmSync(file, { force: true });
  const db = new DatabaseSync(file);
  db.exec(`CREATE TABLE decks (id INTEGER PRIMARY KEY, name TEXT); WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 2000) INSERT INTO decks SELECT i, printf('%080d', i) FROM n`);
  db.close();
  return readFileSync(file);
}
const count = (db) => {
  const { total } = db.prepare('SELECT count(*) AS total FROM decks').get();
  db.close();
  return total;
};
/** O nome da cópia, numa pasta só do teste. */
const local = (name) => join(work, name);

test('a cópia que chega cortada se repete, e a inteira vale', () => {
  const data = bank();
  const { call, calls } = phone({ [DATABASE]: data }, [data.length - 8_704]);
  const name = local('repetida');
  assert.equal(count(copyDatabase(name, call)), 2_000);
  assert.equal(calls.reads, 2);
  assert.deepEqual(readFileSync(`${name}.db`), data);
  assert.ok(!existsSync(`${name}.db-conferir`));
});

test('sempre cortada, falha em três vezes e diz que foi a cópia', () => {
  const data = bank();
  const { call, calls } = phone({ [DATABASE]: data }, [4_096, 0, 8_192]);
  assert.throws(() => copyDatabase(local('cortada'), call), (error) =>
    /a cópia pelo adb não chegou inteira/.test(error.message) && !/estragado/.test(error.message) && error.message.endsWith(`tem ${data.length} bytes no aparelho, e chegaram 4096, 0, 8192`));
  assert.equal(calls.reads, 3);
});

test('o banco estragado no aparelho falha na primeira cópia, e diz que foi o banco', () => {
  const data = bank();
  const torn = data.subarray(0, data.length - 8_704);
  const zeroed = Buffer.from(data).fill(0xff, 8_192, 16_384);
  for (const [name, broken] of Object.entries({ torn, zeroed, 'not-a-bank': Buffer.alloc(9_000, 'x') })) {
    const { call, calls } = phone({ [DATABASE]: broken });
    assert.throws(() => copyDatabase(local(name), call), /^Error: o banco do aparelho está estragado, e a cópia chegou inteira: /);
    assert.equal(calls.reads, 1);
  }
});

test('o tamanho certo com um byte trocado não passa', () => {
  const swap = (data) => Buffer.from(data).fill(1, 5, 6);
  const { call, calls } = phone({ '/a': Buffer.alloc(100) }, [swap]);
  assert.deepEqual(pull('/a', { call }), Buffer.alloc(100));
  assert.equal(calls.reads, 2);
});

test('o arquivo que ainda crescia no aparelho falha, em vez de se esperar por ele', () => {
  const files = { '/a': Buffer.from('meta') };
  const { call, calls } = phone(files, [2], () => { files['/a'] = Buffer.from('metade'); });
  assert.throws(() => pull('/a', { call }), /mudou no aparelho durante a cópia: tinha 4 bytes, e tem 6/);
  assert.equal(calls.reads, 1);
});

test('o arquivo que não há é erro, e não um banco vazio', () => {
  const { call } = phone({});
  assert.throws(() => copyDatabase(local('falta'), call), /No such file/);
});

test('o diário vem junto e conferido, e a cópia fica como estava no aparelho', () => {
  const file = join(work, 'aberto.db');
  writeFileSync(file, bank());
  const db = new DatabaseSync(file);
  // Com a memória pequena, a gravação que não terminou já está em parte no arquivo.
  db.exec(`PRAGMA cache_size = 1; BEGIN; UPDATE decks SET name = 'pela metade'`);
  const [data, journal] = [readFileSync(file), readFileSync(`${file}-journal`)];
  db.exec('ROLLBACK');
  db.close();
  const { call, calls } = phone({ [DATABASE]: data, [`${DATABASE}-journal`]: journal }, [undefined, 600]);
  const name = local('diario');
  const copy = copyDatabase(name, call);
  assert.equal(calls.reads, 3);
  assert.deepEqual(readFileSync(`${name}.db`), data);
  assert.deepEqual(readFileSync(`${name}.db-journal`), journal);
  assert.equal(copy.prepare(`SELECT count(*) AS total FROM decks WHERE name = 'pela metade'`).get().total, 0);
  assert.equal(count(copy), 2_000);
  assert.ok(!readFileSync(`${name}.db`).equals(data));
});

test('o diário de uma cópia antiga com o mesmo nome não entra na nova', () => {
  const name = local('de-novo');
  writeFileSync(`${name}.db-journal`, 'sobra');
  const { call } = phone({ [DATABASE]: bank() });
  assert.equal(count(copyDatabase(name, call)), 2_000);
  assert.ok(!existsSync(`${name}.db-journal`));
});
