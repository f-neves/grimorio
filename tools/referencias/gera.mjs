// Grava as referências do grimorio-core: roda o TypeScript atual do site e do
// aplicativo sobre entradas inventadas e guarda entrada e saída em JSON.
//
//   node tools/referencias/gera.mjs <pasta do site> <pasta do aplicativo>
//
// Só lê os dois projetos. Onde a saída dos dois difere, o caso guarda as duas.
// Usa o esbuild que o site já tem instalado.
import { createRequire } from 'node:module';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { cases } from './casos.mjs';

const [site, app] = process.argv.slice(2).map((p) => resolve(p));
if (!site || !app) throw new Error('uso: node gera.mjs <pasta do site> <pasta do aplicativo>');
const esbuild = createRequire(join(site, 'package.json'))('esbuild');

// Componentes: a regra mora na tela. Lê-se o que ela mostraria.
const SCREEN = ['ManaCurve', 'DeckStats'];
const PURE = ['textNormalize', 'cardMeta', 'formatRules', 'cardSort', 'deckImport', 'csv'];

/** Aceita qualquer uso: serve de tema, ícone e biblioteca de tela. */
const ANYTHING = `
  const any = new Proxy(function () {}, { get: (_, k) => (k === Symbol.toPrimitive ? () => 0 : any), apply: () => any });
  module.exports = Object.create(any);`;
const REACT = `
  export const jsx = (type, props, key) => ({ type, props, key });
  export const [jsxs, Fragment] = [jsx, 'Fragment'];
  export const useState = (first) => [typeof first === 'function' ? 1000 : first, () => {}];
  export const useEffect = () => {};
  export default { Fragment };`;

/** Troca banco, rede, reconhecimento e tela por um módulo vazio: as regras daqui não os chamam. */
const withoutIo = {
  name: 'sem-io',
  setup(build) {
    build.onResolve({ filter: /.*/ }, ({ path, kind }) => {
      const name = path.split('/').at(-1);
      if (kind === 'entry-point' || [...PURE, ...SCREEN].includes(name)) return undefined;
      return { path, namespace: /^react($|\/)/.test(path) ? 'react' : 'vazio' };
    });
    build.onLoad({ filter: /.*/, namespace: 'vazio' }, () => ({ contents: ANYTHING, loader: 'js' }));
    build.onLoad({ filter: /.*/, namespace: 'react' }, () => ({ contents: REACT, loader: 'js' }));
  },
};

async function load(root) {
  const { outputFiles } = await esbuild.build({
    stdin: {
      contents: [...PURE, ...SCREEN.map((m) => `components/${m}`)]
        .map((path) => `export * as ${path.split('/').at(-1)} from './${path}';`)
        .join('\n'),
      resolveDir: join(root, 'src'),
      loader: 'ts',
    },
    bundle: true,
    write: false,
    format: 'esm',
    jsx: 'automatic',
    logLevel: 'error',
    plugins: [withoutIo],
  });
  return import(`data:text/javascript;base64,${Buffer.from(outputFiles[0].contents).toString('base64')}`);
}

const sources = { site: await load(site), app: await load(app) };
// JSON não tem infinito.
const plain = (value) =>
  JSON.parse(JSON.stringify(value ?? null, (_, v) => (v === Infinity ? 'sem limite' : v)));

const outDir = join(import.meta.dirname, '../../crates/grimorio-core/tests/referencias');
mkdirSync(outDir, { recursive: true });
for (const module of [...PURE, ...SCREEN]) {
  const functions = {};
  let total = 0;
  let different = 0;
  for (const [name, { run, inputs }] of Object.entries(cases[module])) {
    functions[name] = inputs.map(({ entrada, ...marks }) => {
      const [a, b] = [sources.site, sources.app].map((s) => plain(run(s[module], structuredClone(entrada))));
      total++;
      const same = JSON.stringify(a) === JSON.stringify(b);
      if (!same) different++;
      return { entrada, ...(same ? { saida: a } : { site: a, app: b }), ...marks };
    });
  }
  // Um caso por linha, em ASCII: diferença fácil de ler e nenhum caractere escondido.
  const body = Object.entries(functions)
    .map(([name, list]) => `  ${JSON.stringify(name)}: [\n${list.map((c) => `    ${JSON.stringify(c)}`).join(',\n')}\n  ]`)
    .join(',\n');
  const ascii = `{\n${body}\n}\n`.replace(
    /[^\n\x20-\x7e]/g,
    (c) => `\\u${c.charCodeAt(0).toString(16).padStart(4, '0')}`,
  );
  writeFileSync(join(outDir, `${module}.json`), ascii);
  console.log(`${module}: ${total} casos, ${different} divergentes`);
}
