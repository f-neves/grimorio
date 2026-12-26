//! O que a janela de mover mostra, no pedaço de mudar a coleção: os locais e, de uma linha só,
//! quantas cópias vão.

use grimorio_core::collection::{Location, LocationId, SomeCopies};
use leptos::prelude::*;

use super::{
    Screen,
    act::{back, is_one, leave_picking, what},
    change::{Change, Line, Words},
    ready,
};
use crate::{
    collection_list::counted,
    icons,
    parts::{Button, ButtonKind, Icon, Stepper, typed_quantity},
};

/// O que o pedaço precisa da tela.
#[derive(Clone, Copy)]
pub(crate) struct MoveWork(pub(super) Screen);

/// O conteúdo da janela. Muda com as cartas e com os locais.
pub(crate) fn move_work(MoveWork(screen): MoveWork) -> AnyView {
    (move || move_choices(screen)).into_any()
}

/// Para onde vão as cartas, e quantas.
fn move_choices(screen: Screen) -> AnyView {
    let cards = screen.target.get();
    let edits = screen.edits();
    let most = match &*cards {
        [card] => card.quantity,
        _ => 1,
    };
    let value = RwSignal::new(most.to_string());
    let count = move || typed_quantity(&value.read()).filter(|count| (1..=most).contains(count));
    let can = Signal::derive(move || edits.is_free());
    let choose = Callback::new(move |(to, place): (Option<LocationId>, String)| {
        let cards = screen.target.get_untracked();
        if !can.get_untracked() {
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
        let void = screen.places().void;
        screen.moving().close_then(move || {
            if void.with_untracked(Option::is_some) {
                return;
            }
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
    view! {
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
