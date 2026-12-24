// A regra da página do APK, contra um GitHub de mentira: node --test tools/ci/apk-page.test.mjs
import assert from 'node:assert/strict';
import { copyFileSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, join } from 'node:path';
import { test } from 'node:test';
import { apkPage, proofResult } from './apk-page.mjs';

const REPO = 'dono/projeto';
const LATEST = 'grimorio-dev-arm64.apk';
const shaOf = (number) => String(number).padStart(40, 'a');
const JOB = { name: 'tudo · Android API 34', conclusion: 'success', steps: [] };

/** A página com a 100 no arquivo fixo, como era antes desta regra. */
function world() {
  const folder = mkdtempSync(join(tmpdir(), 'pagina-'));
  const files = new Map();
  const put = (name, text) => files.set(name, { name, text, apiUrl: `asset/${name}/${files.size}` });
  const nameOf = (number) => `grimorio-dev-0.1.0-${number}-arm64.apk`;
  for (const number of [97, 98, 99, 100]) put(nameOf(number), `apk ${number}`);
  put(LATEST, 'apk 100');
  const sim = {
    files, nameOf, runs: { ci: {}, app: {} }, jobs: [JOB], failsRename: false, said: [],
    body: `**Montagem 100**, commit [aaaaaaa](https://github.com/${REPO}/commit/${shaOf(100)}), de 24/12/2026 às 17:08.\r\n\r\nSHA-256: \`${'0'.repeat(64)}\`\r\n`,
  };
  const option = (args, name) => args[args.indexOf(name) + 1];
  const runs = (kind, number) => {
    const conclusion = sim.runs[kind][number];
    if (!conclusion) return [];
    const isOver = conclusion !== 'running';
    return [{ run_number: number, event: 'push', status: isOver ? 'completed' : 'in_progress', conclusion: isOver ? conclusion : null, html_url: `${kind}/${number}`, head_repository: { full_name: REPO } }];
  };
  const gh = (args) => {
    if (args[0] === 'api') {
      if (args[1] === '-X') {
        const name = option(args, '-f').slice('name='.length);
        if (sim.failsRename && name === LATEST && args[3].includes('novo.apk')) throw new Error('o GitHub recusou');
        const file = [...files.values()].find(({ apiUrl }) => apiUrl === args[3]);
        assert.ok(file && !files.has(name), `renomear para ${name}`);
        files.delete(file.name);
        files.set(name, { ...file, name });
        return '';
      }
      if (args[1].includes('/jobs')) return JSON.stringify({ jobs: sim.jobs });
      const [, workflow, sha] = /workflows\/(\w+)\.yml\/runs\?head_sha=(\w+)/.exec(args[1]);
      const number = Number(sha.replace(/^a+/, ''));
      return JSON.stringify({ workflow_runs: runs(workflow, number) });
    }
    switch (args[1]) {
      case 'list': return JSON.stringify([{ tagName: 'apk-teste' }]);
      case 'view': return JSON.stringify({ body: sim.body, assets: [...files.values()] });
      case 'edit': sim.body = option(args, '--notes'); return '';
      case 'upload': put(basename(args[5]), readFileSync(args[5], 'utf8')); return '';
      case 'download': writeFileSync(join(option(args, '--dir'), option(args, '--pattern')), files.get(option(args, '--pattern')).text); return '';
      case 'delete-asset': assert.ok(files.delete(args[5]), `apagar ${args[5]}`); return '';
      default: throw new Error(args.join(' '));
    }
  };
  const page = (env = {}) => apkPage({ gh, env: { GITHUB_REPOSITORY: REPO, GITHUB_RUN_ID: '7', ...env }, say: (text) => sim.said.push(text) });
  return Object.assign(sim, {
    page,
    build(number, text = `apk ${number}`) {
      const path = join(folder, nameOf(number));
      writeFileSync(path, text);
      sim.runs.app[number] = 'success';
      page({ CODE: String(number), GITHUB_SHA: shaOf(number) }).add(path);
    },
    fixed: () => files.get(LATEST)?.text,
    top: () => Number(/\*\*Montagem (\d+)\*\*/.exec(sim.body)[1]),
    line: (number) => sim.body.split('\n').find((line) => line.startsWith(`- **${number}`)),
  });
}

function isAt(sim, number) {
  assert.equal(sim.fixed(), `apk ${number}`);
  assert.equal(sim.top(), number);
}

test('a montagem nova entra em prova, e o arquivo fixo não muda', () => {
  const sim = world();
  sim.build(101);
  isAt(sim, 100);
  assert.match(sim.line(101), /101, em prova\*\*.*grimorio-dev-0\.1\.0-101-arm64\.apk/);
  assert.match(sim.line(100), /a do "Baixar o APK"/);
});

