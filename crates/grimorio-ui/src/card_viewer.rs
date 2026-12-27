//! A carta ampliada, e o passar de uma para outra: pelas setas do teclado, pelos botões
//! e, no toque, arrastando para o lado.
//!
//! Não sabe de onde vêm as cartas: recebe as chaves delas, na ordem da tela, e como achar
//! cada uma. O que há na janela vem num pedaço à parte, pedido quando a lista já está na tela:
//! antes dele, ela abre com o nome da carta e a espera.

#![expect(unreachable_pub, reason = "a macro component troca pub(crate) por pub")]

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use leptos::{
    ev, html,
    leptos_dom::helpers::TimeoutHandle,
    prelude::*,
    wasm_bindgen::{JsCast, closure::Closure},
    web_sys,
};

use crate::{
    add_card::focus_on,
    deck_code::{Code, ViewerCode},
    dialogs::Placement,
    icons,
    images::{LARGE, card_image},
    modal::Modal,
    part_window::PartWindow,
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
/// Quanto a página fica livre, com a lista na tela, antes de se pedir o pedaço da janela.
const EARLY: Duration = Duration::from_millis(500);

/// O que se mostra de uma carta.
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
    /// A carta em que se parou: ela e as vizinhas têm a imagem pedida.
    rest: RwSignal<String>,
    is_back: RwSignal<bool>,
    /// Por que a carta em que se está não tem imagem. Vazio, ela tem.
    missing: RwSignal<String>,
    /// Os endereços que não vieram. Cada um sai quando a imagem chega.
    failed: RwSignal<Vec<String>>,
}

impl Viewer {
    pub(crate) fn new(
        cards: Memo<Vec<String>>,
        find: impl Fn(String) -> Option<ViewedCard> + Send + Sync + 'static,
    ) -> Self {
        Self::new_at(RwSignal::new(String::new()), cards, find)
    }

    /// Com o `at` de quem chama, que monta a ordem sabendo em que carta se está.
    pub(crate) fn new_at(
        at: RwSignal<String>,
        cards: Memo<Vec<String>>,
        find: impl Fn(String) -> Option<ViewedCard> + Send + Sync + 'static,
    ) -> Self {
        Self {
            modal: Modal::new(),
            cards,
            find: Callback::new(find),
            at,
            rest: RwSignal::new(String::new()),
            is_back: RwSignal::new(false),
            missing: RwSignal::new(String::new()),
            failed: RwSignal::new(Vec::new()),
        }
    }

    pub(crate) fn open(self, key: String) {
        self.rest.set(key.clone());
        self.at.set(key);
        self.is_back.set(false);
        self.modal.open_in_place();
    }

    pub(crate) fn is_open(self) -> bool {
        self.modal.is_open()
    }

    pub(crate) fn close(self) {
        self.modal.close();
    }

    /// Roda `action` quando a janela fecha, com a chave da carta em que se parou.
    pub(crate) fn on_closed(self, action: impl Fn(String) + 'static) {
        self.modal
            .on_closed(move || action(self.at.get_untracked()));
    }

    /// As chaves das cartas, na ordem em que se passa de uma para outra.
    pub(crate) fn order(self) -> Vec<String> {
        self.cards.get_untracked()
    }

    fn place_of(self, key: &str) -> Option<usize> {
        self.cards.read().iter().position(|card| card == key)
    }

    /// O lugar da carta em que se está. `None` se ela saiu da lista.
    fn place(self) -> Option<usize> {
        self.place_of(&self.at.read())
    }

    /// O lugar a `by` cartas daqui, se houver.
    fn beside(self, by: isize) -> Option<usize> {
        let place = self.place()?.checked_add_signed(by)?;
        (place < self.cards.read().len()).then_some(place)
    }

    fn card(self, place: usize) -> Option<ViewedCard> {
        let key = self.cards.read().get(place).cloned()?;
        self.find.run(key)
    }

    fn go(self, to: Option<usize>) {
        let key = to.and_then(|to| self.cards.read_untracked().get(to).cloned());
        let Some(key) = key.filter(|key| *key != *self.at.read_untracked()) else {
            return;
        };
        self.at.set(key);
        self.is_back.set(false);
        // O "Virar" some com a carta que tinha verso, e levaria o foco.
        request_animation_frame(|| {
            let active = document().active_element();
            if active.is_none_or(|active| active.tag_name() == "BODY") {
                focus_on(".card-stage");
            }
        });
    }

