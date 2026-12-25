//! O que a lista da coleção mostra: as cartas lidas, filtradas, em ordem e em trechos.

use grimorio_core::{
    card_filter::{CardFilter, CollectionFilter, CollectionIndex, printing_colors},
    card_meta::{TypeGroup, is_land},
    card_sort::{SortMode, SortableCard, sort_cards},
    collection::{CollectionCard, Totals},
    csv::CardFinish,
};

use crate::browser::grouped;

/// As cartas lidas, com o que a busca precisa delas.
pub(crate) struct Cards {
    pub(crate) cards: Vec<CollectionCard>,
    index: CollectionIndex,
}

impl Cards {
    pub(crate) fn new(cards: Vec<CollectionCard>) -> Self {
        let index = CollectionIndex::new(&cards, None);
        Self { cards, index }
    }

    pub(crate) fn find(&self, id: &str) -> Option<&CollectionCard> {
        self.cards.iter().find(|card| card.id.0 == id)
    }
}

/// Os filtros da coleção que o deck não tem.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct Marks {
    pub(crate) set: Option<String>,
    pub(crate) finishes: Vec<CardFinish>,
    pub(crate) only_for_trade: bool,
    pub(crate) only_pending: bool,
}

/// O que há nas cartas para filtrar: o que não existe em nenhuma não vira botão.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct Kinds {
    pub(crate) types: Vec<TypeGroup>,
    pub(crate) sets: Vec<String>,
    /// As chaves.
    pub(crate) tags: Vec<String>,
    pub(crate) finishes: Vec<CardFinish>,
    pub(crate) has_proxies: bool,
    pub(crate) has_trades: bool,
}

pub(crate) fn kinds(cards: &[CollectionCard]) -> Kinds {
    let has_type = |group: &TypeGroup| {
        let mut known = cards.iter().filter(|card| card.printing.is_some());
        known.any(|card| TypeGroup::of(card.printing.as_ref()) == *group)
    };
    let finishes = [CardFinish::Nonfoil, CardFinish::Foil, CardFinish::Etched];
    let mut finishes = Vec::from(finishes);
    finishes.retain(|finish| cards.iter().any(|card| card.finish == *finish));
    // De um só, não há o que escolher.
    if finishes.len() < 2 {
        finishes.clear();
    }
    let printings = cards.iter().filter_map(|card| card.printing.as_ref());
    let tags = cards.iter().flat_map(|card| &card.tags);
    Kinds {
        types: TypeGroup::ALL.into_iter().filter(has_type).collect(),
        sets: distinct(printings.map(|printing| &*printing.set_code).collect()),
        tags: distinct(tags.map(|tag| &*tag.0).collect()),
        finishes,
        has_proxies: cards.iter().any(|card| card.proxy),
        has_trades: cards.iter().any(|card| card.for_trade),
    }
}

/// Cada um uma vez, em ordem.
fn distinct(mut texts: Vec<&str>) -> Vec<String> {
    texts.sort_unstable();
    texts.dedup();
    texts.into_iter().map(str::to_owned).collect()
}

/// Um trecho da lista.
#[derive(Clone, PartialEq)]
pub(crate) struct Section {
    pub(crate) title: &'static str,
    /// Todas as cartas e proxies do trecho, também as das linhas que não couberam. Os outros
    /// números ficam em zero.
    pub(crate) totals: Totals,
    /// As posições das cartas nas que foram lidas.
    pub(crate) cards: Vec<usize>,
}

/// Proxy se conta à parte, como o banco faz.
fn count(totals: &mut Totals, card: &CollectionCard) {
    let quantity = u64::from(card.quantity);
    if card.proxy {
        totals.proxies += quantity;
    } else {
        totals.copies += quantity;
    }
}

/// O fim da lista, para as cartas de que falta saber algo que o filtro pede.
pub(crate) const UNSURE: &str = "Podem servir ao filtro, mas faltam dados delas";

