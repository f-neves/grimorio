#!/bin/sh
# Confere se o leitor de cartas de mentira está numa página montada. Ele inventa cartas, e nunca
# pode chegar a quem tem uma coleção de verdade.
#
#   tools/ci/fake-reader.sh <dentro|fora> <pasta>
#
# Procura um texto que só ele tem. Na página de desenvolvimento ele tem de estar: é a prova de que
# a busca acharia.
set -eu

where=${1:?uso: fake-reader.sh <dentro|fora> <pasta>}
dist=${2:?uso: fake-reader.sh <dentro|fora> <pasta>}
if [ -z "$(find "$dist" -name '*.wasm' -print -quit)" ]; then
  echo "$dist não tem nenhum WebAssembly: não é uma página montada" >&2
  exit 1
fi
# As duas montagens têm nomes de arquivo diferentes: olha todos.
found=$(grep -rla 'leitor-pedidos' "$dist" || true)
case "$where" in
  dentro)
    [ -n "$found" ] || { echo "a busca não achou o leitor de mentira em $dist, e ele está lá" >&2; exit 1; }
    ;;
  fora)
    [ -z "$found" ] || { echo "o leitor de mentira entrou em: $found" >&2; exit 1; }
    ;;
  *)
    echo "ou dentro, ou fora" >&2
    exit 1
    ;;
esac
echo "leitor de mentira $where de $dist, como se esperava"
