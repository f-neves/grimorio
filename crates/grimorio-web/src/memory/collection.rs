//! A coleção de mentira. Lê do `sessionStorage`:
//!
//! - `colecao-linhas`: quantas linhas ela tem. Sem ela, 40;
//! - `colecao-locais`: quantos locais ela tem, os de sempre e outros de nome comprido;
//! - `colecao-calada`: a gravação que entra e fica sem resposta, uma vez;
//! - `colecao-velha`: quantas leituras das cartas ainda dizem que algo mudou no meio;
//! - `colecao-largada`: quantas o banco ainda larga.

use std::{cell::RefCell, rc::Rc};

use grimorio_core::{
    collection::{
        CollectionCard, CollectionCardId, CollectionEdit, CollectionRead, CollectionStore,
        CollectionWritten, CopiesEdit, Location, LocationId, NewCollectionCard, Place, Shelves,
        SomeCopies, Totals,
    },
    csv::{CardCondition, CardFinish},
    storage::{Reply, StoreError},
    tags::{Tag, TagEdit, TagKey, TagKind, fixed_tags},
    undo::{CollectionLine, CollectionUndo, UndoLine},
};

use super::{MemoryAccess, cards::printings, count_down, planned_failure, read, take, wait};

/// Os locais. O último fica vazio.
const LOCATIONS: [&str; 3] = ["Fichário azul", "Caixa da estante", "Caixa vazia"];

type Lines = Vec<CollectionCard>;

/// O que se guarda até a página fechar.
#[derive(Default)]
struct Kept {
    /// As linhas, e quantas foram pedidas quando elas se fizeram.
    lines: Option<(usize, Lines)>,
    /// Quantas já nasceram de uma divisão.
    born: u32,
}

impl Kept {
    /// Trocar `colecao-linhas` começa outra coleção.
    fn lines(&mut self) -> &mut Lines {
        let count = read("colecao-linhas").and_then(|count| count.parse().ok());
        let count = count.unwrap_or(40);
        if self.lines.as_ref().is_none_or(|(made, _)| *made != count) {
            self.lines = Some((count, lines(count)));
        }
        &mut self.lines.get_or_insert_default().1
    }
}

pub(super) struct MemoryCollection {
    access: Rc<MemoryAccess>,
    kept: Rc<RefCell<Kept>>,
}

impl MemoryCollection {
    pub(super) fn new(access: Rc<MemoryAccess>) -> Self {
        Self {
            access,
            kept: Rc::default(),
        }
    }

    /// Lê as linhas.
    fn look<T: 'static>(
        &self,
        call: &'static str,
        run: impl FnOnce(&[CollectionCard]) -> Result<T, StoreError> + 'static,
    ) -> Reply<T> {
        let kept = self.kept.clone();
        self.reply(call, move || run(kept.borrow_mut().lines()))
    }

    /// Muda as linhas, ou nada, se `run` recusa. Quem grava só mexe nelas: o que mudou e como
    /// desfazer saem da comparação.
    fn write(
        &self,
        call: &'static str,
        run: impl FnOnce(&mut Lines, &mut u32) -> Result<(), StoreError> + 'static,
    ) -> Reply<CollectionWritten> {
        let kept = self.kept.clone();
        self.reply(call, move || {
            let mut kept = kept.borrow_mut();
            let was = kept.lines().clone();
            let mut now = was.clone();
            run(&mut now, &mut kept.born)?;
            let written = compare(&was, &now);
            *kept.lines() = now;
            if take("colecao-calada", call) {
                return Err(StoreError::Interrupted);
            }
            Ok(written)
        })
    }

    fn reply<T: 'static>(
        &self,
        call: &'static str,
        run: impl FnOnce() -> Result<T, StoreError> + 'static,
    ) -> Reply<T> {
        let access = self.access.clone();
        Box::pin(async move {
            access.opened().await?;
            let ms = read("banco-espera").and_then(|ms| ms.parse().ok());
            wait(ms.unwrap_or(0)).await;
            planned_failure(call).map_or_else(run, Err)
        })
    }
}

fn location(at: usize) -> LocationId {
    LocationId(format!("local-{at}"))
}

