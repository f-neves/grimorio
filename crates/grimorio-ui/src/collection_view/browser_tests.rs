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
    collection::{CollectionCard, CollectionCardId, CollectionPart, Shelves, Totals},
    csv::{CardCondition, CardFinish},
    decks::{DeckId, DeckSummary},
    storage::{StoreAccess, StoreError, StoreStatus},
    tags::TagStore,
};
use leptos::{
    mount::mount_to,
    prelude::*,
    wasm_bindgen::{JsCast, JsValue},
    web_sys,
};
use leptos_router::NavigateOptions;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

use super::rest;
use crate::{
    Advice, App, CollectionStores, Stores,
    modal::{navigate, start_over},
};

wasm_bindgen_test_configure!(run_in_browser);

type Watcher = Rc<dyn Fn(StoreStatus)>;

/// Um banco que, como o do aplicativo, tenta abrir de novo quando alguém pede algo depois de
/// uma falha.
#[derive(Clone)]
struct Bank(Rc<Inner>);

struct Inner {
    status: RefCell<StoreStatus>,
    /// Como termina cada abertura.
    opens_to: RefCell<StoreStatus>,
    openings: Cell<u32>,
    shelves: RefCell<Result<Shelves, StoreError>>,
    decks: RefCell<Vec<DeckSummary>>,
    cards: RefCell<Result<CollectionPart, StoreError>>,
    /// Como termina cada arquivo que se salva, na ordem. Sem mais nenhum, fica salvo.
    saves: RefCell<Vec<Result<bool, String>>>,
    /// Quantas vezes as cartas foram lidas.
    reads: Cell<u32>,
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
            opens_to: RefCell::new(opens_to),
            openings: Cell::new(0),
            shelves: RefCell::new(Ok(shelves)),
            decks: RefCell::new(vec![deck("Deck de antes")]),
            cards: RefCell::new(Ok(part(false))),
            saves: RefCell::default(),
            reads: Cell::new(0),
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
            move || {
                let status = bank.0.opens_to.borrow().clone();
                bank.change(&status);
            },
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
                serde_json::to_string(&*bank.0.shelves.borrow())
            } else if call.starts_with(r#"{"Decks":{"list""#) {
                serde_json::to_string(&Ok::<_, StoreError>(&*bank.0.decks.borrow()))
            } else if call.starts_with(r#"{"Parts":{"begin""#) {
                bank.0.reads.set(bank.0.reads.get() + 1);
                serde_json::to_string(&*bank.0.cards.borrow())
            } else {
                return Err(StoreError::Unsupported);
            };
            answer.map_err(|error| StoreError::Failed(error.to_string()))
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

fn deck(name: &str) -> DeckSummary {
    DeckSummary {
        id: DeckId("d".to_owned()),
        name: name.to_owned(),
        format: None,
        is_virtual: false,
        cover: None,
        commander: None,
        card_count: 0,
        colors: Vec::new(),
    }
}

