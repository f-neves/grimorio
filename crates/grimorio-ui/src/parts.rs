//! Peças comuns: botões, campo, selo, ícone e os estados de uma tela.

use grimorio_core::card_meta::Color;
use leptos::prelude::*;

use crate::icons;

/// O peso de um botão.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonKind {
    /// A ação principal.
    #[default]
    Primary,
    /// Ação ao lado da principal, com borda.
    Outline,
    /// Desistir ou adiar, sem borda.
    Ghost,
    /// Apagar.
    Danger,
}

impl ButtonKind {
    fn class(self) -> &'static str {
        match self {
            Self::Primary => "button primary",
            Self::Outline => "button outline",
            Self::Ghost => "button ghost",
            Self::Danger => "button danger",
        }
    }
}

/// Botão com texto.
#[component]
pub fn Button(
    /// O peso.
    #[prop(optional)]
    kind: ButtonKind,
    /// Sem ação por enquanto.
    #[prop(optional, into)]
    disabled: Signal<bool>,
    /// O que faz.
    on_click: impl Fn() + 'static,
    /// O que está escrito.
    children: Children,
) -> impl IntoView {
    view! {
        <button type="button" class=kind.class() disabled=disabled on:click=move |_| on_click()>
            {children()}
        </button>
    }
}

/// Botão só com ícone.
#[component]
pub fn IconButton(
    /// O desenho.
    icon: &'static str,
    /// O nome lido pelo leitor de tela.
    #[prop(into)]
    label: String,
    /// O que faz.
    on_click: impl Fn() + 'static,
) -> impl IntoView {
    view! {
        <button type="button" class="icon-button" aria-label=label on:click=move |_| on_click()>
            <Icon path=icon/>
        </button>
    }
}

/// Ícone. É enfeite: quem o usa põe o nome no texto ou no `aria-label`.
#[component]
pub fn Icon(
    /// O `d` de um `path` numa caixa de 24 por 24.
    path: &'static str,
) -> impl IntoView {
    view! {
        <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
            <path d=path></path>
        </svg>
    }
}

/// Campo de texto com rótulo.
#[component]
pub fn TextField(
    /// O rótulo.
    #[prop(into)]
    label: String,
    /// O texto.
    value: RwSignal<String>,
    /// Exemplo mostrado com o campo vazio.
    #[prop(optional, into)]
    placeholder: String,
) -> impl IntoView {
    view! {
        <label class="field-label">
            <span>{label}</span>
            <input class="field" type="text" placeholder=placeholder bind:value=value/>
        </label>
    }
}

/// O máximo que se escreve num campo de quantidade.
pub(crate) const MAX_QUANTITY: u32 = 9_999;

/// O que está escrito num campo de quantidade, se for um número que vale.
pub(crate) fn typed_quantity(typed: &str) -> Option<u32> {
    let typed = typed.trim().parse().ok();
    typed.filter(|quantity| *quantity <= MAX_QUANTITY)
}

/// Quantidade, com um botão de cada lado.
#[component]
pub fn Stepper(
    /// O que está escrito. Quem usa o lê com `typed_quantity`.
    value: RwSignal<String>,
    /// De onde os botões partem quando o que está escrito não é um número.
    before: u32,
    /// Até onde o "+" vai. Quem usa diz o motivo ao lado.
    #[prop(optional)]
    most: Option<Signal<u32>>,
    /// Já abre com o campo pronto para escrever.
    #[prop(optional)]
    autofocus: bool,
) -> impl IntoView {
    let step = move |change: fn(u32) -> u32| {
        let quantity = typed_quantity(&value.read_untracked()).unwrap_or(before);
        value.set(change(quantity).min(MAX_QUANTITY).to_string());
    };
    let is_full = move || {
        let quantity = typed_quantity(&value.read()).unwrap_or(before);
        most.is_some_and(|most| quantity >= most.get())
    };
    view! {
        <div class="stepper">
            <button
                type="button"
                class="button outline"
                aria-label="Uma a menos"
                on:click=move |_| step(|quantity| quantity.saturating_sub(1))
            >
                "−"
            </button>
            <input
                class="field"
                type="text"
                inputmode="numeric"
                aria-label="Quantidade"
                autofocus=autofocus
                bind:value=value
            />
            <button
                type="button"
                class="button outline"
                aria-label="Uma a mais"
                aria-disabled=move || is_full().then_some("true")
                on:click=move |_| {
                    if !untrack(is_full) {
                        step(|quantity| quantity.saturating_add(1));
                    }
                }
            >
                "+"
            </button>
        </div>
    }
}