fn lines(count: usize) -> Lines {
    let printings = printings();
    let cards = printings.iter().cycle().take(count);
    let card = |(at, printing): (usize, &grimorio_core::decks::Printing)| {
        let round = at / printings.len();
        let is_pending = at % 23 == 22;
        CollectionCard {
            id: CollectionCardId(format!("linha-{at}")),
            location: (at % 3 > 0).then(|| location(at % 3 - 1)),
            name: match round {
                0 => printing.name.clone(),
                _ => format!("{} {round}", printing.name),
            },
            quantity: u32::try_from(at % 4).unwrap_or_default() + 1,
            finish: if at % 5 == 0 {
                CardFinish::Foil
            } else {
                CardFinish::Nonfoil
            },
            condition: if at % 7 == 0 {
                CardCondition::SlightlyPlayed
            } else {
                CardCondition::NearMint
            },
            proxy: at % 11 == 10,
            for_trade: at % 9 == 0,
            oracle_id: Some(printing.oracle_id.clone()),
            printing_id: (!is_pending).then(|| printing.id.clone()),
            printing: (!is_pending).then(|| printing.clone()),
            added_at: i64::try_from(at).unwrap_or_default(),
            tags: if at % 6 == 0 {
                vec![TagKey("u:combo".to_owned()), TagKey("ramp".to_owned())]
            } else {
                Vec::new()
            },
        }
    };
    cards.enumerate().map(card).collect()
}

fn is_in(card: &CollectionCard, place: &Place) -> bool {
    match place {
        Place::Everywhere => true,
        Place::Unplaced => card.location.is_none(),
        Place::Location(id) => card.location.as_ref() == Some(id),
    }
}

fn totals(cards: &[CollectionCard], place: &Place) -> Totals {
    let mut totals = Totals::default();
    for card in cards.iter().filter(|card| is_in(card, place)) {
        if card.proxy {
            totals.proxies += u64::from(card.quantity);
        } else {
            totals.copies += u64::from(card.quantity);
            totals.cards += 1;
        }
        totals.pending += u64::from(card.printing_id.is_none());
    }
    totals
}

fn refused<T: 'static>() -> Reply<T> {
    Box::pin(async {
        Err(StoreError::Invalid(
            "a coleção de mentira não faz isto".into(),
        ))
    })
}

fn shelves(cards: &[CollectionCard]) -> Shelves {
    let cover = |place: &Place| {
        let card = cards.iter().find(|card| is_in(card, place));
        card.and_then(|card| card.printing_id.clone())
    };
    let more = read("colecao-locais").and_then(|count| count.parse().ok());
    let more = LOCATIONS.len()..more.unwrap_or(0);
    let more = more.map(|at| {
        format!("Caixa {at}, a das cartas repetidas de coleções antigas que ninguém pediu")
    });
    let names = LOCATIONS.map(str::to_owned).into_iter().chain(more);
    let locations = names.enumerate().map(|(at, name)| {
        let place = Place::Location(location(at));
        Location {
            id: location(at),
            name,
            cover: None,
            priciest: cover(&place),
            totals: totals(cards, &place),
        }
    });
    Shelves {
        locations: locations.collect(),
        unplaced: totals(cards, &Place::Unplaced),
        all: totals(cards, &Place::Everywhere),
        unplaced_priciest: cover(&Place::Unplaced),
        all_priciest: cover(&Place::Everywhere),
    }
}

/// O que mudou de `was` para `now`.
fn compare(was: &[CollectionCard], now: &[CollectionCard]) -> CollectionWritten {
    let find = |cards: &[CollectionCard], id: &CollectionCardId| {
        cards.iter().find(|card| card.id == *id).cloned()
    };
    let is_new = |card: &&CollectionCard| find(was, &card.id).as_ref() != Some(*card);
    let changed: Lines = now.iter().filter(is_new).cloned().collect();
    let is_gone = |card: &&CollectionCard| find(now, &card.id).is_none();
    let gone = was.iter().filter(is_gone).map(|card| card.id.clone());
    let removed: Vec<_> = gone.collect();
    let ids = changed.iter().map(|card| &card.id).chain(&removed);
    let line = |cards, id| find(cards, id).as_ref().map(CollectionLine::of);
    let undo = ids.map(|id| {
        let line = UndoLine {
            was: line(was, id),
            now: line(now, id),
        };
        (id.clone(), line)
    });
    CollectionWritten {
        undo: Some(CollectionUndo {
            lines: undo.collect(),
            writes: Vec::new(),
        }),
        shelves: shelves(now),
        changed,
        removed,
    }
}

