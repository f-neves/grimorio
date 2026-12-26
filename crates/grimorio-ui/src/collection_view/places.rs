//! A janela que muda os locais: o nome, o menu, a ordem e a exclusão. O que ela mostra vem no
//! pedaço de mudar a coleção, pedido no primeiro toque: aqui fica só o que abre, espera e devolve
//! o foco.

use grimorio_core::collection::{Location, LocationId, Shelves};
use leptos::{prelude::*, wasm_bindgen::JsCast, web_sys};

use super::{
    Found,
    change::push_errand,
    place_work::{Task, Work},
    ready,
};
use crate::{
    deck_code::{Code, EditCode},
    dialogs::Placement,
    icons,
    modal::Modal,
    part_window::PartWindow,
    parts::Icon,
};

#[derive(Clone, Copy)]
pub(super) struct PlaceWindow {
    shelves: RwSignal<Found<Shelves>>,
    modal: Modal,
    task: RwSignal<Task>,
    /// O que acabou de nascer, para o foco ir a ele.
    born: StoredValue<Option<LocationId>>,
    /// O que fazer com o que nasce, em vez de ir a ele.
    then: StoredValue<Option<Callback<Location>>>,
}

impl PlaceWindow {
    pub(super) fn new(shelves: RwSignal<Found<Shelves>>) -> Self {
        Self {
            shelves,
            modal: Modal::new(),
            task: RwSignal::new(Task::Create),
            born: StoredValue::new(None),
            then: StoredValue::new(None),
        }
    }

    fn open(self, task: Task) {
        // A que já está aberta continua a do primeiro toque.
        if !untrack(|| self.modal.is_open()) {
            self.task.set(task);
            self.modal.open();
        }
    }

    /// Cria um local para mover cartas a ele.
    pub(super) fn create_and(self, then: Callback<Location>) {
        self.then.set_value(Some(then));
        self.open(Task::Create);
    }

    /// O nome do local, se ele ainda existe.
    fn name(self, id: &LocationId) -> Option<String> {
        let shelves = self.shelves.read();
        let mut locations = ready(&shelves)?.locations.iter();
        let found = locations.find(|location| location.id == *id);
        found.map(|location| location.name.clone())
    }

    fn work(self) -> Work {
        let Self {
            shelves,
            modal,
            task,
            born,
            then,
        } = self;
        let done =
            Callback::new(
                move |location: Option<Location>| match (location, then.get_value()) {
                    (Some(location), Some(then)) => modal.close_then(move || then.run(location)),
                    (location, _) => {
                        born.set_value(location.map(|location| location.id));
                        modal.close();
                    }
                },
            );
        Work {
            shelves,
            task,
            modal,
            create: if then.with_value(Option::is_some) {
                "Criar e mover"
            } else {
                "Criar"
            },
            push: push_errand,
            done,
        }
    }

    /// Fechada a janela, o foco vai ao local novo. Senão ele já voltou ao botão, a não ser que os
    /// blocos se tenham desenhado de novo.
    fn return_focus(self) {
        let born = self.born.try_update_value(Option::take).flatten();
        let asked = self.task.read_untracked().of().cloned();
        request_animation_frame(move || {
            if let Some(id) = born {
                focus(&format!("[data-key=\"{}\"] a", id.0));
                return;
            }
            let active = document().active_element();
            if active.is_some_and(|active| active.tag_name() != "BODY") {
                return;
            }
            let button = asked.map(|id| format!("[data-key=\"{}\"] button", id.0));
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

pub(super) fn place_window(window: PlaceWindow) -> AnyView {
    let PlaceWindow { modal, task, .. } = window;
    let code = EditCode::new();
    let body = RwSignal::new(None::<ViewFn>);
    Effect::new(move || {
        if let Code::Ready(view) = code.get() {
            body.set(Some(ViewFn::from(move || (view.places)(window.work()))));
        }
    });
    // O local saiu enquanto o pedaço vinha: não há o que mudar.
    Effect::new(move || {
        let task = task.read();
        let is_gone = task.of().is_some_and(|id| window.name(id).is_none());
        if is_gone && modal.is_open() && body.read_untracked().is_none() {
            modal.close();
        }
    });
    modal.on_closed(move || window.return_focus());
    let title = Signal::derive(move || match &*task.read() {
        Task::Create => "Novo local".to_owned(),
        Task::Menu(id) => window.name(id).unwrap_or_default(),
        Task::Rename(_) => "Renomear local".to_owned(),
        Task::Order(_) => "Ordenar locais".to_owned(),
        Task::Delete(_) => "Excluir local".to_owned(),
    });
    view! {
        <PartWindow
            modal
            title
            what="esta janela"
            placement=Placement::Center
            error=Signal::derive(move || code.error())
            load=Callback::new(move |()| code.load())
            body
        />
    }
    .into_any()
}

/// O "+" da tela dos locais.
pub(super) fn create_button(window: PlaceWindow) -> AnyView {
    let has_shelves = Memo::new(move |_| ready(&window.shelves.read()).is_some());
    let button = move || {
        has_shelves.get().then(|| {
            view! {
                <button
                    type="button"
                    class="fab"
                    aria-label="Novo local"
                    on:click=move |_| window.open(Task::Create)
                >
                    <Icon path=icons::PLUS/>
                </button>
            }
        })
    };
    button.into_any()
}

/// O botão do bloco de um local.
pub(super) fn menu_button(window: PlaceWindow, location: &Location) -> AnyView {
    let id = location.id.clone();
    view! {
        <button
            type="button"
            class="icon-button deck-menu"
            aria-label=format!("Menu de {}", location.name)
            on:click=move |_| window.open(Task::Menu(id.clone()))
        >
            <Icon path=icons::DOTS/>
        </button>
    }
    .into_any()
}
