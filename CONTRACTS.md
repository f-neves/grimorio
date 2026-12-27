# Contratos

API pública de cada crate do workspace. Mudança aqui vem antes da mudança no código.

## `grimorio-core`

Regras sem entrada nem saída, conferidas com as referências gravadas do TypeScript (`tools/referencias/`).

| Módulo | O que oferece |
|---|---|
| `text` | `normalize_name`: a chave de busca de um nome, a mesma do índice de cartas |
| `unicode` | de onde vêm as tabelas do Unicode: do crate, sempre fora do WebAssembly e, nele, com a feature `unicode-tables` (o worker do banco), ou de quem chama `use_decomposer` antes de comparar nomes. A página usa as do navegador, e a `App` já faz a chamada. Sem uma nem outra, calcular uma chave entra em pânico. O CI compara as duas no Chrome numa amostra: 16 nomes e as letras de oito blocos do Unicode, menos U+209D a U+209F, que o navegador ainda sem elas põe em outro lugar da ordem (a chave de busca é a mesma) |
| `collation` | `CollationKey` e `compare_names`: ordem alfabética, igual à do navegador para as letras de A a Z com qualquer acento e para Æ, Œ, Ø, Ł, Đ, Ð, ß, Þ, Ŋ e ı; as outras letras vêm depois do Z |
| `card_meta` | `TypeGroup` e `is_land`, pela face da frente (as duas metades no leiaute `split`), terreno só no verso, terreno básico, carta que se lê girando, `Color`, filtro de cores e o que o formato pede |
| `format_rules` | `format_profile` e `copy_limit`: cópias que um deck aceita. O limite próprio de uma carta vem do `oracle_text` em inglês, nunca do texto impresso (`limit_from_text`) ou, sem ele, do nome (`limit_from_name`) |
| `card_sort` | `SortMode` e `sort_cards`: ordem das listas do deck e da coleção |
| `deck_import` | `parse_deck_list`: lista em texto para `ParsedList`: cartas com zona, edição, número, acabamento (`*F*` e `*E*`) e a linha original, mais os avisos que a tela deve mostrar, as linhas que não viraram carta (`ignored`) e se há uma parte separada só por linha em branco (`has_loose_part`) ou se tudo ficou no bloco "About" (`is_only_about`). `has_quantity` diz se a linha traz quantidade |
| `csv` | `csv_text`: os bytes do arquivo em texto. `parse_collection_csv`: o texto em `ParsedCollection`, com as linhas, as condições que não se reconheceu e entraram como NM, os acabamentos que não se reconheceu e entraram como comuns, as células de proxy que não se reconheceu e entraram como cartas reais, e as linhas que não entraram. `CsvSearch`, a busca das edições, e `csv_cards` levam as linhas a `CollectionImport::import_csv`. `write_collection_csv` e `write_collection_text`: a exportação |
| `card_filter` | `CardFilter`, o filtro da tela do deck; `CollectionFilter` e `CollectionIndex`, o da coleção |
| `backup` | `BackupStore`, a importação do backup do aplicativo antigo, com a pergunta e a resposta dela |
| `batch` | `BatchStore`, a leva da câmera: as cartas que passaram por ela, na ordem, e o que cada uma pôs na coleção |
| `account` | `AccountStore`, a entrada do que se leu da conta do site antigo, com a pergunta e a resposta dela |
| `import` | o que o backup e a conta têm em comum: `RawImport::read` leva das linhas da origem às que podem entrar; `ImportChoice`, `ImportConfirmation` e `ImportSummary` são a escolha, a confirmação e o resumo |
| `storage` | `StoreError`, `Reply` e o estado do banco (`StoreStatus`, `StoreAccess`), comuns às interfaces de banco |
| `deck_stats` | `deck_stats`: do deck principal, terrenos, cópias com terreno só no verso (`back_lands`, fora de `lands` e dentro da curva), custo médio, curva de mana, cópias por tipo e quantas ficaram fora da curva por falta de dados; `mana_column`: a coluna da curva de uma carta, para o filtro por custo |
| `collection` | `CollectionStore`, a interface para ver e mudar a coleção; `CollectionImport`, a das listas e arquivos que entram nela; `CollectionUse`, a do cruzamento dela com os decks; e os tipos que as três recebem e devolvem; `deck_totals`, o total da seção dos decks |
| `decks` | `DeckStore`, a interface dos decks, com os tipos que ela recebe e devolve; `over_limit`, a conta do limite de cópias |
| `search` | `CardSearch`, a busca de cartas; `KnownCards`, o que o aparelho já viu; `CardIndex`, o índice de nomes |

Os códigos gravados no banco vêm de `code()` e voltam por `from_code()`, que devolve `None` para código desconhecido, em `CardZone`, `CardFinish`, `CardCondition` e `SortMode`.

### `DeckStore`

Uma interface por área, só com casos de uso. A tela guarda um `Rc<dyn DeckStore>`. Cada chamada recebe valores próprios e devolve `Reply<T>`, uma resposta assíncrona que não empresta nada e pode ser esperada em qualquer tarefa da tela. Quem implementa é o `grimorio-web` (pedido ao worker) e o `grimorio-app` (chamada à casca).

| Chamada | Entra | Volta |
|---|---|---|
| `list` | | `Vec<DeckSummary>`: contagem, cores e capa, na ordem do usuário |
| `read` | deck | `Deck`: o resumo e as cartas, cada uma com os dados da impressão |
| `create` | nome, formato | `DeckSummary`; entra no começo da lista |
| `update` | deck, `DeckChange` (nome, formato, capa ou virtual) | `DeckWritten` |
| `reorder` | decks, na ordem nova | |
| `delete` | deck | |
| `add_card` | deck, `NewDeckCard` | `CardsWritten` |
| `add_cards` | deck, `Vec<NewDeckCard>` | `CardsWritten` |
| `set_quantity` | carta, quantidade; zero remove | `CardsWritten` |
| `remove_cards` | cartas | `CardsWritten` |
| `clear` | deck | `CardsWritten` |
| `move_cards` | cartas, zona | `CardsWritten` |
| `set_proxy` | cartas, sim ou não | `CardsWritten` |
| `tag_cards` | cartas, `TagEdit`: as etiquetas a pôr e a tirar | `CardsWritten`, só com as linhas que mudaram |
| `set_printings` | `PrintingChange` por carta: troca de edição ou pendente identificada | `CardsWritten` |
| `replace_cards` | deck, a lista já resolvida | `CardsWritten` |
| `lacks_card_data` | | se há carta, nos decks ou na coleção, sem os dados da impressão e que valha pedir agora |

- Falta de espaço, em qualquer gravação de qualquer interface, é `StoreError::NoSpace`, e nada dela entrou. No navegador, vale também para a cota do site, na gravação e ao abrir o banco. Liberado o espaço, repetir o mesmo pedido pode dar certo, menos `append` e `finish` do backup: o arquivo já foi largado, e a tela o manda de novo, do `begin`. Uma exceção no navegador: se ele grava no arquivo do banco menos do que se pediu, sem acusar a cota, a resposta é `Failed`, e também nada entrou.
- Cada gravação é uma transação. Com erro, o banco fica como estava; id que não existe mais desfaz a chamada inteira, com `StoreError::NotFound`.
- `CardsWritten` traz as linhas que mudaram, já como ficaram, as que saíram, o resumo novo dos decks delas (vazio se nada mudou) e as cartas gravadas que passaram do limite de cópias. Nada é cortado: a tela decide.
- Linhas só se juntam quando ficam idênticas (ADR 0007). As etiquetas postas à mão se somam; se um lado usa a automática e o outro está sem nenhuma, fica a automática. Quando duas linhas do deck se juntam, a quantidade para em 4 294 967 295.
- A mesma carta, na lista e no limite de cópias, é a de mesma impressão ou mesmo `oracle_id`. A linha sem edição procura a carta pelo nome: primeiro o inteiro (exibido, inglês ou impresso), depois uma das faces. Se o nome serve a duas cartas, ela fica à parte, como pendente, só com as de mesmo nome. O limite de cópias olha só as linhas do deck; a importação, também as impressões guardadas. O nome nunca junta duas cartas conhecidas.
- Impressão sem `id` ou sem `oracle_id` é recusada com `StoreError::Invalid`.
- `changed` traz também as linhas do deck que só ganharam dados novos da impressão. As outras telas abertas releem.
- `add_card` e `add_cards` seguem uma regra só, a de `decks::add_lines`. `add_line` é ela para uma carta: recebe as linhas do deck e a `NewDeckCard`, aplica a soma e devolve em que linha a carta ficou. Serve à prévia da tela; `NewLine` leva o id provisório, e a linha é nova se ficou com ele.
  - A pedida (`NewPrinting::Asked`) e a que só tem nome ficam na linha idêntica, ou entram como linha nova. A edição que a pessoa viu e aceitou é pedida.
  - A sugerida (`NewPrinting::Suggested`) soma à linha que a carta já tem na mesma zona, com o mesmo acabamento e a mesma marca de proxy, em qualquer edição: a de mais cópias e, no empate, a primeira do deck. Só sem nenhuma ela vira linha nova.
  - A pendente conta como linha da carta. Se ela é a escolhida e a zona não tem a carta com edição, em nenhum acabamento, ela ganha a edição e o nome da sugerida. Se tem, a pendente soma e continua pendente.
  - A carta da pendente é achada só pelos nomes que as linhas do deck e a carta nova mostram. Diferente da importação, não entram as impressões guardadas no aparelho nem os nomes que o deck aprendeu, que a tela não tem. No pior caso a sugerida entra ao lado da pendente, e nenhuma cópia se perde.
  - A soma que passaria de 4 294 967 295 é `Invalid`, com o nome da carta, e nada muda.
- `add_cards` é tudo ou nada, e o resultado é o de um `add_card` por carta, na ordem, com uma resposta só: cada linha aparece uma vez em `changed`, já somada, e cada carta acima do limite, uma vez em `over_limit`. O erro diz a posição e o nome da carta que o causou. Lista vazia não grava e volta vazia, sem conferir o deck. Não há limite de linhas, como na importação. A chamada não tem id, como o da importação da coleção: depois de `Interrupted`, a tela relê o deck antes de repetir, ou a lista que entrou soma em dobro.
- `replace_cards` só mexe nas cartas que a lista cita, zona por zona: não troca o deck inteiro, e as outras ficam como estão. A quantidade da lista passa a ser a da carta naquela zona. A quantidade que veio sem edição fica primeiro com as linhas que o deck já tem, da mais antiga para a mais nova, cada uma na sua edição e acabamento. Só o que faltar escolhe edição: a sugerida (`NewPrinting::Suggested`) ou, sem ela, a de uma linha do deck que a lista não cita, depois a que a lista traz para a mesma carta. Se só ficarem linhas sem edição, a primeira ganha a de outra linha do deck ou a sugerida. Se a lista marca foil ou etched, vale a marca. Importar de novo a mesma lista não muda nada.
- Na importação, a linha sem edição é da única carta que tem o nome dela. Os donos de um nome são contados em todas as impressões guardadas no aparelho, mesmo as que nenhum deck usa mais, nas linhas do deck e da lista e nos nomes que o deck aprendeu: primeiro pelo nome inteiro (exibido, inglês ou impresso) e, sem dono, por uma das faces. Com dois donos, a linha fica à parte, mesmo que só um deles esteja no deck: uma pendente a mais não é perda, uma cópia a menos é.
- O nome inteiro só ganha da face de outra carta se uma linha do deck ou da lista o exibe, se é o nome em inglês dela ou se o deck o aprendeu assim. Se o aparelho o conhece só pelas impressões guardadas, conta como empate. Assim, conhecer mais impressões pode levar uma linha a achar a carta que não achava, ou a ficar à parte, mas nunca de uma carta para outra.
- O nome que o aparelho só conhece de uma carta vale para ela, mesmo que exista outra com o mesmo nome que ele nunca viu.
- O nome que só uma linha exibe continua valendo depois que ela sai: a importação o anota no deck, com a carta dele, se alguma linha sem edição o usa. A anotação só vale nas importações daquele deck, some com ele e não segura cópia nenhuma. Quando o usuário diz que uma linha é de outra carta (`set_printings`), ou quando a última linha da carta sai do deck, tudo o que o deck aprendeu da carta antiga é apagado. Quando ele corrige só o nome exibido, o deck esquece o nome antigo, se nenhuma outra linha da carta o exibe.
- A anotação é dado do usuário e vai na sincronização junto do deck. Enquanto ela não existe, um segundo aparelho pode deixar pendente uma linha que o primeiro acha.
- A pendente de duas faces também é dona delas. Quando a lista a cita por uma face, a linha que fica leva o nome inteiro.
- Na lista importada, proxy não vira cópia real. A quantidade da lista é o total da carta na zona: ficam primeiro as cópias reais que já existem, depois as proxies que já existem, na edição delas, e só o que ainda faltar entra como cópia real. Com 1 proxy no deck, a lista com 4 deixa 1 proxy e 3 reais. Se a lista marcar proxy numa carta, vale o que ela diz para aquela carta e zona.
- A carta gravada traz os dados da impressão, e o banco os guarda. `DeckCard::printing` só fica vazio na carta pendente ou quando a linha chegou por sincronização antes dos dados.

### `CollectionStore`, `CollectionImport` e `CollectionUse`

Mesmo molde do `DeckStore`: uma transação por gravação, id que não existe mais desfaz a chamada com `NotFound`, e a resposta traz o que mudou.

