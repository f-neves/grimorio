// Entradas das referências. Nomes e listas são inventados ou só nomes de carta.
//
// `saida` é sempre a do TypeScript. O que o Rust faz diferente de propósito vem
// marcado, com o resultado escrito à mão:
// - `mudanca` diz o que mudou, e `esperado` é a saída nova;
// - `edicoes` traz edição e número de cada carta da lista, que o TypeScript joga
//   fora, ou null;
// - `acabamentos` traz o de cada carta da lista, se alguma tem marca;
// - `avisos` é o que a tela deve mostrar, que o TypeScript não tem;
// - `fora` são as linhas do CSV que não entram, pelo número no arquivo, e a tela mostra.

const one = (entradas) => entradas.map((entrada) => ({ entrada }));
/** Marca, entre as entradas de texto, as que mudaram de propósito. */
const changed = (inputs, mudanca, esperados) => {
  const marked = inputs.map((c) =>
    typeof c.entrada === 'string' && c.entrada in esperados ? { ...c, mudanca, esperado: esperados[c.entrada] } : c,
  );
  const found = marked.filter((c) => c.mudanca).length;
  if (found !== Object.keys(esperados).length) throw new Error(`mudança sem entrada: ${mudanca}`);
  return marked;
};
const call = (fn) => (m, args) => m[fn](...args);

const names = [
  'Relâmpago', 'relampago', '  Sol   Ring ', 'SOL RING', "Urza's Saga", 'Urza\u2019s Saga', 'Æther Vial', 'Aether Vial',
  'Jötun Grunt', 'Lim-Dûl\u2019s Vault', 'Márton Stromgald', 'Khabál Ghoul', 'Dandân', 'Déjà Vu', 'Séance', 'Ação',
  'Fire // Ice', 'Fire\t//\nIce', '\u00a0Ilha\u00a0', '\u3000Ilha\u3000', '\ufeffIlha', 'Ilha\u0085', 'I\u0307stanbul', 'İstanbul',
  'STRASSE', 'Straße', 'ΟΔΟΣ', 'ガイア', 'が', '稲妻', '번개', 'Молния', 'Ångström', 'A\u030angstro\u0308m', 'a\u0315b', 'ﬁre',
  '+2 Mace', '_____', '', '   ', 'Ọ̀ṣun', 'Ｆｕｌｌ',
];

const types = [
  'Creature \u2014 Goblin', 'Legendary Creature \u2014 Elf', 'Artifact Creature \u2014 Golem', 'Enchantment Creature \u2014 God',
  'Land Creature \u2014 Forest Dryad', 'Legendary Planeswalker \u2014 Jace', 'Battle \u2014 Siege', 'Instant', 'Sorcery', 'Artifact',
  'Artifact \u2014 Equipment', 'Artifact Land', 'Enchantment', 'Enchantment \u2014 Aura', 'Land', 'Basic Land \u2014 Island',
  'Basic Snow Land \u2014 Forest', 'BASIC LAND', 'basic', 'Tribal Instant \u2014 Goblin', 'Sorcery // Land', 'Creature // Instant',
  'Conspiracy', 'Plane \u2014 Dominaria', 'Criatura \u2014 Goblin', 'Island', '', null,
];

const formats = [
  'commander', 'Commander', 'COMMANDER', 'Duel Commander', 'Pauper EDH', 'pdh', 'Standard Brawl', 'brawl', 'Oathbreaker',
  'Canadian Highlander', 'canlander', 'singleton', 'commanders', 'precommander', 'commander-1v1', 'commander_1v1', 'édh', 'edhé',
  'standard', 'Pioneer', 'modern', 'Legacy', 'vintage', 'Pauper', 'penny', 'Penny Dreadful', 'historic', 'Historic Brawl',
  'alchemy', 'explorer', 'timeless', 'premodern', 'frontier', 'block', 'extended', 'limited', 'draft', 'sealed', 'Cube', 'casual',
  'Casual Commander', 'freeform', 'any', 'company', 'future', 'gladiator', 'oldschool', 'predh', 'Padrão', 'modern\u0131', 'moder\u006e',
  'bloc\u212a', '', ' ', null,
];

const landNames = [
  'Plains', 'Island', 'Swamp', 'Mountain', 'Forest', 'Wastes', 'Planície', 'Ilha', 'Pântano', 'Montanha', 'Floresta',
  'Terra Devastada', 'Snow-Covered Island', 'Ilha Nevada', 'FOREST', 'Island Sanctuary', 'Mountain Goat', 'Karplusan Forest',
  'Islands', 'Forest_1', 'Forest1', 'Forestry', 'Terra  Devastada', 'Sol Ring', '', null, 'Ermo', 'Ermos Nevados', 'Planície Nevada', 'Pântano da Neve', 'Snow-Covered Wastes',
  '  snow-covered   FOREST ', 'Snow-Covered',
];

const anyNumber = [
  'Relentless Rats', 'relentless rats', 'Rat Colony', 'Shadowborn Apostle', 'Persistent Petitioners', "Dragon's Approach",
  'Dragon\u2019s Approach', 'Slime Against Humanity', 'Templar Knight', 'Seven Dwarves', 'Nazgûl', 'Nazgul', 'NAZGÛL',
  'Hare Apparent', "Cid, Timeless Artificer", 'Tempest Hawk', "Sphinx's Approach", 'Sol Ring', 'Relentless Rats // Rat Colony', '稲妻', '', null,
];

