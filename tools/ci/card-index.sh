#!/usr/bin/env bash
# Baixa os dados em massa do Scryfall e monta, numa passada só, o índice de nomes e o de
# impressões, cada um com o seu manifesto.
#
# Uso: tools/ci/card-index.sh <pasta de saída>
set -euo pipefail

out=$1
agent='grimorio-index/1'
data=$out/all_cards.jsonl.gz
names=$out/indice.db
prints=$out/impressoes.db
mkdir -p "$out"
# Também quando algo falha no meio.
trap 'rm -f "$data" "$names" "$prints"' EXIT

fail() {
  echo "::error::$1"
  exit 1
}

bulk=$(curl -fsS --retry 3 --max-time 30 -A "$agent" -H 'Accept: application/json' https://api.scryfall.com/bulk-data |
  jq -ce '.data[] | select(.type == "all_cards")')
updated=$(jq -re .updated_at <<< "$bulk")
url=$(jq -re .jsonl_download_uri <<< "$bulk")
size=$(jq -re '.compressed_size | numbers' <<< "$bulk") ||
  fail 'O Scryfall não informou o tamanho dos dados (compressed_size)'

# Vai para o disco porque, num cano, a nova tentativa do curl emendaria os dados no que
# já tinha passado. Desiste abaixo de 100 kB/s por 30 s. Depois de 10 min não tenta de
# novo: com os 10 min da última tentativa, são no máximo 20 dos 30 do job.
curl -fsS --retry 3 --retry-all-errors --retry-max-time 600 --max-time 600 \
  --speed-limit 100000 --speed-time 30 -A "$agent" -o "$data" "$url" ||
  fail "Os dados do Scryfall não baixaram (saída $? do curl)"
got=$(stat -c %s "$data")
[ "$got" = "$size" ] ||
  fail "Dados do Scryfall incompletos ou trocados: esperava $size bytes, vieram $got"

gunzip -c "$data" |
  cargo run --release --locked --package grimorio-index -- "$names" "$updated" "$prints"

# Uso: pack <nome publicado> <arquivo montado>
pack() {
  local name=$1 raw=$2 format hash file
  format=$(sqlite3 "$raw" 'PRAGMA user_version')
  hash=$(sha256sum "$raw" | cut -d' ' -f1)
  file=$name-${hash:0:16}.db.gz
  gzip -9 -n -c "$raw" > "$out/$file"
  jq -n --argjson format "$format" --arg updated "$updated" --arg file "$file" --arg hash "$hash" \
    --argjson bytes "$(stat -c %s "$out/$file")" --argjson opened "$(stat -c %s "$raw")" \
    '{format: $format, updated_at: $updated, file: $file, bytes: $bytes, opened_bytes: $opened, sha256: $hash}' |
    tee "$out/$name-$format.json"
}
pack cartas "$names"
pack impressoes "$prints"