    /// A imagem deste endereço não veio?
    fn has_failed(self, src: &str) -> bool {
        self.failed.read().iter().any(|failed| failed == src)
    }

    fn step(self, by: isize) {
        self.go(untrack(|| self.beside(by)));
    }
}

/// O dedo na carta.
#[derive(Clone, Copy)]
struct Press {
    x: i32,
    y: i32,
    time: f64,
    /// Já se sabe que é para o lado.
    is_drag: bool,
}

/// Quanto a carta anda com o dedo. Na ponta ela resiste, para se ver que acabou.
fn follow(dx: i32, has_next: bool) -> i32 {
    if has_next { dx } else { dx / 3 }
}

/// Soltar aqui troca de carta?
fn is_enough(dx: i32, time: f64, width: i32) -> bool {
    dx.abs() > width / PART || (time < FLICK && dx.abs() > FLICK_SLOP)
}

/// Para onde o dedo puxa: para a esquerda vem a próxima.
fn side(dx: i32) -> isize {
    if dx < 0 { 1 } else { -1 }
}

/// De que lado do lugar `at` fica o quadro `frame`: -1, 0 ou 1. São três, e cada um
/// continua com a mesma carta quando se anda uma: só o que ficou para trás troca.
fn frame_side(frame: usize, at: usize) -> i32 {
    match (frame + 3 - at % 3) % 3 {
        0 => 0,
        1 => 1,
        _ => -1,
    }
}

/// O quadro anda à vista ao ir do lugar `before` para o `at`? Num salto, não: a carta viria
/// de um lado qualquer. E o que ficou para trás troca de lado sem passar pela frente.
fn slides(frame: usize, before: usize, at: usize) -> bool {
    before.abs_diff(at) <= 1 && frame_side(frame, before) * frame_side(frame, at) >= 0
}

#[component]
pub(crate) fn CardViewer(
    viewer: Viewer,
    /// O que se pode fazer com a carta, entre ela e os botões.
    #[prop(optional)]
    more: Option<Callback<(), AnyView>>,
    /// Já há cartas na tela? É quando o pedaço da janela se pede.
    has_cards: Memo<bool>,
    /// Roda se o conteúdo chega com a janela já aberta, e troca o que está embaixo do dedo.
    #[prop(optional)]
    on_late: Option<fn()>,
) -> impl IntoView {
    // Enquanto a janela fecha, a carta pode já ter saído.
    let name = Memo::new(move |old: Option<&String>| {
        let card = viewer.find.run(viewer.at.get());
        card.map(|card| card.name)
            .or_else(|| old.cloned())
            .unwrap_or_default()
    });
    keep_place(viewer);
    let code = expect_context::<ViewerCode>();
    let body = RwSignal::new(None::<ViewFn>);
    Effect::new(move || {
        if let Code::Ready(view) = code.get() {
            if let Some(on_late) = on_late.filter(|_| untrack(|| viewer.is_open())) {
                on_late();
            }
            body.set(Some(ViewFn::from(move || view(viewer, name, more))));
        }
    });
    Effect::new(move || {
        if has_cards.get() {
            // Quem abriu a janela antes já o pediu, e "Tentar de novo" é com a pessoa.
            let load = move || {
                if matches!(untrack(|| code.get()), Code::Loading) {
                    code.load();
                }
            };
            let timer = set_timeout_with_handle(load, EARLY).ok();
            on_cleanup(move || {
                if let Some(timer) = timer {
                    timer.clear();
                }
            });
        }
    });
    view! {
        <PartWindow
            modal=viewer.modal
            title=name
            placement=Placement::Card
            what="a carta"
            error=Signal::derive(move || code.error())
            load=Callback::new(move |()| code.load())
            body
        />
    }
}

/// A carta saiu da lista: fica a que tomou o lugar dela. Vale também antes de o conteúdo chegar,
/// senão ele não saberia onde se estava.
fn keep_place(viewer: Viewer) {
    Effect::new(move |last: Option<Option<usize>>| {
        if !viewer.is_open() {
            return None;
        }
        if let Some(place) = viewer.place() {
            return Some(place);
        }
        let last = last.flatten().unwrap_or_default();
        match viewer.cards.read().len().checked_sub(1) {
            Some(end) => viewer.go(Some(last.min(end))),
            None => viewer.close(),
        }
        Some(last)
    });
}