| Chamada | Entra | Volta |
|---|---|---|
| `shelves` | | `Shelves`: os locais na ordem do usuário, com capa e contagem, mais a contagem e a capa de "sem local" e do total |
| `create_location` | nome | `Location`; entra no fim. Nome que já existe devolve o local que o tem |
| `rename_location` | local, nome | `Location`. Nome de outro local é `NameTaken`, e nada muda |
| `set_location_cover` | local, impressão ou nada | `Location` |
| `reorder_locations` | locais, na ordem nova | |
| `delete_location` | local | `CollectionWritten`: as cartas ficam sem local |
| `cards` | `Place`: tudo, sem local ou um local | `CollectionRead`: as linhas, e `is_outdated` se algo mudou enquanto elas vinham |
| `pending` | | as cartas sem edição, de todos os locais |
| `add_card` | `NewCollectionCard` | `CollectionWritten` |
| `set_quantity` | carta, quantidade; zero remove | `CollectionWritten` |
| `remove_cards`, `clear` | cartas, `Place` | `CollectionWritten` |
| `move_cards` | cartas, local ou nenhum | `CollectionWritten` |
| `move_copies` | `SomeCopies` por carta, local ou nenhum | `CollectionWritten` |
| `set_proxy`, `set_for_trade` | cartas, sim ou não | `CollectionWritten` |
| `tag_cards` | cartas, `TagEdit`: as etiquetas a pôr e a tirar | `CollectionWritten`, só com as linhas que mudaram |
| `edit_cards` | `CollectionEdit` por carta: edição, nome, acabamento, condição | `CollectionWritten` |
| `edit_copies` | `CopiesEdit`: a linha, quantas cópias, e a edição, o acabamento, a condição, proxy, troca e etiquetas novas | `CollectionWritten` |
| `restore` | `CollectionUndo`, o que veio em `CollectionWritten::undo` | `CollectionWritten`, sem `undo` |

As listas e os arquivos que entram, em `CollectionImport`:

| Chamada | Entra | Volta |
|---|---|---|
| `import` | `ImportId`, a lista já resolvida | `Imported`: o que houve com cada linha, e em `written.undo` como desfazer tudo |
| `import_csv` | `ImportId`, `CsvCard` por linha do arquivo, a confirmação, se houver | `CsvAnswer`: `Done`, com o mesmo de `import`, ou `Ask`, com a pergunta |

O cruzamento com os decks, em `CollectionUse`:

| Chamada | Entra | Volta |
|---|---|---|
| `withdraw` | pedidos, `Place`, se vale proxy | `Withdrawn`: por pedido, o que saiu e quanto faltou |
| `find_cards` | cartas | `CardUse` de cada uma: decks, locais e a marca de múltiplos decks |
| `deck_copies` | deck | por linha do deck, quantas cópias reais a coleção tem |
| `usage` | | `CardUse` de todas as cartas dos decks, menos terreno básico |
| `in_decks` | | `CardInDecks` de todas as cartas dos decks, com terreno básico: os decks de cada uma e as linhas da coleção que são dela |
| `set_shared` | carta, cópias ou nada | `CardUse` |

- **São três interfaces por causa do tamanho.** A tela leva todos os pedidos da interface que usa, também os que não faz. Pedido novo entra na do assunto dele.
- **`cards` com `is_outdated`: a tela é obrigada a ler de novo.** A resposta vem em partes de 5 mil linhas, todas de uma leitura só, e uma gravação pode ser atendida entre duas delas. A lista é então a de antes da gravação, inteira e sem mistura, e chega depois da resposta dela. Conta qualquer mudança numa linha da coleção, também de outro local, e a ficha nova ou mudada de uma impressão que alguma linha usa, porque cada linha traz a ficha: enquanto `fetch_missing` grava, o aviso é comum, e a tela mostra a lista e lê outra vez quando ele acaba. O programa não repete sozinho: com gravações seguidas, não acabaria nunca. A coleção que cabe numa parte vem num pedido só, e aí `is_outdated` é sempre falso.
- Desistir de `cards`, largando a espera, faz o banco soltar o que faltava mandar. Ele guarda até 4 leituras ao mesmo tempo; a quinta larga a que está parada há mais tempo sem pedir uma parte, e essa volta `ReadDropped`. A tela da coleção trata esse erro antes de chamar `explain`: lê do começo, sem mostrar mensagem.
- Duas linhas só se juntam quando impressão, acabamento, condição, proxy, local e marca de troca são iguais. As etiquetas se somam. Cópia que o usuário não marcou nunca aparece para troca: a carta nova entra na linha com a mesma marca que ela traz.
- As mudanças valem para a linha inteira, menos `edit_copies` e `move_copies`, que tira só as cópias pedidas e leva junto condição, etiquetas e marca de troca. É a chamada do "retirar de" do scanner: para desfazer, a tela usa `restore`. Se a parte se soma a uma linha que já existe, valem as etiquetas dela. Mover a linha inteira para junto de uma igual soma as etiquetas. Pedir mais cópias do que a linha tem é `Invalid`. `edit_copies` muda as cópias pedidas, que vão para outra linha com as etiquetas da de origem, ou para a igual que já houver, com as dela e mais as postas agora. A linha que nasce de parte das cópias, nas duas chamadas, tem a data de entrada da de origem: são as mesmas cartas de papel. Sem a ficha, a edição continua. Só etiqueta em parte da linha é `Invalid`: duas linhas iguais em tudo menos nas etiquetas não existem.
- `CollectionWritten` traz todas as contagens já novas, então a tela não relê `shelves`.
- **Desfazer:** a tela guarda `CollectionWritten::undo` e o devolve em `restore`, sem olhar dentro. Voltam quantidade, local, edição, nome, acabamento, condição, proxy, troca, etiquetas e data de entrada, numa transação. `CollectionUndo::then` junta dois seguidos num só; se não são seguidos, ou se têm uma gravação em comum, devolve o segundo. A mesma gravação duas vezes é `Invalid`.
  - É `None` em `delete_location`, `clear`, nas importações e no próprio `restore`. A gravação que não mudou nada traz um vazio (`is_empty`). A linha que só ganhou ficha não entra nele.
  - `CannotUndo`, e nada muda: uma das linhas já não está como a gravação a deixou, outra igual entrou no lugar, uma etiqueta ou um local foi excluído depois, o desfazer já foi usado, ou o banco não lembra a gravação. Ele as lembra só na memória, até umas 50 mil linhas mexidas: recarregar a página ou passar o banco a outra aba as esquece. A ficha que chega no meio não conta como mudança.
  - `Invalid`: o desfazer não é o que o banco deu. Com uma linha a menos, ele criaria cópias.
  - A tela usa as linhas da resposta e não supõe o id. Hoje volta o mesmo; quando houver conta, a linha juntada que já subiu volta com outro (ADR 0006).
- Em `Totals`, `copies` e `cards` contam só cópias reais; proxy tem contagem à parte. Valor da coleção se calcula do mesmo jeito. `pending` conta linhas.
- `import` soma. A linha que não serve (sem nome, quantidade zero, impressão sem id) volta como `Refused`, com o motivo, e as outras entram. Local que não existe desfaz tudo. A tela cria o `ImportId` quando o usuário confirma a lista e usa o mesmo para tentar de novo depois de um erro: se a primeira já tinha entrado, volta o resultado dela com `is_repeated`, sem somar, e a tela relê. O mesmo id com outra lista é `Invalid`. O aparelho lembra por 30 dias.
- **Desfazer uma importação**, com `import` ou `import_csv`: `restore` com `Imported::written.undo`. A linha que nasceu sai, e a que cresceu volta ao que era. O local criado para ela é outra gravação e fica, vazio. `undo` é `None` se nada entrou ou se ela mexe em mais de 50 mil linhas. Na repetida, com `is_repeated`, vem o da primeira vez, se todas as linhas ainda estão como ela as deixou, e senão `None`. Depois de desfeita, o mesmo `ImportId` continua respondendo que já entrou, sem somar: para importar de novo, a tela cria outro `ImportId`, e nunca guarda o de uma importação que já respondeu.
- `withdraw` acha a carta em qualquer impressão, ou só na `printing_id` pedida. Saem primeiro as comuns, depois foil e etched, e entre iguais a mais antiga. Proxy só sai se pedida, depois das reais. `Taken` diz de que linha cada cópia saiu, com tudo o que é preciso para devolvê-la, menos as etiquetas.
- Tirar da coleção e pôr num deck são duas chamadas: `withdraw` e depois `add_card` do deck. Se a segunda falhar, a tela desfaz a primeira com `restore`.
- A carta sem edição é achada pelo nome, com a regra da importação de lista, contando as impressões guardadas e todas as linhas, da coleção e dos decks. O nome que um deck aprendeu numa importação não conta aqui. Nome que serve a duas cartas não escolhe nenhuma: retirar por ele diz que faltou.
- `CardUse` traz as linhas, e as contas saem dele. `used()` são as cópias reais em decks físicos, fora do maybeboard; `owned()` são as da coleção mais as que estão nesses decks; na carta usada em múltiplos decks, a quantidade informada entra no lugar da soma dos decks. O deck virtual pede cópias, em `requested()`, e não as reserva: não entra em `used()` nem em `owned()`. `missing()` são as proxies dos decks, também dos virtuais, mais o que os físicos usam e os virtuais pedem além do que existe. Com 5 livres e 6 pedidas por deck virtual, falta 1.
- **O total da coleção é só dela.** `Shelves::all` e `cards(Everywhere)` não trazem carta de deck. Os decks físicos são uma seção à parte, com `deck_totals` sobre a resposta de `in_decks`: sem o maybeboard e sem os virtuais, e a carta usada em múltiplos decks conta uma vez, com a quantidade informada.
- **`in_decks`** traz deck físico e virtual, com a zona, para a tela dizer qual é qual; o maybeboard vem e não usa a carta. Em `lines` estão as linhas da coleção que são da carta. Em `doubtful`, as que **podem** ser: a linha, da coleção ou do deck, só tem nome, e ele serve a mais de uma carta. A tela diz a dúvida. A mesma impressão é a mesma carta, ainda que falte a ficha e o nome seja outro; a linha pode estar em `lines` de duas cartas, se um deck só tem o nome. A linha com ficha que não aparece em nenhuma carta não casa com nenhum deck; da sem ficha não se sabe, porque ela pode ter outro nome, e o filtro a põe em `unsure`. A carta de deck sem `oracle_id` não está identificada: ela só casa pelo nome. `deck_copies`, `find_cards` e `withdraw` ligam pela impressão igual do mesmo jeito.
- **Filtro da coleção:** a tela monta um `CollectionIndex` com as cartas e, quando chegarem, com as de `in_decks`, e chama `filter` a cada tecla. Monta de novo quando as cartas ou os decks mudam. Enquanto `fetch_missing` roda, `in_decks` não se refaz a cada ficha que chega, e sim no fim ou em intervalos: ele lê a coleção inteira. `cards` são as que passam; `unsure`, as que passam no que se sabe delas e às quais falta a resposta de outro filtro (cor, tipo, custo ou edição sem a ficha; nome digitado que não é o da linha sem ficha, que pode ter outro; deck em dúvida, ou linha sem ficha que não casou com nenhuma carta). A tela as mostra num grupo próprio, recolhido, com o número no título, e nunca as esconde. **Obrigação da tela:** `unidentified` são as linhas de deck de que só se sabe o nome, com o deck: a carta pode estar na coleção com outro nome, e aparecer como livre estando em uso. A tela as mostra, com nome e deck, junto dos três filtros por deck: "em deck", "não está em deck" e "neste deck". Vêm as dos decks físicos nos dois primeiros e as do deck escolhido, mesmo virtual, no terceiro; nunca as do maybeboard. Entram também as que casaram pelo nome. Depois de uma importação sem fichas podem ser centenas: a lista vem recolhida, com o número no título. "Livre" é a carta que não está em nenhum deck físico, e não a sobra de cópias. `only_pending` deixa só as linhas sem edição, as mesmas que `Totals::pending` conta em cada lugar. Sozinho, elas vêm em `cards`; a linha que tem edição e espera a ficha não entra.
- **Importar CSV:** a edição de uma linha diz que carta física a pessoa tem, e o programa não a inventa nem a perde calado.
  1. `csv_text` lê os bytes: UTF-8, UTF-16 com a marca ou, se não é nenhum, Windows-1252, em que o Excel grava. Com a marca de UTF-8, ou com pelo menos tantos acentos em UTF-8 quantos bytes ruins, não se troca de codificação: o byte que não é dela vira `\u{fffd}`, e `damaged` diz as linhas, que a tela mostra.
  2. `parse_collection_csv` aceita os cabeçalhos em inglês e os da lista que o Grimório antigo salva (`Quantidade,Carta,Edição,Número,Acabamento`). Em `skipped` vão as linhas que não entram, com o número da linha no arquivo, o texto e o motivo: cortada, quantidade que não é um número de cópias, sem nome, ou título de uma parte da lista. A tela mostra todas; os títulos (`Skipped::Title`) não são erro. Só há título na lista antiga, na linha que não diz mais nada. `is_old_list` diz que é essa lista, pelo cabeçalho inteiro e na ordem dele, também o de antes, só `Quantidade,Carta`: o arquivo não tem coluna de proxy, condição nem local, e a tela avisa. Sem coluna de quantidade (`has_quantity` falso), cada linha é uma cópia, e a tela diz isso. Faltarem células vazias no fim não é corte: cortada é a que não chega ao nome ou à quantidade, e a última do arquivo que acaba no meio. Depois do número de cópias só pode vir "x" ou uma palavra como "cópias": "1 000", "1.000" e "1,000" não são um número de cópias. **Acabamento:** `unknown_finishes` são as linhas cujo acabamento não se reconheceu, com a posição e o texto, como `unknown_conditions`: entram como comuns, e a tela as mostra antes de gravar. **Proxy:** `unknown_proxies`, na mesma forma, são as linhas cuja célula de proxy não diz sim nem não: entram como cartas reais, e a tela também as mostra. `CsvError` tem a frase para a tela: mais de 500 mil linhas, ou nenhuma coluna com o nome das cartas. **Obrigação da tela, antes de gravar:** mostrar `unused_columns`, os títulos das colunas que não se leram. O cabeçalho do Moxfield que os testes usam é suposto, sem confirmação na fonte: é por essa lista que uma coluna com outro nome aparece. **A coleção pode vir por nome**, e não por sigla: se o título da coluna é `Set name`, ou se mais de uma em cada vinte células preenchidas, e pelo menos duas, não têm forma de sigla, a coluna inteira é de nomes ("Mirage" parece sigla), e vai para `set_name`, com `set_code` vazio. Abaixo disso são células estragadas, e só elas vão para `set_name`. E, quando o arquivo é a lista antiga, avisar que ela não traz proxy, condição nem local.
  3. `CsvSearch::resolve_csv`, do `grimorio-scryfall`, dá um `CsvFound` por linha, na mesma ordem. Nada é sugerido:
     - A linha só com nome não vai à rede (`NoEdition`). A que só diz o nome e o id vai, para comparar o nome, se o aparelho não tem a ficha: com outro nome é `Versions`, com um id que o Scryfall não conhece é `Lost`, e sem rede fica em `left`. `Id` é a impressão que só existe nos jogos digitais, cuja ficha vem depois.
     - **O nome se compara com a impressão do id.** Com o índice de nomes, desmente o id o nome que ele diz ser de outra carta; o que ele não conhece, não. Sem o índice, como no aplicativo Android, o nome tem de ser um dos que a impressão traz: o da carta, o impresso e o de sabor, inteiros ou de uma face, sem contar acento, caixa nem sinais. O de antes de a carta ser rebatizada só está na impressão que saiu com ele. Se não bate, em inglês ou sem idioma dito, é `Versions`. Em outro idioma vale o id, e a resposta é `OtherName`.
     - O que o arquivo escreve vale mais que o id dele. O id vale se o Scryfall o conhece, se é da carta da linha e se coleção, número e idioma, os que estiverem escritos, são os dele. O nome da coleção (`set_name`) não desmente o id, e número e idioma continuam comparados. Senão vale a edição escrita, e o que ela não diz, também o idioma, vem da impressão do id. Se a escrita não se acha, ou o idioma não se reconhece, ou se a coleção só está no id e o número escrito é outro, é `Versions`, com a impressão do id: o usuário escolhe. Com `set_name` e sem um id que o Scryfall conheça, é `Lost`: do nome não se tira a sigla. O id que não é UUID da versão 4 não conta.
     - O idioma faz parte da edição. Sem idioma no arquivo, é a inglesa; o nome em português pede a portuguesa; e a carta que só saiu em outro idioma vale se a linha diz o número. Não havendo no idioma dito, ou sendo um que não se reconhece, é `Lost`.
     - Coleção sem número só vale se a carta tem uma versão nela, no idioma dito ou, sem ele, em inglês. Com mais de uma, é `Versions`; com nenhuma, `Lost`, também quando ela só saiu em outro idioma.
     - O que o aparelho já tem não vai à rede. O resto vai em lotes de até 75, um por segundo, na fila de trás, a do `fetch_missing`: quem digita na busca passa na frente. Três tentativas por lote, com espera de 2 e 4 s. Um arquivo de 20 mil impressões que o aparelho não conhece leva uns quatro minutos e meio, pela conta dos pedidos. **Obrigação da tela:** mostrar o andamento e deixar cancelar, e não rodar a importação e o `fetch_missing` ao mesmo tempo: os dois dividem a fila de trás, e cada um demora o dobro. Cancelar é largar a resposta.
  4. `csv_cards(linhas, respostas, local)` junta tudo. `cards` vai a `import_csv`. `lost_editions` são as linhas cuja edição não se achou, e `versions`, as de "conferir a versão": mais de uma na coleção dita, ou o id do arquivo é de outra (`by_id`), e então a tela mostra as duas ditas, a escrita e a do id. Todas estão em `cards`, pendentes, e a tela mostra as duas listas, com coleção (`set_code` ou `set_name`), número e idioma do arquivo. `unchecked_sets` conta as que entraram pelo id só com o nome da coleção escrito, que não se confere: a tela diz quantas. `unchecked_names` conta as que entraram pelo id com um nome em outro idioma que não se pôde conferir (`OtherName`): a tela também diz quantas. `card` é a posição em `cards`, e com ela a tela acha a linha gravada para pôr a edição escolhida. `left` são as que ficaram sem resposta: não são gravadas, e a tela oferece tentar de novo só essas, com outro `ImportId`. Para a que falha sempre (`Failed`), e para a que tem id e ficou sem rede (`Offline`, `Busy`), a tela pode oferecer gravar como está, com `CsvRow::unchecked`: serve para restaurar a coleção num aparelho novo sem internet, também o CSV só com nome e id, e a ficha vem depois. Ela pergunta antes, e diz que vale o id, sem conferir a edição escrita.
  5. `import_csv` grava. Se a coleção já tem alguma carta, volta `Ask` e nada é gravado: `new` é o que há no arquivo e `is_here`, quanto dele já está na coleção e **dobraria**, em qualquer local e com ou sem a marca de troca: a mesma impressão, ou o mesmo nome se não há uma, com acabamento, condição e proxy iguais. Com o sim, a tela chama de novo com a mesma lista, o mesmo `ImportId` e a `confirmation`, que só vale para aquele arquivo e para a coleção exatamente como estava. Mover, trocar ou editar uma carta, mudar e desfazer, ou recarregar a página traz outra pergunta. A ficha que chega, não. Depois, `fetch_missing` traz as fichas. Ao tentar de novo as de `left`, a pergunta volta, porque a coleção já tem as outras.