const colorSelections = [[], ['W'], ['R', 'G'], ['W', 'U', 'B', 'R', 'G'], ['C'], ['C', 'R'], ['X']];
const colorCards = [[], ['W'], ['R'], ['R', 'G'], ['G', 'R'], ['W', 'U', 'B', 'R', 'G'], ['R', 'R'], ['C'], ['X', 'R']];

const card = (id, extra = {}) => ({
  name: id, english_name: null, scryfall_id: null, colors: null, type_line: null, mana_value: null, quantity: 1, set_code: null,
  added_at: 0, ...extra,
});
const deck = [
  card('Relâmpago', { colors: 'R', type_line: 'Instant', mana_value: 1, quantity: 4, set_code: 'm11', added_at: 50, price: 12.5 }),
  card('Relampago', { colors: 'R', type_line: 'Instant', mana_value: 1, quantity: 4, set_code: 'M11', added_at: 50, price: 12.5 }),
  card('Sol Ring', { colors: '', type_line: 'Artifact', mana_value: 1, quantity: 1, set_code: '2xm', added_at: 10, price: 8 }),
  card('Ilha', { colors: '', type_line: 'Basic Land \u2014 Island', mana_value: 0, quantity: 20, set_code: 'one', added_at: 20, price: 0.25 }),
  card('Contramágica', { colors: 'U', type_line: 'Instant', mana_value: 2, quantity: 3, set_code: 'dmr', added_at: 30, price: 5 }),
  card('Raio e Hélice', { colors: 'RW', type_line: 'Instant', mana_value: 2, quantity: 3, set_code: 'mma', added_at: 90, price: 5 }),
  card('Coalizão', { colors: 'WU', type_line: 'Creature', mana_value: 2, quantity: 2, set_code: 'inv', added_at: 80 }),
  card('Meia Carta', { colors: 'W', type_line: 'Creature', mana_value: 0.5, quantity: 1, set_code: 'unh', added_at: 70, price: 1 }),
  card('pendente', { quantity: 2, added_at: 100 }),
  card('Pendente', { quantity: 2, added_at: 100, set_code: '' }),
  card('Cor Estranha', { colors: 'C', type_line: 'Creature', mana_value: 10, set_code: 'ogw', added_at: 5 }),
  card('Caverna', { colors: null, type_line: 'Land', mana_value: null, set_code: 'lea', added_at: 1, price: 400 }),
  card('Elfo', { colors: 'G', type_line: 'Creature \u2014 Elf', mana_value: 1, quantity: 4, set_code: 'lea', added_at: 60, price: 0 }),
  card('Zumbi', { colors: 'B', type_line: 'Creature \u2014 Zombie', mana_value: 1, quantity: 4, set_code: '3ed', added_at: 60, price: 0 }),
];
const modes = ['date-desc', 'date-asc', 'name', 'color', 'cmc', 'price', 'qty', 'set'];
/** Decisão do autor: sem preço em dólar, não há por que ordenar. O valor gravado cai na ordem padrão. */
const noPrice = 'não se ordena por preço';

/** Nomes para a ordem alfabética: pares que diferem em acento, caixa, espaço e pontuação. */
const collation = [
  // A mesma letra com cada acento.
  ...'\u0301\u0300\u0306\u0302\u030c\u030a\u0308\u030b\u0303\u0307\u0338\u0327\u0328\u0304\u0315\u0309\u031b\u0323'.split('').map((mark) => `o${mark}`),
  ...names.filter((n) => !/[\u0370-\uffff]/.test(n)),
  'a', 'A', 'á', 'Á', 'à', 'â', 'ã', 'ä', 'å', 'ab', 'Ab', 'aB', 'AB', 'áb', 'aá', 'áa', 'b', 'B', 'c', 'ç', 'Ç', 'd', 'e', 'é', 'ê', 'è',
  'n', 'ñ', 'o', 'ô', 'õ', 'ö', 'ø', 'ou', 'u', 'ü', 'ú', 'z', 'Z', 'ae', 'æ', 'Ae', 'AE', 'Æ', 'aeb', 'æb', 'œ', 'oe', 'ss', 'ß', 'st',
  'a b', 'a-b', 'a, b', "a'b", 'a\u2019b', 'a.b', 'a/b', 'a//b', 'a:b', 'a!', 'a?', 'a&b', 'a+b', 'a"b', 'a(b)', 'a_b', 'a1', 'a10', 'a2', 'a9',
  '1', '10', '2', '20', '1996', '+2', '-1', '_', '__', '~', '(a)', '"a"', '#1', '%', '$', '*', '@', '[a]', '{a}', '\\', '^', '`', '=', '<', '>', '|', ';',
  'cote', 'coté', 'côte', 'côté', 'Cote', 'Côté', 'resume', 'résumé', 'Resume', 'resumé', 'resumes', 'co-op', 'coop', 'CO-OP', 'co op',
  'Fogo', 'Fogo // Gelo', 'Fogo Fátuo', 'Fogo-fátuo', 'Fogueira', 'B.F.M.', 'BFM', 'Ach! Hans, Run!', 'Who/What/When/Where/Why',
  'Kongming, "Sleeping Dragon"', 'Pang Tong, "Young Phoenix"', 'Erase', "Erase (Not the Urza's Legacy One)", 'R&D\u2019s Secret Lair',
  '1 a', '1a', '1\u00bd', '\u00bd', '\u00e6ther', 'aether', 'Aetherling', 'Ætherling', 'el-hajjâj', 'El-Hajjâj', 'el hajjaj', 'Lim-D\u00fbl', 'Lim Dul', 'Limdul',
];

