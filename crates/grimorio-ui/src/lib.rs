//! Telas e componentes do Grimório, comuns ao site e ao aplicativo.
//!
//! Só conhece as interfaces do `grimorio-core`. Quem entrega as implementações
//! é quem monta a [`App`]: o `grimorio-web` ou o `grimorio-app` (ADR 0002).

pub mod dialogs;
mod icons;
pub mod modal;
pub mod parts;
mod shell;
#[cfg(debug_assertions)]
mod showcase;
pub mod theme;

use leptos::prelude::*;
use leptos_router::{
    components::{A, Route, Router, Routes},
    path,
};
use parts::EmptyState;
use shell::{Menus, Pending, ScreenHeader, Sidebar, Tabs};

/// O aplicativo inteiro: roteador, casca e telas.
#[component]
pub fn App() -> impl IntoView {
    modal::listen();
    theme::Theme::provide();
    view! {
        <Router>
            <Shell/>
        </Router>
    }
}

#[component]
fn Shell() -> impl IntoView {
    modal::connect_router();
    view! {
        <div class="shell">
            <Sidebar/>
            <main>
                <Routes fallback=NotFound>
                    <Route path=path!("/") view=Decks/>
                    <Route path=path!("/colecao") view=Collection/>
                    <Route path=path!("/menus") view=Menus/>
                    <Route path=path!("/:screen") view=Pending/>
                </Routes>
            </main>
        </div>
    }
}

#[component]
fn Decks() -> impl IntoView {
    view! {
        <ScreenHeader title="Decks" is_tab=true/>
        <Tabs/>
        <div class="content">
            <EmptyState title="Em construção" text="Os decks ainda não têm tela."/>
        </div>
    }
}

#[component]
fn Collection() -> impl IntoView {
    view! {
        <ScreenHeader title="Coleção" is_tab=true/>
        <Tabs/>
        <div class="content">
            <EmptyState title="Em construção" text="A coleção ainda não tem tela."/>
        </div>
    }
}

#[component]
fn NotFound() -> impl IntoView {
    view! {
        <ScreenHeader title="Página não encontrada" is_tab=true/>
        <div class="content state">
            <p class="state-text">"Este endereço não existe no Grimório."</p>
            <A href="/" attr:class="button outline">
                "Ir para o início"
            </A>
        </div>
    }
}
