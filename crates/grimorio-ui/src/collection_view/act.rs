//! O que a pessoa toca para mudar a coleção: o "− n +", a seleção de várias e
//! a barra do desfazer.

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use grimorio_core::collection::{CollectionCard, Totals};
use leptos::{
    ev,
    prelude::*,
    wasm_bindgen::{JsCast, closure::Closure},
    web_sys,
};

use super::{
    Screen,
    change::{Change, Edits, Line, Typed, Words, focus_bar, is_saving, wanted},
    places::say_lost,
    ready,
};
use crate::{
    Notices,
    collection_list::{Cards, by_key, copies, counted},
    filters::mark_button,
    icons,
    modal::Modal,
    parts::{Button, ButtonKind, Icon, MAX_QUANTITY, typed_quantity},
    row_window::focus_in_place,
};

/// O nome da carta ou, de várias, quantas são.
pub(super) fn what(cards: &[CollectionCard]) -> String {
    match cards {
        [card] => card.shown_name().to_owned(),
        _ => amount(cards),
    }
}

/// "2 cartas e 1 proxy".
fn amount(cards: &[CollectionCard]) -> String {
    let Totals {
        copies, proxies, ..
    } = copies(cards);
    let cards = counted(copies, "carta", "cartas");
    match proxies {
        0 => cards,
        proxies => {
            let proxies = counted(proxies, "proxy", "proxies");
            if copies == 0 {
                proxies
            } else {
                format!("{cards} e {proxies}")
            }
        }
    }
}

/// Uma linha se chama pelo nome da carta, no singular.
pub(super) fn is_one(cards: &[CollectionCard]) -> bool {
    let Totals {
        copies, proxies, ..
    } = copies(cards);
    cards.len() == 1 || copies + proxies == 1
}

/// O que se diz quando elas voltam ao que eram.
pub(super) fn back(screen: Screen, cards: &[CollectionCard], name: &str, is_one: bool) -> String {
    let verb = if is_one { "voltou" } else { "voltaram" };
    let from = cards.first().and_then(|card| card.location.as_ref());
    if cards.iter().any(|card| card.location.as_ref() != from) {
        return format!("{name} {verb} para onde estavam");
    }
    match untrack(|| screen.place_name(from)) {
        Some(place) => format!("{name} {verb} para {place}"),
        None if is_one => format!("{name} voltou a ficar sem local"),
        None => format!("{name} voltaram a ficar sem local"),
    }
}

/// Um botão que fica parado enquanto não `can`. Continua com o foco: `disabled` o tiraria.
fn still_button(
    class: &'static str,
    spoken: Option<&'static str>,
    can: Signal<bool>,
    run: impl Fn() + 'static,
    inside: impl IntoView + 'static,
) -> AnyView {
    view! {
        <button
            type="button"
            class=class
            aria-label=spoken
            aria-disabled=move || (!can.get()).to_string()
            on:click=move |_| {
                if can.get_untracked() {
                    run();
                }
            }
        >
            {inside.into_any()}
        </button>
    }
    .into_any()
}

/// A última mudança ainda não tem resposta, ou não se sabe se ela entrou. Só aparece se demora.
pub(super) fn saving(edits: Edits) -> impl Fn() -> Option<AnyView> + Copy {
    move || {
        let text = if is_saving() {
            "Gravando…"
        } else if edits.is_doubtful.get() {
            "Lendo de novo…"
        } else {
            return None;
        };
        Some(view! { <span class="slow">{text}</span> }.into_any())
    }
}

/// O número escrito pode ser gravado agora? Ele é um número que vale, e nada mais se grava.
fn can_save(edits: Edits, id: &str) -> bool {
    let is_number = edits
        .text(id)
        .is_some_and(|text| typed_quantity(&text).is_some());
    is_number && edits.is_free()
}

/// Por que o número escrito não pode ser gravado agora.
fn why_not(edits: Edits, id: &str) -> Option<AnyView> {
    let text = edits.text(id)?;
    if !text.trim().is_empty() && typed_quantity(&text).is_none() {
        return Some("De\u{a0}0 a\u{a0}9999".into_any());
    }
    (!edits.is_free()).then(|| saving(edits)()).flatten()
}

