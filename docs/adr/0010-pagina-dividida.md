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

## Acréscimo: "Trazer meus dados" (24/12/2026, PR 85)

A janela que importa a lista colada saiu do pedaço do deck. A do backup e a da conta virão para o mesmo arquivo. São agora quatro: o inicial, o do deck, o de "Trazer meus dados" e um comum aos dois últimos.

- **O arquivo dos dados só é pedido quando a janela abre.** Quem não importa não o baixa. No site, a primeira abertura da janela pede internet, mesmo com o deck aberto. No aplicativo ele vem no APK, e a janela abre em modo avião.
- **O comum é pedido junto com o primeiro que precisa dele, uma vez só**, e nada começa antes de os dois chegarem. Todos levam a soma SHA-384 no carregador, e a montagem para se faltar alguma.
- **A falta do arquivo dos dados é dita na janela**, com o deck aberto por baixo. "Recarregar" espera as gravações de todos os decks abertos, e não só as do que está na tela.
- **Não muda o que foi descartado:** não é um arquivo por tela. É um para o que se usa poucas vezes e pesa.

| Site, em bytes | Antes | Depois |
|---|---|---|
| Inicial | 781.338 | 782.552 |
| Pedaço do deck | 750.165 | 528.864 |
| Comum | | 80.640 |
| Trazer meus dados | | 164.582 |

Abrir o deck pelo endereço, a 1,6 Mbit/s e com o processador 4 vezes mais lento, foi de 9,2 s para 8,5 s. O servidor da medida não comprime; com compressão o ganho deve ser menor, por volta de 0,3 s, pela conta. Com a rede livre, empate.
## Acréscimo: quanto vale um arquivo a mais (27/12/2026)

O separador junta os comuns pequenos, contando cada arquivo a mais como um número de bytes. Com os 16 KiB de fábrica, a coleção baixava 16.843 bytes que só os outros pedaços usam. Passa a 4 KiB.

| Site | 16 KiB | 4 KiB |
|---|---|---|
| Coleção ao abrir, em bytes | 597.907 | 584.154 |
| Arquivos da coleção | 5 | 6 |
| Arquivos do deck | 5 | 7 |
| Abrir a coleção | 3.831 ms | 3.845 ms |
| Abrir um deck | 3.983 ms | 4.056 ms |

Medianas de cinco no Chrome, com nada guardado, 1,6 Mbit/s, 150 ms de ida e volta, processador 4 vezes mais lento, brotli e HTTP/1.1. Os arquivos são pedidos todos juntos, com até 7 ms entre o primeiro e o último. O tempo não melhora: o ganho é baixar menos.

## Descartado

- **Um pedaço por tela:** mais arquivos e mais falhas possíveis para telas que se abrem uma depois da outra.
- **Só emagrecer:** o que sobrou pesa porque é usado.
- **Separar sem conferir a soma:** perderia a proteção que a página já tinha.
- **`integrity` no `fetch` do pedaço:** o navegador só entrega a resposta inteira, e não dá para ver que o download parou.