- **Exportar:** o CSV tem as oito colunas do aplicativo e do site antigos, com o nome em inglês, e a do idioma (`Language`) no fim. Não leva local, etiqueta nem marca de troca, e a tela de exportar tem de dizer isso antes, etiquetas incluídas. A célula que começaria como fórmula (`=`, `+`, `-`, `@`) sai com um apóstrofo antes, que a leitura tira. Já vem com a marca de ordem de bytes. `CsvSeparator::Semicolon` separa por ponto e vírgula, que é o que o Excel em português abre em colunas; a leitura aceita os dois. Sem a ficha, a linha sai só com o nome e o id, sem coleção, número nem idioma: antes de exportar, a tela avisa se há cartas assim (`printing_id` sem `printing`), diz quantas e oferece buscar as fichas (`fetch_missing`).

### `BatchStore`

A leva da câmera, gravada carta por carta, só neste aparelho: fechar o aplicativo não a perde. A tela da leva recebe `Rc<dyn BatchStore>`.

| Chamada | Entra | Volta |
|---|---|---|
| `open` | | a leva aberta, com as cartas dela na ordem, ou nada |
| `start` | o id da leva, um uuid que a tela cria, e os padrões | `BatchStarted`. Com o id de uma que já existe, vem ela como está, ainda que fechada. Se outra está aberta, vem a aberta, com `is_other`, e a pedida não é criada |
| `set_defaults` | leva, `BatchDefaults` | `Batch`; vale das próximas cartas em diante. `Invalid` na fechada; `NotFound` se o local foi excluído |
| `keep` | leva, `BatchAsk` | `Kept` |
| `close` | leva, e se a pessoa conferiu as que entraram sozinhas | `Batch`; fechar de novo não muda a hora |

- `keep` recebe como a carta deve **ficar**, com o total de cópias, e não o que muda. Repetir o pedido cuja resposta se perdeu não faz mais nada. A carta e a coleção mudam juntas ou não mudam.
- `BatchAsk::seen` é o `rev` da carta que a tela viu, ou `None` na nova. Se já não é esse, a resposta é `Outdated`, com a carta como está. Assim a tela que recomeça a contagem não escreve por cima.
- `no` é o lugar da carta na leva. Só cresce: ao retomar, a tela continua do maior que há.
- Só `BatchStep::In` tem cópias. Carta tirada é `In` com zero. A pergunta, a ilegível e a repetida também se gravam, sem tocar na coleção.
- **Tirar e corrigir** só mexem nas cópias que a carta pôs, na linha em que elas estão agora, mesmo que ela se tenha juntado a outra. A correção muda só o que mudou na carta: o local, a condição, a troca e as etiquetas que a pessoa pôs depois ficam. Nome novo é outra carta: leva a edição do pedido, ainda que ele não tenha nenhuma. A edição da linha só fica quando ela já tem esse nome e o pedido não traz edição: a que ele traz, diferente da de antes, vale sempre. Maiúsculas, acentos e espaços a mais não fazem nome novo.
- Se a pessoa tirou, separou ou apagou cópias daquela linha por outro caminho, não se sabe se as que ficaram são as da leva: a resposta é `LineTouched`, com a linha, ou `LineGone`, se ela não existe mais. Nada se grava. A tela pergunta e, com o sim, repete o pedido com `take_anyway`, que diz o que a pergunta mostrou: `LineSeen::Here`, com a linha inteira de `LineTouched`, como veio, ou `LineSeen::Gone`, depois de `LineGone`. Vale só para aquele pedido e tira no máximo o que a linha tem. Se a linha já não é aquela, ou mudou em qualquer campo, a pergunta volta, atualizada, e nada se grava, ainda que sem o sim não houvesse pergunta. Pôr mais cópias, mover a linha inteira e juntar linhas não fazem perguntar.
- **Depois de `Done`, `BatchCard::copies` é sempre a quantidade pedida.** Se a pessoa tirou cópias por outro caminho, a coleção tem menos do que a carta diz, e tirá-las pergunta. Corrigir a carta de `LineGone` não cria cópia na coleção: para pôr de novo, a tela pede zero, com o sim, e depois a quantidade.
- Depois de um desfazer na coleção, a leva pergunta em toda linha que ele mudou, às vezes à toa. O sim que tira cópias que outra carta da leva dizia ter faz a outra perguntar também.
- `PlaceLost`: o local que a carta diz foi excluído, ou ela não diz nenhum e o da leva aberta foi excluído. Nenhuma dessas entra até haver destino: `set_defaults`, ou outro local na própria carta. As perguntas se gravam, e as que já entraram se corrigem. Na leva fechada, a pergunta se resolve com outro local, ou sem local.
- `Closed`: a leva fechada não aceita carta nova. Corrigir e tirar continuam valendo.
- `BatchCard::auto` é o que o leitor deu sem perguntar (`is_auto`), só na primeira gravação; a correção não o muda. Com `reading.why`, a regra, e `checked_at`, posto por `close`, é o que a conta dos erros do leitor usa.
- A coleção que muda por `keep` vem em `Kept::Done::written`, sem `undo`: quem desfaz é a própria leva.
- A impressão pede o id do Scryfall no idioma da carta (`BatchPrint::id`). Se o índice não o tem, a tela pergunta. A ficha dela chega depois, pelo caminho das cartas sem dados.

### `TagStore`

As etiquetas, da coleção e dos decks. Pôr e tirar é com `tag_cards`, de `CollectionStore` e de `DeckStore`: numa linha ou em várias, tudo ou nada.

| Pedido | Entrada | Saída |
|---|---|---|
| `list` | | `Vec<Tag>`: as 21 fixas, na ordem delas, e depois as outras, pelo nome |
| `create` | nome, cor ou nenhuma | `TagCreated`: `is_new` falso quando já havia uma com o nome, e é ela que volta. A tela avisa |
| `update` | chave, `TagChange`: nome ou cor | `Tag`. Nome de outra é `NameTaken` |
| `delete` | chave | de quantas linhas saiu. A tela avisa antes, com `Tag::lines` |

- **Três tipos.** `Fixed` são as funções de carta do aplicativo antigo (ramp, remoção): põem-se, tiram-se e filtram, mas não mudam nem se apagam (`Invalid`). `User` são as do usuário. `Unknown` é a chave que veio num arquivo sem dizer o nome: aparece com a própria chave como nome, e vira `User` quando ganha nome ou cor.
- **A chave** é o que fica na linha, e não muda com o nome. É a mesma do aplicativo antigo (`u:meu-combo`), então as do backup e da conta convivem com as daqui. Uma etiqueta nova com o nome antigo de outra ganha outra chave, com um número depois de um espaço (`u:combo 2`), que nome nenhum produz.
- **O nome** tem até 60 letras, numa linha só, e é só texto: a tela nunca o interpreta como HTML. Os sinais que não se veem e têm largura viram espaço; os de largura zero que não compõem nada e os de direção saem. Os que ligam letras ou emoji e os que escolhem a forma de um sinal ficam. Nomes que só diferem em caixa, acento ou no emoji ser colorido ou não ("❤" com e sem U+FE0F) são a mesma etiqueta. A cor é sempre `#rrggbb`. Com 5 mil, contando as importadas, criar outra é `TooManyTags`; importar não esbarra nisso.
- **Não faz parte da identidade da linha** (ADR 0007): somar cópias mantém as da linha, e juntar duas linhas une as das duas, sem desfazer. Parte das cópias que vai com `move_copies` para uma linha que já existe fica com as dela. Para desfazer com elas, `restore`.
- **`tags`, na carta,** vem na ordem em que foram postas. A tela que quiser a ordem das etiquetas usa a de `list`.
- **Filtro:** `CardFilter::tags` pede todas as marcadas, no deck e na coleção.
- **Automáticas:** as que o aplicativo antigo punha sozinho não entram. `ImportNotices::automatic_tags` diz em quantas linhas havia, e a tela avisa uma vez, para ninguém achar que perdeu.

### `BackupStore`

Importa o backup do aplicativo antigo, que é o arquivo `.db` inteiro dele. Lê das versões 1 a 31.

| Chamada | Entra | Volta |
|---|---|---|
| `begin` | tamanho do arquivo em bytes | nada; `Invalid` se vazio ou com mais de 500 MB; `NoSpace` se ele não cabe no aparelho |
| `append` | em que byte do arquivo o pedaço começa, e ele em base64 | nada; `Invalid` se não encaixa no anterior |
| `read` | | `ImportTotals`: decks, cópias neles, linhas e cópias da coleção |
| `finish` | a tentativa (`ImportId`, um uuid), `ImportChoice` (tudo, só os decks, só a coleção) e a confirmação, se houver | `BackupAnswer`: `Done`, com o resumo, `Ask`, com a pergunta, ou `Already`, se esta tentativa já tinha entrado; `Invalid` se o identificador não é um uuid ou se a tentativa já trouxe outra coisa |
| `entered` | a tentativa | `BackupEntered` (quando, e os totais do que entrou) se ela entrou, ou nada |
| `cancel` | | nada; apaga o arquivo que chegava |
| `last` | | quando entrou o último backup, se houve |