/// Grava o número escrito nesta linha, se ela ainda tem o que se via. Diz se o pediu.
fn save(screen: Screen, id: &str, is_first: bool) -> bool {
    let edits = screen.edits();
    if !untrack(|| can_save(edits, id)) {
        return false;
    }
    let Some(typed) = edits.typed.try_update(Option::take).flatten() else {
        return false;
    };
    if untrack(|| number(screen, id)) != Some(typed.was) {
        Edits::refuse(
            typed,
            "Nada foi mudado: a carta mudou enquanto você escrevia. Confira o número de agora.",
        );
        return false;
    }
    let to = typed_quantity(&typed.text).filter(|to| *to != typed.was);
    if let Some(to) = to {
        ask(screen, id, to, is_first);
    }
    to.is_some()
}

/// A pessoa foi fazer outra coisa, ou a linha saiu dali: o que estava escrito não vale.
fn abandon(screen: Screen) {
    let Some(typed) = screen.edits().typed.try_update(Option::take).flatten() else {
        return;
    };
    let now = untrack(|| number(screen, &typed.id));
    let is_same = now.is_some() && typed_quantity(&typed.text) == now;
    if !typed.text.trim().is_empty() && !is_same {
        Edits::refuse(
            typed,
            "Nada foi mudado: o número que você escreveu não foi gravado. Para gravar, toque no \
             sinal de certo ou em Enter.",
        );
    }
}

/// O número desta linha: o que já se pediu, ou o do banco.
fn number(screen: Screen, id: &str) -> Option<u32> {
    wanted(id).or_else(|| Some(screen.card(id)?.quantity))
}

fn ask(screen: Screen, id: &str, to: u32, is_first: bool) {
    let Some(card) = untrack(|| screen.card(id)) else {
        return;
    };
    let was = vec![Line::of(&card)];
    let name = card.shown_name().to_owned();
    let change = Change::Count {
        card: card.id,
        from: card.quantity,
        to,
        is_first,
    };
    if to == 0 {
        quiet();
    }
    screen.edits().push(change, name, Words::default(), was);
}

/// Larga o número escrito quando o campo dele deixa de estar à vista, e só então.
pub(super) fn watch_typed(screen: Screen) {
    let edits = screen.edits();
    Effect::new(move || {
        let Some((id, is_row)) = edits
            .typed
            .with(|typed| typed.as_ref().map(|typed| (typed.id.clone(), typed.is_row)))
        else {
            return;
        };
        let is_viewing = screen.viewer.get_value().is_open();
        let is_there = if is_row {
            screen.listed.track();
            // Enquanto a lista se lê de novo, não se sabe.
            let is_read = ready(&screen.read.read()).is_some();
            let is_listed = !is_read || screen.spot(&id).is_some();
            let is_stepping = screen.stepping.read().as_ref() == Some(&id);
            is_listed && is_stepping && !is_viewing && !screen.picking.is_open()
        } else {
            let is_covered = screen.moving().is_open() || screen.editing().is_open();
            is_viewing && *edits.at.read() == id && !is_covered
        };
        if !is_there {
            abandon(screen);
        }
    });
    on_cleanup(move || abandon(screen));
}

/// O sinal de mais, que recebe o foco. Pelo nome: "Gravar" toma o lugar dele.
const PLUS: &str = ".line-steps button[aria-label='Uma a mais']";

thread_local! {
    /// O grupo em que um botão acabou de dar lugar a um sinal, e até quando os sinais dele param.
    static RESTING: RefCell<(String, f64)> = const { RefCell::new((String::new(), 0.0)) };
}

/// O grupo de sinais: o da linha, ou o da carta ampliada, que é um só, seja qual for a carta.
fn group(id: &str, is_row: bool) -> &str {
    if is_row { id } else { "" }
}

