//! O que o site liga ao banco e vem à parte (`grimorio-ui`, `deck_code.rs`): a busca de
//! cartas, no pedaço do deck, os pedidos do backup, no de "Trazer meus dados", e os da
//! coleção, no dela.
//!
//! Ficam no binário da página, e não na biblioteca: a função separada é sempre exportada, e
//! o worker, que usa a mesma biblioteca, levaria a busca inteira junto.

use std::{cell::RefCell, rc::Rc};

use grimorio_calls::Remote;
use grimorio_core::{backup::BackupStore, search::CardSearch, tags::TagStore};
use grimorio_scryfall::Scryfall;
use grimorio_ui::{CollectionStores, ImportStores};
use grimorio_web::page::{self, Link};
use leptos::wasm_split::{SplitLoaderError, wasm_split};

thread_local! {
    /// A busca da página, para o importar pedir pela mesma fila: outra teria outra conta dos
    /// pedidos à rede.
    static SEARCH: RefCell<Option<Scryfall>> = const { RefCell::new(None) };
}

type StartSearch = fn(&Remote<Link>) -> Rc<dyn CardSearch>;

/// `None` se o pedaço não chegar.
pub(crate) async fn card_search(store: &Remote<Link>) -> Option<Rc<dyn CardSearch>> {
    let start = search_code().await.ok()?;
    Some(start(store))
}

#[wasm_split(deck, wasm_split_path = leptos::wasm_split, fallible)]
fn search_code() -> Result<StartSearch, SplitLoaderError> {
    Ok(start_search)
}

fn start_search(store: &Remote<Link>) -> Rc<dyn CardSearch> {
    let search = page::start_search(store);
    SEARCH.set(Some(search.clone()));
    Rc::new(search)
}

type StartBackups = fn(&Remote<Link>) -> Rc<dyn BackupStore>;

/// Os pedidos do backup, no pedaço de "Trazer meus dados". `None` se ele não chegar.
pub(crate) async fn backup_store(store: &Remote<Link>) -> Option<Rc<dyn BackupStore>> {
    let start = backup_requests().await.ok()?;
    Some(start(store))
}

#[wasm_split(data, wasm_split_path = leptos::wasm_split, fallible)]
fn backup_requests() -> Result<StartBackups, SplitLoaderError> {
    Ok(start_backups)
}

fn start_backups(store: &Remote<Link>) -> Rc<dyn BackupStore> {
    Rc::new(store.clone())
}

type StartImports = fn(&Remote<Link>) -> Option<ImportStores>;

/// O que importar um arquivo pede, no pedaço de "Trazer meus dados". `None` se ele não chegar, ou
/// se a busca de cartas ainda não veio.
pub(crate) async fn import_stores(store: &Remote<Link>) -> Option<ImportStores> {
    let start = import_requests().await.ok()?;
    start(store)
}

#[wasm_split(data, wasm_split_path = leptos::wasm_split, fallible)]
fn import_requests() -> Result<StartImports, SplitLoaderError> {
    Ok(start_imports)
}

fn start_imports(store: &Remote<Link>) -> Option<ImportStores> {
    let search = SEARCH.with_borrow(Clone::clone)?;
    Some(ImportStores {
        cards: Rc::new(store.clone()),
        search: Rc::new(search),
    })
}

type StartCollection = fn(&Remote<Link>) -> CollectionStores;

/// Os pedidos da coleção, no pedaço dela. `None` se ele não chegar.
pub(crate) async fn collection_store(store: &Remote<Link>) -> Option<CollectionStores> {
    let start = collection_requests().await.ok()?;
    Some(start(store))
}

#[wasm_split(collection, wasm_split_path = leptos::wasm_split, fallible)]
fn collection_requests() -> Result<StartCollection, SplitLoaderError> {
    Ok(start_collection)
}

fn start_collection(store: &Remote<Link>) -> CollectionStores {
    let tags = store.clone();
    CollectionStores {
        cards: Rc::new(store.clone()),
        tags: Rc::new(move || tags.list()),
    }
}