/// O que há na janela, enquanto ela está aberta.
pub(crate) fn open_cards(
    viewer: Viewer,
    name: Memo<String>,
    more: Option<Callback<(), AnyView>>,
) -> AnyView {
    let Viewer {
        modal,
        cards,
        at,
        rest,
        is_back,
        ..
    } = viewer;

    let listener = window_event_listener(ev::keydown, move |event| {
        // Por trás de outra janela a carta não troca: o que se decide nela é desta.
        if !modal.is_top()
            || event.ctrl_key()
            || event.alt_key()
            || event.meta_key()
            || event.shift_key()
        {
            return;
        }
        // Num campo, as setas andam no que se escreve.
        let target = event.target();
        let target = target.and_then(|target| target.dyn_into::<web_sys::Element>().ok());
        if target.is_some_and(|target| target.tag_name() == "INPUT") {
            return;
        }
        match &*event.key() {
            "ArrowLeft" => viewer.step(-1),
            "ArrowRight" => viewer.step(1),
            "Home" => viewer.go(Some(0)),
            "End" => viewer.go(cards.read_untracked().len().checked_sub(1)),
            _ => return,
        }
        event.prevent_default();
    });
    on_cleanup(move || listener.remove());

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

    let spot = move || Some(format!("{} de {}", viewer.place()? + 1, cards.read().len()));
    let has_back = Memo::new(move |_| {
        let card = viewer.find.run(at.get());
        card.is_some_and(|card| card.has_back)
    });
    let turn = move || {
        has_back.get().then(|| {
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
        {stage(viewer)}
        <div class="card-steps">
            {step_button(viewer, "Carta anterior", icons::CHEVRON_LEFT, -1)}
            <p role="status" aria-atomic="true">
                <span class="unseen">{name} ", " {viewer.missing}</span>
                {spot}
            </p>
            {step_button(viewer, "Próxima carta", icons::CHEVRON_RIGHT, 1)}
        </div>
        {more.map(|more| more.run(()))}
        <div class="dialog-buttons">
            {turn}
            <Button kind=ButtonKind::Ghost on_click=move || modal.close()>
                "Fechar"
            </Button>
        </div>
    }
    .into_any()
}

/// Na ponta o botão se desliga por `aria-disabled`: com `disabled`, o navegador tiraria o
/// teclado de quem estava nele.
fn step_button(viewer: Viewer, label: &'static str, icon: &'static str, by: isize) -> AnyView {
    view! {
        <button
            type="button"
            class="icon-button"
            aria-label=label
            aria-disabled=move || viewer.beside(by).is_none().to_string()
            on:click=move |_| viewer.step(by)
        >
            <Icon path=icon/>
        </button>
    }
    .into_any()
}

/// Acompanha a ampliação da página por pinça. Com ela, o dedo move a vista, e não a carta:
/// o CSS devolve o gesto ao navegador.
fn watch_zoom(stage: NodeRef<html::Div>) -> Arc<AtomicBool> {
    let is_zoomed = Arc::new(AtomicBool::new(false));
    let Some(viewport) = window().visual_viewport() else {
        return is_zoomed;
    };
    let update = {
        let (is_zoomed, viewport) = (is_zoomed.clone(), viewport.clone());
        move || {
            let is_on = viewport.scale() > 1.01;
            is_zoomed.store(is_on, Ordering::Relaxed);
            if let Some(stage) = stage.try_get_untracked().flatten() {
                let _ = stage.class_list().toggle_with_force("zoomed", is_on);
            }
        }
    };
    let on_resize = Closure::<dyn Fn()>::new(update.clone());
    viewport.set_onresize(Some(on_resize.as_ref().unchecked_ref()));
    // Já ampliada ao abrir.
    Effect::new(move || {
        stage.track();
        update();
    });
    let kept = StoredValue::new_local((viewport, on_resize));
    on_cleanup(move || {
        kept.try_update_value(|(viewport, _)| viewport.set_onresize(None));
    });
    is_zoomed
}

/// A carta e as duas vizinhas, e o arrastar para o lado. O que anda com o dedo muda direto
/// no elemento: é um número por quadro, e só o CSS o usa.
fn stage(viewer: Viewer) -> AnyView {
    let node = NodeRef::<html::Div>::new();
    let press = StoredValue::new(None::<Press>);
    let drag = move |dx: Option<i32>| {
        if let Some(stage) = node.get_untracked() {
            let _ = stage
                .class_list()
                .toggle_with_force("dragging", dx.is_some());
            let dx = format!("{}px", dx.unwrap_or_default());
            let _ = web_sys::HtmlElement::style(&stage).set_property("--drag", &dx);
        }
    };
    let is_zoomed = watch_zoom(node);
    // O mouse tem os botões. O gesto de voltar do Android sai da borda da tela, e a carta
    // fica longe dela; se ele tomar o dedo, chega um `pointercancel`.
    let on_down = move |event: ev::PointerEvent| {
        let is_zoomed = is_zoomed.load(Ordering::Relaxed);
        if event.is_primary() && event.pointer_type() != "mouse" && !is_zoomed {
            press.set_value(Some(Press {
                x: event.client_x(),
                y: event.client_y(),
                time: event.time_stamp(),
                is_drag: false,
            }));
        }
    };
    let on_move = move |event: ev::PointerEvent| {
        let Some(from) = press.get_value().filter(|_| event.is_primary()) else {
            return;
        };
        let (dx, dy) = (event.client_x() - from.x, event.client_y() - from.y);
        if !from.is_drag {
            if dx.abs().max(dy.abs()) < SLOP {
                return;
            }
            let is_drag = dx.abs() > dy.abs();
            press.set_value(is_drag.then_some(Press { is_drag, ..from }));
            if !is_drag {
                return;
            }
            // Sem a captura, soltar fora da carta passaria despercebido.
            if let Some(stage) = node.get_untracked() {
                let _ = stage.set_pointer_capture(event.pointer_id());
            }
        }
        let has_next = untrack(|| viewer.beside(side(dx))).is_some();
        drag(Some(follow(dx, has_next)));
    };
    let on_end = move |event: &ev::PointerEvent, is_up: bool| {
        let from = press.get_value().filter(|_| event.is_primary());
        let Some(from) = from else {
            return;
        };
        press.set_value(None);
        drag(None);
        let width = node.get_untracked().map_or(0, |stage| stage.client_width());
        let dx = event.client_x() - from.x;
        if is_up && from.is_drag && is_enough(dx, event.time_stamp() - from.time, width) {
            viewer.step(side(dx));
        }
    };
    view! {
        <div
            node_ref=node
            class="card-stage dialog-start"
            tabindex="-1"
            autofocus
            on:pointerdown=on_down
            on:pointermove=on_move
            on:pointerup=move |event| on_end(&event, true)
            on:pointercancel=move |event| on_end(&event, false)
        >
            {frame(viewer, 0)}
            {frame(viewer, 1)}
            {frame(viewer, 2)}
        </div>
    }
    .into_any()
}

/// Um dos três quadros do palco.
fn frame(viewer: Viewer, frame: usize) -> AnyView {
    // Se a carta saiu da lista, fica onde estava até outra tomar o lugar.
    let at =
        Memo::new(move |old: Option<&usize>| viewer.place().or(old.copied()).unwrap_or_default());
    let place = move || match frame_side(frame, at.get()) {
        0 => Some(at.get()),
        1 => Some(at.get() + 1),
        _ => at.get().checked_sub(1),
    };
    let src = Memo::new(move |_| {
        let printing = viewer.card(place()?)?.printing?;
        let is_back = viewer.is_back.get() && frame_side(frame, at.get()) == 0;
        card_image(&printing, LARGE, is_back)
    });
    // A imagem já pedida fica, e a outra espera a pessoa parar.
    let asked = Memo::new(move |old: Option<&Option<String>>| {
        let src = src.get();
        let is_near = || {
            let rest = viewer.place_of(&viewer.rest.read());
            place()
                .zip(rest)
                .is_some_and(|(place, rest)| place.abs_diff(rest) <= 1)
        };
        src.filter(|src| old.and_then(Option::as_ref) == Some(src) || is_near())
    });
    let front = Memo::new(move |_| (frame_side(frame, at.get()) == 0).then(|| at.get()));
    let image = large_image(viewer, asked, front);
    let missing = move || match src.get() {
        None => "Sem imagem desta carta.",
        Some(src) if viewer.has_failed(&src) => "A imagem não chegou.",
        Some(_) => "",
    };
    // Quem ouve a tela ouve também isto, só da carta em que está.
    Effect::new(move || {
        if frame_side(frame, at.get()) == 0 {
            let mut text = missing().to_owned();
            if !text.is_empty() {
                text.push(' ');
            }
            viewer.missing.set(text);
        }
    });
    let blank = move || {
        let text = Some(missing()).filter(|text| !text.is_empty())?;
        let name = viewer.card(place()?)?.name;
        Some(view! {
            <div class="card-blank">
                <strong>{name}</strong>
                <span>{text}</span>
            </div>
        })
    };
    let before = AtomicUsize::new(at.get_untracked());
    let class = move || {
        // Parada a pessoa, o salto acabou, e o arrasto volta a deslizar.
        viewer.rest.track();
        let at = at.get();
        let is_smooth = slides(frame, before.swap(at, Ordering::Relaxed), at);
        match (frame_side(frame, at), is_smooth) {
            (0, true) => "card-frame",
            (0, false) => "card-frame jump",
            (1, true) => "card-frame after",
            (1, false) => "card-frame after jump",
            (_, true) => "card-frame before",
            (_, false) => "card-frame before jump",
        }
    };
    view! {
        <div class=class aria-hidden=move || (frame_side(frame, at.get()) != 0).to_string()>
            // Antes da imagem: é por vir depois dele que o CSS a esconde.
            {blank}
            {image}
        </div>
    }
    .into_any()
}

/// A imagem de um quadro. `front` é o lugar da carta dele quando é nela que a pessoa está.
fn large_image(viewer: Viewer, asked: Memo<Option<String>>, front: Memo<Option<usize>>) -> AnyView {
    // De volta à carta, a que falhou é pedida de novo: o endereço é o mesmo, e o navegador só
    // tenta se mandado. O aviso fica até ela chegar.
    let image = NodeRef::<html::Img>::new();
    Effect::new(move || {
        if front.read().is_none() {
            return;
        }
        let src = asked.get_untracked();
        let src = src.filter(|src| untrack(|| viewer.has_failed(src)));
        if let (Some(image), Some(src)) = (image.get_untracked(), src) {
            image.set_src(&src);
        }
    });
    let on_error = move |_| {
        let src = asked.get_untracked();
        if let Some(src) = src.filter(|src| untrack(|| !viewer.has_failed(src))) {
            viewer.failed.update(|failed| failed.push(src));
        }
    };
    let on_load = move |_| {
        let src = asked.get_untracked();
        if let Some(src) = src.filter(|src| untrack(|| viewer.has_failed(src))) {
            viewer
                .failed
                .update(|failed| failed.retain(|other| *other != src));
        }
    };
    view! {
        <img
            node_ref=image
            class="card-large"
            src=asked
            alt=""
            draggable="false"
            on:error=on_error
            on:load=on_load
        />
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use super::{follow, frame_side, is_enough, side, slides};

    #[test]
    fn a_step_keeps_the_card_of_two_frames() {
        // A carta de cada quadro, com a pessoa no lugar `at`.
        let shown = |at: usize| {
            [0, 1, 2].map(|frame| match frame_side(frame, at) {
                0 => Some(at),
                1 => Some(at + 1),
                _ => at.checked_sub(1),
            })
        };
        assert_eq!(shown(0), [Some(0), Some(1), None]);
        assert_eq!(shown(1), [Some(0), Some(1), Some(2)]);
        assert_eq!(shown(2), [Some(3), Some(1), Some(2)]);
        assert_eq!(shown(3), [Some(3), Some(4), Some(2)]);
    }

    #[test]
    fn only_a_step_slides() {
        let sliding = |before, at| [0, 1, 2].map(|frame| slides(frame, before, at));
        // O quadro 0 fica para trás ao ir de 1 para 2, e o 1 ao voltar de 3 para 2.
        assert_eq!(sliding(1, 2), [false, true, true]);
        assert_eq!(sliding(3, 2), [true, false, true]);
        // End e Home, com 3 e com 6 cartas.
        for (before, at) in [(0, 2), (2, 0), (0, 5), (5, 0)] {
            assert_eq!(sliding(before, at), [false; 3]);
        }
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
        assert_eq!((side(-90), follow(-90, true)), (1, -90));
        assert_eq!((side(90), follow(90, false)), (-1, 30));
    }
}
