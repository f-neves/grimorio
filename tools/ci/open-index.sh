#!/usr/bin/env bash
# Abre um índice de cartas e confere que é o que o manifesto descreve.
#
# Uso: tools/ci/open-index.sh <manifesto> <arquivo aberto>
set -euo pipefail

manifest=$1
bank=$2
field() { jq -re ".$1" "$manifest"; }
same() {
  [ "$2" = "$3" ] && return
  echo "::error::$manifest não confere: $1 devia ser $2, e é $3"
  exit 1
}

format=$(field format)
packed=$(dirname "$manifest")/$(field file)
same 'o nome do manifesto' "$(basename "$manifest")" "$(basename "$packed" | cut -d- -f1)-$format.json"
same 'o tamanho' "$(field bytes)" "$(stat -c %s "$packed")"
gunzip -c "$packed" > "$bank"
same 'o tamanho aberto' "$(field opened_bytes)" "$(stat -c %s "$bank")"
same 'o sha256' "$(field sha256)" "$(sha256sum "$bank" | cut -d' ' -f1)"
same 'o user_version' "$format" "$(sqlite3 "$bank" 'PRAGMA user_version')"
same 'o integrity_check' ok "$(sqlite3 "$bank" 'PRAGMA integrity_check')"
