//! As chamadas ao banco em texto. Cada interface do núcleo é declarada uma vez,
//! e dali saem o pedido, quem o envia e quem o atende: os tipos não se separam.

use std::fmt::Display;
use std::pin::Pin;
use std::sync::atomic::{AtomicU32, Ordering};

use grimorio_core::account::{AccountAnswer, AccountContent, AccountPart, AccountStore};
use grimorio_core::backup::{BackupAnswer, BackupEntered, BackupStore};
use grimorio_core::batch::{
    Batch, BatchAsk, BatchDefaults, BatchId, BatchRead, BatchStarted, BatchStore, Kept,
};
use grimorio_core::collection::{
    CardInDecks, CardRef, CardUse, CollectionCard, CollectionCardId, CollectionEdit,
    CollectionImport, CollectionPart, CollectionRead, CollectionStore, CollectionUse,
    CollectionWritten, CopiesEdit, CsvAnswer, CsvCard, DeckCardCopies, ImportId, Imported,
    Location, LocationId, NewCollectionCard, Place, Shelves, SomeCopies, Withdrawal, Withdrawn,
};
use grimorio_core::deck_import::CardZone;
use grimorio_core::decks::{
    CardsWritten, Deck, DeckCardId, DeckChange, DeckId, DeckStore, DeckSummary, DeckWritten,
    NewDeckCard, Printing, PrintingChange,
};
use grimorio_core::import::{ImportChoice, ImportConfirmation, ImportTotals};
use grimorio_core::print_index::{PrintIndexStore, PrintsHere};
use grimorio_core::search::{
    CardIndex, IndexFile, IndexState, KnownCards, LearnedPrinting, Listed, MissingPrinting,
    UnknownPrinting,
};
use grimorio_core::storage::{Reply, StoreError};
use grimorio_core::tags::{Tag, TagChange, TagCreated, TagEdit, TagKey, TagStore};
use grimorio_core::undo::CollectionUndo;
#[cfg(feature = "store")]
use grimorio_store::Store;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize, Serializer};

/// Quantas linhas da coleção vêm em cada parte.
const PART: u32 = 5_000;

/// Leva o pedido até o banco e traz a resposta, os dois em texto. O pedido sai já, ainda que
/// ninguém espere a resposta, e os clones são da mesma ligação.
pub trait Transport: Clone + 'static {
    fn send(&self, call: String) -> Pin<Box<dyn Future<Output = Result<String, StoreError>>>>;
}

/// As interfaces do núcleo sobre um [`Transport`].
#[derive(Debug, Clone)]
pub struct Remote<T>(pub T);

impl<T: Transport> Remote<T> {
    fn ask<R: DeserializeOwned + 'static>(&self, call: serde_json::Result<String>) -> Reply<R> {
        let answer = call.map(|call| self.0.send(call));
        Box::pin(async move {
            let answer = answer.map_err(unreadable)?.await?;
            serde_json::from_str::<Result<R, StoreError>>(&answer).map_err(unreadable)?
        })
    }
}

#[cfg(feature = "store")]
/// Atende um pedido. A resposta é o `Result` da chamada, em texto.
pub fn answer(store: &mut Store, call: &str) -> String {
    match serde_json::from_str(call) {
        Ok(Call::Decks(call)) => call.answer(store),
        Ok(Call::Collection(call)) => call.answer(store),
        Ok(Call::Imports(call)) => call.answer(store),
        Ok(Call::Uses(call)) => call.answer(store),
        Ok(Call::Parts(call)) => call.answer(store),
        Ok(Call::Tags(call)) => call.answer(store),
        Ok(Call::Known(call)) => call.answer(store),
        Ok(Call::Index(call)) => call.answer(store),
        Ok(Call::Prints(call)) => call.answer(store),
        Ok(Call::Backup(call)) => call.answer(store),
        Ok(Call::Account(call)) => call.answer(store),
        Ok(Call::Batches(call)) => call.answer(store),
        Err(error) => encode::<()>(&Err(unreadable(error))),
    }
}

#[cfg(feature = "store")]
/// Se o pedido mexe no arquivo de backup, e por isso precisa da pasta dele.
pub fn needs_backups(call: &str) -> bool {
    let call = serde_json::from_str(call);
    matches!(call, Ok(Call::Backup(call)) if !matches!(call, BackupCall::last {}))
}

#[cfg(feature = "store")]
/// A resposta a um pedido que o banco não atendeu.
pub fn refuse(error: StoreError) -> String {
    encode::<()>(&Err(error))
}

#[cfg(feature = "store")]
/// O texto de uma resposta.
fn encode<R: Serialize>(answer: &Result<R, StoreError>) -> String {
    serde_json::to_string(answer).unwrap_or_else(|error| encode::<()>(&Err(unreadable(error))))
}

fn unreadable(error: impl Display) -> StoreError {
    StoreError::Failed(format!("mensagem do banco: {error}"))
}

/// Um pedido a uma das interfaces, para quem o atende. Quem o escreve é o `Asked`.
#[cfg(feature = "store")]
#[derive(Debug, Deserialize)]
enum Call {
    Decks(DeckCall),
    Collection(CollectionCall),
    Imports(ImportCall),
    Uses(UseCall),
    Parts(PartCall),
    Tags(TagCall),
    Known(KnownCall),
    Index(IndexCall),
    Prints(PrintsCall),
    Backup(BackupCall),
    Account(AccountCall),
    Batches(BatchCall),
}

/// O mesmo texto de um `Call`, com os pedidos de uma interface só: a página inicial leva a
/// escrita dos que ela faz, e não a dos outros.
struct Asked<'a, C>(&'static str, &'a C);

impl<C: Serialize> Serialize for Asked<'_, C> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_newtype_variant("Call", 0, self.0, self.1)
    }
}

/// A leitura da coleção em partes. [`CollectionStore::cards`] as junta.
trait CardParts {
    fn begin(&self, read: u32, place: Place, most: u32) -> Reply<CollectionPart>;
    fn next(&self, read: u32, most: u32) -> Reply<CollectionPart>;
    fn drop(&self, read: u32) -> Reply<()>;
}

/// Uma leitura em andamento. Largada antes da última parte, manda o banco largar o resto.
struct Reading<T: Transport> {
    remote: Remote<T>,
    read: u32,
    is_over: bool,
}

impl<T: Transport> Reading<T> {
    /// O número não se repete nesta página, nem depois de o worker ser trocado.
    fn new(remote: &Remote<T>) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        Self {
            remote: remote.clone(),
            read: NEXT.fetch_add(1, Ordering::Relaxed),
            is_over: false,
        }
    }

    async fn join(mut self, first: Reply<CollectionPart>) -> Result<CollectionRead, StoreError> {
        let mut answer = first.await;
        let mut cards = Vec::new();
        loop {
            // Com erro o banco pode ainda ter o resto, como na resposta que não se leu: a
            // leitura não acabou, e o `Drop` o manda largar.
            let part = answer?;
            self.is_over = !part.has_more;
            cards.extend(part.cards);
            if self.is_over {
                return Ok(CollectionRead {
                    cards,
                    is_outdated: part.is_outdated,
                });
            }
            answer = CardParts::next(&self.remote, self.read, PART).await;
        }
    }
}

impl<T: Transport> Drop for Reading<T> {
    fn drop(&mut self) {
        if !self.is_over {
            // O pedido já saiu, e a resposta não diz nada.
            drop(CardParts::drop(&self.remote, self.read));
        }
    }
}

