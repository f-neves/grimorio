# 0007 · Quando duas linhas são a mesma carta

Data: 22/12/2026. Estado: aceita.

## Contexto

Hoje há três respostas: no deck, nome exibido e zona; na coleção, nome em inglês, set, número, acabamento e local; entre os dois, só o nome em inglês. Daí saem perdas: uma cópia HP vira NM, um proxy transforma as cópias reais em proxy, e adicionar uma carta tira o comandante da zona dele.

## Decisão

| Onde | É a mesma linha quando coincidem |
|---|---|
| Coleção | impressão, acabamento, condição, proxy, local e marca de troca |
| Deck | deck, zona, impressão, acabamento e proxy |
| Coleção contra deck, e limite de cópias | a carta, em qualquer impressão |

- **Impressão** é o id do Scryfall, que já separa set, número e idioma. **Carta** é o `oracle_id`; nas impressões reversíveis (`reversible_card`), que só o trazem nas faces, o da primeira face.
- Carta ainda sem edição definida é identificada pelo nome normalizado, até ganhar uma impressão.
- O nome nunca junta duas cartas com `oracle_id` diferentes. A carta sem edição pertence a uma só, pelo nome inteiro (exibido, inglês ou impresso) ou, sem ele, pelo nome de uma face. Se servir a mais de uma, fica à parte. Contam todas as cartas que o aparelho conhece, não só as do deck: uma pendente a mais é aceitável, perder cópia não. Nome inteiro que só as impressões guardadas conhecem empata com a face de outra carta; ganha dela se uma linha do deck ou da lista o exibe, ou se é o nome em inglês.
- Lista sem edição não troca as edições nem os acabamentos que o deck já tem: só o que faltar escolhe edição.
- Adicionar o que já existe soma na mesma linha. Diferença em qualquer campo da tabela cria outra linha.
- Proxy nunca altera cópia real, nem o contrário. Não há mais opção de "proxy repetido".
- Adicionar nunca tira a carta de outra zona. Mover é uma ação à parte.
- Importar uma lista num deck muda só as cartas que ela cita, zona por zona. A quantidade da lista é o total da carta na zona: ficam primeiro as cópias reais, que passam para a edição da lista, depois as proxies que já existem, na edição delas, e só o que faltar entra como cópia real nova. Se a lista marca proxy numa carta, as linhas dela naquela zona ficam iguais às da lista.
- O limite de cópias do formato soma todas as linhas da mesma carta nas zonas que contam.
- Mudar edição, condição, proxy, zona ou local pode fazer a linha coincidir com outra: as duas se juntam, com as quantidades somadas, só se todos os campos da tabela coincidirem.

## Migração

O banco atual não guarda o que já foi misturado: condição e proxy vêm como estão. As linhas passam para a identidade nova sem mudar quantidade, e o total por carta tem de ser igual antes e depois.

## Marca de troca (22/12/2026)

A marca de troca faz parte da identidade da linha da coleção: cópia marcada não se junta a cópia sem marca. Juntar as duas marcaria para troca cartas que o usuário não ofereceu, e desfazer uma mudança não voltaria ao que era. A chave única do servidor (ADR 0006) segue esta tabela, então também leva a marca.

## Carta somada sem edição pedida (23/12/2026)

Quem soma uma carta ao deck só pelo nome não escolheu edição. A cópia vai para a linha que o deck já tem da mesma carta, na mesma zona, com o mesmo acabamento e a mesma marca de proxy, seja qual for a impressão. Havendo mais de uma, vai para a de mais cópias e, no empate, para a primeira. A edição sugerida só vira linha nova quando não há nenhuma. É a única soma que não olha a impressão: edição pedida, ou vista e aceita na tela, segue a tabela.
