//! As imagens da tela do deck, conforme a ficha de cada carta. Rodam no Chrome: a tela é a de
//! verdade, do endereço ao pedido das fichas que faltam.

use std::{
    cell::{Cell, RefCell},
    pin::Pin,
    rc::Rc,
    time::Duration,
};

use grimorio_calls::{Remote, Transport};
use grimorio_core::{
    csv::CardFinish,
    deck_import::{CardZone, ParsedEntry},
    decks::{Deck, DeckCard, DeckCardId, DeckId, DeckSummary, Printing},
    search::{CardSearch, Editions, FoundCards, MissingCards, Progress, ResolvedEntry, Search},
    storage::{StoreAccess, StoreError, StoreStatus},
};
use leptos::{
    mount::mount_to,
    prelude::*,
    wasm_bindgen::{JsCast, JsValue},
    web_sys,
};
use leptos_router::NavigateOptions;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

use crate::{Advice, App, Stores, modal::navigate};

wasm_bindgen_test_configure!(run_in_browser);

/// A que já tem a ficha.
const KNOWN: &str = "aa000000-0000-4000-8000-000000000001";
/// A que a recebe no meio do teste.
const LATE: &str = "bb000000-0000-4000-8000-000000000002";
/// A que o Scryfall recusa.
const REFUSED: &str = "cc000000-0000-4000-8000-000000000003";
/// A de uma capa que não está no deck.
const ELSEWHERE: &str = "dd000000-0000-4000-8000-000000000004";

/// Um banco com um deck só, que segura a leitura dele e as fichas até o teste deixar.
#[derive(Clone)]
struct Bank(Rc<Inner>);

struct Inner {
    deck: RefCell<Deck>,
    may_read: Cell<bool>,
    may_fetch: Cell<bool>,
    /// Quantas vezes o deck foi lido.
    reads: Cell<u32>,
}

fn printing(id: &str, name: &str) -> Printing {
    Printing {
        id: id.to_owned(),
        oracle_id: format!("o-{id}"),
        set_code: "tst".to_owned(),
        collector_number: "1".to_owned(),
        lang: "en".to_owned(),
        name: name.to_owned(),
        printed_name: None,
        type_line: "Instant".to_owned(),
        oracle_text: String::new(),
        mana_cost: String::new(),
        mana_value: 1.0,
        colors: Vec::new(),
        color_identity: Vec::new(),
        layout: "normal".to_owned(),
        has_back: false,
    }
}

fn card(id: &str, name: &str, is_known: bool) -> DeckCard {
    DeckCard {
        id: DeckCardId(name.replace(' ', "-")),
        deck_id: DeckId("d".to_owned()),
        zone: CardZone::Main,
        name: name.to_owned(),
        quantity: 1,
        finish: CardFinish::Nonfoil,
        proxy: false,
        oracle_id: None,
        printing_id: Some(id.to_owned()),
        printing: is_known.then(|| printing(id, name)),
        added_at: 0,
        tags: Vec::new(),
    }
}

impl Bank {
    fn new(cover: &str) -> Self {
        let deck = Deck {
            summary: DeckSummary {
                id: DeckId("d".to_owned()),
                name: "Deck de prova".to_owned(),
                format: None,
                is_virtual: false,
                cover: Some(cover.to_owned()),
                commander: None,
                card_count: 3,
                colors: Vec::new(),
            },
            cards: vec![
                card(KNOWN, "Carta A", true),
                card(LATE, "Carta B", false),
                card(REFUSED, "Carta C", false),
            ],
        };
        Self(Rc::new(Inner {
            deck: RefCell::new(deck),
            may_read: Cell::new(false),
            may_fetch: Cell::new(false),
            reads: Cell::new(0),
        }))
    }
}

