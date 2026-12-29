#!/usr/bin/env bash
# Põe na pasta os dois modelos do leitor de cartas, que entram no APK. Eles não ficam no
# repositório: vêm do endereço fixo de um commit, e a soma confere tudo, também o que veio do
# cache. O que já está lá e confere não se baixa de novo.
#
# Uso: tools/ci/reader-models.sh <pasta>
set -euo pipefail

folder=$1
mkdir -p "$folder"

# Uso: model <nome no APK> <endereço no Hugging Face> <soma>
model() {
  local file=$folder/$1
  matches() { echo "$2  $1" | sha256sum --check --status; }
  if [ -f "$file" ] && matches "$file" "$3"; then
    echo "$1: já estava"
    return
  fi
  # O nome certo só aparece com a soma conferida.
  curl -sSfL --retry 3 --retry-all-errors --max-time 300 -A grimorio-ci/1 -o "$file.baixado" "https://huggingface.co/$2" || {
    echo "::error::O modelo $1 não estava no cache, e o Hugging Face não o entregou. Não é defeito do código: rode de novo quando ele voltar"
    exit 1
  }
  matches "$file.baixado" "$3" || {
    rm "$file.baixado"
    echo "::error::A soma do modelo $1 não confere"
    exit 1
  }
  mv "$file.baixado" "$file"
  echo "$1: baixado, $(stat -c %s "$file") bytes"
}

model achar.onnx PaddlePaddle/PP-OCRv6_tiny_det_onnx/resolve/2ba1506c0380b8f0b03dd142459aac66d4421f6c/inference.onnx \
  193bab7a04fca699a6c82e6abb5b81bdb28177f0abd4062552b04908dafb19f8
model ler.onnx PaddlePaddle/PP-OCRv6_small_rec_onnx/resolve/b8f84f0b80c529de40b4fbb3544b84fa7233a513/inference.onnx \
  5435fd747c9e0efe15a96d0b378d5bd157e9492ed8fd80edf08f30d02fa24634
