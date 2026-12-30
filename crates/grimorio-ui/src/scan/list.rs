//! A leva inteira: o que espera resposta, o que entrou e o que ficou de fora.

use leptos::prelude::*;

use super::{
    CardState, Out,
    batch::Entry,
    card::printed_name,
    steady::{Act, aim, aim_at, steady_button},
    view::{Desk, alias, code, name_of, proxy, switch_lang, told},
};
use crate::{collection_list::counted, shell::ScreenHeader};

/// Os três grupos, na ordem em que aparecem.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Group {
    Open,
    In,
    Out,
}

impl Group {
    fn of(entry: &Entry) -> Option<Self> {
        if entry.needs_care() {
            return Some(Self::Open);
        }
        match entry.state.as_ref()? {
            CardState::In(_) if entry.has_copy() => Some(Self::In),
            _ => Some(Self::Out),
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Open => "Por resolver",
            Self::In => "Entraram",
            Self::Out => "Fora da coleção",
        }
    }
}

/// O que dá para fazer com a carta.
fn acts(entry: &Entry) -> [Option<Act>; 5] {
    if entry.asks() {
        return [
            Some(Act::Answer),
            entry.error.is_some().then_some(Act::Retry),
            None,
            None,
            None,
        ];
    }
    let is_failed = entry.error.is_some();
    match &entry.state {
        Some(CardState::In(_)) if is_failed => [
            Some(Act::Retry),
            (entry.copies > 0).then_some(Act::Undo),
            None,
            None,
            None,
        ],
        Some(CardState::In(_)) if entry.copies == 0 => [Some(Act::Redo), None, None, None, None],
        Some(CardState::In(_)) => [
            Some(Act::AddOne),
            Some(Act::Undo),
            Some(Act::Fix),
            proxy(entry),
            switch_lang(entry),
        ],
        _ if is_failed => [Some(Act::Retry), None, None, None, None],
        Some(CardState::Unread) => [
            Some(Act::Hunt),
            Some(Act::Drop(Out::Dropped)),
            None,
            None,
            None,
        ],
        _ => [None, None, None, None, None],
    }
}

fn line(desk: Desk, no: u32) -> impl IntoView {
    let entry = Memo::new(move |_| desk.batch.read().get(no).cloned());
    let name = Signal::derive(move || entry.read().as_ref().map(name_of));
    let text = move || {
        let entry = entry.read();
        entry.as_ref().map(|entry| told(entry, false, desk.access))
    };
    let place = move || {
        let batch = desk.batch.read();
        batch.place(no).map(|(place, _)| format!("{place}ª · "))
    };
    let button = |at: usize| {
        let offer = Memo::new(move |_| {
            if desk.batch.read().is_ending() {
                return None;
            }
            let entry = entry.read();
            let entry = entry.as_ref()?;
            acts(entry)[at].clone().map(|act| aim_at(entry, act))
        });
        // O que não serve a esta carta não guarda lugar.
        let is_here = Memo::new(move |_| offer.read().is_some());
        move || {
            is_here
                .get()
                .then(|| steady_button("button outline", offer, name, desk.run()))
        }
    };
    view! {
        <li class="scan-line">
            <div>
                <h3>{name}</h3>
                {move || entry.read().as_ref().and_then(alias).map(|alias| view! { <p>{alias}</p> })}
                <p>{place} {text}</p>
            </div>
            <div class="scan-acts">{(0..5).map(button).collect_view()}</div>
        </li>
    }
}

fn group(desk: Desk, group: Group) -> impl IntoView {
    let cards = Memo::new(move |_| {
        let batch = desk.batch.read();
        let cards = batch.entries().iter().rev();
        let cards = cards.filter(|entry| Group::of(entry) == Some(group));
        cards.map(|entry| entry.no).collect::<Vec<_>>()
    });
    let is_empty = Memo::new(move |_| cards.read().is_empty());
    move || {
        (!is_empty.get()).then(|| {
            view! {
                <section>
                    <h2>{group.title()}</h2>
                    <ul class="scan-lines">
                        <For
                            each=move || cards.get()
                            key=|no| *no
                            children=move |no| line(desk, no)
                        />
                    </ul>
                </section>
            }
        })
    }
}

pub(super) fn list(desk: Desk) -> impl IntoView {
    let batch = desk.batch;
    let title = Signal::derive(move || {
        let count = batch.read().count();
        format!("Leva · {}", counted(count.into(), "cópia", "cópias"))
    });
    let finish = Memo::new(move |_| {
        let can = batch.read().can_finish() && !batch.read().is_ending();
        can.then(|| aim(0, Act::Finish))
    });
    // Só informa: a mesma carta com outras no meio entra sem perguntar.
    let many = move || {
        let batch = batch.read();
        let many = batch.many();
        let many = many.iter();
        let many = many.map(|(print, copies)| {
            let name = printed_name(print).unwrap_or(&print.name);
            format!("{name}, {}: {copies}", code(print))
        });
        let many = many.collect::<Vec<_>>().join(" · ");
        (!many.is_empty()).then(|| view! { <p>{format!("Entraram mais de uma vez: {many}.")}</p> })
    };
    let why = move || {
        let batch = batch.read();
        if let Some(error) = batch.end_error() {
            return format!("A leva não terminou. {}", desk.access.explain(error));
        }
        if batch.is_ending() {
            "Terminando…".to_owned()
        } else if batch.entries().is_empty() {
            "Nenhuma carta ainda.".to_owned()
        } else if batch.can_finish() {
            if desk.is_rehearsal() {
                "Este ensaio some, e o próximo começa vazio.".to_owned()
            } else {
                "As cartas ficam na coleção, e a próxima leva começa vazia.".to_owned()
            }
        } else if batch.is_writing() {
            "Gravando…".to_owned()
        } else {
            "Para terminar, resolva o que falta.".to_owned()
        }
    };
    view! {
        <ScreenHeader title parent="/menus"/>
        <div class="scan-list">
            <p class="unseen scan-title" tabindex="-1">
                {title}
            </p>
            {many}
            {group(desk, Group::Open)} {group(desk, Group::In)} {group(desk, Group::Out)}
        </div>
        <div class="scan-foot scan-end">
            <p role="status">{why}</p>
            {steady_button("button primary", finish, Signal::stored(None), desk.run())}
        </div>
    }
}