fn is_resting(group: &str) -> bool {
    RESTING.with_borrow(|(resting, until)| resting == group && TAPPED_AT.get() < *until)
}

/// O botão tocado dá lugar a um sinal: o foco fica ali, e o toque que sobra nele não vale.
fn stay(id: &str, is_row: bool) {
    RESTING.set((group(id, is_row).to_owned(), now() + PAUSE));
    let steps = if is_row {
        format!("[data-key=\"{id}\"]")
    } else {
        ".card-change".to_owned()
    };
    request_animation_frame(move || {
        focus_in_place(&format!("{steps} {PLUS}"));
    });
}

/// A quantidade entre os dois sinais, na linha ou na carta ampliada. Cada toque num sinal grava. O
/// número escrito só com "Gravar" ou Enter: até lá, os sinais dão lugar a "Cancelar" e "Gravar".
pub(super) fn steps(screen: Screen, id: Signal<String>, is_row: bool) -> AnyView {
    let edits = screen.edits();
    // A mudança gravada diz de novo qual é a carta ampliada, e pode ser a mesma.
    let id: Signal<String> = Memo::new(move |_| id.get()).into();
    let quantity = Memo::new(move |old: Option<&u32>| {
        // Enquanto a linha sai da página.
        let quantity = number(screen, &id.read()).or(old.copied());
        quantity.unwrap_or_default()
    });
    let is_first = StoredValue::new(true);
    Effect::new(move || {
        id.track();
        is_first.set_value(true);
    });
    // A linha e o número que se viam quando o dedo desceu. O teclado não tem.
    let pressed = StoredValue::new(None::<(String, u32)>);
    let step = move |is_more: bool| {
        let id = id.get_untracked();
        let from = quantity.get_untracked();
        let pressed = pressed.get_value().filter(|_| HAS_FINGER.get());
        let is_loose = pressed.is_some_and(|pressed| {
            is_resting(group(&id, is_row)) || pressed.0 != id || pressed.1 != from
        });
        if is_loose || untrack(|| number(screen, &id)) != Some(from) {
            return;
        }
        let to = if is_more {
            // Duas linhas que se juntam podem ter mais do que se escreve.
            from.max(MAX_QUANTITY.min(from.saturating_add(1)))
        } else {
            from.saturating_sub(1)
        };
        if to != from {
            ask(screen, &id, to, is_first.get_value());
            is_first.set_value(false);
        }
    };
    let accept = move || {
        if save(screen, &id.get_untracked(), is_first.get_value()) {
            is_first.set_value(false);
        }
    };
    let cancel = move || edits.typed.set(None);
    let is_writing = Memo::new(move |_| edits.text(&id.read()).is_some());
    let button = move |is_more: bool| {
        let class = "button outline";
        if !is_writing.get() {
            let can = Signal::derive(move || edits.may_count(&id.read()));
            let (spoken, text) = if is_more {
                ("Uma a mais", "+")
            } else {
                ("Uma a menos", "−")
            };
            let run = move || step(is_more);
            return still_button(class, Some(spoken), can, run, text);
        }
        let (class, spoken, path) = if is_more {
            ("button primary", "Gravar quantidade", icons::CHECK)
        } else {
            (class, "Cancelar a escrita", icons::CLOSE)
        };
        let can = Signal::derive(move || !is_more || can_save(edits, &id.read()));
        let run = move || {
            if is_more {
                accept();
            } else {
                cancel();
            }
            stay(&id.get_untracked(), is_row);
        };
        still_button(class, Some(spoken), can, run, view! { <Icon path/> })
    };
    let on_key = move |event: ev::KeyboardEvent| {
        if matches!(event.key().as_str(), "Enter" | " ") {
            pressed.set_value(None);
            // A tecla segurada passaria do botão ao sinal que toma o lugar dele.
            if event.repeat() {
                event.prevent_default();
            }
        }
        // O primeiro Escape larga o que se escreve, e só o seguinte fecha.
        if event.key() == "Escape" && is_writing.get_untracked() {
            event.prevent_default();
            event.stop_propagation();
            cancel();
        }
    };
    view! {
        <div
            class="line-steps"
            role="group"
            aria-label="Quantidade"
            on:pointerdown=move |_| {
                pressed.set_value(Some((id.get_untracked(), quantity.get_untracked())));
            }
            on:click=move |_| pressed.set_value(None)
            on:keydown=on_key
        >
            {move || button(false)}
            {count_field(screen, id, quantity, is_row, accept)}
            {move || button(true)}
            <span class="steps-why" role="status">
                {move || why_not(edits, &id.read())}
            </span>
        </div>
    }
    .into_any()
}

