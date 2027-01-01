#!/usr/bin/env bash
# Baixa o APK x86_64 que o workflow "Aplicativo" já montou e o assina com a chave dada.
# O x86_64 sai de cada rodada com uma chave que morre com ela, também no main: sem
# assinar de novo, um não instala por cima do outro.
#
# Uso: tools/ci/app-apk.sh <montagem | commit | ramo | antes:montagem> <chave.jks> <saida.apk>
# "antes:80" é a última boa do main antes da montagem 80. Nos outros casos, se a montagem
# pedida, ou a mais nova do ramo, ainda roda ou falhou, recusa. A senha da chave é
# "provisoria". Imprime o número da montagem, e no resumo da rodada, de onde veio o APK.
# Pede GH_TOKEN e GITHUB_REPOSITORY.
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

query=''
before=0
number=0
tip=''
case $ref in
  antes:*)
    before=${ref#antes:}
    [[ $before =~ ^[1-9][0-9]*$ ]] || fail "\"$ref\" não diz antes de qual montagem"
    query='branch=main&status=success'
    ;;
  *)
    if [[ $ref =~ ^[0-9]{1,6}$ ]]; then
      number=$ref
    else
      name=$(jq -rn --arg ref "$ref" '$ref | @uri')
      tip=$(gh api "repos/$GITHUB_REPOSITORY/commits/$name" --jq .sha 2> /dev/null) || fail "Não há ramo nem commit \"$ref\""
      if [[ $ref =~ ^[0-9a-f]{7,40}$ ]]; then query="head_sha=$tip"; else query="branch=$name"; fi
    fi
    ;;
esac
# Da mais nova para a mais velha. Um ramo de fora do repositório pode ter o mesmo nome.
# A API não procura pelo número da montagem: uma velha pode estar várias páginas atrás.
for page in {1..10}; do
  list=$(gh api "$runs?per_page=100&page=$page&$query")
  found=$(jq -c --argjson number "$number" --argjson before "$before" '
    [.workflow_runs[]
      | select(.head_repository.full_name == env.GITHUB_REPOSITORY)
      | select($number == 0 or .run_number == $number)
      | select($before == 0 or (.run_number < $before and .event != "pull_request"))][0]' <<< "$list")
  if [ "$found" != null ] || [ "$(jq '.workflow_runs | length' <<< "$list")" -lt 100 ]; then break; fi
done
[ "$found" != null ] || fail "Não há montagem do Aplicativo para \"$ref\" entre as 1000 mais novas"
get() { jq -r "$1" <<< "$found"; }
run=$(get .id)
number=$(get .run_number)
commit=$(get .head_sha)
case $(get '"\(.status) \(.conclusion)"') in
  'completed success') ;;
  completed*) fail "A montagem $number, de \"$ref\", não deu certo: $(get .html_url)" ;;
  *) fail "A montagem $number, de \"$ref\", ainda não terminou: $(get .html_url)" ;;
esac
folder=$(mktemp -d)
trap 'rm -rf "$folder"' EXIT
download() { gh run download "$1" --repo "$GITHUB_REPOSITORY" --name apk-x86_64 --dir "$folder" >&2; }
if ! download "$run"; then
  # A rodada mais nova de um PR pode não ter montado nada, por já haver o APK do mesmo commit.
  others='[]'
  if [ -n "$tip" ]; then
    others=$(gh api "$runs?head_sha=$commit&status=success&per_page=100" | jq -c --argjson run "$run" '
      [.workflow_runs[] | select(.id != $run and .head_repository.full_name == env.GITHUB_REPOSITORY)]')
  fi
  found=null
  while read -r other; do
    download "$(jq -r .id <<< "$other")" || continue
    found=$other
    break
  done < <(jq -c '.[]' <<< "$others")
  [ "$found" != null ] || fail "O APK x86_64 da montagem $number não está mais lá: os artefatos valem 7 dias. Repita aquela execução do Aplicativo ou escolha outra"
  number=$(get .run_number)
fi

[ -x "$tools/apksigner" ] || "$ANDROID_HOME/cmdline-tools/latest/bin/sdkmanager" --install 'build-tools;36.0.0' >&2
package=$("$tools/aapt2" dump badging "$folder"/*.apk | grep '^package: ')
[[ $package == "package: name='com.neves.grimorio.dev' "* ]] || fail "Não é o pacote de teste: $package"
"$tools/apksigner" sign --v4-signing-enabled false --ks "$key" --ks-pass pass:provisoria --out "$out" "$folder"/*.apk
{
  echo "- **$(basename "$out")**: montagem $number, commit $commit ($(get .head_branch)), da execução $(get .html_url)"
  if [ "$(get .event)" = pull_request ]; then
    echo "  - É montagem de PR: o APK é a junção desse commit com o main daquela hora, e não o commit sozinho."
  fi
  if [ -n "$tip" ] && [ "$tip" != "$commit" ]; then
    stale="A ponta de \"$ref\" é $tip, sem montagem: vai a $number, de $commit. Ou a ponta não mexeu no aplicativo, ou a montagem dela ainda não começou"
    echo "  - $stale."
    echo "::warning::$stale" >&2
  fi
} | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}" >&2
echo "$number"
