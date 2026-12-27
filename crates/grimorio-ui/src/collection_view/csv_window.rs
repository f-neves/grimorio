//! A janela de importar um arquivo. O que ela mostra vem no pedaço de "Trazer meus dados", e a
//! busca das edições, no do deck: aqui fica só o que espera.

use leptos::prelude::*;

use super::{
    change::{Edits, push_errand},
    csv_work::CsvWork,
};
use crate::{
    deck_code::{Changes, Code, CsvCode, DeckCode},
    modal::Modal,
    part_window::PartWindow,
};

pub(super) fn csv_window(edits: Edits, changes: Changes, modal: Modal) -> AnyView {
    let code = CsvCode::new();
    let deck = expect_context::<DeckCode>();
    let body = RwSignal::new(None::<ViewFn>);
    let is_asked = RwSignal::new(false);
    let has_search = move || matches!(deck.get(), Code::Ready(_));
    Effect::new(move || {
        if is_asked.get() && has_search() {
            untrack(|| code.load());
        }
    });
    let load = move |()| {
        is_asked.set(true);
        deck.load();
        // O que falhou se pede de novo.
        if untrack(has_search) {
            code.load();
        }
    };
    // Fora da janela: o que se leu do arquivo continua aqui quando ela fecha.
    let rest = move || match code.get() {
        Code::Ready((view, stores)) => Some(view(CsvWork {
            modal,
            body,
            edits,
            changes,
            push: push_errand,
            stores,
        })),
        _ => None,
    };
    view! {
        <PartWindow
            modal
            title="Importar arquivo".to_owned()
            what="esta janela"
            error=Signal::derive(move || code.error().or_else(|| deck.error()))
            load=Callback::new(load)
            body
        />
        {rest}
    }
    .into_any()
}