test('troca com o CI antes ou depois do emulador', () => {
  for (const isCiFirst of [true, false]) {
    const sim = world();
    sim.build(101);
    sim.page().started(101);
    sim.runs.ci[101] = isCiFirst ? 'success' : 'running';
    sim.page().promote();
    isAt(sim, 100);
    sim.page().finished(101);
    if (!isCiFirst) {
      isAt(sim, 100);
      assert.match(sim.line(101), /em prova/);
      sim.runs.ci[101] = 'success';
      sim.page().promote();
    }
    isAt(sim, 101);
    assert.equal(sim.files.has('novo.apk') || sim.files.has('anterior.apk'), false);
  }
});

test('reprovada no CI, no emulador ou sem resultado: diz isso, e o topo fica', () => {
  const cases = [
    ['failure', JOB, /reprovada\*\*.*CI: \*\*falhou\*\*/],
    ['success', { ...JOB, conclusion: 'failure', steps: [{ name: 'Tela do deck', conclusion: 'failure' }] }, /reprovada\*\*.*falhou em Tela do deck/],
    ['success', { ...JOB, conclusion: 'cancelled' }, /sem resultado\*\*.*não terminou: tudo/],
    ['cancelled', JOB, /sem resultado\*\*.*CI: cancelado/],
  ];
  for (const [ci, job, expected] of cases) {
    const sim = world();
    sim.build(101);
    sim.runs.ci[101] = ci;
    sim.jobs = [job];
    sim.page().finished(101);
    isAt(sim, 100);
    assert.match(sim.line(101), expected);
  }
});

test('a montagem do Aplicativo que não ficou verde não vai ao topo', () => {
  const sim = world();
  sim.build(101);
  sim.runs.ci[101] = 'success';
  sim.runs.app[101] = 'failure';
  sim.page().finished(101);
  isAt(sim, 100);
});

test('a mais velha que termina depois não toma o lugar da mais nova', () => {
  const sim = world();
  sim.build(101);
  sim.build(102);
  sim.runs.ci[102] = 'success';
  sim.page().finished(102);
  isAt(sim, 102);
  sim.runs.ci[101] = 'success';
  sim.page().finished(101);
  sim.page().promote();
  isAt(sim, 102);
});

test('a mais velha entra na página depois da mais nova: fica de fora', () => {
  const sim = world();
  sim.build(102);
  sim.build(101);
  assert.equal(sim.line(101), undefined);
  assert.equal(sim.files.has(sim.nameOf(101)), false);
});

test('o emulador prova a mais nova por cima da do arquivo fixo', () => {
  const sim = world();
  sim.build(101);
  sim.build(102);
  sim.said.length = 0;
  sim.page().builds();
  assert.deepEqual(sim.said, ['number=102\nprevious=100']);
});

test('guarda as últimas e nunca apaga a do arquivo fixo', () => {
  const sim = world();
  for (let number = 101; number < 110; number += 1) sim.build(number);
  const numbered = [...sim.files.keys()].filter((name) => name !== LATEST).sort();
  assert.deepEqual(numbered, [100, 106, 107, 108, 109].map(sim.nameOf).sort());
  isAt(sim, 100);
});

test('troca recusada no meio: o arquivo fixo volta, e a página não muda de topo', () => {
  const sim = world();
  sim.build(101);
  sim.runs.ci[101] = 'success';
  sim.failsRename = true;
  assert.throws(() => sim.page().finished(101), /recusou/);
  isAt(sim, 100);
  sim.failsRename = false;
  sim.page().finished(101);
  isAt(sim, 101);
});

test('arquivo trocado na página não vai ao topo', () => {
  const sim = world();
  sim.build(101);
  sim.runs.ci[101] = 'success';
  sim.files.get(sim.nameOf(101)).text = 'outro';
  assert.throws(() => sim.page().finished(101), /não é o que entrou na página/);
  isAt(sim, 100);
});

test('a mesma montagem refeita passa pelas provas de novo', () => {
  const sim = world();
  sim.build(101);
  sim.runs.ci[101] = 'success';
  sim.page().finished(101);
  sim.build(101, 'apk 101 refeito');
  isAt(sim, 101);
  assert.match(sim.line(101), /em prova/);
  sim.page().finished(101);
  assert.equal(sim.fixed(), 'apk 101 refeito');
});

test('o Scryfall fora do ar não reprova nem aprova', () => {
  const steps = [{ name: 'Busca', conclusion: 'failure' }, { name: 'O Scryfall respondeu', conclusion: 'failure' }];
  assert.equal(proofResult([JOB, { ...JOB, name: 'busca · Android API 34', conclusion: 'failure', steps }]).state, 'missing');
  assert.equal(proofResult([]).state, 'missing');
});
