#!/usr/bin/env bash
# O que a rodada monta, e se ela abre a câmera no emulador. O x86_64 é só do emulador: num PR que
# não toca no aplicativo, nas dependências nem nas ferramentas, basta o do celular, que confere a
# página, os testes e o tamanho. O que já foi montado no mesmo commit não se monta de novo.
#
# Uso: tools/ci/apk-abis.sh <tudo | câmera | rascunho | pronto> [<já montados>] < <arquivos mudados, um por linha>
#
# "tudo" é o main e o botão: os dois APKs. "câmera" é o botão com a câmera: só o x86_64. Os outros
# são do PR, e o rascunho não abre o emulador. Os já montados são linhas "apk-x86_64 <rodada>".
# Num PR sem lista, ou com um arquivo que ele não conhece, monta os dois.
set -euo pipefail

kind=$1
built=${2:-}
files=$(cat)
# O que não muda como o APK se monta, e o que nem entra nele.
plain='^(crates/|xtask/|docs/|tools/ci/([^/]+\.mjs|emulator\.sh)$|[^/]+\.md$)'
outside='^(docs/|tools/ci/([^/]+\.mjs|emulator\.sh)$|[^/]+\.md$)'
# O que pode quebrar a câmera do aplicativo. Quem entrar aqui entra também nos `paths` do app.yml.
camera='^(crates/grimorio-(app|reader|frame)/|crates/grimorio-ui/src/scan|crates/grimorio-core/src/(scan|batch\.rs$)|tools/ci/((app-camera|app-device|scan-page)\.mjs|(emulator|apk-abis|reader-models)\.sh)$|\.github/workflows/app\.yml$)'

arm64=true
x86_64=true
opens=false
if [ "$kind" = câmera ]; then
  arm64=false
  opens=true
elif [ "$kind" = rascunho ] || [ "$kind" = pronto ]; then
  touches=false
  ! grep -qE "$camera" <<< "$files" || touches=true
  [ "$kind" = rascunho ] || opens=$touches
  if [ -n "$files" ] && ! grep -qvE "$plain" <<< "$files" && ! grep -q '^crates/grimorio-app/' <<< "$files"; then
    x86_64=$opens
    # Só os roteiros da câmera mudaram: o APK do celular sairia igual ao do main.
    ! "$touches" || grep -qvE "$outside" <<< "$files" || arm64=false
  fi
elif [ "$kind" != tudo ]; then
  echo "::error::\"$kind\" não é um jeito de montar" >&2
  exit 1
fi

# A rodada que já montou este APK, ou nada.
run_of() { awk -v name="apk-$1" '$1 == name { print $2; exit }' <<< "$built"; }
list=()
if "$arm64" && [ -z "$(run_of arm64)" ]; then list+=('"arm64"'); fi
if "$x86_64" && [ -z "$(run_of x86_64)" ]; then list+=('"x86_64"'); fi
echo "abis=[$(IFS=,; echo "${list[*]}")]"
echo "camera=$opens"
echo "x86_64_run=$(run_of x86_64)"
