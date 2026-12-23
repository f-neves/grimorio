# 0010 · A página em dois arquivos

Data: 23/12/2026. Estado: aceita. Entra em vigor com o PR 61.

## Contexto

Com a tela do deck e a de adicionar carta, a página passou de 1,27 MB de WebAssembly, 508 KB com gzip. Quem abre o site para ver a lista de decks baixava tudo antes da primeira tela. O limite combinado para dividir era de 450 KB com gzip.

## Decisão

- **Dois arquivos.** O inicial tem a casca, a lista de decks e o que ela usa. O pedaço do deck tem a tela do deck, a de adicionar carta e o `grimorio-scryfall`. Ele é pedido logo depois que a lista aparece, mesmo sem abrir deck.
- **O pedaço tem soma própria.** O `index.html` leva a do programa, do WebAssembly inicial e do carregador, recalculadas depois da divisão. O carregador leva a soma e o tamanho do pedaço, baixa aos poucos e confere o SHA-384 antes de compilar. Sem `crypto.subtle` o pedaço não abre: o site exige HTTPS. Partes de montagens diferentes não se misturam: a soma não bate, e a tela oferece recarregar. Isso protege de arquivo estragado e de cache velho, não de um servidor malicioso, que trocaria também o `index.html`.
- **Falha do pedaço é estado da tela.** Rede caída, publicação nova, soma errada e demora têm frase e nova tentativa. O prazo é de 15 s sem receber nada, e não do download inteiro. A nova tentativa vai à rede, e não ao cache, que pode ter guardado o arquivo estragado.
- **O separador fica à parte**, em `tools/split`, fora do workspace, com `Cargo.lock` próprio e versões exatas. É chamado pelo trunk. O `xtask` segue sem dependências.
- **Tetos** para cada arquivo e para a soma, pela regra da medida mais 2%.
- **Função com `wasm_split` só no binário da página.** Ela é sempre exportada. Numa biblioteca que o worker também usa, o que ela alcança vai para o worker: na primeira tentativa foram 208 KB, e o teto acusou.
- **Quem publica** serve por HTTPS, e o WebAssembly inicial com `Content-Type: application/wasm`. Sem o tipo ele abre pelo caminho lento; o pedaço não depende disso.

## Medidas no CI

| | Bytes | Com gzip |
|---|---|---|
| Página inteira, antes | 1.278.075 | 508.087 |
| Inicial | 785.273 | 309.394 (antes das correções) |
| Pedaço do deck | 532.696 | 219.633 (antes das correções) |

A 1,6 Mbit/s, num computador, a primeira tela foi de 3,8 s para 2,9 s. O site leva 3 s a mais para montar, e o separador, meio minuto quando não está em cache. No aplicativo os dois arquivos são locais, e o ganho é pequeno.

## Descartado

- **Um pedaço por tela:** mais arquivos e mais falhas possíveis para telas que se abrem uma depois da outra.
- **Só emagrecer:** o que sobrou pesa porque é usado.
- **Separar sem conferir a soma:** perderia a proteção que a página já tinha.
- **`integrity` no `fetch` do pedaço:** o navegador só entrega a resposta inteira, e não dá para ver que o download parou.
