# 0009 · Baixar a conta antes de sincronizar

Data: 23/12/2026. Estado: aceita. Vale até a sincronização do ADR 0006 entrar.

## Contexto

Os decks e a coleção do site atual estão numa conta do Supabase. A sincronização completa (ADR 0006) pede mudança no banco da conta e a prova 5. Trazer os dados para cá não pede nada disso: a leitura usa só tabelas, com acesso por linha, e os `id` de lá já são únicos e não mudam.

## Decisão

**Só leitura.** O programa entra na conta, lê e sai. Não existe código de gravação na conta nesta fase, nem exposto nem escondido. Entrar cria uma sessão no servidor; é o único efeito lá.

**Dois crates, como no ADR 0002.** `grimorio-supabase` tem o cliente HTTP (configuração, sessão, consulta), sem conhecer o Grimório. `grimorio-sync` conhece as tabelas da conta e devolve linhas. A gravação aqui é do `grimorio-store`, numa transação só. A rede roda na página, como a do Scryfall, e não no worker do banco.

**De onde veio cada linha:** tabela local `account_rows`, com usuário da conta, tabela, `id` de lá, `id` daqui e os valores lidos. As colunas `rev` e `base` ficam vazias: elas querem dizer "versão vinda do servidor da sincronização", e preenchê-las faria a sincronização futura achar que a linha já subiu. É migração nova (ADR 0008).

Os valores são guardados em JSON, com os nomes das colunas da conta e sem as vazias. Esse texto é contrato gravado: mudar um nome exige migração, e um teste confere o texto exato de uma linha de cada tabela. Das anotações dos decks fica só a soma, que basta para dizer que mudaram.

**Leitura inteira ou nada.** Cada tabela é lida em páginas, pela chave, com a contagem exata. Só se grava depois de todas fecharem. Linha de outro usuário faz recusar tudo. Acesso negado volta como lista vazia, sem erro: conta vazia nunca é tratada como "apagou tudo", nem como primeira vez feita: a coleção só conta como vinda se veio alguma carta dela, e os decks que entraram sem carta nenhuma ainda podem recebê-las.

**Primeira vez:** com o banco daqui vazio, entra direto. Havendo decks ou coleção, nada é gravado sem confirmação, com a mesma trava da importação de backup: o usuário vê a comparação e escolhe tudo, só os decks ou só a coleção.

**Baixar de novo:**

| Na conta, desde a última vez | Aqui |
|---|---|
| deck que nunca veio | entra inteiro |
| cartas de um deck que veio sem nenhuma e continua vazio aqui | entram nele |
| qualquer outra mudança em deck, carta ou coleção | não muda nada, e o resumo diz o que mudou lá |

Mesclar mudanças dos dois lados é trabalho da sincronização, com `rev`. Fazer aqui uma segunda versão das regras de conflito seria escrever e provar duas vezes a parte mais difícil.

**Sessão:** guardada com chave própria, sem dividir a do site atual, e sair vale só para este aparelho. A senha vai direto para o pedido: não é guardada, registrada nem passa pelo banco. Nenhuma mensagem de erro ou de depuração mostra senha, sessão ou corpo de resposta.

**Endereço e chave pública do projeto** entram na montagem, por variável, sem valor no código. Ficam nos `secrets` do GitHub, porque o log é público e mostraria um valor errado; a montagem os confere antes de compilar, e o que foi montado é conferido depois. PR de outro repositório não os recebe. Sem eles o programa monta, e a tela da conta não aparece. No aplicativo, a política de segurança ganha só esse endereço, no mesmo passo.

## O que vem estragado de lá

O site atual tem defeitos que juntam linhas ou trocam cópia real por proxy na conta. Baixar traz o que está gravado. A tela diz "como está na conta".

## Descartado

- **Botão de exportar no site atual:** muda o programa em uso para fazer o que a leitura já faz.
- **Migrar os `id` da conta para uuid agora:** só a subida precisa.
- **Mesclar por diferença ao baixar de novo:** ver acima.
- **Um crate só para rede e conta:** o cliente HTTP serve à sincronização inteira e se testa sozinho.
