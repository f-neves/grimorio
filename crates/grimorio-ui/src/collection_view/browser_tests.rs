//! A tela da coleção sobre um banco que falha. Rodam no Chrome: a tela é a de verdade, com o
//! roteador e os avisos da casca.

use std::{
    cell::{Cell, RefCell},
    pin::Pin,
    rc::Rc,
    time::Duration,
};

use grimorio_calls::{Remote, Transport};
use grimorio_core::{
    collection::{Shelves, Totals},
    storage::{StoreAccess, StoreError, StoreStatus},
    tags::TagStore,
};
use leptos::{
    mount::mount_to,
    prelude::*,
    wasm_bindgen::{JsCast, JsValue},
    web_sys,
};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

use super::rest;
use crate::{Advice, App, CollectionStores, Stores};

wasm_bindgen_test_configure!(run_in_browser);

type Watcher = Rc<dyn Fn(StoreStatus)>;

/// Um banco que, como o do aplicativo, tenta abrir de novo quando alguém pede algo depois de
/// uma falha.
#[derive(Clone)]
struct Bank(Rc<Inner>);

struct Inner {
    status: RefCell<StoreStatus>,
    /// Como termina cada abertura.
    opens_to: StoreStatus,
    openings: Cell<u32>,
    shelves: RefCell<Result<Shelves, StoreError>>,
    watchers: RefCell<Vec<Watcher>>,
}

impl Bank {
    fn new(opens_to: StoreStatus) -> Self {
        let shelves = Shelves {
            all: Totals {
                copies: 7,
                cards: 5,
                ..Totals::default()
            },
            ..Shelves::default()
        };
        let bank = Self(Rc::new(Inner {
            status: RefCell::new(StoreStatus::Opening),
            opens_to,
            openings: Cell::new(0),
            shelves: RefCell::new(Ok(shelves)),
            watchers: RefCell::default(),
        }));
        bank.open();
        bank
    }

    fn open(&self) {
        self.0.openings.set(self.0.openings.get() + 1);
        self.change(&StoreStatus::Opening);
        let bank = self.clone();
        set_timeout(
            move || bank.change(&bank.0.opens_to),
            Duration::from_millis(5),
        );
    }

    fn change(&self, status: &StoreStatus) {
        *self.0.status.borrow_mut() = status.clone();
        let watchers = self.0.watchers.borrow().clone();
        for changed in watchers {
            changed(status.clone());
        }
    }
}

impl Transport for Bank {
    fn send(&self, call: String) -> Pin<Box<dyn Future<Output = Result<String, StoreError>>>> {
        if let StoreStatus::Failed(_) = self.status() {
            self.open();
        }
        let bank = self.clone();
        Box::pin(async move {
            while bank.status() == StoreStatus::Opening {
                rest(Duration::from_millis(1)).await;
            }
            if let StoreStatus::Failed(error) = bank.status() {
                return Err(error);
            }
            let answer = if call.contains("shelves") {
                bank.0.shelves.borrow().clone()
            } else {
                Err(StoreError::Unsupported)
            };
            serde_json::to_string(&answer).map_err(|error| StoreError::Failed(error.to_string()))
        })
    }
}

impl StoreAccess for Bank {
    fn status(&self) -> StoreStatus {
        self.0.status.borrow().clone()
    }

    fn watch(&self, changed: Box<dyn Fn(StoreStatus)>) {
        self.0.watchers.borrow_mut().push(changed.into());
    }

    fn take_over(&self) {}

    fn retry(&self) {
        self.open();
    }
}

fn stores(bank: &Bank) -> Stores {
    let remote = Remote(bank.clone());
    let cards = Rc::new(remote.clone());
    let tags = remote.clone();
    let collection = CollectionStores {
        cards,
        tags: Rc::new(move || TagStore::list(&tags)),
    };
    Stores {
        decks: Rc::new(remote),
        access: Rc::new(bank.clone()),
        cards: Rc::new(|| Box::pin(async { None })),
        backups: Rc::new(|| Box::pin(async { None })),
        collection: Rc::new(move || {
            let collection = collection.clone();
            Box::pin(async move { Some(collection) })
        }),
        advice: Advice {
            update: "Instale a versão nova.",
            restart: "",
            unreached: "",
        },
    }
}

/// Põe a página neste endereço.
fn go(path: &str) {
    let history = window().history();
    let gone = history.and_then(|page| page.replace_state_with_url(&JsValue::NULL, "", Some(path)));
    assert!(gone.is_ok(), "{gone:?}");
}

/// Desenha o aplicativo neste endereço, até o que volta ser largado.
fn show(bank: &Bank, path: &str) -> impl Sized + use<> {
    go(path);
    let stores = stores(bank);
    let body = document().body();
    body.map(|body| mount_to(body, move || view! { <App stores=Some(stores)/> }))
}

fn text() -> String {
    let main = document().query_selector("main").ok().flatten();
    main.and_then(|main| main.text_content())
        .unwrap_or_default()
}

/// Espera a tela dizer isto, por até dois segundos.
async fn says(part: &str) -> bool {
    for _ in 0..100 {
        if text().contains(part) {
            return true;
        }
        rest(Duration::from_millis(20)).await;
    }
    false
}

const OLD: &str = "pode estar desatualizada";

#[wasm_bindgen_test]
async fn a_bank_that_never_opens_is_not_opened_forever() {
    for path in ["/colecao", "/colecao/todas"] {
        let error = StoreError::NewerSchema {
            found: 99,
            supported: 1,
        };
        let bank = Bank::new(StoreStatus::Failed(error));
        let page = show(&bank, path);
        assert!(says("versão mais nova").await, "{path}: {}", text());
        rest(Duration::from_millis(100)).await;
        let openings = bank.0.openings.get();
        rest(Duration::from_millis(500)).await;
        assert_eq!(bank.0.openings.get(), openings, "{path}");
        assert!(openings <= 2, "{path}: {openings} aberturas");
        assert!(text().contains("versão mais nova"), "{path}: {}", text());
        drop(page);
    }
    go("/");
}

#[wasm_bindgen_test]
async fn shelves_that_could_not_be_read_again_say_so() {
    let bank = Bank::new(StoreStatus::Ready);
    let page = show(&bank, "/colecao");
    assert!(says("7 cartas").await, "{}", text());
    assert!(!text().contains(OLD), "{}", text());

    let failed = Err(StoreError::Failed("de mentira".to_owned()));
    let good = bank.0.shelves.replace(failed);
    bank.change(&StoreStatus::Ready);
    assert!(says(OLD).await, "{}", text());
    assert!(text().contains("7 cartas"), "{}", text());

    *bank.0.shelves.borrow_mut() = good;
    let button = document().query_selector(".old-notice button").ok();
    let button = button.flatten();
    let button = button.map(JsCast::unchecked_into::<web_sys::HtmlElement>);
    assert!(button.is_some());
    if let Some(button) = button {
        button.click();
    }
    for _ in 0..100 {
        if !text().contains(OLD) {
            break;
        }
        rest(Duration::from_millis(20)).await;
    }
    assert!(!text().contains(OLD), "{}", text());
    assert!(text().contains("7 cartas"), "{}", text());
    drop(page);
    go("/");
}
