// Os grupos do collection-race.mjs, repartidos entre as máquinas do trabalho "Mudanças da coleção".
// O roteiro não começa se um grupo dele não estiver aqui, ou estiver duas vezes. O
// collection-parts.test.mjs confere que o ci.yml roda todas as partes.

/** O nome dos sorteios, que não são um grupo de casos. */
export const DRAWS = 'sorteios';

export const PARTS = {
  adicionar: ['adicionar'],
  arquivos: ['importar', 'exportar', 'casos', 'nomes'],
  linhas: ['editar', 'locais', 'banco'],
  sorteios: [DRAWS, 'escrita', 'outros'],
};

/** Os grupos de uma parte. `groups` são todos os que o roteiro tem. */
export function groupsOf(part, groups) {
  const shared = Object.values(PARTS).flat().sort();
  const all = [...groups, DRAWS].sort();
  if (shared.join() !== all.join()) throw new Error(`os grupos do collection-parts.mjs não são os do roteiro:\n  lá: ${shared.join(', ')}\n  aqui: ${all.join(', ')}`);
  if (!Object.hasOwn(PARTS, part)) throw new Error(`não há a parte "${part}": ${Object.keys(PARTS).join(', ')}`);
  return PARTS[part];
}
