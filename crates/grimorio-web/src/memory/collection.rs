//! A coleção de mentira. Lê do `sessionStorage`:
//!
//! - `colecao-linhas`: quantas linhas ela tem. Sem ela, 40;
//! - `colecao-velha`: quantas leituras das cartas ainda dizem que algo mudou no meio;
//! - `colecao-largada`: quantas o banco ainda larga.

use std::rc::Rc;

use grimorio_core::{
    collection::{
        CardInDecks, CardRef, CardUse, CollectionCard, CollectionCardId, CollectionEdit,
        CollectionRead, CollectionStore, CollectionWritten, CsvAnswer, CsvCard, DeckCardCopies,
        ImportId, Imported, Location, LocationId, NewCollectionCard, Place, Shelves, SomeCopies,
        Totals, Withdrawal, Withdrawn,
    },
    csv::{CardCondition, CardFinish},
    decks::DeckId,
    import::ImportConfirmation,
    storage::{Reply, StoreError},
    tags::{Tag, TagChange, TagCreated, TagEdit, TagKey, TagKind, TagStore, fixed_tags},
};

use super::{MemoryAccess, cards::printings, count_down, planned_failure, read, wait};

/// Os locais. O último fica vazio.
const LOCATIONS: [&str; 3] = ["Fichário azul", "Caixa da estante", "Caixa vazia"];

pub(super) struct MemoryCollection(pub(super) Rc<MemoryAccess>);

impl MemoryCollection {
    fn reply<T: 'static>(
        &self,
        call: &'static str,
        run: impl FnOnce() -> Result<T, StoreError> + 'static,
    ) -> Reply<T> {
        let access = self.0.clone();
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

fn lines() -> Vec<CollectionCard> {
    let count = read("colecao-linhas").and_then(|count| count.parse().ok());
    let printings = printings();
    let cards = printings.iter().cycle().take(count.unwrap_or(40));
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
    Box::pin(async { Err(StoreError::Invalid("a coleção de mentira só se lê".into())) })
}

impl CollectionStore for MemoryCollection {
    fn shelves(&self) -> Reply<Shelves> {
        self.reply("shelves", || {
            let cards = lines();
            let cover = |place: &Place| {
                let card = cards.iter().find(|card| is_in(card, place));
                card.and_then(|card| card.printing_id.clone())
            };
            let locations = LOCATIONS.iter().enumerate().map(|(at, name)| {
                let place = Place::Location(location(at));
                Location {
                    id: location(at),
                    name: (*name).to_owned(),
                    cover: None,
                    priciest: cover(&place),
                    totals: totals(&cards, &place),
                }
            });
            Ok(Shelves {
                locations: locations.collect(),
                unplaced: totals(&cards, &Place::Unplaced),
                all: totals(&cards, &Place::Everywhere),
                unplaced_priciest: cover(&Place::Unplaced),
                all_priciest: cover(&Place::Everywhere),
            })
        })
    }

    fn cards(&self, place: Place) -> Reply<CollectionRead> {
        self.reply("cards", move || {
            if count_down("colecao-largada") {
                return Err(StoreError::ReadDropped);
            }
            let mut cards = lines();
            cards.retain(|card| is_in(card, &place));
            Ok(CollectionRead {
                cards,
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

    fn import(&self, _: ImportId, _: Vec<NewCollectionCard>) -> Reply<Imported> {
        refused()
    }

    fn import_csv(
        &self,
        _: ImportId,
        _: Vec<CsvCard>,
        _: Option<ImportConfirmation>,
    ) -> Reply<CsvAnswer> {
        refused()
    }

    fn set_quantity(&self, _: CollectionCardId, _: u32) -> Reply<CollectionWritten> {
        refused()
    }

    fn remove_cards(&self, _: Vec<CollectionCardId>) -> Reply<CollectionWritten> {
        refused()
    }

    fn clear(&self, _: Place) -> Reply<CollectionWritten> {
        refused()
    }

    fn move_cards(
        &self,
        _: Vec<CollectionCardId>,
        _: Option<LocationId>,
    ) -> Reply<CollectionWritten> {
        refused()
    }

    fn move_copies(&self, _: Vec<SomeCopies>, _: Option<LocationId>) -> Reply<CollectionWritten> {
        refused()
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

    fn withdraw(&self, _: Vec<Withdrawal>, _: Place, _: bool) -> Reply<Withdrawn> {
        refused()
    }

    fn find_cards(&self, _: Vec<CardRef>) -> Reply<Vec<CardUse>> {
        refused()
    }

    fn deck_copies(&self, _: DeckId) -> Reply<Vec<DeckCardCopies>> {
        refused()
    }

    fn usage(&self) -> Reply<Vec<CardUse>> {
        refused()
    }

    fn in_decks(&self) -> Reply<Vec<CardInDecks>> {
        refused()
    }

    fn set_shared(&self, _: CardRef, _: Option<u32>) -> Reply<CardUse> {
        refused()
    }
}

/// Só o nome da etiqueta de quem usa.
pub(super) struct MemoryTags;

impl TagStore for MemoryTags {
    fn list(&self) -> Reply<Vec<Tag>> {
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

    fn create(&self, _: String, _: Option<String>) -> Reply<TagCreated> {
        refused()
    }

    fn update(&self, _: TagKey, _: TagChange) -> Reply<Tag> {
        refused()
    }

    fn delete(&self, _: TagKey) -> Reply<u64> {
        refused()
    }
}
