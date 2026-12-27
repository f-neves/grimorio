//! A janela de importar um arquivo. Na tela fica só o que a abre: o que ela espera vem no pedaço de
//! mudar a coleção, e o que ela mostra, no de "Trazer meus dados".

use leptos::prelude::*;

use super::{
    card_work::card_work,
    change::{Edits, is_saving, push_errand},
    csv_work::CsvWork,
};
use crate::{
    deck_code::{Changes, Code, CsvCode, DeckCode, EditView},
    dialogs::Placement,
    modal::Modal,
    part_window::{edit_window, waiting},
};

/// O que o pedaço precisa da tela.
#[derive(Clone)]
pub(crate) struct ImportWork {
    modal: Modal,
    edits: Edits,
    changes: Changes,
    /// O que se leu do arquivo vive com a tela, e não com a janela, que fecha e abre.
    owner: Owner,
    /// O que a janela mostra, depois de aberta uma vez.
    inside: StoredValue<Option<ViewFn>>,
    /// O que fica fora dela.
    outside: RwSignal<Option<ViewFn>>,
}

pub(super) fn csv_window(edits: Edits, changes: Changes, modal: Modal) -> [AnyView; 2] {
    let outside = RwSignal::new(None::<ViewFn>);
    let work = ImportWork {
        modal,
        edits,
        changes,
        owner: Owner::current().unwrap_or_default(),
        inside: StoredValue::new(None),
        outside,
    };
    let draw = Callback::new(move |view: EditView| (view.import)(&work));
    let title = Signal::stored("Importar arquivo".to_owned());
    let window = edit_window(
        modal,
        title,
        Placement::Full,
        "esta janela",
        None,
        None,
        draw,
    )
    .0;
    let outside = move || outside.get().map(|view| view.run());
    [window, outside.into_any()]
}

pub(crate) fn import_work(work: &ImportWork) -> AnyView {
    if let Some(inside) = work.inside.get_value() {
        return inside.run();
    }
    let inside = work.owner.with(|| start(work));
    work.inside.set_value(Some(inside.clone()));
    inside.run()
}

/// Pede o pedaço, e a busca das edições, que está no do deck.
fn start(work: &ImportWork) -> ViewFn {
    let ImportWork {
        modal,
        edits,
        changes,
        outside,
        ..
    } = *work;
    let code = CsvCode::new();
    let deck = expect_context::<DeckCode>();
    let body = RwSignal::new(None::<ViewFn>);
    let has_search = move || matches!(deck.get(), Code::Ready(_));
    Effect::new(move || {
        if has_search() {
            untrack(|| code.load());
        }
    });
    let load = move |()| {
        deck.load();
        // O que falhou se pede de novo.
        if untrack(has_search) {
            code.load();
        }
    };
    let work = move || {
        let Code::Ready((view, stores)) = code.get() else {
            return ().into_any();
        };
        view(CsvWork {
            modal,
            body,
            edits,
            changes,
            push: push_errand,
            cards: card_work,
            stores,
        })
    };
    let work = move || view! { {work} };
    outside.set(Some(work.into()));
    let error = move || code.error().or_else(|| deck.error());
    let error = Signal::derive(error);
    waiting(
        modal,
        Placement::Full,
        "esta janela",
        error,
        Callback::new(load),
        body,
        Some(Signal::derive(is_saving)),
    )
}
