#!/usr/bin/env bash
# Recusa o APK que possa mandar algo para fora ou deixar as fotos à mostra. Olha o APK pronto,
# com o que as bibliotecas juntaram ao manifesto.
#
#   provas/captura/confere.sh <arquivo.apk>
#
# Pede BUILD_TOOLS (tools/ci/android.sh).
set -euo pipefail

apk=$1
failed=0
refuse() {
  echo "::error::$1"
  failed=1
}

badging=$("$BUILD_TOOLS/aapt2" dump badging "$apk")
manifest=$("$BUILD_TOOLS/aapt2" dump xmltree --file AndroidManifest.xml "$apk")
[[ $badging == "package: name='com.neves.grimorio.prova' "* ]] || refuse 'não é o pacote da prova'

# A segunda é uma permissão do próprio pacote, que o androidx cria para fechar avisos internos.
allowed='android.permission.ACCESS_LOCAL_NETWORK
android.permission.ACCESS_NETWORK_STATE
android.permission.CAMERA
android.permission.INTERNET
com.neves.grimorio.prova.DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION'
found=$(sed -n "s/^uses-permission[^:]*: name='\([^']*\)'.*/\1/p" <<< "$badging" | LC_ALL=C sort -u)
[ "$found" = "$allowed" ] || refuse "permissões do APK: $(tr '\n' ' ' <<< "$found")"

attribute() { sed -n "s/^ *A: http[^ ]*:$1(0x[0-9a-f]*)=//p" <<< "$manifest" | head -n 1; }
[[ $(attribute debuggable) =~ ^(false)?$ ]] || refuse 'o APK é depurável'
[ "$(attribute allowBackup)" = false ] || refuse 'o APK aceita cópia de segurança'
[ "$(attribute fullBackupContent)" = false ] || refuse 'falta o fullBackupContent desligado'
[ -n "$(attribute dataExtractionRules)" ] || refuse 'falta a regra de cópia'

[ "$(attribute usesCleartextTraffic)" = false ] || refuse 'o APK aceita conexão sem cifra'

# Quem, dentro do APK, sabe abrir uma conexão: só o envio.
python3 "$(dirname "$0")/conexoes.py" "$apk" "$BUILD_TOOLS/dexdump" || refuse 'há outro código que abre conexão'

[ $failed = 0 ] || exit 1
echo "APK fechado: a câmera e o envio pelo Wi-Fi, sem depuração e sem cópia"
grep -E "^(package|sdkVersion|targetSdkVersion|native-code)" <<< "$badging"
stat --format '%n: %s bytes' "$apk"
