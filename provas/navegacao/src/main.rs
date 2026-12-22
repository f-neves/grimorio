//! Casca mínima para as provas de navegação no Android e de lista grande.

mod collection;
mod data;

use collection::Collection;
use data::{list_decks, source_name};
use leptos::prelude::*;
use leptos_router::{
    components::{A, Route, Router, Routes},
    hooks::{use_location, use_params_map},
    path,
};
use std::time::Duration;

fn main() {
    mount_to_body(App);
}

#[component]
fn App() -> impl IntoView {
    view! {
        <Router>
            <Status/>
            <nav>
                <A href="/" exact=true>"Decks"</A>
                <A href="/colecao">"Coleção"</A>
            </nav>
            <main>
                <Routes fallback=NotFound>
                    <Route path=path!("/") view=Decks/>
                    <Route path=path!("/decks/:id") view=DeckPage/>
                    <Route path=path!("/decks/:id/cartas/:carta") view=CardPage/>
                    <Route path=path!("/colecao") view=Collection/>
                </Routes>
            </main>
        </Router>
    }
}

/// Endereço e histórico lidos do navegador, ao lado do que o roteador acha que é a rota.
#[component]
fn Status() -> impl IntoView {
    let location = use_location();
    let read = || {
        let window = window();
        let path = window.location().pathname().unwrap_or_default();
        (
            path,
            window
                .history()
                .and_then(|history| history.length())
                .unwrap_or_default(),
        )
    };
    let (browser, set_browser) = signal(read());
    Effect::new(move |_| {
        location.pathname.track();
        // O roteador muda o sinal antes de gravar no histórico: ler depois.
        set_timeout(move || set_browser.set(read()), Duration::from_millis(50));
    });
    view! {
        <div class="status">
            <div>"Endereço: " {move || browser.get().0}</div>
            <div>"Rota: " {move || location.pathname.get()}</div>
            <div>"Histórico: " {move || browser.get().1} " · Dados: " {source_name()}</div>
        </div>
    }
}

#[component]
fn Decks() -> impl IntoView {
    let decks = LocalResource::new(list_decks);
    view! {
        <h1>"Decks"</h1>
        {move || match decks.get() {
            None => view! { <p>"Carregando…"</p> }.into_any(),
            Some(Err(error)) => view! { <p class="error">"Falha ao listar os decks: " {error}</p> }.into_any(),
            Some(Ok(decks)) if decks.is_empty() => view! { <p>"Nenhum deck."</p> }.into_any(),
            Some(Ok(decks)) => view! {
                <ul>
                    {decks.into_iter().map(|deck| view! {
                        <li>
                            <A href=format!("/decks/{}", deck.id)>
                                <span>{deck.name}</span>
                                <span>{deck.cards} " cartas"</span>
                            </A>
                        </li>
                    }).collect_view()}
                </ul>
            }.into_any(),
        }}
    }
}

fn param(name: &'static str) -> impl Fn() -> String + Copy + Send + Sync + 'static {
    let params = use_params_map();
    move || params.read().get(name).unwrap_or_default()
}

#[component]
fn DeckPage() -> impl IntoView {
    let id = param("id");
    view! {
        <h1>"Deck " {id}</h1>
        <ul>
            {(1..=3).map(|card| view! {
                <li><A href=move || format!("/decks/{}/cartas/{card}", id())>"Carta " {card}</A></li>
            }).collect_view()}
        </ul>
        <A href="/">"Todos os decks"</A>
    }
}

#[component]
fn CardPage() -> impl IntoView {
    let id = param("id");
    let card = param("carta");
    view! {
        <h1>"Carta " {card} " do deck " {id}</h1>
        <A href=move || format!("/decks/{}", id())>"Voltar ao deck"</A>
    }
}

#[component]
fn NotFound() -> impl IntoView {
    view! {
        <h1>"Página não encontrada"</h1>
        <p>"Este endereço não existe no Grimório."</p>
        <A href="/">"Ir para os decks"</A>
    }
}
