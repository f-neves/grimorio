//! A fila de gravações do deck, com um banco que só responde quando o teste manda. Rodam
//! no Chrome: a ordem das respostas depende do executor da página.

use std::{cell::RefCell, collections::VecDeque, rc::Rc};

use futures_channel::oneshot;
use grimorio_core::{
    csv::CardFinish,
    deck_import::CardZone,
    deck_limit::CopyRule,
    decks::{
        CardsWritten, Deck, DeckCard, DeckCardId, DeckChange, DeckId, DeckStore, DeckSummary,
        DeckWritten, NewDeckCard, NewLine, PrintingChange, add_line,
    },
    storage::{Reply, StoreAccess, StoreError, StoreStatus},
    tags::TagEdit,
};
use leptos::{prelude::*, task::tick};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

use super::{Added, OpenDeck, OpenDecks};
use crate::{
    Notices,
    access::{Access, Advice},
    deck_list::DeckList,
    failure::{Failure, Retry},
    over_limit::OverLimitNotice,
    waiting::Waiting,
    writes::Fate,
};

wasm_bindgen_test_configure!(run_in_browser);

/// O que o banco faz com um pedido.
#[derive(Clone, Copy)]
enum Verdict {
    Save,
    /// Responde que não gravou.
    Refuse,
    /// Cai sem gravar nem responder.
    Fall,
}

/// Pedido que espera a decisão do teste.
type Asked = (&'static str, oneshot::Sender<Verdict>);

#[derive(Default)]
struct Bank {
    decks: Rc<RefCell<Vec<Deck>>>,
    asked: RefCell<VecDeque<Asked>>,
}

impl Bank {
    fn reply<T: 'static>(
        &self,
        name: &'static str,
        deck: impl Fn(&Deck) -> bool + 'static,
        run: impl FnOnce(&mut Deck) -> T + 'static,
    ) -> Reply<T> {
        let (tell, told) = oneshot::channel();
        self.asked.borrow_mut().push_back((name, tell));
        let decks = self.decks.clone();
        Box::pin(async move {
            match told.await {
                Ok(Verdict::Save) => {
                    let mut decks = decks.borrow_mut();
                    let deck = decks.iter_mut().find(|found| deck(found));
                    deck.map(run).ok_or(StoreError::NotFound)
                }
                Ok(Verdict::Refuse) => Err(StoreError::Failed("recusado".to_owned())),
                Ok(Verdict::Fall) | Err(_) => Err(StoreError::Interrupted),
            }
        })
    }

    /// Nome e cópias de cada linha gravada.
    fn lines(&self, deck: &str) -> Vec<(String, u32)> {
        let decks = self.decks.borrow();
        let deck = decks.iter().find(|found| found.summary.id.0 == deck);
        deck.map_or_default(|deck| lines(&deck.cards))
    }
}

fn lines(cards: &[DeckCard]) -> Vec<(String, u32)> {
    let line = |card: &DeckCard| (card.name.clone(), card.quantity);
    cards.iter().map(line).collect()
}

fn written(deck: &Deck, changed: Vec<DeckCard>, removed: Vec<DeckCardId>) -> CardsWritten {
    CardsWritten {
        changed,
        removed,
        decks: vec![deck.summary.clone()],
        ..CardsWritten::default()
    }
}

impl DeckStore for Bank {
    fn list(&self) -> Reply<Vec<DeckSummary>> {
        let decks = self.decks.borrow();
        let decks = decks.iter().map(|deck| deck.summary.clone()).collect();
        Box::pin(async move { Ok(decks) })
    }

    fn read(&self, id: DeckId) -> Reply<Deck> {
        let decks = self.decks.borrow();
        let deck = decks.iter().find(|deck| deck.summary.id == id).cloned();
        Box::pin(async move { deck.ok_or(StoreError::NotFound) })
    }

    fn add_card(&self, id: DeckId, new: NewDeckCard) -> Reply<CardsWritten> {
        let is_it = move |deck: &Deck| deck.summary.id == id;
        self.reply("add_card", is_it, move |deck| {
            let line = NewLine {
                id: DeckCardId(format!("{}-{}", deck.summary.id.0, new.name)),
                deck_id: deck.summary.id.clone(),
                added_at: 0,
            };
            let changed = add_line(CopyRule::Ignored, &mut deck.cards, &new, line)
                .map(|at| deck.cards[at].clone());
            written(deck, changed.into_iter().collect(), Vec::new())
        })
    }

