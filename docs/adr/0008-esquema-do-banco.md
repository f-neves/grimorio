# 0008 · Esquema do banco no aparelho

Data: 22/12/2026. Estado: aceita. As colunas de sincronização dependem da prova 5 (ADR 0005).

## Contexto

Hoje cada linha do deck e da coleção repete os dados da carta (tipo, custo, cores, nomes), e cada tela os completa sozinha, linha por linha. As gravações não dizem o que mudou, e as telas releem tudo depois de cada toque.

## Decisão

- **Dados do usuário e dados da carta ficam separados.** A linha do deck e a da coleção guardam o id da impressão, o `oracle_id`, o nome e o que é do usuário (quantidade, zona, condição, etiquetas). Tipo, custo, cores, faces e nomes ficam numa tabela local de impressões, uma linha por impressão. Ela é refeita a partir do Scryfall e não sincroniza. Os nomes que um deck aprendeu numa importação são do usuário: ficam por deck, em `deck_names`, e sincronizam com ele.
- **Colunas de sincronização desde a primeira versão**, em toda tabela do usuário: `id` (uuid criado no aparelho), `rev`, `base` e `deleted_at`. `base` guarda os valores da última versão vinda do servidor, vazia se a linha nunca subiu. O que mudou é a diferença entre a linha e a `base`, sem marca à parte que possa ficar errada, menos na quantidade, que sobe como operação (ADR 0006).
- **A identidade do ADR 0007 é garantida pelo banco**, com índice único só entre as linhas não apagadas. Carta sem impressão usa o nome normalizado.
- **Toda gravação é uma transação** e devolve as linhas que mudaram e as que saíram, para a tela não reler o resto.
- **O banco recusa o que o programa não sabe ler:** zona, acabamento e condição só com os códigos conhecidos, etiquetas só como lista JSON. Linha que se juntou a outra aponta para ela em `merged_into` (ADR 0006).
- **Uma migração por versão**, numerada em `user_version`, cada uma numa transação. Banco de versão mais nova que o programa não é aberto.
- O `grimorio-store` é síncrono. As interfaces assíncronas ficam no `core`, e quem as liga ao `store` é o worker do site e a casca do aplicativo.

## Descartado

- **Uma tabela com todas as operações pendentes:** para quase tudo guardaria a mesma informação duas vezes, porque a sincronização precisa do valor final, não do caminho. A exceção é a quantidade (ADR 0006, corrigido em 25/12/2026): somar, tirar e transferir cópias sobem na ordem em que foram feitos, e só eles ganham tabela. Ela entra na migração que ligar a sincronização; antes da primeira entrada na conta não há o que registrar.
- **Copiar o esquema 31 do aplicativo atual:** traz as repetições e a identidade antiga. O importador faz a passagem.

## Quando a primeira migração fecha (22/12/2026)

A migração 0001 pode mudar enquanto nenhum banco criado por ela estiver fora das máquinas de desenvolvimento. Ela fecha no merge do primeiro APK com banco que vai para a página de teste, ou na primeira prévia pública do site, o que vier antes. Daí em diante, toda mudança de esquema é migração nova, com teste de subida a partir da anterior e com dados.

**Fechou em 22/12/2026**, no merge do PR 27 (`dc41a1a`). O teste de subida parte de cada versão, com os dados de `migrations/dados`, e confere que nenhuma linha muda, além de `integrity_check` e `foreign_key_check`. Cada merge no `main` publica um APK de teste, então uma migração fecha no merge do PR que a traz.

**Migração 0006 (24/12/2026):** só dados. Nas impressões `transform` e `modal_dfc`, a cor passa da soma das duas faces à da face da frente: ficam as que estão no custo dela, a parte de `mana_cost` antes de " // ". Limite: a coluna só junta as faces que têm custo, então uma frente sem custo com verso que tem ficaria com a cor do verso. Nenhuma carta é assim hoje. O índice de nomes de antes de 2027 passa pela mesma conta quando é lido, para não desfazer a correção.
