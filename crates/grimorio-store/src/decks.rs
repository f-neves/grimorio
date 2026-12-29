//! Casos de uso dos decks. O contrato de cada um está em
//! `grimorio_core::decks::DeckStore`.

use std::collections::{BTreeMap, BTreeSet};

use grimorio_core::card_meta::{Color, uses_color_identity};
use grimorio_core::csv::CardFinish;
use grimorio_core::deck_import::CardZone;
use grimorio_core::decks::{
    CardKey, CardsWritten, Deck, DeckCard, DeckCardId, DeckChange, DeckId, DeckSummary,
    DeckWritten, LeftOut, NewDeckCard, NewLine, NewPrinting, Part, Printing, PrintingChange,
    add_lines, group_cards, limit_of, over_limit, room_for, sum_parts,
};
use grimorio_core::format_rules::CopyLimit;
use grimorio_core::import::ImportLine;
use grimorio_core::storage::StoreError;
use grimorio_core::tags::TagEdit;
use grimorio_core::text::normalize_name;
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::lines::{
    NOW, UUID, add_quantity, check_printing, check_sum, edit_tags, filled, keep_history,
    merge_tags, point_to, remove, reorder, too_many, unique,
};
use crate::names::{Named, find_cards, forget, forget_name};
use crate::rows::{DECK_CARD, deck_card, save_printing};
use crate::tags::check_edit;
use crate::{Outcome, Store, failed};

const TABLE: &str = "deck_cards";

impl Store {
    pub fn list_decks(&self) -> Outcome<Vec<DeckSummary>> {
        summaries(&self.conn, None)
    }

    pub fn read_deck(&self, deck: &DeckId) -> Outcome<Deck> {
        Ok(Deck {
            summary: summary(&self.conn, deck)?,
            cards: deck_cards(&self.conn, deck)?,
        })
    }

    pub fn create_deck(&mut self, name: &str, format: Option<&str>) -> Outcome<DeckSummary> {
        let name = filled(name).ok_or_else(|| StoreError::Invalid("deck sem nome".into()))?;
        self.write(|tx| {
            let id = tx
                .query_row(
                    &format!(
                        "INSERT INTO decks (id, name, format, sort_order, created_at)
                         SELECT {UUID}, ?1, ?2, COALESCE(MIN(sort_order), 0) - 1, {NOW}
                         FROM decks WHERE deleted_at IS NULL
                         RETURNING id"
                    ),
                    params![name, format.and_then(filled)],
                    |row| row.get(0).map(DeckId),
                )
                .map_err(failed)?;
            summary(tx, &id)
        })
    }

    pub fn update_deck(&mut self, deck: &DeckId, change: &DeckChange) -> Outcome<DeckWritten> {
        self.write(|tx| {
            let set = |column: &str, value: &dyn rusqlite::ToSql| {
                let sql =
                    format!("UPDATE decks SET {column} = ?2 WHERE id = ?1 AND deleted_at IS NULL");
                tx.execute(&sql, params![deck.0, value]).map_err(failed)
            };
            match change {
                DeckChange::Name(name) => set(
                    "name",
                    &filled(name).ok_or_else(|| StoreError::Invalid("deck sem nome".into()))?,
                )?,
                DeckChange::Format(format) => set("format", &format.as_deref().and_then(filled))?,
                DeckChange::Cover(printing) => set("cover_id", printing)?,
                DeckChange::Virtual(is_virtual) => set("is_virtual", is_virtual)?,
            };
            let summary = summary(tx, deck)?;
            let over_limit = if matches!(change, DeckChange::Format(_)) {
                let cards = deck_cards(tx, deck)?;
                over_limit(summary.format.as_deref(), &cards, |_| true)
            } else {
                Vec::new()
            };
            Ok(DeckWritten {
                deck: summary,
                over_limit,
            })
        })
    }

    pub fn reorder_decks(&mut self, decks: &[DeckId]) -> Outcome<()> {
        self.write(|tx| {
            let ids: Vec<&str> = decks.iter().map(|deck| &*deck.0).collect();
            reorder(tx, "decks", &ids)
        })
    }

    /// Marca só o deck: as cartas e os nomes aprendidos ficam escondidos por ele (ADR 0006).
    pub fn delete_deck(&mut self, deck: &DeckId) -> Outcome<()> {
        self.write(|tx| {
            let sql =
                format!("UPDATE decks SET deleted_at = {NOW} WHERE id = ?1 AND deleted_at IS NULL");
            match tx.execute(&sql, [&deck.0]).map_err(failed)? {
                0 => Err(StoreError::NotFound),
                _ => Ok(()),
            }
        })
    }

    pub fn add_card(&mut self, deck: &DeckId, card: &NewDeckCard) -> Outcome<CardsWritten> {
        self.write(|tx| add(tx, deck, std::slice::from_ref(card), |error, _| error))
    }

    /// Soma a lista ao deck. Cada carta entra como em [`Store::add_card`], na ordem.
    pub fn add_cards(&mut self, deck: &DeckId, cards: &[NewDeckCard]) -> Outcome<CardsWritten> {
        if cards.is_empty() {
            return Ok(CardsWritten::default());
        }
        self.write(|tx| {
            add(tx, deck, cards, |error, at| {
                in_card(error, at + 1, &cards[at].name)
            })
        })
    }

    pub fn set_card_quantity(&mut self, card: &DeckCardId, quantity: u32) -> Outcome<CardsWritten> {
        self.write(|tx| {
            let card = read_card(tx, card)?;
            let mut touched = Touched::default();
            if quantity == 0 {
                remove(tx, TABLE, &card.id.0)?;
                touched.removed(&card);
            } else {
                let grows = quantity.saturating_sub(card.quantity);
                let mut fit = Fit::new(tx, &card.deck_id)?;
                let line = Line {
                    quantity: quantity - (grows - fit.take(&card, card.zone, grows)),
                    ..Line::of(&card)
                };
                touched.left_out = fit.left_out();
                if line.quantity != card.quantity || grows == 0 {
                    place(tx, &card.id, &line)?;
                    touched.changed(card.id);
                }
            }
            touched.finish(tx)
        })
    }

    pub fn remove_cards(&mut self, cards: &[DeckCardId]) -> Outcome<CardsWritten> {
        self.write(|tx| {
            let mut touched = Touched::default();
            for id in unique(cards) {
                let card = read_card(tx, id)?;
                remove(tx, TABLE, &card.id.0)?;
                touched.removed(&card);
            }
            touched.finish(tx)
        })
    }