    fn add_cards(&self, id: DeckId, new: Vec<NewDeckCard>) -> Reply<CardsWritten> {
        let is_it = move |deck: &Deck| deck.summary.id == id;
        self.reply("add_cards", is_it, move |deck| {
            for new in &new {
                let line = NewLine {
                    id: DeckCardId(format!("{}-{}", deck.summary.id.0, new.name)),
                    deck_id: deck.summary.id.clone(),
                    added_at: 0,
                };
                let _ = add_line(CopyRule::Ignored, &mut deck.cards, new, line);
            }
            let copies = deck.cards.iter().map(|card| u64::from(card.quantity));
            deck.summary.card_count = copies.sum();
            written(deck, deck.cards.clone(), Vec::new())
        })
    }

    fn set_quantity(&self, id: DeckCardId, quantity: u32) -> Reply<CardsWritten> {
        let wanted = id.clone();
        let is_it = move |deck: &Deck| deck.cards.iter().any(|card| card.id == wanted);
        self.reply("set_quantity", is_it, move |deck| {
            let mut changed = Vec::new();
            for card in deck.cards.iter_mut().filter(|card| card.id == id) {
                card.quantity = quantity;
                changed.push(card.clone());
            }
            written(deck, changed, Vec::new())
        })
    }

    fn clear(&self, id: DeckId) -> Reply<CardsWritten> {
        let is_it = move |deck: &Deck| deck.summary.id == id;
        self.reply("clear", is_it, |deck| {
            let removed = deck.cards.drain(..).map(|card| card.id).collect();
            written(deck, Vec::new(), removed)
        })
    }

    fn create(&self, _: String, _: Option<String>) -> Reply<DeckSummary> {
        unused()
    }

    fn update(&self, _: DeckId, _: DeckChange) -> Reply<DeckWritten> {
        unused()
    }

    fn reorder(&self, _: Vec<DeckId>) -> Reply<()> {
        unused()
    }

    fn delete(&self, _: DeckId) -> Reply<()> {
        unused()
    }

    fn remove_cards(&self, _: Vec<DeckCardId>) -> Reply<CardsWritten> {
        unused()
    }

    fn move_cards(&self, _: Vec<DeckCardId>, _: CardZone) -> Reply<CardsWritten> {
        unused()
    }

    fn set_proxy(&self, _: Vec<DeckCardId>, _: bool) -> Reply<CardsWritten> {
        unused()
    }

    fn tag_cards(&self, _: Vec<DeckCardId>, _: TagEdit) -> Reply<CardsWritten> {
        unused()
    }

    fn set_printings(&self, _: Vec<PrintingChange>) -> Reply<CardsWritten> {
        unused()
    }

    fn replace_cards(&self, _: DeckId, _: Vec<NewDeckCard>) -> Reply<CardsWritten> {
        unused()
    }

    fn lacks_card_data(&self) -> Reply<bool> {
        unused()
    }
}

fn unused<T: 'static>() -> Reply<T> {
    Box::pin(async { Err(StoreError::Unsupported) })
}

struct Open;

impl StoreAccess for Open {
    fn status(&self) -> StoreStatus {
        StoreStatus::Ready
    }

    fn watch(&self, _: Box<dyn Fn(StoreStatus)>) {}

    fn take_over(&self) {}

    fn retry(&self) {}
}

/// Dois decks vazios, "a" e "b".
struct Scene {
    bank: Rc<Bank>,
    decks: OpenDecks,
    failure: Failure,
    owner: Owner,
}

impl Scene {
    fn new() -> Self {
        // É o montar que liga o executor da página.
        mount_to_body(|| ());
        let bank = Rc::new(Bank::default());
        let empty = |id: &str| Deck {
            summary: DeckSummary {
                id: DeckId(id.to_owned()),
                name: id.to_owned(),
                format: None,
                is_virtual: false,
                cover: None,
                commander: None,
                card_count: 0,
                colors: Vec::new(),
            },
            cards: Vec::new(),
        };
        *bank.decks.borrow_mut() = vec![empty("a"), empty("b")];
        let owner = Owner::new();
        let (decks, failure) = owner.with(|| {
            let advice = Advice {
                update: "",
                restart: "",
                unreached: "",
                saved: "",
            };
            let access = Access::new(Rc::new(Open), advice);
            let notices = Notices {
                access,
                failure: Failure::new(access),
                over_limit: OverLimitNotice::new(),
                waiting: Waiting::new(),
            };
            let list = DeckList::new(bank.clone(), &notices);
            let decks = OpenDecks::new(bank.clone(), list, &notices);
            (decks, notices.failure)
        });
        Self {
            bank,
            decks,
            failure,
            owner,
        }
    }

