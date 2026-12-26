//! O botão e a janela de exportar a coleção. O que ela mostra vem no pedaço dos arquivos: aqui fica
//! só o que abre e espera.

use grimorio_core::collection::Place;
use leptos::prelude::*;

use super::{Store, act::opens_window, change::Edits, file_work::FileWork};
use crate::{
    deck_code::{Changes, Code, FileCode},
    dialogs::Placement,
    icons,
    modal::Modal,
    part_window::PartWindow,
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
    let code = FileCode::new();
    let body = RwSignal::new(None::<ViewFn>);
    Effect::new(move || {
        if let Code::Ready(view) = code.get() {
            let place = place.clone();
            body.set(Some(ViewFn::from(move || {
                view(FileWork {
                    modal,
                    edits,
                    store,
                    changes,
                    place: place.clone(),
                })
            })));
        }
    });
    view! {
        <PartWindow
            modal
            title=Signal::stored("Exportar".to_owned())
            placement=Placement::Center
            what="esta janela"
            error=Signal::derive(move || code.error())
            load=Callback::new(move |()| code.load())
            body
        />
    }
    .into_any()
}