    pub fn clear_deck(&mut self, deck: &DeckId) -> Outcome<CardsWritten> {
        self.write(|tx| {
            summary(tx, deck)?;
            let mut touched = Touched::default();
            for card in deck_cards(tx, deck)? {
                remove(tx, TABLE, &card.id.0)?;
                touched.removed(&card);
            }
            touched.finish(tx)
        })
    }

    pub fn move_cards(&mut self, cards: &[DeckCardId], zone: CardZone) -> Outcome<CardsWritten> {
        self.write(|tx| {
            let mut touched = Touched::default();
            let (mut edits, mut split) = (Vec::new(), Vec::new());
            let mut fits: BTreeMap<DeckId, Fit> = BTreeMap::new();
            for id in unique(cards) {
                let card = read_card(tx, id)?;
                let mut line = Line {
                    zone,
                    ..Line::of(&card)
                };
                if card.zone == CardZone::Maybe && zone != CardZone::Maybe {
                    if !fits.contains_key(&card.deck_id) {
                        fits.insert(card.deck_id.clone(), Fit::new(tx, &card.deck_id)?);
                    }
                    let fit = fits.get_mut(&card.deck_id).ok_or(StoreError::NotFound)?;
                    line.quantity = fit.take(&card, zone, card.quantity);
                }
                match line.quantity {
                    0 => {}
                    all if all == card.quantity => edits.push((card, line)),
                    _ => split.push((card, line)),
                }
            }
            touched.left_out = fits.values().flat_map(Fit::left_out).collect();
            rewrite(tx, edits, &mut touched)?;
            // O que cabe vai, e o resto fica na linha do maybeboard, com o id dela.
            for (card, line) in split {
                let rest = Line {
                    quantity: card.quantity - line.quantity,
                    ..Line::of(&card)
                };
                place(tx, &card.id, &rest)?;
                let id = put(tx, &card.deck_id, &line)?;
                merge_tags(tx, TABLE, &card.id.0, &id.0)?;
                touched.changed(card.id);
                touched.changed(id);
            }
            touched.finish(tx)
        })
    }

    pub fn set_cards_proxy(&mut self, cards: &[DeckCardId], proxy: bool) -> Outcome<CardsWritten> {
        self.write(|tx| {
            let edits = unique(cards).map(|id| {
                let card = read_card(tx, id)?;
                let line = Line {
                    proxy,
                    ..Line::of(&card)
                };
                Ok((card, line))
            });
            let mut touched = Touched::default();
            rewrite(tx, edits.collect::<Outcome<_>>()?, &mut touched)?;
            touched.finish(tx)
        })
    }

    pub fn tag_cards(&mut self, cards: &[DeckCardId], edit: &TagEdit) -> Outcome<CardsWritten> {
        self.write(|tx| {
            check_edit(tx, edit)?;
            let mut touched = Touched::default();
            for id in unique(cards) {
                read_card(tx, id)?;
                if edit_tags(tx, TABLE, &id.0, edit)? {
                    touched.changed.push(id.clone());
                }
            }
            touched.finish(tx)
        })
    }

    pub fn set_card_printings(&mut self, changes: &[PrintingChange]) -> Outcome<CardsWritten> {
        let ids: BTreeSet<_> = changes.iter().map(|change| &change.card).collect();
        if ids.len() < changes.len() {
            return Err(StoreError::Invalid(
                "duas edições para a mesma linha".into(),
            ));
        }
        self.write(|tx| {
            let mut touched = Touched::default();
            let (changes, left_out) = fitting(tx, changes)?;
            touched.left_out = left_out;
            for change in &changes {
                let deck = read_card(tx, &change.card)?.deck_id;
                touched.save_printing(tx, &deck, &change.printing)?;
            }
            let edits = changes.iter().map(|change| {
                let card = read_card(tx, &change.card)?;
                let name = match &change.name {
                    Some(name) => {
                        filled(name).ok_or_else(|| StoreError::Invalid("carta sem nome".into()))?
                    }
                    None => &card.name,
                };
                if let Some(old) = &card.oracle_id {
                    if *old != change.printing.oracle_id {
                        forget(tx, &card.deck_id, old)?;
                    } else if normalize_name(name) != normalize_name(&card.name) {
                        let corrected = (card.deck_id.clone(), old.clone(), card.name.clone());
                        touched.corrected.push(corrected);
                    }
                }
                let line = Line {
                    name: name.to_owned(),
                    printing_id: Some(change.printing.id.clone()),
                    oracle_id: Some(change.printing.oracle_id.clone()),
                    finish: change.finish.unwrap_or(card.finish),
                    ..Line::of(&card)
                };
                Ok((card, line))
            });
            let edits = edits.collect::<Outcome<_>>()?;
            rewrite(tx, edits, &mut touched)?;
            touched.finish(tx)
        })
    }

    pub fn replace_cards(&mut self, deck: &DeckId, cards: &[NewDeckCard]) -> Outcome<CardsWritten> {
        self.write(|tx| {
            let format = summary(tx, deck)?.format;
            let mut touched = Touched::default();
            for new in cards.iter().filter_map(|card| card.printing.as_ref()) {
                touched.save_printing(tx, deck, new.printing())?;
            }
            let current = deck_cards(tx, deck)?;
            let (cited, left_out) = cite(tx, deck, format.as_deref(), &current, cards)?;
            touched.left_out = left_out;
            for cited in cited {
                let Plan { lines, gone } = cited.plan();
                for (old, _) in &gone {
                    remove(tx, TABLE, &old.id.0)?;
                    touched.removed(old);
                }
                let mut ids = Vec::new();
                for next in &lines {
                    let (id, mut wrote) = match next.row {
                        Some(row) if Line::of(row) == next.line => (row.id.clone(), false),
                        Some(row) => {
                            place(tx, &row.id, &next.line)?;
                            (row.id.clone(), true)
                        }
                        None => (put(tx, deck, &next.line)?, true),
                    };
                    // Trocar a edição pela lista não perde as etiquetas da carta.
                    for (old, _) in gone.iter().filter(|(old, _)| next.receives(old)) {
                        wrote |= merge_tags(tx, TABLE, &old.id.0, &id.0)?;
                    }
                    if wrote {
                        touched.changed(id.clone());
                    }
                    ids.push(id);
                }
                for (old, to) in gone {
                    if let Some(to) = to {
                        point_to(tx, TABLE, &old.id.0, &ids[to].0)?;
                    }
                }
            }
            touched.finish(tx)
        })
    }
}

