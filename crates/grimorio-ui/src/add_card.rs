//! Pôr uma carta: a busca, e depois a edição, o acabamento e a quantidade. O resto dos campos, e o
//! que se faz com a escolhida, é de quem abre: o deck, aqui, e a coleção.

#![expect(unreachable_pub, reason = "a macro component troca pub(crate) por pub")]

use std::rc::Rc;

use grimorio_core::{
    csv::{CardCondition, CardFinish},
    deck_import::{CardZone, ParsedEntry},
    decks::{LeftOut, NewDeckCard, NewPrinting},
    search::{
        CardSearch, Edition, Editions, FoundCard, FoundCards, Progress, ResolvedEntry, Search,
        SearchError, Source,
    },
    text::{fits_a_name, search_name},
};
use leptos::{
    ev, prelude::*, task::spawn_local_scoped_with_cancellation, wasm_bindgen::JsCast, web_sys,
};

use crate::{
    DialogNotices,
    deck_view::{ZONES, zone_label},
    dialogs::{Dialog, Placement},
    images::{NORMAL, SMALL, card_image},
    modal::Modal,
    open_deck::Added,
    over_limit::{Room, rest_text},
    parts::{Button, ButtonKind, EmptyState, Loading, MAX_QUANTITY, Stepper, typed_quantity},
    waiting::PATIENCE,
    writes::Fate,
};

/// A busca de cartas, uma só por página.
#[derive(Clone, Copy)]
pub(crate) struct Cards(StoredValue<Rc<dyn CardSearch>, LocalStorage>);

impl Cards {
    pub(crate) fn new(cards: Rc<dyn CardSearch>) -> Self {
        Self(StoredValue::new_local(cards))
    }

    fn search(self, text: String, asks_web: bool) -> Search<FoundCards> {
        self.0.with_value(|cards| {
            if asks_web {
                cards.search_web(text)
            } else {
                cards.search(text)
            }
        })
    }

    pub(crate) fn editions(self, oracle_id: String) -> Search<Editions> {
        self.0.with_value(|cards| cards.editions(oracle_id))
    }

    pub(crate) fn resolve_list(
        self,
        entries: Vec<ParsedEntry>,
        progress: Box<dyn Fn(Progress)>,
    ) -> Search<Vec<ResolvedEntry>> {
        self.0
            .with_value(|cards| cards.resolve_list(entries, progress))
    }
}

/// Entrega a resposta. Quando o efeito que pediu roda de novo ou sai da página, larga o
/// pedido, e é assim que ele se cancela.
pub(crate) fn ask<T: 'static>(reply: Search<T>, done: impl FnOnce(T) + 'static) {
    spawn_local_scoped_with_cancellation(async move { done(reply.await) });
}

/// O que se faz com o texto digitado.
#[derive(Clone, PartialEq, Debug)]
enum Query {
    Nothing,
    TooLong,
    Text(String),
}

impl Query {
    fn new(typed: &str) -> Self {
        let name = search_name(typed);
        if name.is_empty() {
            Self::Nothing
        } else if fits_a_name(&name) {
            Self::Text(typed.trim().to_owned())
        } else {
            Self::TooLong
        }
    }
}

/// O que se oferece junto do resultado.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Offer {
    Web,
    Again,
}

/// O que o resultado não mostra sozinho.
#[derive(Clone, Default, PartialEq, Debug)]
struct Note {
    text: String,
    offer: Option<Offer>,
}

/// Dia de um horário `AAAA-MM-DD…`, como se escreve aqui.
fn day(time: &str) -> String {
    let date = time.get(..10).unwrap_or(time);
    let parts: Vec<_> = date.rsplit('-').collect();
    parts.join("/")
}

/// Vale tentar de novo?
pub(crate) fn may_search_again(error: &SearchError) -> bool {
    matches!(error, SearchError::Offline | SearchError::Busy)
}

fn again(error: &SearchError) -> Option<Offer> {
    may_search_again(error).then_some(Offer::Again)
}

pub(crate) fn trouble(error: &SearchError) -> &'static str {
    match error {
        SearchError::Offline => "Sem internet",
        SearchError::Busy => "O Scryfall pediu para esperar",
        SearchError::Failed(_) => "A procura na internet não deu certo",
    }
}

/// De onde veio só aparece quando muda o que a pessoa pode fazer.
fn note(found: &FoundCards) -> Note {
    if let Some(error) = &found.error {
        let known = match found.source {
            Source::Index(_) => "só aparecem as cartas da lista guardada neste aparelho",
            _ => "só aparecem as cartas que este aparelho já viu",
        };
        return Note {
            text: format!("{}: {known}.", trouble(error)),
            offer: again(error),
        };
    }
    let mut text = String::new();
    let mut offer = None;
    if let Source::Index(state) = &found.source {
        offer = Some(Offer::Web);
        if state.is_old {
            let day = day(&state.updated_at);
            text = format!("A lista guardada é de {day}: carta mais nova pode faltar. ");
        }
    }
    if found.has_more {
        text.push_str("Há mais cartas: escreva mais do nome.");
    }
    Note {
        text: text.trim_end().to_owned(),
        offer,
    }
}

