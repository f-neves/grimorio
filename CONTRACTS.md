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
| `deck_import` | `parse_deck_list`: lista em texto para `ParsedList`: cartas com zona, edição, número, acabamento (`*F*` e `*E*`) e a linha original, mais os avisos que a tela deve mostrar |
| `csv` | `parse_collection_csv`: CSV de coleção para `ParsedCollection`: as linhas, mais as condições que não se reconheceu e entraram como NM |
| `storage` | `StoreError`, `Reply` e o estado do banco (`StoreStatus`, `StoreAccess`), comuns às interfaces de banco |
| `deck_stats` | `deck_stats`: do deck principal, terrenos, custo médio, curva de mana, cópias por tipo e quantas ficaram fora da curva por falta de dados; `mana_column`: a coluna da curva de uma carta, para o filtro por custo |
| `decks` | `DeckStore`, a interface dos decks, com os tipos que ela recebe e devolve; `over_limit`, a conta do limite de cópias |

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
| `set_quantity` | carta, quantidade; zero remove | `CardsWritten` |
| `remove_cards` | cartas | `CardsWritten` |
| `clear` | deck | `CardsWritten` |
| `move_cards` | cartas, zona | `CardsWritten` |
| `set_proxy` | cartas, sim ou não | `CardsWritten` |
| `set_printings` | `PrintingChange` por carta: troca de edição ou pendente identificada | `CardsWritten` |
| `replace_cards` | deck, a lista já resolvida | `CardsWritten` |

- Cada gravação é uma transação. Com erro, o banco fica como estava; id que não existe mais desfaz a chamada inteira, com `StoreError::NotFound`.
- `CardsWritten` traz as linhas que mudaram, já como ficaram, as que saíram, o resumo novo dos decks delas (vazio se nada mudou) e as cartas gravadas que passaram do limite de cópias. Nada é cortado: a tela decide.
- Linhas só se juntam quando ficam idênticas (ADR 0007). As etiquetas postas à mão se somam; se um lado usa a automática e o outro está sem nenhuma, fica a automática. A quantidade somada para em 4 294 967 295.
- A mesma carta, na lista e no limite de cópias, é a de mesma impressão ou mesmo `oracle_id`. A linha sem edição procura a carta pelo nome: primeiro o inteiro (exibido, inglês ou impresso), depois uma das faces. Se o nome serve a duas cartas, ela fica à parte, como pendente, só com as de mesmo nome. O limite de cópias olha só as linhas do deck; a importação, também as impressões guardadas. O nome nunca junta duas cartas conhecidas.
- Impressão sem `id` ou sem `oracle_id` é recusada com `StoreError::Invalid`.
- `changed` traz também as linhas do deck que só ganharam dados novos da impressão. As outras telas abertas releem.
- `replace_cards` troca a quantidade das cartas que a lista cita, zona por zona. As outras ficam. A quantidade que veio sem edição fica primeiro com as linhas que o deck já tem, da mais antiga para a mais nova, cada uma na sua edição e acabamento. Só o que faltar escolhe edição: a de uma linha do deck que a lista não cita, depois a que a lista traz para a mesma carta. Se a lista marca foil ou etched, vale a marca. Importar de novo a mesma lista não muda nada. Sobra um caso: o nome que só linhas do deck exibem, sem estar em nenhuma impressão guardada, quando a carta fica com menos cópias do que nomes assim. A segunda importação pode criar uma pendente e, se dois desses nomes também forem de outras cartas, mexer numa delas.
- Na importação, a linha sem edição é da única carta que tem o nome dela. Os donos de um nome são contados em todas as impressões guardadas no aparelho, mesmo as que nenhum deck usa mais, e nas linhas do deck e da lista: primeiro pelo nome inteiro (exibido, inglês ou impresso) e, sem dono, por uma das faces. Com dois donos, a linha fica à parte, mesmo que só um deles esteja no deck: uma pendente a mais não é perda, uma cópia a menos é.
- O nome inteiro só ganha da face de outra carta se uma linha do deck ou da lista o exibe, ou se é o nome em inglês dela. Se o aparelho o conhece só pelas impressões guardadas, conta como empate. Assim, conhecer mais impressões pode levar uma linha a achar a carta que não achava, ou a ficar à parte, mas nunca de uma carta para outra.
- O nome que o aparelho só conhece de uma carta vale para ela, mesmo que exista outra com o mesmo nome que ele nunca viu.
- O nome que só uma linha exibe passa para outra que fica no deck ou, sem outra que o receba, segura uma cópia na linha que ia sair, dentro do total da lista. Só contam os nomes que alguma linha sem edição, do deck ou da lista, ainda usa depois da importação.
- A pendente de duas faces também é dona delas. Quando a lista a cita por uma face, a linha que fica leva o nome inteiro.
- Exceção conhecida, a corrigir antes de a importação chegar à tela: quando uma linha proxy e uma linha real da mesma carta exibem nomes diferentes, que só existem nas linhas, e a lista cita os dois, a linha proxy é segurada pelo nome e uma cópia real sai a mais. O total da lista é respeitado.
- Na lista importada, proxy não vira cópia real. A quantidade da lista é o total da carta na zona: ficam primeiro as cópias reais que já existem, depois as proxies que já existem, na edição delas, e só o que ainda faltar entra como cópia real. Com 1 proxy no deck, a lista com 4 deixa 1 proxy e 3 reais. Se a lista marcar proxy numa carta, vale o que ela diz para aquela carta e zona.
- A carta gravada traz os dados da impressão, e o banco os guarda. `DeckCard::printing` só fica vazio na carta pendente ou quando a linha chegou por sincronização antes dos dados.