/// As cartas que passam no filtro. As de que não se sabe vão num trecho à parte, no fim.
pub(crate) fn sections(
    cards: &Cards,
    filter: &CardFilter,
    marks: &Marks,
    sort: SortMode,
    is_grouped: bool,
) -> Vec<Section> {
    let Cards { cards, index } = cards;
    let filter = CollectionFilter {
        card: filter.clone(),
        sets: marks.set.iter().cloned().collect(),
        finishes: marks.finishes.clone(),
        only_for_trade: marks.only_for_trade,
        only_pending: marks.only_pending,
        ..CollectionFilter::default()
    };
    let found = index.filter(cards, &filter);
    let sorted = |part: Vec<usize>| {
        let mut part: Vec<(usize, &CollectionCard)> =
            part.into_iter().map(|at| (at, &cards[at])).collect();
        sort_cards(&mut part, sort, |(_, card)| {
            let printing = card.printing.as_ref();
            SortableCard {
                name: &card.name,
                colors: printing.map(|_| printing_colors(printing, false)),
                is_land: is_land(printing),
                mana_value: printing.map(|printing| printing.mana_value),
                quantity: card.quantity.into(),
                set_code: printing.map(|printing| &*printing.set_code),
                added_at: card.added_at,
            }
        });
        part
    };
    let new = |title| Section {
        title,
        totals: Totals::default(),
        cards: Vec::new(),
    };
    let put = |section: &mut Section, at: usize| {
        count(&mut section.totals, &cards[at]);
        section.cards.push(at);
    };
    let mut parts: Vec<Section> = if is_grouped {
        let titles = TypeGroup::ALL.iter();
        titles.map(|group| new(group.label())).collect()
    } else {
        vec![new(sort.title())]
    };
    for (at, _) in sorted(found.cards) {
        let part = if is_grouped {
            let group = TypeGroup::of(cards[at].printing.as_ref());
            TypeGroup::ALL.iter().position(|other| *other == group)
        } else {
            Some(0)
        };
        put(&mut parts[part.unwrap_or_default()], at);
    }
    let mut unsure = new(UNSURE);
    for (at, _) in sorted(found.unsure) {
        put(&mut unsure, at);
    }
    parts.push(unsure);
    parts.retain(|part| !part.cards.is_empty());
    parts
}

/// O que se desenha: os trechos abertos, até onde cabe.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct Listed {
    pub(crate) sections: Vec<Section>,
    /// Quantas cartas há nas linhas desenhadas, se não couberam todas.
    pub(crate) cut: Option<Totals>,
}

/// Fecha o trecho das incertas, se é o caso, e corta o que passa de `most` linhas.
pub(crate) fn listed(
    mut sections: Vec<Section>,
    cards: &[CollectionCard],
    is_unsure_open: bool,
    most: usize,
) -> Listed {
    let mut room = most;
    let mut is_cut = false;
    for section in &mut sections {
        if section.title == UNSURE && !is_unsure_open {
            section.cards.clear();
        }
        is_cut |= section.cards.len() > room;
        section.cards.truncate(room);
        room -= section.cards.len();
    }
    let copies = || {
        let mut totals = Totals::default();
        for at in sections.iter().flat_map(|section| &section.cards) {
            count(&mut totals, &cards[*at]);
        }
        totals
    };
    let cut = is_cut.then(copies);
    Listed { sections, cut }
}

/// O que o filtro achou, para quem não vê os números dos trechos.
pub(crate) fn heard(sections: &[Section]) -> String {
    let mut sure = Totals::default();
    let mut text = String::new();
    for section in sections {
        if section.title == UNSURE {
            text = format!("{UNSURE}: {}", describe(section.totals));
        } else {
            sure.copies += section.totals.copies;
            sure.proxies += section.totals.proxies;
        }
    }
    if sure != Totals::default() {
        let end = if text.is_empty() { "" } else { ". " };
        text = format!("Encontradas: {}{end}{text}", describe(sure));
    }
    if text.is_empty() {
        text.push_str("Nenhuma carta encontrada");
    }
    text
}

/// A linha de baixo ou a de cima, também no trecho ao lado: o trecho e o lugar nele.
pub(crate) fn beside(
    lengths: &[usize],
    (section, place): (usize, usize),
    is_down: bool,
) -> Option<(usize, usize)> {
    if is_down {
        if place + 1 < *lengths.get(section)? {
            return Some((section, place + 1));
        }
        let next = (section + 1..lengths.len()).find(|at| lengths[*at] > 0)?;
        Some((next, 0))
    } else if place > 0 {
        Some((section, place - 1))
    } else {
        let before = (0..section).rev().find(|at| lengths[*at] > 0)?;
        Some((before, lengths[before] - 1))
    }
}

pub(crate) fn counted(count: u64, one: &str, many: &str) -> String {
    format!("{} {}", grouped(count), if count == 1 { one } else { many })
}

/// "230 cartas · 12 proxies", ou "Vazio".
pub(crate) fn describe(totals: Totals) -> String {
    if totals.copies + totals.proxies == 0 {
        return "Vazio".to_owned();
    }
    let text = counted(totals.copies, "carta", "cartas");
    if totals.proxies == 0 {
        return text;
    }
    format!("{text} · {}", counted(totals.proxies, "proxy", "proxies"))
}

pub(crate) fn different(totals: Totals) -> String {
    counted(totals.cards, "carta diferente", "cartas diferentes")
}

/// O número é de linhas: uma delas pode ter várias cópias.
pub(crate) fn pending(totals: Totals) -> String {
    counted(
        totals.pending,
        "item sem edição definida",
        "itens sem edição definida",
    )
}

