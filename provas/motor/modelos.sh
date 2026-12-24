#!/usr/bin/env bash
# Baixa os modelos da prova, de endereço e versão fixos, e confere a soma de cada arquivo.
# Não entram no repositório.
#
#   provas/motor/modelos.sh <pasta>
#
# Licença declarada em cada ficha, conferida em 24/12/2026:
# - PaddlePaddle/PP-OCRv6_small_rec_onnx: apache-2.0
# - dhvazquez/mtg_card_identification_embeddings: mit
set -euo pipefail

dir=$1
mkdir -p "$dir"
paddle=https://huggingface.co/PaddlePaddle/PP-OCRv6_small_rec_onnx/resolve/b8f84f0b80c529de40b4fbb3544b84fa7233a513
embed=https://huggingface.co/dhvazquez/mtg_card_identification_embeddings/resolve/653d88d94b2beb31a7894561e7c6b26f589a3861/20260521-044732/onnx

fetch() { # endereço, arquivo, soma (vazia: o arquivo é texto, fixado pela versão do endereço)
  curl -sSfL --retry 3 -A prova-motor/0.1 -o "$dir/$2" "$1"
  if [ -n "${3:-}" ]; then
    echo "$3  $dir/$2" | sha256sum --check --quiet
  fi
  stat --format '%n: %s bytes' "$dir/$2"
}

fetch "$paddle/inference.onnx" rec.onnx 5435fd747c9e0efe15a96d0b378d5bd157e9492ed8fd80edf08f30d02fa24634
fetch "$paddle/inference.yml" inference.yml
fetch "$embed/mtg_embed_fp32.onnx" mtg_embed_fp32.onnx fa092cdc8a25b0f3b80ee0ec0580fc9b4e0dc03bb49f9b7ffa43b83b88672ed2
fetch "$embed/mtg_embed_fp32.onnx.data" mtg_embed_fp32.onnx.data 359a8f5933645fd00b992d0cc2d22cfad51e67705e95084d066b36231c0ae219
fetch "$embed/mtg_embed_fp16.onnx" embed-fp16.onnx fe9e2e492b9f2acf380ce31632cc9dd2e700e601f90707d8b8d22d49514aed9d
fetch "$embed/mtg_embed_int8.onnx" embed-int8.onnx 8a1a2080e64b98ed995e8c942463f3244825ae6b13490894adc9b6a652912ff7
sha256sum "$dir/inference.yml"

# A rede em ponto flutuante vem em dois arquivos. Os motores recebem um só.
python3 - "$dir" << 'FIM'
import sys
import onnx
folder = sys.argv[1]
model = onnx.load(f"{folder}/mtg_embed_fp32.onnx")
onnx.save(model, f"{folder}/embed.onnx", save_as_external_data=False)
FIM
rm "$dir/mtg_embed_fp32.onnx" "$dir/mtg_embed_fp32.onnx.data"
stat --format '%n: %s bytes' "$dir/embed.onnx"
