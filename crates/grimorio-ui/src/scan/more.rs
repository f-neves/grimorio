//! "Mais opções": tudo o que se corrige de uma carta, com o que vale agora à vista.

use grimorio_core::csv::CardFinish;
use leptos::{html, prelude::*};

use super::{
    CardState, Entered,
    batch::{ENGLISH, Entry, PORTUGUESE, every_finish, lang_id},
    check::capital,
    question::picture,
    steady::{Act, aim, aim_at, moved, steady, steady_button},
    view::{Desk, alias, finish_name, lang_name, name_of, told, undo_button},
};
use crate::{add_card::CONDITIONS, shell::ScreenHeader};

/// A carta, como está agora.
type Now = Memo<Option<Entry>>;

/// Uma escolha. A que vale agora vem marcada, também para quem ouve. O botão é o mesmo enquanto a
/// carta muda, e quem está nele não perde o lugar.
fn chip(
    desk: Desk,
    now: Now,
    label: String,
    act: impl Fn(&Entry) -> Option<Act> + Send + Sync + 'static,
    is_on: impl Fn(&Entry) -> bool + Send + Sync + 'static,
) -> AnyView {
    let offer = Memo::new(move |_| {
        let now = now.read();
        let entry = now.as_ref()?;
        act(entry).map(|act| aim_at(entry, act))
    });
    let is_on = Memo::new(move |_| now.read().as_ref().is_some_and(&is_on));
    let name = label.clone();
    let spoken = Signal::derive(move || is_on.get().then(|| format!("{name}, é o que vale agora")));
    let button = steady(
        "button outline",
        offer,
        spoken,
        desk.run(),
        label.into_any(),
    );
    view! {
        <span class="scan-chip" class:scan-on=is_on>
            {button}
        </span>
    }
    .into_any()
}

fn part(title: &'static str, note: AnyView, inside: Vec<AnyView>) -> AnyView {
    view! {
        <section>
            <h2>{title}</h2>
            <div class="scan-chips">{inside}</div>
            {note}
        </section>
    }
    .into_any()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    /// Na leva, ou ainda pode vir a estar.
    Here,
    /// Cancelada, com o que se sabe dela.
    Canceled,
    Out,
}

/// O que há para escolher. Enquanto isto não muda, os botões são os mesmos.
#[derive(Clone, PartialEq)]
struct Choices {
    asks: bool,
    is_named: bool,
    place: Place,
    /// Do que está na leva: os idiomas, os que não se conhecem nesta edição e os acabamentos.
    own: Option<(Vec<String>, Option<String>, Vec<CardFinish>)>,
}

impl Choices {
    fn of(entry: &Entry) -> Self {
        let entered = entry.entered().filter(|_| entry.has_copy());
        let is_out = matches!(
            entry.state,
            Some(CardState::Out(_) | CardState::Same(_)) | None
        );
        let place = if entry.entered().is_some() && entered.is_none() {
            Place::Canceled
        } else if is_out {
            Place::Out
        } else {
            Place::Here
        };
        let own = entered.map(|entered| {
            let (known, unknown) = langs(entered);
            let finishes = every_finish(entered).into_iter().map(|one| one.finish);
            (known, unknown, finishes.collect())
        });
        Self {
            asks: entry.asks(),
            is_named: entry.name.is_some(),
            place,
            own,
        }
    }
}

/// O idioma só se troca pelo que a edição tem: sem o id, não há como gravar.
fn langs(entered: &Entered) -> (Vec<String>, Option<String>) {
    let now = entered.lang.as_deref().unwrap_or(ENGLISH);
    let mut langs = vec![ENGLISH, PORTUGUESE];
    if !langs.contains(&now) {
        langs.push(now);
    }
    let is_known = |lang: &&str| *lang == now || lang_id(&entered.print, lang).is_some();
    let (known, unknown): (Vec<_>, Vec<_>) = langs.into_iter().partition(is_known);
    let known = known.into_iter().map(str::to_owned).collect();
    (known, unknown.first().map(|lang| (*lang).to_owned()))
}

fn copies(desk: Desk, now: Now) -> AnyView {
    let button = |spoken: &str, sign: &'static str, act: fn(&Entry) -> Option<Act>| {
        let offer = Memo::new(move |_| {
            let now = now.read();
            let entry = now.as_ref()?;
            act(entry).map(|act| aim_at(entry, act))
        });
        let spoken = Signal::stored(Some(spoken.to_owned()));
        steady("button outline", offer, spoken, desk.run(), sign.into_any())
    };
    let count = move || now.read().as_ref().map(|entry| entry.copies);
    let inside = vec![
        button("Tirar uma cópia", "−", |entry| {
            (entry.copies > 1).then_some(Act::RemoveOne)
        }),
        view! { <b>{count}</b> }.into_any(),
        button("Somar uma cópia", "+", |_| Some(Act::AddOne)),
    ];
    part("Cópias", ().into_any(), inside)
}

