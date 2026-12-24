//! A coleção: os locais, e as cartas de cada um.

use std::{rc::Rc, sync::Arc, time::Duration};

use grimorio_core::{
    card_filter::{CollectionFilter, CollectionIndex, printing_colors},
    card_meta::{TypeGroup, is_land},
    card_sort::{SortMode, SortableCard, sort_cards},
    collection::{CollectionCard, CollectionStore, Location, Place, Shelves, Totals},
    csv::{CardCondition, CardFinish},
    storage::{Reply, StoreError},
};
use leptos::{prelude::*, task::spawn_local_scoped_with_cancellation};

use crate::{
    Notices,
    card_viewer::{CardViewer, ViewedCard, Viewer},
    collection::{EVERYWHERE, UNPLACED},
    failure::can_retry,
    images::{NORMAL, SMALL, card_image},
    parts::{EmptyState, ErrorState, Loading},
    row_window::row_window,
    shell::{ScreenHeader, Tabs},
};

/// Quanto esperar para reler a lista que envelheceu enquanto vinha.
const PAUSE: Duration = Duration::from_secs(1);
/// Quantas vezes seguidas o banco pode largar a leitura antes de se dizer que não deu.
const MOST_DROPS: u32 = 3;

type Store = StoredValue<Rc<dyn CollectionStore>, LocalStorage>;

/// Uma leitura do banco.
#[derive(Clone)]
enum Found<T> {
    Loading,
    Ready(Arc<T>),
    Failed(StoreError),
}

/// Lê, e lê de novo quando `again` muda. Sair da tela larga a leitura. `read` diz também se o
/// que veio já é velho.
fn reading<T: Send + Sync + 'static>(
    again: impl Fn() + 'static,
    read: impl Fn() -> Reply<(T, bool)> + Clone + 'static,
) -> RwSignal<Found<T>> {
    let found = RwSignal::new(Found::Loading);
    Effect::new(move || {
        again();
        let read = read.clone();
        spawn_local_scoped_with_cancellation(async move {
            let mut drops = 0;
            loop {
                match read().await {
                    Ok((value, is_outdated)) => {
                        drops = 0;
                        found.set(Found::Ready(Arc::new(value)));
                        if !is_outdated {
                            return;
                        }
                        rest(PAUSE).await;
                    }
                    Err(StoreError::ReadDropped) if drops < MOST_DROPS => drops += 1,
                    // O que já estava na tela continua nela.
                    Err(error) => {
                        found.maybe_update(|found| {
                            let is_empty = !matches!(found, Found::Ready(_));
                            if is_empty {
                                *found = Found::Failed(error);
                            }
                            is_empty
                        });
                        return;
                    }
                }
            }
        });
    });
    found
}

async fn rest(time: Duration) {
    let (done, wait) = futures_channel::oneshot::channel();
    set_timeout(
        move || {
            let _ = done.send(());
        },
        time,
    );
    let _ = wait.await;
}

/// A tela de `/colecao`, ou a de um lugar dela.
pub(crate) fn collection_view(
    place: Option<Place>,
    store: Rc<dyn CollectionStore>,
    changes: RwSignal<u32>,
) -> AnyView {
    let store = StoredValue::new_local(store);
    let tries = RwSignal::new(0);
    let again = move || {
        changes.track();
        tries.track();
    };
    let shelves = reading(again, move || {
        let reply = store.with_value(|store| store.shelves());
        Box::pin(async move { reply.await.map(|shelves| (shelves, false)) })
    });
    match place {
        None => shelves_screen(shelves, tries),
        Some(place) => place_screen(place, store, shelves, again, tries),
    }
}

/// A leitura falhou.
fn read_error(error: &StoreError, tries: RwSignal<u32>) -> AnyView {
    let access = expect_context::<Notices>().access;
    if access.is_coming() {
        return view! { <Loading/> }.into_any();
    }
    let title = "Não consegui ler a coleção";
    let text = access.explain(error);
    if can_retry(error) {
        let on_retry = move |()| {
            access.revive();
            tries.update(|tries| *tries += 1);
        };
        view! { <ErrorState title text on_retry/> }.into_any()
    } else {
        view! { <ErrorState title text/> }.into_any()
    }
}

