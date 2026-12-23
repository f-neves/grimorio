# 0004 · Scanner em Kotlin e instalação por cima

Data: 22/12/2026. Estado: aceita, sujeita às provas 1 e 2 (ADR 0005).

## Decisão

- **Scanner:** plugin Android em Kotlin com CameraX, ML Kit e OpenCV. A prévia da câmera fica atrás do WebView, que é transparente nessa tela. Imagem não atravessa para o Rust: só texto e medidas. Qual carta foi lida é decidido no `grimorio-core`.
- **Instalação por cima:** o aplicativo novo usa o pacote `com.neves.grimorio`, a mesma chave de assinatura e um `versionCode` maior, para encontrar o banco que o atual deixou em `files/SQLite/mtgdecks.db`.
- O banco antigo é copiado antes de qualquer leitura, como arquivo, junto com o `-wal` (e o `-journal`, se houver), e só a cópia é aberta. O original não é alterado nem apagado pela migração. A cópia por arquivo é segura aqui porque nenhum outro processo tem o banco aberto; o `-shm` é refeito pelo SQLite. Falha ao copiar o `-wal` para a migração: na prova 1, um deck inteiro estava só nele, e copiar só o `.db` o perderia sem dar erro. Conferir antes o espaço livre, porque o índice de cartas está no mesmo arquivo (137 MB com dois decks).
- A cópia é feita uma vez, na migração. Consulta ao banco é sempre comando assíncrono: o Tauri roda o síncrono na thread principal.
- O último `versionCode` publicado do aplicativo atual é 2. O novo começa em 3 ou mais.
- O modelo do ML Kit (dentro do APK ou baixado pelo Google Play Services) é escolhido na prova 2, com o tamanho do APK medido nos dois casos.
- A chave de assinatura fica fora do repositório e só é usada em build do `main`, nunca em build de PR.

- **A instalação por cima não trava o projeto** (22/12/2026): os dados antigos são desejáveis, não obrigatórios. Sem a chave verdadeira, o caminho é importar o backup do aplicativo atual.

- **WebView mínimo: 97** (23/12/2026). Abaixo dele a política de segurança barra o WebAssembly, porque o motor não entende `'wasm-unsafe-eval'`, e o aplicativo ficava numa tela vazia. No lugar dela, o `requirements.js` avisa e ensina a atualizar pela Play Store. Usar `'unsafe-eval'` alcançaria só mais uma versão e afrouxaria a política em todos os aparelhos. Visto em emulador: 66, 83, 91 e 95 mostram o aviso, 101 e 113 abrem. Do 97 ao 100 vale a tabela de compatibilidade, sem prova.

## Descartado

- **Leitura de texto no WebView:** mais lenta e sem acesso ao ajuste fino da câmera.
- **Pacote novo, lado a lado com o atual:** não enxerga o banco antigo. Fica como saída, com backup e restauração, se a prova 1 falhar.