/// O campo do número. O que se escreve fica com a tela: a linha que muda de trecho se desenha de
/// novo.
fn count_field(
    screen: Screen,
    id: Signal<String>,
    quantity: Memo<u32>,
    is_row: bool,
    accept: impl Fn() + 'static,
) -> AnyView {
    let edits = screen.edits();
    let write = move |text: String| {
        let id = id.get_untracked();
        let is_mine = |typed: &Typed| typed.id == id && typed.is_row == is_row;
        if edits
            .typed
            .with_untracked(|typed| typed.as_ref().is_some_and(is_mine))
        {
            edits.typed.update(|typed| {
                if let Some(typed) = typed {
                    typed.text = text;
                }
            });
            return;
        }
        abandon(screen);
        let name = untrack(|| screen.card(&id)).map(|card| card.shown_name().to_owned());
        edits.typed.set(Some(Typed {
            id,
            is_row,
            name: name.unwrap_or_default(),
            was: quantity.get_untracked(),
            text,
        }));
    };
    let text = move || edits.text(&id.read());
    view! {
        <input
            class="field"
            type="text"
            inputmode="numeric"
            enterkeyhint="done"
            autocomplete="off"
            aria-label="Quantidade"
            // O foco volta para cá, e não para a linha, se ela muda de lugar no meio da escrita.
            data-keeps-focus=move || text().map(|_| "")
            prop:value=move || text().unwrap_or_else(|| quantity.get().to_string())
            on:input:target=move |event| write(event.target().value())
            on:keydown=move |event| {
                if event.key() == "Enter" && !event.repeat() {
                    accept();
                }
            }
        />
    }
    .into_any()
}

/// O número da linha, que o toque troca pelo "− n +".
pub(super) fn line_number(
    screen: Screen,
    id: String,
    card: Memo<Option<CollectionCard>>,
) -> AnyView {
    let Screen {
        stepping, picking, ..
    } = screen;
    let line = StoredValue::new(id.clone());
    let mine = id.clone();
    let is_open = Memo::new(move |_| stepping.read().as_ref() == Some(&mine));
    let quantity = move || card.read().as_ref().map(|card| card.quantity);
    // O que se pediu, até o banco responder. A seleção conta o que ele tem.
    let asked = move || line.with_value(|line| wanted(line)).or_else(quantity);
    let spoken = move || {
        let copies = asked()?;
        let card = card.read();
        let card = card.as_ref()?;
        let copies = counted(copies.into(), "cópia", "cópias");
        Some(format!("{}: {copies}. Mudar", card.shown_name()))
    };
    let inside = move || {
        let id = id.clone();
        if picking.is_open() {
            return view! { <span class="card-quantity">{quantity}</span> }.into_any();
        }
        if is_open.get() {
            let close = move |event: ev::KeyboardEvent| {
                if event.key() == "Escape" {
                    let number = untrack(|| stepping.get()).unwrap_or_default();
                    stepping.set(None);
                    request_animation_frame(move || {
                        focus_in_place(&format!("[data-key=\"{number}\"] .card-quantity"));
                    });
                }
            };
            return view! { <div on:keydown=close>{steps(screen, Signal::stored(id), true)}</div> }
                .into_any();
        }
        let open = move |_| {
            stepping.set(Some(id.clone()));
            let plus = format!("[data-key=\"{id}\"] {PLUS}");
            request_animation_frame(move || {
                focus_in_place(&plus);
            });
        };
        view! {
            <button type="button" class="card-quantity" aria-label=spoken on:click=open>
                {asked}
            </button>
        }
        .into_any()
    };
    inside.into_any()
}

