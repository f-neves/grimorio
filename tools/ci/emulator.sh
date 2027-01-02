#!/usr/bin/env bash
# Liga um emulador Android x86_64 sem janela e espera o sistema subir.
#
# Uso: tools/ci/emulator.sh <nível da API> <arquivo do registro> [câmera traseira] [imagem.png]
#
# A câmera é a do `-camera-back`: `emulated` dá uma cena desenhada, e `virtualscene`, uma sala, com
# a imagem na parede em frente. Sem ela, o aparelho não tem câmera nenhuma.
#
# Cada parte tem um tempo, e a que falha ou trava se repete uma vez: isto é só a partida, antes de
# qualquer roteiro.
#
# O sdkmanager só instala o emulador e a imagem mais novos. Aqui os dois vêm direto do
# Google, na versão escrita e com a soma conferida. Para subir: o arquivo novo está em
# https://dl.google.com/android/repository/repository2-3.xml (pacote "emulator", canal 0)
# e em .../sys-img/android/sys-img2-3.xml (imagens "default"); baixe, confira o SHA-1 de
# lá, escreva aqui o SHA-256 e passe o workflow Emulador dez vezes no main.
set -euo pipefail

api=$1
log=$2
camera=${3:-none}
poster=${4:-}
# 37.3.10
emulator_zip=emulator-linux_x64-16970787.zip
emulator_sum=a4405349d8a9c52136ab7861e5331dc40e85574bd91cb8889a298a2ff4c52e26

fail() {
  echo "::error::$1"
  exit 1
}

# Imagens sem os serviços do Google: quando eles caem, logo depois de ligar, o Android
# encerra junto quem os usa, e a prova acusaria o aplicativo.
case $api in
  # A mais velha que o aplicativo aceita, para provar que a biblioteca dele abre nela. É a única com
  # os serviços do Google: a imagem sem eles veio sem WebView nenhum. WebView 69.
  26) image_zip=x86_64-26_r16.zip image_sum=cd19a220610518b107ba8bca5da16088bb07d5ffedb53106ca9caf9adda06a4d image_from=google_apis ;;
  # WebView 66, 83, 91 e 95: só o aviso de versão antiga abre neles.
  28) image_zip=x86_64-28_r04.zip image_sum=ff6ce81aa1424951a214da5f392f8e12382de46d33c08aeaa5d21caba6a39b62 ;;
  30) image_zip=x86_64-30_r11.zip image_sum=8d591034a4244a920d7a3ec274bb1734dd6474a3d8c11d0fce902010db3a13aa ;;
  31) image_zip=x86_64-31_r05.zip image_sum=f77492768c6449a20d101a2fc0f32865a0aca6067dae6de4e94073fbceda9bca ;;
  32) image_zip=x86_64-32_r02.zip image_sum=909e42c2b1f0966bbe135db2bd2e5c54e9ca40c70cf414739cea653a9fe28f42 ;;
  # WebView 101, 113 e 124.
  33) image_zip=x86_64-33_r02.zip image_sum=297a7384ceb7a3d050d78c98c11e166dd3985ccb72bfa6d13b56b71a4aa5bc22 ;;
  34) image_zip=x86_64-34_r04.zip image_sum=b57f6386af25b0fe5488e77196b43c03778c6760e6f4311611d090391b9cb2b3 ;;
  35) image_zip=x86_64-35_r02.zip image_sum=6dd7de33e63ef105cf2fabea6badda1dbe7665c96d8908e5f6e1407e63ff4556 ;;
  *) fail "Não há imagem fixada para a API $api" ;;
esac

