//! O que a lista da coleção mostra: as cartas lidas, filtradas, em ordem e em trechos.

use std::{collections::BTreeMap, sync::Mutex};

use grimorio_core::{
    card_filter::{CardFilter, CollectionFilter, CollectionIndex, printing_colors},
    card_meta::{TypeGroup, is_land},
    card_sort::{SortMode, SortableCard, sort_cards},
    collection::{CollectionCard, CollectionWritten, Place, Totals},
    csv::CardFinish,
    text::normalize_name,
};

use crate::browser::grouped;

/// As cartas lidas, com o que a busca e a ordem precisam delas.
pub(crate) struct Cards {
    pub(crate) all: Vec<CollectionCard>,
    index: CollectionIndex,
    /// A última ordem pedida, com todas as cartas. Pôr em ordem é o mais lento de tudo, e assim
    /// não se repete a cada letra da busca nem a cada mudança.
    order: Mutex<Option<Order>>,
}

/// As posições das cartas, na ordem deste critério.
type Order = (SortMode, Vec<usize>);

/// Mudaram mais linhas do que isto? A ordem se faz de novo.
const MOST_MOVED: usize = 200;

impl Cards {
    pub(crate) fn new(cards: Vec<CollectionCard>) -> Self {
        let index = CollectionIndex::new(&cards, None);
        Self {
            all: cards,
            index,
            order: Mutex::default(),
        }
    }

    /// Com o que uma gravação mudou. `place` é o lugar de que são as cartas.
    pub(crate) fn changed(&self, written: &CollectionWritten, place: &Place) -> Self {
        let mut new = by_key(&written.changed);
        for id in &written.removed {
            new.insert(&*id.0, None);
        }
        // Cada carta, e onde ela estava.
        let mut lines: Vec<(Option<usize>, &CollectionCard)> = Vec::new();
        for (at, card) in self.all.iter().enumerate() {
            let card = new.remove(&*card.id.0).unwrap_or(Some(card));
            lines.extend(card.map(|card| (Some(at), card)));
        }
        lines.retain(|(_, card)| is_in(card, place));
        let kept = lines.len();
        let new = new.into_values().flatten().map(|card| (None, card));
        lines.extend(new.filter(|(_, card)| is_in(card, place)));
        if lines.len() > kept {
            // Como o banco as traz.
            lines.sort_by_key(|(_, card)| card.added_at);
        }
        let is_known = |at: &usize, card: &CollectionCard| {
            let old = &self.all[*at];
            std::ptr::eq(old, card) || old.name == card.name && old.printing == card.printing
        };
        let was: Vec<_> = lines
            .iter()
            .map(|(at, card)| at.filter(|at| is_known(at, card)))
            .collect();
        let cards: Vec<_> = lines.into_iter().map(|(_, card)| card.clone()).collect();
        let order = self.order.lock().ok();
        let order = order.and_then(|order| self.moved(order.as_ref()?, &cards, &was));
        Self {
            index: self.index.changed(&cards, &was),
            all: cards,
            order: Mutex::new(order),
        }
    }

    /// A ordem de antes, com cada carta que mudou no lugar novo. `None` se são muitas.
    fn moved(
        &self,
        (sort, order): &Order,
        cards: &[CollectionCard],
        was: &[Option<usize>],
    ) -> Option<Order> {
        let mut now = vec![None; self.all.len()];
        let mut moved = Vec::new();
        for (at, card) in cards.iter().enumerate() {
            let is_still = |old: &usize| {
                let old = &self.all[*old];
                old.quantity == card.quantity && old.added_at == card.added_at
            };
            match was[at].filter(is_still) {
                Some(old) => now[old] = Some(at),
                None => moved.push(at),
            }
        }
        if moved.len() > MOST_MOVED {
            return None;
        }
        let mut order: Vec<usize> = order.iter().filter_map(|old| now[*old]).collect();
        for at in moved {
            // As empatadas ficam na ordem em que foram lidas.
            let is_before = |other: &usize| {
                let mut pair = [at.min(*other), at.max(*other)];
                in_order(&mut pair, *sort, cards);
                pair[0] == *other
            };
            let place = order.partition_point(is_before);
            order.insert(place, at);
        }
        Some((*sort, order))
    }

    /// Passa por todas as posições, na ordem do critério.
    fn each_in_order(&self, sort: SortMode, mut each: impl FnMut(usize)) {
        let Ok(mut order) = self.order.lock() else {
            return;
        };
        if order.as_ref().is_none_or(|(old, _)| *old != sort) {
            let mut all: Vec<usize> = (0..self.all.len()).collect();
            in_order(&mut all, sort, &self.all);
            *order = Some((sort, all));
        }
        for at in order.iter().flat_map(|(_, order)| order) {
            each(*at);
        }
    }

    pub(crate) fn find(&self, id: &str) -> Option<&CollectionCard> {
        self.all.iter().find(|card| card.id.0 == id)
    }
}

