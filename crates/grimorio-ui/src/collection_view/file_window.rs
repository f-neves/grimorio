//! O botão e a janela de exportar a coleção. O que ela mostra vem no pedaço de mudar a
//! coleção: aqui fica só o que abre e espera.

use grimorio_core::collection::Place;
use leptos::prelude::*;

use super::{Store, act::opens_window, change::Edits, file_work::FileWork};
use crate::{
    deck_code::{Changes, EditView},
    dialogs::Placement,
    icons,
    modal::Modal,
    part_window::edit_window,
    parts::Icon,
};

/// O do cabeçalho.
pub(super) fn export_button(modal: Modal, can: Signal<bool>) -> AnyView {
    let open = move |_| {
        // A que já está aberta continua a do primeiro toque.
        if can.get_untracked() && !Modal::any_open() {
            opens_window();
            modal.open();
        }
    };
    view! {
        <button
            type="button"
            class="icon-button"
            aria-label="Exportar"
            aria-disabled=move || (!can.get()).to_string()
            on:click=open
        >
            <Icon path=icons::DOWNLOAD/>
        </button>
    }
    .into_any()
}

/// `place` é o que ela começa a exportar.
pub(super) fn file_window(
    edits: Edits,
    store: Store,
    changes: Changes,
    modal: Modal,
    place: Place,
) -> AnyView {
    let draw = Callback::new(move |view: EditView| {
        (view.files)(FileWork {
            modal,
            edits,
            store,
            changes,
            place: place.clone(),
        })
    });
    let title = Signal::stored("Exportar".to_owned());
    edit_window(
        modal,
        title,
        Placement::Center,
        "esta janela",
        None,
        None,
        draw,
    )
    .0
}