- **Não há como desfazer: a tela diz isso antes.** Tudo entra numa transação, e um erro não deixa nada pela metade. Só acrescenta: nada do que já existe é apagado.
- **`read` antes de gravar.** Com o banco vazio, `finish` grava direto: é o `read`, depois do último `append`, que deixa a tela dizer o que há no arquivo antes de o usuário escolher. Ele conta o arquivo inteiro, seja qual for a escolha, e só o que serve: com "tudo", é o que o resumo diz que entrou. Não grava nada, e o que foi lido espera o `finish`, que não lê de novo. O segundo `read`, ou um depois da pergunta, devolve o mesmo. Se o arquivo não serve, `Invalid`, com a frase que sairia no `finish`, menos a da soma de cópias grande demais, que só aparece ao gravar e obriga a mandar o arquivo de novo; se não chegou inteiro, também, e nos dois casos é preciso começar de novo. Sem `begin`, depois do `cancel` e depois do `finish` que gravou, `Invalid`. Um `append` depois do `read` é `Invalid` e larga o que foi lido. `finish` sem `read` antes continua valendo.
- **A tentativa** é um uuid que a tela cria antes do primeiro `finish` de um arquivo e mantém até ele entrar: na repetição depois de um erro e no sim da pergunta. Ela é gravada na mesma transação dos dados. Se a resposta do `finish` se perde (`Interrupted`, `OutdatedPage`), a tela pergunta `entered`: com resposta, entrou; sem, não entrou, e nada foi gravado. Repetir o `finish` com a mesma também não grava de novo: devolve `Already`, mesmo sem o arquivo. Com um arquivo à espera, `Already` só vem se o conteúdo e a escolha são os que entraram com ela ("tudo", num arquivo só de decks, são os decks): se não são, é `Invalid` com a frase `ATTEMPT_TAKEN`, nada é gravado, o arquivo continua à espera, e a tela cria outra tentativa. Quem trouxe só os decks e agora quer a coleção usa outra. Para trazer outra vez o mesmo arquivo de propósito, a tela cria outra. `last` só serve para mostrar a data: com o relógio do aparelho atrasado, ela pode não mudar.
- **Trava.** O backup só entra direto quando o banco não tem nada do que foi escolhido (tudo, decks ou coleção). Se já houver, venha de outro backup, de uma lista, da conta ou posto à mão, `finish` sem confirmação não grava nada e devolve `Ask`: o que for igual **dobra na coleção** e se repete nos decks, com outro nome. A tela mostra a pergunta e, com o sim, chama `finish` de novo com o `confirmation` que veio nela. O arquivo fica à espera, sem ser mandado outra vez, e a escolha pode mudar nessa hora. A confirmação só vale para aquele arquivo, com as cartas que o catálogo dele diz que são, e até mudar algo na coleção, o nome de um local, os decks que há ou o nome de um deles, ou entrar algo de outro backup ou da conta: fora disso, volta outra pergunta. Mudar e desfazer também conta. A ficha que chega e as cartas dentro dos decks, não.
- **A pergunta** traz o que há neste arquivo (`new`), quando entrou o último backup e o que entrou com ele (`last_at`, `last`), e quanto deste se repete, em decks de mesmo nome e linhas da coleção: `came_before`, o que já veio em algum backup, com a mesma identidade (ADR 0007), e `is_here`, o que está no banco agora. Em `is_here`, a carta conta em qualquer local, também se o do arquivo não existe aqui, e com ou sem a marca de troca: basta a mesma impressão, ou o mesmo nome se não há uma, com acabamento, condição e proxy iguais. Com `is_here` alto, a coleção vai dobrar. Com `came_before` alto e `is_here` baixo, o usuário apagou e está recuperando. `last_at` e `last` são `None` se nunca entrou backup. Com `last_at` e sem `last`, ou com `came_before` em `None`, um registro anterior não se lê: a tela não mostra esses números, nem zero no lugar deles.
- **`same_content`** reconhece o arquivo pelo que há nele, e não pelo que está no banco: continua valendo com decks, locais ou etiquetas renomeados ou apagados aqui depois. Diz quando entrou um arquivo com este mesmo conteúdo, e em `entered`, o que entrou dele: tudo, só os decks ou só a coleção, somadas as vezes. A tela não diz "já entrou" só porque ele veio: diz o que entrou. Com `entered` em `None`, não se sabe. E o usuário pode ter apagado depois: quem diz o que está no banco é `is_here`.
- **A escolha:** as cartas usadas em vários decks vão com os decks, os locais vão com a coleção, e as etiquetas do usuário, com qualquer uma. Escolher o que o arquivo não tem é `Invalid`, e ele continua à espera.
- **`cancel`** quando o usuário desiste, no meio do envio ou na pergunta. Sem ele, o que já chegou ocupa até 500 MB do aparelho até o próximo `begin` ou até o banco abrir de novo.
- **Deck** de nome igual ao de um que já existe entra como "Nome (2)", e `renamed_from` traz o nome do arquivo. Os decks ficam depois dos que havia, na ordem que tinham. **Local** igual a um que existe é o mesmo. **Etiqueta** se junta pelo nome, sem contar caixa, acento nem espaço sobrando: à fixa ou à do usuário que o tem, e as linhas do arquivo vão atrás. Sem igual, entra, com outra chave se a dela aqui já é de outro nome. Etiqueta do backup renomeada aqui volta como outra, porque o backup não traz id. A chave de uma fixa é a fixa, ainda que o arquivo lhe dê outro nome. A chave que está nas linhas e que o arquivo não nomeia passa pela mesma conta, com o nome que ela diz (`u:meu-combo` é "Meu Combo"): só entra como desconhecida se ninguém aqui tem o nome nem a chave. Com a chave ocupada por outro nome, nasce uma etiqueta `User`, cinza, com o nome que a chave diz, com hífen ("meu-combo"), e a origem que depois a nomeia "Meu Combo" se junta a ela enquanto ela continuar assim, cinza e com esse nome. Não há como separar dela a que o usuário criou à mão com a mesma cor cinza e o mesmo nome: a essa a origem também se junta. `loose_tags` conta umas e outras, se aqui não havia. Na conta, a chave que já veio com nome é a etiqueta em que entrou, ainda que tenha mudado de nome aqui e que a tabela da conta não venha. **Coleção** se soma, pela identidade da ADR 0007.
- A linha da coleção que já existia pode mudar além da quantidade: fica com a data mais antiga das duas, e ganha as etiquetas postas à mão no aplicativo antigo.
- `left_out` traz as linhas que não entraram e o motivo. `lost_editions`, as que entraram sem a coleção e o número que tinham no arquivo. As duas são `Sample`: os 200 primeiros, e em `more` quantas há além deles.
- `notices` conta o que entrou mudado ou não tem lugar aqui: lista de desejos, faltantes anotados à mão, histórico de valor, anotações dos decks, capas que não dizem de que carta são, locais juntados ou sem nome e etiquetas sem chave. A tela mostra uma vez só que o acabamento das cartas de deck não era guardado e que entraram como comuns (`finish_unknown`).
- A linha entra só com o id da impressão: a ficha (imagem, tipo, custo) chega depois, pela busca. `without_card` são as que nem se sabe de que carta são até lá. `without_edition` são as que o usuário tem de escolher: na coleção, também as que o aplicativo antigo marcava como pendentes. Elas entram com o nome em inglês, se o arquivo o tiver, porque sem edição é só o nome que junta a mesma carta.
- O arquivo é de fora: abre só para leitura, numa pasta à parte, e o que vem escrito nele (gatilho, visão, condição, coluna calculada, índice) não roda. Arquivo cortado, estragado, de outro programa, de versão mais nova, sem as colunas que toda versão do aplicativo antigo tinha ou sem nada a importar é `Invalid`, com a frase que a tela mostra. É o caso do backup do site, que só traz o catálogo.
- Também é `Invalid` o que passa dos limites: 500 mil linhas do usuário, 1 milhão no catálogo de cartas, 5 mil decks, 5 mil locais, 5 mil etiquetas, um texto com mais de 10 mil letras (as anotações de um deck podem ter até 1 MB). E a soma de cópias de uma carta que passaria de 4.294.967.295.
- `ArrivalLost`, em `append`, `read` e `finish`: o banco não tem mais o arquivo, porque reabriu no meio (outra aba, queda) ou porque ele foi largado. Nada entrou nesta chamada, e a tela manda o arquivo de novo. A conta responde o mesmo.
- Um erro ao receber, ler ou gravar obriga a começar de novo. O arquivo não fica inteiro na memória: cada pedaço vai para o disco, numa pasta só dele, e é apagado assim que foi lido, no `cancel`, em qualquer erro, quando a página do aplicativo recarrega e, depois de uma queda, quando o banco abre de novo. O que fica à espera da resposta são as linhas já lidas. A tela lê e manda pedaços de 1 MB, e espera a resposta de cada um antes de ler o seguinte: assim, com um arquivo de 148 MB no emulador, a memória da página voltou ao que era depois da coleta de lixo. Os roteiros `app-backup.mjs` e `app-picker.mjs` passam pela tela, com o seletor do Android.
- A pasta é `grimorio-backup` em OPFS e, no aplicativo, `backup-que-chega`. Quem abre o banco diz onde, com `Store::with_backups(BackupFolder)`. No site, ela abre depois do banco, com `Store::set_backups`: o primeiro `begin` pode esperar por ela até 3 s. Se ela não abrir, o resto do banco funciona, `begin` devolve o motivo, e o seguinte tenta de novo.

### `AccountStore`

Põe no banco o que se leu da conta do site antigo (ADR 0009). Quem lê é o `grimorio-sync`, na página: `download` traz a conta e `hand_over` a manda para cá, com `begin` e `append`. A tela chama `read`, `finish`, `cancel` e `last`. Nada disto grava na conta.

| Chamada | Entra | Volta |
|---|---|---|
| `begin` | o usuário da conta e quantas linhas vêm ao todo | nada; larga o que chegava antes |
| `append` | linhas de uma tabela, em qualquer ordem | nada; `Invalid` se passa dos limites ou se uma linha se repete |
| `read` | | `AccountContent`: decks, cópias neles, linhas e cópias da coleção, cada um `None` se não se sabe |
| `finish` | `ImportChoice` e a confirmação, se houver | `AccountAnswer`: `Empty`, `Ask`, com a pergunta, ou `Done`, com o mesmo resumo do backup |
| `cancel` | | nada; larga o que chegou |
| `last` | o usuário da conta | quando entrou algo dela pela última vez, se entrou |

- **`read` antes de gravar**, como no backup: na primeira vez, com o banco vazio, `finish` grava direto. Conta tudo o que a conta trouxe e serve, inclusive o que já tinha vindo antes; o que entra de novo é o `new` da pergunta. `None` é a tabela que não trouxe linha nenhuma, e pode ser acesso negado: a tela diz que a conta não a mostrou, e nunca zero. Sem os decks, ou se nenhuma carta que veio é deles, as cópias neles também são `None`. Uma conta sem linha nenhuma volta toda em `None`, e o `finish` seguinte responde `Empty`. Antes de chegarem todas as linhas, `Invalid`, e é preciso começar de novo. Sem `begin`, depois do `cancel`, depois de `Done` ou de `Empty`, `Invalid`. Duas vezes, ou depois da pergunta, devolve o mesmo.
- **Decks e coleção têm cada um a sua primeira vez**, por conta. Nela, a parte entra inteira: direto, se o banco não tem nada dela, ou com a mesma trava do backup. Depois, só entram os decks que nunca vieram, e sempre com pergunta. A coleção não entra duas vezes da mesma conta.
- **Tabela vazia pode ser acesso negado, e não fecha a porta.** A coleção só conta como vinda quando veio alguma linha dela: os locais sozinhos não bastam. Se eles vieram antes, a coleção sempre pergunta ao chegar, com `Ask`, mesmo com o aparelho sem mais nada. Se entram decks e a conta não mostrou carta de deck nenhuma, há sempre pergunta, com `is_without_cards`, e a tela avisa que eles entram vazios. Com o sim, os que continuarem vazios aqui recebem as cartas na próxima vez em que elas vierem: estão em `filled_decks`, e não em `new_decks`.
- **Local da conta que já veio** continua sendo o mesmo daqui, pelo id e não pelo nome: as cartas dele entram nele, com o nome que tem agora aqui, mude o nome aqui, na conta ou nos dois. O apagado aqui volta, com o nome que tem na conta. Se esse nome já é, aqui, de outro local da conta, ele entra como "Nome (2)". Se dois locais eram um só aqui e um mudou de nome na conta, ele vira um local à parte. Se os dois mudaram, fica com o daqui o de id menor. Dois locais da conta só ficam juntos se têm o mesmo nome nela, venham juntos ou um depois do outro, e `joined_places` conta. O local que o usuário criou aqui com o mesmo nome recebe as cartas, como no backup.
- **A pergunta** traz numa resposta só o que entra e o que mudou. `first` é a parte que nunca veio; `new` e `new_decks`, o que entra com o sim; `is_here`, quanto disso já está no banco, pela mesma conta do backup. Com `confirmation` em `None` não há o que entrar: a tela mostra `changes` e não oferece o sim.
- **A confirmação** vale para o que a pergunta mostrou. Mudar a escolha na hora do sim traz outra pergunta. Deck que apareceu na conta depois traz outra pergunta, e o que muda aqui também, como no backup.
- **`changes` diz o que mudou na conta desde que veio**, e a tela usa essas palavras: a comparação é com a linha como entrou, e não com a última leitura, então a mesma mudança aparece de novo na vez seguinte. Nada disso entra. `cards` só conta os decks que estão nos dois lados. O que o site antigo completa sozinho e a ordem da tela não contam como mudança.
- **`unknown_notes`** são os decks em que as anotações não couberam, agora ou quando vieram. Não dá para saber se elas mudaram, e a tela diz isso: "Não dá para saber se as anotações de X mudaram." Só por elas o deck não entra em `changed_decks`; o resto dele se compara como sempre. A mesma conta, lida de novo, dá a mesma resposta. No resumo, ele conta como deck que tinha anotações.
- **`deleted_here`** são os decks que vieram, foram apagados aqui e continuam na conta. Não voltam, e ainda não há chamada para trazê-los de novo: a tela não oferece isso.
- **`emptied`** são tabelas que tinham linhas e vieram vazias. A tela diz que a conta não as mostrou, e não que foram apagadas: o acesso negado se parece com isso. Pelo mesmo motivo, `Empty` não prova uma conta vazia.
- Deck de nome igual ao de um daqui entra como "Nome (2)", e `renamed_from` diz. Depois da primeira vez, vêm só as etiquetas que os decks novos usam. A etiqueta da conta se acha nesta ordem: pelo id dela na conta, se já veio e continua aqui, ainda que tenha mudado de nome; depois pelo nome, como no backup; sem nenhum dos dois, entra, com chave nova se a dela aqui é de outro nome. Na que já existe ficam o nome e a cor daqui.
- **O aparelho guarda uma cópia de cada linha que veio** na tabela `account_rows`, com os nomes das colunas da conta. Das anotações dos decks fica só a soma, e não o texto. Das que não couberam, fica a marca de que não se sabe. É ela que diz o que já veio. Fica só neste aparelho, e sair da conta ou trocar de conta não a apaga.
- Os limites são os do backup: 500 mil linhas, 5 mil decks, 5 mil locais, 5 mil etiquetas, textos de 10 mil letras e anotações de 1 MB. Um erro obriga a começar de novo, menos a escolha que a conta não tem: as linhas continuam à espera.