const list = (texto, edicoes, marks) => ({ entrada: [texto], ...(edicoes ? { edicoes } : {}), ...marks });
/** Avisos: [linha, tipo]. */
const warn = (...avisos) => ({ avisos });
const noQuantity = (...lines) => warn(...lines.map((l) => [l, 'MissingQuantity']));
/** Cartas esperadas: [quantidade, nome, zona]. */
const finishes = (...acabamentos) => ({ acabamentos });
const MOXFIELD_FINISHES = finishes('foil', 'nonfoil', 'etched', 'nonfoil', 'nonfoil', 'nonfoil');
const now = (mudanca, ...cards) => ({
  mudanca,
  esperado: cards.map(([quantity, name, zone = 'main']) => ({ quantity, name, zone })),
});

const MOXFIELD = `Commander
1 Atraxa, Praetors' Voice (2X2) 190 *F*

Deck
1 Sol Ring (CMM) 396
4 Relâmpago (M11) 149 *E*
1 Fire // Ice (MH2) 290
1 Swords to Plowshares (PLST) ICE-49

SIDEBOARD:
2 Pyroblast (ICE) 213
`;
const ARCHIDEKT = `1x Sol Ring (cmm) 396 [Ramp]
1x Atraxa, Praetors' Voice (2x2) 190 [Commander{top}]
1x Cultivate (cmm) 281 *F* [Ramp]
1x Negate (m20) 69 [Maybeboard{noDeck}{noPrice},Counter]
1x Forest (one) 276 [Land] ^Have,#37d67a^
`;
const ARENA = `About
Name Baralho Inventado

Commander
1 Atraxa, Praetors' Voice (2X2) 190

Companion
1 Lurrus of the Dream-Den (IKO) 226

Deck
4 Lightning Bolt (STA) 42
20 Mountain (NEO) 290

Sideboard
2 Duress (STA) 29
`;
const editions = {
  moxfield: [['2X2', '190'], ['CMM', '396'], ['M11', '149'], ['MH2', '290'], ['PLST', 'ICE-49'], ['ICE', '213']],
  arena: [['2X2', '190'], ['IKO', '226'], ['STA', '42'], ['NEO', '290'], ['STA', '29']],
};

const CSV_HEADER = 'Name,Set code,Collector number,Foil,Quantity,Condition,Scryfall ID,Proxy';

