// A rodada diária do emulador: qual montagem provar, e com que roteiros.
//
//   node tools/ci/emulator-daily.mjs    imprime `number` e `scripts` para o GITHUB_OUTPUT, ou nada
//                                       se a última montagem boa do main já passou por todos
//
// Não escreve em lugar nenhum: o que já rodou sai dos trabalhos das rodadas de antes. Pede
// GH_TOKEN, GITHUB_REPOSITORY, GITHUB_RUN_ID e GITHUB_REF_NAME.
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

/** Os roteiros que o main não roda a cada montagem, com o arquivo e o que ele pede a mais. */
export const SCRIPTS = [
  ['coleção', 'app-collection.mjs', '6000'],
  ['coleção de 5 mil', 'app-collection.mjs', '5000'],
  ['mudar a coleção', 'app-change.mjs'],
  ['editar a coleção', 'app-edit.mjs'],
  ['adicionar à coleção', 'app-add.mjs'],
  ['seletor', 'app-picker.mjs'],
  ['salvar', 'app-save.mjs'],
  ['salvar sem espaço', 'app-full.mjs'],
  ['exportar', 'app-export.mjs'],
  ['backup', 'app-backup.mjs'],
  ['envio', 'app-send.mjs'],
  ...['arquivos', 'repetidas', 'morte', 'telas', '20 mil linhas'].map((part) => [`importar ${part}`, 'app-import.mjs', part]),
].map(([name, file, extra = '']) => ({ name, file, extra }));

/** A montagem que passou por todos os roteiros nesta rodada, bem ou mal. Sem um deles, nenhuma. */
export function wholeBuild(jobs) {
  const builds = SCRIPTS.map(({ name }) => {
    const job = jobs.find((one) => one.name.startsWith(`${name} · montagem `));
    const ran = job?.steps?.some((step) => step.name === 'Roteiro' && ['success', 'failure'].includes(step.conclusion));
    return ran ? Number(job.name.split(' · montagem ')[1]) : 0;
  });
  return builds.every((build) => build && build === builds[0]) ? builds[0] : 0;
}

/** A montagem a provar, ou zero. `api` lê um endereço do repositório. */
export function choose(api, { repo, run, branch }) {
  const builds = api('actions/workflows/app.yml/runs?branch=main&event=push&status=success&per_page=20').workflow_runs;
  const number = builds.find((build) => build.head_repository?.full_name === repo)?.run_number;
  if (!number) throw new Error('não há montagem boa do main');
  const { workflow_id: workflow } = api(`actions/runs/${run}`);
  const before = api(`actions/workflows/${workflow}/runs?branch=${encodeURIComponent(branch)}&status=completed&per_page=30`).workflow_runs;
  for (const { id } of before.filter((one) => one.id !== Number(run) && one.head_repository?.full_name === repo)) {
    const last = wholeBuild(api(`actions/runs/${id}/jobs?per_page=100`).jobs);
    if (last) return last === number ? 0 : number;
  }
  return number;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const { GITHUB_REPOSITORY: repo, GITHUB_RUN_ID: run, GITHUB_REF_NAME: branch } = process.env;
  const api = (path) => JSON.parse(execFileSync('gh', ['api', `repos/${repo}/${path}`], { encoding: 'utf8', maxBuffer: 1 << 26 }));
  const number = choose(api, { repo, run, branch });
  console.error(number ? `Montagem ${number}` : '::notice::Nenhuma montagem nova desde a última rodada inteira');
  if (number) console.log(`number=${number}\nscripts=${JSON.stringify(SCRIPTS)}`);
}