### `CardSearch`

Busca no Scryfall, com o que o aparelho já viu. Quem implementa é o `grimorio-scryfall`, igual no site e no aplicativo: roda na página, com o `fetch` do navegador ou do WebView.

| Chamada | Entra | Volta |
|---|---|---|
| `search` | o texto digitado | `FoundCards`: as cartas, de onde vieram, se há mais e o erro da rede |
| `search_web` | o mesmo texto, quando o usuário pede para procurar também na internet | `FoundCards` |
| `resolve_list` | as `entries` do `parse_deck_list` e quem recebe o andamento | `ResolvedEntry` por linha, na mesma ordem |
| `editions` | `oracle_id` | `Editions`, da mais nova para a mais antiga |
| `fetch_missing` | quem recebe o andamento | `MissingCards`: quantas continuam sem ficha e por que parou |

- **Cancelar** é largar a resposta. Não sai pedido novo, e nada do que ela traria chega à tela.
- **Nome:** só vale a carta cujo nome bate com o pedido, sem contar acento, caixa nem sinais: o inteiro em inglês, o impresso, o de sabor ou uma das faces. A de nome igual com os sinais vence a que só bate sem eles: "Waste Land" não é "Wasteland". Diferença conhecida: sem índice, "Waste Land" dá Wasteland, porque o Scryfall também ignora os sinais. A resposta certa é a do índice. Nunca o resultado mais parecido. O inglês vale primeiro, depois o português, depois os outros idiomas: "Relâmpago" é a Thunderbolt em português, e não a Lightning Bolt em espanhol. Entre cartas de mesmo nome, a de teste de jogo (*playtest*) perde para a comum, no índice e na resposta do Scryfall. Ela ainda vale para a linha que pede a edição dela. Nome que serve a duas cartas comuns é `Ambiguous`. Ficha, emblema, carta de arte (`art_series`), cartão de tema (`front_card`) e o que tem o tipo "Card", como marcador, não são resposta e não entram no índice.
- **Cada linha da lista** volta com a entrada original e uma `Resolution`:

| `Resolution` | Quer dizer | A tela |
|---|---|---|
| `Found` | achada, com uma `NewDeckCard` pronta. Sem edição (`printing` é `None`) se a carta só existe nos jogos digitais | mostra; sem edição, como pendente de edição |
| `OtherEdition` | achada, mas a edição que a lista pede não existe em papel ou é de outra carta: vai uma sugerida, sempre de papel. Sem edição se a carta só existe nos jogos digitais | mostra com um aviso de que a edição mudou; sem edição, como pendente de edição, nunca "outra edição" sem dizer qual |
| `Ambiguous` | o nome é de mais de uma carta, também dentro da coleção que a linha pede sem número, como "Sly Spy (UST)": aí as opções vêm nessa edição | deixa escolher |
| `NotFound` | o Scryfall disse que não existe | mostra a linha para corrigir |
| `Unreached` com `Offline` ou `Busy` | sem rede, ou o Scryfall pediu para esperar | oferece tentar de novo só essas linhas, com `resolve_list` |
| `Unreached` com `Failed` | pedido recusado, ou nome com cartas demais: tentar de novo dá o mesmo | não oferece nova tentativa; mostra a linha para corrigir |

- **Onde a lista procura:** primeiro nas cartas que o aparelho já viu, depois no índice de nomes, de qualquer idade, e só então no Scryfall. Com o índice, vão à rede o nome que ele não tem (carta nova, de outro idioma ou só digital) e a edição pedida que não é a dele. Sem índice, vai tudo o que o aparelho não viu.
- **Carta de teste de jogo já vista:** o banco não guarda que ela é de teste, só o índice sabe. Por isso a lista pergunta ao índice também pelos nomes já vistos, numa leitura só e sem rede, e a comum ganha. Vale também para quem pôs a de teste num deck de propósito: reimportar "1 Red Herring" sem edição traz a comum, que entra ao lado dela. A tela de conferência mostra a edição de cada linha antes de gravar. A lista não guarda a de teste que perdeu, a não ser que uma linha tenha pedido a edição dela. Exceção: sem índice, se o aparelho já viu a de teste por outro caminho, ela é a resposta quando é a única vista, e o usuário escolhe quando viu as duas.
- **Sem internet:** nome já visto ou que está no índice resolve. Linha que pede uma edição que nenhum dos dois mostra é `Unreached`, para a edição não se perder calada. O resto também é `Unreached`: a linha nunca some nem vira `NotFound`. `search` devolve o que o aparelho viu, com o erro em `error`; `editions`, só as edições vistas.
- Falha ao ler o que está guardado no aparelho não é erro para a tela: a busca vai à rede.
- As cartas que a busca encontra ficam guardadas no aparelho. `KnownCards` é essa parte do banco: passa pelo `grimorio-calls`, como as outras interfaces, e a tela não a usa.
- Quem monta a busca é o `web` e o `app`: `Scryfall::new(Rc::new(Fetch), ligação, ligação)`, com a mesma ligação dos decks nos dois, como banco e como índice. Uma só por página: é ela que conta os pedidos. Junto, `keep_index_fresh` mantém o índice de nomes em dia. No site, `page::start_search` faz as duas coisas, com contador próprio. Quem a chama é o `grimorio-ui`, por `Stores::cards`, uma vez por página e só depois de o pedaço do deck chegar (ADR 0010). No aplicativo, a política de segurança do `tauri.conf.json` libera `https://api.scryfall.com`. O endereço do site, de onde vem o índice, ainda não existe. Quando existir, entra em dois lugares: no `connect-src` da política e no `FetchIndex` do aplicativo, com a barra no fim. O site libera a origem do aplicativo (CORS).
- A busca lê primeiro o que está guardado, então espera o banco abrir. Enquanto ele abre, a tela mostra espera, e não lista vazia.
- O navegador não deixa a página ler o `Retry-After`, porque o Scryfall não o libera. Sem ele, a espera depois de um 429 é de 2 s e depois 4 s.
- **As fichas que faltam:** as cartas do backup e da conta trazem a impressão, sem tipo, custo, cores nem de que carta são. `fetch_missing` pede as dos decks e da coleção, 75 por vez, e grava cada lote ao chegar. A página pergunta `DeckStore::lacks_card_data`, que só lê o aparelho, depois de importar e ao abrir com rede. Só com `true` ela traz a busca, que está no pedaço do deck, e chama `fetch_missing`. Não é preciso guardar quando foi a última vez.
  - Fica atrás de tudo: nenhum lote sai enquanto houver busca, lista ou edições em curso, e a busca que começa logo depois de um lote não espera por ele. O segundo pedido dela pode esperar até meio segundo a mais, e um 429 num lote faz todos esperarem, porque o Scryfall conta os pedidos juntos.
  - Largar a resposta para no lote em curso, sem perder os anteriores. Uma chamada nova encerra a outra, que volta com o que faltava. Sem rede, ou com 429 repetido, `error` diz o motivo, e a chamada seguinte continua dali.
  - `Progress` conta impressões. Depois de cada lote a tela pode reler o deck aberto: as linhas ganham a ficha, e nenhuma se junta nem muda de quantidade. A carta sem edição continua à parte, e passa a contar como a mesma no uso e no limite de cópias.
  - O id que fica sem ficha é anotado neste aparelho, em `unknown_printings`, com o motivo, e só é pedido de novo depois de 30 dias: o Scryfall não o conhece (também quando a impressão mudou de id lá), recusa o pedido só com ele, manda uma carta que não se lê ou sem `oracle_id`, ou não o põe na resposta. O recusado e o que não se lê são isolados dividindo o lote, e as outras cartas ganham a ficha na mesma vez. O id que não é UUID da versão 4, que o Scryfall recusa, é anotado sem ser pedido. Rede, 429, 5xx, bloqueio e resposta cortada não anotam nada. A cada dez recusas seguidas, um pedido com até três cartas que o aparelho já tem com ficha (`KnownCards::with_data`) diz de quem é a culpa: se uma delas vem, os dez são ruins, são anotados e a lista segue; se não, para com erro e não anota nenhum. No aparelho sem ficha nenhuma, a pergunta segue pelo outro lado da lista, e para depois de outras dez recusas. A carta continua no deck, com nome e quantidade, sem ficha: a tela a põe no grupo das sem tipo.
  - A ficha de outra carta com o id pedido também não é guardada. O nome da linha tem de estar na ficha, em inglês ou impresso. Se não está, a ficha só é recusada quando o índice de nomes diz que o nome é de outra carta: o aplicativo antigo trocava a edição sem trocar o nome, e "Raio" pode estar numa impressão em inglês. Sem índice, ou com um nome que ele não tem, a ficha entra. O limite: o índice só conhece nomes em inglês e em português, sem acento. "Relámpago", de uma Lightning Bolt em espanhol cuja edição foi trocada, lê-se como o "Relâmpago" de outra carta, e a ficha é recusada.
  - A impressão só digital (`printings.is_digital`) mostra a ficha a quem a tem, e nunca é resposta de busca, sugestão da lista nem edição a escolher.
  - A ficha de criatura que o usuário tem também ganha os dados. Se uma carta tem o mesmo nome dela, a linha só com o nome serve às duas e fica à parte, como em todo nome de duas cartas.
  - Gasta uns 520 bytes por carta, comprimidos: mil cartas são 14 pedidos, meio megabyte e uns 14 segundos.
- **Quanto demora:** o Scryfall aceita 2 pedidos por segundo nas buscas e nas listas. Cada pedido de lista leva até 75 nomes em inglês.
- Quem grava no deck é a tela, com `replace_cards`, ou com `add_cards` para somar. A edição da `NewDeckCard` diz quem a escolheu: `NewPrinting::Asked` é a que a lista pede ou o usuário escolheu, e troca a do deck; `NewPrinting::Suggested` foi achada para uma linha sem edição, e só vale para as cópias que faltarem. Em `add_card` e `add_cards`, a sugerida só vira linha nova se o deck não tem linha que a receba.

### Leitura pela câmera

Módulo `scan`: que carta a câmera está vendo, pelo texto lido. Não recebe imagem, não consulta relógio nem rede. Roda no lado nativo do aplicativo; a página recebe só a `Decision`.

