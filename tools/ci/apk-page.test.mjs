// A regra da página do APK, contra um GitHub de mentira: node --test tools/ci/apk-page.test.mjs
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { copyFileSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, join } from 'node:path';
import { test } from 'node:test';
import { apkPage, proofResult } from './apk-page.mjs';

const REPO = 'dono/projeto';
const LATEST = 'grimorio-dev-arm64.apk';
const shaOf = (number) => String(number).padStart(40, 'a');
const JOB = { name: 'tudo · Android API 34', conclusion: 'success', steps: [] };
const SEARCH = { ...JOB, name: 'busca · Android API 34' };
const CAMERA = { ...JOB, name: 'câmera · Android API 34' };
const sum = (text) => createHash('sha256').update(text).digest('hex');

/** A página com a 100 no arquivo fixo, como era antes desta regra. */
function world() {
  const folder = mkdtempSync(join(tmpdir(), 'pagina-'));
  const files = new Map();
  let serial = 0;
  const put = (name, text) => files.set(name, { name, text, digest: `sha256:${sum(text)}`, apiUrl: `asset/${name}/${(serial += 1)}` });
  const nameOf = (number) => `grimorio-dev-0.1.0-${number}-arm64.apk`;
  for (const number of [97, 98, 99, 100]) put(nameOf(number), `apk ${number}`);
  put(LATEST, 'apk 100');
  const sim = {
    files, nameOf, runs: { ci: {}, app: { 97: 'success', 98: 'success', 99: 'success', 100: 'success' } }, expired: [], jobs: [JOB, SEARCH, CAMERA], failsRename: false, failsEdit: 0, said: [], logged: [], waits: [],
    // Que pedidos dão erro antes de o GitHub fazer, ou depois de feito, com a resposta cortada. E a lista de trabalhos de cada leitura.
    refuses: () => false, cuts: () => false, listed: (jobs) => jobs,
    body: `**Montagem 100**, commit [aaaaaaa](https://github.com/${REPO}/commit/${shaOf(100)}), de 24/12/2026 às 17:08.\r\n\r\nSHA-256: \`${sum('apk 100')}\`\r\n`,
  };
  const option = (args, name) => args[args.indexOf(name) + 1];
  const runs = (kind, number) => {
    const conclusion = sim.runs[kind][number];
    if (!conclusion) return [];
    const isOver = conclusion !== 'running';
    return [{ id: number, run_number: Number(number), event: 'push', status: isOver ? 'completed' : 'in_progress', conclusion: isOver ? conclusion : null, html_url: `${kind}/${number}`, head_repository: { full_name: REPO } }];
  };
  const gh = (args) => {
    if (sim.refuses(args)) throw new Error('o GitHub recusou');
    const answer = done(args);
    if (sim.cuts(args)) throw new Error('unexpected end of JSON input');
    return answer;
  };
  const done = (args) => {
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
      if (args[1].includes('/jobs')) return JSON.stringify({ jobs: sim.listed(sim.jobs, args[1]) });
      const run = /runs\/(\d+)\/artifacts/.exec(args[1])?.[1];
      if (run) return JSON.stringify({ artifacts: [{ expired: sim.expired.includes(Number(run)) }] });
      if (args[1].includes('status=success')) return JSON.stringify({ workflow_runs: Object.keys(sim.runs.app).filter((number) => sim.runs.app[number] === 'success').flatMap((number) => runs('app', number)) });
      const [, workflow, sha] = /workflows\/(\w+)\.yml\/runs\?head_sha=(\w+)/.exec(args[1]);
      const number = Number(sha.replace(/^a+/, ''));
      return JSON.stringify({ workflow_runs: runs(workflow, number) });
    }
    switch (args[1]) {
      case 'list': return JSON.stringify([{ tagName: 'apk-teste' }]);
      case 'view': return JSON.stringify({ body: sim.body, assets: [...files.values()] });
      case 'edit':
        if (sim.failsEdit === 1) throw new Error('o GitHub não gravou o texto');
        sim.failsEdit -= 1;
        sim.body = option(args, '--notes');
        return '';
      case 'upload': put(basename(args[5]), readFileSync(args[5], 'utf8')); return '';
      case 'download': writeFileSync(join(option(args, '--dir'), option(args, '--pattern')), files.get(option(args, '--pattern')).text); return '';
      case 'delete-asset': assert.ok(files.delete(args[5]), `apagar ${args[5]}`); return '';
      default: throw new Error(args.join(' '));
    }
  };
  // GITHUB_RUN_ID é a rodada do emulador.
  const page = (env = {}) => apkPage({ gh, env: { GITHUB_REPOSITORY: REPO, GITHUB_RUN_ID: '7', GITHUB_RUN_ATTEMPT: '1', ...env }, pause: (time) => sim.waits.push(time), say: (text, isLog) => (isLog ? sim.logged : sim.said).push(text) });
  return Object.assign(sim, {
    page,
    build(number, text = `apk ${number}`) {
      const path = join(folder, nameOf(number));
      writeFileSync(path, text);
      sim.runs.app[number] = 'success';
      page({ CODE: String(number), GITHUB_SHA: shaOf(number) }).add(path);
    },
    start(number, run = '7', over = '100') {
      page({ GITHUB_RUN_ID: run }).started(number, sum(files.get(nameOf(number)).text), over);
    },
    /** As provas do emulador, do começo ao fim. */
    prove(number, run = '7') {
      sim.start(number, run);
      page({ GITHUB_RUN_ID: run }).finished(number);
    },
    builds(chosen) {
      sim.said.length = 0;
      page().builds(chosen);
      // É o que vai ao GITHUB_OUTPUT: só pode ter estas linhas.
      assert.equal(sim.said.length, 1);
      return Object.fromEntries(sim.said[0].split('\n').map((line) => line.split('=')));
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
    sim.start(101);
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
    sim.jobs = [job, SEARCH, CAMERA];
    sim.prove(101);
    isAt(sim, 100);
    assert.match(sim.line(101), expected);
  }
});

