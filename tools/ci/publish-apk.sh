#!/usr/bin/env bash
# Põe o APK de teste na página de pré-lançamento, que tem endereço fixo. O mais novo
# fica sempre em grimorio-dev-arm64.apk, e as últimas montagens ficam ao lado, com
# o número no nome.
#
# Uso: tools/ci/publish-apk.sh <grimorio-dev-<versão>-<montagem>-arm64.apk>
# Pede CODE (a montagem), GH_TOKEN, GITHUB_REPOSITORY e GITHUB_SHA.
set -euo pipefail

TAG=apk-teste
LATEST=grimorio-dev-arm64.apk
# Nomes de passagem do arquivo fixo, na troca.
NEXT=novo.apk
PREVIOUS=anterior.apk
KEEP=4

export GH_REPO=$GITHUB_REPOSITORY
page=https://github.com/$GITHUB_REPOSITORY

# "<montagem> <arquivo>", da mais velha para a mais nova.
builds() {
  gh release view "$TAG" --json assets --jq '.assets[].name' |
    sed -nE 's/^grimorio-dev-.*-([0-9]+)-arm64\.apk$/\1 &/p' | sort -n
}

# O endereço do arquivo na API, ou nada.
asset() {
  gh release view "$TAG" --json assets --jq ".assets[] | select(.name == \"$1\") | .apiUrl"
}

rename() {
  gh api -X PATCH "$1" -f name="$2" --silent
}

notes=$(mktemp)
cat > "$notes" << EOF
**Montagem $CODE**, commit [${GITHUB_SHA:0:7}]($page/commit/$GITHUB_SHA), de $(TZ=America/Sao_Paulo date '+%d/%m/%Y às %H:%M').

### [Baixar o APK]($page/releases/download/$TAG/$LATEST)

Aplicativo de teste, para celular de 64 bits com Android 8 ou mais novo. Instala ao lado do aplicativo atual, com dados próprios, e por cima do teste anterior.

Provas no emulador: ainda não começaram.

SHA-256: \`$(sha256sum < "$1" | cut -d' ' -f1)\`

Para voltar a uma montagem mais velha, da lista abaixo, desinstale antes o aplicativo de teste: o Android não instala uma versão menor por cima. Os dados dele se perdem.
EOF

tags=$(gh release list --limit 100 --json tagName --jq '.[].tagName')
if ! grep -qx "$TAG" <<< "$tags"; then
  gh release create "$TAG" --prerelease --target "$GITHUB_SHA" --title 'Aplicativo de teste' --notes-file "$notes"
fi

newest=$(builds | tail -1 | cut -d' ' -f1)
if [ "${newest:-0}" -gt "$CODE" ]; then
  echo "A página já tem a montagem $newest, mais nova que a $CODE."
  exit 0
fi

# O arquivo fixo só sai do lugar com o novo já enviado, e volta se a troca falhar.
next=$(mktemp -d)/$NEXT
cp "$1" "$next"
gh release upload "$TAG" "$1" "$next" --clobber
current=$(asset "$LATEST")
previous=$(asset "$PREVIOUS")
if [ -n "$current" ]; then
  if [ -n "$previous" ]; then gh release delete-asset "$TAG" "$PREVIOUS" --yes; fi
  rename "$current" "$PREVIOUS"
fi
if ! rename "$(asset "$NEXT")" "$LATEST"; then
  if [ -n "$current" ]; then rename "$current" "$LATEST"; fi
  exit 1
fi
if [ -n "$(asset "$PREVIOUS")" ]; then gh release delete-asset "$TAG" "$PREVIOUS" --yes; fi
gh release edit "$TAG" --notes-file "$notes"
builds | head -n -"$KEEP" | while read -r _ old; do
  gh release delete-asset "$TAG" "$old" --yes
done
echo "$page/releases/tag/$TAG"