/// Uma carta citada pela lista importada, numa zona.
#[derive(Default)]
struct Cited<'a> {
    /// As linhas da lista, na ordem dela.
    asked: Vec<Known<'a>>,
    /// As linhas que o deck já tem.
    old: Vec<Known<'a>>,
}

/// Como uma carta fica depois da importação.
struct Plan<'a> {
    lines: Vec<Next<'a>>,
    /// As linhas do deck que saem, e a posição da que ficou com as cópias. Sem
    /// ela, a linha foi só reduzida a zero.
    gone: Vec<(&'a DeckCard, Option<usize>)>,
}

/// Uma linha como ela fica, com a do deck que ela reaproveita.
struct Next<'a> {
    line: Line,
    row: Option<&'a DeckCard>,
}

impl Next<'_> {
    /// Quantas cópias a linha ganha.
    fn growth(&self) -> u32 {
        let had = self.row.map_or(0, |row| row.quantity);
        self.line.quantity.saturating_sub(had)
    }

    /// A linha que sai pode ter passado cópias para esta?
    fn receives(&self, gone: &DeckCard) -> bool {
        self.line.proxy == gone.proxy && self.growth() > 0
    }
}

/// Uma linha da lista ou do deck, com o que se sabe da carta.
struct Known<'a> {
    line: Line,
    key: CardKey,
    printing: Option<&'a Printing>,
    /// A edição que a lista só sugere. A `line` fica sem ela.
    suggestion: Option<&'a Printing>,
    /// A linha do deck, se for de lá.
    row: Option<&'a DeckCard>,
}

impl<'a> Known<'a> {
    fn asked(card: &'a NewDeckCard) -> Outcome<Self> {
        let mut line = Line::new(card)?;
        let printing = card.printing.as_ref().map(NewPrinting::printing);
        let key = line.key(printing);
        let suggestion = card.printing.as_ref().and_then(NewPrinting::suggestion);
        if suggestion.is_some() {
            line.printing_id = None;
            line.oracle_id = None;
        }
        Ok(Self {
            line,
            key,
            printing,
            suggestion,
            row: None,
        })
    }

    fn of(row: &'a DeckCard) -> Self {
        let line = Line::of(row);
        let printing = row.printing.as_ref();
        Self {
            key: line.key(printing),
            line,
            printing,
            suggestion: None,
            row: Some(row),
        }
    }

    /// A linha na edição sugerida, se houver uma.
    fn suggested(&self) -> Option<Line> {
        self.suggestion.map(|printing| Line {
            printing_id: Some(printing.id.clone()),
            oracle_id: Some(printing.oracle_id.clone()),
            ..self.line.clone()
        })
    }

    fn is_identified(&self) -> bool {
        self.line.printing_id.is_some()
    }

    fn named(&self) -> Named<'_> {
        Named {
            zone: ZONES
                .iter()
                .position(|zone| *zone == self.line.zone)
                .unwrap_or(0),
            name: &self.line.name,
            key: &self.key,
            printing: self.printing,
        }
    }
}

/// Reúne a lista por zona e carta, com o que o deck já tem de cada uma. Da lista vem o que cabe no
/// limite do formato, e o que sobrou volta à parte.
fn cite<'a>(
    conn: &Connection,
    deck: &DeckId,
    format: Option<&str>,
    current: &'a [DeckCard],
    cards: &'a [NewDeckCard],
) -> Outcome<(Vec<Cited<'a>>, Vec<LeftOut>)> {
    let mut lines = Vec::new();
    // A lista vem antes do deck: a carta que ela não abriu fica de fora.
    for card in cards {
        lines.push(Known::asked(card)?);
    }
    for row in current {
        lines.push(Known::of(row));
    }
    let named: Vec<_> = lines.iter().map(Known::named).collect();
    let found = find_cards(conn, deck, &named)?;
    let left_out = fit_list(format, deck, &mut lines, cards, current, &found);
    let places: Vec<_> = named.iter().map(|line| line.zone).collect();
    let mut order = Vec::new();
    let mut all: BTreeMap<(usize, usize), Cited<'a>> = BTreeMap::new();
    for ((line, card), place) in lines.into_iter().zip(found).zip(places) {
        if line.line.quantity == 0 {
            continue;
        }
        let place = (place, card);
        if line.row.is_none() && !all.contains_key(&place) {
            order.push(place);
            all.insert(place, Cited::default());
        }
        if let Some(cited) = all.get_mut(&place) {
            if line.row.is_none() {
                cited.asked.push(line);
            } else {
                cited.old.push(line);
            }
        }
    }
    for cited in all.values_mut() {
        cited.put_faces_first();
    }
    let cited = order.iter().filter_map(|place| all.remove(place));
    Ok((cited.collect(), left_out))
}

