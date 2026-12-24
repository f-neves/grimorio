#!/usr/bin/env bash
# Monta o APK do Prova Captura, sem assinatura.
#
#   provas/captura/monta.sh <cartas> <arm64-v8a|x86_64> <saida.apk>
#
# Pede NDK_HOME (tools/ci/android.sh) e o alvo do Rust já instalado. Os modelos vêm de endereço e
# versão fixos, com a soma conferida, e não entram no repositório.
set -euo pipefail

cards=$1 abi=$2 out=$3
here=$(cd "$(dirname "$0")" && pwd)
case $abi in
  arm64-v8a) target=aarch64-linux-android ;;
  x86_64) target=x86_64-linux-android ;;
  *) echo "arquitetura desconhecida: $abi" >&2 && exit 2 ;;
esac

models=$here/app/src/main/assets/modelos
mkdir -p "$models"
hub=https://huggingface.co
fetch() { # endereço, arquivo, soma
  echo "$3  $models/$2" | sha256sum --check --quiet 2> /dev/null && return
  curl -sSfL --retry 3 -A prova-captura/0.1 -o "$models/$2" "$1"
  echo "$3  $models/$2" | sha256sum --check --quiet
}
embed=$hub/dhvazquez/mtg_card_identification_embeddings/resolve/653d88d94b2beb31a7894561e7c6b26f589a3861/20260521-044732/onnx
fetch $hub/PaddlePaddle/PP-OCRv6_small_rec_onnx/resolve/b8f84f0b80c529de40b4fbb3544b84fa7233a513/inference.onnx leitor.onnx \
  5435fd747c9e0efe15a96d0b378d5bd157e9492ed8fd80edf08f30d02fa24634 &
fetch $hub/PaddlePaddle/PP-OCRv6_tiny_rec_onnx/resolve/2612ab37152ae0a677521bae4e1e3d4fb4cf7c30/inference.onnx leitor-pequeno.onnx \
  9ef676d6ed3c88256a2d92c640c44f25b0c40947e111b14b8be8f594091563e6 &
fetch "$embed/mtg_embed_fp32.onnx" arte.onnx fa092cdc8a25b0f3b80ee0ec0580fc9b4e0dc03bb49f9b7ffa43b83b88672ed2 &
for job in $(jobs -p); do wait "$job"; done
cat > "$models/AVISOS.txt" << 'FIM'
leitor.onnx e leitor-pequeno.onnx: PP-OCRv6, PaddlePaddle, licença Apache 2.0.
arte.onnx: dhvazquez/mtg_card_identification_embeddings, licença MIT.
FIM

# Um medidor por motor, para o celular dizer qual é o mais rápido. Os
# medidores vão com nome de biblioteca porque o Android só tira do APK, com permissão de rodar,
# o que se chama lib*.so.
bin=$NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin
name=${target//-/_}
export "CARGO_TARGET_${name^^}_LINKER=$bin/${target}26-clang"
export "CC_$name=$bin/${target}26-clang" "AR_$name=$bin/llvm-ar"
mkdir -p "$here/app/src/main/jniLibs/$abi"
build() { # pasta da compilação, nome final, opções
  local folder=$here/medidor/target/$1 library=$2
  shift 2
  cargo build --release --locked --target "$target" --target-dir "$folder" --manifest-path "$here/medidor/Cargo.toml" "$@"
  cp "$folder/$target/release/medidor" "$here/app/src/main/jniLibs/$abi/$library"
}
build rten libmedidor.so &
build tract libmedidor_tract.so --no-default-features --features tract &
for job in $(jobs -p); do wait "$job"; done

cd "$here"
bash gradlew --no-daemon --quiet "-Pcards=$cards" "-Pabi=$abi" :app:assembleRelease
cp app/build/outputs/apk/release/app-release-unsigned.apk "$out"
