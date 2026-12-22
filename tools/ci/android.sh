#!/usr/bin/env bash
# NDK e build-tools do Android nas versões daqui, sejam quais forem as da imagem
# do CI. O que a imagem não tem, o sdkmanager baixa.
#
# Uso: tools/ci/android.sh >> "$GITHUB_ENV"
# Imprime NDK_HOME e BUILD_TOOLS; o resto da saída vai para o erro padrão.
set -euo pipefail

NDK=30.0.16248370
BUILD_TOOLS=36.0.0

packages=()
[ -f "$ANDROID_HOME/ndk/$NDK/source.properties" ] || packages+=("ndk;$NDK")
[ -f "$ANDROID_HOME/build-tools/$BUILD_TOOLS/source.properties" ] || packages+=("build-tools;$BUILD_TOOLS")
if [ ${#packages[@]} -gt 0 ]; then
  "$ANDROID_HOME/cmdline-tools/latest/bin/sdkmanager" --install "${packages[@]}" >&2
fi

grep -H '^Pkg.Revision' "$ANDROID_HOME/ndk/$NDK/source.properties" \
  "$ANDROID_HOME/build-tools/$BUILD_TOOLS/source.properties" >&2
echo "NDK_HOME=$ANDROID_HOME/ndk/$NDK"
echo "BUILD_TOOLS=$ANDROID_HOME/build-tools/$BUILD_TOOLS"
