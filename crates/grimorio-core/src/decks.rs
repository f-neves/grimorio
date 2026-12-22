//! Decks: o que as telas pedem ao banco e o que recebem de volta.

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

impl DeckCard {
    /// As duas linhas são a mesma carta, em qualquer impressão? Sem `oracle_id`
    /// num dos lados, decide o nome, exibido ou em inglês.
    pub fn is_same_card(&self, other: &Self) -> bool {
        if let (Some(one), Some(two)) = (&self.oracle_id, &other.oracle_id) {
            return one == two;
        }
        let names: Vec<String> = other.normalized_names().collect();
        self.normalized_names().any(|name| names.contains(&name))
    }

    fn normalized_names(&self) -> impl Iterator<Item = String> {
        let english = self.printing.as_ref().map(|printing| &printing.name);
        [Some(&self.name), english]
            .into_iter()
            .flatten()
            .map(|name| normalize_name(name))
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
    /// Linhas novas ou alteradas, já como ficaram.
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

    /// Soma na linha idêntica, se houver. Nunca mexe em outra linha.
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
    let mut seen: Vec<&DeckCard> = Vec::new();
    let mut over = Vec::new();
    for &card in counted.iter().filter(|card| wanted(card)) {
        if seen.iter().any(|other| other.is_same_card(card)) {
            continue;
        }
        seen.push(card);
        let same = || counted.iter().filter(|other| other.is_same_card(card));
        // Quem tem os dados da carta sabe o limite; a pendente só tem o nome.
        let known = same().find(|other| other.printing.is_some());
        let CopyLimit::AtMost(limit) = known.map_or(card, |known| known).copy_limit(format) else {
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
