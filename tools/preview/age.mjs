// Avisa quando um índice publicado está velho. O que está no ar só muda quando algo entra no
// main, então um índice novo pode esperar. Só avisa: rede fora do ar não é defeito dele.
//
//   node tools/preview/age.mjs <endereço do site>
import { NAMES, PRINTS, warnIfOld } from './indexes.mjs';

const site = process.argv[2];
for (const index of [NAMES, PRINTS]) {
  try {
    const headers = { 'User-Agent': 'grimorio-preview-check' };
    const response = await fetch(new URL(index.manifest, site), { headers, signal: AbortSignal.timeout(20_000) });
    if (response.status === 404) {
      console.log(`::warning::O índice ${index.what} ainda não está publicado (${index.manifest})`);
      continue;
    }
    if (!response.ok) throw new Error(`resposta ${response.status}`);
    const { updated_at: updatedAt } = await response.json();
    if (Number.isNaN(Date.parse(updatedAt))) throw new Error(`data ${updatedAt}`);
    console.log(`O índice ${index.what} publicado tem os dados de ${updatedAt.slice(0, 10)}`);
    warnIfOld(index, updatedAt, 'o site não é publicado desde então, ou a rodada semanal está falhando');
  } catch (error) {
    console.log(`::warning::Não deu para ver a idade do índice ${index.what} publicado: ${error.message}`);
  }
}