/// Quanto o dedo tem de parar, em milissegundos, depois de tirar a última cópia.
const PAUSE: f64 = 600.0;
/// Quem não para prolonga a pausa, mas não mais do que isto: a página não fica presa.
const LONGEST_REST: f64 = 3500.0;
/// Até onde um toque ainda é no mesmo ponto que o de antes, em px.
const SPOT: i32 = 24;

thread_local! {
    /// Até quando os toques não valem, e até quando isso se pode prolongar.
    static QUIET_UNTIL: Cell<(f64, f64)> = const { Cell::new((0.0, 0.0)) };
    /// Onde foi o último toque que valeu. `None` se veio do teclado.
    static LAST_TAP: Cell<Option<(i32, i32)>> = const { Cell::new(None) };
    /// Onde se tocou para abrir a última janela, e até quando o toque que sobra seria dela.
    static OPENED_AT: Cell<(f64, (i32, i32))> = const { Cell::new((0.0, (0, 0))) };
    /// A janela em que se tocou num botão por último, e até quando o toque que sobra seria dela.
    static TAPPED: RefCell<Option<(f64, web_sys::Element)>> = const { RefCell::new(None) };
    /// O toque de agora vem de um dedo? O do teclado e o do leitor de tela não têm nenhum.
    static HAS_FINGER: Cell<bool> = const { Cell::new(false) };
    /// Quando foi o último toque de um dedo.
    static TAPPED_AT: Cell<f64> = const { Cell::new(0.0) };
}

/// Agora, no relógio de `Event::time_stamp`. As pausas começam quando a página faz algo, e o toque
/// se compara pela hora do dedo: com a página ocupada, ela só o vê depois.
pub(super) fn now() -> f64 {
    window()
        .performance()
        .map_or(0.0, |performance| performance.now())
}

/// A linha vai sumir com o dedo em cima dela: o toque que sobra cairia no que tomar o lugar.
pub(super) fn quiet() {
    let now = now();
    QUIET_UNTIL.set((now + PAUSE, now + LONGEST_REST));
}

/// O toque de agora abre uma janela: os que sobram dele cairiam no mesmo ponto, dentro dela. Em
/// outro ponto o toque é de propósito, e vale na hora. Do teclado não sobra nenhum.
pub(super) fn opens_window() {
    let left = LAST_TAP.get().map(|at| (now() + PAUSE, at));
    OPENED_AT.set(left.unwrap_or_default());
}

/// É o que sobra do toque que abriu a janela?
fn is_leftover(event: &ev::MouseEvent) -> bool {
    let (until, at) = OPENED_AT.get();
    let (x, y) = spot(event);
    event.time_stamp() < until && (at.0 - x).pow(2) + (at.1 - y).pow(2) <= SPOT.pow(2)
}

fn is_quiet(event: &ev::MouseEvent) -> bool {
    event.time_stamp() < QUIET_UNTIL.get().0
}

/// A janela fechou com o toque anterior: este cairia no que estava por baixo dela.
fn is_under_closed(event: &ev::MouseEvent) -> bool {
    TAPPED.with_borrow(|tapped| {
        let tapped = tapped.as_ref();
        tapped.is_some_and(|(until, dialog)| {
            event.time_stamp() < *until && !dialog.has_attribute("open")
        })
    })
}

fn spot(event: &ev::MouseEvent) -> (i32, i32) {
    (event.client_x(), event.client_y())
}

/// O dedo desce: a lista de escolher abre, e o campo recebe o foco e chama o teclado, antes do
/// clique.
fn on_press(event: &ev::MouseEvent) {
    if is_quiet(event) || is_leftover(event) || is_under_closed(event) {
        event.prevent_default();
    }
}

