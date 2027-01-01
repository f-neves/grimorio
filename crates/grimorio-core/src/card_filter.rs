//! Os filtros das telas de cartas: o do deck e o da coleção.

use std::collections::{BTreeMap, BTreeSet};

use crate::card_meta::{Color, ColorMode, ColorSelection, TypeGroup, color_matches};
use crate::collection::{CardInDecks, CollectionCard, Place};
use crate::csv::CardFinish;
use crate::deck_import::CardZone;
use crate::deck_stats::mana_column;
use crate::decks::{DeckId, Printing};
use crate::tags::TagKey;
use crate::text::search_name;

/// O que está marcado nos filtros de carta. Cada um restringe os outros.
#[derive(Clone, Debug, PartialEq)]
pub struct CardFilter {
    /// Parte de qualquer nome da carta.
    pub search: String,
    pub colors: ColorSelection,
    pub color_mode: ColorMode,
    /// Qualquer um destes.
    pub types: Vec<TypeGroup>,
    /// Qualquer uma destas colunas da curva.
    pub columns: Vec<u8>,
    pub only_proxy: bool,
    /// Todas estas etiquetas.
    pub tags: Vec<TagKey>,
}

impl Default for CardFilter {
    fn default() -> Self {
        Self {
            search: String::new(),
            colors: ColorSelection::default(),
            color_mode: ColorMode::Subset,
            types: Vec::new(),
            columns: Vec::new(),
            only_proxy: false,
            tags: Vec::new(),
        }
    }
}

impl CardFilter {
    /// Algum filtro da caixa de filtros está ligado?
    pub fn has_marks(&self) -> bool {
        self.only_proxy || !self.types.is_empty() || !self.tags.is_empty() || self.has_colors()
    }

    pub fn has_colors(&self) -> bool {
        self.colors != ColorSelection::default()
    }

    pub fn fits_tags(&self, tags: &[TagKey]) -> bool {
        self.tags.iter().all(|tag| tags.contains(tag))
    }

    /// Só os dados da impressão respondem ao que está marcado?
    fn asks_data(&self) -> bool {
        self.has_colors() || !self.types.is_empty() || !self.columns.is_empty()
    }

    /// Tipo, custo e cor. Sem os dados, a carta é do grupo `Other` e não tem cor.
    pub fn fits_data(&self, printing: Option<&Printing>, use_identity: bool) -> bool {
        let group = || TypeGroup::of(printing);
        let has_column = |column| self.columns.contains(&column);
        (self.types.is_empty() || self.types.contains(&group()))
            && (self.columns.is_empty() || mana_column(printing).is_some_and(has_column))
            && color_matches(
                printing_colors(printing, use_identity),
                &self.colors,
                self.color_mode,
            )
    }
}

/// As cores da carta, ou a identidade nos formatos que olham para ela. Vazio também quando não
/// se sabe.
pub fn printing_colors(printing: Option<&Printing>, use_identity: bool) -> &[Color] {
    printing.map_or(&[], |printing| {
        if use_identity {
            &printing.color_identity
        } else {
            &printing.colors
        }
    })
}

/// Os nomes por que a carta é procurada, na forma de [`search_name`], um por linha.
pub fn searchable_names(name: &str, printing: Option<&Printing>) -> String {
    let mut names = search_name(name);
    let english = printing.map(|printing| &*printing.name);
    let printed = printing.and_then(|printing| printing.printed_name.as_deref());
    for other in [english, printed].into_iter().flatten() {
        if other != name {
            names.push('\n');
            names.push_str(&search_name(other));
        }
    }
    names
}

/// Se a carta está em deck. O deck virtual só pede cartas, e o maybeboard não usa nenhuma: a
/// carta que só está neles é livre.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum DeckFilter {
    #[default]
    Any,
    /// Em algum deck físico.
    Used,
    /// Em nenhum deck físico. É a carta que se conta, e não as cópias: quem tem quatro e usa
    /// duas não a vê aqui.
    Free,
    /// Neste deck, físico ou virtual.
    In(DeckId),
}

