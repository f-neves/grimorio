//! O que a pessoa toca para mudar a coleção: o "− n +", a janela de mover, a seleção de várias e
//! a barra do desfazer.

use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use grimorio_core::collection::{CollectionCard, Location, LocationId, SomeCopies, Totals};
use js_sys::Date;
use leptos::{
    ev,
    prelude::*,
    wasm_bindgen::{JsCast, closure::Closure},
    web_sys,
};

use super::{
    Screen,
    change::{Change, Edits, Line, Typed, Words, focus_bar, is_saving, wanted},
    ready,
};
use crate::{
    Notices,
    collection_list::{Cards, by_key, copies, counted},
    dialogs::{Dialog, Placement},
    filters::mark_button,
    icons,
    modal::Modal,
    parts::{Button, ButtonKind, Icon, MAX_QUANTITY, Stepper, typed_quantity},
    row_window::focus_in_place,
};

/// O nome da carta ou, de várias, quantas são.
pub(super) fn what(cards: &[CollectionCard]) -> String {
    match cards {
        [card] => card.name.clone(),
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
fn back(screen: Screen, cards: &[CollectionCard], name: &str, is_one: bool) -> String {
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
    text: &'static str,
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
            {text}
        </button>
    }
    .into_any()
}

/// A última mudança ainda não tem resposta, ou não se sabe se ela entrou. Só aparece se demora.
fn saving(edits: Edits) -> impl Fn() -> Option<AnyView> + Copy {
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

/// Acaba a escrita nesta linha: pede o número, ou o deixa à espera de poder. Só vale sobre o que se
/// via. Diz se um toque nos sinais pode seguir: não havia nada escrito, ou o que havia foi pedido.
///
/// Só a chama quem sabe que a pessoa terminou: um número pela metade pode apagar a carta.
fn take(screen: Screen, id: &str) -> bool {
    let edits = screen.edits();
    let Some(mut typed) = edits.drop_typed(id) else {
        return true;
    };
    let Some(to) = typed_quantity(&typed.text) else {
        // Vazio, o campo volta ao número de agora, e isso já diz tudo.
        if !typed.text.trim().is_empty() {
            Edits::refuse(
                typed,
                "Nada foi mudado: escreva um número inteiro, de 0 a 9999.",
            );
        }
        return false;
    };
    if !untrack(|| edits.may_count(id)) {
        typed.is_open = false;
        edits.typed.update(|all| all.push(typed));
        return false;
    }
    let is_still = untrack(|| number(screen, id)) == Some(typed.was);
    if to == typed.was {
        return is_still;
    }
    if is_still {
        ask(screen, id, to, typed.is_first);
    } else {
        Edits::refuse(
            typed,
            "Nada foi mudado: a carta mudou enquanto você escrevia. Confira o número de agora.",
        );
    }
    is_still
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
    let change = Change::Count {
        card: card.id,
        from: card.quantity,
        to,
        is_first,
    };
    if to == 0 {
        quiet();
    }
    screen
        .edits()
        .push(change, card.name, Words::default(), was);
}

/// Os números que esperam valem assim que dá, e os que a tela leva ao sair são ditos.
pub(super) fn wait_typed(screen: Screen) {
    let edits = screen.edits();
    Effect::new(move || {
        let typed = edits.typed.read();
        let ready = |typed: &&Typed| !typed.is_open && edits.may_count(&typed.id);
        let ready = typed.iter().find(ready).map(|typed| typed.id.clone());
        drop(typed);
        if let Some(id) = ready {
            take(screen, &id);
        }
    });
    // O "− n +" da linha fechou.
    Effect::new(move |old: Option<Option<String>>| {
        let now = screen.stepping.get();
        if let Some(old) = old.flatten().filter(|old| Some(old) != now.as_ref()) {
            take(screen, &old);
        }
        now
    });
    // A linha saiu da lista com ele aberto. A pessoa não terminou: o que há escrito não vale.
    Effect::new(move || {
        screen.listed.track();
        let line = screen.stepping.get();
        let is_read = ready(&screen.read.read()).is_some();
        let Some(line) = line.filter(|line| is_read && screen.spot(line).is_none()) else {
            return;
        };
        // O que já se terminou de escrever só espera a vez.
        let is_writing = untrack(|| edits.waiting(&line).is_none());
        if is_writing
            && let Some(typed) = edits.drop_typed(&line)
            && typed_quantity(&typed.text) != Some(typed.was)
        {
            Edits::refuse(
                typed,
                "Nada foi mudado: a carta saiu da lista enquanto você escrevia.",
            );
        }
        screen.stepping.set(None);
    });
    on_cleanup(move || {
        let ids = edits
            .typed
            .with_untracked(|all| all.iter().map(|typed| typed.id.clone()).collect::<Vec<_>>());
        for id in &ids {
            take(screen, id);
        }
        for typed in edits.typed.try_update(std::mem::take).unwrap_or_default() {
            Edits::refuse(
                typed,
                "Nada foi mudado: você saiu antes de o número poder ser gravado.",
            );
        }
    });
}

/// O dedo num dos sinais, que tira o foco do campo antes de o toque valer.
#[derive(Clone, Copy, Default, PartialEq)]
enum Press {
    #[default]
    None,
    Down,
    /// O número escrito não pôde ser pedido: o toque não vale.
    Stopped,
}

/// A quantidade entre os dois sinais, na linha ou na carta ampliada. Cada toque grava.
pub(super) fn steps(screen: Screen, id: Signal<String>, is_row: bool) -> AnyView {
    let edits = screen.edits();
    // A mudança gravada diz de novo qual é a carta ampliada, e pode ser a mesma.
    let id: Signal<String> = Memo::new(move |_| id.get()).into();
    let quantity = Memo::new(move |old: Option<&u32>| {
        let id = id.read();
        let quantity = edits.waiting(&id).or_else(|| number(screen, &id));
        // Enquanto a linha sai da página.
        quantity.or(old.copied()).unwrap_or_default()
    });
    let can = Signal::derive(move || edits.may_count(&id.read()));
    let is_first = StoredValue::new(true);
    Effect::new(move || {
        id.track();
        is_first.set_value(true);
    });
    let press = StoredValue::new(Press::None);
    let step = move |is_more: bool| {
        let id = id.get_untracked();
        // O toque no sinal nem sempre tira o foco do campo. O que não se pediu para o toque: ele
        // seria sobre um número que a pessoa não via.
        let can_step = take(screen, &id);
        let press = press.try_update_value(std::mem::take);
        if press == Some(Press::Stopped) || !can_step {
            return;
        }
        let Some(from) = untrack(|| number(screen, &id).filter(|_| edits.may_count(&id))) else {
            return;
        };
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
    let sign = |label, is_more: bool, text| {
        let step = move || step(is_more);
        still_button("button outline", Some(label), can, step, text)
    };
    view! {
        <div
            class="line-steps"
            role="group"
            aria-label="Quantidade"
            on:pointerdown=move |event| {
                let target = event.target().and_then(|target| target.dyn_into().ok());
                let is_sign = target.is_some_and(|target: web_sys::Element| {
                    matches!(target.closest("button"), Ok(Some(_)))
                });
                press.set_value(if is_sign { Press::Down } else { Press::None });
            }
            on:click=move |_| press.set_value(Press::None)
        >
            {sign("Uma a menos", false, "−")}
            {count_field(screen, id, quantity, (is_first, press), is_row)}
            {sign("Uma a mais", true, "+")}
        </div>
    }
    .into_any()
}

/// A pessoa saiu do campo? O foco também sai quando um aviso abre por cima, quando outra aba fica
/// com o banco, quando o navegador perde a vez e quando a linha muda de trecho: aí ela ainda não
/// terminou de escrever.
fn is_left(field: &web_sys::HtmlInputElement) -> bool {
    let document = document();
    let is_kept = document.active_element().as_deref() == Some(field.as_ref());
    let is_covered = !matches!(field.closest("[inert]"), Ok(None));
    let windows = document.query_selector_all("dialog[open]");
    let is_under = windows.is_ok_and(|windows| {
        let mut windows = (0..windows.length()).filter_map(|at| windows.item(at));
        windows.any(|window| !window.contains(Some(field)))
    });
    field.is_connected() && !is_kept && !is_covered && !is_under
}

/// O campo do número. O que se escreve vale ao sair dele, e fica com a tela: a linha que muda de
/// trecho se desenha de novo.
fn count_field(
    screen: Screen,
    id: Signal<String>,
    quantity: Memo<u32>,
    (is_first, press): (StoredValue<bool>, StoredValue<Press>),
    is_row: bool,
) -> AnyView {
    let edits = screen.edits();
    let line = StoredValue::new(id.get_untracked());
    Effect::new(move |is_open: Option<bool>| {
        let id = id.get();
        if is_open.is_some() {
            // Trocou de carta com o campo aberto.
            take(screen, &line.get_value());
        } else if untrack(|| edits.waiting(&id).is_none() && edits.text(&id).is_some()) {
            let field = format!("[data-key=\"{id}\"] .line-steps input");
            request_animation_frame(move || {
                focus_in_place(&field);
            });
        }
        line.set_value(id);
        true
    });
    // A ampliada fechou. A linha se desenha de novo com o campo aberto, e quem a acaba é a tela.
    if !is_row {
        on_cleanup(move || {
            take(screen, &line.get_value());
        });
    }
    let finish = move || {
        // O campo que sai da página também avisa.
        if let Some(line) = line.try_get_value() {
            let is_taken = take(screen, &line);
            press.update_value(|press| {
                if *press == Press::Down && !is_taken {
                    *press = Press::Stopped;
                }
            });
        }
    };
    let write = move |text: String| {
        let id = id.get_untracked();
        let name = untrack(|| screen.card(&id)).map(|card| card.name);
        let was = quantity.get_untracked();
        edits.typed.update(|typed| {
            if let Some(typed) = typed.iter_mut().find(|typed| typed.id == id) {
                typed.text = text;
                typed.is_open = true;
                return;
            }
            typed.push(Typed {
                id,
                name: name.unwrap_or_default(),
                was,
                text,
                is_first: is_first.get_value(),
                is_open: true,
            });
        });
        is_first.set_value(false);
    };
    view! {
        <input
            class="field"
            type="text"
            inputmode="numeric"
            autocomplete="off"
            aria-label="Quantidade"
            prop:value=move || {
                edits.text(&id.read()).unwrap_or_else(|| quantity.get().to_string())
            }
            on:input:target=move |event| write(event.target().value())
            on:blur:target=move |event| {
                // O aviso vem com a janela ou a linha nova ainda pela metade.
                let field = event.target();
                queue_microtask(move || {
                    if is_left(&field) {
                        finish();
                    }
                });
            }
            on:keydown=move |event| {
                match &*event.key() {
                    "Enter" => finish(),
                    // Fecha sem mudar.
                    "Escape" => drop(edits.drop_typed(&id.get_untracked())),
                    _ => {}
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
    let asked = move || {
        line.with_value(|line| screen.edits().waiting(line).or_else(|| wanted(line)))
            .or_else(quantity)
    };
    let spoken = move || {
        let copies = asked()?;
        let card = card.read();
        let card = card.as_ref()?;
        let copies = counted(copies.into(), "cópia", "cópias");
        Some(format!("{}: {copies}. Mudar", card.name))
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
            let plus = format!("[data-key=\"{id}\"] .line-steps button:last-child");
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

thread_local! {
    static QUIET_UNTIL: Cell<f64> = const { Cell::new(0.0) };
}

/// A linha vai sumir com o dedo em cima dela: o toque que sobra cairia no que tomar o lugar.
pub(super) fn quiet() {
    QUIET_UNTIL.set(Date::now() + PAUSE);
}

/// Joga fora os toques que sobram, antes de qualquer botão os ver. O teclado não perde nenhum.
pub(super) fn drop_loose_taps() {
    let drop = Closure::<dyn Fn(ev::MouseEvent)>::new(|event: ev::MouseEvent| {
        if event.detail() > 0 && Date::now() < QUIET_UNTIL.get() {
            event.stop_propagation();
            event.prevent_default();
            quiet();
        }
    });
    let document = document();
    let handler = drop.as_ref().unchecked_ref();
    let _ = document.add_event_listener_with_callback_and_bool("click", handler, true);
    let kept = StoredValue::new_local((document, drop));
    on_cleanup(move || {
        kept.try_update_value(|(document, drop)| {
            let handler = drop.as_ref().unchecked_ref();
            let _ = document.remove_event_listener_with_callback_and_bool("click", handler, true);
        });
    });
}

/// O toque fora do "− n +" o fecha.
pub(super) fn close_steps(stepping: RwSignal<Option<String>>) {
    let listener = window_event_listener(ev::pointerdown, move |event| {
        let target = event.target();
        let target = target.and_then(|target| target.dyn_into::<web_sys::Element>().ok());
        let is_inside = target.is_some_and(|target| {
            // O toque num aviso por cima da lista não é fora.
            let steps = target.closest(".line-steps, dialog");
            steps.is_ok_and(|steps| steps.is_some())
        });
        if !is_inside && stepping.read_untracked().is_some() {
            stepping.set(None);
        }
    });
    on_cleanup(move || listener.remove());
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

/// As cartas da janela de mover, ou da de editar.
#[derive(Clone, Default)]
pub(super) struct Target {
    pub(super) cards: Vec<CollectionCard>,
    /// Elas mudaram com a janela aberta: quem escolhe confere de novo.
    pub(super) is_new: bool,
}

/// Pergunta para onde vão estas linhas.
fn ask_where(screen: Screen, cards: Vec<CollectionCard>) {
    let is_new = false;
    screen.target.set(Target { cards, is_new });
    screen.moving().open();
}

/// Estas linhas, como estão agora. `None` se são as mesmas.
fn changed_since(screen: Screen, cards: &[CollectionCard]) -> Option<Vec<CollectionCard>> {
    let now: Vec<CollectionCard> = if let [card] = cards {
        untrack(|| screen.card(&card.id.0)).into_iter().collect()
    } else {
        let read = screen.read.read_untracked();
        let all = ready(&read).map_or(&[][..], |cards| &cards.all);
        let all = by_key(all);
        let found = cards.iter().filter_map(|card| *all.get(&*card.id.0)?);
        found.cloned().collect()
    };
    let is_same =
        now.len() == cards.len() && now.iter().map(Line::of).eq(cards.iter().map(Line::of));
    (!is_same).then_some(now)
}

/// Mostra as cartas como estão agora, se mudaram com a janela aberta: quem escolhe toca outra vez.
pub(super) fn renew(screen: Screen, modal: Modal) -> bool {
    let cards = screen
        .target
        .with_untracked(|target| changed_since(screen, &target.cards));
    let Some(cards) = cards else {
        return false;
    };
    if cards.is_empty() {
        modal.close();
    } else {
        let is_new = true;
        screen.target.set(Target { cards, is_new });
        request_animation_frame(|| {
            focus_in_place(".move-news");
        });
    }
    true
}

pub(super) fn move_dialog(screen: Screen) -> AnyView {
    let title = Signal::derive(move || format!("Mover {}", what(&screen.target.read().cards)));
    view! {
        <Dialog modal=screen.moving() title placement=Placement::Sheet>
            {move || move_choices(screen)}
        </Dialog>
    }
    .into_any()
}

fn move_choices(screen: Screen) -> AnyView {
    let Target { cards, is_new } = screen.target.get();
    let edits = screen.edits();
    let most = match &*cards {
        [card] => card.quantity,
        _ => 1,
    };
    let value = RwSignal::new(most.to_string());
    let count = move || typed_quantity(&value.read()).filter(|count| (1..=most).contains(count));
    let can = Signal::derive(move || edits.is_free());
    let choose = Callback::new(move |(to, place): (Option<LocationId>, String)| {
        let Target { cards, .. } = screen.target.get_untracked();
        if !can.get_untracked() {
            return;
        }
        if renew(screen, screen.moving()) {
            return;
        }
        let name = what(&cards);
        let part = untrack(count).filter(|count| *count < most);
        let mut undone = back(screen, &cards, &name, is_one(&cards));
        let (change, copies) = if let ([card], Some(quantity)) = (&*cards, part) {
            let card = card.id.clone();
            let some = SomeCopies { card, quantity };
            let copies = counted(quantity.into(), "cópia", "cópias");
            let part = format!("{copies} de {name}");
            undone = back(screen, &cards, &part, quantity == 1);
            (Change::Split(some, to), format!(", {copies}"))
        } else {
            let ids = cards.iter().map(|card| card.id.clone()).collect();
            (Change::Move(ids, to), String::new())
        };
        let done = format!("{name}{copies}: agora {place}");
        let words = Words { done, undone };
        let was = cards.iter().map(Line::of).collect();
        screen.moving().close_then(move || {
            leave_picking(screen, move || edits.push(change, name, words, was));
        });
    });
    let mut places = vec![(None, "Sem local".to_owned(), "sem local".to_owned())];
    if let Some(shelves) = ready(&edits.shelves.read_untracked()) {
        places.extend(shelves.locations.iter().map(|location| {
            let name = location.name.clone();
            (
                Some(location.id.clone()),
                name.clone(),
                format!("em {name}"),
            )
        }));
    }
    // Onde todas já estão não é para onde ir.
    places.retain(|(to, ..)| cards.iter().any(|card| card.location != *to));
    let rows = places.into_iter().map(|(to, name, place)| {
        view! {
            <button
                type="button"
                class="action"
                disabled=move || count().is_none()
                aria-disabled=move || (!can.get()).to_string()
                on:click=move |_| choose.run((to.clone(), place.clone()))
            >
                <Icon path=icons::BOOKMARK/>
                <span>{name}</span>
            </button>
        }
        .into_any()
    });
    let rows: Vec<AnyView> = rows.collect();
    let how_many = (most > 1).then(|| {
        view! {
            <p class="deck-hint">{format!("Quantas das {most} cópias")}</p>
            <Stepper value before=most/>
        }
    });
    let news = is_new.then(|| {
        view! {
            <p class="deck-hint move-news" tabindex="-1">
                "As cartas mudaram enquanto você escolhia. Confira e toque de novo no local."
            </p>
        }
    });
    view! {
        {news}
        {how_many}
        <div class="actions places">
            {new_place(screen, can, Signal::derive(move || count().is_some()), choose)}
            {rows}
        </div>
        <Button kind=ButtonKind::Outline on_click=move || screen.moving().close()>
            "Cancelar"
        </Button>
    }
    .into_any()
}

/// Cria um local, por cima da janela de mover, e leva as cartas a ele.
fn new_place(
    screen: Screen,
    can: Signal<bool>,
    has_count: Signal<bool>,
    choose: Callback<(Option<LocationId>, String)>,
) -> AnyView {
    let created = Callback::new(move |new: Location| {
        if can.get_untracked() {
            choose.run((Some(new.id), format!("em {}", new.name)));
        } else {
            // Ele entra na lista, e espera um toque.
            screen.target.update(|_| ());
        }
    });
    view! {
        <button
            type="button"
            class="action"
            disabled=move || !has_count.get()
            on:click=move |_| screen.places().create_and(created)
        >
            <Icon path=icons::PLUS/>
            <span>"Novo local…"</span>
        </button>
    }
    .into_any()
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
            {undo_bar(screen)}
        </div>
    }
    .into_any()
}

/// A última mudança, com o desfazer, até a próxima.
pub(super) fn undo_bar(screen: Screen) -> AnyView {
    let edits = screen.edits();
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
