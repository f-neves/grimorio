//! O que a janela de editar mostra, no pedaço de mudar a coleção: o menu do que se muda e as
//! escolhas de cada um. A fila não vem: `CardWork` traz por onde pedir.

use grimorio_core::{
    collection::{CollectionCard, LocationId},
    csv::{CardCondition, CardFinish},
    tags::{TagEdit, TagKey},
};
use leptos::{html, prelude::*, wasm_bindgen::JsCast, web_sys};

use super::{
    Found, Labels,
    act::{is_one, what},
    card_change::{Edited, Wish, joined, remake},
    card_edition::edition_form,
    change::{Change, Line, Words},
    edition,
    place_work::{Rest, rested, start},
    ready, tag_label,
};
use crate::{
    collection_list::{Cards, counted, finish_label},
    icons,
    langs::lang_name,
    modal::Modal,
    parts::{Button, ButtonKind, Icon, Stepper, typed_quantity},
};

/// O que se muda.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Kind {
    Condition,
    Finish,
    Edition,
    Tags,
    Proxy,
    Trade,
}

/// Um pedido para a fila: a mudança, o nome, o que dizer e as linhas como estavam.
type Asked = (Change, String, Words, Vec<Line>);

/// O que o pedaço precisa da tela.
#[derive(Clone, Copy)]
pub(crate) struct CardWork {
    pub(super) target: RwSignal<Vec<CollectionCard>>,
    /// `None` no menu.
    pub(super) kind: RwSignal<Option<Kind>>,
    pub(super) modal: Modal,
    pub(super) read: RwSignal<Found<Cards>>,
    pub(super) labels: Labels,
    /// O nome de um local, se ele se conhece.
    pub(super) place: Callback<Option<LocationId>, Option<String>>,
    /// Dá para pedir agora?
    pub(super) can: Signal<bool>,
    /// Fecha a janela e põe na fila.
    pub(super) push: Callback<Asked>,
}

impl CardWork {
    /// Pede a mudança em `count` cópias, se é uma linha só, ou em tudo.
    pub(super) fn ask(self, wish: &Wish, count: Option<u32>) {
        if !self.can.get_untracked() {
            return;
        }
        let cards = self.target.get_untracked();
        let part = match &*cards {
            [card] => count.filter(|count| *count < card.quantity),
            _ => None,
        };
        let edited = {
            let read = self.read.read_untracked();
            let all = ready(&read).map_or(&[][..], |cards| &cards.all);
            Edited::new(wish.clone(), cards, part, all)
        };
        let cards = edited.cards();
        if cards.is_empty() {
            self.modal.close();
            return;
        }
        let name = what(cards);
        let is_one = part.map_or_else(|| is_one(cards), |part| part == 1);
        let now = untrack(|| self.describe(wish, is_one));
        let some = part.map_or_default(|part| {
            let copies = counted(part.into(), "cópia", "cópias");
            format!(", {copies}")
        });
        let back = if is_one {
            "voltou a ser como era"
        } else {
            "voltaram a ser como eram"
        };
        let words = Words {
            done: format!("{name}{some}: {now}"),
            undone: format!("{name}{some}: {back}"),
        };
        let was = cards.iter().map(Line::of).collect();
        let change = Change::Remake(remake(edited));
        self.push.run((change, name, words, was));
    }

    /// Como elas ficaram, para a barra.
    fn describe(self, wish: &Wish, is_one: bool) -> String {
        let text = match wish {
            Wish::Condition(condition) => return format!("agora {}", condition.code()),
            Wish::Finish(finish) => return format!("agora {}", finish_text(*finish)),
            Wish::Edition(printing, finish) => {
                let set = printing.set_code.to_uppercase();
                let number = &printing.collector_number;
                let lang = lang_name(&printing.lang);
                return format!("agora {set} {number} · {lang}, {}", finish_text(*finish));
            }
            Wish::Tags(edit) => {
                let part = |word: &str, tags: &[TagKey]| {
                    let tags = tags.iter().map(|tag| tag_label(self.labels, &tag.0));
                    let tags: Vec<_> = tags.collect();
                    (!tags.is_empty()).then(|| format!("{word} {}", tags.join(", ")))
                };
                let parts = [part("com", &edit.put), part("sem", &edit.take)];
                let parts: Vec<_> = parts.into_iter().flatten().collect();
                return parts.join("; ");
            }
            Wish::Proxy(true) if is_one => "agora é proxy",
            Wish::Proxy(true) => "agora são proxies",
            Wish::Proxy(false) if is_one => "agora é carta de verdade",
            Wish::Proxy(false) => "agora são cartas de verdade",
            Wish::Trade(true) => "agora para troca",
            Wish::Trade(false) => "fora da troca",
        };
        text.to_owned()
    }

