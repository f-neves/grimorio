//! As janelas comuns: a caixa, o menu de ações, digitar um valor e confirmar.
//!
//! São `<dialog>` abertos como modais: o navegador prende o foco na janela, deixa o
//! resto da página inerte e devolve o foco a quem abriu.

use leptos::{ev, html, prelude::*, web_sys};

use crate::{
    modal::Modal,
    parts::{Button, ButtonKind, Icon, OrnamentRule},
};

/// Onde a janela aparece.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Placement {
    /// No meio da tela.
    #[default]
    Center,
    /// Sobe de baixo no celular e fica no meio a partir de 768 px.
    Sheet,
}

/// O evento é da própria janela, e não de algo dentro dela.
fn is_own(event: &web_sys::Event) -> bool {
    event.target() == event.current_target()
}

/// A caixa de toda janela. Fecha com Esc, com o voltar e com o toque fora dela.
#[component]
pub fn Dialog(
    /// Quem abre e fecha.
    modal: Modal,
    /// Título, também o nome lido pelo leitor de tela.
    #[prop(into)]
    title: Signal<String>,
    /// Onde aparece.
    #[prop(optional)]
    placement: Placement,
    /// O conteúdo.
    children: Children,
) -> impl IntoView {
    let node = NodeRef::<html::Dialog>::new();
    Effect::new(move || {
        let open = modal.is_open();
        if let Some(dialog) = node.get().filter(|dialog| dialog.open() != open) {
            if open {
                // Só falha se o elemento estiver fora da página.
                let _ = dialog.show_modal();
            } else {
                dialog.close();
            }
        }
    });

    // Selecionar texto e soltar o botão fora da janela não é um toque fora.
    let pressed_outside = StoredValue::new(false);
    let on_click = move |event: ev::MouseEvent| {
        if is_own(&event) && pressed_outside.get_value() {
            modal.close();
        }
    };
    let on_cancel = move |event: ev::Event| {
        if is_own(&event) {
            event.prevent_default();
            modal.close();
        }
    };
    // O navegador pode fechar por conta própria, sem o `cancel` poder impedir.
    let on_close = move |event: ev::Event| {
        if is_own(&event) {
            modal.close();
        }
    };
    let sheet = placement == Placement::Sheet;

    view! {
        <dialog
            node_ref=node
            class="dialog"
            class:sheet=sheet
            aria-label=move || title.get()
            on:pointerdown=move |event| pressed_outside.set_value(is_own(&event))
            on:click=on_click
            on:cancel=on_cancel
            on:close=on_close
        >
            <div class="dialog-body">
                {sheet.then(|| view! { <div class="sheet-handle"></div> })}
                <h2 class="dialog-title">{move || title.get()}</h2>
                {children()}
            </div>
        </dialog>
    }
}

/// Uma linha do menu de ações.
#[derive(Clone, Debug)]
pub struct Action {
    /// O que está escrito.
    pub label: String,
    /// Desenho do ícone, o `d` de um `path` numa caixa de 24 por 24.
    pub icon: Option<&'static str>,
    /// Apaga algo: aparece na cor de perigo.
    pub destructive: bool,
    /// Roda depois que o menu fecha.
    pub run: Callback<()>,
}

/// Menu de ações.
#[component]
pub fn ActionMenu(
    /// Quem abre e fecha.
    modal: Modal,
    /// Título.
    #[prop(into)]
    title: Signal<String>,
    /// As ações, na ordem.
    #[prop(into)]
    actions: Signal<Vec<Action>>,
) -> impl IntoView {
    let rows = move || {
        let row = |action: Action| {
            let run = action.run;
            view! {
                <button
                    type="button"
                    class="action"
                    class:destructive=action.destructive
                    on:click=move |_| modal.close_then(move || run.run(()))
                >
                    {action.icon.map(|path| view! { <Icon path/> })}
                    <span>{action.label}</span>
                </button>
            }
        };
        actions.get().into_iter().map(row).collect_view()
    };
    view! {
        <Dialog modal title placement=Placement::Sheet>
            <OrnamentRule/>
            <div class="actions">{rows}</div>
            <Button kind=ButtonKind::Outline on_click=move || modal.close()>
                "Cancelar"
            </Button>
        </Dialog>
    }
}

/// Pede uma confirmação.
#[component]
pub fn ConfirmDialog(
    /// Quem abre e fecha.
    modal: Modal,
    /// A pergunta.
    #[prop(into)]
    title: Signal<String>,
    /// O que vai acontecer.
    #[prop(into)]
    message: Signal<String>,
    /// O que está escrito no botão que confirma.
    #[prop(into)]
    confirm_label: String,
    /// Apaga algo: o botão fica na cor de perigo.
    #[prop(optional)]
    destructive: bool,
    /// Roda depois que a janela fecha.
    #[prop(into)]
    on_confirm: Callback<()>,
) -> impl IntoView {
    let kind = if destructive {
        ButtonKind::Danger
    } else {
        ButtonKind::Primary
    };
    view! {
        <Dialog modal title>
            <p class="dialog-message">{move || message.get()}</p>
            <div class="dialog-buttons">
                <Button kind=ButtonKind::Ghost on_click=move || modal.close()>
                    "Cancelar"
                </Button>
                <Button kind on_click=move || modal.close_then(move || on_confirm.run(()))>
                    {confirm_label}
                </Button>
            </div>
        </Dialog>
    }
}

/// Pede um valor. Só aceita com algo escrito, e entrega sem espaços nas pontas.
#[component]
pub fn PromptDialog(
    /// Quem abre e fecha.
    modal: Modal,
    /// Título.
    #[prop(into)]
    title: Signal<String>,
    /// O que já vem escrito ao abrir.
    #[prop(optional, into)]
    initial: Signal<String>,
    /// Exemplo mostrado com o campo vazio.
    #[prop(optional, into)]
    placeholder: String,
    /// O que está escrito no botão que aceita.
    #[prop(optional, into)]
    confirm_label: Option<String>,
    /// Só número.
    #[prop(optional)]
    numeric: bool,
    /// Recebe o valor depois que a janela fecha.
    #[prop(into)]
    on_confirm: Callback<String>,
) -> impl IntoView {
    let value = RwSignal::new(String::new());
    Effect::new(move || {
        if modal.is_open() {
            value.set(initial.get_untracked());
        }
    });
    let is_blank = move || value.read().trim().is_empty();
    let submit = move |event: ev::SubmitEvent| {
        event.prevent_default();
        if !is_blank() {
            let typed = value.get_untracked().trim().to_owned();
            modal.close_then(move || on_confirm.run(typed));
        }
    };
    view! {
        <Dialog modal title>
            <form on:submit=submit>
                <input
                    class="field"
                    type=if numeric { "number" } else { "text" }
                    placeholder=placeholder
                    aria-label=move || title.get()
                    autofocus
                    prop:value=move || value.get()
                    on:input=move |event| value.set(event_target_value(&event))
                />
                <div class="dialog-buttons">
                    <Button kind=ButtonKind::Ghost on_click=move || modal.close()>
                        "Cancelar"
                    </Button>
                    <button type="submit" class="button primary" disabled=is_blank>
                        {confirm_label.unwrap_or_else(|| "Salvar".to_owned())}
                    </button>
                </div>
            </form>
        </Dialog>
    }
}