/// Por que não há carta para mostrar: "não achei" só quando se procurou mesmo.
fn nothing(found: &FoundCards) -> (&'static str, &'static str) {
    match &found.error {
        Some(error) => (
            trouble(error),
            "Este aparelho ainda não viu nenhuma carta com esse nome, e não deu para procurar na internet.",
        ),
        None if found.has_more => ("Escreva mais", "Uma letra só não basta para procurar."),
        None => (
            "Nenhuma carta encontrada",
            "Confira o nome, em português ou em inglês.",
        ),
    }
}

fn count(cards: usize) -> String {
    match cards {
        1 => "1 carta encontrada".to_owned(),
        cards => format!("{cards} cartas encontradas"),
    }
}

/// A carta escolhida, na edição que está na tela.
#[derive(Clone)]
pub(crate) struct Chosen {
    pub(crate) card: FoundCard,
    pub(crate) finish: CardFinish,
    pub(crate) quantity: u32,
}

/// A busca, a janela da carta escolhida, e o que quem as abre põe nelas.
#[derive(Clone, Copy)]
pub(crate) struct Adding {
    pub(crate) cards: Cards,
    /// A janela da carta escolhida.
    pub(crate) choice: Modal,
    pub(crate) card: RwSignal<Option<FoundCard>>,
    /// Roda antes de a janela da escolhida abrir.
    pub(crate) opening: Callback<()>,
    /// O que se diz da última.
    pub(crate) said: Callback<(), AnyView>,
    /// Arruma a janela da escolhida: a edição, o acabamento, o que se diz dele, a quantidade e os
    /// botões.
    pub(crate) layout: Callback<[AnyView; 5], AnyView>,
    /// Quantas cópias da carta ainda cabem onde ela vai. `None` quando não há limite.
    pub(crate) room: Callback<FoundCard, Option<Room>>,
    /// Dá para pôr agora?
    pub(crate) can: Signal<bool>,
    /// Põe a carta, e fecha a janela dela.
    pub(crate) add: Callback<Chosen>,
}

/// A janela da busca e, por cima dela, a da carta escolhida.
#[component]
pub(crate) fn AddCard(
    modal: Modal,
    #[prop(into)] add: Callback<NewDeckCard, Added>,
    /// Quantas cópias dela ainda cabem no deck.
    #[prop(into)]
    room: Callback<NewDeckCard, Option<Room>>,
) -> impl IntoView {
    // Quem põe várias cartas costuma pô-las na mesma zona.
    let zone = RwSignal::new(CardZone::Main);
    // O nome e a zona da última carta posta, e em que pé está.
    let last = RwSignal::new(None::<(String, CardZone, Added)>);
    let said = move || {
        last.get().map_or_default(|(name, zone, added)| {
            let left_out = added.left_out.read();
            said(
                &name,
                zone,
                added.fate.get(),
                added.total.get(),
                left_out.as_ref(),
            )
        })
    };
    let zone_picker = move || {
        picker(
            "Zona",
            Signal::stored(ZONES.map(zone_label).map(str::to_owned).to_vec()),
            Signal::derive(move || {
                let zone = zone.get();
                ZONES.iter().position(|other| *other == zone).unwrap_or(1)
            }),
            Callback::new(move |at: usize| {
                if let Some(picked) = ZONES.get(at) {
                    zone.set(*picked);
                }
            }),
        )
    };
    let choice = Modal::new();
    let new_card = move |chosen: Chosen, zone| NewDeckCard {
        name: chosen.card.name,
        zone,
        quantity: chosen.quantity,
        finish: chosen.finish,
        proxy: false,
        // A edição está na tela, com a imagem: quem adiciona a escolheu.
        printing: Some(NewPrinting::Asked(chosen.card.printing)),
    };
    let put = move |chosen: Chosen| {
        let zone = zone.get_untracked();
        let card = new_card(chosen, zone);
        let name = card.name.clone();
        choice.close_then(move || {
            let added = add.run(card);
            last.set(Some((name, zone, added)));
        });
    };
    let adding = Adding {
        cards: expect_context::<Cards>(),
        choice,
        card: RwSignal::new(None),
        opening: Callback::new(|()| ()),
        said: Callback::new(move |()| {
            view! {
                <p class="added" role="status">
                    {said}
                </p>
            }
            .into_any()
        }),
        layout: Callback::new(
            move |[edition, finish, doubt, quantity, buttons]: [AnyView; 5]| {
                view! {
                <div class="card-fields">{edition} {finish} {doubt} {zone_picker()} {quantity}</div>
                <div class="dialog-buttons">{buttons}</div>
            }
            .into_any()
            },
        ),
        room: Callback::new(move |card| {
            let zone = zone.get();
            let chosen = Chosen {
                card,
                finish: CardFinish::Nonfoil,
                quantity: 1,
            };
            // O maybeboard não tem limite.
            (zone != CardZone::Maybe).then(|| room.run(new_card(chosen, zone)))?
        }),
        can: Signal::stored(true),
        add: Callback::new(put),
    };
    modal.on_closed(move || last.set(None));
    view! {
        <Dialog modal title="Adicionar carta" placement=Placement::Full>
            {card_finder(adding, modal)}
        </Dialog>
        {choice_window(adding)}
    }
}

