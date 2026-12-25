//! O que o site liga ao banco e vem à parte (`grimorio-ui`, `deck_code.rs`): a busca de
//! cartas, no pedaço do deck, os pedidos do backup, no de "Trazer meus dados", e os da
//! coleção, no dela.
//!
//! Ficam no binário da página, e não na biblioteca: a função separada é sempre exportada, e
//! o worker, que usa a mesma biblioteca, levaria a busca inteira junto.

use std::rc::Rc;

use grimorio_calls::Remote;
use grimorio_core::{backup::BackupStore, search::CardSearch, tags::TagStore};
use grimorio_ui::CollectionStores;
use grimorio_web::page::{Link, start_search};
use leptos::wasm_split::{SplitLoaderError, wasm_split};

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