fn on_tap(event: &ev::MouseEvent) {
    // O teclado e o leitor de tela não têm dedo.
    let has_finger = event.detail() > 0;
    HAS_FINGER.set(has_finger);
    if !has_finger {
        LAST_TAP.set(None);
        return;
    }
    TAPPED_AT.set(event.time_stamp());
    let is_quiet = is_quiet(event);
    if is_quiet {
        let (until, longest) = QUIET_UNTIL.get();
        let later = longest.min(event.time_stamp() + PAUSE);
        QUIET_UNTIL.set((until.max(later), longest));
    }
    if is_quiet || is_leftover(event) || is_under_closed(event) {
        event.stop_propagation();
        event.prevent_default();
        return;
    }
    // Um toque ao lado dos botões não solta a que ainda vai fechar.
    if let Some(dialog) = tapped_dialog(event) {
        TAPPED.set(Some((now() + PAUSE, dialog)));
    }
    LAST_TAP.set(Some(spot(event)));
}

/// Joga fora os toques que sobram, antes de qualquer botão os ver. O teclado não perde nenhum.
pub(super) fn drop_loose_taps() {
    let drop = Closure::<dyn Fn(ev::MouseEvent)>::new(|event: ev::MouseEvent| {
        if event.type_() == "click" {
            on_tap(&event);
        } else {
            on_press(&event);
        }
    });
    let document = document();
    let handler = drop.as_ref().unchecked_ref();
    for kind in ["mousedown", "click"] {
        let _ = document.add_event_listener_with_callback_and_bool(kind, handler, true);
    }
    let kept = StoredValue::new_local((document, drop));
    on_cleanup(move || {
        kept.try_update_value(|(document, drop)| {
            let handler = drop.as_ref().unchecked_ref();
            for kind in ["mousedown", "click"] {
                let _ = document.remove_event_listener_with_callback_and_bool(kind, handler, true);
            }
        });
    });
}

/// A janela do botão tocado.
fn tapped_dialog(event: &ev::MouseEvent) -> Option<web_sys::Element> {
    let target = event.target()?.dyn_into::<web_sys::Element>().ok()?;
    target.closest("button").ok()??.closest("dialog").ok()?
}

/// O toque fora do "− n +" o fecha, se não há número escrito. A janela de pôr uma carta o fecha
/// sempre: ela muda o número da linha.
pub(super) fn close_steps(screen: Screen) {
    let stepping = screen.stepping;
    let typed = screen.edits().typed;
    let listener = window_event_listener(ev::pointerdown, move |event| {
        let target = event.target();
        let target = target.and_then(|target| target.dyn_into::<web_sys::Element>().ok());
        let is_inside = target.is_some_and(|target| {
            let steps = target.closest(".line-steps");
            steps.is_ok_and(|steps| steps.is_some())
        });
        let is_writing = typed.with_untracked(Option::is_some);
        if !is_inside && !is_writing && stepping.read_untracked().is_some() {
            stepping.set(None);
        }
    });
    on_cleanup(move || listener.remove());
    let adding = screen.windows.get_value().adding;
    Effect::new(move || {
        if adding.is_open() {
            stepping.set(None);
        }
    });
}

fn remove(screen: Screen, cards: Vec<CollectionCard>) {
    let name = what(&cards);
    let words = Words {
        done: format!("{name}: fora da coleção"),
        undone: back(screen, &cards, &name, is_one(&cards)),
    };
    let was = cards.iter().map(Line::of).collect();
    let ids = cards.into_iter().map(|card| card.id).collect();
    screen.edits().push(Change::Remove(ids), name, words, was);
}

/// Pergunta para onde vão estas linhas.
fn ask_where(screen: Screen, cards: Vec<CollectionCard>) {
    screen.target.set(cards);
    screen.places().void.set(None);
    opens_window();
    screen.moving().open();
}

