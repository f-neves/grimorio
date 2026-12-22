//! Telas e componentes do Grimório, comuns ao site e ao aplicativo.
//!
//! Só conhece as interfaces do `grimorio-core`. Quem entrega as implementações
//! é quem monta a [`App`]: o `grimorio-web` ou o `grimorio-app` (ADR 0002).

use leptos::prelude::*;
use leptos_router::{
    components::{A, Route, Router, Routes},
    path,
};

/// O aplicativo inteiro: roteador e telas.
#[component]
pub fn App() -> impl IntoView {
    view! {
        <Router>
            <main>
                <Routes fallback=NotFound>
                    <Route path=path!("/") view=Home/>
                </Routes>
            </main>
        </Router>
    }
}

#[component]
fn Home() -> impl IntoView {
    view! { <h1>"Grimório"</h1> }
}

#[component]
fn NotFound() -> impl IntoView {
    view! {
        <h1>"Página não encontrada"</h1>
        <p>"Este endereço não existe no Grimório."</p>
        <A href="/">"Ir para o início"</A>
    }
}