/// Corta na lista o que não cabe no limite do formato, do fim para o começo. `lines` são as da
/// lista e depois as do deck, e `found` diz de que carta é cada uma.
///
/// A lista diz quanto a carta tem em cada zona: as linhas do deck na zona citada contam por ela, e
/// as das outras zonas ficam. O que a carta já tinha no deck é dela, ainda que passe do limite. Se
/// numa zona não coube nada, a zona fica como estava, e a conta recomeça com ela.
fn fit_list(
    format: Option<&str>,
    deck: &DeckId,
    lines: &mut [Known<'_>],
    cards: &[NewDeckCard],
    current: &[DeckCard],
    found: &[usize],
) -> Vec<LeftOut> {
    let line = || NewLine {
        id: DeckCardId(String::new()),
        deck_id: deck.clone(),
        added_at: 0,
    };
    let asked: Vec<_> = cards.iter().map(|card| card.line(line())).collect();
    let all: Vec<_> = asked.iter().chain(current).collect();
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (at, group) in same_cards(&all, found).into_iter().enumerate() {
        if all[at].zone != CardZone::Maybe {
            groups.entry(group).or_default().push(at);
        }
    }
    let mut left_out = Vec::new();
    for places in groups.values().filter(|places| places[0] < asked.len()) {
        let same: Vec<_> = places.iter().map(|&at| all[at]).collect();
        let CopyLimit::AtMost(limit) = limit_of(format, &same) else {
            continue;
        };
        let (new, old): (Vec<usize>, Vec<usize>) = places.iter().partition(|&&at| at < asked.len());
        let sum = |of: &mut dyn Iterator<Item = usize>| -> u64 {
            of.map(|at| u64::from(all[at].quantity)).sum()
        };
        let most = sum(&mut old.iter().copied()).max(u64::from(limit));
        let place = |at: usize| (all[at].zone.code(), found[at]);
        // Os lugares da lista em que nada coube.
        let mut refused = BTreeSet::new();
        let fitted = loop {
            let is_cited = |at: usize| {
                let mut same = new.iter().filter(|&&new| place(new) == place(at));
                !refused.contains(&place(at)) && same.next().is_some()
            };
            let mut stays = old.iter().copied().filter(|&at| !is_cited(at));
            let mut room = most - sum(&mut stays);
            let mut fitted: BTreeMap<usize, u32> = BTreeMap::new();
            for &at in new.iter().filter(|&&at| is_cited(at)) {
                fitted.insert(at, take(&mut room, all[at].quantity));
            }
            let entered: BTreeSet<_> = fitted
                .iter()
                .filter(|(_, quantity)| **quantity > 0)
                .map(|(&at, _)| place(at))
                .collect();
            let lost = fitted.keys().map(|&at| place(at));
            let lost: Vec<_> = lost.filter(|place| !entered.contains(place)).collect();
            if lost.is_empty() {
                break fitted;
            }
            refused.extend(lost);
        };
        let mut sums = LeftOut {
            deck_id: deck.clone(),
            name: all[new[0]].name.clone(),
            entered: 0,
            left_out: 0,
            limit,
        };
        for &at in &new {
            let entered = fitted.get(&at).copied().unwrap_or_default();
            sums.entered = sums.entered.saturating_add(entered);
            let rest = all[at].quantity - entered;
            sums.left_out = sums.left_out.saturating_add(rest);
            lines[at].line.quantity = entered;
        }
        if sums.left_out > 0 {
            left_out.push((new[0], sums));
        }
    }
    left_out.sort_by_key(|(at, _)| *at);
    left_out.into_iter().map(|(_, left)| left).collect()
}

/// De que carta é cada linha: as que o limite conta juntas, e as que a importação junta.
fn same_cards(all: &[&DeckCard], found: &[usize]) -> Vec<usize> {
    let keys: Vec<_> = all.iter().map(|card| card.key()).collect();
    let mut groups = group_cards(&keys);
    let mut firsts = BTreeMap::new();
    for (at, card) in found.iter().enumerate() {
        let first = groups[*firsts.entry(card).or_insert(at)];
        let own = groups[at];
        if own != first {
            for group in &mut groups {
                if *group == own {
                    *group = first;
                }
            }
        }
    }
    groups
}

/// As trocas de edição que valem. A linha que vira outra carta e não cabe no limite do formato
/// fica como estava, inteira. Outra edição da mesma carta sempre vale, e a pendente que se
/// identifica também: ela já estava no deck.
fn fitting(
    conn: &Connection,
    changes: &[PrintingChange],
) -> Outcome<(Vec<PrintingChange>, Vec<LeftOut>)> {
    let mut decks: BTreeMap<DeckId, Vec<&PrintingChange>> = BTreeMap::new();
    for change in changes {
        let deck = read_card(conn, &change.card)?.deck_id;
        decks.entry(deck).or_default().push(change);
    }
    let mut refused = BTreeSet::new();
    let mut left_out = Vec::new();
    for (deck, changes) in decks {
        let format = summary(conn, &deck)?.format;
        let format = format.as_deref();
        let cards = deck_cards(conn, &deck)?;
        let after = |card: &DeckCard, change: &PrintingChange| DeckCard {
            name: change.name.clone().unwrap_or_else(|| card.name.clone()),
            oracle_id: Some(change.printing.oracle_id.clone()),
            printing_id: Some(change.printing.id.clone()),
            printing: Some(change.printing.clone()),
            ..card.clone()
        };
        let find = |change: &PrintingChange| cards.iter().find(|card| card.id == change.card);
        let becomes_another = |card: &DeckCard, change: &PrintingChange| {
            let is_other = |old: &String| *old != change.printing.oracle_id;
            card.zone != CardZone::Maybe
                && card.oracle_id.as_ref().is_some_and(is_other)
                && card.printing_id.as_ref() != Some(&change.printing.id)
        };
        // A que não coube volta a ocupar o lugar dela: a conta recomeça sem a troca.
        let mut parts: Vec<Part> = Vec::new();
        'again: loop {
            let (mut now, mut entering) = (Vec::new(), Vec::new());
            for card in &cards {
                let change = changes.iter().find(|change| change.card == card.id);
                match change.filter(|_| !refused.contains(&card.id)) {
                    Some(change) if becomes_another(card, change) => {}
                    Some(change) => now.push(after(card, change)),
                    None => now.push(card.clone()),
                }
            }
            for change in &changes {
                let card = find(change).filter(|card| !refused.contains(&card.id));
                if let Some(card) = card.filter(|card| becomes_another(card, change)) {
                    entering.push(after(card, change));
                }
            }
            for card in entering {
                if room_for(format, &now, &card) < CopyLimit::AtMost(card.quantity) {
                    refused.insert(card.id.clone());
                    parts.push(Part {
                        entered: 0,
                        left_out: card.quantity,
                        card,
                    });
                    continue 'again;
                }
                now.push(card);
            }
            left_out.extend(sum_parts(format, &now, &parts));
            break;
        }
    }
    let valid = changes
        .iter()
        .filter(|change| !refused.contains(&change.card));
    Ok((valid.cloned().collect(), left_out))
}

/// Quanto ainda cabe de cada carta num deck, enquanto uma gravação põe cópias nele.
struct Fit {
    format: Option<String>,
    cards: Vec<DeckCard>,
    parts: Vec<Part>,
}

impl Fit {
    fn new(conn: &Connection, deck: &DeckId) -> Outcome<Self> {
        Ok(Self {
            format: summary(conn, deck)?.format,
            cards: deck_cards(conn, deck)?,
            parts: Vec::new(),
        })
    }

    /// Das `wanted` cópias a mais desta carta na zona, quantas entram.
    fn take(&mut self, card: &DeckCard, zone: CardZone, wanted: u32) -> u32 {
        let room = match room_for(self.format.as_deref(), &self.cards, card) {
            CopyLimit::AtMost(room) if zone != CardZone::Maybe => room,
            _ => wanted,
        };
        let entered = wanted.min(room);
        self.parts.push(Part {
            card: card.clone(),
            entered,
            left_out: wanted - entered,
        });
        self.cards.push(DeckCard {
            zone,
            quantity: entered,
            ..card.clone()
        });
        entered
    }

