# Contratos

API pública de cada crate do workspace. Mudança aqui vem antes da mudança no código.

## `grimorio-core`

Regras sem entrada nem saída, conferidas com as referências gravadas do TypeScript (`tools/referencias/`).

| Módulo | O que oferece |
|---|---|
| `text` | `normalize_name`: a chave de busca de um nome, a mesma do índice de cartas |
| `collation` | `CollationKey` e `compare_names`: ordem alfabética, igual à do navegador para as letras de A a Z com qualquer acento e para Æ, Œ, Ø, Ł, Đ, Ð, ß, Þ, Ŋ e ı; as outras letras vêm depois do Z |
| `card_meta` | `TypeGroup`, terreno básico, carta que se lê girando, `Color`, filtro de cores e o que o formato pede |
| `format_rules` | `format_profile` e `copy_limit`: cópias que um deck aceita. O limite próprio de uma carta vem do `oracle_text` em inglês, nunca do texto impresso (`limit_from_text`) ou, sem ele, do nome (`limit_from_name`) |
| `card_sort` | `SortMode` e `sort_cards`: ordem das listas do deck e da coleção |
| `deck_import` | `parse_deck_list`: lista em texto para `ParsedList`: cartas com zona, edição, número e a linha original, mais os avisos que a tela deve mostrar |
| `csv` | `parse_collection_csv`: CSV de coleção para `ParsedCollection`: as linhas, mais as condições que não se reconheceu e entraram como NM |

Os códigos gravados no banco vêm de `code()` e voltam por `from_code()`, que devolve `None` para código desconhecido, em `CardZone`, `CardFinish`, `CardCondition` e `SortMode`.

Os contratos de banco, busca e sincronização entram depois das provas de arquitetura (`docs/adr/0005-provas.md`).

## `grimorio-ui`

Telas e componentes em Leptos, comuns ao site e ao aplicativo.

| Item | O que oferece |
|---|---|
| `App` | o aplicativo inteiro: roteador e telas. O endereço que não existe mostra a tela de não encontrado |

## `grimorio-web`

Entrada do site, montada com `trunk build --release --locked` em `crates/grimorio-web`, com o trunk 0.22.2, o wasm-bindgen 0.2.130 e o wasm-opt `version_131`, fixados no `Trunk.toml`: outra versão do trunk recusa montar. O `dist/` usa caminhos absolutos: quem publica serve na raiz e devolve o `index.html` para endereço que não é arquivo.

Conferências do site montado, as mesmas do CI:

- `cargo xtask size crates/grimorio-web/dist`: falha se o WebAssembly passar do teto, que fica em `xtask/src/size.rs`.
- `node tools/ci/smoke.mjs crates/grimorio-web/dist`: cada endereço da lista do arquivo abre e recarrega no Chrome sem janela, sem erro no console. Tela com rota nova entra na lista.
