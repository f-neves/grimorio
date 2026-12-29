// As rodadas de um workflow no main deste repositório, da mais nova para a mais velha.
import { execFileSync } from 'node:child_process';

const repo = process.env.GITHUB_REPOSITORY;
const api = (path) => JSON.parse(execFileSync('gh', ['api', `repos/${repo}/actions/${path}`], { encoding: 'utf8' }));

/** As que são mesmo do main: um fork também pode ter um ramo com esse nome. */
export function ours(runs, repository, workflow, events) {
  const isOurs = ({ path, event, head_branch: branch, head_repository: from }) =>
    path?.split('@')[0] === `.github/workflows/${workflow}` && branch === 'main' && from?.full_name === repository && events.includes(event);
  const known = new Map(runs.filter(isOurs).map((run) => [run.id, run]));
  return [...known.values()].sort((a, b) => b.id - a.id);
}

export function mainRuns(workflow, events, query) {
  const { workflow_runs: runs } = api(`workflows/${workflow}/runs?branch=main&per_page=50&${query}`);
  // A que acabou de chamar este workflow pode ainda não estar na lista.
  const trigger = process.env.TRIGGER_RUN;
  return ours(trigger ? [...runs, api(`runs/${trigger}`)] : runs, repo, workflow, events);
}

/** Se o site do commit `sha` pode sair, com o main em `top` e a rodada do CI dele em `run`. */
export function decide(top, sha, run) {
  if (top !== sha) return { reason: `O main já está em ${top}: quem publica é a rodada dele.` };
  if (run?.status !== 'completed') return { reason: 'O CI do topo do main ainda não terminou: o site sai quando ele ficar verde.' };
  if (run.conclusion !== 'success') {
    return { fails: true, reason: `O site não foi publicado: o CI do topo do main terminou em ${run.conclusion}, na rodada ${run.id}` };
  }
  return { publish: true, reason: `O site é o da rodada ${run.id} do CI` };
}