/// Põe estas posições na ordem do critério.
fn in_order(places: &mut [usize], sort: SortMode, cards: &[CollectionCard]) {
    let mut lines: Vec<_> = places.iter().map(|at| (*at, &cards[*at])).collect();
    sort_cards(&mut lines, sort, |(_, card)| {
        let printing = card.printing.as_ref();
        SortableCard {
            name: card.shown_name(),
            colors: printing.map(|_| printing_colors(printing, false)),
            is_land: is_land(printing),
            mana_value: printing.map(|printing| printing.mana_value),
            quantity: card.quantity.into(),
            set_code: printing.map(|printing| &*printing.set_code),
            added_at: card.added_at,
        }
    });
    for (place, (at, _)) in places.iter_mut().zip(lines) {
        *place = at;
    }
}

/// A linha é deste lugar?
pub(crate) fn is_in(card: &CollectionCard, place: &Place) -> bool {
    match place {
        Place::Everywhere => true,
        Place::Unplaced => card.location.is_none(),
        Place::Location(id) => card.location.as_ref() == Some(id),
    }
}

/// As linhas pela chave.
pub(crate) fn by_key(cards: &[CollectionCard]) -> BTreeMap<&str, Option<&CollectionCard>> {
    // Uma a uma: o `collect` traria para a página uma ordenação só dele.
    let mut lines = BTreeMap::new();
    for card in cards {
        lines.insert(&*card.id.0, Some(card));
    }
    lines
}

/// A linha que ficou no lugar da que se juntou a ela: a mesma carta, com as mesmas marcas.
pub(crate) fn is_same(one: &CollectionCard, other: &CollectionCard) -> bool {
    let is_card = match (&one.printing_id, &other.printing_id) {
        // Como o banco compara.
        (None, None) => normalize_name(&one.name) == normalize_name(&other.name),
        (one, other) => one == other,
    };
    let marks = |card: &CollectionCard| (card.finish, card.condition, card.proxy, card.for_trade);
    is_card && marks(one) == marks(other)
}

/// Quantas cartas e proxies há nestas linhas.
pub(crate) fn copies<'a>(cards: impl IntoIterator<Item = &'a CollectionCard>) -> Totals {
    let mut totals = Totals::default();
    for card in cards {
        count(&mut totals, card);
    }
    totals
}

/// Os filtros da coleção que o deck não tem.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct Marks {
    pub(crate) set: Option<String>,
    pub(crate) lang: Option<String>,
    pub(crate) finishes: Vec<CardFinish>,
    pub(crate) only_for_trade: bool,
    pub(crate) only_pending: bool,
}

