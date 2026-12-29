// Diz se o site pode sair: este commit ainda é o topo do main, e o CI dele está verde. Escreve
// `current=true` e a rodada do CI em `run`, na saída do passo. Se ainda não é a hora, só conta
// por quê; com o CI do topo vermelho, falha.
import { execFileSync } from 'node:child_process';
import { appendFileSync } from 'node:fs';
import { decide, mainRuns } from './runs.mjs';

const { GITHUB_SHA: sha, GITHUB_SERVER_URL: server, GITHUB_REPOSITORY: repo, GITHUB_OUTPUT: output, GITHUB_STEP_SUMMARY: summary } = process.env;

const top = execFileSync('git', ['ls-remote', `${server}/${repo}`, 'refs/heads/main'], { encoding: 'utf8' }).split('\t')[0];
if (!/^[0-9a-f]{40}$/.test(top)) throw new Error('o topo do main não veio');
const run = mainRuns('ci.yml', ['push'], `head_sha=${sha}`).find(({ head_sha: head }) => head === sha);

const { publish, fails, reason } = decide(top, sha, run);
console.log(`${fails ? '::error::' : ''}${reason}`);
if (publish && output) appendFileSync(output, `current=true\nrun=${run.id}\n`);
if (!publish && summary) appendFileSync(summary, `${reason}\n`);
if (fails) process.exitCode = 1;
