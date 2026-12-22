//! Decks: o que as telas pedem ao banco e o que recebem de volta.

use std::collections::{BTreeMap, BTreeSet};

use crate::card_meta::{Color, is_basic_by_type_line, is_basic_land_name};
use crate::csv::CardFinish;
use crate::deck_import::CardZone;
use crate::format_rules::{CopyLimit, CopyRules, copy_limit};
use crate::storage::Reply;
use crate::text::normalize_name;

/// Identificador de um deck, um uuid criado no aparelho.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DeckId(pub String);

/// Identificador de uma linha de deck, um uuid criado no aparelho.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DeckCardId(pub String);

/// Dados de uma impressão, vindos do Scryfall.
#[derive(Debug, Clone, PartialEq)]
pub struct Printing {
    /// Id do Scryfall, que separa edição, número e idioma.
    pub id: String,
    /// A carta, em qualquer impressão. Nas impressões reversíveis, o da
    /// primeira face.
    pub oracle_id: String,
    pub set_code: String,
    pub collector_number: String,
    pub lang: String,
    /// Nome em inglês, com as duas faces: "Fire // Ice".
    pub name: String,
    /// Nome impresso, quando o idioma não é o inglês.
    pub printed_name: Option<String>,
    pub type_line: String,
    /// `oracle_text` em inglês, nunca o texto impresso.
    pub oracle_text: String,
    pub mana_cost: String,
    pub mana_value: f64,
    pub colors: Vec<Color>,
    pub color_identity: Vec<Color>,
    pub layout: String,
    /// O verso tem imagem própria.
    pub has_back: bool,
}

/// Um deck na lista de decks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeckSummary {
    pub id: DeckId,
    pub name: String,
    pub format: Option<String>,
    /// Existe só no programa, sem as cartas físicas.
    pub is_virtual: bool,
    /// Impressão escolhida como capa.
    pub cover: Option<String>,
    /// Impressão do comandante, para quando não há capa escolhida.
    pub commander: Option<String>,
    /// Cópias em todas as zonas.
    pub card_count: u64,
    /// Cores do deck, na ordem WUBRG. Vale a identidade nos formatos que a usam.
    pub colors: Vec<Color>,
}

/// Uma linha do deck.
#[derive(Debug, Clone, PartialEq)]
pub struct DeckCard {
    pub id: DeckCardId,
    pub deck_id: DeckId,
    pub zone: CardZone,
    /// Nome como o usuário o vê.
    pub name: String,
    pub quantity: u32,
    pub finish: CardFinish,
    pub proxy: bool,
    pub oracle_id: Option<String>,
    /// `None` na carta pendente, que só tem nome.
    pub printing_id: Option<String>,
    /// `None` na carta pendente e enquanto os dados não chegaram do Scryfall.
    pub printing: Option<Printing>,
    /// Quando entrou, em milissegundos desde 1970, pelo relógio do aparelho.
    pub added_at: i64,
}

/// O que diz se duas linhas são a mesma carta, em qualquer impressão. Quem
/// compara é [`group_cards`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardKey {
    printing_id: Option<String>,
    oracle_id: Option<String>,
    /// Normalizados: o exibido, o inglês e o impresso, inteiros e face a face.
    names: Vec<String>,
}

impl CardKey {
    /// A linha pode ter os ids sem ter os dados da impressão.
    pub fn new(
        name: &str,
        printing_id: Option<&str>,
        oracle_id: Option<&str>,
        printing: Option<&Printing>,
    ) -> Self {
        let english = printing.map(|printing| &*printing.name);
        let printed = printing.and_then(|printing| printing.printed_name.as_deref());
        let mut names = Vec::new();
        for name in [Some(name), english, printed].into_iter().flatten() {
            for name in std::iter::once(name).chain(name.split(" // ")) {
                let name = normalize_name(name);
                if !name.is_empty() && !names.contains(&name) {
                    names.push(name);
                }
            }
        }
        Self {
            printing_id: printing_id.map(str::to_owned),
            oracle_id: oracle_id.map(str::to_owned),
            names,
        }
    }

    /// Falta a edição, e o nome ainda decide.
    fn is_pending(&self) -> bool {
        self.printing_id.is_none() || self.oracle_id.is_none()
    }

    pub fn shares_name(&self, other: &Self) -> bool {
        self.names.iter().any(|name| other.names.contains(name))
    }

    /// A carta também se chama assim?
    pub fn has_name(&self, name: &str) -> bool {
        self.names.contains(&normalize_name(name))
    }
}

