//! A janela cujo conteúdo vem num pedaço à parte, pedido na primeira vez que ela abre. Se
//! ele não chega, a tela de trás continua como estava.

#![expect(unreachable_pub, reason = "a macro component troca pub(crate) por pub")]

use grimorio_core::storage::StoreError;
use leptos::{ev, prelude::*};

#[cfg(any(feature = "scan", debug_assertions))]
use crate::deck_code::ScanCode;
use crate::{
    DialogNotices, Notices,
    add_card::focus_on,
    deck_code::{Code, CodeError, DeckCode, EditCode, EditView},
    dialogs::{Dialog, Placement},
    modal::Modal,
    open_deck::OpenDecks,
    parts::{Button, ButtonKind, ErrorState, Loading},
};

/// Um pedaço do código não chegou.
#[component]
pub(crate) fn MissingCode(
    error: CodeError,
    /// O que não abriu.
    what: &'static str,
    #[prop(into)] on_retry: Callback<()>,
) -> impl IntoView {
    let Notices {
        access, waiting, ..
    } = expect_context();
    match error {
        CodeError::Outdated => {
            let is_saving = is_saving();
            // O banco que não responde não pode prender a pessoa aqui.
            let is_stopped = Signal::derive(move || is_saving.get() && !waiting.has_late_write());
            let wait = move || {
                is_saving.get().then(|| {
                    if is_stopped.get() {
                        "Falta gravar uma mudança. Espere um instante para recarregar."
                    } else {
                        "O banco deste aparelho está demorando. Recarregar agora perde as últimas mudanças."
                    }
                })
            };
            let reload = || {
                let _ = window().location().reload();
            };
            view! {
                <ErrorState
                    title=format!("Recarregue para abrir {what}")
                    text=access.explain(&StoreError::OutdatedPage)
                />
                <Button disabled=is_stopped on_click=reload>
                    "Recarregar"
                </Button>
                <p class="state-text" role="status">
                    {wait}
                </p>
            }
            .into_any()
        }
        CodeError::Unreached => view! {
            <ErrorState
                title=format!("Não consegui abrir {what}")
                text=access.advice.unreached
                on_retry
            />
        }
        .into_any(),
    }
}

/// Falta gravar algo, dos decks, da coleção ou da leva? Recarregar agora o perderia. Vale em toda
/// tela: a mudança pode ter sido pedida em outra.
fn is_saving() -> Signal<bool> {
    let decks = expect_context::<OpenDecks>();
    let Notices { waiting, .. } = expect_context();
    #[cfg(any(feature = "scan", debug_assertions))]
    let batch = use_context::<ScanCode>().map(|code| code.batch);
    Signal::derive(move || {
        #[cfg(any(feature = "scan", debug_assertions))]
        if batch.is_some_and(|batch| batch.read().is_writing()) {
            return true;
        }
        decks.is_writing() || waiting.is_collection_saving()
    })
}

#[component]
pub(crate) fn PartWindow(
    modal: Modal,
    #[prop(into)] title: Signal<String>,
    /// Onde aparece.
    #[prop(default = Placement::Full)]
    placement: Placement,
    /// O que não abriu, se o pedaço não vier.
    what: &'static str,
    /// Por que ele não veio. `None` também enquanto está a caminho.
    error: Signal<Option<CodeError>>,
    /// Pede o pedaço, se ele não veio nem está a caminho.
    load: Callback<()>,
    /// O conteúdo, que quem está no pedaço preenche.
    body: RwSignal<Option<ViewFn>>,
) -> impl IntoView {
    let inside = waiting(modal, placement, what, error, load, body);
    view! {
        <Dialog modal title placement>
            {
                let inside = inside.clone();
                move || inside.run()
            }
        </Dialog>
    }
}

/// O que a janela mostra: a espera e, quando o pedaço chega, o conteúdo.
pub(crate) fn waiting(
    modal: Modal,
    placement: Placement,
    what: &'static str,
    error: Signal<Option<CodeError>>,
    load: Callback<()>,
    body: RwSignal<Option<ViewFn>>,
) -> ViewFn {
    Effect::new(move || {
        if modal.is_open() {
            untrack(|| load.run(()));
        }
    });
    // Quem esperava tinha o foco na espera, que sai quando o conteúdo entra.
    Effect::new(move || {
        if body.read().is_some() && modal.is_open() {
            request_animation_frame(move || modal.keep_focus());
        }
    });
    keep_old_key_out(modal, body);
    // O botão tocado some, e o foco iria com ele.
    let retry = move |()| {
        focus_on(".part-wait");
        load.run(());
    };
    let wait = move || match error.get() {
        Some(error) => view! { <MissingCode error what on_retry=retry/> }.into_any(),
        None => view! { <Loading/> }.into_any(),
    };
    let inside = move || match body.get() {
        Some(body) => body.run(),
        None => view! {
            <div class="part-wait" tabindex="-1" autofocus>
                {wait}
            </div>
            // As outras já os têm.
            {(placement == Placement::Full).then(|| view! { <DialogNotices/> })}
            <div class="dialog-buttons">
                <Button kind=ButtonKind::Ghost on_click=move || modal.close()>
                    "Cancelar"
                </Button>
            </div>
        }
        .into_any(),
    };
    inside.into()
}

/// O Enter que já vinha apertado, o que abriu a janela, não vale no conteúdo que chega: a
/// repetição dele cairia no botão que recebe o foco.
fn keep_old_key_out(modal: Modal, body: RwSignal<Option<ViewFn>>) {
    let is_from_inside = StoredValue::new(false);
    let on_key = window_event_listener(ev::keydown, move |event| {
        if event.key() != "Enter" {
            return;
        }
        let is_top = modal.is_top();
        if !event.repeat() {
            is_from_inside.set_value(is_top && body.read_untracked().is_some());
        } else if is_top && !is_from_inside.get_value() {
            event.prevent_default();
        }
    });
    on_cleanup(move || on_key.remove());
}

/// A janela cujo conteúdo vem no pedaço de mudar a coleção, e o que ela já desenha. São várias,
/// e o que espera o pedaço é um código só. `deck` é o da busca de cartas, para a que precisa dele.
/// `early` pede o pedaço antes de ela abrir: se ele não vem, quem abre a janela o pede de novo.
pub(crate) fn edit_window(
    modal: Modal,
    title: Signal<String>,
    placement: Placement,
    what: &'static str,
    deck: Option<DeckCode>,
    early: Option<Signal<bool>>,
    draw: Callback<EditView, AnyView>,
) -> (AnyView, RwSignal<Option<ViewFn>>) {
    let code = EditCode::new();
    let body = RwSignal::new(None::<ViewFn>);
    Effect::new(move || {
        let has_deck = deck.is_none_or(|deck| matches!(deck.get(), Code::Ready(_)));
        if let Code::Ready(view) = code.get()
            && has_deck
        {
            body.set(Some(ViewFn::from(move || draw.run(view))));
        }
    });
    if let Some(early) = early {
        Effect::new(move || {
            if early.get() {
                untrack(|| code.load());
            }
        });
    }
    let error = move || code.error().or_else(|| deck.and_then(DeckCode::error));
    let load = move |()| {
        code.load();
        if let Some(deck) = deck {
            deck.load();
        }
    };
    let window = view! {
        <PartWindow
            modal
            title
            placement
            what
            error=Signal::derive(error)
            load=Callback::new(load)
            body
        />
    };
    (window.into_any(), body)
}