    /// O que as cartas têm agora.
    fn value(self, kind: Kind, card: &CollectionCard) -> String {
        match kind {
            Kind::Condition => card.condition.code().to_owned(),
            Kind::Finish => finish_label(card.finish).to_owned(),
            Kind::Edition => edition(card),
            Kind::Tags if card.tags.is_empty() => "Nenhuma".to_owned(),
            Kind::Tags => {
                let tags = card.tags.iter().map(|tag| tag_label(self.labels, &tag.0));
                tags.collect::<Vec<_>>().join(", ")
            }
            Kind::Proxy => yes_or_no(card.proxy),
            Kind::Trade => yes_or_no(card.for_trade),
        }
    }
}

fn yes_or_no(is_so: bool) -> String {
    if is_so { "Sim" } else { "Não" }.to_owned()
}

/// O acabamento no meio de uma frase.
pub(super) fn finish_text(finish: CardFinish) -> &'static str {
    match finish {
        CardFinish::Nonfoil => "comum",
        other => finish_label(other),
    }
}

/// O conteúdo da janela. O menu o troca, na mesma janela.
pub(crate) fn card_work(work: CardWork) -> AnyView {
    let rest = Rest::default();
    let inside = move || {
        let cards = work.target.get();
        match work.kind.get() {
            None => menu(work, rest, &cards),
            Some(Kind::Tags) => tag_form(work, cards),
            Some(Kind::Edition) => edition_form(work, cards),
            Some(kind) => choices(work, kind, &cards),
        }
    };
    rested(rest, inside)
}

/// "Cancelar", sozinho embaixo de uma lista.
fn cancel(work: CardWork) -> AnyView {
    view! {
        <Button kind=ButtonKind::Outline on_click=move || work.modal.close()>
            "Cancelar"
        </Button>
    }
    .into_any()
}

/// "Cancelar" e o botão que grava. Parado, ele continua com o foco.
pub(super) fn save(work: CardWork, can: Signal<bool>, run: impl Fn() + 'static) -> AnyView {
    view! {
        <div class="dialog-buttons places">
            <Button kind=ButtonKind::Ghost on_click=move || work.modal.close()>
                "Cancelar"
            </Button>
            <button
                type="button"
                class="button primary"
                aria-disabled=move || (!can.get()).to_string()
                on:click=move |_| {
                    if can.get_untracked() {
                        run();
                    }
                }
            >
                "Gravar"
            </button>
        </div>
    }
    .into_any()
}

/// Por que a edição não se escolhe para estas linhas de uma vez. Ela é uma das edições de uma carta
/// só, e duas cartas podem ter o mesmo nome.
fn why_no_edition(cards: &[CollectionCard]) -> Option<&'static str> {
    let [first, others @ ..] = cards else {
        return None;
    };
    if others.is_empty() {
        None
    } else if cards.iter().any(|card| card.oracle_id.is_none()) {
        Some(
            "Uma destas cartas ainda não foi identificada. Para mudar a edição, abra uma linha por vez.",
        )
    } else {
        let is_same = |card: &CollectionCard| {
            card.oracle_id == first.oracle_id && card.finish == first.finish
        };
        (!others.iter().all(is_same)).then_some(
            "Para mudar a edição, marque só linhas da mesma carta e do mesmo acabamento.",
        )
    }
}

fn menu(work: CardWork, rest: Rest, cards: &[CollectionCard]) -> AnyView {
    let first = NodeRef::<html::Div>::new();
    // O pedaço pode chegar depois que a janela abriu.
    Effect::new(move || {
        let button = first.get().and_then(|menu| menu.first_element_child());
        if let Some(button) = button {
            let _ = button.unchecked_into::<web_sys::HtmlElement>().focus();
        }
    });
    let why = why_no_edition(cards);
    let row = |(kind, label, icon): (Kind, &'static str, &'static str)| {
        let mut values = cards.iter().map(|card| work.value(kind, card));
        let value = values.next().unwrap_or_default();
        let value = if values.all(|other| other == value) {
            value
        } else {
            "Várias".to_owned()
        };
        let on_click = move |_| {
            rest.start();
            work.kind.set(Some(kind));
        };
        view! {
            <button type="button" class="action" on:click=on_click>
                <Icon path=icon/>
                <span class="action-label">{label}</span>
                <span class="action-value">{value}</span>
            </button>
        }
        .into_any()
    };
    let mut kinds = vec![
        (Kind::Condition, "Condição", icons::CARDS_OUTLINE),
        (Kind::Finish, "Acabamento", icons::IMAGE),
        (Kind::Edition, "Edição", icons::CARD_SEARCH),
        (Kind::Tags, "Etiquetas", icons::BOOKMARK),
        (Kind::Proxy, "Proxy", icons::PROXY),
        (Kind::Trade, "Para troca", icons::SWAP),
    ];
    kinds.retain(|(kind, ..)| why.is_none() || *kind != Kind::Edition);
    let rows: Vec<AnyView> = kinds.into_iter().map(row).collect();
    let hint = why.map(|why| view! { <p class="deck-hint">{why}</p> });
    view! {
        <div node_ref=first class="actions">
            {rows}
        </div>
        {hint}
        {cancel(work)}
    }
    .into_any()
}

