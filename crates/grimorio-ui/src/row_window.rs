//! Uma lista em que só as linhas à vista estão na página. Todas têm a mesma altura, a de
//! `--line` no CSS: é o que deixa a lista ter o tamanho certo sem desenhar cada uma.

use std::ops::Range;

use leptos::{ev, html, prelude::*};

/// Quantas linhas a mais, para cada lado: as setas e a rolagem chegam nelas já desenhadas.
const MARGIN: f64 = 10.0;

/// As linhas à vista, de `count`, com a lista a `top` do alto da janela.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "são contas de tela, e o que passa das pontas é cortado"
)]
fn in_sight(top: f64, height: f64, window: f64, count: usize) -> Range<usize> {
    if count == 0 || height <= 0.0 {
        return 0..0;
    }
    let line = height / count as f64;
    let first = (-top / line).floor() - MARGIN;
    let last = ((window - top) / line).ceil() + MARGIN;
    let end = (last.max(0.0) as usize).min(count);
    (first.max(0.0) as usize).min(end)..end
}

/// A lista. `row` desenha a linha de uma chave, e `keys` diz as chaves na ordem da tela.
/// `moved` muda quando algo acima dela pode ter mudado de altura.
pub(crate) fn row_window(
    keys: Memo<Vec<usize>>,
    moved: impl Fn() + 'static,
    row: impl Fn(usize) -> AnyView + Copy + Send + 'static,
) -> AnyView {
    let node = NodeRef::<html::Ul>::new();
    let sight = RwSignal::new(0..0);
    let look = move || {
        let Some(list) = node.try_get_untracked().flatten() else {
            return;
        };
        let bounds = list.get_bounding_client_rect();
        let window = window().inner_height().ok();
        let window = window.and_then(|height| height.as_f64());
        let count = keys.read_untracked().len();
        let now = in_sight(
            bounds.top(),
            bounds.height(),
            window.unwrap_or_default(),
            count,
        );
        if *sight.read_untracked() != now {
            sight.set(now);
        }
    };
    let on_scroll = window_event_listener(ev::scroll, move |_| look());
    let on_resize = window_event_listener(ev::resize, move |_| look());
    on_cleanup(move || {
        on_scroll.remove();
        on_resize.remove();
    });
    Effect::new(move || {
        node.track();
        keys.track();
        moved();
        request_animation_frame(look);
    });
    let shown = Memo::new(move |_| {
        let (keys, sight) = (keys.read(), sight.read());
        let keys = keys.iter().copied().enumerate();
        keys.skip(sight.start).take(sight.len()).collect::<Vec<_>>()
    });
    let line = move |(_, key): (usize, usize)| {
        let place = Memo::new(move |old: Option<&usize>| {
            let shown = shown.read();
            let found = shown.iter().find(|(_, other)| *other == key);
            found
                .map(|(place, _)| *place)
                .or(old.copied())
                .unwrap_or_default()
        });
        view! {
            <li
                class="line"
                style:top=move || format!("calc(var(--line) * {})", place.get())
                aria-posinset=move || place.get() + 1
                aria-setsize=move || keys.read().len()
            >
                {row(key)}
            </li>
        }
    };
    view! {
        <ul
            node_ref=node
            class="lines"
            style:height=move || format!("calc(var(--line) * {})", keys.read().len())
        >
            <For each=move || shown.get() key=|(_, key)| *key children=line/>
        </ul>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use super::in_sight;

    #[test]
    fn only_the_rows_near_the_window() {
        // Mil linhas de 80, numa janela de 800.
        assert_eq!(in_sight(100.0, 80_000.0, 800.0, 1000), 0..19);
        assert_eq!(in_sight(-40_000.0, 80_000.0, 800.0, 1000), 490..520);
        assert_eq!(in_sight(-79_500.0, 80_000.0, 800.0, 1000), 983..1000);
        // Longe da janela, acima e abaixo.
        assert_eq!(in_sight(5_000.0, 80_000.0, 800.0, 1000), 0..0);
        assert_eq!(in_sight(-90_000.0, 80_000.0, 800.0, 1000), 1000..1000);
        assert_eq!(in_sight(0.0, 0.0, 800.0, 0), 0..0);
    }
}
