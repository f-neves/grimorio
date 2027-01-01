// A página do aplicativo de teste (pré-lançamento "apk-teste"): a montagem nova entra na lista
// como "em prova", e o endereço fixo do "Baixar o APK" só passa a ela depois de CI, Aplicativo e
// Emulador verdes do mesmo commit.
//
//   node tools/ci/apk-page.mjs add <apk>        põe a montagem CODE na lista, em prova
//   node tools/ci/apk-page.mjs builds [n]       imprime a montagem a provar, a soma dela e a que ela
//                                               substitui, que pode vir dita
//   node tools/ci/apk-page.mjs started <n> <soma> <substituída>  escreve que as provas começaram
//   node tools/ci/apk-page.mjs finished <n>     escreve o resultado desta rodada, e faz o promote
//   node tools/ci/apk-page.mjs promote          lê o CI das que esperam, e troca o arquivo fixo
//
// Quem escreve espera a vez no grupo "apk-teste". Pede GH_TOKEN, GITHUB_REPOSITORY e, conforme
// o caso, CODE, GITHUB_SHA, GITHUB_RUN_ID e GITHUB_RUN_ATTEMPT.
//
// O GitHub às vezes faz o que se pediu e corta a resposta, ou responde com a lista de antes. Por
// isso, depois de um erro, o programa olha como ficou lá antes de repetir ou desfazer.
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { copyFileSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const LATEST = 'grimorio-dev-arm64.apk';
// Nomes de passagem do arquivo fixo, na troca.
const NEXT = 'novo.apk';
const PREVIOUS = 'anterior.apk';
const NUMBERED = /^grimorio-dev-.*-(\d+)-arm64\.apk$/;
/** Quantas montagens ficam na página, fora a do arquivo fixo. */
const KEEP = 4;
/** Quantas vezes pede a mesma coisa ao GitHub. A espera cresce a cada uma. */
const TRIES = 4;
const WAIT = 3_000;
const NEW = { state: 'waiting', text: 'ainda não começou' };
/** Os trabalhos do emulator.yml que aprovam uma montagem. Outra API ou roteiro solto não vale. */
const PROOFS = ['tudo · Android API 34', 'busca · Android API 34', 'câmera · Android API 34'];

// Os passos do emulator.yml. Só tem desculpa o roteiro que pede cartas ao Scryfall.
const ONLINE = ['Fumaça', 'Rede', 'Cabeçalhos', 'Busca', 'Lista colada'];
const OFFLINE = ['Troca de versão', 'Tela do deck', 'Abertura presa', 'Saída', 'Passar cartas', 'Câmera'];

/** Algum dos roteiros não aparece na lista, ou aparece sem terminar. */
const isPartial = (jobs) => !PROOFS.every((proof) => jobs.some(({ name, conclusion }) => name === proof && conclusion));

/** O resultado do emulador, pelos passos de cada roteiro: o que falhou, o que o Scryfall estragou e o que nem rodou. */
export function proofResult(jobs) {
  const scripts = jobs.filter(({ name }) => PROOFS.includes(name));
  const absent = PROOFS.filter((proof) => !scripts.some(({ name }) => name === proof));
  const [failed, excused, missing] = [[], [], absent.map((proof) => proof.split(' · ')[0])];
  for (const { name, conclusion, steps = [] } of scripts) {
    if (conclusion === 'success') continue;
    const bad = steps.filter((step) => step.conclusion === 'failure').map((step) => step.name);
    const isDown = bad.includes('O Scryfall respondeu');
    const known = bad.filter((step) => ONLINE.includes(step) || OFFLINE.includes(step));
    if (!known.length) missing.push(name.split(' · ')[0]);
    for (const step of known) (isDown && ONLINE.includes(step) ? excused : failed).push(step);
  }
  const parts = [];
  if (failed.length) parts.push(`**falhou em ${failed.join(', ')}**`);
  if (excused.length) parts.push(`sem resultado em ${excused.join(', ')}, porque o Scryfall estava fora do ar`);
  if (missing.length) parts.push(`não terminou: ${missing.join(', ')}`);
  if (!parts.length) return { state: 'passed', text: '**passou**' };
  return { state: failed.length ? 'failed' : 'missing', text: parts.join('; ') };
}

/** O resultado de um workflow, pela última rodada dele. */
export function runResult(run) {
  if (!run) return { ...NEW };
  if (run.status !== 'completed') return { state: 'running', text: 'em andamento', run: run.html_url };
  if (run.conclusion === 'success') return { state: 'passed', text: '**passou**', run: run.html_url };
  if (run.conclusion === 'cancelled') return { state: 'missing', text: 'cancelado', run: run.html_url };
  return { state: 'failed', text: '**falhou**', run: run.html_url };
}

function verdict({ ci, emulator }) {
  const states = [ci?.state, emulator?.state];
  if (states.includes('failed')) return 'reprovada';
  if (states.every((state) => state === 'passed')) return 'aprovada';
  if (states.includes('missing')) return 'sem resultado';
  return 'em prova';
}

const STATE = /<!-- estado (.*) -->/;
const digestOf = (asset) => /^sha256:([0-9a-f]{64})$/.exec(asset?.digest ?? '')?.[1];
const numberOf = (name) => Number(NUMBERED.exec(name)?.[1] ?? 0);

/** O que a página guarda. A de antes desta regra só dizia a montagem do arquivo fixo. */
export function readState(body, assets) {
  const kept = STATE.exec(body)?.[1];
  if (kept) return JSON.parse(kept);
  const old = /\*\*Montagem (\d+)\*\*, commit \[[^\]]*\]\(\S*\/commit\/([0-9a-f]{40})\), de ([^\n]*)\./.exec(body);
  const sha256 = /SHA-256: `([0-9a-f]{64})`/.exec(body)?.[1];
  const builds = assets.map((asset) => ({ number: numberOf(asset.name), file: asset.name, sha256: digestOf(asset) })).filter(({ number }) => number);
  builds.sort((a, b) => b.number - a.number);
  if (!old || !sha256) return { top: null, builds };
  const top = { number: Number(old[1]), commit: old[2], at: old[3], sha256 };
  return { top, builds: builds.map((build) => (build.number === top.number ? { ...build, ...top } : build)) };
}

