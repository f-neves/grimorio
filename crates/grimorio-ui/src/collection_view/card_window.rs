//! A janela que muda o que as cartas são. O que ela mostra vem no pedaço de mudar a coleção: aqui
//! fica só o que abre, espera e põe na fila.

use grimorio_core::collection::{CollectionCard, LocationId};
use leptos::prelude::*;

use super::{
    Screen,
    act::{leave_picking, opens_window, what},
    card_work::{CardWork, Kind},
};
use crate::{deck_code::EditView, dialogs::Placement, modal::Modal, part_window::edit_window};

#[derive(Clone, Copy)]
pub(super) struct CardWindow {
    modal: Modal,
    /// O que se muda. `None` no menu.
    kind: RwSignal<Option<Kind>>,
}

impl CardWindow {
    pub(super) fn new() -> Self {
        Self {
            modal: Modal::new(),
            kind: RwSignal::new(None),
        }
    }

    pub(super) fn open(self, screen: Screen, cards: Vec<CollectionCard>) {
        // A que já está aberta continua a do primeiro toque.
        if untrack(|| self.modal.is_open()) {
            return;
        }
        screen.target.set(cards);
        screen.places().void.set(None);
        self.kind.set(None);
        opens_window();
        self.modal.open();
    }

    pub(super) fn is_open(self) -> bool {
        self.modal.is_open()
    }

    pub(super) fn close(self) {
        self.modal.close();
    }

    fn work(self, screen: Screen) -> CardWork {
        let Self { modal, kind } = self;
        let edits = screen.edits();
        CardWork {
            target: screen.target,
            kind,
            modal,
            read: screen.read,
            labels: screen.labels,
            place: Callback::new(move |place: Option<LocationId>| {
                screen.place_name(place.as_ref())
            }),
            can: Signal::derive(move || edits.is_free()),
            push: Callback::new(move |(change, name, words, was)| {
                let void = screen.places().void;
                modal.close_then(move || {
                    if void.with_untracked(Option::is_some) {
                        return;
                    }
                    leave_picking(screen, move || edits.push(change, name, words, was));
                });
            }),
        }
    }
}

pub(super) fn card_window(screen: Screen) -> AnyView {
    let window = screen.editing();
    let title = Signal::derive(move || format!("Editar {}", what(&screen.target.read())));
    let draw = Callback::new(move |view: EditView| (view.cards)(window.work(screen)));
    edit_window(
        window.modal,
        title,
        Placement::Sheet,
        "esta janela",
        None,
        Some(screen.may_change()),
        draw,
    )
    .0
}
