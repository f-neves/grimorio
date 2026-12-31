#!/usr/bin/env bash
# Recusa o APK que deixaria ver ou copiar os dados do usuário, o que não traz o leitor de
# cartas e o que cresceu demais. Olha o APK montado, e não o projeto: dependência e ferramenta
# também mexem no manifesto.
#
# Uso: tools/ci/check-apk.sh <arquivo.apk>
# Pede BUILD_TOOLS (android.sh).
set -euo pipefail

apk=$1
scratch=$(mktemp)
trap 'rm -f "$scratch"' EXIT
failed=0
refuse() {
  echo "::error::$1"
  failed=1
}

manifest=$("$BUILD_TOOLS/aapt2" dump xmltree --file AndroidManifest.xml "$apk")
[[ $manifest == *'E: application'* ]] || { echo '::error::não li o manifesto'; exit 1; }
# O valor de um atributo do Android, ou nada.
attribute() { sed -n "s/^ *A: http[^ ]*:$1(0x[0-9a-f]*)=//p" <<< "$manifest" | head -n 1; }

is_off() { [[ $(attribute "$1") =~ ^(false)?$ ]]; }

is_off debuggable || refuse 'o APK é depurável: um computador ligado por USB leria os dados'
is_off testOnly || refuse 'o APK é só de teste'
[[ $(attribute allowBackup) == false ]] || refuse 'o manifesto aceita cópia de segurança'
[[ $(attribute fullBackupContent) == false ]] || refuse 'falta o fullBackupContent desligado, que vale do Android 8 ao 11'
[[ $(attribute usesCleartextTraffic) == false ]] || refuse 'o manifesto aceita tráfego sem TLS'
[ -z "$(attribute networkSecurityConfig)" ] || refuse 'o manifesto traz networkSecurityConfig, que manda no lugar do usesCleartextTraffic'

# A montagem troca o nome do arquivo da regra: o caminho sai da tabela de recursos.
id=$(attribute dataExtractionRules)
id=${id#@}
file=''
if [ -n "$id" ]; then
  file=$("$BUILD_TOOLS/aapt2" dump resources "$apk" | grep -A 1 "^ *resource $id " | sed -n 's/.*(file) \([^ ]*\).*/\1/p' | head -n 1 || true)
fi
if [ -z "$file" ]; then
  refuse 'o manifesto não tem a regra de cópia (dataExtractionRules)'
else
  rules=$("$BUILD_TOOLS/aapt2" dump xmltree --file "$file" "$apk")
  # Seção que falta copia tudo, e seção sem include também.
  for section in cloud-backup device-transfer cross-platform-transfer; do
    paths=$(awk -v section="$section" '
      /E: / { name = $2; if (name ~ /^(cloud-backup|device-transfer|cross-platform-transfer)$/) here = name }
      here == section && name == "include" && /A: path=/ { sub(/.*A: path="/, ""); sub(/".*/, ""); print }
    ' <<< "$rules")
    [ "$paths" = nada ] || refuse "na regra de cópia, $section deixa sair: ${paths:-tudo}"
  done
fi

debugs() { unzip -p "$apk" "$1" | grep -c setWebContentsDebuggingEnabled || true; }
[ "$(debugs 'classes*.dex')" = 0 ] || refuse 'o código Java ou Kotlin mexe na depuração do WebView'
# O wry só traz esta chamada quando é montado com a depuração do WebView. Se ele mudar o nome
# dela, esta conferência passa a aceitar tudo: olhe main_pipe.rs ao subir a versão.
unzip -Z1 "$apk" 'classes*.dex' > /dev/null || { echo '::error::não achei o classes.dex'; exit 1; }
unzip -Z1 "$apk" 'lib/*/libgrimorio_app*.so' > /dev/null || { echo '::error::não achei a biblioteca do aplicativo'; exit 1; }
[ "$(debugs 'lib/*/libgrimorio_app*.so')" = 0 ] || refuse 'a biblioteca foi montada com a depuração do WebView (devtools)'

# O Android 8 não lê a tabela de endereços em RELR (as marcas do Android vêm do 9, as oficiais do
# 11): a biblioteca não abriria, e só nele.
while read -r library; do
  unzip -p "$apk" "$library" > "$scratch"
  tags=$(readelf -Wd "$scratch" | awk '$1 ~ /^0x/ { sub(/^0x0*/, "", $1); print $1 }')
  # O 5 é a tabela de nomes, que toda biblioteca tem.
  grep -qx 5 <<< "$tags" || refuse "não li a tabela de $library"
  ! grep -qxE '24|6fffe000' <<< "$tags" || refuse "$library está em RELR, que o Android 8 não abre"
done < <(unzip -Z1 "$apk" 'lib/*.so')

# O leitor abre os modelos direto de dentro do APK, e comprimidos ele não os lê.
for model in achar ler; do
  how=$(unzip -Z "$apk" "assets/leitor/$model.onnx" 2> /dev/null | awk '$NF ~ /[.]onnx$/ { print $6 }' || true)
  case $how in
    stor) ;;
    '') refuse "falta o modelo $model.onnx do leitor de cartas" ;;
    *) refuse "o modelo $model.onnx está comprimido ($how): falta o noCompress" ;;
  esac
done

unzip -Z1 "$apk" assets/leitor/LICENSE.txt > /dev/null 2>&1 || refuse 'falta a licença dos modelos (assets/leitor/LICENSE.txt)'

# O celular é arm64. O x86_64 é só do emulador.
most=40000000
size=$(stat -c %s "$apk")
if unzip -Z1 "$apk" 'lib/arm64-v8a/*' > /dev/null 2>&1 && [ "$size" -gt $most ]; then
  refuse "o APK tem $size bytes, e o teto é $most"
fi

[ $failed = 0 ] || exit 1
echo "APK fechado: sem depuração, sem cópia e sem tráfego aberto; com o leitor, e $size bytes"