/// O que há nas cartas para filtrar: o que não existe em nenhuma não vira botão.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct Kinds {
    pub(crate) types: Vec<TypeGroup>,
    pub(crate) sets: Vec<String>,
    /// Os códigos.
    pub(crate) langs: Vec<String>,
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
    let printings = || cards.iter().filter_map(|card| card.printing.as_ref());
    let tags = cards.iter().flat_map(|card| &card.tags);
    Kinds {
        types: TypeGroup::ALL.into_iter().filter(has_type).collect(),
        sets: distinct(printings().map(|printing| &*printing.set_code).collect()),
        langs: distinct(printings().map(|printing| &*printing.lang).collect()),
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
    let read = cards;
    let Cards {
        all: cards, index, ..
    } = read;
    let filter = CollectionFilter {
        card: filter.clone(),
        sets: marks.set.iter().cloned().collect(),
        langs: marks.lang.iter().cloned().collect(),
        finishes: marks.finishes.clone(),
        only_for_trade: marks.only_for_trade,
        only_pending: marks.only_pending,
        ..CollectionFilter::default()
    };
    let found = index.filter(cards, &filter);
    let mut is_found = vec![None; cards.len()];
    for at in found.cards {
        is_found[at] = Some(true);
    }
    for at in found.unsure {
        is_found[at] = Some(false);
    }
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
    let mut unsure = new(UNSURE);
    read.each_in_order(sort, |at| match is_found[at] {
        Some(true) => {
            let part = if is_grouped {
                let group = TypeGroup::of(cards[at].printing.as_ref());
                TypeGroup::ALL.iter().position(|other| *other == group)
            } else {
                Some(0)
            };
            put(&mut parts[part.unwrap_or_default()], at);
        }
        Some(false) => put(&mut unsure, at),
        None => {}
    });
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
    let drawn = || {
        let places = sections.iter().flat_map(|section| &section.cards);
        copies(places.map(|at| &cards[*at]))
    };
    let cut = is_cut.then(drawn);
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
        card_filter::{CardFilter, CollectionFilter},
        card_sort::SortMode,
        collection::{
            CollectionCard, CollectionCardId, CollectionWritten, LocationId, Place, Totals,
        },
        csv::{CardCondition, CardFinish},
        decks::Printing,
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
    fn a_write_changes_only_what_is_here() {
        let place = Place::Location(LocationId("azul".to_owned()));
        let there = |name: &str, quantity, location: &str| CollectionCard {
            location: Some(LocationId(location.to_owned())),
            ..card(name, quantity)
        };
        let names = ["Opt", "Cancel", "Ópio", "Negate"];
        let cards = Cards::new(names.map(|name| there(name, 2, "azul")).into());
        let written = CollectionWritten {
            changed: vec![
                there("Opt", 3, "azul"),
                there("Cancel", 2, "caixa"),
                there("Choque", 1, "azul"),
                there("Outra", 9, "caixa"),
            ],
            removed: vec![CollectionCardId("Negate".to_owned())],
            ..CollectionWritten::default()
        };
        let cards = cards.changed(&written, &place).all;
        let found: Vec<_> = cards
            .iter()
            .map(|card| (&*card.name, card.quantity))
            .collect();
        assert_eq!(found, [("Opt", 3), ("Ópio", 2), ("Choque", 1)]);
    }

    /// A lista vai pelo nome que a tela mostra, e a ficha que chega muda a carta de lugar.
    #[test]
    fn the_order_is_by_the_name_shown() {
        let sheet = Printing {
            id: "a".to_owned(),
            oracle_id: "o".to_owned(),
            set_code: "s".to_owned(),
            collector_number: "1".to_owned(),
            lang: "pt".to_owned(),
            name: "Opt".to_owned(),
            printed_name: Some("Alternativa".to_owned()),
            type_line: "Instant".to_owned(),
            oracle_text: String::new(),
            mana_cost: String::new(),
            mana_value: 1.0,
            colors: Vec::new(),
            color_identity: Vec::new(),
            layout: "normal".to_owned(),
            has_back: false,
        };
        let order = |cards: &Cards| {
            let mut names = Vec::new();
            cards.each_in_order(SortMode::Name, |at| {
                names.push(cards.all[at].shown_name().to_owned());
            });
            names
        };
        let cards = ["Cancel", "Opt", "Negate"].map(|name| card(name, 1));
        let cards = Cards::new(cards.into());
        assert_eq!(order(&cards), ["Cancel", "Negate", "Opt"]);
        let written = CollectionWritten {
            changed: vec![CollectionCard {
                printing: Some(sheet),
                ..card("Opt", 1)
            }],
            ..CollectionWritten::default()
        };
        let cards = cards.changed(&written, &Place::Everywhere);
        assert_eq!(order(&cards), ["Alternativa", "Cancel", "Negate"]);
        assert_eq!(cards.all[1].name, "Opt", "o gravado não muda");
    }

    /// A ordem que se aproveita é a mesma que se faria de novo.
    #[test]
    fn the_kept_order_is_the_new_one() {
        let one = |name: &str, quantity, added_at| CollectionCard {
            added_at,
            ..card(name, quantity)
        };
        let named = |id: &str, name: &str, quantity, added_at| CollectionCard {
            id: CollectionCardId(id.to_owned()),
            ..one(name, quantity, added_at)
        };
        let cards = vec![
            one("Opt", 2, 1),
            one("Cancel", 1, 2),
            named("a", "Ópio", 3, 3),
            named("b", "Ópio", 3, 4),
            one("Negate", 3, 5),
        ];
        let writes = [
            (vec![one("Opt", 3, 1)], vec!["Cancel"]),
            (vec![one("Cancel", 1, 2), named("c", "Ópio", 3, 3)], vec![]),
            (vec![named("a", "Zumbi", 3, 3)], vec!["b", "Opt"]),
            (vec![one("Negate", 1, 5), one("Opt", 1, 1)], vec!["a"]),
        ];
        for sort in SortMode::ALL {
            let list = |cards: &Cards| {
                let (filter, marks) = (CardFilter::default(), Marks::default());
                sections(cards, &filter, &marks, sort, false)
            };
            let mut cards = Cards::new(cards.clone());
            list(&cards);
            for (changed, removed) in writes.clone() {
                let removed = removed.into_iter().map(str::to_owned);
                let written = CollectionWritten {
                    changed,
                    removed: removed.map(CollectionCardId).collect(),
                    ..CollectionWritten::default()
                };
                cards = cards.changed(&written, &Place::Everywhere);
                assert!(cards.order.lock().unwrap().is_some());
                assert!(list(&cards) == list(&Cards::new(cards.all.clone())));
                let filter = CollectionFilter {
                    card: CardFilter {
                        search: "opio".to_owned(),
                        ..CardFilter::default()
                    },
                    ..CollectionFilter::default()
                };
                let found = |cards: &Cards| cards.index.filter(&cards.all, &filter).cards;
                assert_eq!(found(&cards), found(&Cards::new(cards.all.clone())));
            }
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
        let closed = listed(found.clone(), &cards.all, false, 100);
        assert_eq!(closed.sections[1].cards, Vec::<usize>::new());
        assert_eq!((closed.sections[1].totals.copies, closed.cut), (1, None));
        let open = listed(found, &cards.all, true, 100);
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
            listed(found, &cards.all, true, most)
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
