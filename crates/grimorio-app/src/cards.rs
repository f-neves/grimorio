//! A busca de cartas do aplicativo e os pedidos do backup e da coleção. O código vem nos pedaços, como no
//! site (`grimorio-ui`, `deck_code.rs`).

use std::rc::Rc;

use grimorio_calls::Remote;
use grimorio_core::{backup::BackupStore, search::CardSearch, tags::TagStore};
use grimorio_scryfall::{Fetch, Scryfall};
use grimorio_ui::CollectionStores;
use leptos::wasm_split::SplitLoaderError;

use crate::link::Link;

type StartSearch = fn(&Remote<Link>) -> Rc<dyn CardSearch>;

/// `None` se o pedaço não chegar.
pub(crate) async fn card_search(store: &Remote<Link>) -> Option<Rc<dyn CardSearch>> {
    let start = search_code().await.ok()?;
    Some(start(store))
}

#[cfg(not(debug_assertions))]
#[leptos::wasm_split::wasm_split(deck, wasm_split_path = leptos::wasm_split, fallible)]
fn search_code() -> Result<StartSearch, SplitLoaderError> {
    Ok(start_search)
}

#[cfg(debug_assertions)]
#[expect(clippy::unused_async, reason = "a separada espera o arquivo")]
async fn search_code() -> Result<StartSearch, SplitLoaderError> {
    Ok(start_search)
}

fn start_search(store: &Remote<Link>) -> Rc<dyn CardSearch> {
    // O índice de nomes não se baixa ainda: vem do endereço do site, que não existe.
    let ours = Rc::new(store.clone());
    Rc::new(Scryfall::new(Rc::new(Fetch), ours.clone(), ours))
}

type StartBackups = fn(&Remote<Link>) -> Rc<dyn BackupStore>;

/// Os pedidos do backup, no pedaço de "Trazer meus dados". `None` se ele não chegar.
pub(crate) async fn backup_store(store: &Remote<Link>) -> Option<Rc<dyn BackupStore>> {
    let start = backup_requests().await.ok()?;
    Some(start(store))
}

#[cfg(not(debug_assertions))]
#[leptos::wasm_split::wasm_split(data, wasm_split_path = leptos::wasm_split, fallible)]
fn backup_requests() -> Result<StartBackups, SplitLoaderError> {
    Ok(start_backups)
}

#[cfg(debug_assertions)]
#[expect(clippy::unused_async, reason = "a separada espera o arquivo")]
async fn backup_requests() -> Result<StartBackups, SplitLoaderError> {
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

#[cfg(not(debug_assertions))]
#[leptos::wasm_split::wasm_split(collection, wasm_split_path = leptos::wasm_split, fallible)]
fn collection_requests() -> Result<StartCollection, SplitLoaderError> {
    Ok(start_collection)
}

#[cfg(debug_assertions)]
#[expect(clippy::unused_async, reason = "a separada espera o arquivo")]
async fn collection_requests() -> Result<StartCollection, SplitLoaderError> {
    Ok(start_collection)
}

fn start_collection(store: &Remote<Link>) -> CollectionStores {
    let tags = store.clone();
    CollectionStores {
        cards: Rc::new(store.clone()),
        tags: Rc::new(move || tags.list()),
    }
}