/// O que a janela da busca mostra.
pub(crate) fn card_finder(adding: Adding, modal: Modal) -> AnyView {
    view! { <CardFinder adding modal/> }.into_any()
}

/// A janela da carta escolhida.
pub(crate) fn choice_window(adding: Adding) -> AnyView {
    let title = Signal::derive(move || {
        let card = adding.card.read();
        card.as_ref().map_or_default(|card| card.name.clone())
    });
    // Numa tela baixa, o toque que erra o botão cai fora da janela, e levaria o que se escolheu.
    let is_touched = RwSignal::new(false);
    adding.choice.on_closed(move || is_touched.set(false));
    let on_click = move |event: ev::MouseEvent| {
        let target = event.target().and_then(|one| one.dyn_into().ok());
        let button = target.and_then(|one: web_sys::Element| one.closest("button").ok()?);
        if button.is_some() {
            is_touched.set(true);
        }
    };
    view! {
        <Dialog modal=adding.choice title placement=Placement::Sheet is_kept=is_touched>
            <div
                on:click=on_click
                on:input=move |_| is_touched.set(true)
                on:change=move |_| is_touched.set(true)
            >
                <CardChoice adding/>
            </div>
        </Dialog>
    }
    .into_any()
}

/// O que se diz da carta posta. Só afirma o que o banco respondeu. A falha tem o seu
/// aviso, logo abaixo.
fn said(
    name: &str,
    zone: CardZone,
    fate: Fate,
    total: Option<u32>,
    left_out: Option<&LeftOut>,
) -> String {
    if let (Fate::Saved, Some(card)) = (fate, left_out) {
        return rest_text(card, false);
    }
    match (fate, total) {
        (Fate::Waiting, _) => format!("Adicionando {name}…"),
        (Fate::Saved, Some(total)) => format!("{name} adicionada. {}: {total}.", zone_label(zone)),
        (Fate::Saved, None) => format!("{name} adicionada."),
        (Fate::Failed | Fate::Unknown, _) => String::new(),
    }
}

/// A linha acima das cartas: quantas são ou, enquanto se procura, de que texto ainda é o
/// que está na tela.
fn heading(cards: usize, searching: Option<&str>, asks_web: bool, shown: &str) -> String {
    match (searching, cards) {
        (None, 0) => String::new(),
        (None, cards) => count(cards),
        (Some(_), _) if asks_web => "Procurando na internet…".to_owned(),
        (Some(_), 0) => "Procurando…".to_owned(),
        (Some(text), _) if text == shown => "Procurando…".to_owned(),
        (Some(_), _) => format!("Procurando… Abaixo ainda está o resultado de \"{shown}\"."),
    }
}

/// Leva o foco a quem não sai da página quando o botão tocado some. No campo, ele
/// abriria o teclado do celular.
pub(crate) fn focus_on(selector: &str) {
    let found = document().query_selector(selector).ok().flatten();
    if let Some(found) = found.and_then(|found| found.dyn_into::<web_sys::HtmlElement>().ok()) {
        let _ = found.focus();
    }
}

