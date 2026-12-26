//! Grade que se reordena arrastando: com o mouse, puxar; no toque, segurar e puxar.
//!
//! Enquanto se arrasta, os itens só mudam de lugar na aparência. A ordem de verdade
//! muda ao soltar: tirar da página o elemento tocado cancelaria o gesto.
//!
//! Numa janela, que rola, só a alça arrasta, e já ao puxar.

#![expect(unreachable_pub, reason = "a macro component troca pub(crate) por pub")]

use std::time::Duration;

use leptos::{
    ev, html,
    leptos_dom::helpers::{IntervalHandle, TimeoutHandle},
    prelude::*,
    wasm_bindgen::JsCast,
    web_sys,
};

/// Quanto segurar no toque, sem mexer, para começar a arrastar.
const HOLD: Duration = Duration::from_millis(350);
/// Quanto o ponteiro anda, em px, antes de deixar de ser um clique.
const SLOP: f64 = 8.0;
/// Perto da borda da tela, em px, a página rola sozinha.
const EDGE: f64 = 90.0;
const SCROLL_STEP: f64 = 10.0;

type Point = (f64, f64);

/// O ponteiro desceu num item e ainda não se sabe se é toque ou arrasto.
#[derive(Clone)]
struct Press {
    key: String,
    at: Point,
    pointer: i32,
    /// No toque, o relógio de segurar.
    hold: Option<TimeoutHandle>,
}

#[derive(Clone, PartialEq)]
struct Drag {
    key: String,
    from: usize,
    to: usize,
    /// Onde começou, na página.
    start: Point,
    /// Onde o ponteiro está, na tela.
    at: Point,
    /// Está numa janela?
    is_framed: bool,
    /// O canto de cada lugar, dentro da grade.
    slots: Vec<Point>,
}

impl Drag {
    fn offset(&self) -> Point {
        let (x, y) = to_page(self.at, self.is_framed);
        (x - self.start.0, y - self.start.1)
    }

    fn settle(&mut self) {
        let (dx, dy) = self.offset();
        if let Some(&(x, y)) = self.slots.get(self.from) {
            self.to = nearest(&self.slots, (x + dx, y + dy));
        }
    }

    /// Quanto o item da posição `index` aparece fora do lugar.
    fn shift(&self, index: usize) -> Point {
        if index == self.from {
            return self.offset();
        }
        let shown = shown_at(index, self.from, self.to);
        match (self.slots.get(index), self.slots.get(shown)) {
            (Some(own), Some(shown)) => (shown.0 - own.0, shown.1 - own.1),
            _ => (0.0, 0.0),
        }
    }
}

/// Distância ao quadrado: comparar não precisa da raiz.
fn distance(a: Point, b: Point) -> f64 {
    let (x, y) = (a.0 - b.0, a.1 - b.1);
    x * x + y * y
}

/// O lugar mais perto de um ponto.
fn nearest(slots: &[Point], at: Point) -> usize {
    let slots = slots.iter().map(|&slot| distance(slot, at)).enumerate();
    let nearest = slots.min_by(|a, b| a.1.total_cmp(&b.1));
    nearest.map_or(0, |(index, _)| index)
}

/// Onde fica o item de `index` depois de o de `from` ir para `to`.
fn shown_at(index: usize, from: usize, to: usize) -> usize {
    if index == from {
        to
    } else if from < index && index <= to {
        index - 1
    } else if to <= index && index < from {
        index + 1
    } else {
        index
    }
}

/// A janela aberta, que é o que rola.
fn frame() -> Option<web_sys::Element> {
    document().query_selector("dialog[open]").ok().flatten()
}

fn to_page((x, y): Point, is_framed: bool) -> Point {
    if is_framed {
        let top = frame().map_or(0, |frame| frame.scroll_top());
        return (x, y + f64::from(top));
    }
    let window = window();
    let (left, top) = (window.page_x_offset(), window.page_y_offset());
    (x + left.unwrap_or_default(), y + top.unwrap_or_default())
}

fn point(event: &ev::PointerEvent) -> Point {
    (f64::from(event.client_x()), f64::from(event.client_y()))
}

/// O estado de uma grade que se arrasta.
#[derive(Clone, Copy)]
pub(crate) struct Sorter {
    grid: NodeRef<html::Ul>,
    press: StoredValue<Option<Press>>,
    drag: RwSignal<Option<Drag>>,
    scroll: StoredValue<Option<IntervalHandle>>,
    /// O gesto que acabou foi um arrasto: o clique que vem atrás não conta.
    was_drag: StoredValue<bool>,
    on_move: Callback<(String, usize)>,
    /// Só a alça, a `.grip` do item, arrasta. Vale para a lista de uma janela.
    is_by_grip: bool,
}

impl Sorter {
    /// `on_move` recebe a chave do item solto e a posição nova.
    pub(crate) fn new(on_move: impl Fn((String, usize)) + Send + Sync + 'static) -> Self {
        Self::with(Callback::new(on_move), false)
    }

