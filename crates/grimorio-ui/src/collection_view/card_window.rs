//! A janela que muda o que as cartas são. O que ela mostra vem no pedaço de mudar a coleção: aqui
//! fica só o que abre, espera e põe na fila.

use grimorio_core::collection::CollectionCard;
use leptos::prelude::*;

use super::{
    Screen,
    act::{Target, leave_picking, renew, what},
    card_work::{CardWork, Kind},
};
use crate::{
    deck_code::{Code, EditCode},
    dialogs::Placement,
    modal::Modal,
    part_window::PartWindow,
};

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
        let is_new = false;
        screen.target.set(Target { cards, is_new });
        self.kind.set(None);
        self.modal.open();
    }

    pub(super) fn is_open(self) -> bool {
        self.modal.is_open()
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
            can: Signal::derive(move || edits.is_free()),
            renew: Callback::new(move |()| renew(screen, modal)),
            push: Callback::new(move |(change, name, words, was)| {
                modal.close_then(move || {
                    leave_picking(screen, move || edits.push(change, name, words, was));
                });
            }),
        }
    }
}

pub(super) fn card_window(screen: Screen) -> AnyView {
    let window = screen.editing();
    let code = EditCode::new();
    let body = RwSignal::new(None::<ViewFn>);
    Effect::new(move || {
        if let Code::Ready(view) = code.get() {
            body.set(Some(ViewFn::from(move || {
                (view.cards)(window.work(screen))
            })));
        }
    });
    let title = Signal::derive(move || format!("Editar {}", what(&screen.target.read().cards)));
    view! {
        <PartWindow
            modal=window.modal
            title
            what="esta janela"
            placement=Placement::Sheet
            error=Signal::derive(move || code.error())
            load=Callback::new(move |()| code.load())
            body
        />
    }
    .into_any()
}
