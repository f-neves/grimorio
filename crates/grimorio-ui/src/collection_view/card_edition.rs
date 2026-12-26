//! Escolher a edição das cartas da coleção, no pedaço de mudar a coleção. As edições vêm da busca
//! de cartas, que mora no pedaço do deck e só se pede aqui.

use grimorio_core::{
    collection::CollectionCard,
    csv::CardFinish,
    deck_import::{CardZone, ParsedEntry},
    search::{Edition, FoundCard, Resolution},
};
use leptos::{prelude::*, task::spawn_local_scoped_with_cancellation};

use super::{
    card_change::Wish,
    card_work::{CardWork, every_copy, finish_text, how_many, joining, save},
    place_work::start,
};
use crate::{
    add_card::{
        Cards, choices, edition_label, finish_doubt, finishes, focus_on, keep_edition,
        may_search_again, picker, trouble,
    },
    collection_list::finish_label,
    deck_code::{Code, DeckCode},
    images::{NORMAL, card_image},
    open_deck::OpenDecks,
    part_window::MissingCode,
    parts::{Button, ButtonKind},
};

#[derive(Clone)]
enum State {
    Searching,
    /// O nome é de mais de uma carta.
    Which(Vec<FoundCard>),
    /// As edições, o que se diz delas, e se vale tentar de novo.
    Editions(Vec<Edition>, String, bool),
    /// Não há o que escolher, por este motivo.
    Nothing(String, bool),
}

/// De que carta são as edições.
struct Card {
    name: String,
    /// Sem ele, só se sabe o nome.
    oracle_id: Option<String>,
    /// A edição que ela tem agora.
    now: Option<FoundCard>,
}

impl Card {
    fn of(card: &CollectionCard) -> Self {
        let now = card.printing.clone().map(|printing| FoundCard {
            name: card.name.clone(),
            printing,
        });
        let oracle_id = now.as_ref().map(|now| now.printing.oracle_id.clone());
        Self {
            name: card.name.clone(),
            oracle_id: oracle_id.or_else(|| card.oracle_id.clone()),
            now,
        }
    }

    fn found(card: FoundCard) -> Self {
        Self {
            name: card.name.clone(),
            oracle_id: Some(card.printing.oracle_id.clone()),
            now: Some(card),
        }
    }
}

/// Procura as edições. Se só há o nome, acha antes a carta.
async fn search(cards: Cards, card: Card, chosen: Option<Edition>) -> State {
    let (oracle_id, now) = match card.oracle_id {
        Some(oracle_id) => (oracle_id, card.now),
        None => match find(cards, card.name).await {
            Ok(found) => (found.printing.oracle_id.clone(), Some(found)),
            Err(state) => return state,
        },
    };
    let mut found = cards.editions(oracle_id.clone()).await;
    // A de outra carta gravaria esta com o nome errado.
    found
        .editions
        .retain(|edition| edition.card.printing.oracle_id == oracle_id);
    let (text, can_retry) = match &found.error {
        Some(error) => (trouble(error), may_search_again(error)),
        None => ("", false),
    };
    let mut editions = match &now {
        Some(now) => choices(now, Some(&found)),
        None => found.editions,
    };
    if let Some(chosen) = chosen {
        keep_edition(&mut editions, chosen);
    }
    if editions.is_empty() {
        let text = if text.is_empty() {
            "Não achei nenhuma edição em papel desta carta.".to_owned()
        } else {
            format!("{text}, e este aparelho ainda não viu nenhuma edição desta carta.")
        };
        return State::Nothing(text, can_retry);
    }
    let text = if text.is_empty() {
        String::new()
    } else {
        format!("{text}: só aparecem as edições que este aparelho já viu.")
    };
    State::Editions(editions, text, can_retry)
}