/// Quantas cópias se podem mudar: as da linha, se é uma só.
fn most_of(cards: &[CollectionCard]) -> u32 {
    match cards {
        [card] => card.quantity,
        _ => 1,
    }
}

/// O número do campo antes de se escolher: todas.
pub(super) fn every_copy(cards: &[CollectionCard]) -> RwSignal<String> {
    RwSignal::new(most_of(cards).to_string())
}

/// O número escrito, e o campo dele se a única linha tem mais de uma cópia.
pub(super) fn how_many(
    cards: &[CollectionCard],
    value: RwSignal<String>,
) -> (Signal<Option<u32>>, Option<AnyView>) {
    let most = most_of(cards);
    let count = Signal::derive(move || {
        typed_quantity(&value.read()).filter(|count| (1..=most).contains(count))
    });
    let field = (most > 1).then(|| {
        view! {
            <p class="deck-hint">{format!("Quantas das {most} cópias")}</p>
            <Stepper value before=most/>
        }
        .into_any()
    });
    (count, field)
}

/// Avisa, antes, que as cópias que mudam ficam com as etiquetas da linha a que se juntam. A linha
/// inteira leva as dela junto. Não depende do número escrito: o aviso que chega com ele tiraria o
/// "− n +" de baixo do dedo. Uma mudança sem nome é a única que há.
pub(super) fn joining(
    work: CardWork,
    cards: &[CollectionCard],
    wishes: Box<dyn Fn() -> Vec<(&'static str, Wish)> + Send>,
) -> Option<AnyView> {
    let [card] = cards else {
        return None;
    };
    if card.quantity < 2 {
        return None;
    }
    let card = card.clone();
    let text = move || {
        let read = work.read.read();
        let all = ready(&read)?;
        // Já em outro local: as linhas de lá não estão aqui para se conferir.
        if all.find(&card.id.0).is_none() {
            wishes().iter().find(|(_, wish)| !wish.is_in(&card))?;
            let place = match (&card.location, work.place.run(card.location.clone())) {
                (None, _) => "sem local".to_owned(),
                (_, Some(name)) => format!("em {name}"),
                (_, None) => "no local dela".to_owned(),
            };
            return Some(format!(
                "Se mudar só parte das cópias e já houver uma linha igual {place}, elas ficam com as etiquetas dela."
            ));
        }
        let line = |(label, wish): (&'static str, Wish)| {
            let tags = &joined(&wish, &card, &all.all)?.tags;
            let tags: Vec<_> = tags
                .iter()
                .map(|tag| tag_label(work.labels, &tag.0))
                .collect();
            let tags = if tags.is_empty() {
                "sem etiquetas".to_owned()
            } else {
                tags.join(", ")
            };
            Some(if label.is_empty() {
                format!(": {tags}")
            } else {
                format!(". {label}: {tags}")
            })
        };
        let lines: String = wishes().into_iter().filter_map(line).collect();
        (!lines.is_empty()).then(|| {
            format!(
                "Se mudar só parte das cópias, elas ficam com as etiquetas da linha a que se juntam{lines}."
            )
        })
    };
    Some(
        view! {
            <p class="deck-hint" role="status">
                {text}
            </p>
        }
        .into_any(),
    )
}

/// Uma escolha por botão, e o toque grava.
fn choices(work: CardWork, kind: Kind, cards: &[CollectionCard]) -> AnyView {
    let (question, mut wishes) = options(kind);
    // Como todas já são não é escolha.
    wishes.retain(|(_, wish)| cards.iter().any(|card| !wish.is_in(card)));
    let (count, how_many) = how_many(cards, every_copy(cards));
    let all = wishes.clone();
    let joining = joining(work, cards, Box::new(move || all.clone()));
    let row = |(label, wish): (&'static str, Wish)| {
        view! {
            <button
                type="button"
                class="action"
                disabled=move || count.get().is_none()
                aria-disabled=move || (!work.can.get()).to_string()
                on:click=move |_| work.ask(&wish, count.get_untracked())
            >
                <Icon path=icons::CHEVRON_RIGHT/>
                <span>{label}</span>
            </button>
        }
        .into_any()
    };
    let rows: Vec<AnyView> = wishes.into_iter().map(row).collect();
    view! {
        {start(question.into_any())}
        {how_many}
        {joining}
        <div class="actions places">{rows}</div>
        {cancel(work)}
    }
    .into_any()
}

fn options(kind: Kind) -> (&'static str, Vec<(&'static str, Wish)>) {
    match kind {
        Kind::Condition => {
            let label = |condition| match condition {
                CardCondition::NearMint => "NM · Praticamente nova",
                CardCondition::SlightlyPlayed => "SP · Pouco usada",
                CardCondition::ModeratelyPlayed => "MP · Usada",
                CardCondition::HeavilyPlayed => "HP · Muito usada",
                CardCondition::Damaged => "DMG · Danificada",
            };
            let all = [
                CardCondition::NearMint,
                CardCondition::SlightlyPlayed,
                CardCondition::ModeratelyPlayed,
                CardCondition::HeavilyPlayed,
                CardCondition::Damaged,
            ];
            let wishes = all.map(|condition| (label(condition), Wish::Condition(condition)));
            ("Escolha a condição.", wishes.into())
        }
        Kind::Finish => {
            let all = [CardFinish::Nonfoil, CardFinish::Foil, CardFinish::Etched];
            let wishes = all.map(|finish| (finish_label(finish), Wish::Finish(finish)));
            (
                "Escolha o acabamento. Nem toda edição existe em todos: confira na carta.",
                wishes.into(),
            )
        }
        Kind::Proxy => {
            let wishes = [
                ("É proxy", Wish::Proxy(true)),
                ("É carta de verdade", Wish::Proxy(false)),
            ];
            ("Proxies são contados à parte das cartas.", wishes.into())
        }
        Kind::Trade => {
            let wishes = [
                ("Pôr para troca", Wish::Trade(true)),
                ("Tirar da troca", Wish::Trade(false)),
            ];
            ("A marca de troca aparece na lista.", wishes.into())
        }
        // Têm formulário próprio.
        Kind::Edition | Kind::Tags => ("", Vec::new()),
    }
}