    fn left_out(&self) -> Vec<LeftOut> {
        sum_parts(self.format.as_deref(), &self.cards, &self.parts)
    }
}

const ZONES: [CardZone; 5] = [
    CardZone::Commander,
    CardZone::Companion,
    CardZone::Main,
    CardZone::Side,
    CardZone::Maybe,
];

impl<'a> Cited<'a> {
    fn is_pending(&self) -> bool {
        let mut all = self.asked.iter().chain(&self.old);
        !all.any(|line| line.is_identified() || line.suggestion.is_some())
    }

    /// Entre pendentes, a de duas faces vem antes das que só têm uma: ela é dona das
    /// duas, e a saída dela daria a face a outra carta.
    fn put_faces_first(&mut self) {
        if self.is_pending() {
            self.old.sort_by_key(|old| old.key.faces().is_empty());
        }
    }

    fn plan(&self) -> Plan<'a> {
        let mut gone: Vec<&DeckCard> = self.old.iter().filter_map(|old| old.row).collect();
        let mut lines = Vec::new();
        for mut line in self.lines_to_write() {
            let twin = gone
                .iter()
                .position(|row| Line::of(row).is_same_line(&line));
            let row = twin.map(|at| gone.remove(at));
            if let Some(row) = row {
                line.name.clone_from(&row.name);
            }
            lines.push(Next { line, row });
        }
        // Se sai uma linha e entra uma, é a mesma carta física em outra edição.
        for proxy in [false, true] {
            let mut entering = (0..lines.len())
                .filter(|&at| lines[at].row.is_none() && lines[at].line.proxy == proxy);
            let mut leaving = (0..gone.len()).filter(|&at| gone[at].proxy == proxy);
            if let (Some(line), None, Some(row), None) = (
                entering.next(),
                entering.next(),
                leaving.next(),
                leaving.next(),
            ) {
                lines[line].row = Some(gone.remove(row));
            }
        }
        // As cópias das outras que saem passam para as linhas que cresceram, uma
        // por vez, enquanto couberem.
        let mut room: Vec<u32> = lines.iter().map(Next::growth).collect();
        let receiver = |old: &DeckCard| {
            let at = (0..lines.len()).find(|&at| room[at] > 0 && lines[at].receives(old))?;
            room[at] = room[at].saturating_sub(old.quantity);
            Some(at)
        };
        let to: Vec<_> = gone.iter().copied().map(receiver).collect();
        Plan {
            lines,
            gone: gone.into_iter().zip(to).collect(),
        }
    }

    /// As linhas da carta depois da importação.
    fn lines_to_write(&self) -> Vec<Line> {
        let mut lines = self.quantities();
        // A edição não se perde se só as linhas sem ela ficarem.
        let mut known = self.asked.iter().chain(&self.old);
        let known = known.find(|other| other.is_identified());
        let known = known.map(|known| known.line.clone());
        let suggested = || self.asked.iter().find_map(Known::suggested);
        if lines.iter().all(|line| line.printing_id.is_none())
            && let Some(known) = known.or_else(suggested)
            && let Some(first) = lines.first_mut()
        {
            *first = Line {
                finish: first.finish,
                proxy: first.proxy,
                quantity: first.quantity,
                ..known
            };
        }
        // Se a pendente de duas faces sai, por causa do acabamento ou de ser proxy,
        // uma das que ficam passa a ter o nome dela.
        let has_faces = |line: &Line| {
            !CardKey::new(&line.name, None, None, None)
                .faces()
                .is_empty()
        };
        if self.is_pending()
            && !lines.iter().any(has_faces)
            && let Some(whole) = self.old.iter().find(|old| has_faces(&old.line))
            && let Some(first) = lines.first_mut()
        {
            first.name.clone_from(&whole.line.name);
        }
        lines
    }

    /// As linhas que a lista pede, com as idênticas somadas. A quantidade sem
    /// edição fica primeiro com as linhas que o deck tem, da mais antiga para a
    /// mais nova, e só o que faltar escolhe edição: a sugerida, se houver. Acabamento marcado só fica
    /// com linha do mesmo acabamento.
    fn wanted(&self) -> Vec<Line> {
        fn add(all: &mut Vec<Line>, line: Line) {
            match all.iter_mut().find(|other| other.is_same_line(&line)) {
                Some(other) => other.quantity = other.quantity.saturating_add(line.quantity),
                None => all.push(line),
            }
        }
        let mut all = Vec::new();
        let mut left: Vec<Line> = self.old.iter().map(|old| old.line.clone()).collect();
        for asked in self.asked.iter().filter(|asked| asked.is_identified()) {
            if let Some(twin) = left.iter_mut().find(|old| old.is_same_line(&asked.line)) {
                twin.quantity = twin.quantity.saturating_sub(asked.line.quantity);
            }
            add(&mut all, asked.line.clone());
        }
        let mut loose: Vec<_> = self
            .asked
            .iter()
            .filter(|asked| !asked.is_identified())
            .collect();
        loose.sort_by_key(|asked| !asked.line.is_marked());
        for asked in loose {
            let line = &asked.line;
            let mut missing = line.quantity;
            for old in left.iter_mut().filter(|old| {
                old.proxy == line.proxy && (!line.is_marked() || old.finish == line.finish)
            }) {
                let quantity = missing.min(old.quantity);
                if quantity > 0 {
                    missing -= quantity;
                    old.quantity -= quantity;
                    add(
                        &mut all,
                        Line {
                            quantity,
                            ..old.clone()
                        },
                    );
                }
            }
            if missing > 0 {
                add(
                    &mut all,
                    Line {
                        quantity: missing,
                        proxy: line.proxy,
                        ..asked.suggested().unwrap_or_else(|| self.source_for(line))
                    },
                );
            }
        }
        all
    }

    /// A edição e o acabamento das cópias que faltam de uma carta sem edição nem
    /// sugestão: os
    /// de uma linha do deck que a lista não cita, depois os que a própria lista
    /// traz, e por último os de qualquer linha do deck. Acabamento marcado na
    /// lista vale; sem marca, vem junto da edição, salvo se a lista também a traz
    /// marcada com ele.
    fn source_for(&self, line: &Line) -> Line {
        let listed = || self.asked.iter().filter(|other| other.is_identified());
        let ready = || self.old.iter().filter(|other| other.is_identified());
        let mine = |other: &&Known<'_>| other.line.proxy == line.proxy;
        let is_listed = |old: &Line| listed().any(|other| other.line.is_same_line(old));
        let other_finish = |old: &&Known<'_>| old.line.finish != line.finish;
        let source = ready()
            .filter(|old| mine(old) && !is_listed(&old.line))
            .min_by_key(other_finish)
            .or_else(|| listed().find(mine))
            .or_else(|| listed().next())
            .or_else(|| ready().find(mine))
            .or_else(|| ready().next())
            .or_else(|| self.old.iter().find(mine));
        let Some(source) = source else {
            return line.clone();
        };
        let is_marked_elsewhere = self.asked.iter().any(|other| {
            let same = other.line.finish == source.line.finish && mine(&other);
            same && !other.is_identified() && other.line.is_marked()
        });
        let mut found = source.line.clone();
        if line.is_marked() || is_marked_elsewhere {
            found.finish = line.finish;
        }
        found
    }

    /// As linhas que a carta passa a ter. A quantidade da lista é o total. Ficam
    /// primeiro as cópias reais que já existem, depois as proxies que já
    /// existem, e só o que ainda faltar entra como cópia real. Se a lista marca
    /// proxy, vale o que ela diz.
    fn quantities(&self) -> Vec<Line> {
        let mut lines = self.wanted();
        if lines.iter().any(|line| line.proxy) {
            return lines;
        }
        let old = || self.old.iter().map(|old| &old.line);
        let total: u64 = lines.iter().map(|line| u64::from(line.quantity)).sum();
        let real = old().filter(|old| !old.proxy);
        let real: u64 = real.map(|old| u64::from(old.quantity)).sum();
        let mut room = total.saturating_sub(real);
        let mut proxies = Vec::new();
        // As prontas antes das que só têm nome.
        let mut existing: Vec<_> = old().filter(|old| old.proxy).collect();
        existing.sort_by_key(|old| old.printing_id.is_none());
        for old in existing {
            let quantity = take(&mut room, old.quantity);
            proxies.push(Line {
                quantity,
                ..old.clone()
            });
        }
        // O que as proxies cobrem sai das cópias que seriam novas. Sempre há
        // novas bastantes, porque as reais que já existem ficam.
        let mut covered = proxies.iter().map(|line| u64::from(line.quantity)).sum();
        for line in lines.iter_mut().rev() {
            let twin = old().find(|old| old.is_same_line(line));
            let owned = twin.map_or(0, |old| old.quantity);
            line.quantity -= take(&mut covered, line.quantity.saturating_sub(owned));
        }
        lines.extend(proxies);
        lines.retain(|line| line.quantity > 0);
        lines
    }
}