async fn find(cards: Cards, name: String) -> Result<FoundCard, State> {
    let entry = ParsedEntry {
        quantity: 1,
        name: name.clone(),
        zone: CardZone::Main,
        set_code: None,
        collector_number: None,
        finish: CardFinish::Nonfoil,
        raw: name.clone(),
    };
    let mut found = cards.resolve_list(vec![entry], Box::new(|_| ())).await;
    let nothing = |text: &str, can_retry| Err(State::Nothing(text.to_owned(), can_retry));
    match found.pop().map(|found| found.resolution) {
        Some(Resolution::Found(card) | Resolution::OtherEdition(card)) => match card.printing {
            Some(printing) => Ok(FoundCard {
                name,
                printing: printing.printing().clone(),
            }),
            None => nothing("Esta carta só existe nos jogos digitais.", false),
        },
        Some(Resolution::Ambiguous(cards)) => Err(State::Which(cards)),
        Some(Resolution::Unreached(error)) => nothing(
            &format!("{}. Não deu para procurar as edições.", trouble(&error)),
            may_search_again(&error),
        ),
        Some(Resolution::NotFound) | None => {
            nothing("Não achei nenhuma carta com este nome.", false)
        }
    }
}

pub(super) fn edition_form(work: CardWork, cards: Vec<CollectionCard>) -> AnyView {
    let Some(first) = cards.first().cloned() else {
        return ().into_any();
    };
    let code = expect_context::<DeckCode>();
    let decks = expect_context::<OpenDecks>();
    Effect::new(move || untrack(|| code.load()));
    let picked = Picked::new(&cards);
    let state = RwSignal::new(State::Searching);
    let turn = RwSignal::new(0_u32);
    // A que se escolheu entre as do mesmo nome.
    let chosen = RwSignal::new(None::<FoundCard>);
    Effect::new(move || {
        turn.track();
        // O que não veio só se pede de novo com um toque.
        let Code::Ready((_, found)) = code.get() else {
            return;
        };
        state.set(State::Searching);
        let kept = picked.edition.get_untracked();
        let card = match (chosen.get(), &kept) {
            (Some(card), _) => Card::found(card),
            // A que se escolheu já diz de que carta é: não se procura pelo nome outra vez.
            (None, Some(kept)) if first.oracle_id.is_none() => Card::found(kept.card.clone()),
            (None, _) => Card::of(&first),
        };
        let cards = Cards::new(found);
        spawn_local_scoped_with_cancellation(
            async move { state.set(search(cards, card, kept).await) },
        );
    });
    let retry = move || {
        focus_on(".edition-form");
        code.load();
        turn.update(|turn| *turn += 1);
    };
    let inside = move || {
        if let Code::Missing(error) = code.get() {
            let is_writing = Signal::derive(move || decks.is_writing());
            return view! {
                <MissingCode
                    error
                    what="a busca de cartas"
                    is_writing
                    on_retry=move |()| retry()
                />
                {save(work, Signal::stored(false), || ())}
            }
            .into_any();
        }
        let again = |can_retry: bool| {
            can_retry.then(|| {
                view! {
                    <Button kind=ButtonKind::Outline on_click=retry>
                        "Tentar de novo"
                    </Button>
                }
                .into_any()
            })
        };
        let (text, can_retry, form) = match state.get() {
            State::Searching => ("Procurando as edições…".to_owned(), false, None),
            State::Which(found) => {
                let text = "Este nome é de mais de uma carta. Qual é a sua?".to_owned();
                (text, false, Some(which(found, chosen)))
            }
            State::Nothing(text, can_retry) => (text, can_retry, None),
            State::Editions(editions, text, can_retry) => {
                let form = edition_fields(work, &cards, editions, picked);
                return view! {
                    <p class="deck-hint" role="status">
                        {text}
                    </p>
                    {again(can_retry)}
                    {form}
                }
                .into_any();
            }
        };
        view! {
            <p class="deck-hint" role="status">
                {text}
            </p>
            {again(can_retry)}
            {form}
            {save(work, Signal::stored(false), || ())}
        }
        .into_any()
    };
    view! {
        {start("Escolha a edição. O local, a condição e as marcas ficam como estão.".into_any())}
        <div class="edition-form card-fields" tabindex="-1">
            {inside}
        </div>
    }
    .into_any()
}

fn which(found: Vec<FoundCard>, chosen: RwSignal<Option<FoundCard>>) -> AnyView {
    let row = |card: FoundCard| {
        let text = format!("{} · {}", card.name, card.printing.type_line);
        let choose = move |_| {
            focus_on(".edition-form");
            chosen.set(Some(card.clone()));
        };
        view! {
            <button type="button" class="action" on:click=choose>
                <span>{text}</span>
            </button>
        }
        .into_any()
    };
    let rows: Vec<AnyView> = found.into_iter().map(row).collect();
    view! { <div class="actions">{rows}</div> }.into_any()
}

