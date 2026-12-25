//! O que a pessoa toca para mudar a coleção: o "− n +", a janela de mover, a seleção de várias e
//! a barra do desfazer.

use std::collections::BTreeSet;

use grimorio_core::collection::{CollectionCard, LocationId, SomeCopies};
use leptos::{ev, prelude::*};

use super::{
    Screen,
    change::{Change, focus_bar},
    ready,
};
use crate::{
    Notices,
    collection_list::{copies, counted, describe},
    dialogs::{Dialog, Placement},
    filters::mark_button,
    icons,
    modal::Modal,
    parts::{Button, ButtonKind, Icon, MAX_QUANTITY, Stepper, typed_quantity},
    row_window::focus_in_place,
};

/// O nome da carta ou, de várias, quantas são.
fn what(cards: &[CollectionCard]) -> String {
    match cards {
        [card] => card.name.clone(),
        _ => describe(copies(cards)),
    }
}

/// A quantidade entre os dois sinais. Cada toque grava.
pub(super) fn steps(screen: Screen, id: Signal<String>) -> AnyView {
    let edits = screen.edits;
    let quantity = Memo::new(move |old: Option<&u32>| {
        let id = id.read();
        let wanted = edits.wanted.read();
        let wanted = wanted.as_ref().filter(|(line, _)| *line == *id);
        let quantity = wanted.map(|(_, quantity)| *quantity);
        let quantity = quantity.or_else(|| Some(screen.card(&id)?.quantity));
        // Enquanto a linha sai da página.
        quantity.or(old.copied()).unwrap_or_default()
    });
    let is_first = StoredValue::new(true);
    Effect::new(move || {
        id.track();
        is_first.set_value(true);
    });
    let set = move |to: u32| {
        let from = quantity.get_untracked();
        let card = untrack(|| screen.card(&id.read()));
        let Some(card) = card.filter(|_| to != from) else {
            return;
        };
        let change = Change::Count {
            card: card.id,
            from,
            to,
            is_first: is_first.get_value(),
        };
        is_first.set_value(false);
        edits.push(change, card.name, String::new());
    };
    let step = move |is_more: bool| {
        let from = quantity.get_untracked();
        if !is_more {
            set(from.saturating_sub(1));
        } else if from < MAX_QUANTITY {
            set(from + 1);
        }
    };
    let sign = |label: &str, is_more: bool, text: &'static str| {
        mark_button(
            "button outline",
            Some(label.to_owned()),
            None,
            Callback::new(move |()| step(is_more)),
            text.into_any(),
        )
    };
    view! {
        <div class="line-steps" role="group" aria-label="Quantidade">
            {sign("Uma a menos", false, "−")}
            <input
                class="field"
                type="text"
                inputmode="numeric"
                autocomplete="off"
                aria-label="Quantidade"
                prop:value=move || quantity.get().to_string()
                on:input:target=move |event| event.target().set_custom_validity("")
                on:change:target=move |event| {
                    let field = event.target();
                    if let Some(to) = typed_quantity(&field.value()) {
                        set(to);
                    } else {
                        field.set_custom_validity("Escreva um número inteiro, de 0 a 9999.");
                        field.report_validity();
                    }
                }
            />
            {sign("Uma a mais", true, "+")}
        </div>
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
    let mine = id.clone();
    let is_open = Memo::new(move |_| stepping.read().as_ref() == Some(&mine));
    let quantity = move || card.read().as_ref().map(|card| card.quantity);
    let spoken = move || {
        let card = card.read();
        let card = card.as_ref()?;
        let copies = counted(card.quantity.into(), "cópia", "cópias");
        Some(format!("{}: {copies}. Mudar", card.name))
    };
    move || {
        {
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
                return view! { <div on:keydown=close>{steps(screen, Signal::stored(id))}</div> }
                    .into_any();
            }
            let open = move |_| {
                stepping.set(Some(id.clone()));
                let plus = format!("[data-key=\"{id}\"] .line-steps button:last-child");
                request_animation_frame(move || focus_in_place(&plus));
            };
            view! {
                <button type="button" class="card-quantity" aria-label=spoken on:click=open>
                    {quantity}
                </button>
            }
            .into_any()
        }
        .into_any()
    }
}

