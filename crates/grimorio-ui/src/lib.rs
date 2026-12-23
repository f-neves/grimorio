//! Telas e componentes do Grimório, comuns ao site e ao aplicativo.
//!
//! Só conhece as interfaces do `grimorio-core`. Quem entrega as implementações
//! é quem monta a [`App`]: o `grimorio-web` ou o `grimorio-app` (ADR 0002).

mod deck_list;
mod decks;
pub mod dialogs;
mod failure;
mod icons;
pub mod modal;
mod over_limit;
pub mod parts;
mod shell;
#[cfg(debug_assertions)]
mod showcase;
mod sortable;
pub mod theme;
mod waiting;
mod writes;

use std::rc::Rc;

use deck_list::DeckList;
use decks::{DeckScreen, Decks};
use failure::{Failure, FailureDialog};
use grimorio_core::decks::DeckStore;
use leptos::prelude::*;
use leptos_router::{
    components::{A, Route, Router, Routes},
    path,
};
use over_limit::{OverLimitDialog, OverLimitNotice};
use parts::EmptyState;
use shell::{Menus, Pending, ScreenHeader, Sidebar, Tabs};
use waiting::{Waiting, WaitingNotice};

/// O aplicativo inteiro: roteador, casca e telas.
#[component]
pub fn App(
    /// Onde os decks estão guardados. Sem ele, a tela Decks diz que está em
    /// construção.
    decks: Option<Rc<dyn DeckStore>>,
) -> impl IntoView {
    modal::listen();
    theme::Theme::provide();
    let failure = Failure::new();
    let over_limit = OverLimitNotice::new();
    let waiting = Waiting::new();
    if let Some(decks) = decks {
        provide_context(DeckList::new(decks, failure, over_limit, waiting));
    }
    view! {
        <Router>
            <Shell failure over_limit waiting/>
        </Router>
    }
}

#[component]
fn Shell(failure: Failure, over_limit: OverLimitNotice, waiting: Waiting) -> impl IntoView {
    modal::connect_router();
    view! {
        <div class="shell">
            <Sidebar/>
            <main>
                <Routes fallback=NotFound>
                    <Route path=path!("/") view=Decks/>
                    <Route path=path!("/deck/:id") view=DeckScreen/>
                    <Route path=path!("/colecao") view=Collection/>
                    <Route path=path!("/menus") view=Menus/>
                    <Route path=path!("/:screen") view=Pending/>
                </Routes>
            </main>
        </div>
        <FailureDialog failure/>
        <OverLimitDialog notice=over_limit/>
        <WaitingNotice waiting/>
    }
}

#[component]
fn Collection() -> impl IntoView {
    view! {
        <ScreenHeader title="Coleção"/>
        <Tabs/>
        <div class="content">
            <EmptyState title="Em construção" text="A coleção ainda não tem tela."/>
        </div>
    }
}

#[component]
fn NotFound() -> impl IntoView {
    view! {
        <ScreenHeader title="Página não encontrada"/>
        <div class="content state">
            <p class="state-text">"Este endereço não existe no Grimório."</p>
            <A href="/" attr:class="button outline">
                "Ir para o início"
            </A>
        </div>
    }
}
