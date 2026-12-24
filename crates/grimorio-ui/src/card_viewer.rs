//! A carta ampliada, e o passar de uma para outra: pelas setas do teclado, pelos botões
//! e, no toque, arrastando para o lado.
//!
//! Não sabe de onde vêm as cartas: recebe as chaves delas, na ordem da tela, e como achar
//! cada uma.

#![expect(unreachable_pub, reason = "a macro component troca pub(crate) por pub")]

use std::time::Duration;

use leptos::{ev, html, leptos_dom::helpers::TimeoutHandle, prelude::*};

use crate::{
    dialogs::Dialog,
    icons,
    images::{LARGE, card_image},
    modal::Modal,
    parts::{Button, ButtonKind, Icon},
};

/// Quanto o dedo anda, em px, antes de se saber para onde vai.
const SLOP: i32 = 8;
/// Um puxão mais curto que isto, em milissegundos, troca de carta sem chegar a
/// `1 / PART` da largura.
const FLICK: f64 = 250.0;
const FLICK_SLOP: i32 = 30;
const PART: i32 = 4;
/// Só depois de parar por este tempo numa carta as imagens em volta são pedidas: com a
/// seta segurada, as que passam não pedem nada.
const REST: Duration = Duration::from_millis(150);

/// O que se mostra de uma carta.
#[derive(Clone, PartialEq)]
pub(crate) struct ViewedCard {
    pub(crate) name: String,
    pub(crate) printing: Option<String>,
    pub(crate) has_back: bool,
}

/// A janela da carta ampliada.
#[derive(Clone, Copy)]
pub(crate) struct Viewer {
    modal: Modal,
    /// As chaves das cartas, na ordem da tela.
    cards: Memo<Vec<String>>,
    find: Callback<String, Option<ViewedCard>>,
    /// A chave da carta em que se está.
    at: RwSignal<String>,
}

impl Viewer {
    pub(crate) fn new(
        cards: Memo<Vec<String>>,
        find: impl Fn(String) -> Option<ViewedCard> + Send + Sync + 'static,
    ) -> Self {
        Self {
            modal: Modal::new(),
            cards,
            find: Callback::new(find),
            at: RwSignal::new(String::new()),
        }
    }

    pub(crate) fn open(self, key: String) {
        self.at.set(key);
        self.modal.open_in_place();
    }

    /// Roda `action` quando a janela fecha, com a chave da carta em que se parou.
    pub(crate) fn on_closed(self, action: impl Fn(String) + 'static) {
        self.modal
            .on_closed(move || action(self.at.get_untracked()));
    }
}

/// O dedo na carta.
#[derive(Clone, Copy)]
struct Press {
    x: i32,
    y: i32,
    time: f64,
}

/// Quanto a carta anda com o dedo. Na ponta ela resiste, para se ver que acabou.
fn follow(dx: i32, has_next: bool) -> i32 {
    if has_next { dx } else { dx / 3 }
}

/// Soltar aqui troca de carta?
fn is_enough(dx: i32, time: f64, width: i32) -> bool {
    dx.abs() > width / PART || (time < FLICK && dx.abs() > FLICK_SLOP)
}

/// As posições vizinhas de `at`, com ela.
fn around(at: usize, count: usize) -> std::ops::Range<usize> {
    at.saturating_sub(1)..count.min(at + 2)
}

#[component]
pub(crate) fn CardViewer(viewer: Viewer) -> impl IntoView {
    let Viewer {
        modal, find, at, ..
    } = viewer;
    // Enquanto a janela fecha, a carta pode já ter saído.
    let card = Memo::new(move |old: Option<&Option<ViewedCard>>| {
        find.run(at.get()).or_else(|| old.cloned().flatten())
    });
    let name = Memo::new(move |_| {
        let card = card.read();
        card.as_ref().map_or_default(|card| card.name.clone())
    });
    view! {
        <Dialog modal title=name>
            <OpenCards viewer card name/>
        </Dialog>
    }
}

