# 0005 · Provas antes de reescrever telas

Data: 22/12/2026. Estado: aceita.

Nada da arquitetura abaixo foi verificado neste projeto. Cada prova é um programa mínimo em `provas/<nome>/`, com o resultado em `docs/provas/<número>-<nome>.md`: o que foi medido, em que aparelho e o que falhou.

| Prova | Passa quando | Se falhar |
|---|---|---|
| 0 · Chave | a chave de assinatura sai do EAS e a impressão SHA-256 dela é igual à do APK instalado | migrar por backup e restauração |
| 1 · Instalação por cima | um APK do Tauri instala sobre o aplicativo atual sem desinstalar, abre pelo `rusqlite` o banco que ele deixou e lista os decks; no aparelho, abertura a frio em até 2 s e APK `arm64-v8a` sem scanner de até 40 MB | migrar por backup e restauração |
| 2 · Scanner | num aparelho real: WebView transparente com a câmera atrás, pelo menos 10 quadros analisados por segundo e mediana de até 1,5 s entre a carta parada e o nome lido, em 20 cartas | rever o ADR 0001 |
| 3 · Navegação | rota funda abre, recarrega e volta pelo botão Voltar do Android | roteador próprio ou rota por hash |
| 4 · Banco no navegador | SQLite em OPFS chamado do Rust, dados presentes depois de recarregar, 150 mil linhas gravadas em até 15 s e busca por prefixo em até 50 ms no computador; o tamanho do WebAssembly vira a base do primeiro teto | pacote oficial em JavaScript atrás da mesma interface |
| 5 · Sincronização (fase 2) | os casos do ADR 0006, com dois clientes sem rede e um relógio adiantado, dão o resultado escrito antes | rever o ADR 0006 |

As provas 0 e 1 no aparelho são desejáveis: se não forem feitas, vale a saída delas, o backup importado.

Prova 2, definido em 22/12/2026, antes de qualquer medida em aparelho: quadro analisado é o que passou pela busca do contorno da carta. O nome pode ser lido só em parte deles, porque o que o usuário sente é a mediana de 1,5 s, que não muda. O resultado diz os dois números.

Os limites são pontos de partida: mudar um deles exige o motivo escrito aqui.

As provas 1 e 3 rodam primeiro no emulador. A 1 só termina no aparelho do autor, com backup do banco e a chave de assinatura verdadeira.
