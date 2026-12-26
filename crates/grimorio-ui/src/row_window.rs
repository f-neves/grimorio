//! Uma lista em que só as linhas à vista estão na página. Todas têm a mesma altura, medida na
//! tela: é o que deixa a lista ter o tamanho certo sem desenhar cada uma.

use std::{ops::Range, sync::Arc};

use leptos::{
    ev, html,
    prelude::*,
    wasm_bindgen::{JsCast, JsValue, closure::Closure},
    web_sys,
};

/// Quantas linhas a mais, para cada lado: as setas e a rolagem chegam nelas já desenhadas.
const MARGIN: f64 = 10.0;

/// Até onde o navegador conta a altura da página, em pontos do aparelho. O que passa daí não
/// se alcança: medido no `WebView`, em 113 e 124.
const TALLEST: f64 = 33_554_432.0;

/// Quantas linhas de altura `line` cabem na página, com folga para o resto da tela.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "é uma conta de tela, sempre positiva"
)]
pub(crate) fn most_lines(line: f64, density: f64) -> usize {
    (TALLEST / density.max(0.1) * 0.95 / line.max(1.0)) as usize
}

/// A altura que a linha ocupa de fato em pontos inteiros do aparelho: sem isto as bordas saem
/// ora grossas, ora finas.
fn whole(height: f64, density: f64) -> f64 {
    (height * density - 0.01).ceil() / density
}

/// As linhas à vista, de `count`, com a lista a `top` do alto da janela.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "são contas de tela, e o que passa das pontas é cortado"
)]
fn in_sight(top: f64, line: f64, window: f64, count: usize) -> Range<usize> {
    let first = (-top / line).floor() - MARGIN;
    let last = ((window - top) / line).ceil() + MARGIN;
    let end = (last.max(0.0) as usize).min(count);
    (first.max(0.0) as usize).min(end)..end
}

/// Onde a linha `place` começa, a partir do alto da lista.
#[expect(clippy::cast_precision_loss, reason = "é uma conta de tela")]
pub(crate) fn top_of(place: usize, line: f64) -> f64 {
    place as f64 * line
}

/// Pelo navegador: a escrita de número quebrado do Rust pesa no arquivo.
fn px(length: f64) -> String {
    let mut text: String = JsValue::from(length)
        .unchecked_into::<js_sys::Number>()
        .to_string_with_radix(10)
        .map_or_else(|_| "0".into(), Into::into);
    text.push_str("px");
    text
}

pub(crate) fn density() -> f64 {
    window().device_pixel_ratio()
}

pub(crate) fn window_height() -> f64 {
    let height = window().inner_height().ok();
    height
        .and_then(|height| height.as_f64())
        .unwrap_or_default()
}

/// Mantém em `line` a altura de `sample`, uma linha inteira que não se vê. Ela muda com a letra
/// do sistema, que aumenta o texto e não o `rem`.
pub(crate) fn measure(sample: NodeRef<html::Div>, line: RwSignal<f64>) {
    let look = move || {
        let Some(sample) = sample.try_get_untracked().flatten() else {
            return;
        };
        let height = whole(sample.get_bounding_client_rect().height(), density());
        if height > 0.0
            && line
                .try_get_untracked()
                .is_some_and(|now| (now - height).abs() > 0.001)
        {
            line.set(height);
        }
    };
    let changed = Closure::<dyn Fn()>::new(look);
    let observer = web_sys::ResizeObserver::new(changed.as_ref().unchecked_ref()).ok();
    let observer = StoredValue::new_local((observer, changed));
    Effect::new(move || {
        if let Some(sample) = sample.get() {
            look();
            observer.with_value(|(observer, _)| {
                if let Some(observer) = observer {
                    observer.observe(&sample);
                }
            });
        }
    });
    // O zoom muda os pontos do aparelho, e nem sempre o tamanho da linha.
    let on_resize = window_event_listener(ev::resize, move |_| look());
    on_cleanup(move || {
        on_resize.remove();
        let _ = observer.try_with_value(|(observer, _)| {
            if let Some(observer) = observer {
                observer.disconnect();
            }
        });
    });
}

