// Os arquivos de cartas publicados ao lado do site (CONTRACTS.md).
import { readFileSync } from 'node:fs';

// O programa e o arquivo de formatos diferentes não se encontram: vale o do programa.
const source = readFileSync(new URL('../../crates/grimorio-index/src/prints.rs', import.meta.url), 'utf8');
const printsFormat = Number(/^pub const PRINTS_FORMAT: u32 = (\d+);$/m.exec(source)?.[1]);
if (!printsFormat) throw new Error('não achei o PRINTS_FORMAT em prints.rs');

const index = (what, prefix, format, oldDays) => ({ what, prefix, format, oldDays, manifest: `${prefix}-${format}.json` });
// Com 30 dias, o aparelho já recebe o de nomes velho.
export const NAMES = index('de nomes', 'cartas', 1, 30);
// O aplicativo só confia no de impressões por 14 dias: o aviso vem antes.
export const PRINTS = index('de impressões', 'impressoes', printsFormat, 10);

/** Avisa se os dados passaram da idade. */
export function warnIfOld({ what, oldDays }, updatedAt, reason) {
  const days = Math.floor((Date.now() - Date.parse(updatedAt)) / 86_400_000);
  if (days > oldDays) console.log(`::warning::O índice ${what} tem ${days} dias: ${reason}`);
}