### Estado do banco

A tela recebe dois objetos da mesma ligação, juntos em `Stores { decks: Rc<dyn DeckStore>, access: Rc<dyn StoreAccess>, advice: Advice }`, que é do `grimorio-ui`. `Advice` traz as duas frases que mudam entre o site e o aplicativo: `update`, como chegar à versão nova (`NewerSchema`), e `restart`, o que fazer se o banco continuar falhando. São frases inteiras, com ponto. `StoreError` e `StoreStatus` são `Clone + PartialEq + Send + Sync`.

| `StoreStatus` | As chamadas | A tela |
|---|---|---|
| `Opening` | esperam, na ordem | mostra carregando |
| `Ready` | são atendidas | relê a cada vez que chega aqui: outra aba pode ter gravado |
| `InOtherTab(TakeOver)` | voltam `InUse` | mostra aviso, nunca lista vazia. O banco abre sozinho quando a outra aba o solta |
| `Failed(erro)` | voltam o erro | mostra o erro. `Unsupported` e `NewerSchema` não se resolvem tentando de novo |

- As chamadas são atendidas na ordem em que foram feitas, e toda `Reply` termina. Se o banco passa para outra aba, a que já tinha entrado volta com a resposta dela, e a que não foi gravada volta `InUse`. Se o banco cai, a que estava com ele volta `Interrupted`: pode ter entrado ou não, então a tela relê antes de repetir. A gravação nunca fica pela metade.
- `watch` é chamado uma vez pela `App` e vale até a página fechar. Só avisa mudança, e nunca de dentro da própria chamada `watch`: o estado inicial se lê com `status()`.
- `take_over()` pede o banco à outra aba, que termina a gravação em curso, fecha o banco e passa a mostrar o aviso. O estado vai a `Asked` e, sem resposta em 5 s (aba congelada no celular), a `NoAnswer`: a tela pede para fechar a outra aba. Pode ser chamado de novo em `NoAnswer`. Fora de `InOtherTab`, e em `Asked`, não faz nada.
- `retry()` abre outro worker, passando por `Opening`. Vale em `Failed` e em `Opening`: a tela pode oferecê-lo se a abertura demorar mais que uns 10 s. As chamadas que esperavam continuam esperando.
- A abertura que passa 120 s sem dar notícia vai a `Failed`. Desfazer uma gravação grande interrompida, com o disco ocupado, já levou 87 s.
- O worker que cai é trocado por outro, até três vezes em um minuto. Na quarta, o estado vai a `Failed`.

## `grimorio-store`

`Store::new` recebe a conexão já aberta, liga as chaves estrangeiras e aplica as migrações. Os métodos são os de `DeckStore`, síncronos, com o nome dizendo a área (`list_decks`, `set_card_quantity`). `Store::into_connection` devolve a conexão, para fechar ou copiar o arquivo.