impl Transport for Bank {
    fn send(&self, call: String) -> Pin<Box<dyn Future<Output = Result<String, StoreError>>>> {
        let bank = self.0.clone();
        Box::pin(async move {
            let answer = if call.contains("lacks_card_data") {
                Ok("true".to_owned())
            } else if call.contains(r#""list""#) {
                serde_json::to_string(&[&bank.deck.borrow().summary])
            } else if call.contains(r#""read""#) {
                while !bank.may_read.get() {
                    rest(5).await;
                }
                bank.reads.set(bank.reads.get() + 1);
                serde_json::to_string(&*bank.deck.borrow())
            } else {
                return Err(StoreError::Unsupported);
            };
            let answer = answer.map_err(|error| StoreError::Failed(error.to_string()))?;
            Ok(format!(r#"{{"Ok":{answer}}}"#))
        })
    }
}

impl StoreAccess for Bank {
    fn status(&self) -> StoreStatus {
        StoreStatus::Ready
    }

    fn watch(&self, _: Box<dyn Fn(StoreStatus)>) {}

    fn take_over(&self) {}

    fn retry(&self) {}
}

impl CardSearch for Bank {
    fn search(&self, _: String) -> Search<FoundCards> {
        Box::pin(async { FoundCards::default() })
    }

    fn search_web(&self, _: String) -> Search<FoundCards> {
        Box::pin(async { FoundCards::default() })
    }

    fn resolve_list(
        &self,
        _: Vec<ParsedEntry>,
        _: Box<dyn Fn(Progress)>,
    ) -> Search<Vec<ResolvedEntry>> {
        Box::pin(async { Vec::new() })
    }

    fn editions(&self, _: String) -> Search<Editions> {
        Box::pin(async { Editions::default() })
    }

    /// Só a que chega depois ganha a ficha.
    fn fetch_missing(&self, progress: Box<dyn Fn(Progress)>) -> Search<MissingCards> {
        let bank = self.0.clone();
        Box::pin(async move {
            while !bank.may_fetch.get() {
                rest(5).await;
            }
            bank.deck.borrow_mut().cards[1] = card(LATE, "Carta B", true);
            progress(Progress { done: 1, total: 2 });
            MissingCards::default()
        })
    }
}

async fn rest(millis: u64) {
    let (done, wait) = futures_channel::oneshot::channel();
    set_timeout(
        move || {
            let _ = done.send(());
        },
        Duration::from_millis(millis),
    );
    let _ = wait.await;
}

/// Nenhuma imagem sai para a rede.
fn block_images() {
    let head = document().head();
    let added = head.map(|head| {
        head.insert_adjacent_html(
            "beforeend",
            r#"<meta http-equiv="Content-Security-Policy" content="img-src 'none'">"#,
        )
    });
    assert!(matches!(added, Some(Ok(()))));
}

/// Põe a página neste endereço.
fn go(path: &str) {
    let history = window().history();
    let gone = history.and_then(|page| page.replace_state_with_url(&JsValue::NULL, "", Some(path)));
    assert!(gone.is_ok(), "{gone:?}");
}

/// Desenha o aplicativo neste endereço, até o que volta ser largado.
fn show(bank: &Bank, path: &str) -> impl Sized + use<> {
    block_images();
    go(path);
    let cards: Rc<dyn CardSearch> = Rc::new(bank.clone());
    let stores = Stores {
        decks: Rc::new(Remote(bank.clone())),
        access: Rc::new(bank.clone()),
        cards: Rc::new(move || {
            let cards = cards.clone();
            Box::pin(async move { Some(cards) })
        }),
        backups: Rc::new(|| Box::pin(async { None })),
        imports: Rc::new(|| Box::pin(async { None })),
        collection: Rc::new(|| Box::pin(async { None })),
        save: Rc::new(|_, _, _| Box::pin(async { Ok(true) })),
        advice: Advice {
            update: "",
            restart: "",
            unreached: "",
            saved: "",
        },
        scan: None,
    };
    let body = document().body();
    body.map(|body| mount_to(body, move || view! { <App stores=Some(stores)/> }))
}

fn find(selector: &str) -> Option<web_sys::Element> {
    document().query_selector(selector).ok().flatten()
}

/// A imagem deste tamanho desta impressão, se está na página.
fn image(size: &str, id: &str) -> Option<web_sys::Element> {
    find(&format!("img[src*='/{size}/'][src*='{id}']"))
}

fn click(selector: &str) {
    let button = find(selector).map(JsCast::unchecked_into::<web_sys::HtmlElement>);
    assert!(button.is_some(), "{selector}");
    if let Some(button) = button {
        button.click();
    }
}

/// Espera `is_there`, por até dois segundos. Em nenhum momento a recusada tem imagem.
async fn wait_for(what: &str, is_there: impl Fn() -> bool) {
    for _ in 0..200 {
        assert!(find(&format!("img[src*='{REFUSED}']")).is_none(), "{what}");
        if is_there() {
            return;
        }
        rest(10).await;
    }
    let page = document().body().map(|body| body.inner_html());
    assert_eq!(page, None, "não chegou: {what}");
}

#[wasm_bindgen_test]
async fn a_known_card_keeps_its_pictures_while_the_others_wait() {
    let bank = Bank::new(KNOWN);
    // Pela lista, que já diz o nome e a capa antes de o deck ser lido.
    let page = show(&bank, "/");
    wait_for("a lista", || find(".deck-link").is_some()).await;
    navigate("/deck/d", NavigateOptions::default());
    wait_for("o nome do deck", || find(".hero .deck-name").is_some()).await;
    // Antes da leitura não se sabe quem tem a ficha.
    rest(50).await;
    assert!(image("art_crop", KNOWN).is_none());

    bank.0.may_read.set(true);
    wait_for("a arte", || image("art_crop", KNOWN).is_some()).await;
    wait_for("a miniatura", || image("small", KNOWN).is_some()).await;
    let old = (image("art_crop", KNOWN), image("small", KNOWN));
    rest(50).await;
    assert!(image("small", LATE).is_none());
    assert_eq!(without_image(), 2);

    // A ampliação passa pela que não tem ficha e diz que não há imagem.
    click("[data-key=Carta-A] .card-open");
    wait_for("a ampliada", || image("large", KNOWN).is_some()).await;
    rest(300).await;
    assert!(image("large", LATE).is_none());
    click("[aria-label='Próxima carta']");
    wait_for("a que não tem imagem", || {
        let said = find(".card-steps [role=status]").and_then(|said| said.text_content());
        said.is_some_and(|said| said.contains("Carta B") && said.contains("Sem imagem"))
    })
    .await;

    // A ficha chega com a janela aberta, e as imagens que já estavam não são refeitas.
    let reads = bank.0.reads.get();
    bank.0.may_fetch.set(true);
    wait_for("a ampliada que chegou", || image("large", LATE).is_some()).await;
    wait_for("a miniatura que chegou", || image("small", LATE).is_some()).await;
    assert!(bank.0.reads.get() > reads);
    assert_eq!(
        (image("art_crop", KNOWN), image("small", KNOWN)),
        old,
        "as imagens foram refeitas"
    );
    assert_eq!(without_image(), 1);
    wait_for("nada da recusada", || true).await;
    drop(page);
    go("/");
}

/// Quantas linhas estão com o enfeite no lugar da imagem.
fn without_image() -> usize {
    let page = document().body().map(|body| body.inner_html());
    page.map_or(0, |page| page.matches("card-thumb empty").count())
}

#[wasm_bindgen_test]
async fn the_art_waits_for_the_card_data() {
    for (cover, before, after) in [
        (LATE, false, true),
        (REFUSED, false, false),
        (ELSEWHERE, true, true),
    ] {
        let bank = Bank::new(cover);
        bank.0.may_read.set(true);
        let page = show(&bank, "/deck/d");
        wait_for("a miniatura", || image("small", KNOWN).is_some()).await;
        rest(50).await;
        assert_eq!(image("art_crop", cover).is_some(), before, "{cover}");
        bank.0.may_fetch.set(true);
        wait_for("a que chegou", || image("small", LATE).is_some()).await;
        rest(50).await;
        assert_eq!(image("art_crop", cover).is_some(), after, "{cover}");
        drop(page);
    }
    go("/");
}