- `CardReading::push(quadro, índice)` junta um `FrameText` (texto cru e posição das linhas da faixa do nome e de cada recorte do rodapé). Uma `CardReading` por carta: carta nova, leitura nova.
- `CardReading::decide(agora, índice, limites, arte)` responde pelo que já se leu. `is_final` falso quer dizer que outro quadro ainda pode melhorar a resposta: a tela não pergunta ainda. `FrameText::at_ms` só cresce. A espera começa no primeiro quadro em que se leu algum texto; o quadro vazio não a inicia. Passado `Limits::patience_ms` dali, toda resposta é final, e por isso quem chama repete a chamada quando o prazo passa, mesmo sem quadro novo. Sem nada lido não há prazo.
- Só entra sem perguntar (`Outcome::Enter`) a impressão cujo código e número foram lidos sem trocar sinal, existem no índice, são da carta do nome (ou da arte) e não têm outra possível, contadas as promos e a The List em qualquer idioma. O que se lê com O por 0, I por 1 e parecidos, ou colado, só ordena a lista. Repetir a leitura não prova nada.
- A arte diz que carta é, e nunca a edição. Nome exato de outra carta faz perguntar, digam o rodapé e a arte o que disserem.
- Se um sinal trocado ou perdido levaria a outra impressão da mesma carta, pergunta sempre (`NearPrinting`), quantos quadros houver: o erro do leitor se repete de um quadro para o outro. Pela contagem de 24/12/2026, são 4.827 das 74.964 impressões de papel desde julho de 2014 (6,4%), de 1.226 cartas. A regra pode afrouxar com os erros medidos em fotos de verdade.
- São precisos dois quadros iguais (`NeedsAnotherFrame`) se algum recorte leu outro código ou outro número, exista ele ou não. O quadro que leu os dois não vale por nenhum, e conta contra. Dois rodapés da mesma carta sempre perguntam: `FramesDisagree`, ou `FootersDisagree` se vieram de um quadro só. A lista mostra os dois, mesmo com a edição travada.
- Nome e rodapé têm de vir juntos em pelo menos um quadro, ou a resposta é `NeedsAnotherFrame`. O nome que só algumas impressões trazem (`Print::titles`) não serve às outras da carta, nem o nome em português à impressão que não saiu em português.
- De cada recorte valem todos os rodapés, e não só o primeiro, também numa linha só. O que vem depois da barra é o total e nunca o número; linha com barra que não se entende, ou que começa por ela, não dá número. O ano na linha não conta. Quando o nome é de outra carta, a impressão do rodapé lido fica entre as três primeiras da lista.
- Entra a leitura que mais quadros deram: se outros tantos leram outro código ou outro número, a resposta é `NeedsAnotherFrame`.
- **Ficha** pode ter nome, código e número de carta. A impressão que tem uma assim (`Print::has_token`) sempre pergunta, na hora, haja T no rodapé ou não. Nas outras, o rodapé com T é leitura ruim daquele quadro: se só ele se leu, ou se o bom veio do mesmo quadro, a resposta é `TokenFooter`, e um rodapé bom em outro quadro a desfaz. O total diferente do da edição faz perguntar (`TotalDiffers`) até que dois quadros leiam o certo. Vale nos dois modos. `maybe_token` pede à tela a resposta "é uma ficha": o índice só tem cartas.
- `Limits` não tem valor padrão. `no_promos` é a palavra da pessoa de que na pilha não há promo nem The List; a carta que só entrou por isso vem com `by_choice`.
- No modo `Name` a carta entra sem edição, e um nome a uma letra de outro pergunta, mesmo exato. O nome lido com erro também pergunta se a carta que ele parece ser tem vizinha a uma letra. O rodapé lido de outra carta pergunta (`FooterOfAnotherCard`) até que mais quadros leiam o dela. Carta com ficha de mesmo nome (84 em 24/12/2026) só entra com um rodapé de carta lido. Nome de até quatro letras só vale exato; no modo da impressão, o rodapé lido por inteiro confirma o que está a uma letra.
- `Why` é para o registro e para a tela escolher a frase. `maybe_foil` e o idioma são sugestões.
- `ScanIndex` é o índice de impressões no aparelho; `CardNo` só vale para o arquivo aberto.

### Índice de nomes

Todas as cartas de papel, com o nome em inglês e em português, para achar sem rede. É um arquivo SQLite pronto, separado do `grimorio.db`, só de leitura. Quem o monta é o `grimorio-index`, no CI, a partir do `all_cards` do Scryfall (`tools/ci/card-index.sh`).

**O que é publicado**, junto do site:

- `cartas-<16 letras do sha256>.db.gz`: o arquivo. O nome muda com o conteúdo, então pode ficar em cache para sempre.
- `cartas-1.json`: o manifesto, com `Cache-Control: no-cache`. O número é o do formato: programa e arquivo de formatos diferentes não se encontram.

| Campo | O que é |
|---|---|
| `format` | o formato, igual ao `user_version` do arquivo |
| `updated_at` | quando o Scryfall gerou os dados |
| `file` | o nome do arquivo, na mesma pasta |
| `bytes`, `opened_bytes` | tamanho para baixar e no aparelho |
| `sha256` | do arquivo já aberto, sem o gzip |

Em 23/12/2026, com os dados completos: 34.709 cartas, 6,9 MB para baixar e 15,6 MB no aparelho.

**No aparelho:**

- Baixa na primeira abertura e, depois, inteiro quando o que tem passa de 30 dias (`updated_at`). Sem rede, fica com o que tem.
- `Printing::colors` é a cor da carta fora do campo: na de duas faces, a da frente. O índice gerado antes da migração 0006 do banco traz a soma das duas: no de antes de 2027, quem o lê tira as que não estão no custo da frente, como ela.
- A página baixa e entrega os bytes ao banco em pedaços, pelas chamadas de `CardIndex` (`begin`, `append`, `finish`), as mesmas no site e no aplicativo. Entre um pedaço e outro o banco atende a tela. O banco descomprime, confere o `sha256`, grava com o nome novo, abre, confere o `user_version`, passa a usá-lo e apaga o velho. Queda no meio deixa o velho valendo; arquivo pela metade nunca é usado.
- Fica numa pasta própria: `grimorio-cartas` em OPFS e, no aplicativo, `cartas` ao lado do banco. Quem abre o banco diz onde, com `Store::with_cards(CardFolder)`. No site, a aba tem todas as pastas ou nenhuma, sob a mesma trava `grimorio`. Se a do índice não abrir em 3 s (prazo dela e da do backup, juntas), o banco abre do mesmo jeito, com `Store::without_cards`: a busca usa a rede ou o que o aparelho já viu, `CardIndex::state` devolve o motivo, que vai uma vez para o console, e a próxima abertura tenta de novo. Pasta do índice com um começo de arquivo que não se entende, como depois de uma queda de energia, é esvaziada quando a página abre, e ele se baixa de novo. Na pasta do banco nada escreve além do banco.
- `search` procura primeiro no índice e, se ele achar alguma carta, não vai à rede. Só vai quando ele não acha nada, como com carta que saiu depois dele.
- `CardIndex::by_names` dá, para cada nome, as impressões que o têm, inteiro ou numa face, sem contar acento, caixa nem sinais: "Non-Human" acha o nome gravado com outro hífen. Diz também quais são de teste de jogo, que o arquivo marca na tabela `playtest`: vale a etiqueta do Scryfall (`promo_types`), e só para a carta sem nenhuma outra impressão. O arquivo gerado antes dela continua servindo, sem a marca. Serve só à lista, porque lê todos os nomes. A busca usa `CardIndex::named` quando há mais cartas do que cabem na resposta (200): traz a de nome ou face igual ao digitado, contando os sinais. Fica de fora só o nome ou a face que tem outros sinais, e só nesse caso: "camp" enche a resposta e não traz "C.A.M.P.".
- `FoundCards::source` diz de onde veio a resposta: `Index`, com a data dos dados e se já estão velhos; `Web`; ou `Device`, só o que o aparelho já viu. Com `Index`, a tela oferece "procurar também na internet", que chama `search_web`: junta as cartas da rede às do aparelho. É o caminho da carta nova cujo nome está dentro do nome de uma antiga. Sem rede, `search_web` devolve o que há no aparelho, com o erro.
- O download não tem prazo total, só por inatividade: 30 s sem chegar nada o encerram, e a próxima abertura do banco tenta de novo, do começo. Rede lenta que não para chega ao fim.
- O servidor pode mandar o arquivo com `Content-Encoding: gzip`: o banco aceita os bytes já descomprimidos.
- Arquivo que não abre, ou que se estraga depois, é apagado e baixado de novo. Pergunta que falha por outro motivo não o apaga. Texto com mais de 300 letras não acha nada e não vai à rede.
- O `grimorio.db` não participa de nada disso. Se a gravação do índice falhar no site, o banco continua gravando. A pasta do índice pode ficar fechada até a próxima abertura do banco: até lá, a busca segue sem ele, e o velho não se perde.
- O gerador grava cada nome como a busca o procura: `search_name`, em minúsculas, sem acento e com "ae" no lugar de "æ". Nome fora dessa forma derruba o job, e no fim ele procura no arquivo pronto três nomes com acento.
- **O índice serve à busca e à lista importada.** Estar nele não conta como carta que o aparelho conhece, nem na importação nem na coleção (ADR 0007). A carta escolhida entra no `grimorio.db` com a gravação dela, como hoje.
- De cada nome vem a impressão que o mostra: a portuguesa para o nome em português. É só uma sugestão (`NewPrinting::Suggested`): quem tem outra edição troca na tela.
- **A edição sugerida é a comum mais nova.** Só conta edição já lançada e com imagem, nesta ordem: (1) moldura normal, de coleção regular; (2) moldura especial, de coleção regular; (3) o resto. Em cada grupo, a mais nova. Uma normal mais velha vence uma especial mais nova. Coleção regular é expansão, básica, masters, commander, deck pronto e parecidas, sem as cartas promocionais. Secret Lair, The List, edições de luxo e brindes caem no resto. Moldura antiga em coleção nova conta como especial. Carta sem edição assim fica com a que houver. A regra vale para cada nome, então o nome em português segue as edições em português.

| Carta | Sugerida | Preteridas |
|---|---|---|
| Opt | `tdc 158`, commander | `sld 2068`, Secret Lair, mais nova |
| Delver of Secrets | `inr 60`, masters | `sld 2367`, Secret Lair, mais nova; `inr 457`, da mesma coleção com a moldura antiga |
| Loxodon Warhammer | `onc 135`, commander | `sld 919`, promocional e ainda não lançada. Continua sendo a do nome de sabor "The Recycler", que só ela mostra |

### Índice de impressões

Para a câmera: todas as impressões de papel, com o que cada uma traz no rodapé. É outro arquivo SQLite, só de leitura e só no aplicativo. O `grimorio-index` o grava na mesma passada do índice de nomes, quando recebe o terceiro argumento. O total impresso vem de uma lista escrita à mão, das imagens (`totals.rs`): edição que não está nela fica sem total. `has_token` marca a impressão que tem ficha com o mesmo nome, código e número; `has_named_token`, a carta que tem ficha com o nome dela, de qualquer edição. Idioma que não está em `scan::LANGS` é erro na montagem. A entrada que abre com `[` e não fecha também, e há um mínimo de impressões, de promos e de fichas. A publicação e o download ainda não existem.

- `grimorio_store::PrintFile::open(arquivo, pasta do índice de nomes)` abre os dois e atende `ScanIndex`. Os nomes vêm do índice de nomes, pelo `oracle_id`, e ficam na memória. Sem índice de nomes, `NotFound`; se os dois não são dos mesmos dados (`updated_at`), ou um deles é de outro formato, `Failed`.
- A promo de coleção (`pneo 10p`) mostra o rodapé da comum, e a The List (`plst NEO-10`), o da original: `at("neo", "10")` traz as três. A regra sai do código e do número do Scryfall, e não da carta na mão.
- Só o inglês e o português têm o id do Scryfall. Dos outros idiomas, o arquivo diz apenas que existem.
- Reimpressão que traz o rodapé de outra, sem que o Scryfall diga qual (`ulst`, `pmei`, `purl`), conta como possível em todo rodapé da carta, e a câmera pergunta. Dez coleções de promos, como `ps14` e `ugin`, trazem o código e o número de outra edição: ela é achada pela carta e pelo número. As duas listas são escritas à mão, das imagens, em `grimorio-index/src/prints.rs`.

### Estado do banco

A tela recebe dois objetos da mesma ligação e a forma de trazer a busca, juntos em `Stores { decks: Rc<dyn DeckStore>, access: Rc<dyn StoreAccess>, cards: LoadCards, advice: Advice }`, que é do `grimorio-ui`. `LoadCards` devolve a busca de cartas, ou `None` se o código dela não chegou, e aí não pode ter começado nada: a tela pede de novo. `Advice` traz as frases que mudam entre o site e o aplicativo: `update`, como chegar à versão nova (`NewerSchema` e `OutdatedPage`), `restart`, o que fazer se o banco continuar falhando, e `unreached`, o que fazer se uma parte do programa não chegar. São frases inteiras, com ponto. `StoreError` e `StoreStatus` são `Clone + PartialEq + Send + Sync`.

| `StoreStatus` | As chamadas | A tela |
|---|---|---|
| `Opening` | esperam, na ordem | mostra carregando |
| `Ready` | são atendidas | relê a cada vez que chega aqui: outra aba pode ter gravado |
| `InOtherTab(TakeOver)` | voltam `InUse` | mostra aviso, nunca lista vazia. O banco abre sozinho quando a outra aba o solta |
| `Failed(erro)` | voltam o erro | mostra o erro. `Unsupported`, `NewerSchema` e `OutdatedPage` não se resolvem tentando de novo. Com `OutdatedPage`, a tela manda recarregar a página: acontece a cada publicação, na aba que ficou aberta. No aplicativo não existe |

- As chamadas são atendidas na ordem em que foram feitas, e toda `Reply` termina. Se o banco passa para outra aba, a que já tinha entrado volta com a resposta dela, e a que não foi gravada volta `InUse`. Se o banco cai, a que estava com ele volta `Interrupted`: pode ter entrado ou não, então a tela relê antes de repetir. A gravação nunca fica pela metade.
- `watch` é chamado uma vez pela `App` e vale até a página fechar. Só avisa mudança, e nunca de dentro da própria chamada `watch`: o estado inicial se lê com `status()`.
- `take_over()` pede o banco à outra aba, que termina a gravação em curso, fecha o banco e passa a mostrar o aviso. O estado vai a `Asked` e, sem resposta em 5 s (aba congelada no celular), a `NoAnswer`: a tela pede para fechar a outra aba. Enquanto a outra ainda grava, a página dela responde isso, e o estado fica em `Asked`: a tela não manda fechar. Pode ser chamado de novo em `NoAnswer`. Fora de `InOtherTab`, e em `Asked`, não faz nada.
- **Ao sair da página** (`pagehide`), ela encerra o worker do banco, em vez de deixar isso ao navegador: sem isso, o Chrome 159 derruba a aba na primeira recarregada depois de importar um backup. A gravação em curso volta atrás ou entra inteira, como em qualquer queda, e a próxima página abre o banco. Até ela sumir, os pedidos novos esperam e não saem. Se o navegador a devolve da memória (`pageshow` com `persisted`), ela recarrega: a tela seria de antes do que outra aba gravou. O que não estava salvo se perde, como em qualquer saída.
- `retry()` abre outro worker, passando por `Opening`. Vale em `Failed` e em `Opening`: a tela pode oferecê-lo se a abertura demorar mais que uns 10 s. As chamadas que esperavam continuam esperando.
- A abertura que passa 120 s sem dar notícia vai a `Failed`. Enquanto o SQLite lê ou grava, o worker dá notícia a cada 10 s: desfazer uma gravação grande pode passar dos 120 s. Uma só leitura ou gravação que demore mais que isso conta como parada.
- O aviso de outra aba aparece 3 s depois de abrir. Antes disso a demora pode ser da página anterior, que o navegador ainda encerra.
- O aviso pode ser passageiro e não haver outra aba: quando uma aba cai, o Chrome no Linux segura o banco por cerca de 3 s, e já se viram 6,7 s. O estado vai sozinho a `Opening` e `Ready` quando o banco é solto, também depois de `NoAnswer`. A tela não chama `retry()` por isso, e relê ao chegar em `Ready`.
- `is_persistent()` diz se o navegador prometeu não apagar o banco por falta de espaço. O pedido vai na primeira vez que o banco abre. `Some(false)` é a resposta comum em site pouco usado: a tela de configurações pode contar isso ao usuário. No aplicativo é sempre `None`.
- O worker que cai é trocado por outro, até três vezes em um minuto. Na quarta, o estado vai a `Failed`.