fn counted(count: u64, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

fn copies(count: u64) -> String {
    counted(count, "carta", "cartas")
}

fn describe(totals: Totals) -> String {
    let mut text = copies(totals.copies);
    if totals.proxies > 0 {
        text = format!("{text} · {}", counted(totals.proxies, "proxy", "proxies"));
    }
    if totals.copies + totals.proxies == 0 {
        text = "Vazio".to_owned();
    }
    text
}

fn shelves_screen(shelves: RwSignal<Found<Shelves>>, tries: RwSignal<u32>) -> AnyView {
    let inside = move || match shelves.get() {
        Found::Loading => view! { <Loading/> }.into_any(),
        Found::Failed(error) => read_error(&error, tries),
        Found::Ready(shelves)
            if shelves.all == Totals::default() && shelves.locations.is_empty() =>
        {
            view! {
                <EmptyState
                    title="Sua coleção está vazia"
                    text="Em Menus, Configurações, você traz a coleção do aplicativo antigo."
                />
            }
            .into_any()
        }
        Found::Ready(shelves) => shelf_grid(&shelves),
    };
    view! {
        <ScreenHeader title="Coleção"/>
        <Tabs/>
        <div class="content">{inside}</div>
    }
    .into_any()
}

fn shelf_grid(shelves: &Shelves) -> AnyView {
    let Shelves {
        locations,
        unplaced,
        all,
        unplaced_priciest,
        all_priciest,
    } = shelves;
    let different = counted(all.cards, "carta diferente", "cartas diferentes");
    let location = |location: &Location| {
        let cover = location.cover.as_ref().or(location.priciest.as_ref());
        shelf(&location.id.0, &location.name, cover, location.totals)
    };
    view! {
        <p class="shelves-total">{describe(*all)} " · " {different}</p>
        <ul class="deck-grid">
            {shelf(EVERYWHERE, "Toda a coleção", all_priciest.as_ref(), *all)}
            {shelf(UNPLACED, "Sem local", unplaced_priciest.as_ref(), *unplaced)}
            {locations.iter().map(location).collect_view()}
        </ul>
    }
    .into_any()
}

fn shelf(address: &str, name: &str, cover: Option<&String>, totals: Totals) -> AnyView {
    let cover = cover.and_then(|printing| card_image(printing, NORMAL, false));
    let is_broken = RwSignal::new(false);
    let cover = move || match cover.clone().filter(|_| !is_broken.get()) {
        Some(src) => view! {
            <img
                class="deck-cover"
                src=src
                alt=""
                loading="lazy"
                decoding="async"
                on:error=move |_| is_broken.set(true)
            />
        }
        .into_any(),
        None => view! { <span class="deck-cover empty" aria-hidden="true">"✦"</span> }.into_any(),
    };
    view! {
        <li class="deck-tile">
            <a class="deck-link" href=format!("/colecao/{address}")>
                {cover}
                <span class="deck-info">
                    <span class="deck-name">{name.to_owned()}</span>
                    <span class="deck-numbers">{describe(totals)}</span>
                </span>
            </a>
        </li>
    }
    .into_any()
}

/// As cartas lidas, com o que a busca precisa delas.
struct Cards {
    cards: Vec<CollectionCard>,
    index: CollectionIndex,
}

/// Um trecho da lista, com as posições das cartas dele.
#[derive(Clone, PartialEq)]
struct Section {
    title: &'static str,
    copies: u64,
    cards: Vec<usize>,
}

/// O que a tela de um lugar mostra.
#[derive(Clone, PartialEq)]
enum Shown {
    /// O local não existe.
    Gone,
    Loading,
    Failed(StoreError),
    Empty,
    NothingFound,
    Cards,
}

const UNSURE: &str = "Podem servir ao filtro, mas faltam dados delas";

fn sections(cards: &Cards, filter: &CollectionFilter, sort: SortMode) -> Vec<Section> {
    let Cards { cards, index } = cards;
    let found = index.filter(cards, filter);
    let sorted = |part: Vec<usize>| {
        let mut part: Vec<(usize, &CollectionCard)> =
            part.into_iter().map(|at| (at, &cards[at])).collect();
        sort_cards(&mut part, sort, |(_, card)| {
            let printing = card.printing.as_ref();
            SortableCard {
                name: &card.name,
                colors: printing.map(|_| printing_colors(printing, false)),
                is_land: is_land(printing),
                mana_value: printing.map(|printing| printing.mana_value),
                quantity: card.quantity.into(),
                set_code: printing.map(|printing| &*printing.set_code),
                added_at: card.added_at,
            }
        });
        part
    };
    let (sure, unsure) = (sorted(found.cards), sorted(found.unsure));
    let section =
        |title, mine: &dyn Fn(&CollectionCard) -> bool, part: &[(usize, &CollectionCard)]| {
            let part = part.iter().filter(|(_, card)| mine(card));
            Section {
                title,
                copies: part.clone().map(|(_, card)| u64::from(card.quantity)).sum(),
                cards: part.map(|(at, _)| *at).collect(),
            }
        };
    let group = |group: TypeGroup| {
        let mine = |card: &CollectionCard| TypeGroup::of(card.printing.as_ref()) == group;
        section(group.label(), &mine, &sure)
    };
    let mut sections: Vec<Section> = TypeGroup::ALL.into_iter().map(group).collect();
    sections.push(section(UNSURE, &|_| true, &unsure));
    sections.retain(|section| !section.cards.is_empty());
    sections
}

fn place_screen(
    place: Place,
    store: Store,
    shelves: RwSignal<Found<Shelves>>,
    again: impl Fn() + 'static,
    tries: RwSignal<u32>,
) -> AnyView {
    let wanted = place.clone();
    let read = reading(again, move || {
        let reply = store.with_value(|store| store.cards(wanted.clone()));
        Box::pin(async move {
            let read = reply.await?;
            let index = CollectionIndex::new(&read.cards, None);
            let cards = Cards {
                cards: read.cards,
                index,
            };
            Ok((cards, read.is_outdated))
        })
    });
    // `None` se o local não existe.
    let name = Memo::new(move |_| match &place {
        Place::Everywhere => Some("Toda a coleção".to_owned()),
        Place::Unplaced => Some("Sem local".to_owned()),
        Place::Location(id) => match &*shelves.read() {
            Found::Ready(shelves) => {
                let mut locations = shelves.locations.iter();
                let location = locations.find(|location| location.id == *id)?;
                Some(location.name.clone())
            }
            _ => Some("Coleção".to_owned()),
        },
    });
    let filter = RwSignal::new(CollectionFilter::default());
    let sections = Memo::new(move |_| match &*read.read() {
        Found::Ready(cards) => sections(cards, &filter.read(), SortMode::Name),
        _ => Vec::new(),
    });
    let viewer = viewer_of(read, sections);
    // A lista não se refaz a cada leitura nem a cada tecla: só o que muda nela.
    let shown = Memo::new(move |_| match &*read.read() {
        _ if name.read().is_none() => Shown::Gone,
        Found::Loading => Shown::Loading,
        Found::Failed(error) => Shown::Failed(error.clone()),
        Found::Ready(cards) if cards.cards.is_empty() => Shown::Empty,
        Found::Ready(_) if sections.read().is_empty() => Shown::NothingFound,
        Found::Ready(_) => Shown::Cards,
    });
    let inside = move || match shown.get() {
        Shown::Gone => view! {
            <EmptyState title="Este local não existe mais" text="Volte para ver os outros."/>
        }
        .into_any(),
        Shown::Loading => view! { <Loading/> }.into_any(),
        Shown::Failed(error) => read_error(&error, tries),
        Shown::Empty => {
            view! { <EmptyState title="Vazio" text="Nenhuma carta aqui ainda."/> }.into_any()
        }
        Shown::NothingFound => {
            view! { <p class="state-text">"Nenhuma carta encontrada."</p> }.into_any()
        }
        Shown::Cards => card_lists(read, sections, viewer),
    };
    view! {
        <ScreenHeader
            title=Signal::derive(move || name.get().unwrap_or_else(|| "Coleção".to_owned()))
            parent="/colecao"
        />
        <div class="content">
            <div class="search-row">
                <input
                    class="field"
                    type="search"
                    placeholder="Buscar carta"
                    aria-label="Buscar carta"
                    autocomplete="off"
                    on:input:target=move |event| {
                        filter.update(|filter| filter.card.search = event.target().value());
                    }
                />
            </div>
            {inside}
        </div>
        <CardViewer viewer/>
    }
    .into_any()
}

fn viewer_of(read: RwSignal<Found<Cards>>, sections: Memo<Vec<Section>>) -> Viewer {
    let order = Memo::new(move |_| {
        let sections = sections.read();
        let places = sections.iter().flat_map(|section| &section.cards);
        places.map(ToString::to_string).collect::<Vec<_>>()
    });
    Viewer::new(order, move |key| {
        let at: usize = key.parse().ok()?;
        with_card(read, at, |card| ViewedCard {
            name: card.name.clone(),
            printing: card.printing_id.clone(),
            has_back: card.printing.as_ref().is_some_and(|card| card.has_back),
        })
    })
}

fn with_card<T>(
    read: RwSignal<Found<Cards>>,
    at: usize,
    view: impl FnOnce(&CollectionCard) -> T,
) -> Option<T> {
    match &*read.read() {
        Found::Ready(cards) => cards.cards.get(at).map(view),
        _ => None,
    }
}

fn card_lists(
    read: RwSignal<Found<Cards>>,
    sections: Memo<Vec<Section>>,
    viewer: Viewer,
) -> AnyView {
    let titles = move || {
        let sections = sections.read();
        sections
            .iter()
            .map(|section| section.title)
            .collect::<Vec<_>>()
    };
    let list = move |title: &'static str| {
        let of = move |sections: &[Section]| {
            let mut sections = sections.iter();
            sections.find(|section| section.title == title).cloned()
        };
        let count = move || of(&sections.read()).map(|section| section.copies);
        let keys = Memo::new(move |_| of(&sections.read()).map_or_default(|section| section.cards));
        view! {
            <section>
                <h2 class="rule">
                    <span class="rule-label">{title} " · " {count}</span>
                </h2>
                {row_window(keys, move || sections.track(), move |at| card_line(read, at, viewer))}
            </section>
        }
    };
    view! { <For each=titles key=|title| *title children=list/> }.into_any()
}

