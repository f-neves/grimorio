# 0006 · Sincronização

Data: 22/12/2026. Estado: proposta, sujeita à prova 5 (ADR 0005).

## Contexto

Os dados passam a ser locais no site e no aplicativo, e o Supabase vira o ponto de encontro. O desenho anterior desempatava pela hora do aparelho. Relógio de celular erra: uma edição velha com a hora adiantada apagaria uma nova.

## Proposta

**Linhas**

- Toda tabela do usuário tem `id uuid` criado no aparelho, `rev`, `updated_at` e `deleted_at`. Apagar é marcar `deleted_at`.
- `rev` é um contador por usuário, guardado numa linha só dele. Toda gravação, por gatilho, trava essa linha, soma 1 e carimba o número. Como a trava dura até o fim da transação, os números ficam visíveis em ordem e nenhum aparece atrasado.
- `updated_at` é carimbado pelo servidor e serve só para mostrar. A hora do aparelho não decide nada.
- No aparelho, cada linha guarda a última `rev` conhecida, os valores daquela versão e quais campos mudaram desde então.

**Descida:** linhas com `rev` maior que a última vista. Aplicar a mesma linha duas vezes não muda nada. As páginas são reunidas e aplicadas numa transação só, com `PRAGMA defer_foreign_keys = ON`, porque uma carta pode chegar antes do deck dela.

**Subida:** uma função no banco, numa transação só. Ela trava as linhas, compara a `rev` conhecida, mescla e devolve a linha final, que o aparelho aplica. É `security invoker`, com `search_path` fixo, para o RLS valer dentro dela. O contador, os lotes e os `id` trocados ficam em tabelas sem permissão para o usuário; só funções pequenas `security definer`, com `search_path` fixo e o usuário tirado de `auth.uid()`, mexem nelas. Cada lote leva um identificador, gravado no servidor: lote repetido devolve o resultado da primeira vez, sem somar de novo.

**Conflito**

| Caso | Resultado |
|---|---|
| campos diferentes da mesma linha | valem as duas mudanças |
| o mesmo campo | vale a que chegou por último ao servidor |
| quantidade | sobem as operações, na ordem, e não o valor: +1 e +1 dão +2; nunca fica abaixo de zero |
| editar contra apagar | a linha volta, com a edição |
| pai apagado, filho editado no outro aparelho | o pai volta inteiro. Apagar um deck marca só o deck: as cartas ficam escondidas por ele, não marcadas uma a uma |
| a mesma linha posta nos dois aparelhos (todos os campos do ADR 0007 iguais) | uma linha só, com as quantidades somadas |

**Chave natural:** cada tabela que tem uma (as do ADR 0007 para deck e coleção, nome do local, chave da etiqueta) ganha restrição única no servidor, só entre as linhas não apagadas. Na subida, a linha repetida se junta à que existe, e o servidor guarda que o `id` perdedor agora é o vencedor, para todos os aparelhos trocarem. A função de subida faz essa troca também nas referências: um aparelho atrasado pode mandar cartas que ainda apontam para o `id` perdedor.

**Linhas que se juntam:** mover, trocar edição, marcar proxy ou importar uma lista com outra edição pode juntar duas linhas do mesmo aparelho. A que some não é "apagada pelo usuário": ela guarda em `merged_into` o `id` da que ficou. No servidor, a junção é a transferência de tudo o que a linha tiver lá, uma vez só. O que chegar atrasado para a linha juntada vale para a que ficou.

**Quantidade é operação** (corrigido em 25/12/2026). O estado final não basta. Dois aparelhos sem rede que movem 2 das mesmas 3 cópias da Caixa A, um para a B e outro para a C, acabariam com 4: a origem para em zero e cada destino soma 2. E somar 3, mover 3, receber 2 e tirar 2 dá um resultado que nenhuma conta de diferenças refaz. Por isso, depois da primeira entrada na conta, toda mudança de quantidade de deck e de coleção é gravada também como operação, na mesma transação que muda as linhas:

| Operação | No servidor |
|---|---|
| somar `n` na linha | soma |
| tirar `n` da linha | tira, até zero |
| transferir `n` (ou tudo, na junção) de uma linha para outra | leva o menor valor entre o pedido e o que a origem tem naquele momento, e o destino recebe só isso |