/// Separa as linhas por carta: devolve o número do grupo de cada uma.
///
/// São a mesma carta as linhas com a mesma impressão ou com o mesmo `oracle_id`.
/// O nome só decide quando um dos lados está sem edição. Uma linha que é
/// a mesma carta que outras duas põe as três no mesmo grupo.
pub fn group_cards(keys: &[CardKey]) -> Vec<usize> {
    #[derive(PartialEq, Eq, PartialOrd, Ord)]
    enum Mark<'a> {
        Printing(&'a str),
        Oracle(&'a str),
        Name(&'a str),
    }
    fn root(parents: &[usize], mut at: usize) -> usize {
        while parents[at] != at {
            at = parents[at];
        }
        at
    }
    let loose: BTreeSet<&String> = keys
        .iter()
        .filter(|key| key.is_pending())
        .flat_map(|key| &key.names)
        .collect();
    let mut parents: Vec<usize> = (0..keys.len()).collect();
    let mut owners = BTreeMap::new();
    for (at, key) in keys.iter().enumerate() {
        let names = key.names.iter().filter(|name| loose.contains(name));
        let marks = names
            .map(|name| Mark::Name(name))
            .chain(key.printing_id.as_deref().map(Mark::Printing))
            .chain(key.oracle_id.as_deref().map(Mark::Oracle));
        for mark in marks {
            let other = root(&parents, *owners.entry(mark).or_insert(at));
            let own = root(&parents, at);
            // A primeira linha do grupo dá o número dele.
            parents[own.max(other)] = own.min(other);
        }
    }
    (0..keys.len()).map(|at| root(&parents, at)).collect()
}

impl DeckCard {
    pub fn key(&self) -> CardKey {
        CardKey::new(
            &self.name,
            self.printing_id.as_deref(),
            self.oracle_id.as_deref(),
            self.printing.as_ref(),
        )
    }

    fn copy_limit(&self, format: Option<&str>) -> CopyLimit {
        let printing = self.printing.as_ref();
        let type_line = printing.map(|p| p.type_line.as_str());
        let name = printing.map_or(self.name.as_str(), |p| &p.name);
        let rules = CopyRules {
            english_name: Some(name),
            oracle_text: printing.map(|p| p.oracle_text.as_str()),
            is_basic: match type_line {
                Some(line) => is_basic_by_type_line(Some(line)),
                None => is_basic_land_name(Some(name)),
            },
        };
        copy_limit(format, rules)
    }
}

/// Um deck aberto.
#[derive(Debug, Clone, PartialEq)]
pub struct Deck {
    pub summary: DeckSummary,
    /// Na ordem em que entraram. A tela ordena com `card_sort`.
    pub cards: Vec<DeckCard>,
}

/// Mudança nos dados de um deck.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeckChange {
    Name(String),
    /// Texto livre. Vazio é o mesmo que `None`.
    Format(Option<String>),
    /// Id da impressão da capa.
    Cover(Option<String>),
    Virtual(bool),
}

/// Carta a gravar num deck.
#[derive(Debug, Clone, PartialEq)]
pub struct NewDeckCard {
    pub name: String,
    pub zone: CardZone,
    pub quantity: u32,
    /// Acabamento. Na lista importada, a pendente comum (`Nonfoil`) fica com o da
    /// linha pronta.
    pub finish: CardFinish,
    pub proxy: bool,
    /// `None` grava a carta como pendente.
    pub printing: Option<Printing>,
}

/// Impressão nova de uma linha: troca de edição ou carta pendente identificada.
#[derive(Debug, Clone, PartialEq)]
pub struct PrintingChange {
    pub card: DeckCardId,
    pub printing: Printing,
    /// `None` mantém o nome da linha.
    pub name: Option<String>,
    /// `None` mantém o acabamento da linha.
    pub finish: Option<CardFinish>,
}

/// Carta com mais cópias do que o formato aceita. Nada foi cortado: a tela
/// decide.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverLimit {
    pub deck_id: DeckId,
    pub name: String,
    /// Cópias em todas as impressões e zonas, menos o maybeboard.
    pub copies: u64,
    pub limit: u32,
}

/// O que uma gravação mudou, para a tela não reler o resto.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CardsWritten {
    /// Linhas novas ou alteradas, já como ficaram. Inclui as que só ganharam dados
    /// novos da impressão.
    pub changed: Vec<DeckCard>,
    /// Linhas que saíram, inclusive as que se juntaram a outra.
    pub removed: Vec<DeckCardId>,
    /// Entre as cartas de `changed`, as que estão acima do limite.
    pub over_limit: Vec<OverLimit>,
}

/// O deck depois de uma mudança.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeckWritten {
    pub deck: DeckSummary,
    /// Ao mudar o formato, todas as cartas acima do limite novo.
    pub over_limit: Vec<OverLimit>,
}