## `grimorio-store`

`Store::new` recebe a conexão já aberta, liga as chaves estrangeiras e aplica as migrações. Os métodos são os das interfaces do `core`, síncronos, com o nome dizendo a área (`list_decks`, `set_card_quantity`, `set_collection_quantity`). `Store::into_connection` devolve a conexão, para fechar ou copiar o arquivo.

O esquema está em `crates/grimorio-store/src/migrations/`, um arquivo por versão. As chaves estrangeiras ficam desligadas durante cada migração, e são conferidas antes de ela valer.

Linha que se juntou a outra, também a que sai porque a lista trocou a edição da carta, sai com `merged_into` apontando para a que ficou, e com a quantidade que tinha. O apontamento só se apaga quando a gravação é desfeita, e a linha volta. Fora isso não muda: se a que ficou também se juntar a uma terceira, segue-se o caminho. A que o usuário apagou, ou que a lista só reduziu a zero, não aponta para ninguém.

Bateria nos dois lados: `cargo test -p grimorio-store`, e o mesmo com `--target wasm32-unknown-unknown`, que abre o Chrome sem janela e grava em OPFS. O segundo precisa do `wasm-bindgen-test-runner` 0.2.130 no `PATH`, do `chromedriver` da versão do Chrome em `CHROMEDRIVER` e de um `clang` com alvo WebAssembly. O teste `timings` só mede e fica de fora: roda com `-- --include-ignored timings`.

## `grimorio-supabase`

Cliente do Supabase: entra na conta, mantém a sessão e lê tabelas. Não grava em tabela nenhuma, não conhece o Grimório e não depende de outro crate daqui.

| Item | O que é |
|---|---|
| `Config::new` | endereço e chave pública do projeto, vindos da montagem. `None` se falta um deles, se o endereço não é `https` (ou `http` no próprio computador), ou se a chave não é a pública: `sb_publishable_`, ou JWT com o papel `anon` |
| `Supabase::sign_in` | e-mail e senha; devolve o `User`. A senha não é guardada. Com uma sessão guardada, `AlreadySignedIn`: a tela sai antes |
| `Supabase::sign_out` | sai só deste aparelho. A sessão some daqui mesmo com erro, que diz que o servidor não confirmou: lá ela pode continuar aberta, e a tela avisa |
| `Supabase::user` | de quem é a sessão guardada, sem perguntar ao servidor |
| `Config::built_in` | a conta com que o programa foi montado, ou `None` se foi sem ela: a tela da conta não aparece |
| `Supabase::read` | uma página de um `Select`, com a contagem exata. Pede o usuário: se a sessão agora é de outro, recusa |
| `Transport`, `SessionStorage` | a rede com o relógio, e o lugar da sessão. No WebAssembly são `Fetch` e `LocalStorage` |

- Senha, chave, sessão, e-mail, corpo de resposta e valor de consulta não aparecem em `Debug` nem em mensagem de erro. Do servidor, só passa o código do erro, e só se tiver forma de código.
- A sessão é renovada 90 segundos antes de vencer, contando o tempo desde que chegou, pelo relógio do aparelho: hora errada não atrapalha. Se o servidor disser antes que venceu, renova uma vez e pede de novo.
- A sessão guardada diz de que projeto é. Se o programa passa a ser montado com outro endereço, ela não vale: não há ninguém dentro, e nada dela vai ao servidor novo.
- Se o usuário sai, ou outro entra, enquanto a resposta de uma leitura vinha, ela é largada: `SignedOut` ou `OtherUser`.
- A sessão guardada só é apagada ao sair ou quando o servidor diz que ela acabou. Sem rede, ou com outra resposta no caminho, fica.
- Duas abas: se a sessão guardada mudou durante a renovação, vale a guardada.
- Uma leitura sem resposta ou com erro 5xx é pedida até três vezes. Entrar e renovar, uma só.
- Resposta de mais de 16 MB é largada (`TooBig`), e a que passa 20 segundos parada, também (`Offline`).

## `grimorio-sync`

A conta do site antigo (ADR 0009). Dela, só lê.

`hand_over` manda a `Account` ao `AccountStore`, em partes de até mil linhas. Depois, a tela chama `finish`.

`download` devolve a `Account` inteira ou um erro, nunca uma parte: decks, cartas, coleção, locais, etiquetas e cartas usadas em vários decks, cada linha com o `id` que tem na conta e na forma `Raw...` que `grimorio-core::import` confere.

- Só pede as colunas usadas, em páginas pela chave. Linha de outro usuário, `NotYours`. Se a contagem não fecha, ou se uma página diz que há menos linhas do que faltava na anterior, lê tudo mais uma vez; na segunda, `Incomplete`. Uma tabela lida pela metade nunca passa por inteira.
- A página que não cabe numa resposta (`TooBig`) é pedida em pedaços de dez linhas, e depois de uma.
- **Anotações que não cabem:** o deck que não cabe sozinho, ou que tem mais de 1 MB de anotações, vem sem elas e com o resto, cartas inclusive. O nome dele vai em `Account::cut_notes`, e a tela diz: "As anotações de X são grandes demais e não foram lidas. O deck entra sem elas." Se ele muda entre os pedidos, a leitura recomeça. A mudança só nas anotações, nesse intervalo, não se percebe.
- Outra linha que não cabe é `RowTooBig`, com a tabela e a chave, e nada entra. A chave não sai no texto do erro nem no `Debug`: em `multi_deck` ela é o nome da carta.
- Os limites são os do backup: 500 mil linhas ao todo, e 5 mil decks, 5 mil locais e 5 mil etiquetas. Acima disso, `TooMany`, sem ler o resto.
- As tabelas não são lidas no mesmo instante. Carta sem o deck dela, ou coleção sem o local, faz ler tudo mais uma vez. Se continuar assim na segunda leitura, a linha vai como está, e não é erro: quem grava conta essas linhas e avisa.
- Lista vazia não prova conta vazia: a tabela que nega o acesso também volta sem linhas. A tela não pode dizer que a conta está vazia sem essa ressalva.
- A sessão fica em `SESSION_KEY`, que não é a chave do site antigo. Entrar aqui não tira ninguém do site antigo, a não ser que o projeto esteja com "Single session per user" ligada no painel do Supabase. A tela diz: "Se a sua conta só aceita uma sessão por vez, entrar aqui encerra a do site atual."

## `grimorio-ui`

Telas e componentes em Leptos, comuns ao site e ao aplicativo.

| Item | O que oferece |
|---|---|
| `App` | o aplicativo inteiro: roteador, casca, tema e telas. Recebe o banco em `stores`; com `None`, a tela Decks diz que está em construção. Com outra aba usando o banco, um aviso cobre a tela, que continua montada por baixo. As gravações de uma mesma tela vão uma por vez, em fila: a tela já mostra o valor pedido, e uma falha desfaz só aquela mudança. A fila não desiste nem repete sozinha: depois de 10 s sem resposta, um aviso em qualquer tela diz que as mudanças ainda não foram gravadas. Se o banco demora mais que isso para abrir, o aviso oferece tentar de novo. Depois de um `Interrupted`, a tela relê e só avisa se a mudança não está lá. Aviso que ninguém pediu espera a janela aberta fechar, e enquanto isso aparece dentro dela, sem tomar o foco. Com o banco em outra aba, o aviso de falha não oferece repetir, só trazer o banco para esta. As mudanças da coleção têm uma fila da página, que segue depois que a tela sai: o número pedido aparece na hora, e a lista muda com a resposta, sem outra leitura. Só quantidade vai atrás de quantidade: mover, remover e desfazer esperam a fila esvaziar, com os botões parados, e enquanto um deles está sem resposta nada mais se pede. Criar, renomear, ordenar e excluir um local vão pela mesma fila, também sozinhos. Antes de cada um, a tela lê os locais do banco: se o nome já é de outro, ou se eles já não são os que a pessoa viu, nada se grava, e ela mostra os de agora e espera outro toque. Quando o banco sai e volta, as janelas de mover, de editar, do menu do local, de ordenar e de excluir fecham, e a página diz. A de escrever um nome fica. Sem resposta que valha, a tela lê a coleção para saber se a mudança entrou, pelas linhas e pelas contas dos locais de origem e de destino, e só oferece repetir quando sabe que não entrou. Repetir também espera a fila esvaziar, e antes de gravar a tela relê a coleção: se as linhas do pedido não estão como quando ele falhou, ou se não deu para ler, nada é gravado, e a janela diz por quê. Do momento em que a página perde o banco até a leitura completa seguinte, nada da coleção se muda: os botões ficam parados, também os da janela, da carta ampliada e da seleção já abertas. O número escrito no campo só vale com "Gravar" ou Enter, e se a linha ainda tem o que a pessoa via. Sem poder gravar, ele fica no campo, com o motivo ao lado. Quem vai fazer outra coisa antes de gravar o perde, e a página diz. As abas da tela Decks levam o atributo `data-home-tab`, que a casca do Android procura. O endereço que não existe mostra a tela de não encontrado |
| Tela do deck, `/deck/<id>` | cartas por zona e tipo, com busca, filtros, ordem e seleção de várias; muda quantidade, zona, proxy e capa, remove e esvazia. Contas, filtros e ordem vêm do núcleo. As miniaturas são pedidas ao Scryfall pelo navegador, só as que aparecem. Carta sem a ficha da impressão não tem imagem, nem na arte do alto; a capa que não está mais no deck aparece pelo id |
| `theme` | `PRESETS`, `parse_custom_palettes` e `resolve` leem o tema gravado (`preset:<nome>` ou `custom:<0 a 3>`); `Theme::set`, pelo contexto, troca as cores na hora |
| `modal::Modal` | uma janela que abre e fecha. O voltar do navegador fecha a do topo; ação que navega ou abre outra vai em `close_then` |
| `dialogs` | `Dialog`, `ActionMenu`, `ConfirmDialog`, `PromptDialog`. O conteúdo só existe com a janela aberta. Link dentro dela fecha a janela antes de navegar |
| `parts` | botões, campo, selo, ícone, filete e os estados `EmptyState`, `Loading` e `ErrorState` |

Quem monta a `App` serve `style.css` na página e a pasta `fonts/` na raiz, em `/fonts/`, e distribui junto o `icons-LICENSE.txt`. O `requirements.js` entra no `head` antes de tudo: num navegador ou WebView que não abre o Grimório, ele mostra o que atualizar no lugar da tela vazia. Se em 30 s a página não monta, avisa: no aplicativo, que não abriu; no site, que está demorando. Sabe que montou pelo evento `TrunkApplicationStarted`, do trunk: sem ele, o aviso aparece por cima da página aberta. Tem de continuar em JavaScript que o Chrome 69 leia. O mostruário das peças fica em `/mostruario`, só na montagem de desenvolvimento.

## `grimorio-calls`

Os pedidos ao banco em texto, os mesmos no site e no aplicativo. `Remote` implementa as interfaces do núcleo sobre um `Transport`, que leva o texto e traz a resposta. Do lado do banco, `answer` atende um pedido e `refuse` responde com um erro. Os dois ficam atrás da feature `store`: quem só pede não carrega o SQLite.

- Interface nova: uma lista `calls!`, com o nome, os argumentos, a resposta e o método do `Store` de cada chamada, e uma variante em `Call`.

## `grimorio-web`

Entrada do site, montada com `trunk build --release --locked` em `crates/grimorio-web`, com o trunk 0.22.2, o wasm-bindgen 0.2.130 e o wasm-opt `version_131`, fixados no `Trunk.toml`: outra versão do trunk recusa montar. O `dist/` usa caminhos absolutos: quem publica serve na raiz, devolve o `index.html` para endereço de tela e responde 404 para arquivo ausente. Endereço de arquivo é o que termina em extensão (`.css`, `.woff2`), então endereço de tela não leva ponto no último trecho. Os `.wasm` vão com `Content-Type: application/wasm`. O site só funciona em HTTPS (ou em `localhost`): fora dele o navegador não dá o OPFS, do banco, nem o `crypto.subtle`, que confere o pedaço do deck.

`page::open()` devolve as duas metades da ligação com o banco: `Remote`, que implementa as interfaces do núcleo, e `Link`, que implementa `StoreAccess`. Só um worker abre o SQLite, em OPFS, e só com a trava `grimorio` do Web Locks na mão. O navegador sem Web Locks ou sem OPFS dá `Unsupported`: nada é gravado em memória às escondidas. A janela anônima do Chrome tem OPFS e funciona, mas o navegador apaga tudo quando ela fecha, e não há como saber que ela é anônima.

- `.cargo/config.toml` tira do SQLite do site o FTS5, o R*Tree e o `dbstat`. Consulta que precise de um deles o traz de volta ali.
- O worker é outro binário, `store-worker`, com a feature `store`. A página é montada sem ela, para não carregar o SQLite.
- Quem publica: `store-worker-loader.js`, `store-worker.js` e `store-worker_bg.wasm` não têm resumo do conteúdo no nome. Vão com `Cache-Control: no-cache`, para página e worker serem sempre da mesma montagem. Se não forem, o estado vai a `Failed(OutdatedPage)`: os dois levam a marca da montagem, um resumo dos tipos das mensagens feito pelo `build.rs`.

