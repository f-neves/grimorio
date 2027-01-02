#!/usr/bin/env bash
# O computador de mentira do envio das imagens: a chave, o certificado e o código de uma rodada só,
# e o QR deles, que o emulator.sh põe na cena da câmera. Nada disto vai ao registro.
#
# Uso: tools/ci/send-code.sh <pasta nova>
set -euo pipefail

out=$1
here=$(dirname "$0")
mkdir -p "$out"
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes \
  -keyout "$out/chave.pem" -out "$out/certificado.pem" -days 2 -subj /CN=Grimorio 2> /dev/null
openssl x509 -in "$out/certificado.pem" -outform der -out "$out/certificado.der"
openssl rand 16 | basenc --base64url | tr -d '=\n' > "$out/codigo.txt"
# O desenhador de QR. Python puro, sem dependência.
echo 'segno==1.6.6 --hash=sha256:28c7d081ed0cf935e0411293a465efd4d500704072cdb039778a2ab8736190c7' > "$out/requirements.txt"
python3 -m venv "$out/python"
"$out/python/bin/pip" install --quiet --disable-pip-version-check --no-deps --only-binary :all: --require-hashes -r "$out/requirements.txt"
"$out/python/bin/python" "$here/send-code.py" "$out"
echo "Código do envio desenhado, $(stat -c %s "$out/codigo.png") bytes"