fn line_of(target: Option<web_sys::EventTarget>) -> Option<web_sys::Element> {
    let target: web_sys::Element = target?.dyn_into().ok()?;
    target.closest(".line").ok()?
}

/// Devolve o foco à linha, se ele não está em lugar nenhum. A tela não rola. A linha que trocou de
/// trecho pode levar alguns quadros até se desenhar.
fn refocus(key: String, tries: u32) {
    let active = document().active_element();
    if active.is_some_and(|active| active.tag_name() != "BODY") {
        return;
    }
    if !focus_in_place(&format!("[data-key=\"{key}\"] button")) && tries > 0 {
        request_animation_frame(move || refocus(key, tries - 1));
    }
}

/// Leva o foco ao que `selector` acha, sem rolar a tela, e diz se achou.
pub(crate) fn focus_in_place(selector: &str) -> bool {
    let found = document().query_selector(selector).ok().flatten();
    let Some(found) = found.and_then(|found| found.dyn_into::<web_sys::HtmlElement>().ok()) else {
        return false;
    };
    let options = web_sys::FocusOptions::new();
    options.set_prevent_scroll(true);
    found.focus_with_options(&options).is_ok()
}

/// A linha com o foco, que fica na página mesmo longe da vista: sem ela, o foco se perderia.
fn held_line(node: NodeRef<html::Ul>) -> RwSignal<Option<String>> {
    let held = RwSignal::new(None::<String>);
    // Fica até o foco ir para outra coisa, ou um toque fora dela. O "focusout" não diz: ele vem
    // também quando a linha só muda de lugar na página.
    let leave = move |target: Option<web_sys::EventTarget>| {
        let key = line_of(target).filter(|line| {
            let list = node.try_get_untracked().flatten();
            list.is_some_and(|list| list.contains(Some(line)))
        });
        let key = key.and_then(|line| line.get_attribute("data-key"));
        if held.try_get_untracked().is_some_and(|held| held != key) {
            held.set(key);
        }
    };
    let on_focus = window_event_listener(ev::focusin, move |event| leave(event.target()));
    let on_press = window_event_listener(ev::pointerdown, move |event| {
        if held.try_get_untracked().flatten().is_some() {
            leave(event.target());
        }
    });
    on_cleanup(move || {
        on_focus.remove();
        on_press.remove();
        // A lista toda pode sair, e a linha passar a outra: o foco a procura lá.
        if let Some(key) = held.try_get_untracked().flatten() {
            request_animation_frame(move || refocus(key, 10));
        }
    });
    held
}

/// A linha à vista: o lugar dela na lista e a chave.
#[derive(Clone, PartialEq)]
struct Row {
    place: usize,
    key: String,
}

type Keys = Box<dyn Fn() -> Vec<String> + Send + Sync>;
type Draw = Arc<dyn Fn(String) -> AnyView + Send + Sync>;

/// Uma lista por chave: a que continua não se desenha de novo. O leptos repete o código dela para
/// cada tipo, e por isso as da coleção passam todas por [`keyed_list`].
pub(crate) fn keyed(
    keys: impl Fn() -> Vec<String> + Send + Sync + 'static,
    draw: impl Fn(String) -> AnyView + Send + Sync + 'static,
) -> AnyView {
    keyed_list(Box::new(keys), Arc::new(draw))
}

fn keyed_list(keys: Keys, draw: Draw) -> AnyView {
    view! { <For each=keys key=String::clone children=move |key| draw(key)/> }.into_any()
}

