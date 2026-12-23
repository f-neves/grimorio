#!/usr/bin/env bash
# Sai com 0 se o Scryfall responde, na API e nas imagens, a quem está nesta rede.
set -euo pipefail

for url in 'https://api.scryfall.com/cards/named?exact=Opt' \
  https://cards.scryfall.io/small/front/b/b/bbc99a51-1501-4525-a3cc-f48249b64bed.jpg; do
  curl -sSf --retry 2 --max-time 20 -A ci-check/1.0 -H 'Accept: */*' -o /dev/null "$url" || {
    echo "Sem resposta de $url"
    exit 1
  }
done
