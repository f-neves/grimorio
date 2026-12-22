# 0005 · Provas antes de reescrever telas

Data: 22/12/2026. Estado: aceita.

Nada da arquitetura abaixo foi verificado neste projeto. Cada prova é um programa mínimo em `provas/<nome>/`, com o resultado em `docs/provas/<número>-<nome>.md`: o que foi medido, em que aparelho e o que falhou.

| Prova | Passa quando | Se falhar |
|---|---|---|
| 1 · Instalação por cima | um APK do Tauri instala sobre o aplicativo atual sem desinstalar, abre pelo `rusqlite` o banco que ele deixou e lista os decks | migrar por backup e restauração |
| 2 · Scanner | câmera atrás do WebView, nome de uma carta lido e quadros por segundo medidos num aparelho real | rever o ADR 0001 |
| 3 · Navegação | rota funda abre, recarrega e volta pelo botão Voltar do Android | roteador próprio ou rota por hash |
| 4 · Banco no navegador | SQLite em OPFS chamado do Rust, com os dados presentes depois de recarregar | pacote oficial em JavaScript atrás da mesma interface |

As provas 1 e 3 rodam primeiro no emulador. A 1 só termina no aparelho do autor, com backup do banco e a chave de assinatura verdadeira.