macro_rules! calls {
    ($(#[$doc:meta])* $call:ident, $interface:ident as $area:ident {
        $(fn $name:ident($($arg:ident: $type:ty),*) -> $reply:ty = |$store:ident| $work:expr;)*
        $(own { $($own:tt)* })?
    }) => {
        $(#[$doc])*
        #[derive(Debug, Serialize, Deserialize)]
        #[expect(non_camel_case_types, reason = "o nome é o da chamada")]
        enum $call {
            $($name { $($arg: $type),* },)*
        }

        // A área vai no texto pelo nome, e aqui o compilador confere que ela é a deste pedido.
        #[cfg(feature = "store")]
        const _: fn($call) -> Call = Call::$area;

        #[cfg(feature = "store")]
        impl $call {
            fn answer(self, store: &mut Store) -> String {
                match self {
                    $(Self::$name { $($arg),* } => {
                        let $store = store;
                        let answer: Result<$reply, StoreError> = $work;
                        encode(&answer)
                    })*
                }
            }
        }

        impl<T: Transport> $interface for Remote<T> {
            $(fn $name(&self, $($arg: $type),*) -> Reply<$reply> {
                let call = $call::$name { $($arg),* };
                self.ask(serde_json::to_string(&Asked(stringify!($area), &call)))
            })*
            $($($own)*)?
        }
    };
}

calls! {
    /// Os pedidos de `DeckStore`.
    #[allow(clippy::large_enum_variant, reason = "um pedido por vez, e ele já vira texto")]
    DeckCall, DeckStore as Decks {
        fn list() -> Vec<DeckSummary> = |s| s.list_decks();
        fn read(deck: DeckId) -> Deck = |s| s.read_deck(&deck);
        fn create(name: String, format: Option<String>) -> DeckSummary =
            |s| s.create_deck(&name, format.as_deref());
        fn update(deck: DeckId, change: DeckChange) -> DeckWritten =
            |s| s.update_deck(&deck, &change);
        fn reorder(decks: Vec<DeckId>) -> () = |s| s.reorder_decks(&decks);
        fn delete(deck: DeckId) -> () = |s| s.delete_deck(&deck);
        fn add_card(deck: DeckId, card: NewDeckCard) -> CardsWritten = |s| s.add_card(&deck, &card);
        fn add_cards(deck: DeckId, cards: Vec<NewDeckCard>) -> CardsWritten =
            |s| s.add_cards(&deck, &cards);
        fn set_quantity(card: DeckCardId, quantity: u32) -> CardsWritten =
            |s| s.set_card_quantity(&card, quantity);
        fn remove_cards(cards: Vec<DeckCardId>) -> CardsWritten = |s| s.remove_cards(&cards);
        fn clear(deck: DeckId) -> CardsWritten = |s| s.clear_deck(&deck);
        fn move_cards(cards: Vec<DeckCardId>, zone: CardZone) -> CardsWritten =
            |s| s.move_cards(&cards, zone);
        fn tag_cards(cards: Vec<DeckCardId>, edit: TagEdit) -> CardsWritten =
            |s| s.tag_cards(&cards, &edit);
        fn set_proxy(cards: Vec<DeckCardId>, proxy: bool) -> CardsWritten =
            |s| s.set_cards_proxy(&cards, proxy);
        fn set_printings(changes: Vec<PrintingChange>) -> CardsWritten =
            |s| s.set_card_printings(&changes);
        fn replace_cards(deck: DeckId, cards: Vec<NewDeckCard>) -> CardsWritten =
            |s| s.replace_cards(&deck, &cards);
        fn lacks_card_data() -> bool = |s| s.lacks_card_data();
    }
}

calls! {
    /// Os pedidos de `CollectionStore`.
    #[allow(clippy::large_enum_variant, reason = "um pedido por vez, e ele já vira texto")]
    CollectionCall, CollectionStore as Collection {
        fn shelves() -> Shelves = |s| s.shelves();
        fn create_location(name: String) -> Location = |s| s.create_location(&name);
        fn rename_location(location: LocationId, name: String) -> Location =
            |s| s.rename_location(&location, &name);
        fn set_location_cover(location: LocationId, printing: Option<String>) -> Location =
            |s| s.set_location_cover(&location, printing.as_deref());
        fn reorder_locations(locations: Vec<LocationId>) -> () = |s| s.reorder_locations(&locations);
        fn delete_location(location: LocationId) -> CollectionWritten =
            |s| s.delete_location(&location);
        fn pending() -> Vec<CollectionCard> = |s| s.pending_collection();
        fn add_card(card: NewCollectionCard) -> CollectionWritten = |s| s.add_to_collection(&card);
        fn set_quantity(card: CollectionCardId, quantity: u32) -> CollectionWritten =
            |s| s.set_collection_quantity(&card, quantity);
        fn remove_cards(cards: Vec<CollectionCardId>) -> CollectionWritten =
            |s| s.remove_from_collection(&cards);
        fn clear(place: Place) -> CollectionWritten = |s| s.clear_collection(&place);
        fn move_cards(
            cards: Vec<CollectionCardId>, location: Option<LocationId>
        ) -> CollectionWritten = |s| s.move_collection(&cards, location.as_ref());
        fn move_copies(copies: Vec<SomeCopies>, location: Option<LocationId>) -> CollectionWritten =
            |s| s.move_collection_copies(&copies, location.as_ref());
        fn tag_cards(cards: Vec<CollectionCardId>, edit: TagEdit) -> CollectionWritten =
            |s| s.tag_collection(&cards, &edit);
        fn set_proxy(cards: Vec<CollectionCardId>, proxy: bool) -> CollectionWritten =
            |s| s.set_collection_proxy(&cards, proxy);
        fn edit_cards(edits: Vec<CollectionEdit>) -> CollectionWritten =
            |s| s.edit_collection(&edits);
        fn set_for_trade(cards: Vec<CollectionCardId>, for_trade: bool) -> CollectionWritten =
            |s| s.set_for_trade(&cards, for_trade);
        fn edit_copies(edit: CopiesEdit) -> CollectionWritten =
            |s| s.edit_collection_copies(&edit);
        fn restore(undo: CollectionUndo) -> CollectionWritten = |s| s.restore_collection(&undo);
        own {
            fn cards(&self, place: Place) -> Reply<CollectionRead> {
                let reading = Reading::new(self);
                // Sai agora, antes de alguém esperar: a ordem é a dos pedidos.
                let first = CardParts::begin(self, reading.read, place, PART);
                Box::pin(reading.join(first))
            }
        }
    }
}

calls! {
    /// Os pedidos de `CollectionImport`.
    ImportCall, CollectionImport as Imports {
        fn import(import: ImportId, cards: Vec<NewCollectionCard>) -> Imported =
            |s| s.import_collection(&import, &cards);
        fn import_csv(
            import: ImportId, cards: Vec<CsvCard>, confirmation: Option<ImportConfirmation>
        ) -> CsvAnswer = |s| s.import_csv(&import, &cards, confirmation.as_ref());
    }
}

calls! {
    /// Os pedidos de `CollectionUse`.
    UseCall, CollectionUse as Uses {
        fn withdraw(cards: Vec<Withdrawal>, from: Place, proxies: bool) -> Withdrawn =
            |s| s.withdraw(&cards, &from, proxies);
        fn find_cards(cards: Vec<CardRef>) -> Vec<CardUse> = |s| s.find_cards(&cards);
        fn deck_copies(deck: DeckId) -> Vec<DeckCardCopies> = |s| s.deck_copies(&deck);
        fn usage() -> Vec<CardUse> = |s| s.card_usage();
        fn in_decks() -> Vec<CardInDecks> = |s| s.in_decks();
        fn set_shared(card: CardRef, copies: Option<u32>) -> CardUse =
            |s| s.set_shared(&card, copies);
    }
}

calls! {
    /// Os pedidos de `CardParts`.
    PartCall, CardParts as Parts {
        fn begin(read: u32, place: Place, most: u32) -> CollectionPart =
            |s| s.begin_cards(read, &place, most);
        fn next(read: u32, most: u32) -> CollectionPart = |s| s.next_cards(read, most);
        fn drop(read: u32) -> () = |s| { s.drop_cards(read); Ok(()) };
    }
}

calls! {
    /// Os pedidos de `TagStore`.
    TagCall, TagStore as Tags {
        fn list() -> Vec<Tag> = |s| s.list_tags();
        fn create(label: String, color: Option<String>) -> TagCreated =
            |s| s.create_tag(&label, color.as_deref());
        fn update(tag: TagKey, change: TagChange) -> Tag = |s| s.update_tag(&tag, &change);
        fn delete(tag: TagKey) -> u64 = |s| s.delete_tag(&tag);
    }
}

calls! {
    /// Os pedidos de `KnownCards`.
    KnownCall, KnownCards as Known {
        fn by_names(names: Vec<String>) -> Vec<Vec<Printing>> = |s| s.known_by_names(&names);
        fn containing(text: String, limit: u32) -> Vec<Printing> =
            |s| s.known_containing(&text, limit);
        fn of_card(oracle_id: String) -> Vec<Printing> = |s| s.known_of_card(&oracle_id);
        fn remember(printings: Vec<Printing>) -> () = |s| s.remember(&printings);
        fn missing() -> Vec<MissingPrinting> = |s| s.missing_printings();
        fn with_data(limit: u32) -> Vec<String> = |s| s.printings_with_data(limit);
        fn learn(printings: Vec<LearnedPrinting>, unknown: Vec<UnknownPrinting>) -> () =
            |s| s.learn(&printings, &unknown);
    }
}

calls! {
    /// Os pedidos de `CardIndex`.
    IndexCall, CardIndex as Index {
        fn state() -> Option<IndexState> = |s| s.index_state();
        fn containing(text: String, limit: u32) -> Vec<Printing> =
            |s| s.index_containing(&text, limit);
        fn named(text: String) -> Vec<Printing> = |s| s.index_named(&text);
        fn by_names(names: Vec<String>) -> Vec<Vec<Listed>> = |s| s.index_by_names(&names);
        fn begin(file: IndexFile) -> () = |s| s.begin_index(&file);
        fn append(part: String) -> () = |s| s.append_index(&part);
        fn finish() -> () = |s| s.finish_index();
    }
}

calls! {
    /// Os pedidos de `PrintIndexStore`.
    PrintsCall, PrintIndexStore as Prints {
        fn state() -> Option<PrintsHere> = |s| s.prints_here();
        fn checking() -> () = |s| s.checking_prints();
        fn begin(file: IndexFile) -> () = |s| s.begin_prints(&file);
        fn append(part: String) -> () = |s| s.append_prints(&part);
        fn finish() -> () = |s| s.finish_prints();
    }
}

calls! {
    /// Os pedidos de `BackupStore`.
    BackupCall, BackupStore as Backup {
        fn begin(bytes: u32) -> () = |s| s.begin_backup(bytes);
        fn append(at: u32, part: String) -> () = |s| s.append_backup(at, &part);
        fn read() -> ImportTotals = |s| s.read_backup();
        fn finish(
            attempt: ImportId, choice: ImportChoice, confirmation: Option<ImportConfirmation>
        ) -> BackupAnswer = |s| s.finish_backup(&attempt, choice, confirmation.as_ref());
        fn entered(attempt: ImportId) -> Option<BackupEntered> = |s| s.entered_backup(&attempt);
        fn cancel() -> () = |s| { s.cancel_backup(); Ok(()) };
        fn last() -> Option<i64> = |s| s.last_backup();
    }
}

calls! {
    /// Os pedidos de `AccountStore`.
    AccountCall, AccountStore as Account {
        fn begin(account: String, rows: u32) -> () = |s| s.begin_account(account, rows);
        fn append(part: AccountPart) -> () = |s| s.append_account(part);
        fn read() -> AccountContent = |s| s.read_account();
        fn finish(
            choice: ImportChoice, confirmation: Option<ImportConfirmation>
        ) -> AccountAnswer = |s| s.finish_account(choice, confirmation.as_ref());
        fn cancel() -> () = |s| { s.cancel_account(); Ok(()) };
        fn last(account: String) -> Option<i64> = |s| s.last_account(&account);
    }
}

calls! {
    /// Os pedidos de `BatchStore`.
    #[allow(clippy::large_enum_variant, reason = "um pedido por vez, e ele já vira texto")]
    BatchCall, BatchStore as Batches {
        fn open() -> Option<BatchRead> = |s| s.open_batch();
        fn start(batch: BatchId, defaults: BatchDefaults) -> BatchStarted =
            |s| s.start_batch(&batch, &defaults);
        fn set_defaults(batch: BatchId, defaults: BatchDefaults) -> Batch =
            |s| s.set_batch_defaults(&batch, &defaults);
        fn keep(batch: BatchId, card: BatchAsk) -> Kept = |s| s.keep_batch_card(&batch, &card);
        fn close(batch: BatchId, is_checked: bool) -> i64 = |s| s.close_batch(&batch, is_checked);
    }
}

#[cfg(all(test, feature = "store", not(target_arch = "wasm32")))]
mod tests {
    use std::cell::RefCell;
    use std::error::Error;
    use std::pin::Pin;
    use std::rc::Rc;
    use std::task::{Context, Poll, Waker};

    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use futures_channel::oneshot::{Sender, channel};
    use grimorio_core::account::{AccountAnswer, AccountPart, AccountStore};
    use grimorio_core::backup::{BackupAnswer, BackupStore, LAST_VERSION};
    use grimorio_core::batch::{
        BatchAsk, BatchDefaults, BatchEntry, BatchId, BatchReading, BatchStep, BatchStore, Kept,
    };
    use grimorio_core::card_meta::Color;
    use grimorio_core::collection::{
        CardRef, CollectionCard, CollectionEdit, CollectionImport, CollectionStore, CollectionUse,
        CopiesEdit, CsvAnswer, CsvCard, ImportId, LocationId, NewCollectionCard, Place, SomeCopies,
        Withdrawal,
    };
    use grimorio_core::csv::{CardCondition, CardFinish};
    use grimorio_core::deck_import::CardZone;
    use grimorio_core::decks::{
        DeckChange, DeckId, DeckStore, NewDeckCard, NewPrinting, Printing, PrintingChange,
    };
    use grimorio_core::import::{
        ImportChoice, RawCard, RawDeck, RawLine, RawLocation, RawOwned, RawShared, RawTag,
    };
    use grimorio_core::print_index::PrintIndexStore;
    use grimorio_core::search::{
        CardIndex, IndexFile, KnownCards, LearnedPrinting, UnknownPrinting,
    };
    use grimorio_core::storage::{Reply, StoreError, StoreStatus};
    use grimorio_core::tags::{TagChange, TagEdit};
    use grimorio_store::{BackupFolder, PrintFolder, Store};
    use rusqlite::Connection;

    use super::{Remote, Transport, answer, refuse};

    /// O worker, sem worker: o texto vai e volta na mesma thread.
    #[derive(Clone)]
    struct Wire(Rc<RefCell<Store>>);

    impl Transport for Wire {
        fn send(&self, call: String) -> Pin<Box<dyn Future<Output = Result<String, StoreError>>>> {
            let reply = answer(&mut self.0.borrow_mut(), &call);
            Box::pin(async move { Ok(reply) })
        }
    }

    /// Responde sempre o mesmo.
    #[derive(Clone)]
    struct Fixed(Result<String, StoreError>);

    impl Transport for Fixed {
        fn send(&self, _: String) -> Pin<Box<dyn Future<Output = Result<String, StoreError>>>> {
            let reply = self.0.clone();
            Box::pin(async move { reply })
        }
    }

    fn now<T>(mut reply: Reply<T>) -> Result<T, StoreError> {
        let poll = reply.as_mut().poll(&mut Context::from_waker(Waker::noop()));
        assert!(poll.is_ready());
        let Poll::Ready(answer) = poll else {
            return Err(StoreError::Interrupted);
        };
        answer
    }

    fn printing(edition: &str) -> Printing {
        Printing {
            id: edition.to_owned(),
            oracle_id: "opt".to_owned(),
            set_code: "dmr".to_owned(),
            collector_number: "60".to_owned(),
            lang: "pt".to_owned(),
            name: "Opt".to_owned(),
            printed_name: Some("Optar \"já\"".to_owned()),
            type_line: "Instant".to_owned(),
            oracle_text: "Vidência 1.\nCompre um card.".to_owned(),
            mana_cost: "{U}".to_owned(),
            mana_value: 1.5,
            colors: vec![Color::Blue],
            color_identity: vec![Color::Blue],
            layout: "normal".to_owned(),
            has_back: false,
        }
    }

    fn card(edition: &str) -> NewDeckCard {
        NewDeckCard {
            zone: CardZone::Main,
            name: "Opt".to_owned(),
            quantity: 2,
            finish: CardFinish::Etched,
            proxy: false,
            printing: Some(NewPrinting::Asked(printing(edition))),
        }
    }

    /// Cada chamada passa pelo texto e faz no banco o que o nome dela diz.
    #[test]
    fn every_call_crosses_as_itself() {
        let store = Store::new(Connection::open_in_memory().unwrap()).unwrap();
        let store = Rc::new(RefCell::new(store));
        let remote: Rc<dyn DeckStore> = Rc::new(Remote(Wire(store.clone())));

        let one = now(remote.create("Um".into(), Some("modern".into()))).unwrap();
        let two = now(remote.create("Dois".into(), None)).unwrap();
        now(remote.reorder(vec![one.id.clone(), two.id.clone()])).unwrap();
        now(remote.update(one.id.clone(), DeckChange::Name("Primeiro".into()))).unwrap();
        let names = now(remote.list())
            .unwrap()
            .into_iter()
            .map(|deck| deck.name);
        assert_eq!(names.collect::<Vec<_>>(), ["Primeiro", "Dois"]);

        let read = || now(remote.read(one.id.clone())).unwrap();
        now(remote.add_card(one.id.clone(), card("a"))).unwrap();
        assert_eq!(read(), store.borrow().read_deck(&one.id).unwrap());
        let line = read().cards[0].id.clone();
        now(remote.set_quantity(line.clone(), 3)).unwrap();
        now(remote.move_cards(vec![line.clone()], CardZone::Side)).unwrap();
        now(remote.set_proxy(vec![line.clone()], true)).unwrap();
        let change = PrintingChange {
            card: line.clone(),
            printing: printing("b"),
            name: None,
            finish: None,
        };
        now(remote.set_printings(vec![change])).unwrap();
        let found = &read().cards[0];
        assert_eq!(found.printing, Some(printing("b")));
        assert_eq!(
            (found.quantity, found.zone, found.proxy),
            (3, CardZone::Side, true)
        );

        now(remote.replace_cards(one.id.clone(), vec![card("c")])).unwrap();
        assert_eq!(read().cards.len(), 2);
        let written = now(remote.remove_cards(vec![line.clone()])).unwrap();
        assert_eq!(written.removed, [line]);
        now(remote.clear(one.id.clone())).unwrap();
        assert_eq!(read().cards, []);
        let list = vec![card("a"), card("b"), card("a")];
        let written = now(remote.add_cards(one.id.clone(), list)).unwrap();
        let left_out = written
            .left_out
            .iter()
            .map(|out| (out.entered, out.left_out));
        assert_eq!(left_out.collect::<Vec<_>>(), [(4, 2)]);
        let copies: Vec<_> = read().cards.iter().map(|card| card.quantity).collect();
        assert_eq!(copies, [2, 2]);
        assert_eq!(now(remote.lacks_card_data()), Ok(false));
        now(remote.delete(one.id.clone())).unwrap();
        assert_eq!(now(remote.read(one.id)), Err(StoreError::NotFound));
    }

    fn owned(location: &LocationId, quantity: u32) -> NewCollectionCard {
        NewCollectionCard {
            name: "Opt".to_owned(),
            location: Some(location.clone()),
            quantity,
            finish: CardFinish::Foil,
            condition: CardCondition::NearMint,
            proxy: false,
            for_trade: true,
            printing: Some(printing("a")),
        }
    }

    #[test]
    fn every_known_call_crosses_as_itself() {
        let store = Store::new(Connection::open_in_memory().unwrap()).unwrap();
        let remote: Rc<dyn KnownCards> = Rc::new(Remote(Wire(Rc::new(RefCell::new(store)))));
        now(remote.remember(vec![printing("a")])).unwrap();
        let names = vec!["Nada".to_owned(), "optar \"já\"".to_owned()];
        let found = now(remote.by_names(names)).unwrap();
        assert_eq!(found, [vec![], vec![printing("a")]]);
        let found = now(remote.containing("op".to_owned(), 5)).unwrap();
        assert_eq!(found, [printing("a")]);
        let found = now(remote.of_card("opt".to_owned())).unwrap();
        assert_eq!(found, [printing("a")]);
        assert_eq!(now(remote.missing()), Ok(vec![]));
        assert_eq!(now(remote.with_data(3)), Ok(vec![]));
        let learned = LearnedPrinting {
            printing: printing("b"),
            is_digital: false,
        };
        let unknown = UnknownPrinting {
            id: "c".to_owned(),
            reason: "motivo".to_owned(),
        };
        now(remote.learn(vec![learned], vec![unknown])).unwrap();
        let found = now(remote.of_card("opt".to_owned())).unwrap();
        assert_eq!(found, [printing("a"), printing("b")]);
    }

    /// Este banco não tem onde guardar o índice, e cada chamada volta com a resposta dela.
    /// O arquivo de verdade é com os testes do banco.
    #[test]
    fn every_index_call_crosses_as_itself() {
        let store = Store::new(Connection::open_in_memory().unwrap()).unwrap();
        let remote: Rc<dyn CardIndex> = Rc::new(Remote(Wire(Rc::new(RefCell::new(store)))));
        assert_eq!(now(remote.state()), Ok(None));
        assert_eq!(now(remote.containing("op".to_owned(), 5)), Ok(vec![]));
        let names = vec!["Opt".to_owned(), "Nada".to_owned()];
        assert_eq!(now(remote.by_names(names)), Ok(vec![vec![], vec![]]));
        let file = IndexFile {
            sha256: "0".repeat(64),
            opened_bytes: 1,
        };
        assert_eq!(now(remote.begin(file)), Err(StoreError::Unsupported));
        let part = now(remote.append("AAAA".to_owned()));
        assert_eq!(part, Err(StoreError::Unsupported));
        assert_eq!(now(remote.finish()), Err(StoreError::Unsupported));
    }

    /// Cada pedido tem uma resposta que só ele dá.
    #[test]
    fn every_prints_call_crosses_as_itself() {
        let folder = std::env::temp_dir().join(format!("grimorio-calls-{}", std::process::id()));
        let store = Store::new(Connection::open_in_memory().unwrap()).unwrap();
        let store = store.with_prints(PrintFolder::new(&folder));
        let remote: Rc<dyn PrintIndexStore> = Rc::new(Remote(Wire(Rc::new(RefCell::new(store)))));
        assert_eq!(now(remote.state()), Ok(None));
        assert_eq!(now(remote.checking()), Ok(()));
        assert!(folder.join("conferido").exists());
        std::fs::remove_dir_all(&folder).unwrap();
        let file = IndexFile {
            sha256: "0".repeat(64),
            opened_bytes: 1,
        };
        let impossible = IndexFile {
            sha256: String::new(),
            ..file.clone()
        };
        let invalid = |answer| matches!(answer, Err(StoreError::Invalid(_)));
        assert!(invalid(now(remote.begin(impossible))));
        assert_eq!(now(remote.begin(file)), Ok(()));
        assert!(invalid(now(remote.append("?".to_owned()))));
        assert!(invalid(now(remote.finish())));
    }

    /// O banco do aplicativo antigo, com um deck e uma linha da coleção inventados.
    fn old_backup(path: &std::path::Path) -> Result<Vec<u8>, Box<dyn Error>> {
        let schema = include_str!("../../grimorio-store/tests/backup-antigo/esquema.sql");
        let conn = Connection::open(path)?;
        conn.execute_batch(schema)?;
        conn.execute_batch(
            "INSERT INTO decks (id, name, created_at) VALUES (1, 'Burn', 1600000000000);
             INSERT INTO deck_cards (deck_id, name, quantity) VALUES (1, 'Opt', 4);
             INSERT INTO collection (name, match_key, quantity) VALUES ('Opt', 'opt', 3);",
        )?;
        conn.pragma_update(None, "user_version", LAST_VERSION)?;
        drop(conn);
        Ok(std::fs::read(path)?)
    }

    #[test]
    fn every_backup_call_crosses_as_itself() {
        let attempt = |at| ImportId(format!("00000000-0000-4000-8000-{at:012}"));
        let folder =
            std::env::temp_dir().join(format!("grimorio-calls-backup-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = old_backup(&folder.join("antigo.db")).unwrap();
        let store = Store::new(Connection::open_in_memory().unwrap()).unwrap();
        let store = store.with_backups(BackupFolder::new(folder.join("chega")));
        let wire = Remote(Wire(Rc::new(RefCell::new(store))));
        let remote: Rc<dyn BackupStore> = Rc::new(wire.clone());
        let account: Rc<dyn AccountStore> = Rc::new(wire);
        let send = || {
            now(remote.begin(file.len().try_into().unwrap())).unwrap();
            let (first, second) = file.split_at(5_000);
            now(remote.append(0, STANDARD.encode(first))).unwrap();
            now(remote.append(5_000, STANDARD.encode(second))).unwrap();
        };

        assert_eq!(now(remote.last()), Ok(None));
        // Largar o backup não larga a conta que chegava.
        now(account.begin("ana".to_owned(), 1)).unwrap();
        send();
        now(remote.cancel()).unwrap();
        let gone = now(remote.finish(attempt(1), ImportChoice::Everything, None));
        assert_eq!(gone.err(), Some(StoreError::ArrivalLost));
        let row = RawDeck {
            id: Some(1),
            ..RawDeck::default()
        };
        let part = AccountPart::Decks(vec![row]);
        assert_eq!(now(account.append(part)), Ok(()));

        let gone = now(remote.read());
        assert_eq!(gone.err(), Some(StoreError::ArrivalLost));

        send();
        let totals = now(remote.read()).unwrap();
        assert_eq!((totals.decks, totals.collection_copies), (1, 3));
        assert_eq!(now(remote.last()), Ok(None), "ler não grava");
        let answer = now(remote.finish(attempt(1), ImportChoice::Decks, None)).unwrap();
        let done = match answer {
            BackupAnswer::Done(done) => Some(done),
            _ => None,
        }
        .unwrap();
        assert_eq!(
            (done.summary.decks.len(), done.summary.collection_copies),
            (1, 0),
            "só os decks"
        );
        assert_eq!(now(remote.last()), Ok(Some(done.done_at)));
        let entered = now(remote.entered(attempt(1))).unwrap().unwrap();
        assert_eq!(entered.at, done.done_at);
        assert_eq!(now(remote.entered(attempt(2))), Ok(None));

        send();
        let answer = now(remote.finish(attempt(2), ImportChoice::Everything, None)).unwrap();
        let question = match answer {
            BackupAnswer::Ask(question) => Some(question),
            _ => None,
        }
        .unwrap();
        assert_eq!((question.new.decks, question.is_here.decks), (1, 1));
        let yes = Some(question.confirmation);
        let answer = now(remote.finish(attempt(2), ImportChoice::Everything, yes)).unwrap();
        assert!(
            matches!(&answer, BackupAnswer::Done(done) if done.summary.collection_copies == 3),
            "{answer:?}"
        );
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn every_account_call_crosses_as_itself() {
        let store = Store::new(Connection::open_in_memory().unwrap()).unwrap();
        let store = Rc::new(RefCell::new(store));
        let remote: Rc<dyn AccountStore> = Rc::new(Remote(Wire(store.clone())));
        let text = |text: &str| Some(text.to_owned());
        let line = |quantity| RawLine {
            name: text("Opt"),
            quantity: Some(quantity),
            tags: text("[\"u:troca\"]"),
            tags_from: text("manual"),
            ..RawLine::default()
        };
        // Uma linha de cada tabela.
        let parts = [
            AccountPart::Decks(vec![RawDeck {
                id: Some(1),
                name: text("Burn"),
                ..RawDeck::default()
            }]),
            AccountPart::Cards(vec![RawCard {
                id: Some(2),
                deck: Some(1),
                line: line(4),
                zone: text("side"),
                sideboard: None,
            }]),
            AccountPart::Collection(vec![RawOwned {
                id: Some(3),
                line: line(3),
                finish: text("foil"),
                condition: text("NM"),
                location: Some(4),
                ..RawOwned::default()
            }]),
            AccountPart::Locations(vec![RawLocation {
                id: Some(4),
                name: text("Caixa"),
                ..RawLocation::default()
            }]),
            AccountPart::Tags(vec![RawTag {
                id: Some(5),
                key: text("u:troca"),
                label: text("Troca"),
                color: text("#111111"),
            }]),
            AccountPart::Shared(vec![RawShared {
                key: text("opt"),
                quantity: Some(2),
            }]),
        ];
        let send = || {
            now(remote.begin("ana".to_owned(), 6)).unwrap();
            for part in parts.clone() {
                now(remote.append(part)).unwrap();
            }
        };

        send();
        now(remote.cancel()).unwrap();
        let gone = now(remote.finish(ImportChoice::Everything, None));
        assert_eq!(gone.err(), Some(StoreError::ArrivalLost));

        send();
        let content = now(remote.read()).unwrap();
        assert_eq!((content.decks, content.deck_copies), (Some(1), Some(4)));
        assert_eq!(content.collection_copies, Some(3));
        assert_eq!(store.borrow().list_decks(), Ok(Vec::new()), "ler não grava");
        let answer = now(remote.finish(ImportChoice::Everything, None)).unwrap();
        let done = match answer {
            AccountAnswer::Done(done) => Some(done),
            _ => None,
        }
        .unwrap();
        let summary = &done.summary;
        assert_eq!((summary.decks.len(), summary.collection_copies), (1, 3));
        assert_eq!((summary.new_locations, summary.new_tags), (1, 1));
        assert_eq!(summary.shared, 1);
        assert_eq!(now(remote.last("ana".to_owned())), Ok(Some(done.done_at)));
        assert_eq!(now(remote.last("bia".to_owned())), Ok(None));
        let deck = store.borrow().list_decks().unwrap().remove(0).id;
        let card = &store.borrow().read_deck(&deck).unwrap().cards[0];
        assert_eq!((card.quantity, card.zone), (4, CardZone::Side));

        // Um deck a mais na conta: o banco pergunta, e o sim o traz.
        now(remote.begin("ana".to_owned(), 7)).unwrap();
        let another = AccountPart::Decks(vec![RawDeck {
            id: Some(6),
            name: text("Azul"),
            ..RawDeck::default()
        }]);
        for part in parts.iter().cloned().chain([another]) {
            now(remote.append(part)).unwrap();
        }
        let answer = now(remote.finish(ImportChoice::Everything, None)).unwrap();
        let question = match answer {
            AccountAnswer::Ask(question) => Some(question),
            _ => None,
        }
        .unwrap();
        assert_eq!(question.new.decks, 1);
        assert!(question.confirmation.is_some());
        let answer = now(remote.finish(ImportChoice::Everything, question.confirmation)).unwrap();
        assert!(matches!(answer, AccountAnswer::Done(_)), "{answer:?}");
        assert_eq!(store.borrow().list_decks().unwrap().len(), 2);
    }

    /// Como o dos decks, com a coleção.
    #[test]
    fn every_collection_call_crosses_as_itself() {
        let store = Store::new(Connection::open_in_memory().unwrap()).unwrap();
        let store = Rc::new(RefCell::new(store));
        let decks = Remote(Wire(store.clone()));
        let remote: Rc<dyn CollectionStore> = Rc::new(Remote(Wire(store.clone())));
        let imports: Rc<dyn CollectionImport> = Rc::new(Remote(Wire(store.clone())));
        let decks_use: Rc<dyn CollectionUse> = Rc::new(Remote(Wire(store.clone())));

        let one = now(remote.create_location("Um".into())).unwrap().id;
        let two = now(remote.create_location("Dois".into())).unwrap().id;
        now(remote.rename_location(one.clone(), "Primeiro".into())).unwrap();
        let taken = now(remote.rename_location(one.clone(), "Dois".into()));
        assert_eq!(taken, Err(StoreError::NameTaken));
        now(remote.reorder_locations(vec![two.clone(), one.clone()])).unwrap();
        now(remote.add_card(owned(&one, 3))).unwrap();
        now(remote.set_location_cover(one.clone(), Some("a".into()))).unwrap();
        let shelves = now(remote.shelves()).unwrap();
        assert_eq!(shelves, store.borrow().shelves().unwrap());
        let names = shelves.locations.iter().map(|location| &*location.name);
        assert_eq!(names.collect::<Vec<_>>(), ["Dois", "Primeiro"]);
        assert_eq!(shelves.locations[1].cover.as_deref(), Some("a"));

        let everywhere = || now(remote.cards(Place::Everywhere)).unwrap().cards;
        let line = everywhere()[0].id.clone();
        assert_eq!(everywhere()[0].printing, Some(printing("a")));
        now(remote.set_quantity(line.clone(), 5)).unwrap();
        now(remote.set_for_trade(vec![line.clone()], false)).unwrap();
        now(remote.set_proxy(vec![line.clone()], true)).unwrap();
        let edit = CollectionEdit {
            card: line.clone(),
            printing: None,
            name: None,
            finish: None,
            condition: Some(CardCondition::HeavilyPlayed),
        };
        now(remote.edit_cards(vec![edit])).unwrap();
        now(remote.move_cards(vec![line.clone()], None)).unwrap();
        let found = &everywhere()[0];
        assert_eq!(
            (found.quantity, found.condition),
            (5, CardCondition::HeavilyPlayed)
        );
        assert_eq!((found.for_trade, found.proxy), (false, true));
        assert_eq!(found.location, None);
        let part = SomeCopies {
            card: line.clone(),
            quantity: 2,
        };
        now(remote.move_copies(vec![part], Some(two.clone()))).unwrap();
        let there = now(remote.cards(Place::Location(two.clone())))
            .unwrap()
            .cards;
        assert_eq!(there[0].quantity, 2);
        let written = now(remote.remove_cards(vec![line.clone()])).unwrap();
        assert_eq!(written.removed, [line]);
        now(remote.delete_location(two)).unwrap();
        assert_eq!(now(remote.clear(Place::Unplaced)).unwrap().removed.len(), 1);

        let loose = NewCollectionCard {
            printing: None,
            ..owned(&one, 1)
        };
        let import = ImportId("lista".into());
        let list = vec![owned(&one, 4), loose];
        assert!(
            !now(imports.import(import.clone(), list.clone()))
                .unwrap()
                .is_repeated
        );
        assert!(now(imports.import(import, list)).unwrap().is_repeated);
        assert_eq!(
            now(remote.pending()).unwrap(),
            store.borrow().pending_collection().unwrap()
        );

        let opt = CardRef {
            name: "Opt".to_owned(),
            oracle_id: Some("opt".to_owned()),
        };
        let deck = now(decks.create("Um".into(), None)).unwrap().id;
        now(DeckStore::add_card(&decks, deck.clone(), card("a"))).unwrap();
        now(decks_use.set_shared(opt.clone(), Some(2))).unwrap();
        let found = now(decks_use.find_cards(vec![opt.clone()])).unwrap();
        assert_eq!((found.len(), found[0].shared), (1, Some(2)));
        assert_eq!(
            now(decks_use.usage()).unwrap(),
            store.borrow().card_usage().unwrap()
        );
        assert_eq!(now(decks_use.usage()).unwrap().len(), 1);
        let used = now(decks_use.in_decks()).unwrap();
        assert_eq!(used, store.borrow().in_decks().unwrap());
        assert_eq!((used.len(), used[0].lines.len()), (1, 2));
        let copies = now(decks_use.deck_copies(deck.clone())).unwrap();
        assert_eq!(copies, store.borrow().deck_copies(&deck).unwrap());
        assert_eq!(copies.len(), 1);
        let wanted = Withdrawal {
            card: opt,
            printing_id: Some("a".into()),
            quantity: 6,
        };
        let done = now(decks_use.withdraw(vec![wanted], Place::Location(one), true)).unwrap();
        assert_eq!(
            (done.lines[0].taken[0].quantity, done.lines[0].missing),
            (4, 2)
        );
    }

    #[test]
    fn every_batch_call_crosses_as_itself() {
        let store = Store::new(Connection::open_in_memory().unwrap()).unwrap();
        let store = Rc::new(RefCell::new(store));
        let remote: Rc<dyn BatchStore> = Rc::new(Remote(Wire(store.clone())));

        assert_eq!(now(remote.open()).unwrap(), None);
        let id = BatchId("leva".to_owned());
        let started = now(remote.start(id.clone(), BatchDefaults::default())).unwrap();
        assert!(!started.is_other);
        let defaults = BatchDefaults {
            finish: Some(CardFinish::Foil),
            ..BatchDefaults::default()
        };
        let batch = now(remote.set_defaults(id.clone(), defaults.clone())).unwrap();
        assert_eq!(batch.defaults, defaults);
        let ask = BatchAsk {
            no: 1,
            seen: None,
            step: BatchStep::In,
            name: None,
            reading: BatchReading::default(),
            entry: Some(BatchEntry {
                name: "Opt".to_owned(),
                print: None,
                finish: CardFinish::Foil,
                condition: CardCondition::NearMint,
                proxy: false,
                location: None,
            }),
            copies: 2,
            is_auto: true,
            take_anyway: None,
            as_it_was: false,
        };
        let kept = now(remote.keep(id.clone(), ask.clone())).unwrap();
        let Kept::Done { card, written } = kept else {
            panic!("{kept:?}");
        };
        assert_eq!(written.unwrap().shelves.all.copies, 2);
        let read = now(remote.open()).unwrap();
        assert_eq!(read, store.borrow().open_batch().unwrap());
        assert_eq!(read.unwrap().cards, [*card]);
        let closed = now(remote.close(id.clone(), true)).unwrap();
        assert!(closed >= batch.opened_at);
        let new = BatchAsk { no: 2, ..ask };
        assert_eq!(now(remote.keep(id, new)).unwrap(), Kept::Closed);
    }

    #[test]
    fn tags_cross_as_they_are() {
        let store = Store::new(Connection::open_in_memory().unwrap()).unwrap();
        let remote = Rc::new(Remote(Wire(Rc::new(RefCell::new(store)))));
        let tags: Rc<dyn grimorio_core::tags::TagStore> = remote.clone();
        let made = now(tags.create("Combo".into(), None)).unwrap();
        assert!(made.is_new);
        let key = made.tag.key;
        let change = TagChange::Color("#123456".into());
        let tag = now(tags.update(key.clone(), change)).unwrap();
        assert_eq!((&*tag.label, &*tag.color), ("Combo", "#123456"));
        let edit = TagEdit {
            put: vec![key.clone()],
            take: Vec::new(),
        };
        let place = now(remote.create_location("Um".into())).unwrap().id;
        let added = now(CollectionStore::add_card(&*remote, owned(&place, 1))).unwrap();
        let ids = vec![added.changed[0].id.clone()];
        let written = now(CollectionStore::tag_cards(&*remote, ids, edit.clone())).unwrap();
        assert_eq!(written.changed[0].tags, edit.put);
        let deck = now(DeckStore::create(&*remote, "Um".into(), None))
            .unwrap()
            .id;
        let added = now(DeckStore::add_card(&*remote, deck, card("a"))).unwrap();
        let ids = vec![added.changed[0].id.clone()];
        let written = now(DeckStore::tag_cards(&*remote, ids, edit.clone())).unwrap();
        assert_eq!(written.changed[0].tags, edit.put);
        let listed = now(tags.list()).unwrap();
        assert_eq!(
            listed.last().map(|tag| (&tag.key, tag.lines)),
            Some((&key, 2))
        );
        assert_eq!(now(tags.delete(key)), Ok(2));
    }

    type Answer = Result<String, StoreError>;

    /// Como o [`Wire`], mas cada resposta só chega quando o teste a solta.
    #[derive(Clone)]
    struct Slow {
        store: Rc<RefCell<Store>>,
        waiting: Rc<RefCell<Vec<Sender<Answer>>>>,
        answers: Rc<RefCell<Vec<Answer>>>,
    }

    #[expect(
        clippy::unwrap_used,
        reason = "num teste, o erro inesperado deve parar tudo"
    )]
    impl Slow {
        fn new(lines: usize) -> Self {
            let mut store = Store::new(Connection::open_in_memory().unwrap()).unwrap();
            let place = store.create_location("Um").unwrap().id;
            let list: Vec<_> = (0..lines)
                .map(|n| NewCollectionCard {
                    printing: Some(printing(&format!("{n}"))),
                    ..owned(&place, 1)
                })
                .collect();
            store
                .import_collection(&ImportId("lista".into()), &list)
                .unwrap();
            Self {
                store: Rc::new(RefCell::new(store)),
                waiting: Rc::default(),
                answers: Rc::default(),
            }
        }

        /// Entrega a resposta mais antiga, com `change` no lugar dela se houver.
        fn deliver(&self, change: Option<StoreError>) {
            let answer = self.answers.borrow_mut().remove(0);
            let sender = self.waiting.borrow_mut().remove(0);
            let _ = sender.send(change.map_or(answer, Err));
        }

        fn whole(&self) -> Vec<CollectionCard> {
            self.store
                .borrow()
                .collection_cards(&Place::Everywhere)
                .unwrap()
        }

        fn held(&self) -> usize {
            self.store.borrow().held_reads()
        }
    }

    impl Transport for Slow {
        fn send(&self, call: String) -> Pin<Box<dyn Future<Output = Result<String, StoreError>>>> {
            let answer = answer(&mut self.store.borrow_mut(), &call);
            let (sender, receiver) = channel();
            self.answers.borrow_mut().push(Ok(answer));
            self.waiting.borrow_mut().push(sender);
            Box::pin(async move { receiver.await.unwrap_or(Err(StoreError::Interrupted)) })
        }
    }

    fn poll<T>(reply: &mut Reply<T>) -> Option<Result<T, StoreError>> {
        match reply.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(answer) => Some(answer),
            Poll::Pending => None,
        }
    }

    /// A gravação entre duas partes não se mistura à lista, e o aviso vem com ela.
    #[test]
    fn a_big_collection_comes_in_parts() {
        let slow = Slow::new(12_000);
        let remote = Remote(slow.clone());
        let before = slow.whole();
        let mut one = remote.cards(Place::Everywhere);
        let mut other = remote.cards(Place::Everywhere);
        assert_eq!(slow.held(), 2);
        assert!(poll(&mut one).is_none() && poll(&mut other).is_none());
        slow.deliver(None);
        slow.deliver(None);
        assert!(poll(&mut one).is_none() && poll(&mut other).is_none());
        let changed = [before[0].id.clone(), before[11_999].id.clone()];
        slow.store
            .borrow_mut()
            .remove_from_collection(&changed)
            .unwrap();
        slow.deliver(None);
        slow.deliver(None);
        assert!(poll(&mut one).is_none() && poll(&mut other).is_none());
        slow.deliver(None);
        slow.deliver(None);
        for reply in [&mut one, &mut other] {
            let read = poll(reply).unwrap().unwrap();
            assert!(read.is_outdated);
            assert_eq!(read.cards, before);
        }
        drop((one, other));
        assert!(slow.waiting.borrow().is_empty(), "nada a largar no fim");
        assert_eq!(slow.held(), 0);

        let read = now(Remote(Wire(slow.store.clone())).cards(Place::Everywhere)).unwrap();
        assert!(!read.is_outdated);
        assert_eq!(read.cards, slow.whole());
    }

    /// Quem desiste, antes ou depois da primeira parte, não deixa nada no banco.
    #[test]
    fn a_read_nobody_waits_for_is_dropped() {
        let slow = Slow::new(5_001);
        let remote = Remote(slow.clone());
        let reply = remote.cards(Place::Everywhere);
        assert_eq!(slow.held(), 1);
        drop(reply);
        assert_eq!(slow.held(), 0);
        slow.deliver(None);
        slow.deliver(None);

        let line = slow.whole().remove(0).id;
        slow.store
            .borrow_mut()
            .remove_from_collection(&[line])
            .unwrap();
        let reply = remote.cards(Place::Everywhere);
        assert_eq!(slow.held(), 0, "coube numa parte");
        slow.deliver(None);
        assert_eq!(now(reply).unwrap().cards.len(), 5_000);
        assert!(slow.waiting.borrow().is_empty(), "foi um pedido só");
    }

    #[test]
    fn an_error_in_the_middle_ends_the_read() {
        let slow = Slow::new(10_001);
        let remote = Remote(slow.clone());
        let mut reply = remote.cards(Place::Everywhere);
        slow.deliver(None);
        assert!(poll(&mut reply).is_none());
        // O banco caiu, e com ele o que guardava.
        slow.store.borrow_mut().forget_page();
        slow.deliver(Some(StoreError::Interrupted));
        assert_eq!(poll(&mut reply), Some(Err(StoreError::Interrupted)));
        // A resposta do pedido de largar.
        slow.deliver(None);

        let mut reply = remote.cards(Place::Everywhere);
        slow.store.borrow_mut().forget_page();
        slow.deliver(None);
        assert!(poll(&mut reply).is_none());
        slow.deliver(None);
        assert_eq!(poll(&mut reply), Some(Err(StoreError::ReadDropped)));
        assert_eq!(slow.held(), 0);
    }

    #[test]
    fn an_answer_that_cannot_be_read_drops_the_rest() {
        let slow = Slow::new(10_001);
        let remote = Remote(slow.clone());
        for parts in [0, 1] {
            let mut reply = remote.cards(Place::Everywhere);
            for _ in 0..parts {
                slow.deliver(None);
                assert!(poll(&mut reply).is_none());
            }
            assert_eq!(slow.held(), 1);
            slow.answers.borrow_mut()[0] = Ok("{".to_owned());
            slow.deliver(None);
            assert!(matches!(poll(&mut reply), Some(Err(StoreError::Failed(_)))));
            assert_eq!(slow.held(), 0, "depois de {parts} partes");
            // A resposta do pedido de largar, que ninguém espera.
            slow.deliver(None);
        }
    }

    #[test]
    fn a_csv_and_its_question_cross() {
        let store = Store::new(Connection::open_in_memory().unwrap()).unwrap();
        let store = Rc::new(RefCell::new(store));
        let remote: Rc<dyn CollectionStore> = Rc::new(Remote(Wire(store.clone())));
        let imports: Rc<dyn CollectionImport> = Rc::new(Remote(Wire(store)));
        let one = now(remote.create_location("Um".into())).unwrap().id;
        now(remote.add_card(owned(&one, 3))).unwrap();
        let csv = vec![CsvCard {
            card: owned(&one, 1),
            printing_id: None,
        }];
        let ask = |confirmation| {
            now(imports.import_csv(ImportId("csv".into()), csv.clone(), confirmation)).unwrap()
        };
        let confirmation = match ask(None) {
            CsvAnswer::Ask(question) => Some(question.confirmation),
            CsvAnswer::Done(_) => None,
        };
        assert!(confirmation.is_some(), "a coleção já tem cartas");
        assert!(matches!(ask(confirmation), CsvAnswer::Done(_)));
        assert_eq!(now(remote.shelves()).unwrap().all.copies, 4);
    }

    #[test]
    fn undoing_crosses_as_itself() {
        let store = Store::new(Connection::open_in_memory().unwrap()).unwrap();
        let store = Rc::new(RefCell::new(store));
        let remote: Rc<dyn CollectionStore> = Rc::new(Remote(Wire(store)));
        let place = now(remote.create_location("Um".into())).unwrap().id;
        let added = now(remote.add_card(owned(&place, 3))).unwrap();
        let line = added.changed[0].id.clone();
        let part = CopiesEdit {
            copies: SomeCopies {
                card: line.clone(),
                quantity: 1,
            },
            printing: None,
            finish: None,
            condition: Some(CardCondition::Damaged),
            proxy: None,
            for_trade: None,
            tags: TagEdit::default(),
        };
        let parted = now(remote.edit_copies(part)).unwrap();
        assert_eq!(parted.changed.len(), 2);
        now(remote.restore(parted.undo.unwrap())).unwrap();
        let removed = now(remote.remove_cards(vec![line])).unwrap();
        let undo = removed.undo.unwrap();
        let back = now(remote.restore(undo.clone())).unwrap();
        assert_eq!((back.changed, back.undo), (added.changed, None));
        assert_eq!(now(remote.restore(undo)), Err(StoreError::CannotUndo));
    }

    #[test]
    fn errors_cross_as_they_are() {
        for error in [
            StoreError::InUse,
            StoreError::NewerSchema {
                found: 3,
                supported: 1,
            },
            StoreError::OutdatedPage,
            StoreError::NameTaken,
            StoreError::TooManyTags,
            StoreError::NoSpace,
            StoreError::ArrivalLost,
            StoreError::CannotUndo,
            StoreError::UnreadableBatch(BatchId("leva".to_owned())),
            StoreError::Invalid("carta sem nome".into()),
            StoreError::Failed("disco \"cheio\"".into()),
        ] {
            let remote = Remote(Fixed(Ok(refuse(error.clone()))));
            assert_eq!(now(remote.list()), Err(error.clone()));
            let remote = Remote(Fixed(Err(error.clone())));
            assert_eq!(now(remote.delete(DeckId("a".into()))), Err(error));
        }
    }

    /// Página e worker de versões diferentes não se entendem: é erro, e não pânico.
    #[test]
    fn text_that_does_not_fit_is_an_error() {
        let remote = Remote(Fixed(Ok("{\"Ok\":7}".to_owned())));
        assert!(matches!(now(remote.list()), Err(StoreError::Failed(_))));
        let mut store = Store::new(Connection::open_in_memory().unwrap()).unwrap();
        let reply = answer(&mut store, "{\"Decks\":{\"outra\":{}}}");
        let remote = Remote(Fixed(Ok(reply)));
        assert!(matches!(now(remote.list()), Err(StoreError::Failed(_))));
    }

    /// A tela guarda os dois em sinais do Leptos.
    #[test]
    fn states_cross_threads() {
        fn check<T: Clone + PartialEq + Send + Sync>() {}
        check::<StoreError>();
        check::<StoreStatus>();
    }
}