- Cada uma tem `id` criado no aparelho e um número de ordem. O servidor aplica as de um aparelho na ordem em que foram feitas. Linha nova sobe com quantidade zero, e as cópias dela vêm das operações. Escolher um número na tela vira somar ou tirar a diferença.
- Só somar aumenta o total, contando nele as linhas apagadas que ainda podem voltar. Uma transferência nunca cria cópia, nem em cadeia: se a primeira levou menos, a segunda só tem isso para levar.
- A linha se acha pelo `id`, e não pelo local, seguindo `merged_into` e os `id` trocados. Se origem e destino acabam sendo a mesma linha, a transferência não faz nada.
- Origem que outro aparelho apagou: mover é editar, e ela volta com as cópias que tinha antes de a transferência sair dela. Só tirar não a traz de volta. Destino apagado também volta, com o que recebeu somado ao que tinha.
- Se foi menos que o pedido, o aparelho mostra: "Só 1 das 2 cópias foi para a Caixa C: as outras já tinham saído da Caixa A em outro aparelho". Linha criada só para receber, e que não recebeu nada, some.
- Só operações seguidas, do mesmo tipo e na mesma linha, podem virar uma. Tirar 2 e somar 1 não vira tirar 1: se a linha só tinha 1, dá 1, e não zero.
- Desfazer é uma operação que aponta para a desfeita: o servidor devolve o que aquela mudou de fato, e não o que foi pedido, limitado ao que o destino ainda tem. Apagar a original em vez disso só vale se ela ainda não entrou em lote nenhum e nenhuma outra tocou as mesmas linhas depois dela.
- Linha juntada não volta com o mesmo `id`. Desfazer a junção, ou mover as cópias de volta, cria uma linha nova e transfere para ela.

No exemplo, chega primeiro a que vai para a B: A fica com 1, B com 2. A segunda leva a que restou: A com 0, B com 2, C com 1. São 3, como antes.

Os outros campos continuam subindo pela diferença com a `base`. Mover a linha inteira é mudança de um campo: vale o último lugar, sem dobrar.

**O lote** é fechado antes de sair: identificador, campos e operações gravados no aparelho, sem mudar até a resposta. Sem resposta, vai de novo o mesmo, e o servidor devolve o resultado guardado. O que a pessoa faz nesse meio tempo fica para o lote seguinte. Com a resposta, numa transação só, o aparelho grava as linhas do servidor em `base`, apaga as operações do lote e refaz sobre elas as que vieram depois.

**Quantidade que chega a zero** no servidor apaga a linha. No servidor a coluna é `bigint`.

**Versões diferentes do programa:** o servidor guarda a versão do formato dos dados. Aparelho com programa mais antigo que ela para de sincronizar e pede atualização, em vez de receber um código que não conhece.

**Primeira entrada na conta:** a soma não vale, porque o aparelho e a conta podem ter a mesma coleção e tudo dobraria. O usuário escolhe entre ficar com a conta, ficar com o aparelho ou juntar, com as contagens dos dois lados na tela e uma cópia do banco local antes. Juntar compara totais, e não linha por linha, e fica com a distribuição inteira do lado que tem mais cópias, ou a da conta se der empate. Na coleção, o total é o da impressão com o mesmo acabamento, condição e proxy, em todos os locais: conta com 3 na Caixa A e aparelho com 1 na A e 2 na B dão 3, e não 5. No deck, é o da carta (`oracle_id`), em todas as zonas, porque lá trocar a edição é comum. Na coleção, uma cópia que mudou de edição ou de condição num dos lados aparece nas duas: a tela lista as cartas que diferem antes do sim, porque sobrar uma cópia à vista é melhor que perder uma calado. Antes dessa escolha não há operações gravadas.

**Limpeza:** `deleted_at` vive 180 dias. Aparelho parado há mais tempo que isso sobe o que tem pendente e baixa a conta inteira de novo.

**Acesso:** RLS em todas as tabelas, com `user_id = auth.uid()` em leitura e gravação, e teste com duas contas.

**Ficam fora:** índice de cartas, preços, imagens e preferências do aparelho (câmera, idioma da leitura).

## Prova 5

Um caso para cada linha da tabela de conflito, com o resultado escrito antes. Mais: relógio adiantado em um dia, queda no meio da subida, lote repetido, transação lenta durante uma descida, filho que aponta para o `id` perdedor, a mesma junção feita nos dois aparelhos, quantidade mudada num aparelho enquanto o outro junta a linha, e a primeira entrada com a mesma coleção nos dois lados.

Para as quantidades: duas transferências de 2 cópias saindo das mesmas 3; a cadeia da A para a B e da B para a C, com outro aparelho tirando da A; somar, mover, receber e tirar num aparelho só, sem conflito, que tem de dar o que ele mostrava; a origem inteira levada para outro local, juntada ou apagada no outro aparelho; origem e destino que viram a mesma linha; resposta perdida, com mudança e com desfazer antes de repetir o lote; tirar e somar com a linha já vazia no servidor; desfazer uma transferência que levou menos que o pedido, e desfazer uma junção; e a primeira entrada com as mesmas cartas em locais, zonas e edições diferentes. Além dos casos escritos, sequências sorteadas em três aparelhos: o total nunca passa do inicial mais o que se somou, e um aparelho sozinho termina sempre igual ao que mostrava.

## Descartado

- **Última escrita vence pela hora do aparelho:** depende de relógio certo.
- **Descida por `updated_at` com folga:** a folga seria um número sem justificativa, e uma transação mais lenta que ela perderia linha.
- **Quantidade pela diferença com a versão conhecida, com ou sem transferências à parte:** cria ou perde cópias, porque a ordem importa.
- **Estrutura de dados de mesclagem automática (CRDT):** peso e complexidade sem ganho para uma pessoa com poucos aparelhos.
