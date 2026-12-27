//! As peças dos filtros de carta, iguais no deck e na coleção.

use grimorio_core::{
    card_filter::CardFilter,
    card_meta::{Color, ColorMode},
};
use leptos::{prelude::*, wasm_bindgen::JsCast, web_sys};

use crate::parts::{color_name, pip_class};

/// Leva o foco ao grupo da busca: no campo, ele abriria o teclado do celular.
pub(crate) fn focus_search() {
    let group = document().query_selector(".search-row").ok().flatten();
    if let Some(group) = group.and_then(|group| group.dyn_into::<web_sys::HtmlElement>().ok()) {
        let _ = group.focus();
    }
}

/// Tira os filtros. O botão que faz isso some, e o foco precisa de lugar.
pub(crate) fn clear_filters(filter: RwSignal<CardFilter>) {
    filter.set(CardFilter::default());
    focus_search();
}

/// Um botão que marca ou desmarca algo. Função comum, e não um botão escrito em cada
/// lugar: cada um que o Leptos monta pesa alguns KB no pacote.
pub(crate) fn mark_button(
    class: &'static str,
    spoken: Option<String>,
    is_on: Option<Signal<bool>>,
    run: Callback<()>,
    content: AnyView,
) -> AnyView {
    view! {
        <button
            type="button"
            class=class
            aria-label=spoken
            aria-pressed=move || is_on.map(|is_on| is_on.get().to_string())
            on:click=move |_| run.run(())
        >
            {content}
        </button>
    }
    .into_any()
}

/// Põe se não estava, tira se estava.
pub(crate) fn flip<T: PartialEq>(items: &mut Vec<T>, item: T) {
    let before = items.len();
    items.retain(|other| *other != item);
    if items.len() == before {
        items.push(item);
    }
}

fn mode_label(mode: ColorMode) -> &'static str {
    match mode {
        ColorMode::Subset => "Só estas cores",
        ColorMode::Exact => "Exatamente estas",
        ColorMode::Contains => "Com todas estas",
    }
}

fn next_mode(mode: ColorMode) -> ColorMode {
    match mode {
        ColorMode::Subset => ColorMode::Exact,
        ColorMode::Exact => ColorMode::Contains,
        ColorMode::Contains => ColorMode::Subset,
    }
}

/// As cinco cores, o incolor e o modo.
pub(crate) fn color_buttons(filter: RwSignal<CardFilter>) -> AnyView {
    // `None` é o incolor.
    let color_button = move |color: Option<Color>| {
        let is_on = Signal::derive(move || {
            let colors = &filter.read().colors;
            color.map_or(colors.colorless, |color| colors.colors.contains(&color))
        });
        let toggle = move |()| {
            filter.update(|filter| match color {
                Some(color) => flip(&mut filter.colors.colors, color),
                None => filter.colors.colorless = !filter.colors.colorless,
            });
        };
        let pip = color.map_or("pip c", pip_class);
        mark_button(
            "color-button",
            Some(color.map_or("incolor", color_name).to_owned()),
            Some(is_on),
            Callback::new(toggle),
            view! { <span class=pip></span> }.into_any(),
        )
    };
    let next = move |()| filter.update(|filter| filter.color_mode = next_mode(filter.color_mode));
    let mode = mark_button(
        "chip",
        None,
        None,
        Callback::new(next),
        (move || mode_label(filter.read().color_mode)).into_any(),
    );
    let colors = Color::ALL.map(|color| color_button(Some(color)));
    (colors.collect_view(), color_button(None), mode).into_any()
}
