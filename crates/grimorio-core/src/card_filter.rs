//! Os filtros das telas de cartas: o do deck e o da coleção.

use std::collections::BTreeMap;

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
        let group = || TypeGroup::of(printing.map(|printing| &*printing.type_line));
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
    /// Qualquer um destes.
    pub finishes: Vec<CardFinish>,
    pub only_for_trade: bool,
    pub decks: DeckFilter,
}

impl Default for CollectionFilter {
    fn default() -> Self {
        Self {
            card: CardFilter::default(),
            place: Place::Everywhere,
            sets: Vec::new(),
            finishes: Vec::new(),
            only_for_trade: false,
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
}

/// O que o filtro precisa de cada linha, calculado uma vez: dobrar os nomes a cada tecla seria
/// lento numa coleção grande. Vale até as cartas ou os decks mudarem.
#[derive(Clone, Debug, Default)]
pub struct CollectionIndex {
    lines: Vec<Line>,
    /// Os decks de cada carta: qual, e se é físico.
    decks: Option<Vec<Vec<(DeckId, bool)>>>,
    /// As posições em `decks` das cartas de que só se sabe o nome.
    unknown: Vec<usize>,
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
            unknown: Vec::new(),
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
            let unknown = (0..).zip(decks);
            let unknown = unknown.filter(|(_, card)| card.card.oracle_id.is_none());
            index.unknown = unknown.map(|(at, _)| at).collect();
        }
        index.lines = lines;
        index
    }

    /// Quantas cartas dos decks físicos só têm o nome, sem se saber que carta são. Enquanto há
    /// uma, nenhuma linha da coleção é livre com certeza. A tela diz o número junto do filtro.
    pub fn unknown_deck_cards(&self) -> usize {
        let wanted = self.wanted_decks(&DeckFilter::Free);
        let is_real = |at: &&usize| wanted.as_ref().is_some_and(|wanted| wanted.cards[**at]);
        self.unknown.iter().filter(is_real).count()
    }

    /// `cards` são as mesmas de [`Self::new`], na mesma ordem.
    pub fn filter(
        &self,
        cards: &[CollectionCard],
        filter: &CollectionFilter,
    ) -> FilteredCollection {
        let search = search_name(&filter.card.search);
        let decks = self.wanted_decks(&filter.decks);
        let mut found = FilteredCollection::default();
        for (at, (card, line)) in cards.iter().zip(&self.lines).enumerate() {
            let is_here = match &filter.place {
                Place::Everywhere => true,
                Place::Unplaced => card.location.is_none(),
                Place::Location(id) => card.location.as_ref() == Some(id),
            };
            let is_kept = is_here
                && (!filter.card.only_proxy || card.proxy)
                && (!filter.only_for_trade || card.for_trade)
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
            has_unknown: self.unknown.iter().any(|&at| cards[at]),
            cards,
        })
    }
}

/// As cartas que estão nos decks que o filtro quer.
struct WantedDecks {
    /// De cada carta de `in_decks`, se está em algum deles.
    cards: Vec<bool>,
    has_any: bool,
    /// De alguma só se sabe o nome.
    has_unknown: bool,
}

/// `None` quando não se sabe.
fn fits_decks(line: &Line, filter: &DeckFilter, decks: Option<&WantedDecks>) -> Option<bool> {
    if *filter == DeckFilter::Any {
        return Some(true);
    }
    let decks = decks?;
    let is_in = |cards: &[usize]| cards.iter().any(|&at| decks.cards[at]);
    // De que só se sabe o nome, a linha pode ser qualquer carta dos decks, com outro nome, e a
    // carta do deck, qualquer linha.
    let is_open = decks.has_unknown || (line.is_unknown && line.cards.is_empty() && decks.has_any);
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
        return (!filter.card.asks_data() && filter.sets.is_empty()).then_some(true);
    };
    let is_in_set = filter.sets.is_empty() || filter.sets.contains(&printing.set_code);
    Some(is_in_set && filter.card.fits_data(Some(printing), false))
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
            printing_id: None,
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
        // Um deck tem uma carta de que só se sabe o nome: pode ser qualquer uma.
        let mut decks = decks.clone();
        decks[3].card.oracle_id = None;
        let all = Some(&decks[..]);
        assert_eq!(find(all, DeckFilter::Free), " | Bear Pendente");
        assert_eq!(find(all, DeckFilter::Used), "Shock Karn | Bear Pendente");
        assert_eq!(find(all, deck("Virtual")), "Bear | Pendente");
        assert_eq!(CollectionIndex::new(&[], all).unknown_deck_cards(), 1);
        // Antes de os decks chegarem, não se diz que ela é livre.
        assert_eq!(find(None, DeckFilter::Free), " | Shock Bear Pendente Karn");
    }
}