/// O que se muda da que está na leva.
fn parts(
    desk: Desk,
    now: Now,
    known: Vec<String>,
    unknown: Option<String>,
    finishes: Vec<CardFinish>,
) -> AnyView {
    let langs = known.into_iter().map(|lang| {
        let label = capital(lang_name(&lang));
        let act = Act::Lang(lang.clone());
        let is_on = move |entry: &Entry| {
            let entered = entry.entered();
            entered.is_some_and(|now| now.lang.as_deref().unwrap_or(ENGLISH) == lang)
        };
        chip(desk, now, label, move |_| Some(act.clone()), is_on)
    });
    let unknown = unknown.map(|lang| {
        let note = format!("Não conheço esta edição em {}.", lang_name(&lang));
        view! { <p>{note}</p> }
    });
    let finishes = finishes.into_iter().map(|finish| {
        let label = capital(finish_name(finish));
        let act = move |entry: &Entry| {
            let mut all = every_finish(entry.entered()?).into_iter();
            let one = all.find(|one| one.finish == finish)?;
            Some(Act::PickFinish(Box::new(one)))
        };
        let is_on = move |entry: &Entry| entry.entered().is_some_and(|now| now.finish == finish);
        chip(desk, now, label, act, is_on)
    });
    let proxies = [(false, "Original"), (true, "Proxy")].map(|(is_proxy, label)| {
        let act = move |_: &Entry| Some(Act::IsProxy(is_proxy));
        let is_on = move |entry: &Entry| entry.is_proxy() == is_proxy;
        chip(desk, now, label.to_owned(), act, is_on)
    });
    let why = move || now.read().as_ref().and_then(Entry::proxy_note);
    let conditions = CONDITIONS.map(|(one, _)| {
        let act = move |_: &Entry| Some(Act::Condition(one));
        let is_on = move |entry: &Entry| entry.entered().is_some_and(|now| now.condition == one);
        chip(desk, now, one.code().to_owned(), act, is_on)
    });
    view! {
        {part("Idioma", unknown.into_any(), langs.collect())}
        {part("Acabamento", ().into_any(), finishes.collect())}
        {part("Proxy", view! { <p>{why}</p> }.into_any(), proxies.into())}
        {part("Condição", ().into_any(), conditions.into())}
        {copies(desk, now)}
    }
    .into_any()
}

fn inside(desk: Desk, now: Now, choices: Choices) -> AnyView {
    let wide = |label: &str, act: Act| {
        chip(
            desk,
            now,
            label.to_owned(),
            move |_| Some(act.clone()),
            |_| false,
        )
    };
    let mut acts = Vec::new();
    if choices.asks {
        acts.push(wide("Conferir", Act::Answer));
    }
    if choices.place == Place::Canceled {
        acts.push(wide(Act::Redo.label(), Act::Redo));
    } else if choices.place == Place::Here {
        acts.push(wide("É outra carta", Act::Hunt));
        if choices.is_named {
            let is_in = choices.own.is_some();
            let label = if is_in {
                "Outra edição"
            } else {
                "Escolher a edição"
            };
            acts.push(wide(label, Act::Widen));
        }
        acts.push(wide(Act::Cancel.label(), Act::Cancel));
    }
    let own = choices
        .own
        .map(|(known, unknown, finishes)| parts(desk, now, known, unknown, finishes));
    view! {
        <div class="scan-pair">{acts}</div>
        {own}
    }
    .into_any()
}

/// A carta: a imagem, o nome e em que pé está.
fn face(desk: Desk, entry: &Entry) -> AnyView {
    let own = entry.state.as_ref().and_then(CardState::entered);
    view! {
        <div class="scan-check">
            <span class="scan-thumb">{own.and_then(|own| picture(&own.print))}</span>
            <div>
                <h3>{name_of(entry)}</h3>
                {alias(entry).map(|alias| view! { <p>{alias}</p> })}
                <p role="status">{told(entry, false, desk.access)}</p>
            </div>
        </div>
    }
    .into_any()
}

pub(super) fn more(desk: Desk) -> impl IntoView {
    let entry = Memo::new(move |_| {
        let no = desk.more.get()?;
        desk.batch.read().get(no).cloned()
    });
    let choices = Memo::new(move |_| entry.read().as_ref().map(Choices::of));
    Effect::new(move |_| {
        choices.track();
        moved();
    });
    // O que se diz dela pode tomar mais uma linha, e só isso empurra os botões.
    let top = NodeRef::<html::Div>::new();
    let height = StoredValue::new(0);
    Effect::new(move |_| {
        entry.track();
        let Some(top) = top.get() else {
            return;
        };
        let now = top.offset_height();
        if height.get_value() != now {
            height.set_value(now);
            moved();
        }
    });
    // Aberta da câmera, dela se volta lendo.
    let back = Memo::new(move |_| {
        let act = if desk.is_over_camera() {
            Act::Resume
        } else {
            Act::Back
        };
        Some(aim(0, act))
    });
    view! {
        <ScreenHeader title="Mais opções" parent="/menus"/>
        <div class="scan-list scan-more">
            <p class="unseen scan-title" tabindex="-1">
                "Mais opções"
            </p>
            <div node_ref=top>{move || entry.read().as_ref().map(|entry| face(desk, entry))}</div>
            {move || choices.get().map(|choices| inside(desk, entry, choices))}
        </div>
        <div class="scan-foot">
            {undo_button(desk)}
            {steady_button("button primary", back, Signal::stored(None), desk.run())}
        </div>
    }
}
