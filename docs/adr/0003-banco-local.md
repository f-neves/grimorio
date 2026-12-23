# 0003 · SQLite nos dois lados

Data: 22/12/2026. Estado: aceita, sujeita às provas 1 e 4 (ADR 0005).

## Contexto

O site e o aplicativo guardam os dados no aparelho e precisam das mesmas consultas. O site atual já usa SQLite em WebAssembly, gravado em OPFS por um worker.

## Decisão

- Aplicativo: `rusqlite` nativo. Site: SQLite em WebAssembly com OPFS, num worker dedicado.
- O `rusqlite` 0.44 compila para `wasm32-unknown-unknown` pelo `sqlite-wasm-rs`. A prova 4 diz se o mesmo código de consulta serve aos dois lados. Se não servir, o site usa o pacote oficial do SQLite em JavaScript atrás da mesma interface.
- A interface do banco é por caso de uso ("decks com contagens", "aplicar lote da sincronização"), nunca linha a linha: no aplicativo cada chamada do WebView serializa JSON, e no site cada uma atravessa o worker.
- No site só uma aba abre o banco por vez. A segunda mostra um aviso com a opção de tentar de novo, nunca um erro.
- **Primeiro acesso ao site novo:** o site atual guarda os dados do usuário no Supabase, não no navegador. O novo baixa a conta inteira para o OPFS, em páginas, e compara as linhas recebidas com a contagem exata do servidor, tabela por tabela (o Supabase corta em 1.000 linhas por consulta, por padrão e sem erro), antes de mostrar as telas como prontas.
- **Banco do aplicativo atual:** trazer decks e coleção é desejável, não obrigatório. Um só importador lê o arquivo `.db` antigo, venha ele da instalação por cima ou de um backup escolhido pelo usuário. Leva decks, coleção, locais e etiquetas, e mostra o que entrou e o que ficou de fora. É testado com um banco inventado. O arquivo original nunca é alterado.
- A mesma bateria de consultas roda nos dois lados no CI, com a versão do SQLite conferida.

- **Depois da prova 4 (22/12/2026):** o mesmo código em `rusqlite` serve aos dois lados, sem o pacote em JavaScript. Toda conexão liga `PRAGMA foreign_keys`, porque o padrão difere. A busca por prefixo é por faixa, não por `LIKE`. A carga do índice usa linhas já em ordem, `cache_size` de 64 MB e nenhum índice repetido. Backup importado entra com nome provisório, passa pelo `integrity_check` e só então substitui o banco.

## Índice de cartas

Decidido em 23/12/2026. É um arquivo SQLite pronto, em inglês e português, separado do banco do usuário. Baixa-se na primeira abertura e, depois, inteiro quando passa de 30 dias; não vai no APK nem se atualiza por diferença. Com os dados completos são 34.709 cartas, 6,9 MB para baixar e 15,6 MB no aparelho. Os detalhes estão no `CONTRACTS.md`, em "Índice de nomes". Falta medir num aparelho.

## Descartado

- **IndexedDB no site:** obrigaria a escrever cada consulta duas vezes.
- **VFS `opfs` com `SharedArrayBuffer`:** exige cabeçalhos COOP e COEP no servidor. O `opfs-sahpool` não exige, mas só deixa uma aba abrir o banco por vez.
