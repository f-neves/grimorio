#!/usr/bin/env bash
# Baixa os dados em massa do Scryfall e monta o índice de nomes e o manifesto dele.
#
# Uso: tools/ci/card-index.sh <pasta de saída>
set -euo pipefail

out=$1
agent='grimorio-index/1'
mkdir -p "$out"

bulk=$(curl -fsS --retry 3 -A "$agent" -H 'Accept: application/json' https://api.scryfall.com/bulk-data |
  jq -ce '.data[] | select(.type == "all_cards")')
updated=$(jq -re .updated_at <<< "$bulk")
url=$(jq -re .jsonl_download_uri <<< "$bulk")

raw=$out/indice.db
curl -fsS --retry 3 -A "$agent" "$url" | gunzip |
  cargo run --release --locked --package grimorio-index -- "$raw" "$updated"

hash=$(sha256sum "$raw" | cut -d' ' -f1)
file=cartas-${hash:0:16}.db.gz
gzip -9 -n -c "$raw" > "$out/$file"
jq -n --arg updated "$updated" --arg file "$file" --arg hash "$hash" \
  --argjson bytes "$(stat -c %s "$out/$file")" --argjson opened "$(stat -c %s "$raw")" \
  '{format: 1, updated_at: $updated, file: $file, bytes: $bytes, opened_bytes: $opened, sha256: $hash}' \
  > "$out/cartas-1.json"
rm "$raw"
cat "$out/cartas-1.json"