Conferências do site montado, as mesmas do CI. As em Node pedem o 22.13 (na série 23, o 23.4) e o Chrome 140, ou mais novos:

- `cargo xtask wasm <dist>`, do site ou do aplicativo: falha se o WebAssembly passar do teto de tamanho ou usar extensão fora da lista aprovada. Os dois ficam em `xtask/src/wasm.rs`.
- `cargo xtask account`: confere, antes da montagem, `GRIMORIO_ACCOUNT_URL` e `GRIMORIO_ACCOUNT_KEY`: os dois ou nenhum, a chave pública e `https://<projeto>.supabase.co`, sem mais nada. A chave antiga, que é um JWT, tem de ser do mesmo projeto; a nova (`sb_publishable_`) não diz de qual é, e uma letra trocada no endereço só aparece ao entrar na conta. Diz se a montagem é com ou sem a conta, e falha sem mostrar o valor. Com `<tauri.conf.json> <saída>`, escreve também o que a montagem do aplicativo junta à configuração: o mesmo endereço no fim do `connect-src`. Sem a conta, um objeto vazio.
- `cargo xtask keys <dist>`: falha se algum arquivo montado, do site ou do aplicativo, tiver a chave secreta do Supabase ou um JWT com papel diferente de `anon`. Não mostra a chave.
- `node tools/ci/account.mjs <comando>`: roda o comando com um servidor de mentira de pé, para as provas da rede da conta no Chrome: desvio para outro endereço, resposta que para no meio e `Content-Range` à vista ou não.
- `node tools/ci/smoke.mjs crates/grimorio-web/dist`: cada endereço da lista do arquivo abre e recarrega no Chrome sem janela, com o título visível, sem arquivo ausente nem erro no console. No `/deck/`, também com a tela do deck aberta, que vem no pedaço à parte. Tela com rota nova entra na lista.
- `node tools/ci/parts.mjs crates/grimorio-web/dist`: com o pedaço do deck ausente, com a soma errada, sem fim ou parado no meio, a tela diz e "Tentar de novo" abre; devagar, abre sem erro. O mesmo para os pedaços da coleção e de "Trazer meus dados". O de mudar os locais vem no primeiro toque: se não chega, quem diz é a janela dele, com a coleção em uso por baixo, sem nada pedido ao banco, e o foco volta ao botão de quem desiste. Dois toques abrem uma janela só, e nenhuma abre depois que a pessoa desiste, sai da tela ou o local some. Os arquivos que dois ou mais têm em comum são pedidos junto com o primeiro que precisa deles, uma vez só, e a falta de cada um também é dita. Sem o de "Trazer meus dados", quem diz é a janela da lista, com o deck ainda aberto por baixo. A busca começa uma vez só. Sem `crypto.subtle` o pedaço não é pedido, e com o carregador adulterado a página não abre. Depois de uma publicação, "Recarregar" espera a gravação sem resposta, na tela do deck e na janela.
- `tools/ci/dev-page.sh <pasta>` e `node tools/ci/scan.mjs <pasta>`: a tela da câmera, na montagem de desenvolvimento, com um leitor e uma gravação de mentira. Nada disso vai no site nem no aplicativo.
- `node tools/ci/list.mjs crates/grimorio-web/dist`: a lista colada, com o banco de verdade e um Scryfall de mentira feito das respostas gravadas: sem rede, com ela de volta, linha corrigida, duas linhas em correção ao mesmo tempo, somar duas vezes, trocar as quantidades e a edição, a soma que o banco recusa, e "Recarregar" à espera das mudanças de outro deck. Depois de cada gravação, o deck recarregado é o que a tela mostrava.
- `node tools/ci/backup.mjs crates/grimorio-web/dist`: "Trazer meus dados", com o banco de verdade e um backup inventado, feito na hora com o esquema do aplicativo antigo: um arquivo que não é backup, um largado no meio do envio, que some do aparelho, um perdido para outra aba, a primeira entrada, o deck recarregado com as fichas que faltavam, a segunda, com a pergunta e o deck de nome trocado, e um arquivo de mais de 100 MB.
- `node tools/ci/collection-race.mjs crates/grimorio-web/dist [sementes]`: as mudanças da coleção com as respostas seguradas, perdidas e com falha, em casos escritos e em toques sorteados. Com sementes, só os sorteios delas. A cada passo confere o total de cópias de todos os locais, lido do banco.
- `node tools/ci/collection.mjs crates/grimorio-web/dist`: a coleção, com o banco de verdade e 20 mil linhas vindas de um backup inventado: vazia, local vazio, local que não existe, a lista com poucas linhas na página, a busca sem acento, as setas, o foco que não se perde, o toque com a lista em movimento, que não abre carta, as marcas inteiras a 360 px com a letra até 2,0, a carta sem ficha, que não pede imagem, uma mudança entre duas partes da leitura, que faz ler de novo uma vez, a leitura largada, que recomeça sem mensagem, a releitura que falha, dita com a lista ainda na tela, a carta aberta que sai da lista e fica, a que sai da coleção e fecha, e a lista que passa do que a página pode ter, cortada e dita. Com 4 mil e com 20 mil linhas sem ficha, a lista aberta se completa enquanto as fichas chegam, com dez segundos ou mais entre uma leitura e outra: a linha, o foco e a carta ampliada não saem do lugar, sem ficha nova não se lê nada, e o custo de cada leitura fica escrito.
- `node tools/ci/store.mjs crates/grimorio-web/dist`: pela tela Decks, o deck gravado continua lá depois de recarregar, com duas abas, com "Usar nesta aba", com a página que sai e volta pelo histórico, com a que sai no meio de uma gravação e com a aba morta no meio de uma. Não cobre queda de energia (sem o `flush`, ou com `synchronous=OFF`, passaria do mesmo jeito), nem "Usar nesta aba" quando a outra aba está gravando ou não responde. A tela traz quatro atributos para isto: `data-decks`, com `loading`, `failed`, `empty` ou `ready`; `data-deck-name`, no nome de cada deck da grade; `data-new-deck`, no botão de deck novo; e `data-other-tab`, na cobertura de outra aba. As duas mortes no meio dependem do jeito de gravar de hoje: a pasta `.opaque` do VFS, o cabeçalho de 4096 bytes de cada arquivo, a terceira gravação no banco ao criar um deck e o corte do diário no fim. Quem mudar o VFS, o modo do diário ou o que se grava ao criar um deck revê o `store.mjs`.

Na montagem de desenvolvimento, os decks vêm de um banco na memória da página (`src/memory.rs`), que também simula falha, demora, os estados do banco e decks grandes. Ele não entra na publicação, que abre o banco de verdade.

## `grimorio-app`

Aplicativo Android, pacote `com.neves.grimorio.dev`, montado só pelo CI. O crate tem duas entradas, com dependências separadas por alvo: a biblioteca nativa, com o Tauri, e o binário `page`, em WebAssembly, que monta a `App` do `grimorio-ui`. Fora desses dois alvos fica só a thread do banco, com os testes, e as conferências do workspace não pedem as bibliotecas do Tauri. O projeto Android fica versionado em `gen/android`.

O workflow **Emulador** roda sozinho a cada montagem do main (a mais nova da página de teste, por cima da que o "Baixar o APK" dá) e escreve o resultado na página. A montagem entra lá "em prova", com o arquivo numerado, e o "Baixar o APK" só passa a ela com CI, Aplicativo e Emulador verdes no mesmo commit (`tools/ci/apk-page.mjs`). Pelo botão, passa `tools/ci/app-smoke.mjs` no APK `x86_64` de uma montagem do Aplicativo: instalar por cima de outra, com as cartas do deck conferidas no banco depois da troca (quantidade, nome, zona, impressão, acabamento e proxy), criar e renomear deck, fechar, ser encerrado pelo Android e reabrir. O botão escolhe também outros roteiros: `app-upgrade.mjs` repete a troca com três decks, um deles com cartas, e confere a ordem, cada linha do banco antes e depois (e que uma quantidade trocada é acusada), que da abertura em diante, parado, o aplicativo não manda nada para a rede (a consulta de nome sai pelo sistema e não é contada) e que a versão antiga não volta por cima; `app-deck.mjs` é a tela do deck; `app-shell.mjs`, a casca (abertura presa, rede, saída para outro endereço e cabeçalhos que saem, cada parte uma escolha); `app-search.mjs`, a busca de cartas, que leva junto a lista colada; `app-list.mjs`, só a lista: colar, conferir com o Scryfall de verdade, somar, fechar, reabrir e comparar com o arquivo do banco, aberta com o aparelho já em modo avião, com toques seguidos em "Somar ao deck" (dois deles no mesmo instante) e com o aplicativo morto durante a soma; `app-swipe.mjs`, passar de uma carta ampliada para outra com o dedo do Android, e o gesto de voltar, que sai da borda da tela; `app-webview.mjs`, o aviso de WebView antigo. A fumaça procura `Novo deck` e `Menu de <nome>` nos `aria-label`, as classes `deck-menu` e `deck-link` e os textos dos botões das janelas; com a opção das cartas, também `card-row`. Não substitui a prova num aparelho: os toques são da página, e não há teclado, TalkBack nem área segura.

O que a casca garante às telas:

- **Voltar:** com um `<dialog>` aberto ou fora de `/`, volta uma entrada do histórico. Em `/` sem janela, sai do aplicativo, mesmo com histórico atrás. Nas outras telas que têm a barra `.tabs`, passa antes por Decks, tocando na aba com `data-home-tab`. Só a janela aberta pelo `Modal` entra no histórico: outro `<dialog>` aberto, ou janela que não seja `<dialog>`, o Voltar não fecha.
- **Barras e teclado:** o WebView termina antes deles, então os `safe-area-inset` valem zero.
- **Cópia dos dados:** nada sai do aparelho por conta do Android, nem para a nuvem, nem na cópia direta para outro celular (`copy_rules.xml`). O `allowBackup` desligado não basta: no Android 14, sem a regra, a cópia direta levou o banco e a pasta do WebView. Os decks ficam de fora até o autor decidir. A pasta do WebView, onde fica a sessão da conta, não entra nunca. O CI (`tools/ci/check-apk.sh`) recusa o APK que não tenha a regra, aceite cópia ou tráfego sem TLS, traga `networkSecurityConfig`, seja depurável ou só de teste, ou ligue a depuração do WebView.
- **Endereço de fora:** a página não sai do aplicativo. Link, troca de endereço e formulário para outro lugar são recusados, sem aviso. Documento feito na própria página, por `blob:`, também: a casca só aceita `http` na origem do aplicativo. O link que tiver de abrir no navegador do celular vai precisar de um comando da casca, que ainda não existe. São duas travas, a recusa de navegação da casca e o `form-action` da política, e tirar qualquer uma reabre a saída. Medido no Android 14, WebView 113:

  | Jeito de sair | sem trava | só a política | só a casca | as duas |
  |---|---|---|---|---|
  | link, na mesma janela ou em outra | sai | sai | fica | fica |
  | troca de endereço, janela nova | sai | sai | fica | fica |
  | formulário por GET | sai | fica | fica | fica |
  | formulário por POST | sai | fica | sai | fica |
- **Giro, segundo plano e ajustes do Android** (letra, tema, cor, idioma): a página não recarrega.
- **Aplicativo encerrado pelo Android:** reabre na tela em que estava, com o Voltar funcionando. Quem o fecha e abre de novo começa em `/`. A casca guarda só o endereço: a mudança já gravada fica, e a janela aberta com texto se perde.
- **Banco:** o arquivo `grimorio.db`, na pasta de dados do pacote, atendido por uma thread só, na ordem dos pedidos. `link::open()` devolve as mesmas duas metades do site. Não há outra aba: `InUse`, `InOtherTab` e `Unsupported` não acontecem. Um pânico no meio de um pedido volta `Interrupted`, com a gravação desfeita, e o banco reabre sozinho: o estado passa por `Opening` e volta a `Ready`, para a tela reler. Depois de uma abertura que falhou, o próximo pedido tenta abrir de novo, então repetir a leitura basta. `retry()` em `Opening` põe outra abertura na fila: se a primeira falhar, a tela continua esperando a segunda. Uma abertura presa de verdade não é interrompida, e a outra espera por ela.
- **Ao fechar:** quando o Android destrói a atividade, a casca espera a fila do banco por até 2 s e encerra o processo. Entra o que terminar nesse prazo, inclusive o pedido em curso. O resto se perde sem aviso, e o arquivo fica íntegro: um pedido entra inteiro ou não entra. Só a resposta do banco confirma a gravação. Processo morto de uma vez, por falta de memória ou à força, não tem essa espera.
- **Rede:** a política de segurança em `tauri.conf.json` só libera o próprio aplicativo, as imagens de carta de `cards.scryfall.io` e, nos pedidos de dados, `https://api.scryfall.com`. Tela que busque dado ou imagem de fora acrescenta o endereço ali.

**O que sai do aparelho para o Scryfall**, em cada pedido, além do endereço pedido. Medido no emulador, Android 14, WebView 113:

| Cabeçalho | Busca (`api.scryfall.com`) | Imagem (`cards.scryfall.io`) |
|---|---|---|
| `X-Requested-With` | o nome do pacote, `com.neves.grimorio.dev` | o mesmo |
| `User-Agent` | versão do Android e do WebView. A casca tira o modelo do aparelho e a montagem do Android | o mesmo |
| `Accept-Language` | o idioma do aparelho | o mesmo |
| `Referer` | `http://tauri.localhost/` | o mesmo |
| `Origin` | `http://tauri.localhost` | não sai |

A tabela lista o que pode dizer algo do aparelho ou do aplicativo; `Accept`, `Accept-Encoding` e os `Sec-Fetch-*` saem como em qualquer página. O `X-Requested-With` é posto pelo WebView. Segundo a documentação do androidx.webkit, a chamada que o desligava não tem mais efeito desde a versão 1.15; não foi experimentada aqui.

Os contratos de busca e de sincronização entram com as suas tarefas.
