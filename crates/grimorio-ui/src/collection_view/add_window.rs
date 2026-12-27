//! O "+" da coleção e a janela de pôr uma carta. O que ela mostra vem no pedaço de mudar a
//! coleção, e a busca de cartas no do deck: aqui fica só o que abre e espera.

use grimorio_core::collection::LocationId;
use leptos::prelude::*;

use super::{
    act::{opens_window, undo_bar},
    add_work::AddWork,
    change::Edits,
    places::{PlaceWindow, say_lost},
};
use crate::{
    Notices,
    deck_code::{DeckCode, EditView},
    dialogs::Placement,
    icons,
    modal::Modal,
    part_window::edit_window,
    parts::Icon,
};

/// O "+", com a barra do desfazer embaixo dele. Ela tem o lugar guardado: o que aparece com a
/// resposta do banco não cai debaixo do dedo.
pub(super) fn dock(
    edits: Edits,
    label: &'static str,
    can_add: Signal<bool>,
    window: Modal,
) -> AnyView {
    let open = move |_| {
        // A que já está aberta continua a do primeiro toque.
        if Modal::any_open() {
            return;
        }
        // O toque que sobra cairia na janela, ou fora dela, e a fecharia.
        opens_window();
        window.open();
    };
    let button = move || {
        can_add.get().then(|| {
            view! {
                <button type="button" class="fab" aria-label=label on:click=open>
                    <Icon path=icons::PLUS/>
                </button>
            }
        })
    };
    view! { <div class="dock">{button} {undo_bar(edits)}</div> }.into_any()
}

/// O banco saiu e voltou com a janela aberta: ela fecha, com a escolha que estiver por cima, e a
/// página diz. O sinal vale até ela fechar.
fn watch_lost(modal: Modal, choice: Modal, places: PlaceWindow) -> RwSignal<bool> {
    let failure = expect_context::<Notices>().failure;
    let is_lost = RwSignal::new(false);
    places.on_lost(move || {
        if modal.is_open() && !is_lost.get() {
            is_lost.set(true);
            say_lost(failure, String::new());
        }
    });
    Effect::new(move || {
        let is_choosing = choice.is_open();
        if !modal.is_open() {
            is_lost.set(false);
        } else if is_lost.get() {
            // Só a de cima fecha. A outra, quando esta se for.
            let top = if is_choosing { choice } else { modal };
            top.close();
        }
    });
    is_lost
}

/// `place` é o local em que a janela começa.
pub(super) fn add_window(
    edits: Edits,
    modal: Modal,
    place: Option<LocationId>,
    places: PlaceWindow,
) -> AnyView {
    let choice = Modal::new();
    let is_lost = watch_lost(modal, choice, places);
    let deck = expect_context::<DeckCode>();
    let draw = Callback::new(move |view: EditView| {
        (view.add)(AddWork {
            modal,
            choice,
            is_lost,
            deck,
            edits,
            place: place.clone(),
        })
    });
    let title = Signal::stored("Adicionar carta".to_owned());
    let what = "a busca de cartas";
    edit_window(modal, title, Placement::Full, what, Some(deck), None, draw).0
}
