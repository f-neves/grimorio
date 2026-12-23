//! O que a tela do deck mostra das cartas: filtro, ordem e seções.

use grimorio_core::{
    card_filter::{printing_colors, searchable_names},
    card_meta::{Color, TypeGroup},
    card_sort::{SortMode, SortableCard, sort_cards},
    deck_import::CardZone,
    decks::{DeckCard, DeckCardId},
    text::search_name,
};

pub(crate) use grimorio_core::card_filter::CardFilter as Filter;

/// As zonas, na ordem da tela.
pub(crate) const ZONES: [CardZone; 5] = [
    CardZone::Commander,
    CardZone::Main,
    CardZone::Companion,
    CardZone::Side,
    CardZone::Maybe,
];

pub(crate) fn zone_label(zone: CardZone) -> &'static str {
    match zone {
        CardZone::Commander => "Comandante",
        CardZone::Main => "Deck principal",
        CardZone::Companion => "Companion",
        CardZone::Side => "Sideboard",
        CardZone::Maybe => "Maybeboard",
    }
}

pub(crate) fn type_group(card: &DeckCard) -> TypeGroup {
    let printing = card.printing.as_ref();
    TypeGroup::of(printing.map(|printing| &*printing.type_line))
}

pub(crate) fn colors(card: &DeckCard, use_identity: bool) -> &[Color] {
    printing_colors(card.printing.as_ref(), use_identity)
}

/// `search` já na forma da busca: ele é o mesmo para todas as cartas.
fn accepts(filter: &Filter, card: &DeckCard, search: &str, use_identity: bool) -> bool {
    let printing = card.printing.as_ref();
    (!filter.only_proxy || card.proxy)
        && filter.fits_tags(&card.tags)
        && filter.fits_data(printing, use_identity)
        && (search.is_empty() || searchable_names(&card.name, printing).contains(search))
}

/// A ordem da lista.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Order {
    pub(crate) sort: SortMode,
    /// Separa o deck principal por tipo.
    pub(crate) by_type: bool,
}

impl Default for Order {
    fn default() -> Self {
        Self {
            sort: SortMode::ManaValue,
            by_type: true,
        }
    }
}

/// Um trecho da lista, com título.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Section {
    pub(crate) title: &'static str,
    pub(crate) copies: u64,
    pub(crate) cards: Vec<DeckCardId>,
}

/// As seções da lista, sem as vazias.
pub(crate) fn sections(
    cards: &[DeckCard],
    filter: &Filter,
    order: Order,
    use_identity: bool,
) -> Vec<Section> {
    let search = search_name(&filter.search);
    let accepted = cards.iter();
    let mut accepted: Vec<&DeckCard> = accepted
        .filter(|card| accepts(filter, card, &search, use_identity))
        .collect();
    sort_cards(&mut accepted, order.sort, |card| {
        let printing = card.printing.as_ref();
        SortableCard {
            name: &card.name,
            colors: printing.map(|_| colors(card, use_identity)),
            type_line: printing.map(|printing| &*printing.type_line),
            mana_value: printing.map(|printing| printing.mana_value),
            quantity: card.quantity.into(),
            set_code: printing.map(|printing| &*printing.set_code),
            added_at: card.added_at,
            price: None,
        }
    });
    let section = |title, belongs: &dyn Fn(&DeckCard) -> bool| {
        let cards = accepted.iter().filter(|card| belongs(card));
        Section {
            title,
            copies: cards.clone().map(|card| u64::from(card.quantity)).sum(),
            cards: cards.map(|card| card.id.clone()).collect(),
        }
    };
    let mut sections = Vec::new();
    for zone in ZONES {
        if zone == CardZone::Main && order.by_type {
            for group in TypeGroup::ALL {
                let belongs = |card: &DeckCard| card.zone == zone && type_group(card) == group;
                sections.push(section(group.label(), &belongs));
            }
        } else {
            sections.push(section(zone_label(zone), &|card| card.zone == zone));
        }
    }
    sections.retain(|section| !section.cards.is_empty());
    sections
}

#[cfg(test)]
mod tests {
    use grimorio_core::{
        card_meta::ColorMode,
        csv::CardFinish,
        decks::{DeckId, Printing},
    };

    use super::*;