const row = (name, quantity = 1, extra = {}) => ({
  name, setCode: null, collectorNumber: null, finish: 'nonfoil', quantity, condition: 'NM', scryfallId: null, proxy: false, ...extra,
});
const conditions = (codes) => codes.map((condition, i) => row('ABCDEFGHIJ'[i], 1, { condition }));
const loose = [row('Opt', 3), row('Elfo', 2), row('Ilha')];
/** O que muda no CSV: começo do arquivo, motivo, linhas novas, avisos e linhas fora. */
const CSV_CHANGES = [
  ['Count,Tradelist', 'condição por extenso', [
    row("Atraxa, Praetors' Voice", 2, { setCode: '2x2', collectorNumber: '190', finish: 'foil' }),
    row('Opt', 1, { setCode: 'dmr', collectorNumber: '60', condition: 'SP' }),
    row('Elf', 1, { setCode: 'cmm', collectorNumber: '1', finish: 'etched', condition: 'HP' }),
  ]],
  ['Name,Set code,Set name', 'condição por extenso', [
    row('Opt', 3, { setCode: 'DMR', collectorNumber: '60', scryfallId: 'abc' }),
    row('Elfo', 1, { setCode: 'CMM', collectorNumber: '1', finish: 'etched', scryfallId: 'def', condition: 'SP' }),
  ]],
  ['card name;', 'ponto e vírgula', [row('Opt', 2)]],
  ['Name,Quantity\n"Nome em', 'quebra de linha entre aspas', [row('Nome em\nduas linhas')]],
  ['Name,Cond\n', 'LP é SP', conditions(['NM', 'SP', 'MP', 'HP', 'DMG', 'SP', 'NM', 'SP'])],
  ['Name,Condition\n', 'condição por extenso', conditions(['NM', 'NM', 'NM', 'SP', 'DMG', 'MP', 'HP', 'NM', 'DMG', 'SP']),
    [[0, 'Good'], [1, 'Played']]],
  ['Nome;Name', 'ponto e vírgula', [row('Kongming; o Dragão', 2), row('Opt')]],
  ['Quantity\tName', 'tabulação', [row('Opt, a Carta', 2, { condition: 'SP' })]],
  ['Name,Notes,Quantity\r\n', 'quebra de linha entre aspas', [row('Opt', 3), row('Elfo', 2)]],
  ['Name,Quantity\nOpt,5', 'acima de 32 bits, a linha não entra', [], [], [2]],
  ['Quantity,Name\n3,Opt', 'quantidade ilegível, a linha não entra', [
    row('Opt', 3), row('Elfo'), row('Floresta', 3), row('Planície', 4), row('Anjo', 5),
  ], [], [4, 5, 7, 9, 10]],
  ['Name,Quantity,Foil\nOpt', 'linha sem nome, ou sem chegar à quantidade, não entra', [
    row('Elfo', 2), row('Ilha', 1, { finish: 'foil' }),
  ], [], [2, 5, 6]],
  ['Carta,Quantidade', 'títulos em português', [row('Opt')]],
  ['Name,Quantity\n"Kongming', 'aspa só abre no começo da célula', [
    row('Kongming, "Sleeping Dragon"'), row('Meio"aspas"meio', 3), row('Depois sobra', 4),
  ], [], [3]],
  ['Name,Notes,Quantity\nOpt,regua', 'aspa só abre no começo da célula', loose],
  ['Name;Notes', 'aspa só abre no começo da célula', loose],
  ['Name\tNotes', 'aspa só abre no começo da célula', loose],
  ['Name,Cond\r\n', 'condição com o acabamento junto', [
    row('A', 1, { condition: 'SP', finish: 'foil' }), row('B'), row('C', 1, { finish: 'foil' }), row('D', 1, { finish: 'foil' }),
  ], [[3, 'Foil']]],
  ['Name,Finish,Condition', 'condição com o acabamento junto', [
    row('A', 1, { finish: 'foil' }), row('B'), row('C', 1, { condition: 'SP', finish: 'etched' }), row('D'), row('E', 1, { finish: 'foil' }),
  ], [[4, 'Good Foil']]],
  ['Name,Notes,Quantity\nOpt,"a', 'espaço depois da aspa que fecha', loose.filter((r) => r.name !== 'Elfo'), [], [4]],
  ['"sep=;"\n', 'linha sep=', [row('Opt', 2)]],
  ['sep=, ', 'linha sep=', [row('Opt', 2)]],
  ['sep=,,', 'linha sep=', [row('Opt', 2)]],
  ['"sep=;",', 'linha sep=', [row('Opt', 2)]],
  ['sep=\t', 'linha sep=', [row('Opt', 2)]],
  ['sep=,\n', 'linha sep=', [row('Opt', 2)]],
  ['\ufeffSEP=;', 'linha sep=', [row('Opt', 2)]],
  ['sep=|', 'linha sep=', [row('Opt', 2)]],
];
const csvCases = (texts) => {
  const used = new Set();
  const inputs = texts.map((entrada) => {
    const change = CSV_CHANGES.find(([start]) => entrada.startsWith(start));
    if (!change) return { entrada };
    used.add(change);
    const [, mudanca, esperado, avisos, fora] = change;
    return { entrada, mudanca, esperado, ...(avisos?.length ? { avisos } : {}), ...(fora ? { fora } : {}) };
  });
  if (used.size !== CSV_CHANGES.length) throw new Error('mudança de CSV sem entrada');
  return inputs;
};

/** Elementos de uma tela, de fora para dentro. */
const elements = (node) =>
  Array.isArray(node)
    ? node.flatMap(elements)
    : node && typeof node === 'object' && node.props
      ? [node, ...elements(node.props.children)]
      : [];
const texts = (node) => elements(node).map((e) => e.props.children).filter((c) => typeof c === 'string' || typeof c === 'number').map(String);
const costs = [null, -1, 0, 0.49, 0.5, 1, 1.5, 2.5, 3, 9.4, 9.5, 10, 11, 1000000];
const costly = (mana_value, quantity = 1, type_line = 'Creature') => ({ name: 'x', type_line, mana_value, quantity });
const land = costly(0, 17, 'Basic Land');
const deckNumbers = [
  [], [land], [costly(null, 4)], [costly(0, 2)], [costly(1, 4)], [land, costly(1, 4), costly(2, 8), costly(4, 3)],
  [costly(0, 1), costly(0.5, 1), costly(7, 1)], [costly(9, 2)], [costly(10, 2), costly(3, 1)], [costly(15, 1), costly(16, 2)],
  [costly(0, 1, 'Land Creature'), costly(3, 4), costly(null, 2), land],
];

