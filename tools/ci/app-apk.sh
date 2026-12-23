#!/usr/bin/env bash
# Baixa o APK x86_64 que o workflow "Aplicativo" já montou e o assina com a chave dada.
# O x86_64 sai de cada rodada com uma chave que morre com ela, também no main: sem
# assinar de novo, um não instala por cima do outro.
#
# Uso: tools/ci/app-apk.sh <montagem | ramo | antes:montagem> <chave.jks> <saida.apk>
# "antes:80" é a última do main antes da montagem 80. A senha da chave é "provisoria".
# Imprime o número da montagem. Pede GH_TOKEN e GITHUB_REPOSITORY.
set -euo pipefail

ref=$1
key=$2
out=$3
runs=repos/$GITHUB_REPOSITORY/actions/workflows/app.yml/runs
tools=$ANDROID_HOME/build-tools/36.0.0

fail() {
  echo "::error::$1" >&2
  exit 1
}

# Um ramo de fora do repositório pode ter o mesmo nome.
pick='.workflow_runs[] | select(.conclusion == "success" and .head_repository.full_name == env.GITHUB_REPOSITORY)'
case $ref in
  antes:*) query='branch=main'; pick="$pick | select(.run_number < ${ref#antes:})" ;;
  *[!0-9]*) query="branch=$(jq -rn --arg ref "$ref" '$ref | @uri')" ;;
  *) query=''; pick="$pick | select(.run_number == $ref)" ;;
esac
# "<execução> <montagem> <commit>", da mais nova para a mais velha.
found=$(gh api "$runs?per_page=100&$query" | jq -r "[$pick][0] | select(.) | \"\(.id) \(.run_number) \(.head_sha[0:7])\"")
[ -n "$found" ] || fail "Não há montagem boa do Aplicativo para \"$ref\""
read -r run number commit <<< "$found"

folder=$(mktemp -d)
trap 'rm -rf "$folder"' EXIT
gh run download "$run" --repo "$GITHUB_REPOSITORY" --name apk-x86_64 --dir "$folder" >&2 ||
  fail "O APK x86_64 da montagem $number não está mais lá: os artefatos valem 7 dias. Repita aquela execução do Aplicativo ou escolha outra"

[ -x "$tools/apksigner" ] || "$ANDROID_HOME/cmdline-tools/latest/bin/sdkmanager" --install 'build-tools;36.0.0' >&2
package=$("$tools/aapt2" dump badging "$folder"/*.apk | grep '^package: ')
[[ $package == "package: name='com.neves.grimorio.dev' "* ]] || fail "Não é o pacote de teste: $package"
"$tools/apksigner" sign --v4-signing-enabled false --ks "$key" --ks-pass pass:provisoria --out "$out" "$folder"/*.apk
echo "montagem $number, commit $commit" >&2
echo "$number"