/// O que está marcado na tela da coleção. Cada um restringe os outros.
#[derive(Clone, Debug, PartialEq)]
pub struct CollectionFilter {
    pub card: CardFilter,
    pub place: Place,
    /// Qualquer uma destas siglas de coleção, em minúsculas.
    pub sets: Vec<String>,
    /// Qualquer um destes idiomas da impressão, pelo código do Scryfall.
    pub langs: Vec<String>,
    /// Qualquer um destes.
    pub finishes: Vec<CardFinish>,
    pub only_for_trade: bool,
    /// Só as sem edição, as mesmas de [`Totals::pending`](crate::collection::Totals::pending).
    /// A que tem edição e espera a ficha não é uma delas.
    pub only_pending: bool,
    pub decks: DeckFilter,
}

impl Default for CollectionFilter {
    fn default() -> Self {
        Self {
            card: CardFilter::default(),
            place: Place::Everywhere,
            sets: Vec::new(),
            langs: Vec::new(),
            finishes: Vec::new(),
            only_for_trade: false,
            only_pending: false,
            decks: DeckFilter::Any,
        }
    }
}

/// O resultado de um filtro, em posições da lista de cartas e na ordem dela.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FilteredCollection {
    pub cards: Vec<usize>,
    /// Passam no que se sabe delas, e falta saber o resto: a edição ainda não tem dados, ou o
    /// nome serve a mais de uma carta. A tela as mostra num grupo próprio.
    pub unsure: Vec<usize>,
    /// As linhas dos decks que o filtro olha e de que só se sabe o nome. A carta pode estar na
    /// coleção com outro nome, entre as livres: a tela as mostra junto do filtro. Vazio sem
    /// filtro por deck.
    pub unidentified: Vec<UnidentifiedCard>,
}

/// Uma carta de deck de que só se sabe o nome.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnidentifiedCard {
    pub name: String,
    pub deck: DeckId,
    pub deck_name: String,
}

/// O que o filtro precisa de cada linha, calculado uma vez: dobrar os nomes a cada tecla seria
/// lento numa coleção grande. Vale até as cartas ou os decks mudarem.
#[derive(Clone, Debug, Default)]
pub struct CollectionIndex {
    lines: Vec<Line>,
    /// Os decks de cada carta: qual, e se é físico.
    decks: Option<Vec<Vec<(DeckId, bool)>>>,
    /// As linhas dos decks de que só se sabe o nome, e se o deck é físico.
    unidentified: Vec<(UnidentifiedCard, bool)>,
}

#[derive(Clone, Debug)]
struct Line {
    names: String,
    /// As posições em `decks` das cartas que a linha é, e das que pode ser.
    cards: Vec<usize>,
    doubts: Vec<usize>,
    /// Sem a ficha, só se sabe o nome da linha, e a carta pode ter outro.
    is_unknown: bool,
}

impl CollectionIndex {
    /// Sem os decks, que podem chegar depois, o filtro por deck não sabe de nenhuma linha.
    pub fn new(cards: &[CollectionCard], decks: Option<&[CardInDecks]>) -> Self {
        let lines = cards.iter().map(|card| Line {
            names: searchable_names(&card.name, card.printing.as_ref()),
            cards: Vec::new(),
            doubts: Vec::new(),
            is_unknown: card.printing.is_none(),
        });
        let mut lines: Vec<Line> = lines.collect();
        let mut index = Self {
            lines: Vec::new(),
            decks: None,
            unidentified: Vec::new(),
        };
        if let Some(decks) = decks {
            let places = (0..).zip(cards).map(|(at, card)| (&card.id, at));
            let places: BTreeMap<_, usize> = places.collect();
            for (at, card) in decks.iter().enumerate() {
                for id in &card.lines {
                    if let Some(&line) = places.get(id) {
                        lines[line].cards.push(at);
                    }
                }
                for id in &card.doubtful {
                    if let Some(&line) = places.get(id) {
                        lines[line].doubts.push(at);
                    }
                }
            }
            let uses = |card: &CardInDecks| {
                let uses = card
                    .decks
                    .iter()
                    .filter(|uses| uses.zone != CardZone::Maybe);
                uses.map(|uses| (uses.deck.clone(), !uses.is_virtual))
                    .collect()
            };
            index.decks = Some(decks.iter().map(uses).collect());
            for card in decks.iter().filter(|card| card.card.oracle_id.is_none()) {
                let mut seen = BTreeSet::new();
                for uses in &card.decks {
                    // No principal e no reserva, é a mesma linha para quem lê.
                    if uses.zone != CardZone::Maybe && seen.insert(&uses.deck.0) {
                        let line = UnidentifiedCard {
                            name: card.card.name.clone(),
                            deck: uses.deck.clone(),
                            deck_name: uses.deck_name.clone(),
                        };
                        index.unidentified.push((line, !uses.is_virtual));
                    }
                }
            }
        }
        index.lines = lines;
        index
    }