export function writeBody({ top, builds }, page, tag) {
  const commit = (sha) => `commit [${sha.slice(0, 7)}](${page}/commit/${sha})`;
  const file = (name) => `${page}/releases/download/${tag}/${name}`;
  const link = ({ text, run }) => (run ? `${text} ([rodada](${run}))` : text);
  const proofs = ({ ci, emulator }) => {
    const over = emulator.over ? `, por cima da ${emulator.over}` : '';
    const before = emulator.failedRun ? ` Antes, esta montagem tinha [falhado](${emulator.failedRun}) no emulador.` : '';
    return `CI: ${link(ci)}. Emulador: ${link({ ...emulator, text: emulator.text + over })}.${before}`;
  };
  const lines = [];
  if (top) {
    lines.push(`**Montagem ${top.number}**, ${commit(top.commit)}, de ${top.at}.`);
    lines.push(`### [Baixar o APK](${file(LATEST)})`);
  } else {
    lines.push('Nenhuma montagem passou nas provas ainda.');
  }
  lines.push('Aplicativo de teste, para celular de 64 bits com Android 8 ou mais novo. Instala ao lado do aplicativo atual, com dados próprios, e por cima do teste anterior.');
  if (top) {
    if (top.ci) lines.push(proofs(top));
    lines.push(`SHA-256: \`${top.sha256}\``);
  }
  lines.push('### Montagens');
  lines.push('O "Baixar o APK" só muda para uma montagem nova depois de ela passar no CI e no emulador. O emulador usa a versão x86_64 da mesma montagem, com Android 14.');
  lines.push(builds.map((build) => {
    const isTop = build.number === top?.number && build.sha256 === top.sha256;
    const what = isTop ? ', a do "Baixar o APK"' : build.ci ? `, ${verdict(build)}` : '';
    const from = build.commit ? `${commit(build.commit)}, de ${build.at}. ` : '';
    return `- **${build.number}${what}**: ${from}${build.ci ? `${proofs(build)} ` : ''}[Arquivo](${file(build.file)})`;
  }).join('\n'));
  lines.push('Para voltar a uma montagem mais velha, desinstale antes o aplicativo de teste: o Android não instala uma versão menor por cima. Os dados dele se perdem.');
  lines.push(`<!-- estado ${JSON.stringify({ top, builds })} -->`);
  return `${lines.join('\n\n')}\n`;
}

const sleep = (time) => Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, time);
const sumOf = (path) => createHash('sha256').update(readFileSync(path)).digest('hex');

