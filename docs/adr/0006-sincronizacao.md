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
| quantidade | sobe a diferença, não o valor: +1 e +1 dão +2; nunca fica abaixo de zero |
| editar contra apagar | a linha volta, com a edição |
| pai apagado, filho editado no outro aparelho | o pai volta inteiro. Apagar um deck marca só o deck: as cartas ficam escondidas por ele, não marcadas uma a uma |
| a mesma carta posta nos dois aparelhos | uma linha só, com as quantidades somadas |

**Chave natural:** cada tabela que tem uma (as do ADR 0007 para deck e coleção, nome do local, chave da etiqueta) ganha restrição única no servidor, só entre as linhas não apagadas. Na subida, a linha repetida se junta à que existe, e o servidor guarda que o `id` perdedor agora é o vencedor, para todos os aparelhos trocarem. A função de subida faz essa troca também nas referências: um aparelho atrasado pode mandar cartas que ainda apontam para o `id` perdedor.

**Linhas que se juntam:** mover, trocar edição, marcar proxy ou importar uma lista com outra edição pode juntar duas linhas do mesmo aparelho. A que some não é "apagada pelo usuário": ela guarda em `merged_into` o `id` da que ficou, e conserva a própria quantidade. A subida trata isso como operação, não como soma: a diferença da linha que ficou vai sem as cópias recebidas, e o servidor soma a quantidade que a outra tem lá, uma vez só. Junção repetida por outro aparelho não soma de novo. Mudança de quantidade que chega atrasada para a linha juntada vai para a que ficou.

**Mover parte das cópias** (corrigido em 25/12/2026). Tirar 2 de 3 cópias da Caixa A e pôr na B muda duas linhas, e o estado final não diz que uma mudança depende da outra. Dois aparelhos sem rede que movessem 2 das mesmas 3 para lugares diferentes acabariam com 4: a origem para em zero, e cada destino soma 2. Por isso a transferência sobe como operação:

- Ela tem `id` criado no aparelho, linha de origem, linha de destino, quantidade e a ordem em que foi feita, e é gravada na mesma transação que muda as duas linhas. Só existe enquanto não sobe. Linha de origem que nunca subiu não precisa dela: para o servidor, as duas são novas.
- A origem é a linha, pelo `id`, e não o local. Se a linha inteira foi para outro local, ou se juntou a outra, a transferência a segue (`merged_into` e os `id` trocados da chave natural).
- A diferença de quantidade de cada linha sobe sem as cópias que ela deu ou recebeu por transferência ainda não enviada.
- Em cada lote, o servidor aplica primeiro o que soma, depois as transferências, na ordem, e por fim o que diminui. Cada transferência leva **o menor valor entre o pedido e o que a origem tem naquele momento**, e o destino recebe só isso. Uma transferência nunca cria cópia.
- O servidor guarda o `id` das já aplicadas e quantas cópias foram de fato: repetida, em outro lote, devolve o mesmo resultado sem mover de novo.
- Se foi menos que o pedido, o aparelho mostra: "Só 1 das 2 cópias foi para a Caixa C: as outras já tinham saído da Caixa A em outro aparelho". Se não foi nenhuma, a linha de destino criada para ela some.
- Desfazer uma transferência que ainda não subiu apaga a operação, em vez de gravar a contrária.

No exemplo, chega primeiro a que vai para a B: A fica com 1, B com 2. A segunda leva a que restou: A com 0, B com 2, C com 1. São 3, como antes.

Mover a linha inteira continua sendo mudança de um campo. Nos dois aparelhos, vale o último lugar, sem dobrar. Dividir uma linha de outro jeito (parte para outra edição, condição ou zona) não existe hoje; se vier a existir, é transferência também.
**Quantidade que chega a zero** no servidor apaga a linha. No servidor a coluna é `bigint`.

**Versões diferentes do programa:** o servidor guarda a versão do formato dos dados. Aparelho com programa mais antigo que ela para de sincronizar e pede atualização, em vez de receber um código que não conhece.
**Primeira entrada na conta:** a soma não vale, porque o aparelho e a conta podem ter a mesma coleção e tudo dobraria. O usuário escolhe entre ficar com a conta, ficar com o aparelho ou juntar pela maior quantidade, com as contagens dos dois lados na tela e uma cópia do banco local antes.

**Limpeza:** `deleted_at` vive 180 dias. Aparelho parado há mais tempo que isso sobe o que tem pendente e baixa a conta inteira de novo.

**Acesso:** RLS em todas as tabelas, com `user_id = auth.uid()` em leitura e gravação, e teste com duas contas.

**Ficam fora:** índice de cartas, preços, imagens e preferências do aparelho (câmera, idioma da leitura).

## Prova 5

Um caso para cada linha da tabela de conflito, com o resultado escrito antes. Mais: relógio adiantado em um dia, queda no meio da subida, lote repetido, transação lenta durante uma descida, filho que aponta para o `id` perdedor, a mesma junção feita nos dois aparelhos, quantidade mudada num aparelho enquanto o outro junta a linha, e a primeira entrada com a mesma coleção nos dois lados.

Para as transferências, sempre conferindo que o total não aumenta: duas de 2 cópias saindo das mesmas 3; a mesma repetida em outro lote; uma cópia somada na origem antes de mover, e uma tirada do destino depois; duas em cadeia, da A para a B e da B para a C; a origem inteira levada para outro local, juntada a outra linha ou apagada no outro aparelho; e a desfeita antes de subir. Além dos casos escritos, sequências sorteadas em dois aparelhos: o total final é o inicial, mais o que se somou, menos o que se tirou.

## Descartado

- **Última escrita vence pela hora do aparelho:** depende de relógio certo.
- **Descida por `updated_at` com folga:** a folga seria um número sem justificativa, e uma transação mais lenta que ela perderia linha.
- **Só as diferenças de quantidade para mover:** cria cópias, como no exemplo acima.
- **Estrutura de dados de mesclagem automática (CRDT):** peso e complexidade sem ganho para uma pessoa com poucos aparelhos.
