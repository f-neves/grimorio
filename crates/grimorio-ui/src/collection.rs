//! Os endereços da coleção. A tela em si vem num pedaço à parte (`collection_view.rs`), pedido
//! na primeira visita.

#![expect(unreachable_pub, reason = "a macro component troca pub(crate) por pub")]

use grimorio_core::collection::{LocationId, Place};
use leptos::prelude::*;
use leptos_router::hooks::use_params_map;

use crate::{
    deck_code::{Code, CollectionCode},
    open_deck::OpenDecks,
    part_window::MissingCode,
    parts::{EmptyState, Loading},
    shell::{ScreenHeader, Tabs},
};

/// O que vem depois de `/colecao/`: um destes, ou o id de um local.
pub(crate) const EVERYWHERE: &str = "todas";
pub(crate) const UNPLACED: &str = "sem-local";

fn place_of(name: String) -> Place {
    match &*name {
        EVERYWHERE => Place::Everywhere,
        UNPLACED => Place::Unplaced,
        _ => Place::Location(LocationId(name)),
    }
}

#[component]
pub(crate) fn Collection() -> impl IntoView {
    let params = use_params_map();
    let place = Memo::new(move |_| params.read().get("place").map(place_of));
    let code = use_context::<CollectionCode>();
    if let Some(code) = code {
        code.load();
    }
    let wait = move |inside: AnyView| {
        let header = match *place.read() {
            None => view! {
                <ScreenHeader title="Coleção"/>
                <Tabs/>
            }
            .into_any(),
            Some(_) => view! { <ScreenHeader title="Coleção" parent="/colecao"/> }.into_any(),
        };
        view! {
            {header}
            <div class="content">{inside}</div>
        }
        .into_any()
    };
    move || {
        let Some(code) = code else {
            let text = "A coleção ainda não tem banco.";
            return wait(view! { <EmptyState title="Em construção" text/> }.into_any());
        };
        match code.get() {
            Code::Ready((view, store)) => view(place.get(), store, code.changes),
            Code::Loading => wait(view! { <Loading/> }.into_any()),
            Code::Missing(error) => {
                let decks = expect_context::<OpenDecks>();
                wait(
                    view! {
                        <MissingCode
                            error
                            what="a coleção"
                            is_writing=Signal::derive(move || decks.is_writing())
                            on_retry=move |()| code.load()
                        />
                    }
                    .into_any(),
                )
            }
        }
    }
}
