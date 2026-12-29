# 0004 · Scanner em Kotlin e instalação por cima

Data: 22/12/2026. Estado: aceita, sujeita às provas 1 e 2 (ADR 0005).

## Decisão

- **Scanner** (mudou em 29/12/2026): o Kotlin só abre a câmera, com a CameraX, e entrega cada quadro ao Rust pela memória (`grimorio-frame`). Quem acha a carta e lê o texto é o `grimorio-reader`, com as redes PP-OCRv6 no motor rten, e qual carta foi lida é decidido no `grimorio-core`. A prévia fica atrás do WebView, que é transparente nessa tela. **Nenhuma imagem sai do processo do aplicativo**, nem para arquivo, registro ou rede. À página chegam só os eventos, em texto. Antes disto o plano era ler em Kotlin, com ML Kit e OpenCV, e não passar imagem ao Rust.
- As redes vão dentro do APK, sem compressão, e o Rust as lê de lá. Não entram no repositório: a montagem as baixa de endereço fixo, com a soma conferida.
- **Instalação por cima:** o aplicativo novo usa o pacote `com.neves.grimorio`, a mesma chave de assinatura e um `versionCode` maior, para encontrar o banco que o atual deixou em `files/SQLite/mtgdecks.db`.
- O banco antigo é copiado antes de qualquer leitura, como arquivo, junto com o `-wal` (e o `-journal`, se houver), e só a cópia é aberta. O original não é alterado nem apagado pela migração. A cópia por arquivo é segura aqui porque nenhum outro processo tem o banco aberto; o `-shm` é refeito pelo SQLite. Falha ao copiar o `-wal` para a migração: na prova 1, um deck inteiro estava só nele, e copiar só o `.db` o perderia sem dar erro. Conferir antes o espaço livre, porque o índice de cartas está no mesmo arquivo (137 MB com dois decks).
- A cópia é feita uma vez, na migração. Consulta ao banco é sempre comando assíncrono: o Tauri roda o síncrono na thread principal.
- O último `versionCode` publicado do aplicativo atual é 2. O novo começa em 3 ou mais.
- A chave de assinatura fica fora do repositório e só é usada em build do `main`, nunca em build de PR.

- **A instalação por cima não trava o projeto** (22/12/2026): os dados antigos são desejáveis, não obrigatórios. Sem a chave verdadeira, o caminho é importar o backup do aplicativo atual.

- **WebView mínimo: 97** (23/12/2026). Abaixo dele a política de segurança barra o WebAssembly, porque o motor não entende `'wasm-unsafe-eval'`, e o aplicativo ficava numa tela vazia. No lugar dela, o `requirements.js` avisa e ensina a atualizar pela Play Store. Usar `'unsafe-eval'` alcançaria só mais uma versão e afrouxaria a política em todos os aparelhos. Visto em emulador: 66, 83, 91 e 95 mostram o aviso, 101 e 113 abrem. Do 97 ao 100 vale a tabela de compatibilidade, sem prova.

## Descartado

- **Leitura de texto no WebView:** mais lenta e sem acesso ao ajuste fino da câmera.
- **Pacote novo, lado a lado com o atual:** não enxerga o banco antigo. Fica como saída, com backup e restauração, se a prova 1 falhar.
