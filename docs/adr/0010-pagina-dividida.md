# 0010 · A página em dois arquivos

Data: 23/12/2026. Estado: aceita. Entra em vigor com o PR 61.

## Contexto

Com a tela do deck e a de adicionar carta, a página passou de 1,27 MB de WebAssembly, 508 KB com gzip. Quem abre o site para ver a lista de decks baixava tudo antes da primeira tela. O limite combinado para dividir era de 450 KB com gzip.

## Decisão

- **Dois arquivos.** O inicial tem a casca, a lista de decks e o que ela usa. O pedaço do deck tem a tela do deck, a de adicionar carta e o `grimorio-scryfall`. Ele é pedido logo depois que a lista aparece, mesmo sem abrir deck.
- **O pedaço tem soma própria.** O `index.html` e o `fetch` do pedaço levam `integrity` recalculado depois da divisão. Partes de montagens diferentes não se misturam: a soma não bate, e a tela oferece recarregar.
- **Falha do pedaço é estado da tela.** Rede caída, publicação nova, soma errada e demora têm prazo, frase e nova tentativa. Nenhuma deixa a tela esperando para sempre.
- **O separador fica à parte**, em `tools/split`, fora do workspace, com `Cargo.lock` próprio e versões exatas. É chamado pelo trunk. O `xtask` segue sem dependências.
- **Tetos** para cada arquivo e para a soma, pela regra da medida mais 2%.
- **Função com `wasm_split` só no binário da página.** Ela é sempre exportada. Numa biblioteca que o worker também usa, o que ela alcança vai para o worker: na primeira tentativa foram 208 KB, e o teto acusou.
- **Quem publica** serve os `.wasm` com `Content-Type: application/wasm`. Sem isso, a lista abre e o deck não.

## Medidas no CI

| | Bytes | Com gzip |
|---|---|---|
| Página inteira, antes | 1.278.075 | 508.087 |
| Inicial | 783.453 | 309.394 |
| Pedaço do deck | 533.022 | 219.633 |

A 1,6 Mbit/s, num computador, a primeira tela foi de 3,8 s para 2,9 s. O site leva 3 s a mais para montar, e o separador, meio minuto quando não está em cache. No aplicativo os dois arquivos são locais, e o ganho é pequeno.

## Descartado

- **Um pedaço por tela:** mais arquivos e mais falhas possíveis para telas que se abrem uma depois da outra.
- **Só emagrecer:** o que sobrou pesa porque é usado.
- **Separar sem `integrity`:** perderia a conferência que a página já tinha.
