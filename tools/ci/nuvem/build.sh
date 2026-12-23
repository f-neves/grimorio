#!/usr/bin/env bash
# Monta o provedor de ensaio sem Gradle, com as ferramentas que já estão na máquina do CI.
#
# Uso: tools/ci/nuvem/build.sh <saída.apk>
set -euo pipefail

out=$(realpath -m "$1")
here=$(cd "$(dirname "$0")" && pwd)
# A versão do android.sh. O app-apk.sh a instala antes, se faltar.
tools=$ANDROID_HOME/build-tools/36.0.0
platform=$(ls -d "$ANDROID_HOME"/platforms/android-[0-9]* | sort -V | tail -n 1)/android.jar
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

mkdir "$work/classes"
javac -nowarn --release 11 -classpath "$platform" -d "$work/classes" "$here/Nuvem.java"
"$tools/d8" --release --min-api 26 --lib "$platform" --output "$work" "$work"/classes/ensaio/nuvem/*.class
"$tools/aapt2" link -o "$work/cru.apk" --manifest "$here/AndroidManifest.xml" -I "$platform"
(cd "$work" && zip -q cru.apk classes.dex)
"$tools/zipalign" -f 4 "$work/cru.apk" "$work/alinhado.apk"
keytool -genkeypair -keystore "$work/chave.jks" -storepass provisoria -alias nuvem -keyalg RSA -keysize 2048 -validity 2 -dname CN=nuvem 2> /dev/null
"$tools/apksigner" sign --ks "$work/chave.jks" --ks-pass pass:provisoria --out "$out" "$work/alinhado.apk"