#[component]
fn CardFinder(adding: Adding, modal: Modal) -> impl IntoView {
    let typed = RwSignal::new(String::new());
    let asks_web = RwSignal::new(false);
    let turn = RwSignal::new(0_u32);
    let found = RwSignal::new(None::<FoundCards>);
    // O texto de que ele é.
    let shown = RwSignal::new(String::new());
    let is_searching = RwSignal::new(false);
    let query = Memo::new(move |_| Query::new(&typed.read()));
    // A busca já espera a pausa entre as teclas, e a abertura do banco.
    Effect::new(move || {
        turn.track();
        let asks_web = asks_web.get();
        if let Query::Text(text) = query.get() {
            is_searching.set(true);
            ask(adding.cards.search(text.clone(), asks_web), move |reply| {
                shown.set(text);
                found.set(Some(reply));
                is_searching.set(false);
            });
        } else {
            found.set(None);
            is_searching.set(false);
        }
    });
    let is_empty = Memo::new(move |_| {
        let found = found.read();
        found.as_ref().is_none_or(|found| found.cards.is_empty())
    });
    let results = move || {
        match query.get() {
            Query::Nothing => {
                return view! {
                    <p class="deck-hint">"Escreva o nome da carta, em português ou em inglês."</p>
                }
                .into_any();
            }
            Query::TooLong => {
                return view! {
                    <p class="deck-hint">
                        "Este texto é comprido demais para ser o nome de uma carta. Escreva só o nome."
                    </p>
                }
                .into_any();
            }
            Query::Text(_) => {}
        }
        // O resultado anterior fica até chegar o novo, mas "não achei" não.
        if is_empty.get() && is_searching.get() {
            return view! { <Loading/> }.into_any();
        }
        let found = found.read();
        let Some(found) = &*found else {
            return ().into_any();
        };
        if found.cards.is_empty() {
            let (title, text) = nothing(found);
            return view! { <EmptyState title text/> }.into_any();
        }
        let rows = found.cards.iter().map(|card| card_row(adding, card));
        view! { <ul class="card-list">{rows.collect_view()}</ul> }.into_any()
    };
    let notes = move || {
        let note = note(found.read().as_ref()?);
        let offer = note.offer.filter(|_| !is_searching.get());
        let button = offer.map(|offer| {
            let label = match offer {
                Offer::Web => "Procurar também na internet",
                Offer::Again => "Tentar de novo",
            };
            let run = move || {
                focus_on(".found-cards");
                match offer {
                    Offer::Web => asks_web.set(true),
                    Offer::Again => turn.update(|turn| *turn += 1),
                }
            };
            view! {
                <Button kind=ButtonKind::Outline on_click=run>
                    {label}
                </Button>
            }
        });
        let is_unseen = is_empty.get() || note.text.is_empty();
        let text = (!is_unseen).then(|| view! { <p class="deck-hint">{note.text}</p> });
        Some(view! {
            {text}
            {button}
        })
    };
    let heading = move || {
        let cards = found.read().as_ref().map_or(0, |found| found.cards.len());
        let query = query.read();
        let searching = match &*query {
            Query::Text(text) if is_searching.get() => Some(&**text),
            _ => None,
        };
        heading(cards, searching, asks_web.get(), &shown.read())
    };
    let status = move || {
        if is_searching.get() {
            return "Procurando…".to_owned();
        }
        let found = found.read();
        found
            .as_ref()
            .map_or_default(|found| match found.cards.len() {
                0 => nothing(found).0.to_owned(),
                cards => format!("{}. {}", count(cards), note(found).text),
            })
    };
    // No celular, tocar em procurar no teclado o fecha e mostra as cartas.
    let submit = move |event: ev::SubmitEvent| {
        event.prevent_default();
        focus_on(".found-cards");
    };
    view! {
        <div class="search-head">
        <form class="search-row" on:submit=submit>
            <input
                class="field"
                type="text"
                inputmode="search"
                enterkeyhint="search"
                placeholder="Nome da carta"
                aria-label="Nome da carta"
                autocomplete="off"
                autocapitalize="off"
                spellcheck="false"
                autofocus
                prop:value=typed
                on:input:target=move |event| {
                    asks_web.set(false);
                    typed.set(event.target().value());
                }
            />
            <Button kind=ButtonKind::Ghost on_click=move || modal.close()>
                "Fechar"
            </Button>
        </form>
        // O leitor de tela ouve o mesmo no fim, com o que o resultado não mostra.
        <p class="found-heading" aria-hidden="true">
            {heading}
        </p>
        {adding.said.run(())}
        <DialogNotices/>
        </div>
        <div
            class="found-cards"
            class:old=is_searching
            role="group"
            aria-label="Cartas encontradas"
            tabindex="-1"
            aria-busy=move || is_searching.get().to_string()
        >
            {results}
            {notes}
        </div>
        <p class="unseen found" role="status">
            {status}
        </p>
    }
}

pub(crate) fn thumb(printing: &str) -> AnyView {
    match card_image(printing, SMALL, false) {
        Some(src) => view! {
            <img class="card-thumb" src=src alt="" loading="lazy" decoding="async" draggable="false"/>
        }
        .into_any(),
        None => view! { <span class="card-thumb empty" aria-hidden="true">"✦"</span> }.into_any(),
    }
}

fn card_row(adding: Adding, card: &FoundCard) -> impl IntoView {
    let FoundCard { name, printing } = card.clone();
    let english = Some(printing.name).filter(|english| *english != name);
    let chosen = StoredValue::new(card.clone());
    let choose = move |_| {
        adding.opening.run(());
        adding.card.set(Some(chosen.get_value()));
        adding.choice.open();
    };
    view! {
        <li class="card-row">
            <button type="button" class="card-open" on:click=choose>
                {thumb(&printing.id)}
                <span class="card-text">
                    <span class="card-name">{name}</span>
                    <span class="card-meta">
                        {english.map(|english| view! { <span>{english}</span> })}
                        <span>{printing.type_line}</span>
                        <span>{printing.set_code.to_uppercase()}</span>
                    </span>
                </span>
            </button>
        </li>
    }
}

/// As edições para escolher: as que se acharam e, se não estiver entre elas, a da busca.
pub(crate) fn choices(first: &FoundCard, editions: Option<&Editions>) -> Vec<Edition> {
    let mut choices = editions.map_or_default(|found| found.editions.clone());
    let first = Edition {
        card: first.clone(),
        set_name: None,
        released_at: None,
        finishes: Vec::new(),
    };
    keep_edition(&mut choices, first);
    choices
}

/// Põe esta edição entre as outras, se ela não está: a que a pessoa escolheu não sai da lista
/// porque outra busca não a trouxe.
pub(crate) fn keep_edition(editions: &mut Vec<Edition>, edition: Edition) {
    let id = &edition.card.printing.id;
    if editions.iter().all(|other| other.card.printing.id != *id) {
        editions.insert(0, edition);
    }
}