test('a câmera libera a página: vermelha, parada ou sem rodar, o topo fica', () => {
  const step = (name) => ({ name, conclusion: 'failure' });
  const failed = { ...CAMERA, conclusion: 'failure' };
  const cases = [
    [{ ...failed, steps: [step('Câmera')] }, /reprovada\*\*.*falhou em Câmera/],
    // Ela não pede nada ao Scryfall: ele fora do ar não a desculpa.
    [{ ...failed, steps: [step('Câmera'), step('O Scryfall respondeu')] }, /reprovada\*\*.*falhou em Câmera/],
    [{ ...failed, steps: [step('Emulador')] }, /sem resultado\*\*.*não terminou: câmera/],
    [{ ...CAMERA, conclusion: 'cancelled' }, /sem resultado\*\*.*não terminou: câmera/],
    [{ ...CAMERA, conclusion: 'skipped' }, /sem resultado\*\*.*não terminou: câmera/],
    [null, /sem resultado\*\*.*não terminou: câmera/],
    [CAMERA, /a do "Baixar o APK"/],
  ];
  for (const [camera, expected] of cases) {
    const sim = world();
    sim.build(101);
    sim.runs.ci[101] = 'success';
    sim.jobs = [JOB, SEARCH, camera].filter(Boolean);
    sim.prove(101);
    isAt(sim, camera === CAMERA ? 101 : 100);
    assert.match(sim.line(101), expected);
  }
});

test('a montagem do Aplicativo que não ficou verde não vai ao topo', () => {
  const sim = world();
  sim.build(101);
  sim.runs.ci[101] = 'success';
  sim.runs.app[101] = 'failure';
  sim.prove(101);
  isAt(sim, 100);
});

test('a mais velha que termina depois não toma o lugar da mais nova', () => {
  const sim = world();
  sim.build(101);
  sim.build(102);
  sim.runs.ci[102] = 'success';
  sim.prove(102);
  isAt(sim, 102);
  sim.runs.ci[101] = 'success';
  sim.prove(101);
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
  assert.deepEqual(sim.builds(), { number: '102', sum: sum('apk 102'), previous: '100' });
  // A que a pessoa pediu no botão vence.
  assert.equal(sim.builds('97').previous, '97');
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
  assert.throws(() => sim.prove(101), /recusou/);
  isAt(sim, 100);
  sim.failsRename = false;
  sim.prove(101);
  isAt(sim, 101);
});

test('arquivo trocado na página não vai ao topo', () => {
  const sim = world();
  sim.build(101);
  sim.runs.ci[101] = 'success';
  sim.start(101);
  sim.files.get(sim.nameOf(101)).text = 'outro';
  assert.throws(() => sim.page().finished(101), /não é o que entrou na página/);
  isAt(sim, 100);
});

