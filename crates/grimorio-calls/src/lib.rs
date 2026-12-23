//! As chamadas ao banco em texto. Cada interface do núcleo é declarada uma vez,
//! e dali saem o pedido, quem o envia e quem o atende: os tipos não se separam.

use std::fmt::Display;
use std::pin::Pin;

use grimorio_core::deck_import::CardZone;
use grimorio_core::decks::{
    CardsWritten, Deck, DeckCardId, DeckChange, DeckId, DeckStore, DeckSummary, DeckWritten,
    NewDeckCard, PrintingChange,
};
use grimorio_core::storage::{Reply, StoreError};
#[cfg(feature = "store")]
use grimorio_store::Store;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// Leva o pedido até o banco e traz a resposta, os dois em texto.
pub trait Transport {
    fn send(&self, call: String) -> Pin<Box<dyn Future<Output = Result<String, StoreError>>>>;
}

/// As interfaces do núcleo sobre um [`Transport`].
#[derive(Debug, Clone)]
pub struct Remote<T>(pub T);

impl<T: Transport> Remote<T> {
    fn ask<R: DeserializeOwned + 'static>(&self, call: &Call) -> Reply<R> {
        let answer = serde_json::to_string(call).map(|call| self.0.send(call));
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
        Err(error) => encode::<()>(&Err(unreadable(error))),
    }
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

/// Um pedido a uma das interfaces.
#[derive(Debug, Serialize, Deserialize)]
enum Call {
    Decks(DeckCall),
}

macro_rules! calls {
    ($(#[$doc:meta])* $call:ident, $interface:ident as $area:ident {
        $(fn $name:ident($($arg:ident: $type:ty),*) -> $reply:ty = |$store:ident| $work:expr;)*
    }) => {
        $(#[$doc])*
        #[derive(Debug, Serialize, Deserialize)]
        #[expect(non_camel_case_types, reason = "o nome é o da chamada")]
        enum $call {
            $($name { $($arg: $type),* },)*
        }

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
                self.ask(&Call::$area($call::$name { $($arg),* }))
            })*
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
        fn set_quantity(card: DeckCardId, quantity: u32) -> CardsWritten =
            |s| s.set_card_quantity(&card, quantity);
        fn remove_cards(cards: Vec<DeckCardId>) -> CardsWritten = |s| s.remove_cards(&cards);
        fn clear(deck: DeckId) -> CardsWritten = |s| s.clear_deck(&deck);
        fn move_cards(cards: Vec<DeckCardId>, zone: CardZone) -> CardsWritten =
            |s| s.move_cards(&cards, zone);
        fn set_proxy(cards: Vec<DeckCardId>, proxy: bool) -> CardsWritten =
            |s| s.set_cards_proxy(&cards, proxy);
        fn set_printings(changes: Vec<PrintingChange>) -> CardsWritten =
            |s| s.set_card_printings(&changes);
        fn replace_cards(deck: DeckId, cards: Vec<NewDeckCard>) -> CardsWritten =
            |s| s.replace_cards(&deck, &cards);
    }
}

#[cfg(all(test, feature = "store", not(target_arch = "wasm32")))]
mod tests {
    use std::cell::RefCell;
    use std::pin::Pin;
    use std::rc::Rc;
    use std::task::{Context, Poll, Waker};

    use grimorio_core::card_meta::Color;
    use grimorio_core::csv::CardFinish;
    use grimorio_core::deck_import::CardZone;
    use grimorio_core::decks::{
        DeckChange, DeckId, DeckStore, NewDeckCard, Printing, PrintingChange,
    };
    use grimorio_core::storage::{Reply, StoreError, StoreStatus};
    use grimorio_store::Store;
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

    fn card(edition: &str) -> NewDeckCard {
        let printing = Printing {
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
        };
        NewDeckCard {
            zone: CardZone::Main,
            name: "Opt".to_owned(),
            quantity: 2,
            finish: CardFinish::Etched,
            proxy: false,
            printing: Some(printing),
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
            printing: card("b").printing.unwrap(),
            name: None,
            finish: None,
        };
        now(remote.set_printings(vec![change])).unwrap();
        let found = &read().cards[0];
        assert_eq!(found.printing, card("b").printing);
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
        now(remote.delete(one.id.clone())).unwrap();
        assert_eq!(now(remote.read(one.id)), Err(StoreError::NotFound));
    }

    #[test]
    fn errors_cross_as_they_are() {
        for error in [
            StoreError::InUse,
            StoreError::NewerSchema {
                found: 3,
                supported: 1,
            },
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