pub(crate) fn edition_label(edition: &Edition) -> String {
    let printing = &edition.card.printing;
    let code = printing.set_code.to_uppercase();
    let year = edition.released_at.as_ref().and_then(|date| date.get(..4));
    let parts = [
        edition.set_name.clone(),
        Some(format!("{code} {}", printing.collector_number)),
        year.map(str::to_owned),
        (printing.lang == "pt").then(|| "português".to_owned()),
    ];
    let parts: Vec<_> = parts.into_iter().flatten().collect();
    parts.join(" · ")
}

/// Os acabamentos que se podem escolher. Sem saber em quais a edição existe, todos.
pub(crate) fn finishes(edition: &Edition) -> Vec<CardFinish> {
    if edition.finishes.is_empty() {
        vec![CardFinish::Nonfoil, CardFinish::Foil, CardFinish::Etched]
    } else {
        edition.finishes.clone()
    }
}

/// Por que o acabamento pode não ser o que se vê. Vazio quando se sabe em quais a edição
/// existe.
pub(crate) fn finish_doubt(is_known: bool, must_wait: bool) -> &'static str {
    match (is_known, must_wait) {
        (true, _) => "",
        (false, true) => "Conferindo em que acabamentos esta edição existe…",
        (false, false) => {
            "Não consegui conferir em que acabamentos esta edição existe. Veja na carta antes de escolher."
        }
    }
}

pub(crate) fn finish_label(finish: CardFinish) -> &'static str {
    match finish {
        CardFinish::Nonfoil => "Comum",
        CardFinish::Foil => "Foil",
        CardFinish::Etched => "Etched",
    }
}

pub(crate) const CONDITIONS: [(CardCondition, &str); 5] = [
    (CardCondition::NearMint, "NM · Praticamente nova"),
    (CardCondition::SlightlyPlayed, "SP · Pouco usada"),
    (CardCondition::ModeratelyPlayed, "MP · Usada"),
    (CardCondition::HeavilyPlayed, "HP · Muito usada"),
    (CardCondition::Damaged, "DMG · Danificada"),
];

/// Uma lista do navegador. Recebe os textos, qual está escolhido e quem ouve a troca.
pub(crate) fn picker(
    label: &'static str,
    options: Signal<Vec<String>>,
    picked: Signal<usize>,
    pick: Callback<usize>,
) -> AnyView {
    let rows = move || {
        let row = |(at, text): (usize, String)| {
            view! { <option prop:selected=move || picked.get() == at>{text}</option> }
        };
        options
            .get()
            .into_iter()
            .enumerate()
            .map(row)
            .collect_view()
    };
    view! {
        <label class="field-label">
            <span>{label}</span>
            <select
                class="field"
                on:change:target=move |event| {
                    pick.run(usize::try_from(event.target().selected_index()).unwrap_or_default());
                }
            >
                {rows}
            </select>
        </label>
    }
    .into_any()
}

#[component]
fn CardChoice(adding: Adding) -> impl IntoView {
    // Enquanto a janela fecha, a carta continua a mesma.
    let card = adding.card.get_untracked();
    card.map(|card| view! { <ChoiceForm adding card/> })
}