test('a mesma montagem refeita passa pelas provas de novo', () => {
  const sim = world();
  sim.build(101);
  sim.runs.ci[101] = 'success';
  sim.prove(101);
  sim.build(101, 'apk 101 refeito');
  isAt(sim, 101);
  assert.match(sim.line(101), /em prova/);
  sim.prove(101);
  assert.equal(sim.fixed(), 'apk 101 refeito');
});

test('o Scryfall fora do ar não reprova nem aprova', () => {
  const steps = [{ name: 'Busca', conclusion: 'failure' }, { name: 'O Scryfall respondeu', conclusion: 'failure' }];
  assert.equal(proofResult([JOB, { ...SEARCH, conclusion: 'failure', steps }, CAMERA]).state, 'missing');
  assert.equal(proofResult([]).state, 'missing');
});

test('o APK do topo venceu: prova por cima da mais nova que ainda tem arquivo, e a página diz qual', () => {
  const sim = world();
  sim.build(101);
  sim.build(102);
  sim.expired = [97, 98, 99, 100];
  const { previous } = sim.builds();
  assert.equal(previous, '101');
  assert.ok(sim.logged.some((line) => line.startsWith('::warning::')));
  sim.runs.ci[102] = 'success';
  sim.start(102, '7', previous);
  sim.page().finished(102);
  isAt(sim, 102);
  assert.match(sim.line(102), /Emulador: \*\*passou\*\*, por cima da 101/);
});

test('nenhuma tem mais arquivo: falha e diz, e a montagem seguinte destrava', () => {
  const sim = world();
  sim.build(101);
  sim.expired = [97, 98, 99, 100];
  assert.throws(() => sim.builds(), /A próxima montagem será provada por cima dela/);
  sim.build(102);
  assert.equal(sim.builds().previous, '101');
});

test('o texto que não gravou depois da troca é acertado, sem perder o resultado', () => {
  const sim = world();
  sim.build(101);
  sim.runs.ci[101] = 'success';
  sim.start(101);
  // Grava o resultado e a aprovação, troca o arquivo e falha ao gravar o texto do topo.
  sim.failsEdit = 3;
  assert.throws(() => sim.page().finished(101), /não gravou/);
  assert.equal(sim.fixed(), 'apk 101');
  assert.equal(sim.top(), 100);
  assert.match(sim.line(101), /aprovada\*\*.*Emulador: \*\*passou\*\*/);
  sim.failsEdit = 0;
  // Quem só lê também vê a troca, e não fala no meio da saída do passo.
  sim.build(102);
  assert.equal(sim.builds().previous, '101');
  sim.page().promote();
  isAt(sim, 101);
  assert.match(sim.body, /CI: \*\*passou\*\*.*\n\nSHA-256/);
});

test('a troca que não gravou o texto não deixa a montagem seguinte apagar a do topo', () => {
  const sim = world();
  sim.build(101);
  sim.runs.ci[101] = 'success';
  sim.start(101);
  sim.failsEdit = 3;
  assert.throws(() => sim.page().finished(101));
  sim.failsEdit = 0;
  for (let number = 102; number < 108; number += 1) sim.build(number);
  isAt(sim, 101);
  assert.ok(sim.files.has(sim.nameOf(101)));
});

test('arquivo fixo que não é de nenhuma montagem: falha com aviso', () => {
  const sim = world();
  sim.build(101);
  const file = sim.files.get(LATEST);
  sim.files.set(LATEST, { ...file, text: 'estranho', digest: `sha256:${sum('estranho')}` });
  assert.throws(() => sim.page().promote(), /nem o de uma montagem aprovada da lista/);
});

test('troca parada entre as duas renomeações: o arquivo fixo volta', () => {
  const sim = world();
  sim.build(101);
  const file = sim.files.get(LATEST);
  sim.files.delete(LATEST);
  sim.files.set('anterior.apk', { ...file, name: 'anterior.apk' });
  sim.page().promote();
  isAt(sim, 100);
});

