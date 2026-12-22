# 0006 · Sincronização

Data: 22/12/2026. Estado: proposta, sujeita à prova 5 (ADR 0005).

## Contexto

Os dados passam a ser locais no site e no aplicativo, e o Supabase vira o ponto de encontro. O desenho anterior desempatava pela hora do aparelho. Relógio de celular erra: uma edição velha com a hora adiantada apagaria uma nova.

## Proposta

- Toda tabela do usuário tem `id uuid` criado no aparelho, `updated_at` e `deleted_at`. Apagar é marcar `deleted_at`.
- `updated_at` é carimbado só pelo servidor, por gatilho. A hora do aparelho não decide nada.
- No aparelho, cada linha guarda o `updated_at` do servidor que ela conhece e quais campos mudaram desde então. É isso que diz o que falta subir.
- A subida manda essa versão conhecida. Se a do servidor for outra, houve conflito:
  - campos diferentes: valem as duas mudanças;
  - o mesmo campo: vale a que chegou por último ao servidor;
  - editar contra apagar: a linha volta, com a edição. Perder dado é pior que apagar de novo.
- A descida pede as linhas a partir do último `updated_at` visto, com uma folga para trás, porque uma transação lenta pode gravar uma hora anterior à já lida. Aplicar a mesma linha duas vezes não muda nada.
- `deleted_at` vive 180 dias. Aparelho parado há mais tempo que isso baixa a conta inteira de novo, depois de subir o que tem pendente.
- RLS em todas as tabelas, com `user_id = auth.uid()` em leitura e gravação, e teste com duas contas.
- Ficam fora: índice de cartas, preços, imagens e preferências do aparelho (câmera, idioma da leitura).

## Prova 5

Casos com o resultado escrito antes: mesmo deck editado nos dois lados sem rede; mesmo campo nos dois; editar contra apagar; relógio adiantado em um dia; queda no meio da subida; subida repetida.

## Descartado

- **Última escrita vence pela hora do aparelho:** depende de relógio certo.
- **Estrutura de dados de mesclagem automática (CRDT):** peso e complexidade sem ganho para uma pessoa com poucos aparelhos.