/// Tira de `from` até `wanted` cópias e diz quantas tirou.
fn take(from: &mut u64, wanted: u32) -> u32 {
    let taken = u32::try_from(*from).unwrap_or(u32::MAX).min(wanted);
    *from -= u64::from(taken);
    taken
}

/// O que identifica uma linha do deck (ADR 0007), com o que se grava nela.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Line {
    name: String,
    zone: CardZone,
    printing_id: Option<String>,
    oracle_id: Option<String>,
    finish: CardFinish,
    proxy: bool,
    quantity: u32,
}

impl Line {
    fn new(card: &NewDeckCard) -> Outcome<Self> {
        if card.quantity == 0 {
            return Err(StoreError::Invalid("carta com quantidade zero".into()));
        }
        let name =
            filled(&card.name).ok_or_else(|| StoreError::Invalid("carta sem nome".into()))?;
        let printing = card.printing.as_ref().map(NewPrinting::printing);
        printing.map_or(Ok(()), check_printing)?;
        Ok(Self {
            name: name.to_owned(),
            zone: card.zone,
            printing_id: printing.map(|p| p.id.clone()),
            oracle_id: printing.map(|p| p.oracle_id.clone()),
            finish: card.finish,
            proxy: card.proxy,
            quantity: card.quantity,
        })
    }

    fn of(card: &DeckCard) -> Self {
        Self {
            name: card.name.clone(),
            zone: card.zone,
            printing_id: card.printing_id.clone(),
            oracle_id: card.oracle_id.clone(),
            finish: card.finish,
            proxy: card.proxy,
            quantity: card.quantity,
        }
    }

    /// A lista marca `foil` ou `etched`; a comum não diz nada.
    fn is_marked(&self) -> bool {
        self.finish != CardFinish::Nonfoil
    }

    fn key(&self, printing: Option<&Printing>) -> CardKey {
        CardKey::new(
            &self.name,
            self.printing_id.as_deref(),
            self.oracle_id.as_deref(),
            printing,
        )
    }

    /// Chave da impressão, igual à do índice `deck_cards_identity`.
    fn printing_key(&self) -> String {
        match &self.printing_id {
            Some(id) => id.clone(),
            None => format!("nome:{}", normalize_name(&self.name)),
        }
    }

    fn is_same_line(&self, other: &Self) -> bool {
        self.zone == other.zone
            && self.finish == other.finish
            && self.proxy == other.proxy
            && self.printing_key() == other.printing_key()
    }
}

/// Linhas mexidas por uma gravação.
#[derive(Debug, Default)]
struct Touched {
    changed: Vec<DeckCardId>,
    removed: Vec<DeckCardId>,
    /// Os decks das que saíram.
    decks: BTreeSet<DeckId>,
    /// As cartas das que saíram.
    left: BTreeSet<(DeckId, String)>,
    /// O deck, a carta e o nome que uma linha dela exibia até o usuário corrigir.
    corrected: Vec<(DeckId, String, String)>,
    /// Impressões com dados novos, e o deck que a gravação mexe.
    printings: BTreeSet<(DeckId, String)>,
    /// O que não coube no limite do formato.
    left_out: Vec<LeftOut>,
}

impl Touched {
    fn changed(&mut self, id: DeckCardId) {
        if !self.changed.contains(&id) {
            self.changed.push(id);
        }
    }

    fn removed(&mut self, card: &DeckCard) {
        self.removed.push(card.id.clone());
        self.decks.insert(card.deck_id.clone());
        if let Some(oracle) = &card.oracle_id {
            self.left.insert((card.deck_id.clone(), oracle.clone()));
        }
    }

    fn save_printing(
        &mut self,
        conn: &Connection,
        deck: &DeckId,
        printing: &Printing,
    ) -> Outcome<()> {
        check_printing(printing)?;
        // A mesma impressão pode vir de novo na chamada, para outro deck.
        let is_again = self.printings.iter().any(|(_, id)| *id == printing.id);
        if save_printing(conn, printing).map_err(failed)? || is_again {
            self.printings.insert((deck.clone(), printing.id.clone()));
        }
        Ok(())
    }