test('montagem refeita durante a prova: o resultado da outra tentativa não vale', () => {
  const sim = world();
  sim.build(101);
  sim.runs.ci[101] = 'success';
  sim.start(101);
  sim.build(101, 'apk 101 refeito');
  sim.page().finished(101);
  isAt(sim, 100);
  assert.match(sim.line(101), /em prova\*\*.*Emulador: ainda não começou/);
  // Refeita antes de a prova se anunciar: a soma que ela leu já é outra.
  sim.page().started(101, sum('apk 101'), '100');
  sim.page().finished(101);
  isAt(sim, 100);
});

test('outra API ou roteiro solto não aprova', () => {
  const at33 = [JOB, SEARCH, CAMERA].map((job) => ({ ...job, name: job.name.replace('34', '33') }));
  for (const jobs of [at33, [JOB], [{ ...JOB, name: 'fumaça · Android API 34' }]]) {
    const sim = world();
    sim.build(101);
    sim.runs.ci[101] = 'success';
    sim.jobs = jobs;
    sim.prove(101);
    isAt(sim, 100);
    assert.match(sim.line(101), /sem resultado/);
  }
});

test('repetição verde depois de falha vale, e a página diz que falhou antes', () => {
  const sim = world();
  sim.build(101);
  sim.runs.ci[101] = 'success';
  sim.jobs = [{ ...JOB, conclusion: 'failure', steps: [{ name: 'Rede', conclusion: 'failure' }] }, SEARCH, CAMERA];
  sim.prove(101, '7');
  isAt(sim, 100);
  sim.jobs = [JOB, SEARCH, CAMERA];
  sim.prove(101, '8');
  isAt(sim, 101);
  assert.match(sim.line(101), /\*\*passou\*\*.*runs\/8.*tinha \[falhado\]\(\S*runs\/7\)/);
});

test('o arquivo fixo é de uma montagem que não foi aprovada: falha com aviso', () => {
  for (const [ci, job] of [['success', { ...JOB, conclusion: 'cancelled' }], ['failure', JOB]]) {
    const sim = world();
    sim.build(101);
    sim.runs.ci[101] = ci;
    sim.jobs = [job, SEARCH, CAMERA];
    sim.prove(101);
    const file = sim.files.get(sim.nameOf(101));
    sim.files.set(LATEST, { ...sim.files.get(LATEST), text: file.text, digest: file.digest });
    assert.throws(() => sim.page().promote(), /nem o de uma montagem aprovada/);
    assert.equal(sim.top(), 100);
  }
});

test('ao acertar o texto, o CI é relido', () => {
  const sim = world();
  sim.build(101);
  sim.prove(101);
  // A página ainda não viu o CI, e o arquivo já é o dela.
  sim.runs.ci[101] = 'success';
  const file = sim.files.get(sim.nameOf(101));
  sim.files.set(LATEST, { ...sim.files.get(LATEST), text: file.text, digest: file.digest });
  sim.page().promote();
  isAt(sim, 101);
  assert.match(sim.line(101), /CI: \*\*passou\*\*/);
});

/** Vale nas primeiras vezes em que o pedido é este. */
const first = (times, isIt) => (args) => isIt(args) && (times -= 1) >= 0;
const renames = (from, to) => (args) => args[1] === '-X' && args[3].includes(from) && args.includes(`name=${to}`);
const isClean = (sim) => assert.equal(sim.files.has('novo.apk') || sim.files.has('anterior.apk'), false);
/** O arquivo fixo já é o da montagem, e o texto ainda não. */
function misplace(sim, number) {
  const { text, digest } = sim.files.get(sim.nameOf(number));
  sim.files.set(LATEST, { ...sim.files.get(LATEST), text, digest });
}

test('o GitHub fez o que se pediu e cortou a resposta: a troca vale', () => {
  const cuts = {
    'o novo vai ao nome fixo': renames('novo.apk', LATEST),
    'o antigo sai do nome fixo': renames(LATEST, 'anterior.apk'),
    'o envio': (args) => args[1] === 'upload',
    'a retirada do anterior': (args) => args[1] === 'delete-asset',
    'o texto': (args) => args[1] === 'edit',
  };
  for (const [what, isIt] of Object.entries(cuts)) {
    const sim = world();
    sim.build(101);
    sim.runs.ci[101] = 'success';
    let count = 0;
    sim.cuts = (args) => isIt(args) && (count += 1) === 1;
    sim.prove(101);
    assert.ok(count, what);
    isAt(sim, 101);
    isClean(sim);
  }
});

