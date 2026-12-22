# Prova 1 · Instalação por cima

Data: 22/12/2026. Estado: **passou no emulador**; falta o aparelho do autor, com a chave verdadeira (ADR 0005).

## Ambiente

- Emulador novo, Android 14 (API 34, `google_apis`, x86_64), sem interface gráfica.
- Aplicativo atual: a versão V04 (`com.neves.grimorio`, `versionCode` 2), reassinada com uma chave de teste descartável.
- Aplicativo novo: `provas/apk/` do ramo `app/001`, com Tauri 2.13.1 e `rusqlite` 0.44.0 (SQLite 3.55.0), `versionCode` 3. O APK de release saiu do CI sem assinatura e foi assinado na máquina com a mesma chave de teste.

## Resultado

| Verificação | Resultado |
|---|---|
| `adb install -r` sobre o V04, sem desinstalar | `Success`; `versionCode` 2 para 3, mesma data de primeira instalação |
| O mesmo APK assinado com outra chave | recusado: `INSTALL_FAILED_UPDATE_INCOMPATIBLE` |
| Caminho do banco | `files/SQLite/mtgdecks.db`, como esperado |
| Leitura pelo `rusqlite` | esquema 31, `integrity_check` `ok` |
| Decks criados pela tela do V04 | "Goblins" com 2 cartas e "Elfos" com 3, os dois listados |
| SHA-256 do `.db`, do `-wal` e do `-shm` originais | iguais antes da instalação, depois da primeira leitura e depois de mais cinco aberturas |

### Dados ainda no `-wal`

O V04 foi fechado à força cerca de 1,5 s depois do toque que gravou a última carta. O `.db` ficou com 81,1 MB e o `-wal` com 55,8 MB. Lido sozinho, o `.db` tem só o deck "Goblins", com 1 carta: o deck "Elfos" inteiro estava no `-wal`. Com o `-wal` copiado junto, nada se perdeu.

Copiar só o `.db` perderia dados sem nenhum erro. A migração precisa tratar a falha na cópia do `-wal` como falha da migração.

### Tamanho do APK (sem scanner, sem assinatura)

| Arquitetura | Bytes | MB |
|---|---|---|
| `arm64-v8a` | 10.641.285 | 10,6 |
| `armeabi-v7a` | 8.580.603 | 8,6 |
| `x86_64` | 11.159.626 | 11,2 |

O limite do ADR 0005 é 40 MB para `arm64-v8a`. A tela da prova é uma página HTML mínima: as telas do produto vão somar.

### Abertura a frio, só como referência

`am start -W`, `TotalTime`: 1.780 ms na primeira abertura depois de instalar; depois 714, 757, 701, 621 e 836 ms (mediana 714). Mede até a primeira janela, não até a lista aparecer. O limite de 2 s vale no aparelho.

### `unsafe_code = "forbid"`

Não impede a macro de entrada do Tauri: o APK acima foi montado de novo com a regra no `Cargo.toml` da prova, com os mesmos tamanhos. Controle: uma função `#[unsafe(no_mangle)]` escrita à mão no mesmo arquivo é recusada pelo compilador. A exceção prevista no ADR 0002 para o `grimorio-app` não é necessária por causa da macro.

## Observações para a migração

- O índice de cartas do aplicativo atual está no mesmo arquivo do banco: num aparelho recém-instalado, com dois decks, são 137 MB entre `.db` e `-wal`. A cópia exige esse espaço livre.
- `list_decks` da prova copia o banco a cada chamada. O produto deve copiar uma vez.

## O que o emulador não prova

- Que a chave guardada no EAS é a do APK instalado no celular (prova 0). Com outra chave, o Android recusa a instalação, como visto acima.
- O banco real, com mais dados e que passou pelas migrações antigas em vez de nascer no esquema 31.
- Processador ARM, tempo de abertura, espaço livre e versão do Android e do WebView do aparelho.
- Instalação pelo próprio celular, com os avisos do Android e do Play Protect. Aqui foi pelo `adb`.