# O curl não desiste sozinho de uma conexão que para de mandar.
download() {
  timeout 240 curl -sSfL --retry 3 --connect-timeout 20 --speed-limit 100000 --speed-time 30 \
    -o "$2" "https://dl.google.com/android/repository/$1"
}
# Baixa, confere e abre um pacote: endereço, soma e a pasta em que entra.
unpack() {
  local file=$RUNNER_TEMP/${1##*/}
  # O `--retry` não cobre a conexão que cai no meio do arquivo.
  download "$1" "$file" || { echo "Não baixou $1, de novo"; sleep 10; download "$1" "$file"; } || fail "Não consegui baixar $1"
  echo "$2  $file" | sha256sum --check --quiet || fail "A soma de $1 não confere"
  mkdir -p "$3"
  unzip -q "$file" -d "$3"
  rm "$file"
  echo "$1 no lugar, aos $SECONDS s"
}

# Sem o KVM o emulador é lento demais para servir de prova.
[ -e /dev/kvm ] || fail 'Esta máquina não tem KVM'
sudo chmod 666 /dev/kvm

# O emulador pede esta biblioteca de som mesmo sem som, e a máquina do GitHub não a tem.
if ! ldconfig -p | grep 'libpulse\.so\.0' > /dev/null; then
  sound() { sudo timeout 120 apt-get update -qq && sudo NEEDRESTART_SUSPEND=1 timeout 120 apt-get install -qq -y libpulse0 > /dev/null; }
  sound || { echo 'A libpulse0 não veio, de novo'; sound; } || fail 'Não consegui instalar a libpulse0'
  echo "Som no lugar, aos $SECONDS s"
fi

rm -rf "$ANDROID_HOME/emulator" "$ANDROID_HOME/system-images/android-$api/default/x86_64"
unpack "$emulator_zip" "$emulator_sum" "$ANDROID_HOME"
unpack "sys-img/${image_from:-android}/$image_zip" "$image_sum" "$ANDROID_HOME/system-images/android-$api/default"
if [ -n "$poster" ]; then
  # Na parede, a 1,8 m de quem olha.
  cp "$poster" "$ANDROID_HOME/emulator/resources/codigo.png"
  printf '\nposter codigo\nsize 1 1\nposition 0 0 -1.8\nrotation 0 0 0\ndefault codigo.png\n' >> "$ANDROID_HOME/emulator/resources/Toren1BD.posters"
fi
timeout 30 "$ANDROID_HOME/emulator/emulator" -version | sed -n 1p || fail 'O emulador não disse a versão'

export ANDROID_AVD_HOME=$HOME/.android/avd
avd=$ANDROID_AVD_HOME/prova.avd
# O adb também trava, à espera de um aparelho que não responde.
adb() { timeout 20 "$ANDROID_HOME/platform-tools/adb" "$@"; }

# Liga um aparelho novo e espera o sistema. Diz o que faltou e devolve 1 se ele não subir.
boot() {
  local start=$SECONDS emulator
  # O aparelho, escrito à mão: o avdmanager só aceita imagem instalada pelo sdkmanager.
  rm -rf "$avd"
  mkdir -p "$avd"
  printf '%s\n' "path=$avd" "target=android-$api" > "$ANDROID_AVD_HOME/prova.ini"
  cat > "$avd/config.ini" << EOF
abi.type=x86_64
disk.dataPartition.size=6G
hw.cpu.arch=x86_64
hw.cpu.ncore=4
hw.keyboard=yes
hw.lcd.density=440
hw.lcd.height=2340
hw.lcd.width=1080
hw.mainKeys=no
image.sysdir.1=system-images/android-$api/default/x86_64/
tag.id=default
EOF
  nohup "$ANDROID_HOME/emulator/emulator" -avd prova -no-window -gpu swiftshader_indirect \
    -no-snapshot -no-audio -no-boot-anim -camera-back "$camera" -camera-front none -memory 4096 \
    >> "$log" 2>&1 &
  emulator=$!
  until [ "$(adb shell getprop sys.boot_completed 2> /dev/null | tr -d '\r')" = 1 ]; do
    kill -0 $emulator 2> /dev/null || { missing='O emulador fechou sozinho'; return 1; }
    if [ $((SECONDS - start)) -ge 240 ]; then
      missing='O Android não subiu em 4 min'
      pkill -KILL -P $emulator || true
      kill -KILL $emulator || true
      return 1
    fi
    sleep 2
  done
  echo "No ar em $((SECONDS - start)) s"
}
: > "$log"
if ! boot; then
  tail -n 20 "$log"
  echo "::warning::$missing. Ligo outro, uma vez"
  adb kill-server || true
  sleep 5
  boot || { tail -n 20 "$log"; fail "$missing"; }
fi
adb logcat -G 16M
if [ "$camera" != none ]; then
  start_camera=$SECONDS
  until adb shell dumpsys media.camera | grep -qE 'Number of camera devices: [1-9]'; do
    [ $((SECONDS - start_camera)) -lt 60 ] || fail 'O Android subiu sem a câmera'
    sleep 2
  done
  echo "Câmera traseira: $camera"
fi
echo "Android $(adb shell getprop ro.build.version.release | tr -d '\r') (API $api), aos $SECONDS s"