pub(crate) fn finish_label(finish: CardFinish) -> &'static str {
    match finish {
        CardFinish::Nonfoil => "Comum",
        CardFinish::Foil => "Foil",
        CardFinish::Etched => "Etched",
    }
}

#[cfg(test)]
mod tests {
    use grimorio_core::{
        card_filter::CardFilter,
        card_sort::SortMode,
        collection::{CollectionCard, CollectionCardId, Totals},
        csv::{CardCondition, CardFinish},
    };

    use super::{Cards, Marks, UNSURE, beside, describe, heard, listed, pending, sections};

    fn card(name: &str, quantity: u32) -> CollectionCard {
        CollectionCard {
            id: CollectionCardId(name.to_owned()),
            location: None,
            name: name.to_owned(),
            quantity,
            finish: CardFinish::Nonfoil,
            condition: CardCondition::NearMint,
            proxy: false,
            for_trade: false,
            oracle_id: None,
            printing_id: None,
            printing: None,
            added_at: 0,
            tags: Vec::new(),
        }
    }

    #[test]
    fn unsure_cards_stay_closed_and_apart() {
        let cards = Cards::new(vec![card("Opt", 2), card("Cancel", 1), card("Ópio", 3)]);
        let filter = CardFilter {
            search: "op".to_owned(),
            ..CardFilter::default()
        };
        let found = sections(&cards, &filter, &Marks::default(), SortMode::Name, false);
        let titles: Vec<_> = found.iter().map(|section| section.title).collect();
        assert_eq!(titles, ["A → Z", UNSURE]);
        let copies = |at: usize| found[at].totals.copies;
        assert_eq!((copies(0), copies(1)), (5, 1));
        let closed = listed(found.clone(), &cards.cards, false, 100);
        assert_eq!(closed.sections[1].cards, Vec::<usize>::new());
        assert_eq!((closed.sections[1].totals.copies, closed.cut), (1, None));
        let open = listed(found, &cards.cards, true, 100);
        assert_eq!(open.sections[1].cards, [1]);
    }

    #[test]
    fn what_does_not_fit_is_cut_and_said() {
        let cards = Cards::new((0..5).map(|at| card(&format!("Carta {at}"), 2)).collect());
        let all = |most| {
            let found = sections(
                &cards,
                &CardFilter::default(),
                &Marks::default(),
                SortMode::Name,
                true,
            );
            listed(found, &cards.cards, true, most)
        };
        assert_eq!(all(5).cut, None);
        let cut = all(3);
        assert_eq!(cut.sections[0].cards.len(), 3);
        assert_eq!(cut.cut.map(|totals| totals.copies), Some(6));
        // O título continua a dizer quantas há.
        assert_eq!(cut.sections[0].totals.copies, 10);
    }

    #[test]
    fn proxies_are_told_apart_and_the_unsure_are_said() {
        let proxy = CollectionCard {
            proxy: true,
            ..card("Ópio", 3)
        };
        let cards = Cards::new(vec![card("Opt", 2), card("Cancel", 1), proxy]);
        let said = |search: &str, only_proxy| {
            let filter = CardFilter {
                search: search.to_owned(),
                only_proxy,
                ..CardFilter::default()
            };
            let found = sections(&cards, &filter, &Marks::default(), SortMode::Name, false);
            heard(&found)
        };
        assert_eq!(said("", false), "Encontradas: 3 cartas · 3 proxies");
        assert_eq!(said("", true), "Encontradas: 0 cartas · 3 proxies");
        let unsure = format!("{UNSURE}: 1 carta");
        assert_eq!(
            said("op", false),
            format!("Encontradas: 2 cartas · 3 proxies. {unsure}")
        );
        assert_eq!(
            said("zzz", false),
            format!("{UNSURE}: 3 cartas · 3 proxies")
        );
        assert_eq!(heard(&[]), "Nenhuma carta encontrada");
    }

    #[test]
    fn the_arrows_go_through_the_sections() {
        let lengths = [2, 0, 3];
        assert_eq!(beside(&lengths, (0, 0), true), Some((0, 1)));
        assert_eq!(beside(&lengths, (0, 1), true), Some((2, 0)));
        assert_eq!(beside(&lengths, (2, 0), false), Some((0, 1)));
        assert_eq!(beside(&lengths, (0, 0), false), None);
        assert_eq!(beside(&lengths, (2, 2), true), None);
    }

    #[test]
    fn numbers_say_what_they_count() {
        let totals = Totals {
            copies: 1_200,
            proxies: 1,
            cards: 800,
            pending: 1,
        };
        assert_eq!(describe(totals), "1.200 cartas · 1 proxy");
        assert_eq!(pending(totals), "1 item sem edição definida");
        assert_eq!(describe(Totals::default()), "Vazio");
    }
}