    async fn open(&self, id: &str) -> OpenDeck {
        let deck = self.owner.with(|| self.decks.open(&DeckId(id.to_owned())));
        deck.load();
        settle().await;
        deck
    }

    /// Decide o pedido que está no banco. Vai um por vez.
    async fn answer(&self, name: &str, verdict: Verdict) {
        let asked = self.bank.asked.borrow_mut().pop_front();
        let is_alone = self.bank.asked.borrow().is_empty();
        let (asked, tell) = asked.unzip();
        assert_eq!((asked, is_alone), (Some(name), true));
        let _ = tell.map(|tell| tell.send(verdict));
        settle().await;
    }

    fn reports(&self) -> Vec<(&'static str, Option<Retry>)> {
        self.failure.told()
    }
}

async fn settle() {
    for _ in 0..10 {
        tick().await;
    }
}

fn card(name: &str, quantity: u32) -> NewDeckCard {
    NewDeckCard {
        name: name.to_owned(),
        zone: CardZone::Main,
        quantity,
        finish: CardFinish::Nonfoil,
        proxy: false,
        printing: None,
    }
}

fn add(deck: &OpenDeck, name: &str) -> Added {
    deck.add_card(card(name, 1))
}

/// O que a tela mostra.
fn shown(deck: &OpenDeck) -> Vec<(String, u32)> {
    let known = deck.known();
    known.with_untracked(|deck| deck.as_ref().map_or_default(|deck| lines(&deck.cards)))
}

fn line(name: &str, quantity: u32) -> (String, u32) {
    (name.to_owned(), quantity)
}

#[wasm_bindgen_test]
async fn one_failure_among_five_takes_only_itself() {
    let scene = Scene::new();
    let deck = scene.open("a").await;
    let added = ["um", "dois", "três", "quatro", "cinco"].map(|name| add(&deck, name));
    settle().await;
    assert_eq!(shown(&deck).len(), 5);
    let fates = || added.each_ref().map(|added| added.fate.get_untracked());
    assert_eq!(fates(), [Fate::Waiting; 5]);

    scene.answer("add_card", Verdict::Save).await;
    scene.answer("add_card", Verdict::Save).await;
    scene.answer("add_card", Verdict::Refuse).await;
    let (saved, waiting) = (Fate::Saved, Fate::Waiting);
    assert_eq!(fates(), [saved, saved, Fate::Failed, waiting, waiting]);
    scene.answer("add_card", Verdict::Save).await;
    scene.answer("add_card", Verdict::Save).await;
    assert_eq!(fates(), [saved, saved, Fate::Failed, saved, saved]);
    let without = ["um", "dois", "quatro", "cinco"].map(|name| line(name, 1));
    assert_eq!(scene.bank.lines("a"), without);
    assert_eq!(shown(&deck), without);

    let mut reports = scene.reports();
    let last = reports.pop();
    let (title, retry) = last.map_or((None, None), |(title, retry)| (Some(title), retry));
    assert_eq!(title, Some("Não consegui adicionar a carta"));
    assert!(reports.is_empty() && retry.is_some());
    if let Some(retry) = retry {
        retry();
    }
    settle().await;
    scene.answer("add_card", Verdict::Save).await;
    assert_eq!(fates(), [saved; 5]);
    assert_eq!(scene.bank.lines("a").len(), 5);
}

#[wasm_bindgen_test]
async fn clearing_that_did_not_happen_is_told_even_with_a_new_card() {
    let scene = Scene::new();
    let deck = scene.open("a").await;
    add(&deck, "nova");
    deck.clear();
    assert_eq!(shown(&deck), []);
    settle().await;
    scene.answer("add_card", Verdict::Save).await;
    // A carta já trocou de id, e continua fora da tela.
    assert_eq!(shown(&deck), []);
    scene.answer("clear", Verdict::Fall).await;
    let reports = scene.reports();
    assert!(matches!(
        reports[..],
        [("Não consegui esvaziar o deck", Some(_))]
    ));
    assert_eq!(shown(&deck), [line("nova", 1)]);
}