/// Existe enquanto a janela está aberta.
#[component]
fn OpenCards(viewer: Viewer, card: Memo<Option<ViewedCard>>, name: Memo<String>) -> impl IntoView {
    let Viewer {
        modal, cards, at, ..
    } = viewer;
    let stage = NodeRef::<html::Div>::new();
    let is_back = RwSignal::new(false);
    let count = Memo::new(move |_| cards.read().len());
    let place = Memo::new(move |_| {
        let at = at.read();
        cards.read().iter().position(|key| *key == *at)
    });
    let go = move |to: Option<usize>| {
        let Some(key) = to.and_then(|to| cards.read_untracked().get(to).cloned()) else {
            return;
        };
        if key == *at.read_untracked() {
            return;
        }
        at.set(key);
        is_back.set(false);
        // O "Virar" some com a carta que tinha verso, e levaria o foco.
        request_animation_frame(move || {
            let active = document().active_element();
            let is_lost = active.is_none_or(|active| active.tag_name() == "BODY");
            // A janela pode ter fechado neste meio-tempo.
            let stage = stage.try_get_untracked().flatten();
            if let Some(stage) = stage.filter(|_| is_lost) {
                let _ = stage.focus();
            }
        });
    };
    let previous = Memo::new(move |_| place.get()?.checked_sub(1));
    let next = Memo::new(move |_| Some(place.get()? + 1).filter(|next| *next < count.get()));

    // A carta saiu da lista: fica a que tomou o lugar dela.
    Effect::new(move |last: Option<usize>| {
        if let Some(place) = place.get() {
            return place;
        }
        let last = last.unwrap_or_default();
        let count = count.get();
        if count == 0 {
            modal.close();
        } else {
            go(Some(last.min(count - 1)));
        }
        last
    });

    let listener = window_event_listener(ev::keydown, move |event| {
        if event.ctrl_key() || event.alt_key() || event.meta_key() || event.shift_key() {
            return;
        }
        let to = match &*event.key() {
            "ArrowLeft" => previous.get_untracked(),
            "ArrowRight" => next.get_untracked(),
            "Home" => Some(0),
            "End" => count.get_untracked().checked_sub(1),
            _ => return,
        };
        event.prevent_default();
        go(to);
    });
    on_cleanup(move || listener.remove());

    let rest = RwSignal::new(at.get_untracked());
    let timer = StoredValue::new(None::<TimeoutHandle>);
    let stop = move || {
        if let Some(timer) = timer.try_update_value(Option::take).flatten() {
            timer.clear();
        }
    };
    Effect::new(move || {
        let at = at.get();
        stop();
        timer.set_value(set_timeout_with_handle(move || rest.set(at), REST).ok());
    });
    on_cleanup(stop);

    // Só a carta e as duas vizinhas existem na página.
    let shown = Memo::new(move |old: Option<&Vec<String>>| {
        let Some(place) = place.get() else {
            return old.cloned().unwrap_or_default();
        };
        let cards = cards.read();
        cards
            .get(around(place, cards.len()))
            .map_or_default(<[_]>::to_vec)
    });

    let press = StoredValue::new(None::<Press>);
    let drag = RwSignal::new(None::<i32>);
    let to_side = move |dx: i32| {
        if dx < 0 {
            next.get_untracked()
        } else {
            previous.get_untracked()
        }
    };
    // O mouse tem os botões. O gesto de voltar do Android sai da borda da tela, e a carta
    // fica longe dela; se ele tomar o dedo, chega um `pointercancel`.
    let on_down = move |event: ev::PointerEvent| {
        if event.is_primary() && event.pointer_type() != "mouse" {
            press.set_value(Some(Press {
                x: event.client_x(),
                y: event.client_y(),
                time: event.time_stamp(),
            }));
        }
    };
    let on_move = move |event: ev::PointerEvent| {
        let Some(from) = press.get_value().filter(|_| event.is_primary()) else {
            return;
        };
        let (dx, dy) = (event.client_x() - from.x, event.client_y() - from.y);
        if drag.read_untracked().is_none() {
            if dx.abs().max(dy.abs()) < SLOP {
                return;
            }
            if dy.abs() >= dx.abs() {
                press.set_value(None);
                return;
            }
            // Sem a captura, soltar fora da carta passaria despercebido.
            if let Some(stage) = stage.get_untracked() {
                let _ = stage.set_pointer_capture(event.pointer_id());
            }
        }
        drag.set(Some(follow(dx, to_side(dx).is_some())));
    };
    let on_up = move |event: ev::PointerEvent| {
        if !event.is_primary() {
            return;
        }
        let from = press.get_value();
        press.set_value(None);
        let is_dragging = drag.read_untracked().is_some();
        drag.set(None);
        if let (Some(from), Some(stage), true) = (from, stage.get_untracked(), is_dragging) {
            let dx = event.client_x() - from.x;
            if is_enough(dx, event.time_stamp() - from.time, stage.client_width()) {
                go(to_side(dx));
            }
        }
    };
    let on_cancel = move |event: ev::PointerEvent| {
        if event.is_primary() {
            press.set_value(None);
            drag.set(None);
        }
    };

    let slide = move |key: String| {
        let place_of = move |key: &String| shown.read().iter().position(|shown| shown == key);
        let offset = {
            let key = key.clone();
            Memo::new(move |old: Option<&i32>| {
                // Ao sair, fica onde estava.
                let places = place_of(&key).zip(place_of(&at.read()));
                let places = places.and_then(|(own, at)| {
                    Some((i32::try_from(own).ok()?, i32::try_from(at).ok()?))
                });
                places.map_or_else(|| old.copied().unwrap_or_default(), |(own, at)| own - at)
            })
        };
        // A imagem pedida fica: ir e voltar não a pede de novo.
        let is_due = {
            let key = key.clone();
            Memo::new(move |old: Option<&bool>| {
                old == Some(&true) || {
                    let (cards, rest) = (cards.read(), rest.read());
                    let find = |key: &String| cards.iter().position(|card| card == key);
                    find(&key)
                        .zip(find(&rest))
                        .is_some_and(|(own, rest)| own.abs_diff(rest) <= 1)
                }
            })
        };
        view! {
            <Slide
                card=Memo::new(move |_| viewer.find.run(key.clone()))
                offset
                is_due
                is_back
                drag
            />
        }
    };
    let spot = move || Some(format!("{} de {}", place.get()? + 1, count.get()));
    let turn = move || {
        let has_back = card.read().as_ref().is_some_and(|card| card.has_back);
        has_back.then(|| {
            view! {
                <Button
                    kind=ButtonKind::Outline
                    on_click=move || is_back.update(|is_back| *is_back = !*is_back)
                >
                    "Virar"
                </Button>
            }
        })
    };
    view! {
        <div
            node_ref=stage
            class="card-stage dialog-start"
            class:dragging=move || drag.read().is_some()
            tabindex="-1"
            autofocus
            on:pointerdown=on_down
            on:pointermove=on_move
            on:pointerup=on_up
            on:pointercancel=on_cancel
        >
            <For each=move || shown.get() key=String::clone children=slide/>
        </div>
        <div class="card-steps">
            {step_button("Carta anterior", icons::CHEVRON_LEFT, previous, Callback::new(go))}
            <p role="status" aria-atomic="true">
                <span class="unseen">{name} ", "</span>
                {spot}
            </p>
            {step_button("Próxima carta", icons::CHEVRON_RIGHT, next, Callback::new(go))}
        </div>
        <div class="dialog-buttons">
            {turn}
            <Button kind=ButtonKind::Ghost on_click=move || modal.close()>
                "Fechar"
            </Button>
        </div>
    }
}