/// Selo: uma ou duas palavras sobre um item.
#[component]
pub fn Badge(
    /// O que está escrito.
    #[prop(into)]
    label: String,
) -> impl IntoView {
    view! { <span class="badge">{label}</span> }
}

/// O nome de uma cor de mana.
pub fn color_name(color: Color) -> &'static str {
    match color {
        Color::White => "branco",
        Color::Blue => "azul",
        Color::Black => "preto",
        Color::Red => "vermelho",
        Color::Green => "verde",
    }
}

/// A classe da bolinha de uma cor.
pub(crate) fn pip_class(color: Color) -> &'static str {
    match color {
        Color::White => "pip w",
        Color::Blue => "pip u",
        Color::Black => "pip b",
        Color::Red => "pip r",
        Color::Green => "pip g",
    }
}

/// As cores de uma carta ou de um deck. Sem cor, não mostra nada.
#[component]
pub fn ColorPips(
    /// Na ordem em que aparecem.
    colors: Vec<Color>,
) -> impl IntoView {
    (!colors.is_empty()).then(|| {
        let names: Vec<_> = colors.iter().copied().map(color_name).collect();
        let pip = |color| view! { <span class=pip_class(color)></span> };
        view! {
            <span class="pips" role="img" aria-label=names.join(", ")>
                {colors.into_iter().map(pip).collect_view()}
            </span>
        }
    })
}

/// Filete dourado com um rótulo ou um losango no meio.
#[component]
pub fn OrnamentRule(
    /// O rótulo.
    #[prop(optional, into)]
    label: Option<String>,
) -> impl IntoView {
    let middle = match label {
        Some(label) => view! { <span class="rule-label">{label}</span> }.into_any(),
        None => view! { <span aria-hidden="true">"◆"</span> }.into_any(),
    };
    view! { <div class="rule">{middle}</div> }
}

/// A leitura deu certo e não há nada para mostrar.
#[component]
pub fn EmptyState(
    /// O que falta.
    #[prop(into)]
    title: String,
    /// O que a pessoa pode fazer.
    #[prop(into)]
    text: String,
    /// Outra saída, abaixo do texto.
    #[prop(optional)]
    children: Option<Children>,
) -> impl IntoView {
    view! {
        <div class="state">
            <span class="state-mark" aria-hidden="true">"✦"</span>
            <h2 class="state-title">{title}</h2>
            <p class="state-text">{text}</p>
            {children.map(|children| children())}
        </div>
    }
}

/// Ainda lendo.
#[component]
pub fn Loading() -> impl IntoView {
    view! {
        <div class="state" role="status">
            <span class="state-mark loading" aria-hidden="true">"✦"</span>
            <p class="state-text">"Carregando…"</p>
        </div>
    }
}

/// A leitura falhou. Nunca use o [`EmptyState`] no lugar: "não consegui ler" e "não
/// há nada" pedem coisas diferentes de quem está olhando.
#[component]
pub fn ErrorState(
    /// O que não deu certo.
    #[prop(into)]
    title: String,
    /// O motivo, e o que a pessoa pode fazer.
    #[prop(into)]
    text: String,
    /// Tenta de novo. Sem ele, não há o que repetir.
    #[prop(optional, into)]
    on_retry: Option<Callback<()>>,
) -> impl IntoView {
    view! {
        <div class="state error" role="alert">
            <Icon path=icons::ALERT/>
            <h2 class="state-title">{title}</h2>
            <p class="state-text">{text}</p>
            {on_retry
                .map(|retry| {
                    view! {
                        <Button kind=ButtonKind::Outline on_click=move || retry.run(())>
                            "Tentar de novo"
                        </Button>
                    }
                })}
        </div>
    }
}