/// A lista. `keys` diz, dos lugares pedidos, as chaves; `find`, o lugar de uma chave; e `row`
/// desenha a linha dela. `moved` muda quando algo acima da lista pode ter mudado de altura.
pub(crate) fn row_window(
    name: &'static str,
    count: Memo<usize>,
    line: RwSignal<f64>,
    keys: impl Fn(Range<usize>) -> Vec<String> + Send + Sync + 'static,
    find: impl Fn(&str) -> Option<usize> + Send + Sync + 'static,
    moved: impl Fn() + 'static,
    row: impl Fn(String) -> AnyView + Copy + Send + Sync + 'static,
) -> AnyView {
    let node = NodeRef::<html::Ul>::new();
    let sight = RwSignal::new(0..0);
    let held = held_line(node);
    let look = move || {
        let Some(list) = node.try_get_untracked().flatten() else {
            return;
        };
        let top = list.get_bounding_client_rect().top();
        let now = in_sight(
            top,
            line.get_untracked(),
            window_height(),
            count.get_untracked(),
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
        count.track();
        line.track();
        moved();
        request_animation_frame(look);
    });
    let shown = Memo::new(move |_| {
        let sight = sight.get();
        let end = sight.end.min(count.get());
        let start = sight.start.min(end);
        let rows = (start..).zip(keys(start..end));
        let mut rows: Vec<Row> = rows.map(|(place, key)| Row { place, key }).collect();
        if let Some(key) = held.get()
            && rows.iter().all(|row| row.key != key)
            && let Some(place) = find(&key)
        {
            let row = Row { place, key };
            if place < start {
                rows.insert(0, row);
            } else {
                rows.push(row);
            }
        }
        rows
    });
    // Trocar de lugar na página também tira o foco: volta para a linha que o tinha.
    Effect::new(move || {
        shown.track();
        request_animation_frame(move || {
            if let Some(key) = held.try_get_untracked().flatten() {
                refocus(key, 10);
            }
        });
    });
    let item = move |key: String| {
        let mine = key.clone();
        let place = Memo::new(move |old: Option<&usize>| {
            let shown = shown.read();
            let found = shown.iter().find(|row| row.key == mine);
            found
                .map(|row| row.place)
                .or(old.copied())
                .unwrap_or_default()
        });
        let id = key.clone();
        view! {
            <li
                class="line"
                data-key=id
                style:height=move || px(line.get())
                style:top=move || px(top_of(place.get(), line.get()))
                aria-posinset=move || place.get() + 1
                aria-setsize=count
            >
                {row(key)}
            </li>
        }
        .into_any()
    };
    view! {
        <ul
            node_ref=node
            class="lines"
            data-list=name
            style:height=move || px(top_of(count.get(), line.get()))
        >
            {keyed(move || shown.read().iter().map(|row| row.key.clone()).collect(), item)}
        </ul>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use super::{in_sight, most_lines, whole};

    #[test]
    fn only_the_rows_near_the_window() {
        // Mil linhas de 80, numa janela de 800.
        assert_eq!(in_sight(100.0, 80.0, 800.0, 1000), 0..19);
        assert_eq!(in_sight(-40_000.0, 80.0, 800.0, 1000), 490..520);
        assert_eq!(in_sight(-79_500.0, 80.0, 800.0, 1000), 983..1000);
        // Longe da janela, acima e abaixo.
        assert_eq!(in_sight(5_000.0, 80.0, 800.0, 1000), 0..0);
        assert_eq!(in_sight(-90_000.0, 80.0, 800.0, 1000), 1000..1000);
        assert_eq!(in_sight(0.0, 80.0, 800.0, 0), 0..0);
    }

    #[test]
    fn the_list_stops_where_the_page_does() {
        // Medido: com densidade 4 a página para em 8.388.607, menos do que 100 mil linhas de 88.
        assert_eq!(most_lines(88.0, 4.0), 90_558);
        assert!(most_lines(88.0, 2.75) > 100_000);
        // A letra maior aumenta a linha.
        assert!(most_lines(160.0, 4.0) < 50_000);
    }

    #[test]
    fn a_line_has_whole_device_pixels() {
        assert!((whole(88.0, 2.75) - 88.0).abs() < 1e-9);
        assert!((whole(87.2, 2.75) * 2.75 - 240.0).abs() < 1e-9);
        assert!((whole(80.4, 1.0) - 81.0).abs() < 1e-9);
    }
}
