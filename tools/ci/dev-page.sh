#!/bin/sh
# Monta a página de desenvolvimento, com o banco e o leitor de cartas de mentira, sem o worker do
# banco nem os pedaços separados. É só para as provas: nunca se publica.
#
#   tools/ci/dev-page.sh <pasta>
#
# Precisa do wasm-bindgen da versão do Cargo.lock no PATH.
set -eu

out=${1:?uso: dev-page.sh <pasta>}
cd "$(dirname "$0")/../.."
cargo build --package grimorio-web --bin grimorio-web --no-default-features --target wasm32-unknown-unknown --locked
rm -rf "$out"
mkdir -p "$out"
wasm-bindgen --target web --no-typescript --out-name page --out-dir "$out" target/wasm32-unknown-unknown/debug/grimorio-web.wasm
cp -r crates/grimorio-ui/fonts "$out/fonts"
cp crates/grimorio-ui/style.css crates/grimorio-ui/favicon.svg "$out/"
# Como no aplicativo, com o `data-app`.
cat > "$out/index.html" <<'HTML'
<!DOCTYPE html>
<html lang="pt-BR" data-app>
  <head>
    <meta charset="utf-8">
    <meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover">
    <title>Grimório</title>
    <link rel="icon" href="/favicon.svg" type="image/svg+xml">
    <link rel="stylesheet" href="/style.css">
    <script type="module">
      import init from '/page.js';
      init({ module_or_path: '/page_bg.wasm' });
    </script>
  </head>
  <body></body>
</html>
HTML