/// Na ponta o botão se desliga por `aria-disabled`: com `disabled`, o navegador tiraria o
/// teclado de quem estava nele.
fn step_button(
    label: &'static str,
    icon: &'static str,
    to: Memo<Option<usize>>,
    go: Callback<Option<usize>>,
) -> AnyView {
    view! {
        <button
            type="button"
            class="icon-button"
            aria-label=label
            aria-disabled=move || to.read().is_none().to_string()
            on:click=move |_| go.run(to.get_untracked())
        >
            <Icon path=icon/>
        </button>
    }
    .into_any()
}

/// Uma carta no palco: a do meio é a que se vê, e as outras esperam dos lados.
#[component]
fn Slide(
    card: Memo<Option<ViewedCard>>,
    /// Quantas cartas à direita da que se vê.
    offset: Memo<i32>,
    is_due: Memo<bool>,
    is_back: RwSignal<bool>,
    drag: RwSignal<Option<i32>>,
) -> impl IntoView {
    let src = Memo::new(move |_| {
        let is_back = is_back.get() && offset.get() == 0;
        card_image(card.read().as_ref()?.printing.as_ref()?, LARGE, is_back)
    });
    // O endereço que não veio.
    let failed = RwSignal::new(None::<String>);
    let place = move || {
        let dx = drag.get().unwrap_or_default();
        format!(
            "translateX(calc({} * (100% + 16px) + {dx}px))",
            offset.get()
        )
    };
    let face = move || {
        let src = src.get();
        if src.is_some() && src != *failed.read() {
            let kept = src.clone();
            let src = move || is_due.get().then(|| src.clone());
            return view! {
                <img
                    class="card-large"
                    src=src
                    alt=""
                    draggable="false"
                    on:error=move |_| failed.set(kept.clone())
                />
            }
            .into_any();
        }
        let text = if src.is_some() {
            "A imagem não chegou."
        } else {
            "Sem imagem desta carta."
        };
        let name = card.read().as_ref().map(|card| card.name.clone());
        view! {
            <div class="card-large card-blank">
                <strong>{name}</strong>
                <span>{text}</span>
            </div>
        }
        .into_any()
    };
    view! {
        <div
            class="card-slide"
            style:transform=place
            aria-hidden=move || (offset.get() != 0).to_string()
        >
            {face}
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::{around, follow, is_enough};

    #[test]
    fn only_the_neighbours_are_shown() {
        assert_eq!(around(0, 1), 0..1);
        assert_eq!(around(0, 5), 0..2);
        assert_eq!(around(2, 5), 1..4);
        assert_eq!(around(4, 5), 3..5);
    }

    #[test]
    fn a_short_slow_drag_goes_back() {
        assert!(!is_enough(70, 600.0, 300));
        assert!(is_enough(-80, 600.0, 300));
        // O puxão rápido troca antes.
        assert!(is_enough(-40, 120.0, 300));
        assert!(!is_enough(20, 120.0, 300));
    }

    #[test]
    fn the_card_resists_at_the_end() {
        assert_eq!(follow(-90, true), -90);
        assert_eq!(follow(-90, false), -30);
    }
}
