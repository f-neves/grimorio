// Monta a página em pedaços, a partir de uma montagem de publicação já pronta:
//   node provas/divisao/monta.mjs <dist inteiro> <dist dividido>
// O trunk não separa o arquivo. Aqui cada passo dele sobre a página é refeito à mão.
import { execFileSync } from 'node:child_process';
import { cpSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { gzipSync } from 'node:zlib';
import { join } from 'node:path';

const [whole, out] = process.argv.slice(2);
const target = 'target';
const tools = join(process.env.LOCALAPPDATA, 'trunkrs/trunk/cache');
const run = (name, args) => execFileSync(name, args, { stdio: 'inherit' });

// Sem as relocações não há como separar.
run('cargo', ['build', '--locked', '--package', 'grimorio-web', '--bin', 'grimorio-web', '--no-default-features',
  '--profile', 'web', '--target', 'wasm32-unknown-unknown', '--target-dir', target,
  '--config', 'target.wasm32-unknown-unknown.rustflags=["-Clink-args=--emit-relocs"]']);
run('cargo', ['build', '--locked', '--release', '--manifest-path', 'provas/divisao/Cargo.toml', '--target-dir', target]);

const work = join(target, 'divisao');
rmSync(work, { recursive: true, force: true });
mkdirSync(work, { recursive: true });
run(join(target, 'release/divisao.exe'), [join(target, 'wasm32-unknown-unknown/web/grimorio-web.wasm'),
  join(target, 'divisao-principal.wasm'), work, './grimorio-web.js']);
run('wasm-bindgen', ['--target=web', '--no-typescript', '--keep-lld-exports', '--no-demangle',
  '--out-name=grimorio-web', `--out-dir=${work}`, join(target, 'divisao-principal.wasm')]);
for (const name of readdirSync(work).filter((name) => name.endsWith('.wasm'))) {
  run(join(tools, 'wasm-opt-version_131/bin/wasm-opt.exe'), ['-Oz', join(work, name), '-o', join(work, name)]);
}

rmSync(out, { recursive: true, force: true });
cpSync(whole, out, { recursive: true, filter: (path) => !/grimorio-web-/.test(path) });
cpSync(work, out, { recursive: true });
let html = readFileSync(join(whole, 'index.html'), 'utf8');
html = html.replace(/grimorio-web-[0-9a-f]+/g, 'grimorio-web').replace(/ integrity="[^"]*"/g, '');
writeFileSync(join(out, 'index.html'), html);

const size = (dir) => {
  for (const name of readdirSync(dir).filter((name) => /\.(wasm|js)$/.test(name) && !/store-worker/.test(name))) {
    const bytes = readFileSync(join(dir, name));
    console.log(`${dir} ${name}: ${statSync(join(dir, name)).size} bytes, ${gzipSync(bytes, { level: 9 }).length} com gzip`);
  }
};
size(whole);
size(out);
