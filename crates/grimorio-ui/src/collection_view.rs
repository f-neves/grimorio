//! A coleção: os locais, e as cartas de cada um.

use std::{rc::Rc, sync::Arc, time::Duration};

use grimorio_core::{
    card_filter::CardFilter,
    card_meta::TypeGroup,
    card_sort::SortMode,
    collection::{CollectionCard, CollectionStore, Location, Place, Shelves, Totals},
    csv::{CardCondition, CardFinish},
    storage::{Reply, StoreError},
    tags::{TagKey, loose_label},
};
use leptos::{
    ev, html, prelude::*, task::spawn_local_scoped_with_cancellation, wasm_bindgen::JsCast, web_sys,
};
use leptos_router::hooks::use_query_map;

use crate::{
    Notices,
    browser::grouped,
    card_viewer::{CardViewer, ViewedCard, Viewer},
    collection::{EVERYWHERE, UNPLACED},
    collection_list::{
        Cards, Kinds, Listed, Marks, Section, UNSURE, beside, counted, describe, different,
        finish_label, kinds, listed, pending, sections,
    },
    deck_code::CollectionStores,
    failure::can_retry,
    filters::{color_buttons, flip, focus_search, mark_button},
    icons,
    images::{NORMAL, SMALL, card_image},
    parts::{Button, ButtonKind, EmptyState, ErrorState, Icon, Loading},
    row_window::{density, measure, most_lines, row_window, top_of, window_height},
    shell::{ScreenHeader, Tabs},
};

/// Quanto esperar para reler a lista que envelheceu enquanto vinha.
const PAUSE: Duration = Duration::from_secs(1);
/// A espera dobra a cada leitura que já chega velha, até isto: com as fichas chegando da
/// internet, seria reler sem parar.
const LONGEST_PAUSE: Duration = Duration::from_secs(16);
/// Quantas vezes seguidas o banco pode largar a leitura antes de se dizer que não deu.
const MOST_DROPS: u32 = 3;

/// No endereço da lista, abre só as cartas sem edição.
const PENDING: &str = "sem-edicao";

/// Quanto a tela pode rolar entre o dedo descer e subir, em px, para ainda ser um toque.
const STILL: f64 = 8.0;

/// Enquanto a linha não foi medida, em px.
const FIRST_LINE: f64 = 88.0;

/// Quantas etiquetas aparecem na linha. As outras são contadas.
const MOST_TAGS: usize = 3;

type Store = StoredValue<Rc<dyn CollectionStore>, LocalStorage>;

/// Uma leitura do banco.
#[derive(Clone, PartialEq)]
enum Found<T> {
    Loading,
    Ready(Arc<T>),
    Failed(StoreError),
}