/// O que se escolheu na janela. Fica também quando a busca se repete.
#[derive(Clone, Copy)]
struct Picked {
    /// A edição, se não é a que a carta já tem.
    edition: RwSignal<Option<Edition>>,
    finish: RwSignal<CardFinish>,
    copies: RwSignal<String>,
}

impl Picked {
    fn new(cards: &[CollectionCard]) -> Self {
        let first = cards.first();
        Self {
            edition: RwSignal::new(None),
            finish: RwSignal::new(first.map_or_default(|card| card.finish)),
            copies: every_copy(cards),
        }
    }
}

/// A edição, o acabamento em que ela existe, e quantas cópias.
fn edition_fields(
    work: CardWork,
    cards: &[CollectionCard],
    editions: Vec<Edition>,
    picked: Picked,
) -> AnyView {
    let now = cards.first().and_then(|card| card.printing_id.clone());
    let labels: Vec<String> = editions.iter().map(edition_label).collect();
    let place_of = |wanted: Option<&String>| {
        let mut ids = editions.iter().map(|edition| &edition.card.printing.id);
        ids.position(|id| Some(id) == wanted)
    };
    let chosen = picked.edition.get_untracked();
    let chosen = chosen.map(|edition| edition.card.printing.id);
    let at = place_of(chosen.as_ref().or(now.as_ref()));
    let at = RwSignal::new(at.unwrap_or_default());
    let editions = StoredValue::new(editions);
    let edition_at = move |at: usize| editions.with_value(|editions| editions.get(at).cloned());
    let edition = Memo::new(move |_| edition_at(at.get()));
    let all = Memo::new(move |_| edition.read().as_ref().map_or_default(finishes));
    let wanted = picked.finish;
    // O que ela tem, se esta edição existe nele.
    let finish = Memo::new(move |_| {
        let (all, wanted) = (all.read(), wanted.get());
        let first = all.first().copied().unwrap_or_default();
        if all.contains(&wanted) { wanted } else { first }
    });
    let wish = move || {
        let printing = edition.read().as_ref()?.card.printing.clone();
        Some(Wish::Edition(Box::new(printing), finish.get()))
    };
    let (count, how_many) = how_many(cards, picked.copies);
    let joining = joining(
        work,
        cards,
        Box::new(move || Vec::from_iter(wish().map(|wish| ("", wish)))),
    );
    let cards = StoredValue::new(cards.to_vec());
    let can = Signal::derive(move || {
        let changes =
            |wish: Wish| cards.with_value(|cards| cards.iter().any(|card| !wish.is_in(card)));
        work.can.get() && count.get().is_some() && wish().is_some_and(changes)
    });
    let hint = move || {
        if finish.get() != wanted.get() {
            let (wanted, finish) = (finish_text(wanted.get()), finish_text(finish.get()));
            return format!("Esta edição não existe em {wanted}: a carta passa a {finish}.");
        }
        let edition = edition.read();
        let is_known = edition
            .as_ref()
            .is_some_and(|edition| !edition.finishes.is_empty());
        finish_doubt(is_known, false).to_owned()
    };
    let image = move || {
        let src = card_image(&edition.read().as_ref()?.card.printing.id, NORMAL, false);
        src.map(|src| view! { <img class="card-large" src=src alt=""/> })
    };
    let run = move || {
        if let Some(wish) = untrack(wish) {
            work.ask(&wish, count.get_untracked());
        }
    };
    view! {
        <div class="card-choice">{image}</div>
        {picker(
            "Edição",
            Signal::stored(labels),
            at.into(),
            Callback::new(move |chosen| {
                at.set(chosen);
                picked.edition.set(edition_at(chosen));
            }),
        )}
        {picker(
            "Acabamento",
            Signal::derive(move || {
                all.read().iter().map(|finish| finish_label(*finish).to_owned()).collect()
            }),
            Signal::derive(move || {
                let finish = finish.get();
                all.read().iter().position(|other| *other == finish).unwrap_or_default()
            }),
            Callback::new(move |at: usize| {
                if let Some(finish) = all.with_untracked(|all| all.get(at).copied()) {
                    wanted.set(finish);
                }
            }),
        )}
        <p class="deck-hint" role="status">
            {hint}
        </p>
        {how_many}
        {joining}
        {save(work, can, run)}
    }
    .into_any()
}