    /// O mesmo, numa janela, e só pela alça.
    pub(crate) fn by_grip(on_move: impl Fn((String, usize)) + Send + Sync + 'static) -> Self {
        Self::with(Callback::new(on_move), true)
    }

    fn with(on_move: Callback<(String, usize)>, is_by_grip: bool) -> Self {
        let sorter = Self {
            grid: NodeRef::new(),
            press: StoredValue::new(None),
            drag: RwSignal::new(None),
            scroll: StoredValue::new(None),
            was_drag: StoredValue::new(false),
            on_move,
            is_by_grip,
        };
        let escape = window_event_listener(ev::keydown, move |event| {
            if event.key() == "Escape" {
                sorter.finish(false);
            }
        });
        on_cleanup(move || {
            escape.remove();
            sorter.finish(false);
        });
        sorter
    }

    /// Este item é o que está sendo arrastado?
    pub(crate) fn is_dragged(self, index: usize) -> bool {
        self.drag
            .with(|drag| drag.as_ref().is_some_and(|drag| drag.from == index))
    }

    /// O `transform` do item da posição `index`.
    pub(crate) fn transform(self, index: usize) -> Option<String> {
        self.drag.with(|drag| {
            let (x, y) = drag.as_ref()?.shift(index);
            // Escrever fração custaria 11 KB de WebAssembly.
            #[expect(clippy::cast_possible_truncation, reason = "são pixels da página")]
            let (x, y) = (x.round() as i32, y.round() as i32);
            Some(format!("translate({x}px, {y}px)"))
        })
    }

    fn on_down(self, event: &ev::PointerEvent) {
        if !event.is_primary() || event.button() != 0 {
            return;
        }
        self.finish(false);
        self.was_drag.set_value(false);
        let Some(key) = item_of(event, self.is_by_grip) else {
            return;
        };
        let is_mouse = event.pointer_type() == "mouse";
        // A alça não rola a página: não há o que esperar.
        let hold = (!is_mouse && !self.is_by_grip)
            .then(|| set_timeout_with_handle(move || self.start(), HOLD).ok())
            .flatten();
        self.press.set_value(Some(Press {
            key,
            at: point(event),
            pointer: event.pointer_id(),
            hold,
        }));
    }

    fn on_pointer_move(self, event: &ev::PointerEvent) {
        let at = point(event);
        if self.is_dragging() {
            self.drag.update(|drag| {
                if let Some(drag) = drag {
                    drag.at = at;
                    drag.settle();
                }
            });
            return;
        }
        let Some((start, is_touch)) = self
            .press
            .with_value(|press| press.as_ref().map(|press| (press.at, press.hold.is_some())))
        else {
            return;
        };
        if distance(at, start) > SLOP * SLOP {
            if is_touch {
                // Mexeu antes da hora: está rolando a página.
                self.release();
            } else {
                self.start();
            }
        }
    }

    fn start(self) {
        let (Some(press), Some(grid)) = (self.release(), self.grid.get_untracked()) else {
            return;
        };
        let children = grid.children();
        let items = (0..children.length()).filter_map(|at| children.item(at)?.dyn_into().ok());
        let items: Vec<web_sys::HtmlElement> = items.collect();
        // A lista pode ter mudado desde que o ponteiro desceu.
        let is_pressed = |item: &web_sys::HtmlElement| {
            item.get_attribute("data-key").as_deref() == Some(&*press.key)
        };
        let Some(from) = items.iter().position(is_pressed) else {
            return;
        };
        let slots = items
            .iter()
            .map(|item| (f64::from(item.offset_left()), f64::from(item.offset_top())));
        // Sem a captura, soltar fora da janela passaria despercebido.
        let _ = grid.set_pointer_capture(press.pointer);
        self.was_drag.set_value(true);
        self.drag.set(Some(Drag {
            key: press.key,
            from,
            to: from,
            start: to_page(press.at, self.is_by_grip),
            at: press.at,
            is_framed: self.is_by_grip,
            slots: slots.collect(),
        }));
        let scroll = set_interval_with_handle(move || self.scroll_near_edge(), FRAME);
        self.scroll.set_value(scroll.ok());
    }

    fn scroll_near_edge(self) {
        let at = self
            .drag
            .with_untracked(|drag| drag.as_ref().map(|drag| drag.at));
        let frame = self.is_by_grip.then(frame).flatten();
        let (top, bottom) = if let Some(frame) = &frame {
            let edges = frame.get_bounding_client_rect();
            (edges.top(), Some(edges.bottom()))
        } else {
            let height = window().inner_height().ok().and_then(|h| h.as_f64());
            (0.0, height)
        };
        let (Some((_, y)), Some(bottom)) = (at, bottom) else {
            return;
        };
        let step = if y < top + EDGE {
            -SCROLL_STEP
        } else if y > bottom - EDGE {
            SCROLL_STEP
        } else {
            return;
        };
        match frame {
            Some(frame) => frame.scroll_by_with_x_and_y(0.0, step),
            None => window().scroll_by_with_x_and_y(0.0, step),
        }
        self.drag.update(|drag| {
            if let Some(drag) = drag {
                drag.settle();
            }
        });
    }