#[component]
fn ChoiceForm(adding: Adding, card: FoundCard) -> impl IntoView {
    let first = StoredValue::new(card);
    let editions = RwSignal::new(None::<Editions>);
    let is_searching = RwSignal::new(true);
    let turn = RwSignal::new(0_u32);
    // As edições demoram: quem espera já pode escolher, avisado de que não se conferiu.
    let is_late = RwSignal::new(false);
    let choices = Memo::new(move |_| {
        let editions = editions.read();
        first.with_value(|first| choices(first, editions.as_ref()))
    });
    let picked = RwSignal::new(first.with_value(|first| first.printing.id.clone()));
    let at = Memo::new(move |_| {
        let picked = picked.read();
        let choices = choices.read();
        let mut ids = choices.iter().map(|choice| &choice.card.printing.id);
        ids.position(|id| *id == *picked).unwrap_or_default()
    });
    Effect::new(move || {
        turn.track();
        is_searching.set(true);
        is_late.set(false);
        let late = set_timeout_with_handle(move || is_late.set(true), PATIENCE);
        on_cleanup(move || {
            if let Ok(late) = late {
                late.clear();
            }
        });
        let oracle_id = first.with_value(|first| first.printing.oracle_id.clone());
        let search = adding.cards.editions(oracle_id.clone());
        ask(search, move |mut reply| {
            // A de outra carta gravaria esta com o nome errado.
            let is_hers = |edition: &Edition| edition.card.printing.oracle_id == oracle_id;
            reply.editions.retain(is_hers);
            let chosen = choices.with_untracked(|choices| choices.get(at.get_untracked()).cloned());
            if let Some(chosen) = chosen {
                keep_edition(&mut reply.editions, chosen);
            }
            editions.set(Some(reply));
            is_searching.set(false);
        });
    });
    let finishes =
        Memo::new(move |_| choices.with(|choices| choices.get(at.get()).map_or_default(finishes)));
    let is_finish_known = Memo::new(move |_| {
        choices.with(|choices| {
            choices
                .get(at.get())
                .is_some_and(|edition| !edition.finishes.is_empty())
        })
    });
    // Há edição só em foil: pôr antes de saber gravaria uma carta que não existe.
    let must_wait = move || is_searching.get() && !is_late.get() && !is_finish_known.get();
    // O que a pessoa escolheu, também quando a edição não existe nele.
    let wanted = RwSignal::new(None::<CardFinish>);
    let finish_at = Memo::new(move |_| {
        let wanted = wanted.get().unwrap_or_default();
        let finishes = finishes.read();
        let found = finishes.iter().position(|finish| *finish == wanted);
        found.unwrap_or_default()
    });
    let quantity = RwSignal::new("1".to_owned());
    let room = Memo::new(move |_| {
        let card = choices.with(|choices| choices.get(at.get()).map(|choice| choice.card.clone()));
        adding.room.run(card?)
    });
    let most = Signal::derive(move || room.get().map_or(MAX_QUANTITY, |room| room.free));
    let copies = move || {
        let copies = typed_quantity(&quantity.read());
        copies.filter(|copies| *copies > 0 && *copies <= most.get())
    };

    let edition_picker = picker(
        "Edição",
        Signal::derive(move || choices.read().iter().map(edition_label).collect()),
        at.into(),
        Callback::new(move |at: usize| {
            let id = choices.with_untracked(|choices| {
                let choice = choices.get(at)?;
                Some(choice.card.printing.id.clone())
            });
            if let Some(id) = id {
                picked.set(id);
            }
        }),
    );
    let finish_picker = picker(
        "Acabamento",
        Signal::derive(move || {
            let labels = finishes.get().into_iter().map(finish_label);
            labels.map(str::to_owned).collect()
        }),
        finish_at.into(),
        Callback::new(move |at: usize| {
            if let Some(finish) = finishes.with_untracked(|all| all.get(at).copied()) {
                wanted.set(Some(finish));
            }
        }),
    );
    let doubt = move || {
        let finishes = finishes.read();
        match (wanted.get(), finishes.get(finish_at.get())) {
            (Some(wanted), Some(finish)) if wanted != *finish => format!(
                "Esta edição não existe em {}. O acabamento passou a {}.",
                finish_label(wanted),
                finish_label(*finish)
            ),
            _ => finish_doubt(is_finish_known.get(), must_wait()).to_owned(),
        }
    };
    let image = Memo::new(move |_| {
        choices.with(|choices| card_image(&choices.get(at.get())?.card.printing.id, NORMAL, false))
    });
    let status = move || {
        if is_searching.get() {
            return "Procurando as edições…".to_owned();
        }
        let editions = editions.read();
        let error = editions
            .as_ref()
            .and_then(|editions| editions.error.as_ref());
        error.map_or_default(|error| {
            format!(
                "{}: só aparecem as edições que este aparelho já viu.",
                trouble(error)
            )
        })
    };
    let retry = move || {
        let can_retry = {
            let editions = editions.read();
            let error = editions
                .as_ref()
                .and_then(|editions| editions.error.as_ref());
            error.and_then(again).is_some()
        };
        (can_retry && !is_searching.get()).then(|| {
            let run = move || {
                focus_on(".card-choice");
                turn.update(|turn| *turn += 1);
            };
            view! {
                <Button kind=ButtonKind::Outline on_click=run>
                    "Tentar de novo"
                </Button>
            }
        })
    };
    let submit = move |event: ev::SubmitEvent| {
        event.prevent_default();
        if untrack(must_wait) || !adding.can.get_untracked() {
            return;
        }
        let choice = choices.with_untracked(|choices| choices.get(at.get_untracked()).cloned());
        let (Some(quantity), Some(choice)) = (untrack(copies), choice) else {
            return;
        };
        let finish = finishes.with_untracked(|all| all.get(finish_at.get_untracked()).copied());
        adding.add.run(Chosen {
            card: choice.card,
            finish: finish.unwrap_or_default(),
            quantity,
        });
    };
    // O Enter segurado, que abriu esta janela, não põe a carta: só o que se aperta aqui.
    let on_key = move |event: ev::KeyboardEvent| {
        if event.repeat() && event.key() == "Enter" {
            event.prevent_default();
        }
    };
    let edition = view! {
        {edition_picker}
        <p class="deck-hint" role="status">
            {status}
        </p>
        {retry}
    };
    let doubt = view! {
        <p class="deck-hint" role="status">
            {doubt}
        </p>
    };
    let buttons = view! {
        <Button kind=ButtonKind::Ghost on_click=move || adding.choice.close()>
            "Cancelar"
        </Button>
        <button
            type="submit"
            class="button primary"
            disabled=move || copies().is_none() || must_wait()
            aria-disabled=move || (!adding.can.get()).to_string()
        >
            "Adicionar"
        </button>
    };
    let quantity = view! {
        <Stepper value=quantity before=1 most/>
        <p class="deck-hint" role="status">
            {move || room.get().map(Room::text)}
        </p>
    };
    let parts = [
        edition.into_any(),
        finish_picker,
        doubt.into_any(),
        quantity.into_any(),
        buttons.into_any(),
    ];
    let name = first.with_value(|first| first.name.clone());
    view! {
        // O foco começa aqui: na primeira lista, a janela rolaria e o nome da carta sairia da vista.
        <form class="card-choice" tabindex="-1" autofocus aria-label=name on:submit=submit on:keydown=on_key>
            {move || image.get().map(|src| view! { <img class="card-large" src=src alt=""/> })}
            {adding.layout.run(parts)}
        </form>
    }
}

