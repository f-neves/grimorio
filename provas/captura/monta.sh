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
fetch $hub/PaddlePaddle/PP-OCRv6_tiny_det_onnx/resolve/2ba1506c0380b8f0b03dd142459aac66d4421f6c/inference.onnx achar.onnx \
  193bab7a04fca699a6c82e6abb5b81bdb28177f0abd4062552b04908dafb19f8 &
for job in $(jobs -p); do wait "$job"; done
# As letras do leitor vêm no arquivo que acompanha a rede dele. Só a lista vai no aplicativo.
if [ ! -f "$models/letras.txt" ]; then
  fetch $hub/PaddlePaddle/PP-OCRv6_small_rec_onnx/resolve/b8f84f0b80c529de40b4fbb3544b84fa7233a513/inference.yml leitor.yml \
    ab078671bb49f06228eadccd34f1bb501e157f7a047095ffb943ba81512c77d1
  python3 "$here/letras.py" "$models/leitor.yml" "$models/letras.txt"
  rm "$models/leitor.yml"
fi
cat > "$models/AVISOS.txt" << 'FIM'
achar.onnx, leitor.onnx, leitor-pequeno.onnx e letras.txt: PP-OCRv6, PaddlePaddle, licença Apache 2.0.
arte.onnx: dhvazquez/mtg_card_identification_embeddings, licença MIT.
FIM

# Um medidor e um leitor inteiro por motor, para o celular dizer qual é o mais rápido. Os
# programas vão com nome de biblioteca porque o Android só tira do APK, com permissão de rodar,
# o que se chama lib*.so.
bin=$NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin
name=${target//-/_}
export "CARGO_TARGET_${name^^}_LINKER=$bin/${target}26-clang"
export "CC_$name=$bin/${target}26-clang" "AR_$name=$bin/llvm-ar"
mkdir -p "$here/app/src/main/jniLibs/$abi"
build() { # projeto, programa, pasta da compilação, nome final, opções
  local project=$1 program=$2 folder=$1/target/$3 library=$4
  shift 4
  cargo build --release --locked --target "$target" --target-dir "$folder" --manifest-path "$project/Cargo.toml" "$@"
  cp "$folder/$target/release/$program" "$here/app/src/main/jniLibs/$abi/$library"
}
meter=$here/medidor reader=$here/../leitor
build "$meter" medidor rten libmedidor.so &
build "$meter" medidor tract libmedidor_tract.so --no-default-features --features tract &
for job in $(jobs -p); do wait "$job"; done
build "$reader" leitura rten libleitura.so -p aparelho &
build "$reader" leitura tract libleitura_tract.so -p aparelho --no-default-features --features tract &
for job in $(jobs -p); do wait "$job"; done

cd "$here"
bash gradlew --no-daemon --quiet "-Pcards=$cards" "-Pabi=$abi" :app:assembleRelease
cp app/build/outputs/apk/release/app-release-unsigned.apk "$out"