/// O banco saiu e voltou com a janela de mover, ou a de editar, aberta: ela fecha, e a página diz.
/// A que cria um local por cima dela fica: o nome se confere na hora de gravar.
pub(super) fn watch_lost(screen: Screen) {
    let failure = expect_context::<Notices>().failure;
    let (moving, places, editing) = (screen.moving(), screen.places(), screen.editing());
    places.on_lost(move || {
        if moving.is_open() || editing.is_open() {
            places.void.set(Some(String::new()));
        }
    });
    Effect::new(move || {
        let born = places.void.get().filter(|_| !places.is_open());
        if let Some(born) = born {
            // Só a que está aberta ouve.
            moving.close();
            editing.close();
            say_lost(failure, born);
        }
    });
}

/// Sai da seleção, se ela está aberta, e então roda `action`.
pub(super) fn leave_picking(screen: Screen, action: impl FnOnce() + 'static) {
    if untrack(|| screen.picking.is_open()) {
        screen.picking.close_then(action);
    } else {
        action();
    }
}

/// O que se pode fazer com a carta ampliada.
pub(super) fn viewer_panel(screen: Screen) -> AnyView {
    let at = screen.edits().at;
    let place = move || {
        let card = screen.card(&at.read())?;
        let name = screen.place_name(card.location.as_ref());
        let is_away = screen.edits().away.read().is_some();
        Some(match (name, is_away) {
            (Some(name), true) => format!("Agora em {name}"),
            (Some(name), false) => format!("Em {name}"),
            (None, true) => "Agora sem local".to_owned(),
            (None, false) => "Sem local".to_owned(),
        })
    };
    let card = move || untrack(|| screen.card(&at.read()));
    let edits = screen.edits();
    let can = Signal::derive(move || edits.is_free());
    let on_move = move || ask_where(screen, card().into_iter().collect());
    let on_edit = move || screen.editing().open(screen, card().into_iter().collect());
    let on_remove = move || {
        remove(screen, card().into_iter().collect());
        screen.viewer.get_value().close();
    };
    view! {
        <div class="card-change">
            <p class="deck-hint">{place}</p>
            {steps(screen, at.into(), false)}
            <div class="dialog-buttons">
                {still_button("button primary", None, can, on_move, "Mover")}
                {still_button("button outline", None, can, on_edit, "Editar")}
                {still_button("button outline", None, can, on_remove, "Remover")}
            </div>
            {undo_bar(screen.edits())}
        </div>
    }
    .into_any()
}

/// A última mudança, com o desfazer, até a próxima.
pub(super) fn undo_bar(edits: Edits) -> AnyView {
    let saving = saving(edits);
    let can = Signal::derive(move || edits.is_free());
    let inside = move || {
        if let Some(done) = edits.done.get() {
            let Words { done: text, undone } = done.words;
            let undo = done.undo.map(|undo| {
                let words = Words {
                    done: format!("Desfeito: {undone}"),
                    undone: String::new(),
                };
                let name = text.clone();
                let run = move || {
                    // O botão sai já: o mesmo desfazer não vale duas vezes, nem se junta a outro.
                    let is_left = edits.done.with_untracked(|done| {
                        done.as_ref().is_some_and(|done| done.undo.is_some())
                    });
                    if !is_left {
                        return;
                    }
                    edits.done.update(|done| {
                        if let Some(done) = done {
                            done.undo = None;
                        }
                    });
                    focus_bar();
                    let change = Change::Undo(undo.clone());
                    edits.push(change, name.clone(), words.clone(), Vec::new());
                };
                still_button("button outline", None, can, run, "Desfazer")
            });
            return Some(view! { <span>{text}</span> {saving} {undo} }.into_any());
        }
        saving()
    };
    view! {
        <div class="undo-bar" role="status" tabindex="-1">
            {inside}
        </div>
    }
    .into_any()
}

/// O botão que começa a seleção.
pub(super) fn pick_button(screen: Screen) -> AnyView {
    let run = Callback::new(move |()| {
        screen.picked.set(BTreeSet::new());
        screen.picking.enter();
        // O botão pode sair de vista com a barra.
        focus_bar();
    });
    let button = move || {
        (!screen.picking.is_open())
            .then(|| mark_button("chip", None, None, run, "Selecionar várias".into_any()))
    };
    button.into_any()
}