/// As etiquetas, ligadas ou não, e um botão que grava todas de uma vez.
fn tag_form(work: CardWork, cards: Vec<CollectionCard>) -> AnyView {
    // Só as que a pessoa mudou.
    let changes = RwSignal::new(Vec::<(String, bool)>::new());
    let hint = match &*cards {
        [card] if card.quantity > 1 => format!(
            "Escolha as etiquetas. Elas valem para as {} cópias desta linha.",
            card.quantity
        ),
        _ => "Escolha as etiquetas.".to_owned(),
    };
    let chips = move || {
        // Na ordem em que o banco as diz, e no fim as que ele não conhece.
        let mut keys: Vec<String> = work
            .labels
            .read()
            .iter()
            .map(|(key, _)| key.clone())
            .collect();
        for tag in cards.iter().flat_map(|card| &card.tags) {
            if !keys.contains(&tag.0) {
                keys.push(tag.0.clone());
            }
        }
        if keys.is_empty() {
            return view! { <p class="deck-hint">"Nenhuma etiqueta para mostrar."</p> }.into_any();
        }
        let chip = |key: String| {
            let has = |card: &&CollectionCard| card.tags.iter().any(|tag| tag.0 == key);
            let count = cards.iter().filter(has).count();
            // `None`: só em algumas das cartas.
            let was = match count {
                0 => Some(false),
                count if count == cards.len() => Some(true),
                _ => None,
            };
            tag_chip(changes, tag_label(work.labels, &key), key, was)
        };
        keys.into_iter().map(chip).collect_view().into_any()
    };
    let can = Signal::derive(move || work.can.get() && !changes.read().is_empty());
    let run = move || {
        let mut edit = TagEdit::default();
        for (key, is_on) in changes.get_untracked() {
            let side = if is_on { &mut edit.put } else { &mut edit.take };
            side.push(TagKey(key));
        }
        work.ask(&Wish::Tags(edit), None);
    };
    view! {
        {start(hint.into_any())}
        <div class="chips" role="group" aria-label="Etiquetas">
            {chips}
        </div>
        {save(work, can, run)}
    }
    .into_any()
}

fn tag_chip(
    changes: RwSignal<Vec<(String, bool)>>,
    label: String,
    key: String,
    was: Option<bool>,
) -> AnyView {
    let key = StoredValue::new(key);
    let now = move || {
        let changes = changes.read();
        let mine = key.with_value(|key| changes.iter().find(|(other, _)| other == key).cloned());
        mine.map(|(_, is_on)| is_on).or(was)
    };
    let flip = move |_| {
        let is_on = untrack(now) != Some(true);
        let key = key.get_value();
        changes.update(|changes| {
            changes.retain(|(other, _)| *other != key);
            if was != Some(is_on) {
                changes.push((key, is_on));
            }
        });
    };
    let pressed = move || match now() {
        Some(true) => "true",
        Some(false) => "false",
        None => "mixed",
    };
    view! {
        <button type="button" class="chip" aria-pressed=pressed on:click=flip>
            {label}
        </button>
    }
    .into_any()
}
