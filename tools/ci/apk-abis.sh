#!/usr/bin/env bash
# Quais APKs a rodada monta. O x86_64 é só do emulador: num PR que não toca no aplicativo, nas
# dependências nem nas ferramentas, basta o do celular, que confere a página, os testes e o tamanho.
#
# Uso: tools/ci/apk-abis.sh < <arquivos mudados, um por linha>
# Sem lista, ou com um arquivo que ele não conhece, monta os dois.
set -euo pipefail

files=$(cat)
# O que não muda como o APK se monta.
plain='^(crates/|xtask/|docs/|tools/ci/[^/]+\.mjs$|[^/]+\.md$)'
abis='["arm64"]'
if [ -z "$files" ] || grep -qvE "$plain" <<< "$files" || grep -q '^crates/grimorio-app/' <<< "$files"; then
  abis='["arm64", "x86_64"]'
fi
echo "abis=$abis"