#[wasm_bindgen_test]
async fn an_addition_is_not_repeated_over_a_newer_quantity() {
    let scene = Scene::new();
    let deck = scene.open("a").await;
    add(&deck, "nova");
    add(&deck, "nova");
    settle().await;
    scene.answer("add_card", Verdict::Save).await;
    deck.set_quantity(DeckCardId("a-nova".to_owned()), 4, true);
    scene.answer("add_card", Verdict::Refuse).await;
    let reports = scene.reports();
    assert!(matches!(
        reports[..],
        [("Não consegui adicionar a carta", None)]
    ));
    scene.answer("set_quantity", Verdict::Save).await;
    assert_eq!(scene.bank.lines("a"), [line("nova", 4)]);
    assert_eq!(shown(&deck), [line("nova", 4)]);
}

#[wasm_bindgen_test]
async fn the_same_card_in_another_deck_does_not_take_the_retry_away() {
    let scene = Scene::new();
    let (a, b) = (scene.open("a").await, scene.open("b").await);
    add(&a, "nova");
    settle().await;
    scene.answer("add_card", Verdict::Refuse).await;
    add(&b, "nova");
    settle().await;
    scene.answer("add_card", Verdict::Save).await;
    let reports = scene.reports();
    assert!(matches!(reports[..], [(_, Some(_))]));
    assert_eq!(shown(&b), [line("nova", 1)]);
}

#[wasm_bindgen_test]
async fn a_list_that_failed_can_be_added_again_and_says_the_total_of_the_bank() {
    let scene = Scene::new();
    let deck = scene.open("a").await;
    let imported = deck.add_cards(vec![card("um", 1), card("dois", 2)]);
    settle().await;
    scene.answer("add_cards", Verdict::Fall).await;
    assert_eq!(imported.fate.get_untracked(), Fate::Failed);
    assert_eq!(imported.total.get_untracked(), None);
    let retry = scene.reports().pop().and_then(|(_, retry)| retry);
    assert!(retry.is_some());
    if let Some(retry) = retry {
        retry();
    }
    settle().await;
    assert_eq!(imported.fate.get_untracked(), Fate::Waiting);
    scene.answer("add_cards", Verdict::Save).await;
    assert_eq!(imported.fate.get_untracked(), Fate::Saved);
    assert_eq!(imported.total.get_untracked(), Some(3));
    assert_eq!(scene.bank.lines("a"), [line("um", 1), line("dois", 2)]);
}

#[wasm_bindgen_test]
async fn a_list_found_in_part_is_not_said_to_have_failed() {
    let scene = Scene::new();
    let deck = scene.open("a").await;
    add(&deck, "um");
    settle().await;
    scene.answer("add_card", Verdict::Save).await;
    let imported = deck.add_cards(vec![card("um", 1), card("dois", 2)]);
    settle().await;
    // Outra aba mexeu numa das linhas antes de esta reler.
    for deck in scene.bank.decks.borrow_mut().iter_mut() {
        deck.cards.iter_mut().for_each(|card| card.quantity = 2);
    }
    scene.answer("add_cards", Verdict::Fall).await;
    assert_eq!(imported.fate.get_untracked(), Fate::Unknown);
    let reports = scene.reports();
    assert!(matches!(
        reports[..],
        [("Não consegui somar a lista ao deck", None)]
    ));
}

#[wasm_bindgen_test]
async fn a_sum_that_does_not_fit_fails_and_changes_nothing() {
    let scene = Scene::new();
    let deck = scene.open("a").await;
    add(&deck, "um");
    settle().await;
    scene.answer("add_card", Verdict::Save).await;
    let imported = deck.add_cards(vec![card("um", u32::MAX), card("dois", 1)]);
    settle().await;
    assert_eq!(shown(&deck), [line("um", 1)]);
    scene.answer("add_cards", Verdict::Refuse).await;
    assert_eq!(imported.fate.get_untracked(), Fate::Failed);
    assert_eq!(shown(&deck), [line("um", 1)]);
}
