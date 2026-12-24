-- Esquema 6: a cor da carta de duas faces é a da frente. Só dados: nenhuma tabela muda.

-- As fichas gravadas até aqui somam as cores das duas faces, e só a da frente vale fora do
-- campo. Saem as que não estão no custo da frente, a parte antes de " // ". Medido no Scryfall
-- em 24/12/2026: são 492 cartas nestes dois leiautes, 77 com a soma errada, e a conta acerta
-- todas. Não serve para as que vierem depois: uma frente pode ter cor sem ter custo.
--
-- Limite: `mana_cost` só junta as faces que têm custo. Numa frente sem custo com verso que tem,
-- o que está antes de " // " é o custo do verso, e a cor dele ficaria. Nenhuma carta é assim
-- hoje.
WITH fronts AS (
  SELECT id, substr(mana_cost, 1, instr(mana_cost || ' // ', ' // ') - 1) AS cost
  FROM printings
  WHERE layout IN ('transform', 'modal_dfc')
)
UPDATE printings SET colors =
  iif(instr(colors, 'W') AND instr(cost, 'W'), 'W', '') ||
  iif(instr(colors, 'U') AND instr(cost, 'U'), 'U', '') ||
  iif(instr(colors, 'B') AND instr(cost, 'B'), 'B', '') ||
  iif(instr(colors, 'R') AND instr(cost, 'R'), 'R', '') ||
  iif(instr(colors, 'G') AND instr(cost, 'G'), 'G', '')
FROM fronts
-- Sobra alguma cor depois de tirar as do custo?
WHERE fronts.id = printings.id AND ltrim(colors, cost) <> '';
