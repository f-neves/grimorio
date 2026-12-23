#!/usr/bin/env bash
# O resultado das provas no emulador, na página de teste que o publish-apk.sh escreve.
#
#   tools/ci/page-proof.sh builds               imprime a montagem da página e a anterior
#   tools/ci/page-proof.sh started <montagem>   escreve que estão em andamento
#   tools/ci/page-proof.sh finished <montagem>  escreve o resultado desta rodada
#
# Só escreve se a página ainda é a dessa montagem. Pede GH_TOKEN, GITHUB_REPOSITORY e
# GITHUB_RUN_ID.
set -euo pipefail

TAG=apk-teste
LINE='Provas no emulador: '
export GH_REPO=$GITHUB_REPOSITORY
run=https://github.com/$GITHUB_REPOSITORY/actions/runs/$GITHUB_RUN_ID

write() { # montagem, resultado
  local body
  body=$(gh release view "$TAG" --json body --jq .body | tr -d '\r')
  if ! grep -qF "**Montagem $1**" <<< "$body"; then
    echo "::notice::A página já não é a da montagem $1: não escrevo \"$2\""
    return
  fi
  if ! grep -q "^$LINE" <<< "$body"; then
    echo "::error::A página não tem a linha das provas"
    exit 1
  fi
  LINE=$LINE TEXT="$2 ([rodada]($run))." awk 'index($0, ENVIRON["LINE"]) == 1 { print ENVIRON["LINE"] ENVIRON["TEXT"]; next } { print }' <<< "$body" |
    gh release edit "$TAG" --notes-file - > /dev/null
  echo "$LINE$2"
}

# Dos passos de cada roteiro: o que falhou, o que o Scryfall estragou e o que nem rodou.
result() {
  gh api "repos/$GITHUB_REPOSITORY/actions/runs/$GITHUB_RUN_ID/jobs?per_page=100" | jq -r '
    ["Fumaça", "Troca de versão", "Tela do deck", "Casca, ", "Busca"] as $scripts
    | [.jobs[] | select(.name | test(" · Android API "))] as $jobs
    | [$jobs[]
        | (.name | split(" · ")[0]) as $name
        | [.steps[]? | select(.conclusion == "failure") | .name] as $bad
        | [$bad[] | select(. as $step | any($scripts[]; . as $script | $step | startswith($script)))] as $failed
        | if .conclusion == "success" then empty
          elif any($bad[]; . == "O Scryfall respondeu") then { kind: "scryfall", what: $name }
          elif $failed != [] then { kind: "failed", what: ($failed | map(ltrimstr("Casca, ")) | join(", ")) }
          else { kind: "missing", what: $name } end] as $all
    | def of($kind): [$all[] | select(.kind == $kind) | .what] | join(", ");
      if $jobs == [] then "não rodaram"
      elif $all == [] then "**passou**"
      else [
        (of("failed") | select(. != "") | "**falhou em " + . + "**"),
        (of("scryfall") | select(. != "") | "sem resultado em " + . + ", porque o Scryfall estava fora do ar"),
        (of("missing") | select(. != "") | "não terminou: " + .)
      ] | join("; ") end'
}

case $1 in
  builds)
    gh release view "$TAG" --json assets --jq '.assets[].name' |
      sed -nE 's/^grimorio-dev-.*-([0-9]+)-arm64\.apk$/\1/p' | sort -rn |
      { read -r number && read -r previous && printf 'number=%s\nprevious=%s\n' "$number" "$previous"; }
    ;;
  started) write "$2" 'em andamento' ;;
  finished) write "$2" "$(result)" ;;
  *) exit 2 ;;
esac
