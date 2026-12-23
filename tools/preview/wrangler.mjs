// Roda o wrangler sem copiar nada do que ele escreve: com o token recusado, ele mostra o
// nome e o número da conta, e o registro do CI é público. Sai só o resultado, a classe do
// erro e os códigos numéricos.
//
//   node tools/preview/wrangler.mjs <argumentos do wrangler>
import { spawnSync } from 'node:child_process';
import { join } from 'node:path';

const PROGRAM = process.env.WRANGLER_PROGRAM ?? join(import.meta.dirname, 'node_modules/wrangler/bin/wrangler.js');
// A primeira que casar vale.
const CLASSES = [
  ['Erro de autenticação: confira o token, a permissão e a validade dele', /authenticat|unauthorized|not logged in|api token|\[code: (10000|9106|9109|10001)\]/i],
  ['Erro de rede: rode este job de novo', /fetch failed|ENOTFOUND|ECONN|ETIMEDOUT|EAI_AGAIN|timed? ?out|\b(502|503|504)\b/i],
  ['Não há versão anterior', /could not find stable/i],
  ['Erro de configuração: confira o wrangler.jsonc e a pasta do site', /configuration|wrangler\.jsonc|unexpected fields|does not exist|unknown argument/i],
];

const [command] = process.argv.slice(2);
const { status, signal, error, stdout, stderr } = spawnSync(process.execPath, [PROGRAM, ...process.argv.slice(2)], {
  cwd: import.meta.dirname,
  encoding: 'utf8',
  maxBuffer: 1 << 26,
  // Menos que o prazo de cada passo, para dar tempo de contar o que houve.
  timeout: 150_000,
});
if (status === 0) {
  console.log(`wrangler ${command}: feito`);
} else {
  const text = `${stdout}${stderr}`;
  const kind = CLASSES.find(([, pattern]) => pattern.test(text))?.[0] ?? 'Erro desconhecido';
  const codes = [...new Set([...text.matchAll(/\[code: (\d{1,6})\]/g)].map(([, code]) => code))].join(', ');
  const ending = error?.code ?? signal ?? status;
  console.log(`::error::wrangler ${command}: falhou (saída ${ending}${codes && `, código ${codes}`}). ${kind}`);
  process.exitCode = 1;
}
