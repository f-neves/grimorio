//! A busca de cartas do site, cujo código vem no pedaço do deck (`grimorio-ui`,
//! `deck_code.rs`).
//!
//! Fica no binário da página, e não na biblioteca: a função separada é sempre exportada, e
//! o worker, que usa a mesma biblioteca, levaria a busca inteira junto.

use std::rc::Rc;

use grimorio_calls::Remote;
use grimorio_core::search::CardSearch;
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