    /// Esquece os nomes das cartas que o deck não tem mais e os corrigidos, relê o que mudou e confere
    /// o limite de cópias.
    fn finish(mut self, conn: &Connection) -> Outcome<CardsWritten> {
        for (deck, oracle) in &self.left {
            let is_there = conn
                .prepare_cached(
                    "SELECT 1 FROM deck_cards
                     WHERE deck_id = ?1 AND oracle_id = ?2 AND deleted_at IS NULL",
                )
                .and_then(|mut select| select.exists([&deck.0, oracle]))
                .map_err(failed)?;
            if !is_there {
                forget(conn, deck, oracle)?;
            }
        }
        for (deck, oracle, name) in &self.corrected {
            forget_name(conn, deck, oracle, name, &deck_cards(conn, deck)?)?;
        }
        for (deck, printing) in std::mem::take(&mut self.printings) {
            let ids: Vec<DeckCardId> = conn
                .prepare_cached(
                    "SELECT id FROM deck_cards
                     WHERE printing_id = ?1 AND deck_id = ?2 AND deleted_at IS NULL
                     ORDER BY added_at, rowid",
                )
                .and_then(|mut select| {
                    let id = |row: &Row<'_>| row.get(0).map(DeckCardId);
                    select.query_map([&printing, &deck.0], id)?.collect()
                })
                .map_err(failed)?;
            for id in ids {
                self.changed(id);
            }
        }
        let changed = self
            .changed
            .iter()
            .map(|id| read_card(conn, id))
            .collect::<Outcome<Vec<_>>>()?;
        self.decks
            .extend(changed.iter().map(|card| card.deck_id.clone()));
        let (mut decks, mut over) = (Vec::new(), Vec::new());
        for deck in &self.decks {
            let summary = summary(conn, deck)?;
            let cards = deck_cards(conn, deck)?;
            over.extend(over_limit(summary.format.as_deref(), &cards, |card| {
                self.changed.contains(&card.id)
            }));
            decks.push(summary);
        }
        Ok(CardsWritten {
            changed,
            removed: self.removed,
            decks,
            over_limit: over,
            left_out: self.left_out,
        })
    }
}

/// Grava as linhas como ficaram e junta as que coincidirem. Todas saem do lugar
/// antes de a primeira entrar: trocar as edições de duas linhas entre si não as
/// mistura.
fn rewrite(conn: &Connection, edits: Vec<(DeckCard, Line)>, touched: &mut Touched) -> Outcome<()> {
    let edits: Vec<_> = edits
        .into_iter()
        .filter(|(card, line)| Line::of(card) != *line)
        .collect();
    for (card, _) in &edits {
        remove(conn, TABLE, &card.id.0)?;
    }
    for (card, line) in edits {
        if let Some(twin) = find_line(conn, &card.deck_id, &line)? {
            add_quantity(conn, TABLE, &twin.0, line.quantity)?;
            merge_tags(conn, TABLE, &card.id.0, &twin.0)?;
            point_to(conn, TABLE, &card.id.0, &twin.0)?;
            touched.changed(twin);
            touched.removed(&card);
        } else {
            place(conn, &card.id, &line)?;
            touched.changed(card.id);
        }
    }
    Ok(())
}

/// Põe a linha como `line`, viva.
fn place(conn: &Connection, id: &DeckCardId, line: &Line) -> Outcome<()> {
    conn.prepare_cached(
        "UPDATE deck_cards SET zone = ?2, printing_id = ?3, oracle_id = ?4, name = ?5,
           name_norm = ?6, finish = ?7, proxy = ?8, quantity = ?9, deleted_at = NULL
         WHERE id = ?1",
    )
    .and_then(|mut update| {
        update.execute(params![
            id.0,
            line.zone.code(),
            line.printing_id,
            line.oracle_id,
            line.name,
            normalize_name(&line.name),
            line.finish.code(),
            line.proxy,
            line.quantity,
        ])
    })
    .map_err(failed)?;
    Ok(())
}

/// Soma as cartas ao deck, na ordem, pela regra de [`add_lines`]. O deck é lido uma vez, e
/// cada linha é gravada uma vez, já com o total. `named` diz no erro de qual carta ele é.
fn add(
    conn: &Connection,
    deck: &DeckId,
    cards: &[NewDeckCard],
    named: impl Fn(StoreError, usize) -> StoreError,
) -> Outcome<CardsWritten> {
    let format = summary(conn, deck)?.format;
    // Antes de guardar as impressões: a regra vê o deck como uma carta por vez o veria.
    let old = deck_cards(conn, deck)?;
    let mut touched = Touched::default();
    let mut new = Vec::new();
    for (at, card) in cards.iter().enumerate() {
        let save = |new: &NewPrinting| touched.save_printing(conn, deck, new.printing());
        let line = Line::new(card).and_then(|line| {
            card.printing.as_ref().map_or(Ok(()), save)?;
            Ok(line)
        });
        // O nome entra sem os espaços das pontas.
        let name = line.map_err(|error| named(error, at))?.name;
        new.push(NewDeckCard {
            name,
            ..card.clone()
        });
    }
    let entry = || NewLine {
        id: DeckCardId(String::new()),
        deck_id: deck.clone(),
        added_at: 0,
    };
    let mut now = old.clone();
    let new_lines = new.iter().map(|card| (card, entry()));
    let added = add_lines(format.as_deref(), &mut now, new_lines)
        .map_err(|at| named(too_many(&new[at].name), at))?;
    // As novas entram na ordem em que apareceram, que é a de `now`.
    let mut seen = BTreeSet::new();
    touched.left_out = added.left_out;
    let places = added.places.into_iter().flatten();
    for at in places.filter(|at| seen.insert(*at)) {
        let line = Line::of(&now[at]);
        touched.changed(if let Some(row) = old.get(at) {
            place(conn, &row.id, &line)?;
            row.id.clone()
        } else {
            put(conn, deck, &line)?
        });
    }
    touched.finish(conn)
}

/// O erro, com a carta da lista em que ele aconteceu.
fn in_card(error: StoreError, number: usize, name: &str) -> StoreError {
    let name = filled(name).map_or_else(String::new, |name| format!(" ({name})"));
    let at = |reason: &str| format!("carta {number} da lista{name}: {reason}");
    match error {
        StoreError::Invalid(reason) => StoreError::Invalid(at(&reason).into()),
        StoreError::Failed(reason) => StoreError::Failed(at(&reason)),
        other => other,
    }
}

