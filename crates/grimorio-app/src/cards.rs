//! A busca de cartas do aplicativo. O código dela vem no pedaço do deck, como no site
//! (`grimorio-ui`, `deck_code.rs`).

use std::rc::Rc;

use grimorio_calls::Remote;
use grimorio_core::search::CardSearch;
use grimorio_scryfall::{Fetch, Scryfall};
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
