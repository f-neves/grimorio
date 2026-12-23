#!/usr/bin/env bash
# Liga um emulador Android x86_64 sem janela e espera o sistema subir.
#
# Uso: tools/ci/emulator.sh <nível da API> <arquivo do registro>
set -euo pipefail

api=$1
log=$2
# Sem os serviços do Google: quando eles caem, logo depois de ligar, o Android encerra
# junto quem os usa, e a prova acusaria o aplicativo.
image="system-images;android-$api;default;x86_64"
tools=$ANDROID_HOME/cmdline-tools/latest/bin

fail() {
  echo "::error::$1"
  exit 1
}

# Sem o KVM o emulador é lento demais para servir de prova.
[ -e /dev/kvm ] || fail 'Esta máquina não tem KVM'
sudo chmod 666 /dev/kvm

# O emulador pede esta biblioteca de som mesmo sem som, e a máquina do GitHub não a tem.
if ! ldconfig -p | grep 'libpulse\.so\.0' > /dev/null; then
  sudo apt-get update -qq && sudo NEEDRESTART_SUSPEND=1 apt-get install -qq -y libpulse0 > /dev/null || fail 'Não consegui instalar a libpulse0'
fi

"$tools/sdkmanager" --install platform-tools emulator "$image" > /dev/null
# Sem isto, quem cria e quem liga procuram o aparelho em pastas diferentes.
export ANDROID_AVD_HOME=$HOME/.android/avd
mkdir -p "$ANDROID_AVD_HOME"
echo no | "$tools/avdmanager" create avd --force --name prova --package "$image" --device pixel_5 > /dev/null
"$ANDROID_HOME/emulator/emulator" -version | sed -n 1p
nohup "$ANDROID_HOME/emulator/emulator" -avd prova -no-window -gpu swiftshader_indirect \
  -no-snapshot -no-audio -no-boot-anim -camera-back none -camera-front none -memory 4096 \
  > "$log" 2>&1 &
emulator=$!

adb=$ANDROID_HOME/platform-tools/adb
start=$SECONDS
until [ "$("$adb" shell getprop sys.boot_completed 2> /dev/null | tr -d '\r')" = 1 ]; do
  kill -0 $emulator 2> /dev/null || { tail -n 20 "$log"; fail 'O emulador fechou sozinho'; }
  [ $((SECONDS - start)) -lt 300 ] || { tail -n 20 "$log"; fail 'O Android não subiu em 5 min'; }
  sleep 2
done
"$adb" logcat -G 16M
echo "Android $("$adb" shell getprop ro.build.version.release | tr -d '\r') (API $api) no ar em $((SECONDS - start)) s"