/** `gh` recebe os argumentos e devolve o que o programa escreveu. `say` com `true` não entra na saída do passo. */
export function apkPage({ gh, env, say = console.log, now = new Date(), pause = sleep }) {
  const repo = env.GITHUB_REPOSITORY;
  const tag = env.APK_PAGE_TAG || 'apk-teste';
  const page = `https://github.com/${repo}`;
  const thisRun = `${page}/actions/runs/${env.GITHUB_RUN_ID}`;
  /** Faz. No erro, espera e olha se ficou feito assim mesmo; se não, repete, e desiste com o último erro. */
  function insist(act, isDone = () => false) {
    for (let tries = 1; ; tries += 1) {
      try {
        return act();
      } catch (error) {
        if (tries < TRIES) pause(tries * WAIT);
        if (isDone()) {
          say(`O GitHub deu erro, mas fez o que foi pedido: ${error.message}`, true);
          return undefined;
        }
        if (tries === TRIES) throw error;
      }
    }
  }
  const api = (path) => insist(() => JSON.parse(gh(['api', `repos/${repo}/${path}`])));
  const release = (...args) => gh(['release', args[0], tag, '--repo', repo, ...args.slice(1)]);
  const view = (field) => insist(() => JSON.parse(release('view', '--json', field))[field]);
  const assets = () => view('assets');
  const find = (name) => assets().find((asset) => asset.name === name);
  const drop = (name) => insist(() => release('delete-asset', name, '--yes'), () => !find(name));
  const rename = ({ apiUrl }, name) =>
    insist(() => gh(['api', '-X', 'PATCH', apiUrl, '-f', `name=${name}`, '--silent']), () => find(name)?.apiUrl === apiUrl);
  const upload = (path, sha256) => insist(() => release('upload', path, '--clobber'), () => sumAt(basename(path)) === sha256);
  let body = '';
  const readBody = () => view('body').replaceAll('\r', '');
  function load() {
    body = readBody();
    return readState(body, assets());
  }
  function save(state) {
    const text = writeBody(state, page, tag);
    if (text.trim() !== body.trim()) insist(() => release('edit', '--notes', text), () => readBody().trim() === text.trim());
    body = text;
  }

  /** Troca o arquivo fixo. Ele só sai do lugar com o novo já enviado, e volta se a troca falhar. */
  function swap(build) {
    const folder = mkdtempSync(join(tmpdir(), 'apk-'));
    try {
      insist(() => release('download', '--pattern', build.file, '--dir', folder, '--clobber'));
      const found = sumOf(join(folder, build.file));
      if (found !== build.sha256) throw new Error(`o arquivo da montagem ${build.number} não é o que entrou na página: ${found}`);
      copyFileSync(join(folder, build.file), join(folder, NEXT));
      upload(join(folder, NEXT), build.sha256);
    } finally {
      rmSync(folder, { recursive: true, force: true });
    }
    const next = insist(() => {
      const asset = find(NEXT);
      if (!asset) throw new Error(`o ${NEXT} não chegou à página`);
      return asset;
    });
    try {
      const current = find(LATEST);
      if (current) {
        if (find(PREVIOUS)) drop(PREVIOUS);
        rename(current, PREVIOUS);
      }
      rename(next, LATEST);
    } catch (error) {
      // Só volta o anterior se o nome fixo estiver vago.
      try {
        restore();
      } catch (undo) {
        say(`::warning::O arquivo anterior não voltou: ${undo.message}`, true);
      }
      if (sumAt(LATEST) !== build.sha256) throw error;
    }
  }

  const lastRun = (workflow, commit, isIt) =>
    api(`actions/workflows/${workflow}/runs?head_sha=${commit}&branch=main&per_page=100`).workflow_runs.find(
      (run) => run.head_repository?.full_name === repo && run.event !== 'pull_request' && isIt(run),
    );

  /** A soma de um arquivo da página, ou nada se ele não está lá. */
  function sumAt(name) {
    const asset = find(name);
    if (!asset || digestOf(asset)) return digestOf(asset);
    const folder = mkdtempSync(join(tmpdir(), 'apk-'));
    try {
      insist(() => release('download', '--pattern', name, '--dir', folder, '--clobber'));
      return sumOf(join(folder, name));
    } finally {
      rmSync(folder, { recursive: true, force: true });
    }
  }
  /**
   * O texto acompanha o arquivo fixo, se uma troca parou no meio. Só uma montagem aprovada pode
   * estar lá. Devolve se os dois combinam. Com `isFresh`, relê as provas dela na API.
   */
  function align(state, isFresh = false) {
    const sum = sumAt(LATEST);
    if (!sum || sum === state.top?.sha256) return true;
    const build = state.builds.find(({ sha256, commit }) => commit && sha256 === sum);
    if (build?.ci && isFresh) {
      refresh(build);
      if (!isBuilt(build)) return false;
    }
    if (!build?.ci || verdict(build) !== 'aprovada') return false;
    const { file, ...top } = build;
    state.top = top;
    say(`O arquivo do "Baixar o APK" já era o da montagem ${build.number}: acertei o texto`, true);
    return true;
  }
  /** O que faltou desfazer numa troca parada entre as duas renomeações. */
  function restore() {
    const now = assets();
    const kept = now.find(({ name }) => name === PREVIOUS);
    if (kept && !now.some(({ name }) => name === LATEST)) rename(kept, LATEST);
  }
  /** Tira os nomes de passagem. Só depois de o arquivo fixo e o texto combinarem: até ali, o anterior pode fazer falta. */
  function tidy() {
    try {
      const names = assets().map(({ name }) => name);
      if (names.includes(LATEST)) for (const name of [NEXT, PREVIOUS]) if (names.includes(name)) drop(name);
    } catch (error) {
      say(`::warning::Sobrou arquivo de passagem na página, e a próxima troca o tira: ${error.message}`, true);
    }
  }

  const ciOf = ({ commit }) => runResult(lastRun('ci.yml', commit, ({ event }) => event === 'push'));
  const isBuilt = ({ number, commit }) => runResult(lastRun('app.yml', commit, (run) => run.run_number === number)).state === 'passed';
  /** Os trabalhos de uma tentativa do emulador: a lista dela traz também os que não se repetiram. */
  const jobsOf = (run, attempt) => api(`actions/runs/${run}/attempts/${attempt}/jobs?per_page=100`).jobs;
  /** Relê o CI e, se a prova ficou sem resultado, os roteiros da tentativa que a escreveu. */
  function refresh(build) {
    build.ci = ciOf(build);
    const { state, run, attempt, sum } = build.emulator;
    if (state !== 'missing' || !attempt || sum !== build.sha256) return;
    build.emulator = { ...build.emulator, ...proofResult(jobsOf(run.split('/').at(-1), attempt)) };
  }

  /** A montagem ainda tem o APK x86_64, que o GitHub apaga depois de 90 dias. */
  const hasFile = (run) => run && api(`actions/runs/${run.id}/artifacts?name=apk-x86_64`).artifacts.some(({ expired }) => !expired);
  /** A montagem por baixo da nova: a do arquivo fixo, que é a do celular, ou a mais nova que ainda dê para instalar. */
  function previousOf(number, { top, builds }) {
    const passed = [top, ...builds.filter((build) => build.ci && verdict(build) === 'aprovada')];
    for (const build of passed) {
      if (!build || build.number >= number) continue;
      if (hasFile(lastRun('app.yml', build.commit, (run) => run.run_number === build.number && run.conclusion === 'success'))) return build.number;
    }
    const older = api('actions/workflows/app.yml/runs?branch=main&status=success&per_page=100').workflow_runs.filter(
      (run) => run.head_repository?.full_name === repo && run.event !== 'pull_request' && run.run_number < number,
    );
    // Os arquivos vencem dos mais velhos para os mais novos.
    const found = older.sort((a, b) => b.run_number - a.run_number).slice(0, 5).find(hasFile);
    if (!found) throw new Error(`nenhuma montagem antes da ${number} tem mais o APK do emulador. A próxima montagem será provada por cima dela`);
    if (top && top.number < number) say(`::warning::O APK da montagem do "Baixar o APK" já venceu: a prova é por cima da ${found.run_number}`, true);
    return found.run_number;
  }

  function promote(state) {
    restore();
    if (!align(state, true)) throw new Error('o arquivo do "Baixar o APK" não é o que a página diz, nem o de uma montagem aprovada da lista. Confira a página à mão');
    // Da mais nova para a mais velha: a que já ficou para trás não volta ao arquivo fixo.
    const isAhead = ({ number, sha256, commit }) =>
      commit && (!state.top || number > state.top.number || (number === state.top.number && sha256 !== state.top.sha256));
    const waiting = state.builds.filter((build) => build.ci && isAhead(build));
    for (const build of waiting) refresh(build);
    const best = waiting.find((build) => verdict(build) === 'aprovada' && isBuilt(build));
    if (best) {
      // Se a troca parar no meio, a página já diz que esta foi aprovada.
      save(state);
      swap(best);
      const { file, ...top } = best;
      state.top = top;
      say(`O "Baixar o APK" passou à montagem ${best.number}`);
    } else {
      say(`O "Baixar o APK" fica na montagem ${state.top?.number ?? 'nenhuma'}`);
    }
    for (const build of waiting) say(`Montagem ${build.number}: ${verdict(build)}`);
    save(state);
    tidy();
  }

  const listed = (state, number) => state.builds.find((one) => one.ci && one.number === Number(number));

  return {
    add(apk) {
      const number = Number(env.CODE);
      const file = basename(apk);
      if (!number || numberOf(file) !== number) throw new Error(`${file} não é o APK da montagem ${env.CODE}`);
      const tags = JSON.parse(gh(['release', 'list', '--repo', repo, '--limit', '100', '--json', 'tagName']));
      if (!tags.some(({ tagName }) => tagName === tag)) {
        release('create', '--prerelease', '--target', env.GITHUB_SHA, '--title', 'Aplicativo de teste', '--notes', 'Em preparo.');
      }
      const state = load();
      // Com o texto errado, a limpeza de baixo apagaria a montagem do arquivo fixo.
      if (!align(state)) say('::warning::O arquivo do "Baixar o APK" não é o que a página diz');
      const newest = state.builds[0]?.number ?? 0;
      if (newest > number) {
        say(`A página já tem a montagem ${newest}, mais nova que a ${number}.`);
        return;
      }
      const sha256 = sumOf(apk);
      upload(apk, sha256);
      const at = new Intl.DateTimeFormat('pt-BR', { dateStyle: 'short', timeStyle: 'short', timeZone: 'America/Sao_Paulo' }).format(now).replace(', ', ' às ');
      const build = { number, commit: env.GITHUB_SHA, at, file, sha256, ci: { ...NEW }, emulator: { ...NEW } };
      const others = state.builds.filter((one) => one.number !== number);
      const fixed = sumAt(LATEST);
      const isKept = (one, i) => i < KEEP - 1 || one.number === state.top?.number || (fixed && one.sha256 === fixed);
      state.builds = [build, ...others.filter(isKept)];
      save(state);
      // Depois da página, para ela nunca apontar para um arquivo que já saiu.
      const names = new Set(assets().map(({ name }) => name));
      for (const { file: old } of others.filter((one, i) => !isKept(one, i))) if (names.has(old)) drop(old);
      say(`${page}/releases/tag/${tag}`);
    },
    builds(chosen) {
      const state = load();
      align(state);
      if (!state.builds.length) throw new Error('a página não tem montagem nenhuma');
      const [{ number, sha256 = '' }] = state.builds;
      say(`number=${number}\nsum=${sha256}\nprevious=${chosen || previousOf(number, state)}`);
    },
    started(number, sum, over) {
      const state = load();
      const build = listed(state, number);
      if (!build || build.sha256 !== sum) {
        say(`::notice::A montagem ${number} saiu da lista ou foi refeita: esta prova não é dela`);
        return;
      }
      const failedRun = build.emulator.state === 'failed' ? build.emulator.run : build.emulator.failedRun;
      build.emulator = { state: 'running', text: 'em andamento', run: thisRun, sum, over, failedRun };
      save(state);
    },
    finished(number) {
      const attempt = Number(env.GITHUB_RUN_ATTEMPT);
      let jobs = jobsOf(env.GITHUB_RUN_ID, attempt);
      // Quando este passo roda, os roteiros já acabaram: quem falta é a lista, que atrasa.
      for (let tries = 1; isPartial(jobs) && tries < TRIES; tries += 1) {
        pause(tries * WAIT);
        jobs = jobsOf(env.GITHUB_RUN_ID, attempt);
      }
      const state = load();
      const build = listed(state, number);
      // Refeita a montagem, ou começada outra prova dela, a marca desta rodada não está mais lá.
      const { run, sum, over, state: before, failedRun } = build?.emulator ?? {};
      if (run !== thisRun || sum !== build.sha256) {
        say(`::notice::A montagem ${number} mudou durante a prova: o resultado desta rodada não vale para ela`);
        return;
      }
      build.emulator = { ...proofResult(jobs), run, attempt, sum, over, failedRun: before === 'failed' ? run : failedRun };
      // Antes da troca: se ela falhar, o resultado não se perde.
      save(state);
      promote(state);
    },
    promote() {
      promote(load());
    },
  };
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [command, ...args] = process.argv.slice(2);
  const gh = (list) => execFileSync('gh', list, { encoding: 'utf8', maxBuffer: 1 << 26, stdio: ['ignore', 'pipe', 'inherit'] });
  // O aviso vai ao registro, e não à saída do passo.
  const say = (text, isLog) => (isLog ? console.error(text) : console.log(text));
  const commands = apkPage({ gh, env: process.env, say });
  if (!Object.hasOwn(commands, command)) {
    console.log('::error::uso: apk-page.mjs add <apk> | builds [n] | started <n> <soma> <substituída> | finished <n> | promote');
    process.exit(2);
  }
  try {
    commands[command](...args);
  } catch (error) {
    console.log(`::error::Página do APK, ${command}: ${error.message.replaceAll('\n', ' ')}`);
    process.exit(1);
  }
}
