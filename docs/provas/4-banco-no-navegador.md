# Prova 4 · banco no navegador

Data: 22/12/2026. Resultado: **passou**. O mesmo código em `rusqlite` roda nativo e no navegador, com os dados em OPFS.

## Onde foi medido

- Computador com Ryzen 7 2700X, 16 GB e Windows 10. Chrome 159.0.8154.113 instalado, sem janela (`--headless=new`), com perfil descartável. Não foi medido em celular nem em outro navegador.
- Página servida sem COOP nem COEP (`crossOriginIsolated` falso).
- `rusqlite` 0.44.0, `sqlite-wasm-rs` 0.7.1, `sqlite-wasm-vfs` 0.3.1 e `wasm-bindgen` 0.2.130. São compatíveis entre si: o `libsqlite3-sys` 0.41 aceita `sqlite-wasm-rs` 0.7.x, e os dois lados usam o mesmo `rsqlite-vfs` 0.2.
- O código fica em `provas/banco-web/`, no ramo da prova.

## Resultado

| Prova | Resultado |
|---|---|
| Bateria de consultas nos dois lados | saída idêntica byte a byte |
| `sqlite_version()` | 3.55.0 no nativo e no navegador |
| Recarregar a página; fechar e abrir o Chrome | mesmos dados |
| 150 mil linhas em até 15 s, do jeito de hoje | 9,3 a 13,5 s em 9 cargas de 3 rodadas |
| 150 mil linhas, com os ajustes abaixo | 1,0 a 1,1 s |
| Prefixo em até 50 ms, por faixa | mediana de 0,2 ms e pior caso de 1,3 ms, vistos da página |
| Prefixo com `LIKE`, como no código atual | mediana de 17 a 19 ms, pior caso de 45 a 63 ms |
| Importar `.db` em modo WAL e exportar | `integrity_check` ok nos dois, mesmos dados |
| Importar arquivo estragado | recusado, com o banco atual intacto |

### Onde está o custo da carga

Milissegundos para gravar 150 mil nomes, duas voltas:

| Variante | 1ª | 2ª |
|---|---|---|
| como hoje | 9786 | 11257 |
| `cache_size` de 64 MB | 2095 | 1583 |
| linhas na ordem da chave | 1957 | 1531 |
| sem o índice `card_names_norm` | 6787 | 5299 |
| em ordem e sem esse índice | 1280 | 1145 |
| os três ajustes | 1115 | 1007 |

As linhas chegam fora de ordem e a memória padrão do SQLite, de 2 MB, não comporta os índices: as páginas vão e voltam do disco. Interpretar o JSON (21 MB) custa menos de 0,1 s. O índice `card_names_norm` repete o começo da chave primária, e a busca por faixa já usa o da chave.

### Busca por prefixo

`LIKE 'abc%'` percorre o índice inteiro (`SCAN`), porque o `LIKE` do SQLite ignora maiúsculas e o índice não. A forma `name_norm >= ? AND name_norm < ? || char(1114111)` faz `SEARCH` e devolve o mesmo resultado na bateria.

### Segunda aba

O erro vem de `createSyncAccessHandle`, com o nome `NoModificationAllowedError`. A biblioteca guarda a exceção original em `OpfsSAHError::Opfs`, então o Rust reconhece o caso pelo nome, sem ler a mensagem. A primeira aba segue funcionando, e a segunda abre no mesmo worker quando a primeira fecha.

### Tamanho do WebAssembly, em release

Inclui o SQLite, o `rusqlite`, o `serde_json` e o código da prova.

| Montagem | Bytes | Com gzip |
|---|---|---|
| `opt-level = 3` | 1 839 443 | 741 269 |
| `opt-level = 3` e `wasm-opt -O3` | 1 749 762 | 718 227 |
| `opt-level = "s"` | 1 259 835 | 551 237 |
| `opt-level = "s"` e `wasm-opt -Os` | 1 180 213 | 537 801 |

A última passou na prova inteira e grava no mesmo tempo que as outras.

## Diferenças entre os dois lados

- **Chaves estrangeiras:** o SQLite nativo do `rusqlite` sai de fábrica com elas ligadas; o do navegador, desligadas. Ligar por `PRAGMA` em toda conexão.
- **WAL:** no navegador, pedir WAL devolve `delete`, sem erro. A importação troca dois bytes do cabeçalho (18 e 19) para tirar o arquivo do modo WAL; o resto sai igual.
- **Exportar** exige fechar a conexão. Aberta, a resposta é "file is in use".
- **Importar** não confere a integridade, só o cabeçalho, e não aceita um nome que já existe. A prova importa com nome provisório, confere e então troca.

## O que falhou no caminho

- A compilação precisa de um `clang` com alvo WebAssembly, porque o `sqlite-wasm-rs` compila o SQLite em C. No Windows serviu o do NDK do Android (28.2). O CI precisa de um.
- `strip = true` no Cargo apaga a seção que o `wasm-bindgen` lê para saber os recursos usados. Os nomes saem com `--remove-name-section`.

## Não medido

- Celular, Firefox e Safari.
- Queda no meio de uma gravação, disco cheio e a limpeza de dados feita pelo próprio navegador.
- O pacote oficial em JavaScript, que era a saída caso esta falhasse.