    /// Este índice, sem os decks, para `cards`. `was` diz a posição que cada uma tinha aqui, e
    /// `None` a da que é nova ou mudou de nome ou de ficha: só os nomes dessas se dobram de novo.
    #[must_use]
    pub fn changed(&self, cards: &[CollectionCard], was: &[Option<usize>]) -> Self {
        let lines = cards.iter().zip(was).map(|(card, was)| {
            let old = was.and_then(|at| self.lines.get(at));
            Line {
                names: old.map_or_else(
                    || searchable_names(&card.name, card.printing.as_ref()),
                    |old| old.names.clone(),
                ),
                cards: Vec::new(),
                doubts: Vec::new(),
                is_unknown: card.printing.is_none(),
            }
        });
        Self {
            lines: lines.collect(),
            decks: None,
            unidentified: Vec::new(),
        }
    }

    /// `cards` são as mesmas de [`Self::new`], na mesma ordem.
    pub fn filter(
        &self,
        cards: &[CollectionCard],
        filter: &CollectionFilter,
    ) -> FilteredCollection {
        let search = search_name(&filter.card.search);
        let decks = self.wanted_decks(&filter.decks);
        let is_seen = |(line, is_real): &&(UnidentifiedCard, bool)| match &filter.decks {
            DeckFilter::Any => false,
            DeckFilter::In(wanted) => line.deck == *wanted,
            DeckFilter::Used | DeckFilter::Free => *is_real,
        };
        let unidentified = self.unidentified.iter().filter(is_seen);
        let mut found = FilteredCollection {
            unidentified: unidentified.map(|(line, _)| line.clone()).collect(),
            ..FilteredCollection::default()
        };
        for (at, (card, line)) in cards.iter().zip(&self.lines).enumerate() {
            let is_here = match &filter.place {
                Place::Everywhere => true,
                Place::Unplaced => card.location.is_none(),
                Place::Location(id) => card.location.as_ref() == Some(id),
            };
            let is_kept = is_here
                && (!filter.card.only_proxy || card.proxy)
                && (!filter.only_for_trade || card.for_trade)
                && (!filter.only_pending || card.printing_id.is_none())
                && filter.card.fits_tags(&card.tags)
                && (filter.finishes.is_empty() || filter.finishes.contains(&card.finish));
            if !is_kept {
                continue;
            }
            let fits_name = line.names.contains(&search);
            let fits = [
                (fits_name || !line.is_unknown).then_some(fits_name),
                fits_data(card, filter),
                fits_decks(line, &filter.decks, decks.as_ref()),
            ];
            if fits.contains(&Some(false)) {
                continue;
            }
            if fits.contains(&None) {
                found.unsure.push(at);
            } else {
                found.cards.push(at);
            }
        }
        found
    }

    /// O que o filtro por deck quer, igual para todas as linhas. `None` antes de os decks
    /// chegarem.
    fn wanted_decks(&self, filter: &DeckFilter) -> Option<WantedDecks> {
        let fits = |(deck, is_real): &(DeckId, bool)| match filter {
            DeckFilter::In(wanted) => deck == wanted,
            _ => *is_real,
        };
        let decks = self.decks.as_ref()?.iter();
        let cards: Vec<bool> = decks.map(|uses| uses.iter().any(fits)).collect();
        Some(WantedDecks {
            has_any: cards.contains(&true),
            cards,
        })
    }
}

/// As cartas que estão nos decks que o filtro quer.
struct WantedDecks {
    /// De cada carta de `in_decks`, se está em algum deles.
    cards: Vec<bool>,
    has_any: bool,
}