fn finish_label(finish: CardFinish) -> Option<&'static str> {
    match finish {
        CardFinish::Nonfoil => None,
        CardFinish::Foil => Some("Foil"),
        CardFinish::Etched => Some("Etched"),
    }
}

fn card_line(read: RwSignal<Found<Cards>>, at: usize, viewer: Viewer) -> AnyView {
    let line = with_card(read, at, |card| {
        let image = card.printing_id.as_ref();
        let image = image.and_then(|printing| card_image(printing, SMALL, false));
        let thumb = match image {
            Some(src) => view! {
                <img class="card-thumb" src=src alt="" loading="lazy" decoding="async"/>
            }
            .into_any(),
            None => {
                view! { <span class="card-thumb empty" aria-hidden="true">"✦"</span> }.into_any()
            }
        };
        let edition = match &card.printing {
            Some(printing) => format!(
                "{} {}",
                printing.set_code.to_uppercase(),
                printing.collector_number
            ),
            None => "Sem edição".to_owned(),
        };
        let condition =
            Some(card.condition).filter(|condition| *condition != CardCondition::NearMint);
        let marks = [
            finish_label(card.finish),
            condition.map(CardCondition::code),
            card.proxy.then_some("Proxy"),
            card.for_trade.then_some("Troca"),
        ];
        let marks = marks.into_iter().flatten();
        let marks = marks.map(|mark| view! { <span class="card-finish">{mark}</span> });
        let tags = card
            .tags
            .iter()
            .map(|tag| view! { <span class="line-tag">{tag.0.clone()}</span> });
        view! {
            <button type="button" class="card-open" on:click=move |_| viewer.open(at.to_string())>
                {thumb}
                <span class="card-text">
                    <span class="card-name">{card.name.clone()}</span>
                    <span class="card-meta">
                        <span>{edition}</span>
                        {marks.collect_view()}
                    </span>
                    <span class="line-tags">{tags.collect_view()}</span>
                </span>
                <span class="card-quantity">{card.quantity}</span>
            </button>
        }
        .into_any()
    });
    line.into_any()
}
