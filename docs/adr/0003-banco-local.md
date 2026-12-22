# 0003 · SQLite nos dois lados

Data: 22/12/2026. Estado: aceita, sujeita às provas 1 e 4 (ADR 0005).

## Contexto

O site e o aplicativo guardam os dados no aparelho e precisam das mesmas consultas. O site atual já usa SQLite em WebAssembly, gravado em OPFS por um worker.

## Decisão

- Aplicativo: `rusqlite` nativo. Site: SQLite em WebAssembly com OPFS, num worker dedicado.
- O `rusqlite` 0.44 compila para `wasm32-unknown-unknown` pelo `sqlite-wasm-rs`. A prova 4 diz se o mesmo código de consulta serve aos dois lados. Se não servir, o site usa o pacote oficial do SQLite em JavaScript atrás da mesma interface.
- A interface do banco é por caso de uso ("decks com contagens", "aplicar lote da sincronização"), nunca linha a linha: no aplicativo cada chamada do WebView serializa JSON, e no site cada uma atravessa o worker.
- A mesma bateria de consultas roda nos dois lados no CI, com a versão do SQLite conferida.

## Descartado

- **IndexedDB no site:** obrigaria a escrever cada consulta duas vezes.
- **VFS `opfs` com `SharedArrayBuffer`:** exige cabeçalhos COOP e COEP no servidor. O `opfs-sahpool` não exige, mas só deixa uma aba abrir o banco por vez.