/// `None` quando não se sabe.
fn fits_decks(line: &Line, filter: &DeckFilter, decks: Option<&WantedDecks>) -> Option<bool> {
    if *filter == DeckFilter::Any {
        return Some(true);
    }
    let decks = decks?;
    let is_in = |cards: &[usize]| cards.iter().any(|&at| decks.cards[at]);
    // A linha de que só se sabe o nome pode ser qualquer carta dos decks, com outro nome.
    let is_open = line.is_unknown && line.cards.is_empty() && decks.has_any;
    let wanted = *filter != DeckFilter::Free;
    if is_in(&line.cards) {
        Some(wanted)
    } else if is_in(&line.doubts) || is_open {
        None
    } else {
        Some(!wanted)
    }
}

/// `None` quando falta a ficha e o filtro pergunta por ela.
fn fits_data(card: &CollectionCard, filter: &CollectionFilter) -> Option<bool> {
    let Some(printing) = &card.printing else {
        let asks = !filter.sets.is_empty() || !filter.langs.is_empty();
        return (!filter.card.asks_data() && !asks).then_some(true);
    };
    let is_in_set = filter.sets.is_empty() || filter.sets.contains(&printing.set_code);
    let is_in_lang = filter.langs.is_empty() || filter.langs.contains(&printing.lang);
    Some(is_in_set && is_in_lang && filter.card.fits_data(Some(printing), false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collection::{CardRef, CollectionCardId, InDeck, LocationId};
    use crate::csv::CardCondition;

    fn line(name: &str, kind: &str, color: &str, set: &str) -> CollectionCard {
        let colors: Vec<Color> = color.chars().filter_map(Color::from_letter).collect();
        let printing = Printing {
            id: name.to_owned(),
            oracle_id: name.to_owned(),
            set_code: set.to_owned(),
            collector_number: "1".to_owned(),
            lang: "pt".to_owned(),
            name: name.to_owned(),
            printed_name: Some(format!("{name}: Ação")),
            type_line: kind.to_owned(),
            oracle_text: String::new(),
            mana_cost: String::new(),
            mana_value: 1.0,
            colors: colors.clone(),
            color_identity: colors,
            layout: "normal".to_owned(),
            has_back: false,
        };
        CollectionCard {
            id: CollectionCardId(name.to_owned()),
            location: None,
            name: name.to_owned(),
            quantity: 1,
            finish: CardFinish::Nonfoil,
            condition: CardCondition::NearMint,
            proxy: false,
            for_trade: false,
            oracle_id: None,
            printing_id: (!kind.is_empty()).then(|| name.to_owned()),
            printing: (!kind.is_empty()).then_some(printing),
            added_at: 0,
            tags: Vec::new(),
        }
    }

    fn cards() -> Vec<CollectionCard> {
        let mut cards = vec![
            line("Shock", "Instant", "R", "m21"),
            line("Bear", "Creature", "G", "lea"),
            line("Pendente", "", "", ""),
            line("Karn", "Planeswalker", "", "dom"),
        ];
        cards[0].location = Some(LocationId("caixa".to_owned()));
        cards[0].finish = CardFinish::Foil;
        cards[1].for_trade = true;
        cards[1].proxy = true;
        cards[1].tags = vec![tag("ramp"), tag("u:combo")];
        cards[2].tags = vec![tag("ramp")];
        cards
    }

    fn tag(key: &str) -> TagKey {
        TagKey(key.to_owned())
    }

    fn used(name: &str, deck: &str, is_virtual: bool, zone: CardZone) -> CardInDecks {
        CardInDecks {
            card: CardRef {
                name: name.to_owned(),
                oracle_id: Some(name.to_owned()),
            },
            printing_id: None,
            printing: None,
            decks: vec![InDeck {
                deck: DeckId(deck.to_owned()),
                deck_name: deck.to_owned(),
                is_virtual,
                zone,
                proxy: false,
                quantity: 1,
            }],
            shared: None,
            lines: vec![CollectionCardId(name.to_owned())],
            doubtful: Vec::new(),
        }
    }

    /// Os nomes que passam e, depois da barra, os que não se sabe.
    fn shown(decks: Option<&[CardInDecks]>, change: impl Fn(&mut CollectionFilter)) -> String {
        let cards = cards();
        let mut filter = CollectionFilter::default();
        change(&mut filter);
        let found = CollectionIndex::new(&cards, decks).filter(&cards, &filter);
        let names = |found: Vec<usize>| {
            let names: Vec<_> = found.into_iter().map(|at| &*cards[at].name).collect();
            names.join(" ")
        };
        format!("{} | {}", names(found.cards), names(found.unsure))
    }

    #[test]
    fn each_mark_restricts() {
        let find = |change: fn(&mut CollectionFilter)| shown(None, change);
        assert_eq!(find(|_| ()), "Shock Bear Pendente Karn | ");
        assert_eq!(
            find(|f| f.card.search = "AÇAO".into()),
            "Shock Bear Karn | Pendente"
        );
        assert_eq!(find(|f| f.card.search = "pend".into()), "Pendente | ");
        // O nome que se digita pode ser outro nome da carta sem ficha.
        assert_eq!(find(|f| f.card.search = "shock".into()), "Shock | Pendente");
        assert_eq!(find(|f| f.card.only_proxy = true), "Bear | ");
        assert_eq!(find(|f| f.only_for_trade = true), "Bear | ");
        // Todas as marcadas, e a falta de ficha não importa.
        assert_eq!(
            find(|f| f.card.tags = vec![tag("ramp")]),
            "Bear Pendente | "
        );
        let both = |f: &mut CollectionFilter| f.card.tags = vec![tag("ramp"), tag("u:combo")];
        assert_eq!(find(both), "Bear | ");
        assert_eq!(find(|f| f.finishes = vec![CardFinish::Foil]), "Shock | ");
        assert_eq!(
            find(|f| f.place = Place::Location(LocationId("caixa".into()))),
            "Shock | "
        );
        assert_eq!(find(|f| f.place = Place::Unplaced), "Bear Pendente Karn | ");
    }

    /// Cor, tipo, custo e edição não se sabem da carta sem ficha: ela aparece à parte, a não
    /// ser que outro filtro já a tire.
    #[test]
    fn a_card_without_data_is_not_hidden() {
        let find = |change: fn(&mut CollectionFilter)| shown(None, change);
        let red = |f: &mut CollectionFilter| f.card.colors.colors = vec![Color::Red];
        assert_eq!(find(red), "Shock Karn | Pendente");
        assert_eq!(
            find(|f| f.card.types = vec![TypeGroup::Creature]),
            "Bear | Pendente"
        );
        assert_eq!(find(|f| f.card.columns = vec![2]), " | Pendente");
        assert_eq!(find(|f| f.sets = vec!["dom".into()]), "Karn | Pendente");
        assert_eq!(
            find(|f| {
                f.sets = vec!["dom".into()];
                f.only_for_trade = true;
            }),
            " | "
        );
    }

    #[test]
    fn decks_tell_who_is_free() {
        let mut pending = used("Karn", "Um", false, CardZone::Side);
        pending.doubtful = vec![CollectionCardId("Pendente".to_owned())];
        let decks = [
            used("Shock", "Um", false, CardZone::Main),
            used("Shock", "Outro", false, CardZone::Maybe),
            used("Bear", "Virtual", true, CardZone::Main),
            pending,
        ];
        let find = |decks: Option<&[CardInDecks]>, wanted: DeckFilter| {
            shown(decks, move |f| f.decks = wanted.clone())
        };
        let all = Some(&decks[..]);
        let deck = |name: &str| DeckFilter::In(DeckId(name.to_owned()));
        assert_eq!(find(all, DeckFilter::Used), "Shock Karn | Pendente");
        assert_eq!(find(all, DeckFilter::Free), "Bear | Pendente");
        assert_eq!(find(all, deck("Um")), "Shock Karn | Pendente");
        assert_eq!(find(all, deck("Virtual")), "Bear | Pendente");
        // Sem ficha, a linha que não casou com nenhuma carta não é livre.
        let shock = Some(&decks[..1]);
        assert_eq!(find(shock, DeckFilter::Free), "Bear Karn | Pendente");
        assert_eq!(find(shock, DeckFilter::Used), "Shock | Pendente");
        assert_eq!(find(shock, deck("Outro")), " | ");
        assert_eq!(
            find(Some(&[]), DeckFilter::Free),
            "Shock Bear Pendente Karn | "
        );
        assert_eq!(find(all, deck("Outro")), " | ");
        // A carta do deck de que só se sabe o nome não põe as outras em dúvida: é dita à parte,
        // também quando o nome dela casou com uma linha.
        let mut decks = decks.clone();
        decks[1].card.oracle_id = None;
        decks[2].card.oracle_id = None;
        decks[3].card.oracle_id = None;
        let again = decks[3].decks[0].clone();
        decks[3].decks.push(again);
        let all = Some(&decks[..]);
        assert_eq!(find(all, DeckFilter::Free), "Bear | Pendente");
        assert_eq!(find(all, DeckFilter::Used), "Shock Karn | Pendente");
        let told = |wanted: DeckFilter| {
            let filter = CollectionFilter {
                decks: wanted,
                ..CollectionFilter::default()
            };
            let found = CollectionIndex::new(&[], all).filter(&[], &filter);
            let lines = found.unidentified.into_iter();
            lines
                .map(|line| format!("{} em {}", line.name, line.deck_name))
                .collect::<Vec<_>>()
        };
        assert_eq!(told(DeckFilter::Free), ["Karn em Um"]);
        assert_eq!(told(DeckFilter::Used), ["Karn em Um"]);
        assert_eq!(told(deck("Virtual")), ["Bear em Virtual"]);
        // Só no maybeboard.
        assert_eq!(told(deck("Outro")), [""; 0]);
        assert_eq!(told(DeckFilter::Any), [""; 0]);
        // Antes de os decks chegarem, não se diz que ela é livre.
        assert_eq!(find(None, DeckFilter::Free), " | Shock Bear Pendente Karn");
    }

    #[test]
    fn a_language_is_of_the_printing() {
        // A inglesa e a portuguesa da mesma edição: só o idioma as separa.
        let mut english = line("Inglesa", "Instant", "R", "dom");
        if let Some(printing) = &mut english.printing {
            printing.lang = "en".to_owned();
        }
        let mut pending = line("Sem ficha", "Instant", "R", "dom");
        pending.printing = None;
        let cards = [
            english,
            line("Portuguesa", "Instant", "R", "dom"),
            line("Outra", "Instant", "R", "lea"),
            pending,
        ];
        let index = CollectionIndex::new(&cards, None);
        let find = |langs: &[&str], sets: &[&str]| {
            let texts = |all: &[&str]| all.iter().map(|one| (*one).to_owned()).collect();
            let filter = CollectionFilter {
                langs: texts(langs),
                sets: texts(sets),
                ..CollectionFilter::default()
            };
            let found = index.filter(&cards, &filter);
            (found.cards, found.unsure)
        };
        assert_eq!(find(&[], &[]), (vec![0, 1, 2, 3], vec![]));
        assert_eq!(find(&["en"], &[]), (vec![0], vec![3]));
        assert_eq!(find(&["pt"], &[]), (vec![1, 2], vec![3]));
        assert_eq!(find(&["pt"], &["dom"]), (vec![1], vec![3]));
        assert_eq!(find(&["en", "pt"], &["dom"]), (vec![0, 1], vec![3]));
        assert_eq!(find(&["ja"], &[]), (vec![], vec![3]));
    }

    /// A que tem edição e só espera a ficha não é pendente.
    #[test]
    fn only_the_pending_ones() {
        let mut cards = cards();
        cards[3].printing = None;
        let index = CollectionIndex::new(&cards, None);
        let mut filter = CollectionFilter {
            only_pending: true,
            ..CollectionFilter::default()
        };
        let found = index.filter(&cards, &filter);
        assert_eq!((found.cards, found.unsure), (vec![2], vec![]));
        // Com outro filtro, vale o que ele diz: a cor dela não se sabe.
        filter.card.colors.colors = vec![Color::Red];
        let found = index.filter(&cards, &filter);
        assert_eq!((found.cards, found.unsure), (vec![], vec![2]));
    }
}