/// Lê, e lê de novo quando `again` muda. Sair da tela larga a leitura. `read` diz também se o
/// que veio já é velho. `put` troca o que está na tela.
fn reading<T: Send + Sync + 'static>(
    again: impl Fn() + 'static,
    read: impl Fn() -> Reply<(T, bool)> + Clone + 'static,
    put: impl Fn(&dyn Fn()) + Copy + 'static,
) -> RwSignal<Found<T>> {
    let found = RwSignal::new(Found::Loading);
    Effect::new(move || {
        again();
        let read = read.clone();
        spawn_local_scoped_with_cancellation(async move {
            let mut drops = 0;
            let mut pause = PAUSE;
            loop {
                match read().await {
                    Ok((value, is_outdated)) => {
                        drops = 0;
                        let value = Arc::new(value);
                        put(&|| found.set(Found::Ready(value.clone())));
                        if !is_outdated {
                            return;
                        }
                        rest(pause).await;
                        pause = LONGEST_PAUSE.min(pause * 2);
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
    stores: CollectionStores,
    changes: RwSignal<u32>,
) -> AnyView {
    let store = StoredValue::new_local(stores.cards.clone());
    let tries = RwSignal::new(0);
    let again = move || {
        changes.track();
        tries.track();
    };
    // As contas de cada lugar também mudaram, se a lista chegou velha.
    let late = RwSignal::new(0);
    let shelves = reading(
        move || {
            again();
            late.track();
        },
        move || {
            let reply = store.with_value(|store| store.shelves());
            Box::pin(async move { reply.await.map(|shelves| (shelves, false)) })
        },
        |put| put(),
    );
    match place {
        None => shelves_screen(shelves, tries),
        Some(place) => {
            let labels = tag_labels(again, stores);
            place_screen(place, store, labels, shelves, again, tries, late)
        }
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

/// A chave e o nome de cada etiqueta, na ordem delas. Sem ele, vale o que a chave diz.
type Labels = RwSignal<Vec<(String, String)>>;

fn tag_labels(again: impl Fn() + 'static, stores: CollectionStores) -> Labels {
    let labels = RwSignal::new(Vec::new());
    Effect::new(move || {
        again();
        let list = (stores.tags)();
        spawn_local_scoped_with_cancellation(async move {
            if let Ok(tags) = list.await {
                labels.set(tags.into_iter().map(|tag| (tag.key.0, tag.label)).collect());
            }
        });
    });
    labels
}

fn tag_label(labels: Labels, key: &str) -> String {
    let labels = labels.read();
    let label = labels.iter().find(|(other, _)| other == key);
    label.map_or_else(|| loose_label(key), |(_, label)| label.clone())
}

fn shelves_screen(shelves: RwSignal<Found<Shelves>>, tries: RwSignal<u32>) -> AnyView {
    // Reler e achar o mesmo não refaz os blocos: o foco sairia do lugar.
    let shown = Memo::new(move |_| shelves.get());
    let inside = move || match shown.get() {
        Found::Loading => view! { <Loading/> }.into_any(),
        Found::Failed(error) => read_error(&error, tries),
        Found::Ready(shelves)
            if shelves.all == Totals::default() && shelves.locations.is_empty() =>
        {
            view! {
                <EmptyState
                    title="Sua coleção está vazia"
                    text="Você pode trazer a do Grimório atual, com o backup que ele faz."
                >
                    <a class="button primary" href="/configuracoes">
                        "Trazer meus dados"
                    </a>
                </EmptyState>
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
    let location = |location: &Location| {
        let cover = location.cover.as_ref().or(location.priciest.as_ref());
        shelf(&location.id.0, &location.name, cover, location.totals)
    };
    view! {
        <p class="deck-hint">{describe(*all)} " · " {different(*all)}</p>
        {(all.pending > 0)
            .then(|| {
                view! {
                    <p>
                        <a class="chip" href=format!("/colecao/{EVERYWHERE}?{PENDING}")>
                            {pending(*all)}
                        </a>
                    </p>
                }
            })}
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

/// Como a lista é arrumada.
#[derive(Clone, Copy)]
struct Look {
    sort: SortMode,
    is_grouped: bool,
    /// O trecho das incertas foi aberto ou fechado à mão.
    unsure: Option<bool>,
}

/// A tela de um lugar.
#[derive(Clone, Copy)]
struct Screen {
    read: RwSignal<Found<Cards>>,
    shelves: RwSignal<Found<Shelves>>,
    labels: Labels,
    /// A lista é a da coleção inteira, e cada linha diz o local?
    says_place: bool,
    filter: RwSignal<CardFilter>,
    marks: RwSignal<Marks>,
    look: RwSignal<Look>,
    listed: Memo<Listed>,
    /// A altura de cada linha, em px.
    line: RwSignal<f64>,
    /// Onde a página estava quando o dedo desceu.
    pressed: StoredValue<f64>,
    viewer: StoredValue<Viewer>,
}

impl Screen {
    fn has_filters(self) -> bool {
        *self.filter.read() != CardFilter::default() || *self.marks.read() != Marks::default()
    }

    fn clear(self) {
        self.filter.set(CardFilter::default());
        self.marks.set(Marks::default());
        focus_search();
    }

    /// O trecho de `listed` com este título.
    fn with_section<T: Default>(self, title: &str, view: impl FnOnce(&Section) -> T) -> T {
        let listed = self.listed.read();
        let mut sections = listed.sections.iter();
        let section = sections.find(|section| section.title == title);
        section.map_or_default(view)
    }

    /// O trecho e o lugar da carta, entre as linhas abertas.
    fn spot(self, id: &str) -> Option<(usize, usize)> {
        let listed = self.listed.read_untracked();
        let read = self.read.read_untracked();
        let cards = ready(&read)?;
        let at = cards.cards.iter().position(|card| card.id.0 == id)?;
        let mut sections = listed.sections.iter().enumerate();
        sections.find_map(|(section, part)| {
            let place = part.cards.iter().position(|other| *other == at)?;
            Some((section, place))
        })
    }

    /// O alto da linha, a partir do alto da janela, esteja ela desenhada ou não.
    fn top(self, (section, place): (usize, usize)) -> Option<f64> {
        let list = self.list(section)?;
        Some(list.get_bounding_client_rect().top() + top_of(place, self.line.get_untracked()))
    }

    fn list(self, section: usize) -> Option<web_sys::Element> {
        let title = self.listed.read_untracked().sections.get(section)?.title;
        let list = document().query_selector(&format!("[data-list=\"{title}\"]"));
        list.ok()?
    }

    /// Leva o foco à linha, rolando até ela se não está à vista.
    fn focus(self, spot: (usize, usize)) {
        let Some(top) = self.top(spot) else {
            return;
        };
        let height = window_height();
        if top < HEADER || top + self.line.get_untracked() > height {
            window().scroll_by_with_x_and_y(0.0, top - height / 2.0);
        }
        self.wait_and_focus(spot, 10);
    }

    /// A linha só existe depois que a rolagem é ouvida.
    fn wait_and_focus(self, spot: (usize, usize), tries: u32) {
        let row = self.list(spot.0).and_then(|list| {
            let button = format!("[aria-posinset=\"{}\"] .card-open", spot.1 + 1);
            list.query_selector(&button).ok()?
        });
        match row.and_then(|row| row.dyn_into::<web_sys::HtmlElement>().ok()) {
            Some(row) => {
                let _ = row.focus();
            }
            None if tries > 0 => {
                request_animation_frame(move || {
                    if self.line.try_get_untracked().is_some() {
                        self.wait_and_focus(spot, tries - 1);
                    }
                });
            }
            None => {}
        }
    }

    /// As setas para cima e para baixo passam o foco de linha em linha.
    fn step(self, event: &ev::KeyboardEvent) {
        let is_down = match &*event.key() {
            "ArrowDown" => true,
            "ArrowUp" => false,
            _ => return,
        };
        if event.ctrl_key() || event.alt_key() || event.meta_key() || event.shift_key() {
            return;
        }
        let target = event.target().and_then(|target| target.dyn_into().ok());
        let line = target.and_then(|target: web_sys::Element| target.closest(".line").ok()?);
        let Some(id) = line.and_then(|line| line.get_attribute("data-key")) else {
            return;
        };
        // Na ponta a tela não rola: o foco sairia de vista.
        event.prevent_default();
        let lengths: Vec<usize> = {
            let listed = self.listed.read_untracked();
            let sections = listed.sections.iter();
            sections.map(|section| section.cards.len()).collect()
        };
        let next = self.spot(&id);
        if let Some(next) = next.and_then(|spot| beside(&lengths, spot, is_down)) {
            self.focus(next);
        }
    }
}

/// O que o cabeçalho da tela cobre, em px.
const HEADER: f64 = 110.0;

fn ready<T>(found: &Found<T>) -> Option<&Arc<T>> {
    match found {
        Found::Ready(value) => Some(value),
        _ => None,
    }
}

/// A primeira linha à vista e o alto dela.
fn first_line() -> Option<(String, f64)> {
    let x = window().inner_width().ok()?.as_f64()? / 2.0;
    // Por baixo do cabeçalho: a linha que estiver no meio da largura.
    let heights = [HEADER, HEADER + 60.0, HEADER + 120.0];
    heights.into_iter().find_map(|y| {
        #[expect(clippy::cast_possible_truncation, reason = "são pontos da tela")]
        let element = document().element_from_point(x as f32, y as f32)?;
        let line = element.closest(".line").ok()??;
        let top = line.get_bounding_client_rect().top();
        Some((line.get_attribute("data-key")?, top))
    })
}

/// Quantas linhas cabem na página. O zoom muda.
fn room(line: RwSignal<f64>) -> Memo<usize> {
    let points = RwSignal::new(density());
    let on_resize = window_event_listener(ev::resize, move |_| {
        if points.get_untracked().to_bits() != density().to_bits() {
            points.set(density());
        }
    });
    on_cleanup(move || on_resize.remove());
    Memo::new(move |_| most_lines(line.get(), points.get()))
}

fn place_screen(
    place: Place,
    store: Store,
    labels: Labels,
    shelves: RwSignal<Found<Shelves>>,
    again: impl Fn() + 'static,
    tries: RwSignal<u32>,
    late: RwSignal<u32>,
) -> AnyView {
    let says_place = place == Place::Everywhere;
    let wanted = place.clone();
    // Quem está no meio da lista continua na mesma carta quando a segunda leitura chega.
    let screen = StoredValue::new(None::<Screen>);
    let keep = move |put: &dyn Fn()| {
        let is_down = window().scroll_y().is_ok_and(|y| y > 0.0);
        let before = first_line().filter(|_| is_down);
        put();
        let Some((id, top)) = before else { return };
        request_animation_frame(move || {
            let screen = screen.try_get_value().flatten();
            let now = screen.and_then(|screen| screen.top(screen.spot(&id)?));
            if let Some(now) = now.filter(|now| (now - top).abs() > 1.0) {
                window().scroll_by_with_x_and_y(0.0, now - top);
            }
        });
    };
    // Também depois da leitura boa que segue uma velha: algo pode ter mudado entre as duas.
    let was_late = StoredValue::new(false);
    let read = reading(
        again,
        move || {
            let reply = store.with_value(|store| store.cards(wanted.clone()));
            Box::pin(async move {
                let read = reply.await?;
                if read.is_outdated || was_late.get_value() {
                    late.update(|late| *late += 1);
                }
                was_late.set_value(read.is_outdated);
                Ok((Cards::new(read.cards), read.is_outdated))
            })
        },
        keep,
    );
    let is_pending = use_query_map().read_untracked().get_str(PENDING).is_some();
    let filter = RwSignal::new(CardFilter::default());
    let marks = RwSignal::new(Marks {
        only_pending: is_pending,
        ..Marks::default()
    });
    let look = RwSignal::new(Look {
        sort: SortMode::Name,
        is_grouped: true,
        unsure: None,
    });
    let line = RwSignal::new(FIRST_LINE);
    let order = Memo::new(move |_| {
        let look = look.read();
        (look.sort, look.is_grouped)
    });
    let found = Memo::new(move |_| match ready(&read.read()) {
        Some(cards) => {
            let (sort, is_grouped) = order.get();
            sections(cards, &filter.read(), &marks.read(), sort, is_grouped)
        }
        None => Vec::new(),
    });
    let most = room(line);
    let list = Memo::new(move |_| {
        let found = found.get();
        // Só as incertas: não há outra coisa a mostrar.
        let is_alone = found.iter().all(|section| section.title == UNSURE);
        let is_open = look.read().unsure.unwrap_or(is_alone);
        match ready(&read.read()) {
            Some(cards) => listed(found, &cards.cards, is_open, most.get()),
            None => Listed::default(),
        }
    });
    let viewer = viewer_of(read, list);
    let this = Screen {
        read,
        shelves,
        labels,
        says_place,
        filter,
        marks,
        look,
        listed: list,
        line,
        pressed: StoredValue::new(0.0),
        viewer: StoredValue::new(viewer),
    };
    screen.set_value(Some(this));
    viewer.on_closed(move |id| match this.spot(&id) {
        Some(spot) => this.focus(spot),
        None => focus_search(),
    });
    draw(this, place, tries)
}

fn draw(screen: Screen, place: Place, tries: RwSignal<u32>) -> AnyView {
    let Screen { read, shelves, .. } = screen;
    let totals = {
        let place = place.clone();
        Memo::new(move |_| {
            let shelves = shelves.read();
            let shelves = ready(&shelves)?;
            match &place {
                Place::Everywhere => Some(shelves.all),
                Place::Unplaced => Some(shelves.unplaced),
                Place::Location(id) => {
                    let mut locations = shelves.locations.iter();
                    Some(locations.find(|location| location.id == *id)?.totals)
                }
            }
        })
    };
    // `None` se o local não existe.
    let name = Memo::new(move |_| match &place {
        Place::Everywhere => Some("Toda a coleção".to_owned()),
        Place::Unplaced => Some("Sem local".to_owned()),
        Place::Location(id) => match ready(&shelves.read()) {
            Some(shelves) => {
                let mut locations = shelves.locations.iter();
                let location = locations.find(|location| location.id == *id)?;
                Some(location.name.clone())
            }
            None => Some("Coleção".to_owned()),
        },
    });
    // A lista não se refaz a cada leitura nem a cada tecla: só o que muda nela.
    let shown = Memo::new(move |_| match &*read.read() {
        _ if name.read().is_none() => Shown::Gone,
        Found::Loading => Shown::Loading,
        Found::Failed(error) => Shown::Failed(error.clone()),
        Found::Ready(cards) if cards.cards.is_empty() => Shown::Empty,
        Found::Ready(_) if screen.listed.read().sections.is_empty() => Shown::NothingFound,
        Found::Ready(_) => Shown::Cards,
    });
    let inside = move || match shown.get() {
        Shown::Gone => view! {
            <EmptyState title="Este local não existe mais" text="Volte para ver os outros."/>
        }
        .into_any(),
        Shown::Loading => waiting(totals),
        Shown::Failed(error) => read_error(&error, tries),
        Shown::Empty => {
            view! { <EmptyState title="Vazio" text="Nenhuma carta aqui ainda."/> }.into_any()
        }
        Shown::NothingFound => view! {
            <EmptyState title="Nada encontrado" text="Nenhuma carta daqui passa pelos filtros.">
                <Button kind=ButtonKind::Outline on_click=move || screen.clear()>
                    "Limpar filtros"
                </Button>
            </EmptyState>
        }
        .into_any(),
        Shown::Cards => card_lists(screen),
    };
    let has_cards = Memo::new(move |_| matches!(*shown.read(), Shown::NothingFound | Shown::Cards));
    // Quem não vê os números dos trechos ouve o resultado do filtro.
    let said = Memo::new(move |_| {
        if !has_cards.get() || !screen.has_filters() {
            return String::new();
        }
        let listed = screen.listed.read();
        let sure = listed.sections.iter().filter(|part| part.title != UNSURE);
        match sure.map(|section| section.copies).sum() {
            0 => "Nenhuma carta encontrada".to_owned(),
            count => counted(count, "carta encontrada", "cartas encontradas"),
        }
    });
    view! {
        <ScreenHeader
            title=Signal::derive(move || name.get().unwrap_or_else(|| "Coleção".to_owned()))
            parent="/colecao"
        />
        <div class="content deck-layout">
            <div class="deck-panel">
                {move || has_cards.get().then(|| panel(screen, totals))}
            </div>
            <div
                class="deck-cards collection-cards"
                on:keydown=move |event| screen.step(&event)
                on:pointerdown=move |_| {
                    screen.pressed.set_value(window().scroll_y().unwrap_or_default());
                }
            >
                {inside}
            </div>
        </div>
        <CardViewer viewer=screen.viewer.get_value()/>
        <p class="unseen found" role="status">
            {said}
        </p>
    }
    .into_any()
}

/// A leitura de uma coleção grande leva alguns segundos: diz o que está vindo.
fn waiting(totals: Memo<Option<Totals>>) -> AnyView {
    let text = move || {
        let count = totals.get().map(|totals| totals.copies + totals.proxies);
        match count.filter(|count| *count > 0) {
            Some(count) => format!("Lendo {}…", counted(count, "carta", "cartas")),
            None => "Carregando…".to_owned(),
        }
    };
    view! {
        <div class="state" role="status">
            <span class="state-mark loading" aria-hidden="true">"✦"</span>
            <p class="state-text">{text}</p>
        </div>
    }
    .into_any()
}

/// Os números do lugar, a busca e os filtros.
fn panel(screen: Screen, totals: Memo<Option<Totals>>) -> AnyView {
    let Screen {
        read,
        filter,
        marks,
        ..
    } = screen;
    let is_open = RwSignal::new(false);
    let kinds = Memo::new(move |_| {
        let read = read.read();
        ready(&read).map_or_else(Kinds::default, |cards| kinds(&cards.cards))
    });
    let numbers = move || {
        let totals = totals.get()?;
        Some(format!("{} · {}", describe(totals), different(totals)))
    };
    let pending_button = move || {
        let totals = totals.get().filter(|totals| totals.pending > 0)?;
        Some(mark_button(
            "chip",
            None,
            Some(Signal::derive(move || marks.read().only_pending)),
            Callback::new(move |()| {
                marks.update(|marks| {
                    marks.only_pending = !marks.only_pending;
                    // Carta sem edição não é de coleção nenhuma: os dois juntos não achariam nada.
                    marks.set = None;
                });
            }),
            pending(totals).into_any(),
        ))
    };
    let has_marks = move || {
        let marks = marks.read();
        filter.read().has_marks()
            || marks.set.is_some()
            || marks.only_for_trade
            || !marks.finishes.is_empty()
    };
    let search = debounce(Duration::from_millis(120), move |text: String| {
        filter.update(|filter| filter.search = text);
    });
    let search = StoredValue::new_local(search);
    let clear = move || {
        screen.has_filters().then(|| {
            let clear = Callback::new(move |()| screen.clear());
            mark_button("chip", None, None, clear, "Limpar filtros".into_any())
        })
    };
    view! {
        <p class="deck-hint">{numbers}</p>
        <div>{pending_button}</div>
        <div class="search-row" role="group" aria-label="Busca e filtros" tabindex="-1">
            <input
                class="field"
                type="search"
                placeholder="Buscar carta"
                aria-label="Buscar carta, em português ou inglês"
                autocomplete="off"
                prop:value=move || filter.read().search.clone()
                on:input:target=move |event| {
                    let text = event.target().value();
                    search.update_value(|search| search(text));
                }
            />
            <button
                type="button"
                class="icon-button filter-button more-filters"
                class:marked=has_marks
                aria-label="Filtros e ordem"
                aria-expanded=move || is_open.get().to_string()
                on:click=move |_| is_open.update(|is_open| *is_open = !*is_open)
            >
                <Icon path=icons::TUNE/>
            </button>
        </div>
        <div class="filters" class:open=is_open>
            {sort_choice(screen)} {move || type_buttons(filter, &kinds.read().types)}
            <div class="chips" role="group" aria-label="Cores">
                {color_buttons(filter)}
            </div>
            {move || mark_buttons(screen, &kinds.read())}
            {move || kind_choices(screen, &kinds.read())} {clear}
        </div>
    }
    .into_any()
}

/// Uma escolha entre várias, com o valor e o nome de cada uma.
fn choice(
    label: &'static str,
    options: Vec<(String, String)>,
    chosen: Signal<String>,
    choose: Callback<String>,
) -> AnyView {
    let options = options.into_iter().map(|(value, name)| {
        let mine = value.clone();
        view! {
            <option value=value prop:selected=move || *chosen.read() == mine>
                {name}
            </option>
        }
    });
    view! {
        <label class="field-label">
            <span>{label}</span>
            <select class="field" on:change:target=move |event| choose.run(event.target().value())>
                {options.collect_view()}
            </select>
        </label>
    }
    .into_any()
}

fn sort_choice(screen: Screen) -> AnyView {
    let look = screen.look;
    let options = SortMode::ALL.map(|mode| (mode.code().to_owned(), mode.title().to_owned()));
    let choose = move |code: String| {
        if let Some(mode) = SortMode::from_code(&code) {
            look.update(|look| look.sort = mode);
        }
    };
    let group = mark_button(
        "chip",
        None,
        Some(Signal::derive(move || look.read().is_grouped)),
        Callback::new(move |()| look.update(|look| look.is_grouped = !look.is_grouped)),
        "Separar por tipo".into_any(),
    );
    (
        choice(
            "Ordem",
            options.into(),
            Signal::derive(move || look.read().sort.code().to_owned()),
            Callback::new(choose),
        ),
        group,
    )
        .into_any()
}

fn type_buttons(filter: RwSignal<CardFilter>, types: &[TypeGroup]) -> AnyView {
    let buttons = types.iter().map(|group| {
        let group = *group;
        mark_button(
            "chip",
            None,
            Some(Signal::derive(move || filter.read().types.contains(&group))),
            Callback::new(move |()| filter.update(|filter| flip(&mut filter.types, group))),
            group.label().into_any(),
        )
    });
    view! {
        <div class="chips" role="group" aria-label="Tipos">
            {buttons.collect_view()}
        </div>
    }
    .into_any()
}

/// Acabamento, proxy e troca.
fn mark_buttons(screen: Screen, kinds: &Kinds) -> AnyView {
    let Screen { filter, marks, .. } = screen;
    let finish = |finish: &CardFinish| {
        let finish = *finish;
        mark_button(
            "chip",
            None,
            Some(Signal::derive(move || {
                marks.read().finishes.contains(&finish)
            })),
            Callback::new(move |()| marks.update(|marks| flip(&mut marks.finishes, finish))),
            finish_label(finish).into_any(),
        )
    };
    let proxies = kinds.has_proxies.then(|| {
        mark_button(
            "chip",
            None,
            Some(Signal::derive(move || filter.read().only_proxy)),
            Callback::new(move |()| {
                filter.update(|filter| filter.only_proxy = !filter.only_proxy);
            }),
            "Só proxies".into_any(),
        )
    });
    let trades = kinds.has_trades.then(|| {
        mark_button(
            "chip",
            None,
            Some(Signal::derive(move || marks.read().only_for_trade)),
            Callback::new(move |()| {
                marks.update(|marks| marks.only_for_trade = !marks.only_for_trade);
            }),
            "Só para troca".into_any(),
        )
    });
    view! {
        <div class="chips" role="group" aria-label="Acabamento e marcas">
            {kinds.finishes.iter().map(finish).collect_view()} {proxies} {trades}
        </div>
    }
    .into_any()
}

/// A edição e a etiqueta, entre as que há nas cartas.
fn kind_choices(screen: Screen, kinds: &Kinds) -> AnyView {
    let Screen {
        filter,
        marks,
        labels,
        ..
    } = screen;
    let any = (String::new(), "Todas".to_owned());
    let sets = kinds.sets.iter();
    let sets = sets.map(|set| (set.clone(), set.to_uppercase()));
    let sets = std::iter::once(any.clone()).chain(sets).collect();
    let choose_set = move |set: String| {
        marks.update(|marks| {
            marks.set = Some(set).filter(|set| !set.is_empty());
            marks.only_pending &= marks.set.is_none();
        });
    };
    // Na ordem em que o banco as diz.
    let named = labels.read();
    let has = |key: &String| kinds.tags.contains(key);
    let known = named.iter().filter(|(key, _)| has(key)).cloned();
    let is_loose = |key: &&String| named.iter().all(|(other, _)| other != *key);
    let loose = kinds.tags.iter().filter(is_loose);
    let loose = loose.map(|key| (key.clone(), loose_label(key)));
    let mut tags: Vec<(String, String)> = known.chain(loose).collect();
    let has_tags = !tags.is_empty();
    tags.insert(0, any);
    let choose_tag = move |tag: String| {
        filter.update(|filter| {
            filter.tags = Some(TagKey(tag))
                .filter(|tag| !tag.0.is_empty())
                .into_iter()
                .collect();
        });
    };
    let tags = has_tags.then(|| {
        let chosen = move || {
            let filter = filter.read();
            filter.tags.first().map_or_default(|tag| tag.0.clone())
        };
        choice(
            "Etiqueta",
            tags,
            Signal::derive(chosen),
            Callback::new(choose_tag),
        )
    });
    (
        choice(
            "Edição",
            sets,
            Signal::derive(move || marks.read().set.clone().unwrap_or_default()),
            Callback::new(choose_set),
        ),
        tags,
    )
        .into_any()
}

fn viewer_of(read: RwSignal<Found<Cards>>, listed: Memo<Listed>) -> Viewer {
    // Só se calcula com a carta aberta.
    let order = Memo::new(move |_| {
        let (read, listed) = (read.read(), listed.read());
        let Some(cards) = ready(&read) else {
            return Vec::new();
        };
        let places = listed.sections.iter().flat_map(|section| &section.cards);
        places
            .filter_map(|at| Some(cards.cards.get(*at)?.id.0.clone()))
            .collect::<Vec<_>>()
    });
    Viewer::new(order, move |key| {
        let read = read.read();
        let card = ready(&read)?.find(&key)?;
        Some(ViewedCard {
            name: card.name.clone(),
            printing: card.printing_id.clone(),
            has_back: card.printing.as_ref().is_some_and(|card| card.has_back),
        })
    })
}

fn card_lists(screen: Screen) -> AnyView {
    let sample = NodeRef::<html::Div>::new();
    measure(sample, screen.line);
    let titles = move || {
        let listed = screen.listed.read();
        let sections = listed.sections.iter();
        sections.map(|section| section.title).collect::<Vec<_>>()
    };
    let cut = move || {
        let count = screen.listed.read().cut?;
        let count = counted(count, "carta", "cartas");
        Some(view! {
            <p class="deck-hint">
                {format!(
                    "A lista mostra as primeiras {count}. Use a busca ou os filtros para ver as outras.",
                )}
            </p>
        })
    };
    view! {
        <div class="line-sample" node_ref=sample aria-hidden="true">
            <div class="card-open">
                <span class="card-thumb"></span>
                <span class="card-text">
                    <span class="card-name">"Ág"</span>
                    <span class="card-meta">
                        "Ág " <span class="card-finish">"Ág"</span>
                    </span>
                    <span class="line-tags">"Ág"</span>
                </span>
                <span class="card-quantity">"9"</span>
            </div>
        </div>
        <For each=titles key=|title| *title children=move |title| card_list(screen, title)/>
        {cut}
    }
    .into_any()
}

/// Um trecho da lista. O das incertas abre e fecha.
fn card_list(screen: Screen, title: &'static str) -> AnyView {
    let Screen {
        read,
        listed,
        look,
        line,
        ..
    } = screen;
    let copies = move || screen.with_section(title, |section| grouped(section.copies));
    let count = Memo::new(move |_| screen.with_section(title, |section| section.cards.len()));
    let heading = if title == UNSURE {
        let is_open = move || count.get() > 0;
        view! {
            <button
                type="button"
                class="unsure"
                aria-expanded=move || is_open().to_string()
                on:click=move |_| {
                    let is_open = is_open();
                    look.update(|look| look.unsure = Some(!is_open));
                }
            >
                <Icon path=icons::CHEVRON_RIGHT/>
                <span>{title} ": " {copies}</span>
            </button>
        }
        .into_any()
    } else {
        view! {
            <span class="rule-label">{title} " · " {copies}</span>
        }
        .into_any()
    };
    let keys = move |places: std::ops::Range<usize>| {
        let read = read.read();
        let Some(cards) = ready(&read) else {
            return Vec::new();
        };
        screen.with_section(title, |section| {
            let places = section.cards.get(places).unwrap_or_default().iter();
            places
                .filter_map(|at| Some(cards.cards.get(*at)?.id.0.clone()))
                .collect()
        })
    };
    let find = move |key: &str| {
        let read = read.read();
        let cards = ready(&read)?;
        let at = cards.cards.iter().position(|card| card.id.0 == key)?;
        screen.with_section(title, |section| {
            section.cards.iter().position(|other| *other == at)
        })
    };
    view! {
        <section>
            <h2 class:rule=title != UNSURE>{heading}</h2>
            {row_window(
                title,
                count,
                line,
                keys,
                find,
                move || listed.track(),
                move |id| card_line(screen, id),
            )}
        </section>
    }
    .into_any()
}

fn edition(card: &CollectionCard) -> String {
    match &card.printing {
        Some(printing) => format!(
            "{} {}",
            printing.set_code.to_uppercase(),
            printing.collector_number
        ),
        // A edição está escolhida, e os dados dela ainda não chegaram.
        None if card.printing_id.is_some() => "Buscando a edição".to_owned(),
        None => "Sem edição".to_owned(),
    }
}

/// O que se diz da carta ao lado da edição.
fn card_marks(card: &CollectionCard) -> Vec<&'static str> {
    let finish = (card.finish != CardFinish::Nonfoil).then(|| finish_label(card.finish));
    let condition = (card.condition != CardCondition::NearMint).then(|| card.condition.code());
    let marks = [
        finish,
        condition,
        card.proxy.then_some("Proxy"),
        card.for_trade.then_some("Troca"),
    ];
    marks.into_iter().flatten().collect()
}

fn card_line(screen: Screen, id: String) -> AnyView {
    let Screen {
        read,
        shelves,
        labels,
        says_place,
        pressed,
        viewer,
        ..
    } = screen;
    let mine = id.clone();
    let card = Memo::new(move |old: Option<&Option<CollectionCard>>| {
        let read = read.read();
        let card = ready(&read).and_then(|cards| cards.find(&mine));
        // Enquanto a linha sai da página, a carta já pode ter saído da coleção.
        card.cloned().or_else(|| old.cloned().flatten())
    });
    let place = move || {
        let card = card.read();
        let id = card.as_ref()?.location.as_ref().filter(|_| says_place)?;
        let shelves = shelves.read();
        let mut locations = ready(&shelves)?.locations.iter();
        Some(locations.find(|location| location.id == *id)?.name.clone())
    };
    let tags = move || {
        let card = card.read();
        let tags = card.iter().flat_map(|card| &card.tags);
        tags.map(|tag| tag_label(labels, &tag.0))
            .collect::<Vec<_>>()
    };
    // Por extenso, também o que não coube na linha.
    let spoken = move || {
        let card = card.get()?;
        let copies = counted(card.quantity.into(), "cópia", "cópias");
        let mut parts = vec![card.name.clone(), copies, edition(&card)];
        parts.extend(card_marks(&card).into_iter().map(str::to_owned));
        parts.extend(place());
        parts.extend(tags());
        Some(parts.join(", "))
    };
    let thumb = move || {
        let card = card.read();
        let image = card.as_ref().and_then(|card| card.printing_id.as_ref());
        match image.and_then(|printing| card_image(printing, SMALL, false)) {
            Some(src) => view! {
                <img class="card-thumb" src=src alt="" loading="lazy" decoding="async"/>
            }
            .into_any(),
            None => {
                view! { <span class="card-thumb empty" aria-hidden="true">"✦"</span> }.into_any()
            }
        }
    };
    let meta = move || {
        let card = card.get()?;
        let marks = card_marks(&card).into_iter();
        let marks = marks.map(|mark| view! { <span class="card-finish">{mark}</span> });
        Some(view! {
            <span>{edition(&card)}</span>
            {marks.collect_view()}
        })
    };
    let below = move || {
        let mut tags = tags();
        let more = tags.len().saturating_sub(MOST_TAGS);
        tags.truncate(MOST_TAGS);
        if more > 0 {
            tags.push(format!("+{more}"));
        }
        let tags = tags.into_iter();
        let tags = tags.map(|tag| view! { <span class="line-tag">{tag}</span> });
        view! {
            <span class="line-place">{place}</span>
            {tags.collect_view()}
        }
    };
    let open = move |event: ev::MouseEvent| {
        // Um arrasto que o navegador contou como toque: a lista andou embaixo do dedo.
        let moved = window().scroll_y().unwrap_or_default() - pressed.get_value();
        if event.detail() == 0 || moved.abs() < STILL {
            viewer.get_value().open(id.clone());
        }
    };
    view! {
        <button type="button" class="card-open" aria-label=spoken on:click=open>
            {thumb}
            <span class="card-text">
                <span class="card-name">{move || card.read().as_ref().map(|card| card.name.clone())}</span>
                <span class="card-meta">{meta}</span>
                <span class="line-tags">{below}</span>
            </span>
            <span class="card-quantity">{move || card.read().as_ref().map(|card| card.quantity)}</span>
        </button>
    }
    .into_any()
}
