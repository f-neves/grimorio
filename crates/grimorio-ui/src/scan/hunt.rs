//! A busca pelo nome, para a carta que o leitor não soube ou leu errado. Escolhida a carta, a
//! pessoa ainda diz a edição.

use std::rc::Rc;

use grimorio_core::{
    search::{CardSearch, FoundCard, FoundCards},
    text::fits_a_name,
};
use leptos::{ev, prelude::*, task::spawn_local_scoped_with_cancellation};

use super::{
    steady::{Act, aim, steady},
    view::{Desk, whose},
};
use crate::add_card::trouble;

/// Onde a busca está.
#[derive(Clone)]
enum Hunt {
    Idle,
    Searching,
    /// A busca não chegou ao aparelho.
    Missing,
    Found(FoundCards),
}

fn row(desk: Desk, no: u32, card: FoundCard) -> impl IntoView {
    let FoundCard { name, printing } = card;
    let english = Some(printing.name.clone()).filter(|english| *english != name);
    let inside = view! {
        <span class="scan-face">
            <b>{name}</b>
            {english.map(|english| view! { <span>{english}</span> })}
            <span>{printing.type_line}</span>
        </span>
    };
    let act = Act::Named(printing.name);
    let offer = Memo::new(move |_| Some(aim(no, act.clone())));
    let none = Signal::stored(None);
    view! { <li>{steady("scan-option", offer, none, desk.run(), inside.into_any())}</li> }
}

fn told(hunt: &Hunt) -> String {
    match hunt {
        Hunt::Idle => "Escreva o nome da carta, em português ou em inglês.".to_owned(),
        Hunt::Searching => "Procurando…".to_owned(),
        Hunt::Missing => "A busca não abriu.".to_owned(),
        Hunt::Found(found) => {
            let trouble = found.error.as_ref().map_or_default(trouble);
            let text = match (found.cards.is_empty(), found.has_more) {
                (true, _) => "Não achei nenhuma carta com esse nome.",
                (false, true) => "Há mais cartas. Escreva mais do nome.",
                (false, false) => "Toque na sua.",
            };
            [text, trouble].join(" ").trim().to_owned()
        }
    }
}

pub(super) fn hunt(desk: Desk, no: u32) -> AnyView {
    let typed = desk.hunted;
    let hunt = RwSignal::new(Hunt::Idle);
    let turn = RwSignal::new(0_u32);
    let cards = StoredValue::new_local(None::<Rc<dyn CardSearch>>);
    let load = desk.cards();
    Effect::new(move |_| {
        turn.track();
        let text = typed.read().trim().to_owned();
        if text.is_empty() || !fits_a_name(&text) {
            hunt.set(Hunt::Idle);
            return;
        }
        hunt.set(Hunt::Searching);
        let load = Rc::clone(&load);
        // O texto que muda larga a busca de antes.
        spawn_local_scoped_with_cancellation(async move {
            let search = match cards.get_value() {
                Some(cards) => Some(cards),
                None => load().await,
            };
            let Some(search) = search else {
                hunt.set(Hunt::Missing);
                return;
            };
            cards.set_value(Some(Rc::clone(&search)));
            let found = search.search(text).await;
            hunt.set(Hunt::Found(found));
        });
    });
    let rows = move || match &*hunt.read() {
        Hunt::Found(found) => {
            let cards = found.cards.iter().cloned();
            let rows = cards.map(|card| row(desk, no, card)).collect_view();
            view! { <ul class="scan-found">{rows}</ul> }.into_any()
        }
        _ => ().into_any(),
    };
    let again = Memo::new(move |_| {
        let is_out = match &*hunt.read() {
            Hunt::Missing => true,
            Hunt::Found(found) => found.error.is_some(),
            _ => false,
        };
        is_out.then(|| aim(no, Act::Retry))
    });
    let retry = Callback::new(move |_| turn.update(|turn| *turn += 1));
    let back = Memo::new(move |_| Some(aim(no, Act::Back)));
    let none = Signal::stored(None);
    let submit = move |event: ev::SubmitEvent| {
        event.prevent_default();
        // Fecha o teclado, que cobre as cartas.
        super::steady::focus_title();
    };
    view! {
        <div class="scan-question">
            {whose(desk, Some(no))}
            <h2 class="scan-title" tabindex="-1" aria-describedby="scan-whose">
                "Que carta é?"
            </h2>
            <form class="scan-hunt" on:submit=submit>
                <input
                    class="field"
                    type="text"
                    inputmode="search"
                    enterkeyhint="search"
                    placeholder="Nome da carta"
                    aria-label="Nome da carta"
                    autocomplete="off"
                    autocapitalize="off"
                    spellcheck="false"
                    prop:value=typed
                    on:input:target=move |event| typed.set(event.target().value())
                />
            </form>
            <p role="status">{move || told(&hunt.read())}</p>
            {rows}
            <div class="scan-acts">
                {steady("button outline", back, none, desk.run(), "Voltar".into_any())}
                {steady("button outline", again, none, retry, "Tentar de novo".into_any())}
            </div>
        </div>
    }
    .into_any()
}
