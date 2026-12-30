//! As janelas comuns: a caixa, o menu de ações, digitar um valor e confirmar.
//!
//! São `<dialog>` abertos como modais: o navegador prende o foco na janela, deixa o
//! resto da página inerte e devolve o foco a quem abriu.

use leptos::{ev, html, prelude::*, wasm_bindgen::JsCast, web_sys};
use leptos_router::NavigateOptions;

use crate::{
    DialogNotices,
    modal::{Modal, navigate},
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
    /// Ocupa a tela no celular, por causa do teclado, e fica no meio a partir de 768 px.
    Full,
    /// No meio da tela, com lugar para um título de duas linhas: ele muda com a janela
    /// aberta, e o que está abaixo não pode andar.
    Card,
}

/// O evento é da própria janela, e não de algo dentro dela.
fn is_own(event: &web_sys::Event) -> bool {
    event.target() == event.current_target()
}

/// O endereço de um link do próprio site tocado sem tecla de abrir em outra aba.
fn followed_link(event: &ev::MouseEvent) -> Option<String> {
    let target: web_sys::Element = event.target()?.dyn_into().ok()?;
    let link: web_sys::HtmlAnchorElement = target.closest("a[href]").ok()??.dyn_into().ok()?;
    let modified = event.ctrl_key() || event.meta_key() || event.shift_key() || event.alt_key();
    let is_ours = Some(link.origin()) == window().location().origin().ok();
    (is_ours && !modified && link.target().is_empty() && !link.has_attribute("download"))
        .then(|| link.pathname() + &link.search() + &link.hash())
}

/// A caixa de toda janela. Fecha com Esc, com o voltar e com o toque fora dela. O
/// conteúdo só existe enquanto ela está aberta.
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
    /// Há algo nela que se perderia: o toque fora não a fecha.
    #[prop(optional, into)]
    is_kept: Signal<bool>,
    /// O conteúdo.
    children: ChildrenFn,
) -> impl IntoView {
    move || {
        let children = children.clone();
        modal
            .is_open()
            .then(move || view! { <OpenDialog modal title placement is_kept children/> })
    }
}

#[component]
fn OpenDialog(
    modal: Modal,
    title: Signal<String>,
    placement: Placement,
    is_kept: Signal<bool>,
    children: ChildrenFn,
) -> impl IntoView {
    let node = NodeRef::<html::Dialog>::new();
    Effect::new(move || {
        if let Some(dialog) = node.get() {
            modal.show(dialog);
        }
    });

    // Selecionar texto e soltar o botão fora da janela não é um toque fora.
    let pressed_outside = StoredValue::new(false);
    let on_click = move |event: ev::MouseEvent| {
        if is_own(&event) && pressed_outside.get_value() {
            if !is_kept.get_untracked() {
                modal.close();
            }
        } else if let Some(path) = followed_link(&event) {
            event.prevent_default();
            modal.close_then(move || navigate(&path, NavigateOptions::default()));
        }
    };
    let on_cancel = move |event: ev::Event| {
        if is_own(&event) {
            event.prevent_default();
            modal.close();
        }
    };
    // O navegador pode fechar por conta própria, sem o `cancel` poder impedir. O
    // evento chega com atraso: se a janela já reabriu, é do fechamento anterior.
    let on_close = move |event: ev::Event| {
        let reopened = node.get_untracked().is_some_and(|dialog| dialog.open());
        if is_own(&event) && !reopened {
            // A presa volta: o navegador não a pode fechar.
            if let Some(dialog) = node.get_untracked().filter(|_| modal.is_held()) {
                modal.show(dialog);
            }
            modal.close();
        }
    };
    let sheet = placement == Placement::Sheet;

    view! {
        <dialog
            node_ref=node
            class="dialog"
            class:sheet=sheet
            class:full=placement == Placement::Full
            class:viewer=placement == Placement::Card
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
                // A que ocupa a tela rola: ela os põe onde ficam sempre à vista.
                {(placement != Placement::Full).then(|| view! { <DialogNotices/> })}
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
    /// Por que não dá agora. Vazio quando dá.
    pub why_not: String,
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
            let can = action.why_not.is_empty();
            // O espaço separa as duas partes para o leitor de tela.
            let why_not = if can {
                String::new()
            } else {
                format!(" {}", action.why_not)
            };
            let pick = move |_| {
                if can {
                    modal.close_then(move || run.run(()));
                }
            };
            view! {
                <button
                    type="button"
                    class="action"
                    class:destructive=action.destructive
                    aria-disabled=(!can).then_some("true")
                    on:click=pick
                >
                    {action.icon.map(|path| view! { <Icon path/> })}
                    <span>{action.label} <span class="action-why">{why_not}</span></span>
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
    confirm_label: &'static str,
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
    placeholder: Signal<String>,
    /// O que está escrito no botão que aceita.
    #[prop(default = "Salvar")]
    confirm_label: &'static str,
    /// Recebe o valor depois que a janela fecha.
    #[prop(into)]
    on_confirm: Callback<String>,
) -> impl IntoView {
    view! {
        <Dialog modal title>
            <PromptForm modal title initial placeholder confirm_label on_confirm/>
        </Dialog>
    }
}

#[component]
fn PromptForm(
    modal: Modal,
    title: Signal<String>,
    initial: Signal<String>,
    placeholder: Signal<String>,
    confirm_label: &'static str,
    on_confirm: Callback<String>,
) -> impl IntoView {
    let value = RwSignal::new(initial.get_untracked());
    let is_blank = move || value.read().trim().is_empty();
    let submit = move |event: ev::SubmitEvent| {
        event.prevent_default();
        if !is_blank() {
            let typed = value.get_untracked().trim().to_owned();
            modal.close_then(move || on_confirm.run(typed));
        }
    };
    view! {
        <form on:submit=submit>
            <input
                class="field"
                type="text"
                placeholder=move || placeholder.get()
                aria-label=move || title.get()
                autofocus
                bind:value=value
            />
            <div class="dialog-buttons">
                <Button kind=ButtonKind::Ghost on_click=move || modal.close()>
                    "Cancelar"
                </Button>
                <button type="submit" class="button primary" disabled=is_blank>
                    {confirm_label}
                </button>
            </div>
        </form>
    }
}
