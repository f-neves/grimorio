//! Lista de 10 mil linhas com só as visíveis no DOM.

use leptos::{html::Div, prelude::*};
use std::ops::Range;

const TOTAL: usize = 10_000;
/// Igual à altura de `.row` no CSS.
const ROW_HEIGHT: f64 = 48.0;
/// Linhas a mais acima e abaixo da área visível.
const OVERSCAN: usize = 8;

struct Row {
    name: String,
    set: &'static str,
    quantity: usize,
}

fn sample_rows() -> Vec<Row> {
    const NAMES: [&str; 6] = ["Anjo", "Dragão", "Elfo", "Goblin", "Floresta", "Relâmpago"];
    const SETS: [&str; 4] = ["AAA", "BBB", "CCC", "DDD"];
    (0..TOTAL)
        .map(|index| Row {
            name: format!("{} {:05}", NAMES[index % NAMES.len()], index + 1),
            set: SETS[index % SETS.len()],
            quantity: index % 4 + 1,
        })
        .collect()
}

fn visible_rows(scroll_top: f64, height: f64) -> Range<usize> {
    let first = (scroll_top.max(0.0) / ROW_HEIGHT) as usize;
    let count = (height / ROW_HEIGHT).ceil() as usize + 1;
    first.saturating_sub(OVERSCAN).min(TOTAL)..(first + count + OVERSCAN).min(TOTAL)
}

#[component]
pub fn Collection() -> impl IntoView {
    let rows = StoredValue::new(sample_rows());
    let list = NodeRef::<Div>::new();
    let (viewport, set_viewport) = signal((0.0, 0.0));
    let measure = move || {
        if let Some(list) = list.get_untracked() {
            set_viewport.set((
                f64::from(list.scroll_top()),
                f64::from(list.client_height()),
            ));
        }
    };
    Effect::new(move |_| {
        if list.get().is_some() {
            request_animation_frame(measure);
        }
    });
    let resize = window_event_listener(leptos::ev::resize, move |_| measure());
    on_cleanup(move || resize.remove());

    // O Memo evita refazer a lista quando a rolagem não muda de linha.
    let visible = Memo::new(move |_| {
        let (top, height) = viewport.get();
        visible_rows(top, height)
    });

    view! {
        <h1>"Coleção · 10 mil linhas"</h1>
        <div class="list" node_ref=list on:scroll=move |_| measure() tabindex="0" role="list" aria-label="Coleção">
            <div class="spacer" style:height=format!("{}px", TOTAL as f64 * ROW_HEIGHT)>
                <For each=move || visible.get() key=|index| *index let:index>
                    {rows.with_value(|rows| {
                        let row = &rows[index];
                        view! {
                            <div
                                class="row"
                                role="listitem"
                                aria-setsize=TOTAL.to_string()
                                aria-posinset=(index + 1).to_string()
                                style:transform=format!("translateY({}px)", index as f64 * ROW_HEIGHT)
                            >
                                <span class="name">{row.name.clone()}</span>
                                <span class="set">{row.set}</span>
                                <span>{row.quantity}"x"</span>
                            </div>
                        }
                    })}
                </For>
            </div>
        </div>
    }
}