/// Soma na linha idêntica ou cria uma.
fn put(conn: &Connection, deck: &DeckId, line: &Line) -> Outcome<DeckCardId> {
    if let Some(id) = find_line(conn, deck, line)? {
        add_quantity(conn, TABLE, &id.0, line.quantity)?;
        return Ok(id);
    }
    conn.prepare_cached(&format!(
        "INSERT INTO deck_cards (id, deck_id, zone, printing_id, oracle_id, name,
           name_norm, finish, proxy, quantity, added_at)
         VALUES ({UUID}, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, {NOW})
         RETURNING id"
    ))
    .and_then(|mut insert| {
        insert.query_row(
            params![
                deck.0,
                line.zone.code(),
                line.printing_id,
                line.oracle_id,
                line.name,
                normalize_name(&line.name),
                line.finish.code(),
                line.proxy,
                line.quantity,
            ],
            |row| row.get(0).map(DeckCardId),
        )
    })
    .map_err(failed)
}

/// Uma linha do aplicativo antigo, que não guardava o acabamento. A impressão
/// entra só com o id: a ficha dela chega depois.
pub(crate) fn import_line(
    conn: &Connection,
    deck: &DeckId,
    zone: CardZone,
    from: &ImportLine,
) -> Outcome<DeckCardId> {
    let line = Line {
        name: from.name.clone(),
        zone,
        printing_id: from.printing.clone(),
        oracle_id: from.oracle.clone(),
        finish: CardFinish::Nonfoil,
        proxy: from.proxy,
        quantity: from.quantity,
    };
    let twin = find_line(conn, deck, &line)?;
    if let Some(twin) = &twin {
        check_sum(conn, TABLE, &twin.0, from)?;
    }
    let id = put(conn, deck, &line)?;
    keep_history(conn, TABLE, &id.0, twin.is_none(), from)?;
    Ok(id)
}

fn find_line(conn: &Connection, deck: &DeckId, line: &Line) -> Outcome<Option<DeckCardId>> {
    conn.prepare_cached(
        "SELECT id FROM deck_cards
         WHERE deck_id = ?1 AND zone = ?2
           AND COALESCE(printing_id, 'nome:' || name_norm) = ?3
           AND finish = ?4 AND proxy = ?5 AND deleted_at IS NULL",
    )
    .and_then(|mut select| {
        select
            .query_row(
                params![
                    deck.0,
                    line.zone.code(),
                    line.printing_key(),
                    line.finish.code(),
                    line.proxy
                ],
                |row| row.get(0).map(DeckCardId),
            )
            .optional()
    })
    .map_err(failed)
}

/// Uma linha viva, de um deck vivo.
fn read_card(conn: &Connection, id: &DeckCardId) -> Outcome<DeckCard> {
    conn.prepare_cached(&format!(
        "{DECK_CARD} JOIN decks d ON d.id = c.deck_id
         WHERE c.id = ?1 AND c.deleted_at IS NULL AND d.deleted_at IS NULL"
    ))
    .and_then(|mut select| select.query_row([&id.0], deck_card))
    .map_err(failed)
}

fn deck_cards(conn: &Connection, deck: &DeckId) -> Outcome<Vec<DeckCard>> {
    conn.prepare_cached(&format!(
        "{DECK_CARD} WHERE c.deck_id = ?1 AND c.deleted_at IS NULL ORDER BY c.added_at, c.rowid"
    ))
    .and_then(|mut select| select.query_map([&deck.0], deck_card)?.collect())
    .map_err(failed)
}

fn summary(conn: &Connection, deck: &DeckId) -> Outcome<DeckSummary> {
    summaries(conn, Some(deck))?
        .pop()
        .ok_or(StoreError::NotFound)
}

/// Todos os decks vivos, ou só o pedido.
fn summaries(conn: &Connection, only: Option<&DeckId>) -> Outcome<Vec<DeckSummary>> {
    conn.prepare_cached(
        "SELECT d.id, d.name, d.format, d.is_virtual, d.cover_id,
                (SELECT c.printing_id
                 FROM deck_cards c LEFT JOIN printings p ON p.id = c.printing_id
                 WHERE c.deck_id = d.id AND c.zone = 'commander'
                   AND c.printing_id IS NOT NULL AND c.deleted_at IS NULL
                 ORDER BY p.mana_value DESC, c.added_at, c.rowid LIMIT 1),
                COALESCE(SUM(c.quantity), 0),
                COALESCE(GROUP_CONCAT(p.colors, ''), ''),
                COALESCE(GROUP_CONCAT(p.color_identity, ''), '')
         FROM decks d
         LEFT JOIN deck_cards c ON c.deck_id = d.id AND c.deleted_at IS NULL
         LEFT JOIN printings p ON p.id = c.printing_id
         WHERE d.deleted_at IS NULL AND (?1 IS NULL OR d.id = ?1)
         GROUP BY d.id
         ORDER BY d.sort_order, d.created_at DESC, d.id",
    )
    .and_then(|mut select| {
        select
            .query_map([only.map(|deck| &deck.0)], deck_summary)?
            .collect()
    })
    .map_err(failed)
}

fn deck_summary(row: &Row<'_>) -> rusqlite::Result<DeckSummary> {
    let format: Option<String> = row.get(2)?;
    let letters: String = row.get(if uses_color_identity(format.as_deref()) {
        8
    } else {
        7
    })?;
    Ok(DeckSummary {
        id: DeckId(row.get(0)?),
        name: row.get(1)?,
        is_virtual: row.get(3)?,
        cover: row.get(4)?,
        commander: row.get(5)?,
        card_count: row.get::<_, i64>(6)?.unsigned_abs(),
        colors: Color::ALL
            .into_iter()
            .filter(|color| letters.contains(color.letter()))
            .collect(),
        format,
    })
}

/// Os nomes dos decks daqui, normalizados.
pub(crate) fn names(conn: &Connection) -> Outcome<BTreeSet<String>> {
    let names: Vec<String> = conn
        .prepare("SELECT name FROM decks WHERE deleted_at IS NULL")
        .and_then(|mut select| select.query_map([], |row| row.get(0))?.collect())
        .map_err(failed)?;
    Ok(names.iter().map(|name| normalize_name(name)).collect())
}