/// A marcada que muda, ou some, sai da seleção: não é mais o que se marcou.
pub(super) fn unpick_changed(screen: Screen) {
    let Screen { read, picked, .. } = screen;
    Effect::new(move |old: Option<Option<Arc<Cards>>>| {
        let now = ready(&read.read()).cloned();
        if let Some((old, now)) = old.flatten().as_ref().zip(now.as_ref())
            && !picked.read_untracked().is_empty()
        {
            let (old, now) = (by_key(&old.all), by_key(&now.all));
            let line = |lines: &BTreeMap<&str, Option<&CollectionCard>>, id: &str| {
                lines.get(id).copied().flatten().map(Line::of)
            };
            picked.update(|picked| picked.retain(|id| line(&old, id) == line(&now, id)));
        }
        now
    });
}

/// As escolhidas que estão na lista: a que o filtro escondeu não se muda sem ser vista.
fn picked_cards(screen: Screen) -> Vec<CollectionCard> {
    let read = screen.read.read();
    let picked = screen.picked.read();
    let Some(cards) = ready(&read).filter(|_| !picked.is_empty()) else {
        return Vec::new();
    };
    let listed = screen.listed.read();
    let places = listed.sections.iter().flat_map(|section| &section.cards);
    let cards = places.filter_map(|at| cards.all.get(*at));
    cards
        .filter(|card| picked.contains(&card.id.0))
        .cloned()
        .collect()
}

pub(super) fn pick_bar(screen: Screen) -> AnyView {
    let cards = Memo::new(move |_| picked_cards(screen));
    let label = move || {
        let cards = cards.read();
        if cards.is_empty() {
            return "Toque nas cartas".to_owned();
        }
        let Totals {
            copies, proxies, ..
        } = copies(&*cards);
        let end = if copies + proxies == 1 { "" } else { "s" };
        format!("{} selecionada{end}", amount(&cards))
    };
    let edits = screen.edits();
    let can = Signal::derive(move || edits.is_free() && !cards.read().is_empty());
    let on_remove = move || {
        let cards = cards.get_untracked();
        leave_picking(screen, move || remove(screen, cards));
    };
    let on_move = move || ask_where(screen, cards.get_untracked());
    let on_edit = move || screen.editing().open(screen, cards.get_untracked());
    let access = expect_context::<Notices>().access;
    // O Esc de uma janela é dela, e o de um campo limpa o texto. Segurar a tecla fecha a janela
    // e continua chegando aqui: a repetição não conta.
    let listener = window_event_listener(ev::keydown, move |event| {
        let active = document().active_element();
        let is_typing = active.is_some_and(|active| active.tag_name() == "INPUT");
        let is_covered = untrack(|| access.is_in_other_tab());
        let is_ours = !event.repeat() && !is_typing && !is_covered && !Modal::any_open();
        if event.key() == "Escape" && is_ours {
            screen.picking.close();
        }
    });
    on_cleanup(move || listener.remove());
    let all = Callback::new(move |()| {
        let listed = screen.listed.read_untracked();
        let read = screen.read.read_untracked();
        let Some(cards) = ready(&read) else { return };
        let places = listed.sections.iter().flat_map(|section| &section.cards);
        let ids = places.filter_map(|at| Some(cards.all.get(*at)?.id.0.clone()));
        screen.picked.set(ids.collect());
    });
    view! {
        <div class="pick-bar card-picks" role="toolbar" aria-label="Seleção">
            <p>
                <span role="status">{label}</span>
                {saving(edits)}
                {mark_button("chip", None, None, all, "Todas".into_any())}
            </p>
            {still_button("button outline", None, can, on_remove, "Remover")}
            <Button kind=ButtonKind::Ghost on_click=move || screen.picking.close()>
                "Cancelar"
            </Button>
            {still_button("button outline", None, can, on_edit, "Editar")}
            {still_button("button primary", None, can, on_move, "Mover")}
        </div>
    }
    .into_any()
}