#[cfg(test)]
mod tests {
    use grimorio_core::{
        csv::CardFinish,
        deck_import::CardZone,
        decks::{DeckId, LeftOut, Printing},
        search::{Edition, Editions, FoundCard, FoundCards, IndexState, SearchError, Source},
    };

    use super::{
        Fate, Offer, Query, choices, day, edition_label, finish_doubt, finishes, heading,
        keep_edition, note, nothing, said,
    };

    fn card(id: &str) -> FoundCard {
        FoundCard {
            name: "Raio".to_owned(),
            printing: Printing {
                id: id.to_owned(),
                oracle_id: "raio".to_owned(),
                set_code: "clu".to_owned(),
                collector_number: "141".to_owned(),
                lang: "pt".to_owned(),
                name: "Lightning Bolt".to_owned(),
                printed_name: Some("Raio".to_owned()),
                type_line: "Instant".to_owned(),
                oracle_text: String::new(),
                mana_cost: "{R}".to_owned(),
                mana_value: 1.0,
                colors: Vec::new(),
                color_identity: Vec::new(),
                layout: "normal".to_owned(),
                has_back: false,
            },
        }
    }

    fn found(source: Source, error: Option<SearchError>, has_more: bool) -> FoundCards {
        FoundCards {
            cards: vec![card("a")],
            source,
            error,
            has_more,
        }
    }

    fn index(is_old: bool) -> Source {
        Source::Index(IndexState {
            updated_at: "2026-11-02T10:00:00.000+00:00".to_owned(),
            is_old,
        })
    }

    #[test]
    fn what_was_typed() {
        assert_eq!(Query::new("  "), Query::Nothing);
        assert_eq!(Query::new(" raio "), Query::Text("raio".to_owned()));
        assert!(matches!(Query::new(&"a".repeat(300)), Query::Text(_)));
        assert_eq!(Query::new(&"a".repeat(301)), Query::TooLong);
    }

    #[test]
    fn the_source_shows_only_when_something_can_be_done() {
        let quiet = note(&found(Source::Web, None, false));
        assert_eq!((&*quiet.text, quiet.offer), ("", None));
        assert_eq!(note(&found(Source::Device, None, false)), quiet);
        let fresh = note(&found(index(false), None, false));
        assert_eq!((&*fresh.text, fresh.offer), ("", Some(Offer::Web)));
        let old = note(&found(index(true), None, true));
        assert_eq!(old.offer, Some(Offer::Web));
        assert_eq!(
            old.text,
            "A lista guardada é de 02/11/2026: carta mais nova pode faltar. Há mais cartas: escreva mais do nome."
        );
    }

    #[test]
    fn a_network_error_never_reads_as_not_found() {
        let offline = Some(SearchError::Offline);
        let seen = note(&found(Source::Device, offline.clone(), false));
        assert_eq!(seen.offer, Some(Offer::Again));
        assert_eq!(
            seen.text,
            "Sem internet: só aparecem as cartas que este aparelho já viu."
        );
        let listed = note(&found(index(false), Some(SearchError::Busy), false));
        assert_eq!(listed.offer, Some(Offer::Again));
        assert!(listed.text.contains("lista guardada"));
        let failed = Some(SearchError::Failed(String::new()));
        assert_eq!(note(&found(Source::Device, failed, false)).offer, None);

        let empty = |error, has_more| FoundCards {
            cards: Vec::new(),
            ..found(Source::Device, error, has_more)
        };
        assert_eq!(nothing(&empty(offline, false)).0, "Sem internet");
        assert_eq!(nothing(&empty(None, true)).0, "Escreva mais");
        assert_eq!(nothing(&empty(None, false)).0, "Nenhuma carta encontrada");
    }

    #[test]
    fn only_what_the_store_confirmed_reads_as_added() {
        let said = |fate, total| said("Raio", CardZone::Side, fate, total, None);
        assert_eq!(said(Fate::Waiting, None), "Adicionando Raio…");
        // Repetida depois de uma falha: o total antigo não vale.
        assert_eq!(said(Fate::Waiting, Some(4)), "Adicionando Raio…");
        assert_eq!(said(Fate::Saved, Some(4)), "Raio adicionada. Sideboard: 4.");
        assert_eq!(said(Fate::Saved, None), "Raio adicionada.");
        assert_eq!(said(Fate::Failed, Some(4)), "");
        let card = LeftOut {
            deck_id: DeckId("deck".to_owned()),
            name: "Raio".to_owned(),
            entered: 2,
            left_out: 1,
            limit: 4,
        };
        assert_eq!(
            super::said("Raio", CardZone::Main, Fate::Saved, Some(4), Some(&card)),
            "Raio: entraram 2, e 1 ficou de fora. O limite é 4."
        );
    }

