# Prova 3 · Navegação no Android

Data: 22/12/2026. Estado: **passou no emulador**; falta repetir no aparelho do autor (ADR 0005).

## Ambiente

- O mesmo emulador e a mesma instalação da prova 1: Android 14, x86_64, WebView 113.0.5672.136.
- Telas de `provas/navegacao/` (Leptos, rotas por caminho, sem `#`) dentro do APK do Tauri 2.13.1, em modo release, sem CSP.
- Toques e Voltar enviados pelo `adb`. A recarga e a abertura direta foram pedidas ao WebView pelo protocolo de depuração, porque a casca não tem botão para isso.

## Resultado

| Caso | Resultado |
|---|---|
| Tocar em `/`, `/decks/2` e `/decks/2/cartas/3` | a rota e o endereço batem em cada passo |
| Recarregar `/decks/2/cartas/3` | volta na mesma carta; a página foi mesmo recarregada (uma variável criada antes sumiu) |
| Voltar depois de recarregar | `/decks/2`, depois `/`, com a lista de decks |
| Voltar na raiz | sai para a tela inicial do Android |
| Gesto de voltar pela borda | igual à tecla, dentro das telas e na raiz |
| Abrir `/decks/1/cartas/3` direto pelo endereço | abre a carta certa |
| Rota inexistente, `/nao/existe` | cai na página "não encontrada" do roteador; Voltar funciona |
| Reabrir depois de sair, com o processo vivo | abre na raiz, com a lista |
| Reabrir com o processo morto | abre na raiz, com a lista |

Não foi preciso roteador próprio nem rota por hash: o Tauri entrega o `index.html` para um caminho que não é arquivo.

## Observações para o produto

- `list_decks` levou de 675 a 931 ms em cinco chamadas, e a lista apareceu 1,5 s depois de recarregar e voltar. A prova copia 137 MB de banco a cada chamada; o produto copia uma vez, na migração.
- O comando da prova é síncrono, e o Tauri roda comando síncrono na thread principal. Consulta ao banco no produto deve ser comando assíncrono.
- Ao sair e reabrir, o aplicativo volta à raiz, não à tela em que estava. Guardar a última rota é decisão de produto.

## O que o emulador não prova

- O WebView do aparelho, que o Google atualiza à parte e pode ser de outra versão.
- O gesto de voltar com a animação do fabricante e em Android mais novo que o 14.
- Voltar com o teclado aberto ou com janela sobreposta: a casca não tem nenhum dos dois.
- Aplicativo fechado pelo sistema por falta de memória.
