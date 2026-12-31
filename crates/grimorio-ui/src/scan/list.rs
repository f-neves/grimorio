//! A leva inteira: o que espera resposta, o que entrou e o que ficou de fora.

use leptos::prelude::*;

use super::{
    CardState,
    batch::Entry,
    card::printed_name,
    steady::{Act, aim, aim_at, moved, steady_button},
    view::{Desk, alias, code, header, name_of, told},
};
use crate::collection_list::counted;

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

/// O que dá para fazer com a carta. O resto está em "Mais opções".
fn acts(entry: &Entry) -> [Option<Act>; 3] {
    let retry = entry.error.is_some().then_some(Act::Retry);
    match &entry.state {
        _ if entry.asks() => [Some(Act::Answer), retry, None],
        Some(CardState::In(_)) if entry.copies == 0 => [retry.or(Some(Act::Redo)), None, None],
        Some(CardState::In(_)) => [
            retry.or(Some(Act::AddOne)),
            Some(Act::Cancel),
            Some(Act::More),
        ],
        Some(CardState::Unread) => [retry.or(Some(Act::Hunt)), Some(Act::Cancel), None],
        _ => [retry, None, None],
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
        // O que não serve a esta carta não guarda lugar.
        let offer = Memo::new(move |_| {
            if desk.batch.read().is_ending() {
                return None;
            }
            let entry = entry.read();
            let entry = entry.as_ref()?;
            let act = acts(entry).into_iter().nth(at)?;
            act.map(|act| aim_at(entry, act))
        });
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
            <div class="scan-acts">{[0, 1, 2].map(button)}</div>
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
    Effect::new(move |_| {
        // A que muda de grupo sai, e a de baixo sobe para o lugar dela.
        cards.track();
        moved();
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
    // O que falta conferir não segura o fim: a tela avisa quantas ficam de fora.
    let waiting = Memo::new(move |_| batch.read().waiting().len());
    let finish = Memo::new(move |_| {
        let batch = batch.read();
        if batch.is_ending() || desk.is_leaving.get() {
            return None;
        }
        if waiting.get() > 0 {
            let can = batch.problem_count() == 0 && !batch.is_writing();
            return can.then(|| aim(0, Act::FinishAnyway));
        }
        batch.can_finish().then(|| aim(0, Act::Finish))
    });
    let check = Memo::new(move |_| {
        let is_open = waiting.get() > 0 && !desk.is_leaving.get();
        is_open.then(|| aim(0, Act::OpenCheck))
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
        } else if batch.is_writing() || desk.is_leaving.get() {
            "Gravando…".to_owned()
        } else if waiting.get() > 0 && batch.problem_count() == 0 {
            let count = u64::try_from(waiting.get()).unwrap_or_default();
            let end = "por conferir não entra se terminar agora. O que já entrou fica.";
            let ends = "por conferir não entram se terminar agora. O que já entrou fica.";
            counted(count, &format!("carta {end}"), &format!("cartas {ends}"))
        } else {
            "Para terminar, resolva o que falta.".to_owned()
        }
    };
    view! {
        {header(title)}
        <div class="scan-list">
            <p class="unseen scan-title" tabindex="-1">
                {title}
            </p>
            {many}
            {group(desk, Group::Open)} {group(desk, Group::In)} {group(desk, Group::Out)}
        </div>
        <div class="scan-foot scan-end" class:offering=move || check.read().is_some()>
            <p role="status">{why}</p>
            {steady_button("button outline", check, Signal::stored(None), desk.run())}
            {steady_button("button primary", finish, Signal::stored(None), desk.run())}
        </div>
    }
}