export const cases = {
  ManaCurve: {
    manaBucket: { run: (m, c) => m.manaBucket(c), inputs: one([...costs.map((c) => costly(c)), land]) },
    // Saída: as cópias e o rótulo de cada coluna.
    default: {
      run: (m, cards) => elements(m.default({ cards })).filter((e) => e.key != null).map(texts),
      inputs: one(deckNumbers),
    },
  },
  DeckStats: {
    // Saída: terrenos e custo médio, como a tela os escreve.
    default: {
      run: (m, cards) => elements(m.default({ cards })).map((e) => e.props.value).filter((v) => v !== undefined),
      inputs: one(deckNumbers),
    },
  },

  textNormalize: { normalizeName: { run: (m, s) => m.normalizeName(s), inputs: one(names) } },

  cardMeta: {
    typeGroup: { run: (m, type_line) => m.typeGroup({ type_line }), inputs: one(types) },
    groupLabel: {
      run: (m, g) => m.groupLabel(g),
      inputs: one(['Creature', 'Planeswalker', 'Battle', 'Instant', 'Sorcery', 'Artifact', 'Enchantment', 'Land', 'Outros']),
    },
    isLand: {
      run: (m, type_line) => m.isLand({ type_line }),
      inputs: changed(one(types), 'vale a face da frente', { 'Sorcery // Land': false }),
    },
    isBasicByTypeLine: { run: (m, t) => m.isBasicByTypeLine(t), inputs: one(types) },
    isBasicLandName: {
      run: (m, n) => m.isBasicLandName(n),
      // 'Terra Devastada' é o nome de Scorched Earth. Wastes é 'Ermo'.
      inputs: changed(one(landNames), 'terreno básico só pelo nome exato', {
        'Terra Devastada': false, 'Island Sanctuary': false, 'Mountain Goat': false,
        'Karplusan Forest': false, Ermo: true, 'Ermos Nevados': true,
      }),
    },
    isSidewaysCard: {
      run: call('isSidewaysCard'),
      inputs: one([
        ['split', 'Instant // Instant'], ['flip', null], ['planar', 'Plane'], ['transform', 'Battle \u2014 Siege'], ['transform', 'Creature'],
        ['normal', null], ['Split', null], [null, 'BATTLE'], [null, null], ['', ''],
      ]),
    },
    isSingletonFormat: { run: (m, f) => m.isSingletonFormat(f), inputs: one(formats) },
    usesColorIdentity: { run: (m, f) => m.usesColorIdentity(f), inputs: one(formats) },
    cardColors: {
      run: (m, [colors, color_identity, useIdentity]) => m.cardColors({ colors, color_identity }, useIdentity),
      inputs: one([
        ['RG', 'RGW', false], ['RG', 'RGW', true], ['RG', null, true], ['', '', true], ['R', '', true], [null, null, false],
        ['GR', null, false], ['C', null, false], ['rg', null, false], ['R,G', null, false],
      ]),
    },
    colorMatches: {
      run: (m, [colors, sel, mode]) => m.colorMatches(colors, new Set(sel), mode),
      inputs: one(['subset', 'exact', 'contains'].flatMap((mode) => colorCards.flatMap((c) => colorSelections.map((s) => [c, s, mode])))),
    },
  },

  formatRules: {
    formatProfile: { run: (m, f) => m.formatProfile(f), inputs: one(formats) },
    anyNumberLimit: {
      run: (m, n) => m.anyNumberLimit(n),
      inputs: changed(one(anyNumber), 'cartas que faltavam na lista', {
        'Hare Apparent': 'sem limite', 'Cid, Timeless Artificer': 'sem limite', 'Tempest Hawk': 'sem limite',
        "Sphinx's Approach": 'sem limite',
      }),
    },
    copyLimit: {
      run: call('copyLimit'),
      inputs: one(
        ['commander', 'modern', 'draft', 'inventado', null].flatMap((f) =>
          ['Sol Ring', 'Relentless Rats', 'Seven Dwarves', 'Nazgûl', null].flatMap((n) => [[f, n, false], [f, n, true]]),
        ),
      ),
    },
  },

  cardSort: {
    colorRank: { run: (m, c) => m.colorRank(c), inputs: one(deck) },
    sortTitle: { run: (m, mode) => m.sortTitle(mode), inputs: changed(one(modes), noPrice, { price: null }) },
    // Saída: a posição de cada carta na lista original, já ordenada.
    ordena: {
      run: (m, [mode, cards]) => {
        const compare = m.cardComparator(mode, (c) => c.price ?? null);
        return cards.map((c, i) => ({ ...c, i })).sort(compare).map((c) => c.i);
      },
      inputs: [
        ...one(modes.filter((m) => m !== 'set' && m !== 'color').flatMap((mode) => [[mode, deck], [mode, [...deck].reverse()]])).map((c) =>
          c.entrada[0] === 'price' ? { ...c, mudanca: noPrice, esperado: null } : c,
        ),
        { entrada: ['color', deck], mudanca: 'cor desconhecida é incolor', esperado: [7, 4, 13, 1, 0, 12, 5, 6, 10, 8, 9, 2, 11, 3] },
        {
          entrada: ['color', [...deck].reverse()],
          mudanca: 'cor desconhecida é incolor',
          esperado: [6, 9, 0, 12, 13, 1, 8, 7, 3, 5, 4, 11, 2, 10],
        },
        { entrada: ['set', deck], mudanca: 'sem edição vai para o fim', esperado: [2, 13, 4, 6, 11, 12, 0, 1, 5, 10, 3, 7, 8, 9] },
        {
          entrada: ['set', [...deck].reverse()],
          mudanca: 'sem edição vai para o fim',
          esperado: [11, 0, 9, 7, 2, 1, 13, 12, 8, 3, 10, 6, 5, 4],
        },
      ],
    },
    // Saída: os nomes em ordem, com os que empatam no mesmo grupo.
    ordemAlfabetica: {
      run: (m, list) => {
        const compare = m.cardComparator('name');
        const groups = [];
        for (const name of [...new Set(list)].sort((a, b) => compare({ name: a }, { name: b }))) {
          const last = groups.at(-1);
          if (last && compare({ name: last[0] }, { name }) === 0) last.push(name);
          else groups.push([name]);
        }
        return groups;
      },
      inputs: one([collation]),
    },
  },

  deckImport: {
    parseDeckList: {
      run: (m, [text]) => m.parseDeckList(text),
      inputs: [
        list(MOXFIELD, editions.moxfield, MOXFIELD_FINISHES),
        list(MOXFIELD.replaceAll('\n', '\r\n'), editions.moxfield, MOXFIELD_FINISHES),
        list(
          ARCHIDEKT,
          [['cmm', '396'], ['2x2', '190'], ['cmm', '281'], ['m20', '69'], ['one', '276']],
          {
            ...now(
              'marcas do Archidekt em qualquer ordem, e zona pela categoria',
              [1, 'Sol Ring'], [1, "Atraxa, Praetors' Voice", 'commander'], [1, 'Cultivate'], [1, 'Negate', 'maybe'], [1, 'Forest'],
            ),
            ...finishes('nonfoil', 'nonfoil', 'foil', 'nonfoil', 'nonfoil'),
          },
        ),
        list(
          '1x Opt (dmr) 60 [Ideias{noDeck}{noPrice}]\n1x Negate (m20) 69 [Sideboard,Counter]\n1x Duress (sta) 29 [Removal,Sideboard]\n1 Ilha ^Have,#37d67a^ *F* [Land{top}]',
          [['dmr', '60'], ['m20', '69'], ['sta', '29'], null],
          {
            ...now('marcas do Archidekt em qualquer ordem, e zona pela categoria', [1, 'Opt', 'maybe'], [1, 'Negate', 'side'], [1, 'Duress'], [1, 'Ilha']),
            ...finishes('nonfoil', 'nonfoil', 'nonfoil', 'foil'),
          },
        ),
        list(
          '1 Army of Allah (ARN) 2†\n1 Carta (SLD) 681Φ\n1 Carta (PMPS08) a1_2007\n1 Carta (POR) 118†s',
          [['ARN', '2†'], ['SLD', '681Φ'], ['PMPS08', 'a1_2007'], ['POR', '118†s']],
          now('sinais no número de colecionador', [1, 'Army of Allah'], [1, 'Carta'], [1, 'Carta'], [1, 'Carta']),
        ),
        list('5000000000 Ilha', undefined, now('teto de 32 bits', [4294967295, 'Ilha'])),
        list(ARENA, editions.arena),
        list(ARENA.replaceAll('\n', '\r\n'), editions.arena),
        list('4 Sol Ring (2XM) 361', [['2XM', '361']]),
        list('4 Sol Ring (2XM)', [['2XM', null]]),
        list('4 Sol Ring (2XM) 361★', [['2XM', '361★']]),
        list('4 Sol Ring  ( 2XM ) 361'),
        list('4 Sol Ring (2XM) 361 *F* [Ramp]', [['2XM', '361']], { ...now('marcas em qualquer ordem', [4, 'Sol Ring']), ...finishes('foil') }),
        list('4 Sol Ring (2XM) 361 [Ramp] *F*', [['2XM', '361']], finishes('foil')),
        list('1 Carta *f*\n1 Carta *e*\n1 Carta *X*\n1 Carta', undefined, finishes('foil', 'etched', 'nonfoil', 'nonfoil')),
        list('Sol Ring (2XM) 361', [['2XM', '361']]),
        list("1 Erase (Not the Urza's Legacy One)"),
        list('1 Hazmat Suit (Used)', [['Used', null]]),
        list('1 Carta (Promocional)'),
        list('1 Carta (ABCDEF) 1\n1 Carta (ABCDEFG) 1', [['ABCDEF', '1'], null]),
        list('1 Carta (M)'),
        list('1 (M11) 149'),
        list('1 Carta (M11) 149 sobra'),
        list('1 Carta (M11) (M12) 3', [['M12', '3']]),
        list('Sol Ring\n4 Relâmpago\n4x Ilha\n4X Montanha\n4 x Floresta\n4xPântano\n  2   Ação  ', undefined, noQuantity(1, 6)),
        list('Comandante\nAtraxa\nCompanheiro\nLurrus\nReserva\n2 Duress\nConsiderando\n1 Opt\nLista\n1 Sol Ring', undefined, noQuantity(2, 4)),
        list('// Sideboard (15)\n1 Duress\n# Maybeboard: \n1 Opt\nDeck 60\n1 Sol Ring\nCommander：\n1 Atraxa'),
        list(
          'sb\n1 Duress\nSB: 1 Negate\nmainboard\n1 Opt',
          undefined,
          now('carta marcada com SB', [1, 'Duress', 'side'], [1, 'Negate', 'side'], [1, 'Opt']),
        ),
        list(
          '4 Opt\nSB: 1 Negate (M20) 69\nsb:2x Duress\n1 Ilha',
          [null, ['M20', '69'], null, null],
          now('carta marcada com SB', [4, 'Opt'], [1, 'Negate', 'side'], [2, 'Duress', 'side'], [1, 'Ilha']),
        ),
        list('# comentário\n// outro\n1 Opt\n#1 Duress\n//1 Negate'),
        list('About\nName Lista\n1 Não Entra\nDeck\n1 Entra\nAbout\n1 Não Entra'),
        list('0 Zero\n007 Sete\n-1 Negativo\n+2 Mace\n1.5 Meio\n1996 World Champion\n3\n3 \nx\n4x\n4 x', undefined, noQuantity(3, 4, 5, 7, 8, 9, 10)),
        list('1 Fire // Ice\n1 Fire/Ice\n1 Wear // Tear (DGM) 135', [null, null, ['DGM', '135']]),
        list('1 _____\n1 ??\n1 稲妻\n1\u3000Ilha\n1\u00a0Montanha\n１ Floresta', undefined, noQuantity(6)),
        list('1 Sol\rRing\n1 Sol\u2028Ring\n1 Opt\r', undefined, noQuantity(1, 2)),
        list('1 Carta [Tag]\n1 Carta [Tag] [Outra]\n1 [Tag]\n1 Carta [Tag\n1 Carta *F\n1 Carta *FF*'),
        list(
          '1 Carta *F* *E*\n1 Sol Ring *f* (CMM) 396\n1 Sol Ring *F* (CMM) 396 *E*\n1 Opt *F* *Z*',
          [null, ['CMM', '396'], ['CMM', '396'], null],
          {
            ...now('mais de uma marca, e marca antes da edição', [1, 'Carta'], [1, 'Sol Ring'], [1, 'Sol Ring'], [1, 'Opt']),
            ...finishes('etched', 'foil', 'etched', 'foil'),
          },
        ),
        list(
          'Criaturas (10)\n1 Elfo\nInstantâneas\n1 Opt\nLands:\n1 Ilha',
          undefined,
          now('título de grupo por tipo não é carta', [1, 'Elfo'], [1, 'Opt'], [1, 'Ilha']),
        ),
        list(
          'Commander (1)\n1 Atraxa\nCriaturas (1)\n1 Elfo\nCompanion\n1 Lurrus\nLands\n1 Ilha',
          undefined,
          now(
            'título de tipo fecha a zona do comandante e a do companheiro',
            [1, 'Atraxa', 'commander'], [1, 'Elfo'], [1, 'Lurrus', 'companion'], [1, 'Ilha'],
          ),
        ),
        list(
          '// Commander\n1 Atraxa\n// Creatures (2)\n1 Elfo\n# Companion\n1 Lurrus\n# Lands\n1 Ilha',
          undefined,
          now(
            'título de tipo em comentário fecha a zona',
            [1, 'Atraxa', 'commander'], [1, 'Elfo'], [1, 'Lurrus', 'companion'], [1, 'Ilha'],
          ),
        ),
        list(
          'Commander\nCreatures (1)\n1 Atraxa\nLands (1)\n1 Ilha\nCompanion\nBichos:\n1 Lurrus',
          undefined,
          {
            ...now(
              'título de tipo só fecha a zona que já recebeu carta',
              [1, 'Atraxa', 'commander'], [1, 'Ilha'], [1, 'Lurrus', 'companion'],
            ),
            ...warn([7, 'UnknownSection']),
          },
        ),
        list(
          'Commander (0)\nCreatures (2)\n1 Elfo\nCompanion (0):\nLands (1)\n1 Ilha\nCommander (10)\nCreatures (1)\n1 Atraxa',
          undefined,
          now('zona com contagem zero já nasce fechada', [1, 'Elfo'], [1, 'Ilha'], [1, 'Atraxa', 'commander']),
        ),
        list(
          'Sideboard\nCriaturas (1)\n1 Elfo\nMaybeboard\nLands (1)\n1 Ilha\nCommander\n1 Atraxa\nAceleração (1)\n1 Cultivate',
          undefined,
          {
            ...now(
              'título de tipo mantém o sideboard e o maybeboard',
              [1, 'Elfo', 'side'], [1, 'Ilha', 'maybe'], [1, 'Atraxa', 'commander'], [1, 'Cultivate'],
            ),
            ...warn([9, 'UnknownSection']),
          },
        ),
        list(
          'Reserva\n1 Duress\nCriaturas (1)\n1 Elfo\nAceleração (12)\n1 Cultivate\nRemoção:\n1 Opt\nElfos 10\nJakub Šlemr Bio (1999)',
          [null, null, null, null, null, ['1999', null]],
          {
            ...now(
              'título desconhecido vira aviso',
              [1, 'Duress', 'side'], [1, 'Elfo', 'side'], [1, 'Cultivate', 'side'], [1, 'Opt', 'side'], [1, 'Elfos 10', 'side'],
              [1, 'Jakub Šlemr Bio', 'side'],
            ),
            ...warn([5, 'UnknownSection'], [7, 'UnknownSection'], [9, 'MissingQuantity'], [10, 'MissingQuantity']),
          },
        ),
        list('1 Deck\n1 Sideboard\nDeck of Many Things\nMain Event', undefined, noQuantity(3, 4)),
        list(''),
        list('\n\r\n  \n'),
        list('\ufeffDeck\n1 Opt'),
      ],
    },
  },

  csv: {
    parseCollectionCsv: {
      run: (m, text) => m.parseCollectionCsv(text),
      inputs: csvCases([
        `${CSV_HEADER}\nSol Ring,2XM,361,foil,2,SP,00000000-0000-4000-8000-000000000001,1\nRelâmpago,M11,149,,4,,,\n`,
        `${CSV_HEADER}\r\nSol Ring,2XM,361,foil,2,SP,00000000-0000-4000-8000-000000000001,1\r\nRelâmpago,M11,149,,4,,,\r\n`,
        'Count,Tradelist Count,Name,Edition,Condition,Language,Foil,Tags,Last Modified,Collector Number\n"2","0","Atraxa, Praetors\' Voice","2x2","Near Mint","English","foil","","2026-01-02 03:04:05","190"\n"1","0","Opt","dmr","Lightly Played","English","","","","60"\n"1","0","Elf","cmm","HP","English","etched","","","1"',
        'Name,Set code,Set name,Collector number,Foil,Rarity,Quantity,ManaBox ID,Scryfall ID,Condition,Language\nOpt,DMR,Dominaria Remastered,60,normal,common,3,1,abc,near_mint,en\nElfo,CMM,Commander Masters,1,etched,common,1,2,def,lightly_played,en',
        'collector_number,extras,language,name,oracle_id,quantity,scryfall_id,set_code,set_name\n60,foil,en,Opt,x,2,abc,dmr,Dominaria Remastered',
        'NAME , Set Name\n Opt , Dominaria ',
        'card name;quantity\nOpt;2',
        'Quantity,Name\n3,Opt\n,Elfo\n0,Ilha\n-2,Montanha\n3 cópias,Floresta\n1e3,Pântano\n+4,Planície\n2.9,Goblin\nabc,Zumbi\n 5 ,Anjo',
        'Name,Quantity\n"Kongming, ""Sleeping Dragon""",1\n"Aspas sem fim,2\nMeio"aspas"meio,3\n"Depois" sobra,4',
        'Name,Quantity\n"Nome em\nduas linhas",1',
        'Name,Quantity,Foil\nOpt\nElfo,2\nIlha,1,foil,sobra\n,3,foil\n   ,3',
        'Name,Finish\nA,Foil\nB,TRUE\nC,yes\nD,etched\nE,1\nF,nonfoil\nG, FOIL ',
        'Name,Cond\nA,nm\nB,sp\nC,MP\nD,hp\nE,Dmg\nF,LP\nG,\nH, sp ',
        'Name,Proxy\nA,1\nB,true\nC,YES\nD,0\nE,sim\nF, True \nG,',
        'Name,Set,Set code\nOpt,errado,DMR',
        'Name,Name\nPrimeiro,Segundo',
        'Carta,Quantidade\nOpt,1',
        `\ufeff${CSV_HEADER}\nOpt,DMR,60,,1,,,`,
        '\n\nName,Quantity\n\nOpt,1\n\n',
        'Name\n稲妻\nAção',
        'Name,Quantity',
        '',
        'Name,Condition\nA,Good\nB,Played\nC,Near Mint\nD,"Good (Lightly Played)"\nE,Damaged\nF,Moderately Played\nG,Heavily Played\nH,M\nI,D\nJ,Slightly Played',
        'Nome;Name;Quantity;Notes\nx;"Kongming; o Dragão";2;"a, b"\ny;Opt;1;',
        'Quantity\tName\tCondition\n2\tOpt, a Carta\tLP',
        'Name,Notes,Quantity\r\nOpt,"linha um\r\n\r\nlinha ""dois""",3\r\nElfo,,2\r\n',
        'Name,Quantity\nOpt,5000000000',
        'Name,Notes,Quantity\nOpt,regua 6",3\nElfo,borda 6",2\nIlha,,1',
        'Name;Notes;Quantity\nOpt;regua 6";3\nElfo;borda 6";2\nIlha;;1',
        'Name\tNotes\tQuantity\nOpt\tregua 6"\t3\nElfo\tborda 6"\t2\nIlha\t\t1',
        'Name,Extra,Quantity\nOpt, "a, b" ,3\nElfo,"",2',
        'Name,Cond\r\nA,Lightly Played Foil\r\nB,NM/M\r\nC,Near Mint Foil\r\nD,Foil',
        'sep=,\nName,Quantity\nOpt,2',
        '\ufeffSEP=;\r\nName;Quantity\r\nOpt;2\r\n',
        'sep=|\nName|Quantity\nOpt|2',
        '"sep=;"\nName;Quantity\nOpt;2',
        'sep=, \r\nName,Quantity\r\nOpt,2',
        'sep=,,\nName,Quantity\nOpt,2',
        '"sep=;",,\nName;Quantity\nOpt;2',
        'sep=\t\t\nName\tQuantity\nOpt\t2',
        'sep=,x\nName,Quantity\nOpt,2',
        'Name,Notes,Quantity\nOpt,"a\nb" ,3\nElfo,"c\nd" \r\nIlha,,1',
        'Name,Finish,Condition\nA,,Near Mint Foil\nB,nonfoil,Near Mint Foil\nC,etched,LP Foil\nD,,Near Mint Non-Foil\nE,,Good Foil',
      ]),
    },
  },
};
