//! A janela do nome de um local. O campo vem no pedaço de mudar a coleção, pedido no primeiro
//! toque: aqui fica só o que abre, espera e devolve o foco.

use grimorio_core::collection::{Location, LocationId, Shelves};
use leptos::{prelude::*, wasm_bindgen::JsCast, web_sys};

use super::{Found, change::push_errand, place_name::Naming, ready};
use crate::{
    deck_code::{Code, EditCode},
    dialogs::Placement,
    icons,
    modal::Modal,
    part_window::PartWindow,
    parts::Icon,
};

#[derive(Clone, Copy)]
pub(super) struct NameWindow {
    shelves: RwSignal<Found<Shelves>>,
    modal: Modal,
    /// `None` num local novo.
    renamed: RwSignal<Option<LocationId>>,
    /// O que acabou de nascer, para o foco ir a ele.
    born: StoredValue<Option<LocationId>>,
}

impl NameWindow {
    pub(super) fn new(shelves: RwSignal<Found<Shelves>>) -> Self {
        Self {
            shelves,
            modal: Modal::new(),
            renamed: RwSignal::new(None),
            born: StoredValue::new(None),
        }
    }

    fn open(self, id: Option<LocationId>) {
        // A que já está aberta continua a do primeiro toque.
        if !untrack(|| self.modal.is_open()) {
            self.renamed.set(id);
            self.modal.open();
        }
    }

    /// O local que se renomeia.
    fn target(self) -> Option<Location> {
        let id = self.renamed.get()?;
        let shelves = self.shelves.read();
        let mut locations = ready(&shelves)?.locations.iter();
        locations.find(|location| location.id == id).cloned()
    }

    /// O local que se ia renomear já não existe?
    fn is_gone(self) -> bool {
        self.renamed.read().is_some() && self.target().is_none()
    }

    fn naming(self) -> Option<Naming> {
        let Self {
            shelves,
            modal,
            renamed,
            born,
        } = self;
        if untrack(|| self.is_gone()) {
            return None;
        }
        let is_new = renamed.with_untracked(Option::is_none);
        let done = Callback::new(move |location: Location| {
            if is_new {
                born.set_value(Some(location.id));
            }
            modal.close();
        });
        Some(Naming {
            shelves,
            renamed: untrack(|| self.target()),
            modal,
            push: push_errand,
            done,
        })
    }

    /// Fechada a janela, o foco vai ao local novo. Senão ele já voltou ao botão, a não ser que os
    /// blocos se tenham desenhado de novo.
    fn return_focus(self) {
        let born = self.born.try_update_value(Option::take).flatten();
        let renamed = self.renamed.get_untracked();
        request_animation_frame(move || {
            if let Some(id) = born {
                focus(&format!("[data-key=\"{}\"] a", id.0));
                return;
            }
            let active = document().active_element();
            if active.is_some_and(|active| active.tag_name() != "BODY") {
                return;
            }
            let button = renamed.map(|id| format!("[data-key=\"{}\"] button", id.0));
            if !button.is_some_and(|button| focus(&button)) {
                focus(".fab");
            }
        });
    }
}

/// Leva o foco ao que `selector` acha, e diz se achou.
fn focus(selector: &str) -> bool {
    let found = document().query_selector(selector).ok().flatten();
    let found = found.and_then(|found| found.dyn_into::<web_sys::HtmlElement>().ok());
    found.is_some_and(|found| found.focus().is_ok())
}

/// O "+", e a janela.
pub(super) fn name_window(window: NameWindow) -> AnyView {
    let NameWindow {
        shelves,
        modal,
        renamed,
        ..
    } = window;
    let code = EditCode::new();
    let body = RwSignal::new(None::<ViewFn>);
    Effect::new(move || {
        if let Code::Ready(view) = code.get() {
            let form = move || window.naming().map(view);
            body.set(Some(ViewFn::from(form)));
        }
    });
    // O local saiu enquanto o pedaço vinha: não há o que renomear.
    Effect::new(move || {
        let is_gone = window.is_gone();
        if is_gone && modal.is_open() && body.read_untracked().is_none() {
            modal.close();
        }
    });
    modal.on_closed(move || window.return_focus());
    let has_shelves = Memo::new(move |_| ready(&shelves.read()).is_some());
    let button = move || {
        has_shelves.get().then(|| {
            view! {
                <button
                    type="button"
                    class="fab"
                    aria-label="Novo local"
                    on:click=move |_| window.open(None)
                >
                    <Icon path=icons::PLUS/>
                </button>
            }
        })
    };
    let title = Signal::derive(move || {
        let is_new = renamed.read().is_none();
        if is_new {
            "Novo local"
        } else {
            "Renomear local"
        }
        .to_owned()
    });
    view! {
        {button}
        <PartWindow
            modal
            title
            what="a janela do nome"
            placement=Placement::Center
            error=Signal::derive(move || code.error())
            load=Callback::new(move |()| code.load())
            body
        />
    }
    .into_any()
}

/// O botão do bloco de um local.
pub(super) fn rename_button(window: NameWindow, location: &Location) -> AnyView {
    let id = location.id.clone();
    view! {
        <button
            type="button"
            class="icon-button deck-menu"
            aria-label=format!("Renomear {}", location.name)
            on:click=move |_| window.open(Some(id.clone()))
        >
            <Icon path=icons::PENCIL/>
        </button>
    }
    .into_any()
}