/// O toque fora do "− n +" o fecha.
pub(super) fn close_steps(stepping: RwSignal<Option<String>>) {
    let listener = window_event_listener(ev::pointerdown, move |event| {
        let target = event.target();
        let target = target.and_then(|target| {
            use leptos::wasm_bindgen::JsCast;
            target.dyn_into::<leptos::web_sys::Element>().ok()
        });
        let is_inside = target.is_some_and(|target| {
            let steps = target.closest(".line-steps");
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
    let text = format!("{name}: fora da coleção");
    let ids = cards.into_iter().map(|card| card.id).collect();
    screen.edits.push(Change::Remove(ids), name, text);
}

/// Pergunta para onde vão estas linhas.
fn ask_where(screen: Screen, cards: Vec<CollectionCard>) {
    screen.target.set(cards);
    screen.moving.open();
}

pub(super) fn move_dialog(screen: Screen) -> AnyView {
    let title = Signal::derive(move || format!("Mover {}", what(&screen.target.read())));
    view! {
        <Dialog modal=screen.moving title placement=Placement::Sheet>
            {move_choices(screen)}
        </Dialog>
    }
    .into_any()
}

fn move_choices(screen: Screen) -> AnyView {
    let cards = screen.target.get_untracked();
    let most = match &*cards {
        [card] => card.quantity,
        _ => 1,
    };
    let value = RwSignal::new(most.to_string());
    let count = move || typed_quantity(&value.read()).filter(|count| (1..=most).contains(count));
    let choose = StoredValue::new(move |to: Option<LocationId>, place: String| {
        let cards = screen.target.get_untracked();
        let name = what(&cards);
        let part = untrack(count).filter(|count| *count < most);
        let (change, copies) = match (&*cards, part) {
            ([card], Some(quantity)) => {
                let card = card.id.clone();
                let some = SomeCopies { card, quantity };
                let copies = counted(quantity.into(), "cópia", "cópias");
                (Change::Split(some, to), format!(", {copies}"))
            }
            _ => {
                let ids = cards.iter().map(|card| card.id.clone()).collect();
                (Change::Move(ids, to), String::new())
            }
        };
        let text = format!("{name}{copies}: agora {place}");
        screen.moving.close_then(move || {
            leave_picking(screen, move || screen.edits.push(change, name, text));
        });
    });
    let mut places = vec![(None, "Sem local".to_owned(), "sem local".to_owned())];
    if let Some(shelves) = ready(&screen.edits.shelves.read_untracked()) {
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
                on:click=move |_| choose.with_value(|choose| choose(to.clone(), place.clone()))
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
    view! {
        {how_many}
        <div class="actions">{rows}</div>
        <Button kind=ButtonKind::Outline on_click=move || screen.moving.close()>
            "Cancelar"
        </Button>
    }
    .into_any()
}

/// Sai da seleção, se ela está aberta, e então roda `action`.
fn leave_picking(screen: Screen, action: impl FnOnce() + 'static) {
    if untrack(|| screen.picking.is_open()) {
        screen.picking.close_then(action);
    } else {
        action();
    }
}

/// O que se pode fazer com a carta ampliada.
pub(super) fn viewer_panel(screen: Screen) -> AnyView {
    let at = screen.edits.at;
    let place = move || {
        let card = screen.card(&at.read())?;
        let name = screen.place_name(card.location.as_ref());
        let is_away = screen.edits.away.read().is_some();
        Some(match (name, is_away) {
            (Some(name), true) => format!("Agora em {name}"),
            (Some(name), false) => format!("Em {name}"),
            (None, true) => "Agora sem local".to_owned(),
            (None, false) => "Sem local".to_owned(),
        })
    };
    let card = move || untrack(|| screen.card(&at.read()));
    view! {
        <div class="card-change">
            <p class="deck-hint">{place}</p>
            {steps(screen, at.into())}
            <div class="dialog-buttons">
                <Button
                    kind=ButtonKind::Outline
                    on_click=move || ask_where(screen, card().into_iter().collect())
                >
                    "Mover"
                </Button>
                <Button
                    kind=ButtonKind::Danger
                    on_click=move || {
                        remove(screen, card().into_iter().collect());
                        screen.viewer.get_value().close();
                    }
                >
                    "Remover"
                </Button>
            </div>
            {undo_bar(screen)}
        </div>
    }
    .into_any()
}

/// A última mudança, com o desfazer, até a próxima.
pub(super) fn undo_bar(screen: Screen) -> AnyView {
    let edits = screen.edits;
    let inside = move || {
        if let Some(done) = edits.done.get() {
            let text = done.text;
            let undo = done.undo.map(|undo| {
                let name = text.clone();
                let run = Callback::new(move |()| {
                    let text = format!("Desfeito · {name}");
                    edits.push(Change::Undo(undo.clone()), name.clone(), text);
                });
                mark_button("button outline", None, None, run, "Desfazer".into_any())
            });
            return Some(view! { <span>{text}</span> {undo} }.into_any());
        }
        (edits.busy.get() > 0).then(|| view! { <span class="slow">"Gravando…"</span> }.into_any())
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
    mark_button("chip", None, None, run, "Selecionar várias".into_any())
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
    let cards = places.filter_map(|at| cards.cards.get(*at));
    cards
        .filter(|card| picked.contains(&card.id.0))
        .cloned()
        .collect()
}

pub(super) fn pick_bar(screen: Screen) -> AnyView {
    let cards = Memo::new(move |_| picked_cards(screen));
    let label = move || {
        let cards = cards.read();
        match cards.len() {
            0 => "Toque nas cartas".to_owned(),
            1 => describe(copies(&*cards)),
            lines => format!("{lines} linhas: {}", describe(copies(&*cards))),
        }
    };
    let is_empty = Signal::derive(move || cards.read().is_empty());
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
        let ids = places.filter_map(|at| Some(cards.cards.get(*at)?.id.0.clone()));
        screen.picked.set(ids.collect());
    });
    view! {
        <div class="pick-bar" role="toolbar" aria-label="Seleção">
            <p>
                <span role="status">{label}</span>
                {mark_button("chip", None, None, all, "Todas".into_any())}
            </p>
            <Button kind=ButtonKind::Ghost on_click=move || screen.picking.close()>
                "Cancelar"
            </Button>
            <Button
                kind=ButtonKind::Danger
                disabled=is_empty
                on_click=move || {
                    let cards = cards.get_untracked();
                    leave_picking(screen, move || remove(screen, cards));
                }
            >
                "Remover"
            </Button>
            <Button
                kind=ButtonKind::Outline
                disabled=is_empty
                on_click=move || ask_where(screen, cards.get_untracked())
            >
                "Mover"
            </Button>
        </div>
    }
    .into_any()
}