test('o GitHub recusa uma vez, ou corta uma leitura: tenta de novo', () => {
  for (const isIt of [renames('novo.apk', LATEST), renames(LATEST, 'anterior.apk'), (args) => args[1] === 'upload', (args) => args[1] === 'view', (args) => String(args[1]).includes('/ci.yml/')]) {
    const sim = world();
    sim.build(101);
    sim.runs.ci[101] = 'success';
    sim.refuses = first(1, isIt);
    sim.prove(101);
    isAt(sim, 101);
    isClean(sim);
    assert.ok(sim.waits.length);
  }
});

test('o GitHub recusa sempre: tenta poucas vezes, o anterior volta, e a próxima troca limpa a página', () => {
  const sim = world();
  sim.build(101);
  sim.runs.ci[101] = 'success';
  let count = 0;
  sim.refuses = (args) => renames('novo.apk', LATEST)(args) && (count += 1) > 0;
  assert.throws(() => sim.prove(101), /recusou/);
  assert.ok(count > 1 && count < 6, `tentou ${count} vezes`);
  isAt(sim, 100);
  sim.refuses = () => false;
  sim.page().promote();
  isAt(sim, 101);
  isClean(sim);
});

test('a lista de trabalhos atrasa: relê antes de dizer que não terminou', () => {
  for (const late of [[JOB, { ...SEARCH, conclusion: null }, CAMERA], [JOB, CAMERA]]) {
    const sim = world();
    sim.build(101);
    sim.runs.ci[101] = 'success';
    let reads = 0;
    sim.listed = (jobs) => ((reads += 1) < 3 ? late : jobs);
    sim.prove(101);
    isAt(sim, 101);
    assert.equal(reads, 3);
  }
});

test('a lista atrasou demais, e o arquivo já é o da montagem: a próxima leitura acerta a página', () => {
  const sim = world();
  sim.build(101);
  sim.runs.ci[101] = 'success';
  sim.listed = () => [JOB, { ...SEARCH, conclusion: null }, CAMERA];
  sim.prove(101);
  isAt(sim, 100);
  assert.match(sim.line(101), /sem resultado\*\*.*não terminou: busca/);
  misplace(sim, 101);
  const asked = [];
  sim.listed = (jobs, path) => asked.push(path) && jobs;
  sim.page().promote();
  isAt(sim, 101);
  assert.match(asked[0], /runs\/7\/attempts\/1\/jobs/);
});

test('o desencontro não se acerta sem a prova completa, lida da API', () => {
  const red = { ...CAMERA, conclusion: 'failure', steps: [{ name: 'Câmera', conclusion: 'failure' }] };
  const cases = [
    (sim) => { sim.jobs = [JOB, SEARCH, red]; },
    (sim) => { sim.jobs = [JOB, SEARCH]; },
    (sim) => { sim.jobs = [JOB, SEARCH, { ...CAMERA, conclusion: null }]; },
    (sim) => { sim.runs.ci[101] = 'failure'; },
    (sim) => { sim.runs.ci[101] = 'running'; },
    (sim) => { sim.runs.app[101] = 'failure'; },
  ];
  for (const spoil of cases) {
    const sim = world();
    sim.build(101);
    sim.runs.ci[101] = 'success';
    sim.listed = () => [JOB, SEARCH];
    sim.prove(101);
    misplace(sim, 101);
    sim.listed = (jobs) => jobs;
    spoil(sim);
    assert.throws(() => sim.page().promote(), /nem o de uma montagem aprovada/);
    assert.equal(sim.top(), 100);
  }
});

test('com o texto atrasado, a limpeza da lista não apaga a montagem do arquivo fixo', () => {
  const sim = world();
  sim.build(101);
  sim.runs.ci[101] = 'success';
  sim.listed = () => [JOB, SEARCH];
  sim.prove(101);
  misplace(sim, 101);
  for (let number = 102; number < 108; number += 1) sim.build(number);
  assert.ok(sim.files.has(sim.nameOf(101)));
  sim.listed = (jobs) => jobs;
  sim.page().promote();
  isAt(sim, 101);
});

test('o anterior.apk que sobrou sai, mesmo sem troca', () => {
  const sim = world();
  sim.build(101);
  sim.files.set('anterior.apk', { ...sim.files.get(LATEST), name: 'anterior.apk', apiUrl: 'asset/sobra' });
  sim.page().promote();
  isAt(sim, 100);
  isClean(sim);
});