    /// A lista mudou. Se o item arrastado saiu do lugar, ou outro entrou ou saiu, o
    /// arrasto não vale mais.
    pub(crate) fn follow(self, keys: &[String]) {
        let is_stale = self.drag.with_untracked(|drag| {
            drag.as_ref().is_some_and(|drag| {
                keys.get(drag.from) != Some(&drag.key) || keys.len() != drag.slots.len()
            })
        });
        if is_stale {
            self.finish(false);
        }
    }

    pub(crate) fn is_dragging(self) -> bool {
        self.drag.with_untracked(Option::is_some)
    }

    /// Esquece o ponteiro que desceu, e devolve o que se sabia dele.
    fn release(self) -> Option<Press> {
        let press = self.press.try_update_value(Option::take)??;
        if let Some(hold) = press.hold {
            hold.clear();
        }
        Some(press)
    }

    /// Acaba o gesto. Só muda a ordem com `commit`.
    fn finish(self, commit: bool) {
        self.release();
        if let Some(scroll) = self.scroll.try_update_value(Option::take).flatten() {
            scroll.clear();
        }
        if !self
            .drag
            .try_with_untracked(Option::is_some)
            .unwrap_or(false)
        {
            return;
        }
        let drag = self.drag.try_update(Option::take).flatten();
        if let Some(drag) = drag.filter(|drag| commit && drag.to != drag.from) {
            self.on_move.run((drag.key, drag.to));
        }
    }
}

/// A chave do item debaixo do ponteiro. Botão dentro do item não arrasta.
fn item_of(event: &ev::PointerEvent, is_by_grip: bool) -> Option<String> {
    let target: web_sys::Element = event.target()?.dyn_into().ok()?;
    if target.closest("button").ok()?.is_some()
        || (is_by_grip && target.closest(".grip").ok()?.is_none())
    {
        return None;
    }
    let item = target.closest("[data-key]").ok()??;
    item.get_attribute("data-key")
}

/// O passo da rolagem automática.
const FRAME: Duration = Duration::from_millis(16);

/// A lista dos itens. Cada filho é um `li` com `data-key`, e usa
/// [`Sorter::transform`].
#[component]
pub(crate) fn SortableGrid(
    sorter: Sorter,
    class: &'static str,
    children: Children,
) -> impl IntoView {
    let on_touch_move = move |event: ev::TouchEvent| {
        // Segura a página parada enquanto se arrasta.
        if sorter.is_dragging() {
            event.prevent_default();
        }
    };
    let on_context_menu = move |event: ev::MouseEvent| {
        // Segurar num link abre o menu do navegador.
        if sorter.is_dragging() {
            event.prevent_default();
        }
    };
    let on_click = move |event: ev::MouseEvent| {
        // Clique do teclado ou do leitor de tela não vem de ponteiro: `detail` é zero.
        if sorter.was_drag.get_value() && event.detail() != 0 {
            event.prevent_default();
        }
        sorter.was_drag.set_value(false);
    };
    view! {
        <ul
            node_ref=sorter.grid
            class=class
            class:sorting=move || sorter.drag.with(Option::is_some)
            on:pointerdown=move |event| sorter.on_down(&event)
            on:pointermove=move |event| sorter.on_pointer_move(&event)
            on:pointerup=move |_| sorter.finish(true)
            on:pointercancel=move |_| sorter.finish(false)
            on:touchmove=on_touch_move
            on:contextmenu=on_context_menu
            on:dragstart=move |event| event.prevent_default()
            on:click=on_click
        >
            {children()}
        </ul>
    }
}

#[cfg(test)]
mod tests {
    use super::{nearest, shown_at};

    #[test]
    fn items_between_make_room() {
        let after = |from, to| -> Vec<usize> { (0..5).map(|i| shown_at(i, from, to)).collect() };
        assert_eq!(after(1, 3), [0, 3, 1, 2, 4]);
        assert_eq!(after(3, 0), [1, 2, 3, 0, 4]);
        assert_eq!(after(2, 2), [0, 1, 2, 3, 4]);
    }

    #[test]
    fn nearest_slot() {
        let slots = [(0.0, 0.0), (100.0, 0.0), (0.0, 150.0)];
        assert_eq!(nearest(&slots, (60.0, 10.0)), 1);
        assert_eq!(nearest(&slots, (10.0, 900.0)), 2);
        assert_eq!(nearest(&slots, (-50.0, -50.0)), 0);
    }
}