O esquema está em `crates/grimorio-store/src/migrations/`, um arquivo por versão. As chaves estrangeiras ficam desligadas durante cada migração, e são conferidas antes de ela valer.

Linha que se juntou a outra, também a que sai porque a lista trocou a edição da carta, sai com `merged_into` apontando para a que ficou, e com a quantidade que tinha. O apontamento não muda depois: se a que ficou também se juntar a uma terceira, segue-se o caminho. A que o usuário apagou, ou que a lista só reduziu a zero, não aponta para ninguém.

Bateria nos dois lados: `cargo test -p grimorio-store`, e o mesmo com `--target wasm32-unknown-unknown`, que abre o Chrome sem janela e grava em OPFS. O segundo precisa do `wasm-bindgen-test-runner` 0.2.130 no `PATH`, do `chromedriver` da versão do Chrome em `CHROMEDRIVER` e de um `clang` com alvo WebAssembly. O teste `timings` só mede e fica de fora: roda com `-- --include-ignored timings`.

## `grimorio-ui`

Telas e componentes em Leptos, comuns ao site e ao aplicativo.

| Item | O que oferece |
|---|---|
| `App` | o aplicativo inteiro: roteador, casca, tema e telas. Recebe o banco em `stores`; com `None`, a tela Decks diz que está em construção. Com outra aba usando o banco, um aviso cobre a tela, que continua montada por baixo. As gravações de uma mesma tela vão uma por vez, em fila: a tela já mostra o valor pedido, e uma falha desfaz só aquela mudança. A fila não desiste nem repete sozinha: depois de 10 s sem resposta, um aviso em qualquer tela diz que as mudanças ainda não foram gravadas. Se o banco demora mais que isso para abrir, o aviso oferece tentar de novo. Depois de um `Interrupted`, a tela relê e só avisa se a mudança não está lá. Aviso que ninguém pediu espera a janela aberta fechar, e enquanto isso aparece dentro dela, sem tomar o foco. As abas da tela Decks levam o atributo `data-home-tab`, que a casca do Android procura. O endereço que não existe mostra a tela de não encontrado |
| `theme` | `PRESETS`, `parse_custom_palettes` e `resolve` leem o tema gravado (`preset:<nome>` ou `custom:<0 a 3>`); `Theme::set`, pelo contexto, troca as cores na hora |
| `modal::Modal` | uma janela que abre e fecha. O voltar do navegador fecha a do topo; ação que navega ou abre outra vai em `close_then` |
| `dialogs` | `Dialog`, `ActionMenu`, `ConfirmDialog`, `PromptDialog`. O conteúdo só existe com a janela aberta. Link dentro dela fecha a janela antes de navegar |
| `parts` | botões, campo, selo, ícone, filete e os estados `EmptyState`, `Loading` e `ErrorState` |

Quem monta a `App` serve `style.css` na página e a pasta `fonts/` na raiz, em `/fonts/`, e distribui junto o `icons-LICENSE.txt`. O mostruário das peças fica em `/mostruario`, só na montagem de desenvolvimento.

## `grimorio-calls`

Os pedidos ao banco em texto, os mesmos no site e no aplicativo. `Remote` implementa as interfaces do núcleo sobre um `Transport`, que leva o texto e traz a resposta. Do lado do banco, `answer` atende um pedido e `refuse` responde com um erro. Os dois ficam atrás da feature `store`: quem só pede não carrega o SQLite.

- Interface nova: uma lista `calls!`, com o nome, os argumentos, a resposta e o método do `Store` de cada chamada, e uma variante em `Call`.

## `grimorio-web`

Entrada do site, montada com `trunk build --release --locked` em `crates/grimorio-web`, com o trunk 0.22.2, o wasm-bindgen 0.2.130 e o wasm-opt `version_131`, fixados no `Trunk.toml`: outra versão do trunk recusa montar. O `dist/` usa caminhos absolutos: quem publica serve na raiz, devolve o `index.html` para endereço de tela e responde 404 para arquivo ausente. Endereço de arquivo é o que termina em extensão (`.css`, `.woff2`), então endereço de tela não leva ponto no último trecho.