fn place_of(cards: &[CollectionCard], id: &CollectionCardId) -> Result<usize, StoreError> {
    let at = cards.iter().position(|card| card.id == *id);
    at.ok_or(StoreError::NotFound)
}

/// A mesma carta, igual em tudo o que separa uma linha da outra?
fn is_twin(one: &CollectionCard, other: &CollectionCard) -> bool {
    let key = |card: &CollectionCard| {
        let name = card.printing_id.is_none().then(|| card.name.clone());
        let marks = (card.finish, card.condition, card.proxy, card.for_trade);
        (name, card.printing_id.clone(), card.location.clone(), marks)
    };
    one.id != other.id && key(one) == key(other)
}

/// Põe a linha no local. Para junto de uma igual, some, e as etiquetas se somam.
fn move_line(cards: &mut Lines, at: usize, to: Option<LocationId>) {
    let card = CollectionCard {
        location: to,
        ..cards[at].clone()
    };
    let Some(twin) = cards.iter().position(|other| is_twin(&card, other)) else {
        cards[at] = card;
        return;
    };
    let twin = &mut cards[twin];
    twin.quantity += card.quantity;
    for tag in card.tags {
        if !twin.tags.contains(&tag) {
            twin.tags.push(tag);
        }
    }
    cards.remove(at);
}

fn move_some(
    cards: &mut Lines,
    born: &mut u32,
    some: &SomeCopies,
    to: Option<LocationId>,
) -> Result<(), StoreError> {
    let at = place_of(cards, &some.card)?;
    if some.quantity == 0 || some.quantity > cards[at].quantity {
        return Err(StoreError::Invalid("cópias demais".into()));
    }
    if some.quantity == cards[at].quantity {
        move_line(cards, at, to);
        return Ok(());
    }
    if cards[at].location == to {
        return Ok(());
    }
    cards[at].quantity -= some.quantity;
    let part = CollectionCard {
        quantity: some.quantity,
        location: to,
        ..cards[at].clone()
    };
    // Valem as etiquetas da linha que já estava lá.
    if let Some(twin) = cards.iter().position(|other| is_twin(&part, other)) {
        cards[twin].quantity += part.quantity;
    } else {
        *born += 1;
        let id = CollectionCardId(format!("nova-{born}"));
        cards.push(CollectionCard { id, ..part });
    }
    Ok(())
}

fn restore(cards: &mut Lines, undo: CollectionUndo) -> Result<(), StoreError> {
    let printings = printings();
    for (id, UndoLine { was, now }) in undo.lines {
        let at = place_of(cards, &id).ok();
        if at.map(|at| CollectionLine::of(&cards[at])) != now {
            return Err(StoreError::Invalid("a coleção mudou depois".into()));
        }
        let was = was.map(|line| {
            let mut printings = printings.iter();
            let printing =
                printings.find(|printing| Some(&printing.id) == line.printing_id.as_ref());
            CollectionCard {
                id,
                location: line.location,
                name: line.name,
                quantity: line.quantity,
                finish: line.finish,
                condition: line.condition,
                proxy: line.proxy,
                for_trade: line.for_trade,
                oracle_id: printing.map(|printing| printing.oracle_id.clone()),
                printing_id: line.printing_id,
                printing: printing.cloned(),
                added_at: line.added_at,
                tags: line.tags,
            }
        });
        match (at, was) {
            (Some(at), Some(card)) => cards[at] = card,
            (Some(at), None) => drop(cards.remove(at)),
            (None, Some(card)) => cards.push(card),
            (None, None) => {}
        }
    }
    Ok(())
}

