# 0002 · Workspace

Data: 22/12/2026. Estado: aceita.

## Decisão

Um repositório e um workspace. Os crates entram quando houver código para eles, com o prefixo `grimorio-`:

| Crate | Papel | Pode depender de |
|---|---|---|
| `grimorio-core` | regras sem IO | nenhum outro crate do workspace |
| `grimorio-store` | SQLite: esquema, migrações e consultas | `core` |
| `grimorio-scryfall` | busca, limite de pedidos e cache | `core` |
| `grimorio-sync` | conta e sincronização com o Supabase | `core`, `store` |
| `grimorio-ui` | telas e componentes em Leptos | `core` e as interfaces dos demais |
| `grimorio-web` | entrada do site e worker do banco | todos |
| `grimorio-app` | casca Tauri e plugin Android | todos |
| `xtask` | automação, sem dependências externas | nenhum |

- `unsafe_code = "forbid"` e os lints do workspace desde o primeiro commit. Se a macro de entrada do Tauri no Android exigir, só o `grimorio-app` baixa para `deny`, com a exceção escrita no ponto de uso.
- Versões de biblioteca fixadas com `=` em `[workspace.dependencies]`.
- O WebAssembly tem teto de tamanho no CI e divisão em pacotes por área. `wasm-opt --all-features` não é usado: gera instruções que navegadores em uso não aceitam.
- Código de prova fica em `provas/<nome>/`, fora do workspace, no ramo de quem prova. No `main` entra só o resultado, em `docs/provas/`.