    #[test]
    fn an_old_result_says_whose_it_is() {
        assert_eq!(heading(0, None, false, ""), "");
        assert_eq!(heading(2, None, true, "raio"), "2 cartas encontradas");
        assert_eq!(heading(0, Some("raio"), false, ""), "Procurando…");
        // "Tentar de novo" começa pelo aparelho, como da primeira vez.
        assert_eq!(heading(2, Some("raio"), false, "raio"), "Procurando…");
        let web = heading(2, Some("raio"), true, "raio");
        assert_eq!(web, "Procurando na internet…");
        let old = heading(2, Some("raios"), false, "raio");
        assert!(old.ends_with("resultado de \"raio\"."));
    }

    #[test]
    fn an_unknown_finish_is_never_silent() {
        assert_eq!(finish_doubt(true, true), "");
        assert_eq!(finish_doubt(true, false), "");
        assert!(finish_doubt(false, true).starts_with("Conferindo"));
        assert!(finish_doubt(false, false).starts_with("Não consegui"));
    }

    #[test]
    fn the_found_printing_is_always_a_choice() {
        let edition = |id: &str| Edition {
            card: card(id),
            set_name: Some("Ravnica: Clue Edition".to_owned()),
            released_at: Some("2024-02-23".to_owned()),
            finishes: vec![CardFinish::Foil],
        };
        let ids = |editions: Option<&Editions>| -> Vec<String> {
            let choices = choices(&card("a"), editions);
            choices.into_iter().map(|e| e.card.printing.id).collect()
        };
        let editions = |ids: &[&str]| Editions {
            editions: ids.iter().map(|id| edition(id)).collect(),
            error: None,
        };
        assert_eq!(ids(None), ["a"]);
        assert_eq!(ids(Some(&editions(&["c", "a", "b"]))), ["c", "a", "b"]);
        assert_eq!(ids(Some(&editions(&["c"]))), ["a", "c"]);

        let mut later = editions(&["c", "a"]).editions;
        keep_edition(&mut later, edition("b"));
        keep_edition(&mut later, edition("a"));
        assert_eq!(later.len(), 3, "a escolhida fica, e uma vez só");
        assert_eq!(later[0], edition("b"));

        let known = edition("a");
        assert_eq!(
            edition_label(&known),
            "Ravnica: Clue Edition · CLU 141 · 2024 · português"
        );
        assert_eq!(finishes(&known), [CardFinish::Foil]);
        let seen = choices(&card("a"), None);
        assert_eq!(edition_label(&seen[0]), "CLU 141 · português");
        assert_eq!(finishes(&seen[0]).len(), 3);
        assert_eq!(day("ontem"), "ontem");
    }
}

/// Rodam no Chrome: cancelar depende do executor da página.
#[cfg(all(test, target_arch = "wasm32"))]
mod browser_tests {
    use std::{cell::RefCell, future::pending, rc::Rc};

    use grimorio_core::search::Search;
    use leptos::{prelude::*, task::tick};
    use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

    use super::ask;

    wasm_bindgen_test_configure!(run_in_browser);

    type Log = Rc<RefCell<Vec<String>>>;

    struct Dropped(Log, String);

    impl Drop for Dropped {
        fn drop(&mut self) {
            self.0.borrow_mut().push(format!("largou {}", self.1));
        }
    }

    /// "a" nunca responde; as outras, na hora.
    fn search(log: &Log, text: &str) -> Search<String> {
        let (guard, text) = (Dropped(log.clone(), text.to_owned()), text.to_owned());
        Box::pin(async move {
            let _guard = guard;
            if text == "a" {
                pending::<()>().await;
            }
            text
        })
    }

    #[wasm_bindgen_test]
    async fn typing_again_drops_the_old_search() {
        // É o montar que liga o executor da página.
        mount_to_body(|| ());
        let log = Log::default();
        let owner = Owner::new();
        let typed = owner.with(|| {
            let typed = RwSignal::new("a");
            let log = StoredValue::new_local(log.clone());
            Effect::new(move || {
                let log = log.get_value();
                let reply = search(&log, typed.get());
                ask(reply, move |text| {
                    log.borrow_mut().push(format!("achou {text}"));
                });
            });
            typed
        });
        tick().await;
        tick().await;
        assert!(log.borrow().is_empty());
        typed.set("ab");
        tick().await;
        tick().await;
        let mut seen = log.borrow().clone();
        seen.sort();
        assert_eq!(seen, ["achou ab", "largou a", "largou ab"]);

        // Fechar a janela também larga.
        typed.set("a");
        tick().await;
        log.borrow_mut().clear();
        owner.cleanup();
        tick().await;
        tick().await;
        assert_eq!(*log.borrow(), ["largou a"]);
    }
}