impl CollectionStore for MemoryCollection {
    fn shelves(&self) -> Reply<Shelves> {
        self.look("shelves", |cards| Ok(shelves(cards)))
    }

    fn cards(&self, place: Place) -> Reply<CollectionRead> {
        self.look("cards", move |cards| {
            if count_down("colecao-largada") {
                return Err(StoreError::ReadDropped);
            }
            let here = cards.iter().filter(|card| is_in(card, &place));
            Ok(CollectionRead {
                cards: here.cloned().collect(),
                is_outdated: count_down("colecao-velha"),
            })
        })
    }

    fn create_location(&self, _: String) -> Reply<Location> {
        refused()
    }

    fn rename_location(&self, _: LocationId, _: String) -> Reply<Location> {
        refused()
    }

    fn set_location_cover(&self, _: LocationId, _: Option<String>) -> Reply<Location> {
        refused()
    }

    fn reorder_locations(&self, _: Vec<LocationId>) -> Reply<()> {
        refused()
    }

    fn delete_location(&self, _: LocationId) -> Reply<CollectionWritten> {
        refused()
    }

    fn pending(&self) -> Reply<Vec<CollectionCard>> {
        refused()
    }

    fn add_card(&self, _: NewCollectionCard) -> Reply<CollectionWritten> {
        refused()
    }

    fn set_quantity(&self, card: CollectionCardId, quantity: u32) -> Reply<CollectionWritten> {
        self.write("set_quantity", move |cards, _| {
            let at = place_of(cards, &card)?;
            if quantity == 0 {
                cards.remove(at);
            } else {
                cards[at].quantity = quantity;
            }
            Ok(())
        })
    }

    fn remove_cards(&self, ids: Vec<CollectionCardId>) -> Reply<CollectionWritten> {
        self.write("remove_cards", move |cards, _| {
            for id in ids {
                cards.remove(place_of(cards, &id)?);
            }
            Ok(())
        })
    }

    fn clear(&self, _: Place) -> Reply<CollectionWritten> {
        refused()
    }

    fn move_cards(
        &self,
        ids: Vec<CollectionCardId>,
        to: Option<LocationId>,
    ) -> Reply<CollectionWritten> {
        self.write("move_cards", move |cards, _| {
            for id in ids {
                move_line(cards, place_of(cards, &id)?, to.clone());
            }
            Ok(())
        })
    }

    fn move_copies(
        &self,
        copies: Vec<SomeCopies>,
        to: Option<LocationId>,
    ) -> Reply<CollectionWritten> {
        self.write("move_copies", move |cards, born| {
            for some in copies {
                move_some(cards, born, &some, to.clone())?;
            }
            Ok(())
        })
    }

    fn set_proxy(&self, _: Vec<CollectionCardId>, _: bool) -> Reply<CollectionWritten> {
        refused()
    }

    fn tag_cards(&self, _: Vec<CollectionCardId>, _: TagEdit) -> Reply<CollectionWritten> {
        refused()
    }

    fn edit_cards(&self, _: Vec<CollectionEdit>) -> Reply<CollectionWritten> {
        refused()
    }

    fn set_for_trade(&self, _: Vec<CollectionCardId>, _: bool) -> Reply<CollectionWritten> {
        refused()
    }

    fn edit_copies(&self, _: CopiesEdit) -> Reply<CollectionWritten> {
        refused()
    }

    /// O desfazer não se desfaz.
    fn restore(&self, undo: CollectionUndo) -> Reply<CollectionWritten> {
        let done = self.write("restore", move |cards, _| restore(cards, undo));
        Box::pin(async move {
            done.await.map(|written| CollectionWritten {
                undo: None,
                ..written
            })
        })
    }
}

/// As fixas e a de quem usa.
pub(super) fn tags() -> Reply<Vec<Tag>> {
    let mut tags: Vec<Tag> = fixed_tags().collect();
    tags.push(Tag {
        key: TagKey("u:combo".to_owned()),
        label: "Meu combo".to_owned(),
        color: "#2f8f5b".to_owned(),
        kind: TagKind::User,
        lines: 1,
    });
    Box::pin(async { Ok(tags) })
}
