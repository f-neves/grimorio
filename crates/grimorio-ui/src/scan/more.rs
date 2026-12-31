//! "Mais opções": tudo o que se corrige de uma carta, com o que vale agora à vista.

use leptos::prelude::*;

use super::{
    CardState, Entered,
    batch::{ENGLISH, Entry, PORTUGUESE, every_finish, lang_id},
    check::capital,
    question::picture,
    steady::{Act, aim, aim_at, moved, steady, steady_button},
    view::{Desk, alias, code, finish_name, lang_name, name_of, told, undo_button, year},
};
use crate::{add_card::CONDITIONS, shell::ScreenHeader};

/// Uma escolha. A que vale agora vem marcada, também para quem ouve.
fn chip(desk: Desk, entry: &Entry, label: String, act: Act, is_on: bool) -> AnyView {
    let offer = Some(aim_at(entry, act));
    let offer = Memo::new(move |_| offer.clone());
    let spoken = is_on.then(|| format!("{label}, é o que vale agora"));
    let class = if is_on {
        "button outline scan-on"
    } else {
        "button outline"
    };
    let spoken = Signal::stored(spoken);
    steady(class, offer, spoken, desk.run(), label.into_any())
}

fn part(title: &'static str, note: Option<String>, inside: Vec<AnyView>) -> AnyView {
    view! {
        <section>
            <h2>{title}</h2>
            <div class="scan-chips">{inside}</div>
            {note.map(|note| view! { <p>{note}</p> })}
        </section>
    }
    .into_any()
}

/// O idioma só se troca pelo que a edição tem: sem o id, não há como gravar.
fn langs(desk: Desk, entry: &Entry, entered: &Entered) -> AnyView {
    let now = entered.lang.as_deref().unwrap_or(ENGLISH);
    let mut langs = vec![ENGLISH, PORTUGUESE];
    if !langs.contains(&now) {
        langs.push(now);
    }
    let is_known = |lang: &&str| *lang == now || lang_id(&entered.print, lang).is_some();
    let (known, unknown): (Vec<_>, Vec<_>) = langs.into_iter().partition(is_known);
    let chips = known.into_iter().map(|lang| {
        let act = Act::Lang(lang.to_owned());
        chip(desk, entry, capital(lang_name(lang)), act, lang == now)
    });
    let unknown = unknown.first();
    let note = unknown.map(|lang| format!("Não conheço esta edição em {}.", lang_name(lang)));
    part("Idioma", note, chips.collect())
}

fn copies(desk: Desk, entry: &Entry) -> AnyView {
    let less = (entry.copies > 1).then(|| aim_at(entry, Act::RemoveOne));
    let less = Memo::new(move |_| less.clone());
    let more = Some(aim_at(entry, Act::AddOne));
    let more = Memo::new(move |_| more.clone());
    let button = |offer, spoken: &str, sign: &'static str| {
        let spoken = Signal::stored(Some(spoken.to_owned()));
        steady("button outline", offer, spoken, desk.run(), sign.into_any())
    };
    let inside = vec![
        button(less, "Tirar uma cópia", "−"),
        view! { <b>{entry.copies}</b> }.into_any(),
        button(more, "Somar uma cópia", "+"),
    ];
    part("Cópias", None, inside)
}

/// O que se muda da que está na leva.
fn parts(desk: Desk, entry: &Entry, entered: &Entered) -> AnyView {
    let finishes = every_finish(entered).into_iter().map(|one| {
        let label = capital(finish_name(one.finish));
        let is_on = one.finish == entered.finish;
        chip(desk, entry, label, Act::PickFinish(Box::new(one)), is_on)
    });
    let proxies = [(false, "Original"), (true, "Proxy")].map(|(is_proxy, label)| {
        let is_on = entry.is_proxy() == is_proxy;
        chip(desk, entry, label.to_owned(), Act::Proxy(is_proxy), is_on)
    });
    let conditions = CONDITIONS.map(|(one, _)| {
        let is_on = one == entered.condition;
        chip(
            desk,
            entry,
            one.code().to_owned(),
            Act::Condition(one),
            is_on,
        )
    });
    view! {
        {langs(desk, entry, entered)}
        {part("Acabamento", None, finishes.collect())}
        {part("Proxy", entry.proxy_note(), proxies.into())}
        {part("Condição", None, conditions.into())}
        {copies(desk, entry)}
    }
    .into_any()
}

fn inside(desk: Desk, entry: &Entry) -> AnyView {
    let own = entry.state.as_ref().and_then(CardState::entered);
    let entered = entry.entered().filter(|_| entry.has_copy());
    let wide = |label: String, act| chip(desk, entry, label, act, false);
    let mut acts = Vec::new();
    if entry.asks() {
        acts.push(wide("Conferir".to_owned(), Act::Answer));
    }
    let is_out = matches!(
        entry.state,
        Some(CardState::Out(_) | CardState::Same(_)) | None
    );
    if entry.entered().is_some() && entered.is_none() {
        acts.push(wide(Act::Redo.label().to_owned(), Act::Redo));
    } else if !is_out {
        acts.push(wide("É outra carta".to_owned(), Act::Hunt));
        if entry.name.is_some() {
            let label = entered.map_or("Escolher a edição".to_owned(), |entered| {
                let print = &entered.print;
                format!("Outra edição que não {} · {}", code(print), year(print))
            });
            acts.push(wide(label, Act::Widen));
        }
        acts.push(wide(Act::Cancel.label().to_owned(), Act::Cancel));
    }
    view! {
        <div class="scan-check">
            <span class="scan-thumb">{own.and_then(|own| picture(&own.print))}</span>
            <div>
                <h3>{name_of(entry)}</h3>
                {alias(entry).map(|alias| view! { <p>{alias}</p> })}
                <p role="status">{told(entry, false, desk.access)}</p>
            </div>
        </div>
        <div class="scan-chips">{acts}</div>
        {entered.map(|entered| parts(desk, entry, entered))}
    }
    .into_any()
}

pub(super) fn more(desk: Desk) -> impl IntoView {
    let entry = Memo::new(move |_| {
        let no = desk.more.get()?;
        desk.batch.read().get(no).cloned()
    });
    Effect::new(move |_| {
        // Um idioma ou um acabamento a mais empurra o que vem embaixo.
        entry.track();
        moved();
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
            {move || entry.read().as_ref().map(|entry| inside(desk, entry))}
        </div>
        <div class="scan-foot">
            {undo_button(desk)}
            {steady_button("button primary", back, Signal::stored(None), desk.run())}
        </div>
    }
}
