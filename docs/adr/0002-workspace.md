# 0002 · Workspace

Data: 22/12/2026. Estado: aceita.

## Decisão

Um repositório e um workspace. Os crates entram quando houver código para eles, com o prefixo `grimorio-`:

| Crate | Papel | Pode depender de |
|---|---|---|
| `grimorio-core` | regras sem IO, tipos e as interfaces (traits) de banco, busca e sincronização | nenhum outro crate do workspace |
| `grimorio-store` | SQLite: esquema, migrações e consultas | `core` |
| `grimorio-calls` | os pedidos ao banco em texto, usados pelo worker do site e pela casca do aplicativo; quem atende fica atrás da feature `store` | `core`; `store` só com a feature |
| `grimorio-scryfall` | busca, limite de pedidos e cache | `core` |
| `grimorio-supabase` | cliente HTTP do Supabase: sessão, consulta e gravação | nenhum outro crate do workspace |
| `grimorio-sync` | conta e protocolo de sincronização | `core`, `supabase` |
| `grimorio-reader` | leitor da câmera: do quadro ao texto, e uma carta depois da outra; só no lado nativo do aplicativo | `core` |
| `grimorio-frame` | a passagem do quadro da câmera do Kotlin para o Rust, por JNI, e mais nada | nenhum |
| `grimorio-ui` | telas e componentes em Leptos | só `core` |
| `grimorio-web` | entrada do site e worker do banco | todos |
| `grimorio-app` | casca Tauri e plugin Android | todos |
| `grimorio-index` | gerador do índice de nomes, a partir dos dados em massa do Scryfall; ferramenta do CI, fora dos pacotes do site e do aplicativo | `core`, `scryfall`; `store` só nos testes |
| `xtask` | automação, sem dependências externas | nenhum |

- A `ui` só conhece as interfaces do `core`, todas assíncronas. Quem entrega as implementações é o `web` e o `app`. Assim o SQLite e o cliente HTTP não entram no pacote das telas.
- `unsafe_code = "forbid"` e os lints do workspace desde o primeiro commit. Vale também para o `grimorio-app`: a macro de entrada do Tauri no Android compila com a regra (prova 1).
- A exceção é a `grimorio-frame` (29/12/2026): o Java acha a função nativa pelo nome, e exportar um nome pede `unsafe`. Ela usa `unsafe_code = "deny"`, com o motivo escrito no ponto, e repete os outros lints do workspace. Os pontos do quadro são copiados, e nenhum endereço da câmera sobrevive à chamada. O `cargo xtask scan` confere que ela é a única e que o resto dos lints é igual.
- Versões de biblioteca fixadas com `=` em `[workspace.dependencies]`.
- O WebAssembly tem divisão em pacotes por área e teto de tamanho no CI: a medida do próprio CI mais 2%, arredondada para cima ao milhar de bytes. Função nova que passa do teto o sobe no mesmo PR, com a medida e o motivo no texto do PR; passar sem função nova é defeito a procurar. `wasm-opt --all-features` não é usado: gera instruções que navegadores em uso não aceitam.
- Código de prova fica em `provas/<nome>/`, fora do workspace, no ramo de quem prova. No `main` entra só o resultado, em `docs/provas/`.
