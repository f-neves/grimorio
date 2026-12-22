# Contratos

API pública de cada crate do workspace. Mudança aqui vem antes da mudança no código.

## `grimorio-core`

Regras sem entrada nem saída, conferidas com as referências gravadas do TypeScript (`tools/referencias/`).

| Módulo | O que oferece |
|---|---|
| `text` | `normalize_name`: a chave de busca de um nome, a mesma do índice de cartas |
| `collation` | `CollationKey` e `compare_names`: ordem alfabética, igual à do navegador nos alfabetos latinos |
| `card_meta` | `TypeGroup`, terreno básico, carta que se lê girando, `Color`, filtro de cores e o que o formato pede |
| `format_rules` | `format_profile`, `any_number_limit` e `copy_limit`: cópias que um deck aceita |
| `card_sort` | `SortMode` e `sort_cards`: ordem das listas do deck e da coleção |
| `deck_import` | `parse_deck_list`: lista em texto para `ParsedEntry`, com edição e número |
| `csv` | `parse_collection_csv`: CSV de coleção para `CsvRow` |

Os códigos gravados no banco vêm de `code()` em `CardZone`, `CardFinish`, `CardCondition` e `SortMode`.

Os contratos de banco, busca e sincronização entram depois das provas de arquitetura (`docs/adr/0005-provas.md`).