/// Decks guardados no aparelho.
///
/// Cada gravação é uma transação: ou entra inteira, ou nada muda. Um id que não
/// existe mais desfaz a chamada toda, com `StoreError::NotFound`.
pub trait DeckStore {
    /// Todos os decks, na ordem do usuário.
    fn list(&self) -> Reply<Vec<DeckSummary>>;
    fn read(&self, deck: DeckId) -> Reply<Deck>;
    /// O deck novo entra no começo da lista.
    fn create(&self, name: String, format: Option<String>) -> Reply<DeckSummary>;
    fn update(&self, deck: DeckId, change: DeckChange) -> Reply<DeckWritten>;
    /// Os decks citados vão para o começo, nesta ordem.
    fn reorder(&self, decks: Vec<DeckId>) -> Reply<()>;
    fn delete(&self, deck: DeckId) -> Reply<()>;

    /// Soma na linha idêntica, se houver, até o teto de 32 bits. Nunca mexe em
    /// outra linha.
    fn add_card(&self, deck: DeckId, card: NewDeckCard) -> Reply<CardsWritten>;
    /// Zero remove a linha.
    fn set_quantity(&self, card: DeckCardId, quantity: u32) -> Reply<CardsWritten>;
    fn remove_cards(&self, cards: Vec<DeckCardId>) -> Reply<CardsWritten>;
    fn clear(&self, deck: DeckId) -> Reply<CardsWritten>;
    /// Como as duas seguintes, junta só as linhas que ficarem idênticas.
    fn move_cards(&self, cards: Vec<DeckCardId>, zone: CardZone) -> Reply<CardsWritten>;
    fn set_proxy(&self, cards: Vec<DeckCardId>, proxy: bool) -> Reply<CardsWritten>;
    fn set_printings(&self, changes: Vec<PrintingChange>) -> Reply<CardsWritten>;
    /// A quantidade da lista passa a ser a do deck para cada carta e zona que
    /// ela cita. O resto do deck fica como está.
    fn replace_cards(&self, deck: DeckId, cards: Vec<NewDeckCard>) -> Reply<CardsWritten>;
}

/// Cartas do deck acima do limite do formato, uma vez cada, entre as que
/// `wanted` aceita. O maybeboard não conta.
pub fn over_limit(
    format: Option<&str>,
    cards: &[DeckCard],
    wanted: impl Fn(&DeckCard) -> bool,
) -> Vec<OverLimit> {
    let counted: Vec<&DeckCard> = cards
        .iter()
        .filter(|card| card.zone != CardZone::Maybe)
        .collect();
    let keys: Vec<CardKey> = counted.iter().map(|card| card.key()).collect();
    let groups = group_cards(&keys);
    let mut seen = BTreeSet::new();
    let mut over = Vec::new();
    for (&card, group) in counted.iter().zip(&groups) {
        if !wanted(card) || !seen.insert(group) {
            continue;
        }
        let same = || {
            let same = counted.iter().zip(&groups);
            same.filter(move |(_, other)| *other == group)
                .map(|(other, _)| *other)
        };
        // Quem tem os dados da carta sabe o limite; a pendente só tem o nome.
        let known = same().find(|other| other.printing.is_some());
        let CopyLimit::AtMost(limit) = known.unwrap_or(card).copy_limit(format) else {
            continue;
        };
        let copies = same().map(|other| u64::from(other.quantity)).sum();
        if copies > u64::from(limit) {
            over.push(OverLimit {
                deck_id: card.deck_id.clone(),
                name: card.name.clone(),
                copies,
                limit,
            });
        }
    }
    over
}

#[cfg(test)]
mod tests {
    use super::{CardKey, group_cards};

    #[test]
    fn lines_of_one_card() {
        let key = |name, printing, oracle| CardKey::new(name, printing, oracle, None);
        let keys = [
            key("Negar", Some("p1"), Some("a")),
            key("Opt", Some("p2"), Some("b")),
            // Liga as duas de cima à de baixo.
            key("Negate // Negar", None, None),
            key("Negate", Some("p3"), Some("a")),
            // A mesma impressão, com o `oracle_id` antigo.
            key("Outro nome", Some("p2"), Some("velho")),
            // O mesmo nome, mas as duas são conhecidas e diferentes.
            key("Opt", Some("p4"), Some("c")),
            // Sem nome, não é ninguém.
            key("", None, None),
            key("//", None, None),
        ];
        let groups = group_cards(&keys);
        assert_eq!(groups[..6], [0, 1, 0, 0, 1, 5]);
        // A ordem das linhas não muda quem está com quem.
        for turn in 1..keys.len() {
            let mut turned = keys.to_vec();
            turned.rotate_left(turn);
            let mut other = group_cards(&turned);
            other.rotate_right(turn);
            for (a, b) in groups.iter().zip(&other) {
                for (c, d) in groups.iter().zip(&other) {
                    assert_eq!(a == c, b == d);
                }
            }
        }
    }
}
