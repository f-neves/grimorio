#!/usr/bin/env bash
# Assina o APK de teste com a chave fixa, para um instalar por cima do outro.
# Recusa outro pacote, outra montagem e outra chave.
#
# Uso: tools/ci/sign-apk.sh <entrada.apk> <saida.apk>
# Pede BUILD_TOOLS (android.sh), CODE (a montagem), TEST_KEYSTORE (em base64) e
# TEST_KEYSTORE_PASSWORD.
set -euo pipefail

PACKAGE=com.neves.grimorio.dev
# SHA-256 do certificado da chave de teste. É público: vai em todo APK.
CERT=7123742b113857f871e12b23cc8a10cc4ee967af9d17816dcd13f509fe1edb63

package=$("$BUILD_TOOLS/aapt2" dump badging "$1" | grep '^package: ')
echo "$package"
if [[ $package != "package: name='$PACKAGE' versionCode='$CODE' "* ]]; then
  echo "esperava o pacote $PACKAGE na montagem $CODE" >&2
  exit 1
fi

umask 077
key=$(mktemp)
trap 'rm -f "$key"' EXIT
base64 -d <<< "$TEST_KEYSTORE" > "$key"
"$BUILD_TOOLS/apksigner" sign --v4-signing-enabled false --ks "$key" --ks-pass env:TEST_KEYSTORE_PASSWORD --ks-key-alias teste --out "$2" "$1"

certs=$("$BUILD_TOOLS/apksigner" verify --print-certs "$2" | grep 'certificate SHA-256 digest: ')
echo "$certs"
if [[ $(wc -l <<< "$certs") != 1 || $certs != *": $CERT" ]]; then
  rm -f "$2"
  echo 'a assinatura não é a da chave de teste' >&2
  exit 1
fi