/// Uma carta só, na leitura inteira.
fn part(is_outdated: bool) -> CollectionPart {
    let card = CollectionCard {
        id: CollectionCardId("c".to_owned()),
        location: None,
        name: "Opt".to_owned(),
        quantity: 7,
        finish: CardFinish::Nonfoil,
        condition: CardCondition::NearMint,
        proxy: false,
        for_trade: false,
        oracle_id: None,
        printing_id: None,
        printing: None,
        added_at: 0,
        tags: Vec::new(),
    };
    CollectionPart {
        cards: vec![card],
        has_more: false,
        is_outdated,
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
        imports: Rc::new(|| Box::pin(async { None })),
        collection: Rc::new(move || {
            let collection = collection.clone();
            Box::pin(async move { Some(collection) })
        }),
        save: Rc::new({
            let bank = bank.clone();
            move |_, _, _| {
                let mut saves = bank.0.saves.borrow_mut();
                let end = if saves.is_empty() {
                    Ok(true)
                } else {
                    saves.remove(0)
                };
                Box::pin(async {
                    // O seletor do Android demora o que a pessoa demorar.
                    rest(Duration::from_millis(300)).await;
                    end
                })
            }
        }),
        advice: Advice {
            update: "Instale a versão nova.",
            restart: "",
            unreached: "",
            saved: "Salvo.",
        },
        scan: None,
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

/// Espera a tela dizer isto, ou deixar de dizer, por até cinco segundos.
async fn says_or_not(part: &str, is_said: bool) -> bool {
    for _ in 0..250 {
        if text().contains(part) == is_said {
            return true;
        }
        rest(Duration::from_millis(20)).await;
    }
    false
}

async fn says(part: &str) -> bool {
    says_or_not(part, true).await
}

fn click(selector: &str) {
    let found = document().query_selector(selector).ok().flatten();
    let found = found.map(JsCast::unchecked_into::<web_sys::HtmlElement>);
    assert!(found.is_some(), "{selector}: {}", text());
    if let Some(found) = found {
        found.click();
    }
}

/// Vai a outra tela do aplicativo desenhado por último. O toque no link não serve: os roteadores
/// dos testes anteriores continuam ouvindo a página.
fn visit(path: &str) {
    navigate(path, NavigateOptions::default());
}

/// Espera as aberturas pararem.
async fn stops_opening(bank: &Bank) {
    rest(Duration::from_millis(200)).await;
    let openings = bank.0.openings.get();
    rest(Duration::from_millis(500)).await;
    assert_eq!(bank.0.openings.get(), openings);
}

const OLD: &str = "pode estar desatualizada";
/// O trecho da carta da lista. As linhas dependem do estilo, que aqui não há.
const LISTED: &str = "Outros · 7 cartas";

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
        // A primeira, a da releitura e a do pedido que larga a leitura das cartas que falhou.
        assert!(openings <= 3, "{path}: {openings} aberturas");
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
    click(".old-notice button");
    assert!(says_or_not(OLD, false).await, "{}", text());
    assert!(text().contains("7 cartas"), "{}", text());
    drop(page);
    go("/");
}

#[wasm_bindgen_test]
async fn a_read_that_is_already_old_keeps_the_notice() {
    let bank = Bank::new(StoreStatus::Ready);
    let page = show(&bank, "/colecao/todas");
    assert!(says(LISTED).await, "{}", text());
    *bank.0.cards.borrow_mut() = Err(StoreError::Failed("de mentira".to_owned()));
    bank.change(&StoreStatus::Ready);
    assert!(says(OLD).await, "{}", text());

    *bank.0.cards.borrow_mut() = Ok(part(true));
    let reads = bank.0.reads.get();
    click(".old-notice button");
    rest(Duration::from_millis(300)).await;
    assert!(bank.0.reads.get() > reads);
    assert!(text().contains(OLD), "{}", text());

    *bank.0.cards.borrow_mut() = Ok(part(false));
    assert!(says_or_not(OLD, false).await, "{}", text());
    assert!(text().contains(LISTED), "{}", text());
    drop(page);
    go("/");
}

/// Com os decks e a coleção já lidos, cada leitura refeita pediria outra abertura.
#[wasm_bindgen_test]
async fn a_bank_that_falls_is_read_again_only_when_it_is_back() {
    const NO_DECKS: &str = "Não consegui ler os decks";
    for retries_on_decks in [false, true] {
        let bank = Bank::new(StoreStatus::Ready);
        let page = show(&bank, "/");
        assert!(says("Deck de antes").await, "{}", text());
        visit("/colecao");
        assert!(says("7 cartas").await, "{}", text());

        let fallen = StoreStatus::Failed(StoreError::Failed("de mentira".to_owned()));
        *bank.0.opens_to.borrow_mut() = fallen.clone();
        bank.change(&fallen);
        assert!(says(OLD).await, "{}", text());
        stops_opening(&bank).await;
        assert!(text().contains("7 cartas"), "{}", text());
        // Tentar sem que ele volte também para.
        click(".old-notice button");
        stops_opening(&bank).await;
        assert!(says(OLD).await, "{}", text());

        if retries_on_decks {
            visit("/");
            assert!(says(NO_DECKS).await, "{}", text());
            stops_opening(&bank).await;
        }
        *bank.0.opens_to.borrow_mut() = StoreStatus::Ready;
        *bank.0.decks.borrow_mut() = vec![deck("Deck de depois")];
        if let Ok(shelves) = &mut *bank.0.shelves.borrow_mut() {
            shelves.all.copies = 8;
        }
        if retries_on_decks {
            click("main .state.error button");
        } else {
            click(".old-notice button");
            assert!(says("8 cartas").await, "{}", text());
            assert!(says_or_not(OLD, false).await, "{}", text());
            visit("/");
        }
        assert!(says("Deck de depois").await, "{}", text());
        visit("/colecao");
        assert!(says("8 cartas").await, "{}", text());
        assert!(!text().contains(OLD), "{}", text());
        drop(page);
    }
    go("/");
}

/// O que a janela de cima diz.
fn window_text() -> String {
    let open = document().query_selector("dialog[open]").ok().flatten();
    open.and_then(|open| open.text_content())
        .unwrap_or_default()
}

async fn window_says(part: &str) -> bool {
    for _ in 0..250 {
        if window_text().contains(part) {
            return true;
        }
        rest(Duration::from_millis(20)).await;
    }
    false
}

/// O que diz a barra da tela.
fn bar_text() -> String {
    let bar = document().query_selector(".undo-bar").ok().flatten();
    bar.and_then(|bar| bar.text_content()).unwrap_or_default()
}

async fn bar_says(part: &str) -> bool {
    for _ in 0..250 {
        if bar_text().contains(part) {
            return true;
        }
        rest(Duration::from_millis(20)).await;
    }
    false
}

fn choose(selector: &str, at: i32) {
    let list = document().query_selector(selector).ok().flatten();
    let list = list.and_then(|list| list.dyn_into::<web_sys::HtmlSelectElement>().ok());
    assert!(list.is_some(), "{selector}: {}", window_text());
    if let (Some(list), Ok(event)) = (list, web_sys::Event::new("change")) {
        list.set_selected_index(at);
        let _ = list.dispatch_event(&event);
    }
}

/// Para o teste que abre janelas: espera as voltas no histórico do anterior, e larga o que ficou.
async fn no_windows() {
    rest(Duration::from_millis(300)).await;
    start_over();
}

/// No aplicativo a pessoa pode desistir, e o Android pode recusar: nada disso passa por salvo.
#[wasm_bindgen_test]
async fn a_file_that_was_not_saved_says_so() {
    const EXPORT: &str = "dialog[open] .dialog-buttons .primary";
    const FULL: &str = "Falta espaço para salvar o arquivo.";
    no_windows().await;
    let bank = Bank::new(StoreStatus::Ready);
    *bank.0.saves.borrow_mut() = vec![Ok(false), Err(FULL.to_owned()), Ok(true)];
    let page = show(&bank, "/colecao/todas");
    assert!(says(LISTED).await, "{}", text());
    click("[aria-label=Exportar]");
    assert!(
        window_says("7 cartas em 1 linha.").await,
        "{}",
        window_text()
    );
    for said in ["O arquivo não foi salvo.", FULL, "Salvo."] {
        click(EXPORT);
        assert!(window_says("Salvando…").await, "{}", window_text());
        // Enquanto salva, o toque não pede outro.
        click(EXPORT);
        assert!(window_says(said).await, "{said}: {}", window_text());
    }
    assert!(bank.0.saves.borrow().is_empty());
    assert!(window_text().contains("Fechar"), "{}", window_text());
    drop(page);
    no_windows().await;
    go("/");
}

/// O que se troca enquanto o arquivo se grava não muda de que arquivo a resposta fala.
#[wasm_bindgen_test]
async fn the_answer_is_about_the_file_that_went() {
    const EXPORT: &str = "dialog[open] .dialog-buttons .primary";
    no_windows().await;
    let bank = Bank::new(StoreStatus::Ready);
    let page = show(&bank, "/colecao/todas");
    assert!(says(LISTED).await, "{}", text());
    click("[aria-label=Exportar]");
    assert!(window_says("em 1 linha.").await, "{}", window_text());
    click(EXPORT);
    assert!(window_says("Salvando…").await, "{}", window_text());
    choose("dialog[open] label:nth-of-type(2) select", 2);
    // Enquanto grava, só se fala dele: a conta da escolha nova pareceria a do que sai.
    rest(Duration::from_millis(100)).await;
    let now = window_text();
    assert!(
        now.contains("Salvando o arquivo. Formato: CSV com vírgula. Nome sugerido: "),
        "{now}"
    );
    assert!(
        now.contains(".csv.") && !now.contains("em 1 linha."),
        "{now}"
    );
    assert!(
        window_says(".csv. 7 cartas em 1 linha.").await,
        "{}",
        window_text()
    );
    // O segundo é outro arquivo, e chega uma mudança enquanto ele se grava.
    click(EXPORT);
    assert!(window_says("Salvando…").await, "{}", window_text());
    if let Ok(part) = &mut *bank.0.cards.borrow_mut() {
        part.cards[0].quantity = 8;
    }
    bank.change(&StoreStatus::Ready);
    assert!(
        window_says(".txt. 8 cartas em 1 linha.").await,
        "{}",
        window_text()
    );
    click(EXPORT);
    assert!(window_says("Salvando…").await, "{}", window_text());
    assert!(
        window_says("Salvo. Formato: texto. Nome sugerido: ").await,
        "{}",
        window_text()
    );
    assert!(!window_text().contains("em 1 linha."), "{}", window_text());
    // Fechar não para a gravação, e é a barra da tela que diz o fim dela.
    click(EXPORT);
    assert!(
        window_says("Se você fechar esta janela, a gravação continua.").await,
        "{}",
        window_text()
    );
    assert!(window_text().contains("Fechar"), "{}", window_text());
    click("dialog[open] .dialog-buttons .ghost");
    assert!(
        bar_says("Salvo. Formato: texto. Nome sugerido: ").await,
        "{}",
        bar_text()
    );
    assert_eq!(window_text(), "");
    drop(page);
    no_windows().await;
    go("/");
}

/// A janela que já fechou não esconde a falha.
#[wasm_bindgen_test]
async fn a_file_that_fails_after_the_window_closes_is_told() {
    const FULL: &str = "Falta espaço para salvar o arquivo.";
    no_windows().await;
    let bank = Bank::new(StoreStatus::Ready);
    *bank.0.saves.borrow_mut() = vec![Err(FULL.to_owned())];
    let page = show(&bank, "/colecao/todas");
    assert!(says(LISTED).await, "{}", text());
    click("[aria-label=Exportar]");
    assert!(
        window_says("7 cartas em 1 linha.").await,
        "{}",
        window_text()
    );
    click("dialog[open] .dialog-buttons .primary");
    assert!(window_says("Salvando…").await, "{}", window_text());
    click("dialog[open] .dialog-buttons .ghost");
    assert!(window_says(FULL).await, "{}", window_text());
    drop(page);
    no_windows().await;
    go("/");
}