`page::open()` devolve as duas metades da ligação com o banco: `Remote`, que implementa as interfaces do núcleo, e `Link`, que implementa `StoreAccess`. Só um worker abre o SQLite, em OPFS, e só com a trava `grimorio` do Web Locks na mão. O navegador sem Web Locks ou sem OPFS dá `Unsupported`: nada é gravado em memória às escondidas. A janela anônima do Chrome tem OPFS e funciona, mas o navegador apaga tudo quando ela fecha, e não há como saber que ela é anônima.

- O worker é outro binário, `store-worker`, com a feature `store`. A página é montada sem ela, para não carregar o SQLite.
- Quem publica: `store-worker-loader.js`, `store-worker.js` e `store-worker_bg.wasm` não têm resumo do conteúdo no nome. Vão com `Cache-Control: no-cache`, para página e worker serem sempre da mesma montagem. Se não forem, o estado vai a `Failed`, com o texto que manda recarregar: os dois levam a marca da montagem, um resumo dos tipos das mensagens feito pelo `build.rs`.

Conferências do site montado, as mesmas do CI:

- `cargo xtask wasm crates/grimorio-web/dist`: falha se o WebAssembly passar do teto de tamanho ou usar extensão fora da lista aprovada. Os dois ficam em `xtask/src/wasm.rs`.
- `node tools/ci/smoke.mjs crates/grimorio-web/dist`: cada endereço da lista do arquivo abre e recarrega no Chrome sem janela, com o título visível, sem arquivo ausente nem erro no console. Tela com rota nova entra na lista.

Na montagem de desenvolvimento, os decks vêm de um banco na memória da página (`src/memory.rs`), que também simula falha, demora e os estados do banco. Ele não entra na publicação, que abre o banco de verdade.

## `grimorio-app`

Aplicativo Android, pacote `com.neves.grimorio.dev`, montado só pelo CI. O crate tem duas entradas, com dependências separadas por alvo: a biblioteca nativa, com o Tauri, e o binário `page`, em WebAssembly, que monta a `App` do `grimorio-ui`. Fora desses dois alvos fica só a thread do banco, com os testes, e as conferências do workspace não pedem as bibliotecas do Tauri. O projeto Android fica versionado em `gen/android`.

O que a casca garante às telas:

- **Voltar:** com um `<dialog>` aberto ou fora de `/`, volta uma entrada do histórico. Em `/` sem janela, sai do aplicativo, mesmo com histórico atrás. Nas outras telas que têm a barra `.tabs`, passa antes por Decks, tocando na aba com `data-home-tab`. Só a janela aberta pelo `Modal` entra no histórico: outro `<dialog>` aberto, ou janela que não seja `<dialog>`, o Voltar não fecha.
- **Barras e teclado:** o WebView termina antes deles, então os `safe-area-inset` valem zero.
- **Giro, segundo plano e ajustes do Android** (letra, tema, cor, idioma): a página não recarrega.
- **Aplicativo encerrado pelo Android:** reabre na tela em que estava, com o Voltar funcionando. Quem o fecha e abre de novo começa em `/`. A casca guarda só o endereço: a mudança já gravada fica, e a janela aberta com texto se perde.
- **Banco:** o arquivo `grimorio.db`, na pasta de dados do pacote, atendido por uma thread só, na ordem dos pedidos. `link::open()` devolve as mesmas duas metades do site. Não há outra aba: `InUse`, `InOtherTab` e `Unsupported` não acontecem. Um pânico no meio de um pedido volta `Interrupted`, com a gravação desfeita, e o banco reabre sozinho: o estado passa por `Opening` e volta a `Ready`, para a tela reler. Depois de uma abertura que falhou, o próximo pedido tenta abrir de novo, então repetir a leitura basta.
- **Ao fechar:** quando o Android destrói a atividade, a casca espera a fila do banco por até 2 s e encerra o processo. Entra o que terminar nesse prazo, inclusive o pedido em curso. O resto se perde sem aviso, e o arquivo fica íntegro: um pedido entra inteiro ou não entra. Só a resposta do banco confirma a gravação. Processo morto de uma vez, por falta de memória ou à força, não tem essa espera.
- **Rede:** a política de segurança em `tauri.conf.json` só libera o próprio aplicativo. Tela que busque dado ou imagem de fora acrescenta o endereço ali.

Os contratos da coleção, de busca e de sincronização entram com as suas tarefas.