    /// Nome, tipo, custo, cor e zona. Sem tipo, a carta é pendente.
    fn card(name: &str, kind: &str, mana_value: f64, color: &str, zone: CardZone) -> DeckCard {
        let colors: Vec<Color> = color.chars().filter_map(Color::from_letter).collect();
        let printing = Printing {
            id: name.to_owned(),
            oracle_id: name.to_owned(),
            set_code: "tst".to_owned(),
            collector_number: "1".to_owned(),
            lang: "pt".to_owned(),
            name: name.to_owned(),
            printed_name: Some(format!("{name} em português: Ação")),
            type_line: kind.to_owned(),
            oracle_text: String::new(),
            mana_cost: String::new(),
            mana_value,
            colors: colors.clone(),
            color_identity: colors,
            layout: "normal".to_owned(),
            has_back: false,
        };
        DeckCard {
            id: DeckCardId(name.to_owned()),
            deck_id: DeckId("deck".to_owned()),
            zone,
            name: name.to_owned(),
            quantity: 2,
            finish: CardFinish::Nonfoil,
            proxy: name == "Shock",
            oracle_id: None,
            printing_id: None,
            printing: (!kind.is_empty()).then_some(printing),
            added_at: 0,
            tags: Vec::new(),
        }
    }

    fn deck() -> Vec<DeckCard> {
        use CardZone::{Commander, Main, Side};
        vec![
            card("Mountain", "Basic Land", 0.0, "", Main),
            card("Shock", "Instant", 1.0, "R", Main),
            card("Pendente", "", 0.0, "", Main),
            card("Elvish Mystic", "Creature", 1.0, "G", Main),
            card("Bear", "Creature", 2.0, "G", Main),
            card("Krenko", "Legendary Creature", 4.0, "R", Commander),
            card("Negate", "Instant", 2.0, "U", Side),
        ]
    }

    /// Título, cópias e nomes de cada seção.
    fn shown(filter: &Filter, order: Order) -> Vec<String> {
        let sections = sections(&deck(), filter, order, false);
        let line = |section: Section| {
            let cards: Vec<_> = section.cards.into_iter().map(|id| id.0).collect();
            format!("{} {}: {}", section.title, section.copies, cards.join(", "))
        };
        sections.into_iter().map(line).collect()
    }

    #[test]
    fn every_card_has_a_section() {
        let all = [
            "Comandante 2: Krenko",
            "Criaturas 4: Elvish Mystic, Bear",
            "Mágicas instantâneas 2: Shock",
            "Terrenos 2: Mountain",
            "Outros 2: Pendente",
            "Sideboard 2: Negate",
        ];
        assert_eq!(shown(&Filter::default(), Order::default()), all);

        let order = Order {
            sort: SortMode::Name,
            by_type: false,
        };
        let main = "Deck principal 10: Bear, Elvish Mystic, Mountain, Pendente, Shock";
        assert_eq!(shown(&Filter::default(), order)[1], main);
    }

    #[test]
    fn the_search_folds_ae_on_both_sides() {
        let cards = [
            card("Æther Vial", "Artifact", 1.0, "", CardZone::Main),
            card("Aetherflux", "Artifact", 4.0, "", CardZone::Main),
        ];
        for search in ["aether", "Æther", "ÆTHER"] {
            let filter = Filter {
                search: search.to_owned(),
                ..Filter::default()
            };
            let found = sections(&cards, &filter, Order::default(), false);
            assert_eq!(found[0].copies, 4, "{search}");
        }
    }

    #[test]
    fn filters_restrict_each_other() {
        let names = |change: fn(&mut Filter)| -> String {
            let mut filter = Filter::default();
            change(&mut filter);
            let sections = sections(&deck(), &filter, Order::default(), false);
            let cards = sections.into_iter().flat_map(|section| section.cards);
            cards.map(|id| id.0).collect::<Vec<_>>().join(", ")
        };
        assert_eq!(
            names(|f| f.search = "  ELVISH m".to_owned()),
            "Elvish Mystic"
        );
        // O nome impresso também vale, sem acento.
        assert_eq!(
            names(|f| f.search = "shock em portugues: acao".to_owned()),
            "Shock"
        );
        assert_eq!(names(|f| f.only_proxy = true), "Shock");
        assert_eq!(names(|f| f.columns = vec![1]), "Elvish Mystic, Shock");
        assert_eq!(names(|f| f.types = vec![TypeGroup::Other]), "Pendente");
        assert_eq!(
            names(|f| {
                f.colors.colors = vec![Color::Green];
                f.color_mode = ColorMode::Contains;
                f.columns = vec![2];
            }),
            "Bear"
        );
    }
}
