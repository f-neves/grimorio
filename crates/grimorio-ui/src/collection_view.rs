//! A coleção: os locais, e as cartas de cada um.

use std::{collections::BTreeSet, rc::Rc, sync::Arc, time::Duration};

use grimorio_core::{
    card_filter::CardFilter,
    card_meta::TypeGroup,
    card_sort::SortMode,
    collection::{CollectionCard, CollectionStore, Location, LocationId, Place, Shelves, Totals},
    csv::{CardCondition, CardFinish},
    storage::{Reply, StoreError},
    tags::{TagKey, loose_label},
};
use js_sys::Date;
use leptos::{
    ev, html, prelude::*, task::spawn_local_scoped_with_cancellation, wasm_bindgen::JsCast, web_sys,
};
use leptos_router::hooks::use_query_map;

use crate::{
    Notices,
    card_viewer::{CardViewer, ViewedCard, Viewer},
    collection::{EVERYWHERE, UNPLACED},
    collection_list::{
        Cards, Kinds, Listed, Marks, Section, UNSURE, beside, counted, describe, different,
        finish_label, heard, kinds, listed, pending, sections,
    },
    deck_code::{Changes, CollectionStores},
    dialogs::{Action, ActionMenu},
    failure::can_retry,
    filters::{color_buttons, flip, focus_search, mark_button},
    icons,
    images::{NORMAL, SMALL, card_image},
    langs::{LANGS, lang_name, short_lang},
    modal::Modal,
    parts::{Button, ButtonKind, EmptyState, ErrorState, Icon, Loading},
    row_window::{
        Held, density, focus_in_place, held_line, keyed, measure, most_lines, row_window, top_of,
        window_height,
    },
    shell::{ScreenHeader, Tabs},
};

mod act;
mod add_window;
pub(crate) mod add_work;
mod card_change;
mod card_edition;
mod card_window;
pub(crate) mod card_work;
mod change;
mod csv_choice;
pub(crate) mod csv_window;
pub(crate) mod csv_work;
mod file_window;
pub(crate) mod file_work;
mod goal;
mod move_window;
pub(crate) mod move_work;
mod place_name;
mod place_order;
pub(crate) mod place_work;
mod places;

use act::{
    close_steps, drop_loose_taps, line_number, opens_window, pick_bar, pick_button, quiet,
    unpick_changed, viewer_panel, watch_lost, watch_typed,
};
use add_window::{add_window, dock};
use card_window::{CardWindow, card_window};
use change::{Away, Edits, Fresh, focus_bar};
use csv_window::csv_window;
use file_window::{export_button, file_window};
use move_window::move_window;
use places::{PlaceWindow, menu_button, place_window};

/// Quanto esperar para reler a lista que envelheceu enquanto vinha.
const PAUSE: Duration = Duration::from_secs(1);
/// A espera dobra a cada leitura que já chega velha, até isto: com as fichas chegando da
/// internet, seria reler sem parar.
const LONGEST_PAUSE: Duration = Duration::from_secs(16);
/// Enquanto as fichas chegam da internet, quanto esperar entre uma leitura e a seguinte.
const GAP: Duration = Duration::from_secs(10);
/// Se a leitura demora, a espera é pelo menos este tanto dela.
const REST_PER_READ: f64 = 4.0;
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
    /// O que se leu por último, e por que a leitura depois dela falhou.
    Ready(Arc<T>, Option<StoreError>),
    Failed(StoreError),
}

impl<T> Found<T> {
    fn error(&self) -> Option<&StoreError> {
        match self {
            Self::Loading => None,
            Self::Ready(_, error) => error.as_ref(),
            Self::Failed(error) => Some(error),
        }
    }
}

/// Lê, e lê de novo já quando `again` muda, e com calma quando chegam fichas da internet. Sair
/// da tela larga a leitura. `read` diz também se o que veio já é velho. `put` troca o que está
/// na tela.
fn reading<T: Send + Sync + 'static>(
    changes: Changes,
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
                let arrived = changes.arrived.get_untracked();
                let start = Date::now();
                match read().await {
                    Ok((value, is_outdated)) => {
                        drops = 0;
                        let value = Arc::new(value);
                        // Só a leitura em dia tira o aviso da que falhou.
                        let error = found.with_untracked(|found| match found {
                            Found::Ready(_, error) if is_outdated => error.clone(),
                            _ => None,
                        });
                        put(&|| found.set(Found::Ready(value.clone(), error.clone())));
                        if is_outdated && changes.fetching.get_untracked() == 0 {
                            rest(pause).await;
                            pause = LONGEST_PAUSE.min(pause * 2);
                            continue;
                        }
                        let took = (Date::now() - start) / 1000.0;
                        if !is_outdated {
                            arrival(changes.arrived, arrived).await;
                        }
                        let gap = Duration::try_from_secs_f64(took * REST_PER_READ);
                        rest(gap.map_or(GAP, |gap| gap.max(GAP))).await;
                    }
                    Err(StoreError::ReadDropped) if drops < MOST_DROPS => drops += 1,
                    // O que já estava na tela continua nela, com um aviso.
                    Err(error) => {
                        found.update(|found| match found {
                            Found::Ready(_, last) => *last = Some(error),
                            _ => *found = Found::Failed(error),
                        });
                        return;
                    }
                }
            }
        });
    });
    found
}

/// Espera chegar um lote de fichas depois de `seen`.
async fn arrival(arrived: RwSignal<u32>, seen: u32) {
    let (tell, told) = futures_channel::oneshot::channel();
    let mut tell = Some(tell);
    Effect::new(move || {
        if arrived.get() != seen
            && let Some(tell) = tell.take()
        {
            let _ = tell.send(());
        }
    });
    let _ = told.await;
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
    changes: Changes,
) -> AnyView {
    let store = StoredValue::new_local(stores.cards.clone());
    let tries = RwSignal::new(0);
    let again = again(changes, tries);
    // As contas de cada lugar também mudaram, se a lista chegou velha.
    let late = RwSignal::new(0);
    let fresh = RwSignal::new(Some(changes.lost.get_untracked()));
    // Na tela dos locais não há outra lista a esperar.
    let is_all = place.is_none();
    let shelves = reading(
        changes,
        move || {
            again();
            late.track();
        },
        move || {
            let lost = changes.lost.get_untracked();
            let reply = store.with_value(|store| store.shelves());
            Box::pin(async move {
                let shelves = reply.await?;
                changes.shelved.set(lost);
                if is_all {
                    fresh.set(Some(lost));
                }
                Ok((shelves, false))
            })
        },
        |put| put(),
    );
    Edits::connect(stores.cards.clone(), changes);
    match place {
        None => shelves_screen(store, shelves, changes, tries, fresh),
        Some(place) => {
            let labels = tag_labels(again, stores);
            place_screen(place, store, labels, shelves, changes, tries, late)
        }
    }
}

/// A hora de ler já: algo mudou, ou a pessoa pediu.
fn again(changes: Changes, tries: RwSignal<u32>) -> impl Fn() + Copy + 'static {
    move || {
        changes.again.track();
        tries.track();
    }
}

/// Ler de novo pode dar certo?
fn can_read_again(error: &StoreError) -> bool {
    can_retry(error) || *error == StoreError::ReadDropped
}

type Trouble = Box<dyn Fn() -> Option<StoreError> + Send + Sync>;

/// O que está na tela pode já não valer: a leitura seguinte falhou, ou o banco não abriu.
fn old_notice(error: Trouble, tries: RwSignal<u32>) -> AnyView {
    let access = expect_context::<Notices>().access;
    let retry = Callback::new(move |()| {
        // O botão sai com o aviso, e levaria o foco.
        focus_in_place(".old-notice");
        access.revive();
        tries.update(|tries| *tries += 1);
    });
    let inside = move || {
        let error = error()?;
        let mut text = "A coleção na tela pode estar desatualizada. ".to_owned();
        let button = if can_read_again(&error) {
            Some(mark_button(
                "chip",
                None,
                None,
                retry,
                "Tentar de novo".into_any(),
            ))
        } else {
            text.push_str(&access.explain(&error));
            None
        };
        Some((text, button))
    };
    view! {
        <div class="old-notice" role="status" tabindex="-1">
            {inside}
        </div>
    }
    .into_any()
}

/// A leitura falhou.
fn read_error(error: &StoreError, tries: RwSignal<u32>) -> AnyView {
    let access = expect_context::<Notices>().access;
    if access.is_coming() {
        return view! { <Loading/> }.into_any();
    }
    let title = "Não consegui ler a coleção";
    let text = access.explain(error);
    if can_read_again(error) {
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

fn shelves_screen(
    store: Store,
    shelves: RwSignal<Found<Shelves>>,
    changes: Changes,
    tries: RwSignal<u32>,
    fresh: Fresh,
) -> AnyView {
    drop_loose_taps();
    let window = PlaceWindow::new(shelves, changes.lost);
    // Pôr uma carta passa pela mesma fila, e aqui não há linhas a mudar.
    let edits = Edits::new(
        RwSignal::new(Found::Loading),
        shelves,
        Place::Everywhere,
        Arc::new(|put| put()),
        StoredValue::new(Vec::new()),
        (tries, fresh),
        changes,
    );
    let (menu, adding) = (Modal::new(), Modal::new());
    let (importing, exporting) = (Modal::new(), Modal::new());
    let action = |label: &str, icon, run| Action {
        label: label.to_owned(),
        icon: Some(icon),
        destructive: false,
        why_not: String::new(),
        run,
    };
    let actions = vec![
        action(
            "Adicionar carta",
            icons::PLUS,
            Callback::new(move |()| adding.open()),
        ),
        action(
            "Novo local",
            icons::BOOKMARK,
            Callback::new(move |()| window.create()),
        ),
        action(
            "Importar arquivo",
            icons::TRAY_DOWN,
            Callback::new(move |()| importing.open()),
        ),
    ];
    let has_shelves = Memo::new(move |_| ready(&shelves.read()).is_some());
    // Reler e achar o mesmo não refaz os blocos: o foco sairia do lugar.
    let shown = Memo::new(move |_| match shelves.get() {
        Found::Ready(shelves, _) => Found::Ready(shelves, None),
        other => other,
    });
    let access = expect_context::<Notices>().access;
    // O menu se decide olhando os locais.
    let can = Memo::new(move |_| !access.is_coming() && !changes.has_old_shelves());
    let error = move || {
        let shelves = shelves.read();
        ready(&shelves)?;
        access.failed().or_else(|| shelves.error().cloned())
    };
    let inside = move || {
        match shown.get() {
        Found::Loading => view! { <Loading/> }.into_any(),
        Found::Failed(error) => read_error(&error, tries),
        Found::Ready(shelves, _)
            if shelves.all == Totals::default() && shelves.locations.is_empty() =>
        {
            view! {
                <EmptyState
                    title="Sua coleção está vazia"
                    text="Você pode trazer a do Grimório atual, com o backup que ele faz, ou importar um arquivo CSV pelo botão +."
                >
                    <a class="button primary" href="/configuracoes">
                        "Trazer meus dados"
                    </a>
                </EmptyState>
            }
            .into_any()
        }
        Found::Ready(shelves, _) => shelf_grid(&shelves, window, can),
    }
    };
    // Um a um: a tela inteira num `view!` só seria um tipo dela, com o código repetido.
    vec![
        view! {
            <ScreenHeader title="Coleção">{export_button(exporting, has_shelves.into())}</ScreenHeader>
        }
        .into_any(),
        view! { <Tabs/> }.into_any(),
        view! { <div class="content">{inside} {old_notice(Box::new(error), tries)}</div> }
            .into_any(),
        dock(edits, "Adicionar", has_shelves.into(), menu),
        view! { <ActionMenu modal=menu title="Adicionar" actions=Signal::stored(actions)/> }
            .into_any(),
        add_window(edits, adding, None, window),
        file_window(edits, store, changes, exporting, Place::Everywhere),
        csv_window(edits, changes, importing).into_any(),
        place_window(window),
    ]
    .into_any()
}

fn shelf_grid(shelves: &Shelves, window: PlaceWindow, can: Memo<bool>) -> AnyView {
    let Shelves {
        locations,
        unplaced,
        all,
        unplaced_priciest,
        all_priciest,
    } = shelves;
    let location = |location: &Location| {
        let cover = location.cover.as_ref().or(location.priciest.as_ref());
        shelf(
            &location.id.0,
            &location.name,
            cover,
            location.totals,
            Some(menu_button(window, location, can)),
        )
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
            {shelf(EVERYWHERE, "Toda a coleção", all_priciest.as_ref(), *all, None)}
            {shelf(UNPLACED, "Sem local", unplaced_priciest.as_ref(), *unplaced, None)}
            {locations.iter().map(location).collect_view()}
        </ul>
    }
    .into_any()
}

/// Uma imagem de carta, ou o enfeite se não há ou não chegou.
fn picture(class: &'static str, src: Memo<Option<String>>) -> AnyView {
    let broken = RwSignal::new(None::<String>);
    let image = move || match src.get().filter(|src| broken.read().as_ref() != Some(src)) {
        Some(address) => view! {
            <img
                class=class
                src=address
                alt=""
                loading="lazy"
                decoding="async"
                on:error=move |_| broken.set(src.get_untracked())
            />
        }
        .into_any(),
        None => view! {
            <span class=format!("{class} empty") aria-hidden="true">
                "✦"
            </span>
        }
        .into_any(),
    };
    image.into_any()
}

fn shelf(
    address: &str,
    name: &str,
    cover: Option<&String>,
    totals: Totals,
    button: Option<AnyView>,
) -> AnyView {
    let cover = cover.and_then(|printing| card_image(printing, NORMAL, false));
    let cover = picture("deck-cover", Memo::new(move |_| cover.clone()));
    view! {
        <li class="deck-tile" data-key=address.to_owned()>
            <a class="deck-link" href=format!("/colecao/{address}")>
                {cover}
                <span class="deck-info">
                    <span class="deck-name">{name.to_owned()}</span>
                    <span class="deck-numbers">{describe(totals)}</span>
                </span>
            </a>
            {button}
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
    labels: Labels,
    /// A lista é a da coleção inteira, e cada linha diz o local?
    says_place: bool,
    filter: RwSignal<CardFilter>,
    marks: RwSignal<Marks>,
    look: RwSignal<Look>,
    listed: Memo<Listed>,
    /// A altura de cada linha, em px.
    line: RwSignal<f64>,
    /// Onde a página estava quando o dedo desceu, e se ela andou desde então.
    pressed: StoredValue<(f64, bool)>,
    viewer: StoredValue<Viewer>,
    edits: StoredValue<Edits>,
    /// A linha com o "− n +" aberto.
    stepping: RwSignal<Option<String>>,
    /// A seleção de várias, que o voltar desfaz.
    picking: Modal,
    picked: RwSignal<BTreeSet<String>>,
    windows: StoredValue<Windows>,
    /// As cartas da janela aberta.
    target: RwSignal<Vec<CollectionCard>>,
}

/// As janelas que mudam as cartas.
#[derive(Clone, Copy)]
struct Windows {
    moving: Modal,
    /// A que cria um local para onde mover.
    places: PlaceWindow,
    editing: CardWindow,
    /// A que põe uma carta.
    adding: Modal,
}

impl Screen {
    fn edits(self) -> Edits {
        self.edits.get_value()
    }

    /// Há carta ampliada ou marcada: "Mover" e "Editar" são o toque seguinte, e o que eles mostram
    /// se pede já.
    fn may_change(self) -> Signal<bool> {
        let viewer = self.viewer.get_value();
        let may = Memo::new(move |_| viewer.is_open() || !self.picked.read().is_empty());
        may.into()
    }

    fn moving(self) -> Modal {
        self.windows.get_value().moving
    }

    fn editing(self) -> CardWindow {
        self.windows.get_value().editing
    }

    fn places(self) -> PlaceWindow {
        self.windows.get_value().places
    }

    /// A linha, também a que saiu da lista com a carta ampliada.
    fn card(self, id: &str) -> Option<CollectionCard> {
        let read = self.read.read();
        let here = ready(&read).and_then(|cards| cards.find(id).cloned());
        here.or_else(|| {
            let away = self.edits().away.read();
            let away = away.as_ref().filter(|away| away.card.id.0 == id);
            away.map(|away| away.card.clone())
        })
    }

    fn place_name(self, id: Option<&LocationId>) -> Option<String> {
        let shelves = self.edits().shelves;
        let shelves = shelves.read();
        let mut locations = ready(&shelves)?.locations.iter();
        let location = locations.find(|location| Some(&location.id) == id)?;
        Some(location.name.clone())
    }

    /// A linha mais perto de onde esta estava, se ela saiu.
    fn near(self, id: &str) -> Option<(usize, usize)> {
        let order = self.viewer.get_value().order();
        let at = order.iter().position(|other| other == id)?;
        let mut near = order[at..].iter().chain(order[..at].iter().rev());
        near.find_map(|id| self.spot(id))
    }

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
        let at = cards.all.iter().position(|card| card.id.0 == id)?;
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
        // Num campo, elas são dele.
        let target = target.filter(|target: &web_sys::Element| target.tag_name() != "INPUT");
        let line = target.and_then(|target| target.closest(".line").ok()?);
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
        Found::Ready(value, _) => Some(value),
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

fn scroll_top() -> f64 {
    window().scroll_y().unwrap_or_default()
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

/// As cartas que passam no filtro, em ordem, em trechos e até onde cabem.
fn list_of(
    read: RwSignal<Found<Cards>>,
    filter: RwSignal<CardFilter>,
    marks: RwSignal<Marks>,
    look: RwSignal<Look>,
    line: RwSignal<f64>,
) -> Memo<Listed> {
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
    // Só as incertas: não há outra coisa a mostrar, e elas já vêm abertas. Assim ficam até o
    // filtro mudar: a carta certa que chega depois não as fecha com a pessoa nelas.
    let filtering = Memo::new(move |old: Option<&usize>| {
        filter.track();
        marks.track();
        old.map_or(1, |old| old + 1)
    });
    let opened = StoredValue::new(0);
    let most = room(line);
    Memo::new(move |_| {
        let found = found.get();
        let now = filtering.get();
        if !found.is_empty() && found.iter().all(|section| section.title == UNSURE) {
            opened.set_value(now);
        }
        let is_open = look.read().unsure.unwrap_or(opened.get_value() == now);
        match ready(&read.read()) {
            Some(cards) => listed(found, &cards.all, is_open, most.get()),
            None => Listed::default(),
        }
    })
}

/// Troca a lista sem tirar de onde está a linha que se olha.
fn in_place(screen: StoredValue<Option<Screen>>, put: &dyn Fn()) {
    let is_down = window().scroll_y().is_ok_and(|y| y > 0.0);
    let screen_now = screen.try_get_value().flatten();
    // A linha em que se muda a quantidade não foge do dedo, se a ordem é por ela. Com a carta
    // ampliada por cima da lista não há linha à vista, e a que vale é a da carta.
    let held = screen_now.and_then(|screen| {
        let is_viewed = untrack(|| screen.viewer.get_value().is_open());
        let at = screen.edits().at;
        let id = is_viewed.then(|| at.get_untracked());
        let id = id.or_else(|| screen.stepping.get_untracked())?;
        let top = screen.top(screen.spot(&id)?)?;
        Some((id, top))
    });
    let before = held.or_else(|| first_line().filter(|_| is_down));
    put();
    let Some((id, top)) = before else { return };
    request_animation_frame(move || {
        let screen = screen.try_get_value().flatten();
        let now = screen.and_then(|screen| screen.top(screen.spot(&id)?));
        if let Some(now) = now.filter(|now| (now - top).abs() > 1.0) {
            window().scroll_by_with_x_and_y(0.0, now - top);
        }
    });
}

fn place_screen(
    place: Place,
    store: Store,
    labels: Labels,
    shelves: RwSignal<Found<Shelves>>,
    changes: Changes,
    tries: RwSignal<u32>,
    late: RwSignal<u32>,
) -> AnyView {
    let says_place = place == Place::Everywhere;
    let wanted = place.clone();
    // Quem está no meio da lista continua na mesma carta quando a segunda leitura chega.
    let screen = StoredValue::new(None::<Screen>);
    let keep = move |put: &dyn Fn()| in_place(screen, put);
    // Também depois da leitura boa que segue uma velha: algo pode ter mudado entre as duas.
    let was_late = StoredValue::new(false);
    let since = StoredValue::new(Vec::new());
    let fresh = RwSignal::new(Some(changes.lost.get_untracked()));
    let reader = StoredValue::new(None::<Edits>);
    let mine = StoredValue::new(place.clone());
    let read = reading(
        changes,
        again(changes, tries),
        move || {
            since.set_value(Vec::new());
            let lost = changes.lost.get_untracked();
            let reply = store.with_value(|store| store.cards(wanted.clone()));
            Box::pin(async move {
                let read = reply.await?;
                if read.is_outdated || was_late.get_value() {
                    late.update(|late| *late += 1);
                }
                if let Some(edits) = reader.get_value() {
                    edits.read_away(store.get_value()).await?;
                }
                was_late.set_value(read.is_outdated);
                fresh.set(Some(lost));
                let mut cards = Cards::new(read.cards);
                // Ela pode ser de antes do que se gravou enquanto vinha, ou enquanto vinha a
                // ampliada. O que ela já tem não muda.
                since.with_value(|since: &Vec<_>| {
                    for written in since {
                        cards = mine.with_value(|place| cards.changed(written, place));
                    }
                });
                Ok((cards, read.is_outdated))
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
    let list = list_of(read, filter, marks, look, line);
    let edits = Edits::new(
        read,
        shelves,
        place.clone(),
        Arc::new(keep),
        since,
        (tries, fresh),
        changes,
    );
    reader.set_value(Some(edits));
    let viewer = viewer_of(edits, list);
    let this = Screen {
        read,
        labels,
        says_place,
        filter,
        marks,
        look,
        listed: list,
        line,
        pressed: StoredValue::new((0.0, false)),
        viewer: StoredValue::new(viewer),
        edits: StoredValue::new(edits),
        stepping: RwSignal::new(None),
        picking: Modal::new(),
        picked: RwSignal::new(BTreeSet::new()),
        windows: StoredValue::new(Windows {
            moving: Modal::new(),
            places: PlaceWindow::new(shelves, changes.lost),
            editing: CardWindow::new(),
            adding: Modal::new(),
        }),
        target: RwSignal::new(Vec::new()),
    };
    screen.set_value(Some(this));
    on_viewer_closed(this);
    close_steps(this);
    unpick_changed(this);
    watch_typed(this);
    watch_lost(this);
    drop_loose_taps();
    draw(this, place, store, changes, tries)
}

/// Com a carta fechada, o foco vai para a linha dela ou, se uma mudança a tirou da lista, para a
/// barra do desfazer. Sem mudança, vai para a que ficou no lugar.
fn on_viewer_closed(this: Screen) {
    let edits = this.edits();
    let viewer = this.viewer.get_value();
    viewer.on_closed(move |id| {
        let has_done = edits.done.with_untracked(Option::is_some);
        // Fora da coleção, em outro local ou escondida pelo filtro: a vizinha seria outra carta.
        let is_gone = has_done && this.spot(&id).is_none();
        match this.near(&id).filter(|_| !is_gone) {
            Some(spot) => this.focus(spot),
            None if has_done => focus_bar(),
            None => focus_search(),
        }
        edits.away.set(None);
    });
}

/// Os números do lugar, e o nome. `None` no nome se o local não existe.
fn totals_and_name(
    place: Place,
    shelves: RwSignal<Found<Shelves>>,
) -> (Memo<Option<Totals>>, Memo<Option<String>>) {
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
    (totals, name)
}

/// As cartas do lugar, ou por que elas não estão.
fn inside(
    screen: Screen,
    shown: Shown,
    totals: Memo<Option<Totals>>,
    tries: RwSignal<u32>,
) -> AnyView {
    match shown {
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
    }
}

fn draw(
    screen: Screen,
    place: Place,
    store: Store,
    changes: Changes,
    tries: RwSignal<u32>,
) -> AnyView {
    let (exporting, from) = (Modal::new(), place.clone());
    let Screen { read, pressed, .. } = screen;
    let shelves = screen.edits().shelves;
    // Em "Toda a coleção" ela começa sem local.
    let start = match &place {
        Place::Location(id) => Some(id.clone()),
        _ => None,
    };
    let (totals, name) = totals_and_name(place, shelves);
    let edits = screen.edits();
    let adding = screen.windows.get_value().adding;
    let can_add = Memo::new(move |_| ready(&shelves.read()).is_some() && name.read().is_some());
    // A lista não se refaz a cada leitura nem a cada tecla: só o que muda nela.
    let shown = Memo::new(move |_| match &*read.read() {
        _ if name.read().is_none() => Shown::Gone,
        Found::Loading => Shown::Loading,
        Found::Failed(error) => Shown::Failed(error.clone()),
        Found::Ready(cards, _) if cards.all.is_empty() => Shown::Empty,
        Found::Ready(..) if screen.listed.read().sections.is_empty() => Shown::NothingFound,
        Found::Ready(..) => Shown::Cards,
    });
    let inside = move || inside(screen, shown.get(), totals, tries);
    let has_cards = Memo::new(move |_| matches!(*shown.read(), Shown::NothingFound | Shown::Cards));
    // Quem não vê os números dos trechos ouve o resultado do filtro.
    let said = Memo::new(move |_| {
        if !has_cards.get() || !screen.has_filters() {
            return String::new();
        }
        heard(&screen.listed.read().sections)
    });
    let access = expect_context::<Notices>().access;
    let error = move || {
        let read = read.read();
        ready(&read)?;
        let error = access.failed().or_else(|| read.error().cloned());
        error.or_else(|| shelves.read().error().cloned())
    };
    // A que volta ao ponto de partida também conta: o dedo rolou, e não tocou.
    let on_scroll = window_event_listener(ev::scroll, move |_| {
        pressed.try_update_value(|(top, has_moved)| {
            *has_moved |= (scroll_top() - *top).abs() >= STILL;
        });
    });
    on_cleanup(move || on_scroll.remove());
    let header = view! {
        <ScreenHeader
            title=Signal::derive(move || name.get().unwrap_or_else(|| "Coleção".to_owned()))
            parent="/colecao"
        >
            {export_button(exporting, can_add.into())}
        </ScreenHeader>
    };
    let content = view! {
        <div class="content deck-layout">
            <div class="deck-panel">
                {move || has_cards.get().then(|| panel(screen, totals))}
            </div>
            <div
                class="deck-cards collection-cards"
                on:keydown=move |event| screen.step(&event)
                on:pointerdown=move |_| pressed.set_value((scroll_top(), false))
            >
                {inside}
                {old_notice(Box::new(error), tries)}
            </div>
        </div>
    };
    let foot = move || {
        if screen.picking.is_open() {
            pick_bar(screen)
        } else {
            dock(edits, "Adicionar carta", can_add.into(), adding)
        }
    };
    let viewer = view! {
        <CardViewer
            viewer=screen.viewer.get_value()
            more=Callback::new(move |()| viewer_panel(screen))
            has_cards
            on_late=quiet
        />
    };
    let found = view! {
        <p class="unseen found" role="status">
            {said}
        </p>
    };
    vec![
        header.into_any(),
        content.into_any(),
        foot.into_any(),
        viewer.into_any(),
        move_window(screen),
        card_window(screen),
        place_window(screen.places()),
        add_window(edits, adding, start, screen.places()),
        file_window(edits, store, changes, exporting, from),
        found.into_any(),
    ]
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
        ready(&read).map_or_else(Kinds::default, |cards| kinds(&cards.all))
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
                    // Carta sem edição não é de coleção nem de idioma nenhum: juntos, não achariam
                    // nada.
                    (marks.set, marks.lang) = (None, None);
                });
            }),
            pending(totals).into_any(),
        ))
    };
    let has_marks = move || {
        let marks = marks.read();
        filter.read().has_marks()
            || marks.set.is_some()
            || marks.lang.is_some()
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
        <div class="chips">{pending_button} {pick_button(screen)}</div>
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

/// O idioma, entre os que há nas cartas. De um só, não há o que escolher.
fn lang_choice(marks: RwSignal<Marks>, langs: &[String]) -> Option<AnyView> {
    // Sem seguir a escolha: a lista refeita perderia o foco.
    let chosen = marks.read_untracked().lang.clone();
    if langs.len() < 2 && chosen.is_none() {
        return None;
    }
    let has = |code: &str| langs.iter().any(|lang| lang == code);
    // O escolhido fica na lista, mesmo que a última carta dele tenha saído.
    let chosen = chosen.filter(|chosen| !has(chosen));
    let langs = langs.iter().chain(&chosen);
    let mut langs: Vec<_> = langs
        .map(|code| (code.clone(), lang_name(code).to_owned()))
        .collect();
    langs.sort_by_key(|(code, _)| LANGS.iter().position(|(known, _)| known == code));
    langs.insert(0, (String::new(), "Todos".to_owned()));
    Some(choice(
        "Idioma",
        langs,
        Signal::derive(move || marks.read().lang.clone().unwrap_or_default()),
        Callback::new(move |lang: String| {
            marks.update(|marks| {
                marks.lang = Some(lang).filter(|lang| !lang.is_empty());
                marks.only_pending &= marks.lang.is_none();
            });
        }),
    ))
}

/// A edição, o idioma e a etiqueta, entre as que há nas cartas.
fn kind_choices(screen: Screen, kinds: &Kinds) -> AnyView {
    let Screen {
        filter,
        marks,
        labels,
        ..
    } = screen;
    let any = (String::new(), "Todas".to_owned());
    let sets = kinds.sets.iter();
    let sets = sets.map(|set| (set.clone(), set.to_ascii_uppercase()));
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
        lang_choice(marks, &kinds.langs),
        tags,
    )
        .into_any()
}

fn viewer_of(edits: Edits, listed: Memo<Listed>) -> Viewer {
    let Edits {
        read,
        at,
        away,
        moved,
        ..
    } = edits;
    // Só se calcula com a carta aberta.
    let order = Memo::new(move |old: Option<&Vec<String>>| {
        let (read, listed) = (read.read(), listed.read());
        let Some(cards) = ready(&read) else {
            return Vec::new();
        };
        let places = listed.sections.iter().flat_map(|section| &section.cards);
        let mut order: Vec<String> = places
            .filter_map(|at| Some(cards.all.get(*at)?.id.0.clone()))
            .collect();
        // A carta à vista que saiu da lista fica onde estava, até a pessoa andar ou fechar.
        let at = at.read();
        // A que se juntou a outra tinha outra chave. O filtro pode esconder a nova.
        let moved = moved.get_value().filter(|moved| moved.after == *at);
        let is_it =
            |id: &String| *id == *at || moved.as_ref().is_some_and(|moved| moved.before == *id);
        if !order.contains(&*at)
            && let Some(last) = old.and_then(|old| old.iter().position(is_it))
        {
            order.insert(last.min(order.len()), at.clone());
        }
        order
    });
    let viewer = Viewer::new_at(at, order, move |key| {
        let (read, away) = (read.read(), away.read());
        let card = find_card(&read, away.as_ref(), &key)?;
        Some(ViewedCard {
            name: card.shown_name().to_owned(),
            printing: card.printing.as_ref().map(|card| card.id.clone()),
            has_back: card.printing.as_ref().is_some_and(|card| card.has_back),
        })
    });
    // A que saiu da coleção fecha: outra no lugar dela enganaria.
    Effect::new(move || {
        let (read, away) = (read.read(), away.read());
        // Fora da lista só fica a que se vê: quem anda ou abre outra a deixa.
        if away
            .as_ref()
            .is_some_and(|away| away.card.id.0 != *at.read())
        {
            drop(away);
            edits.away.set(None);
            return;
        }
        if viewer.is_open()
            && ready(&read).is_some()
            && find_card(&read, away.as_ref(), &at.read()).is_none()
        {
            viewer.close();
        }
    });
    viewer
}

/// A carta desta chave, na lista ou já fora dela.
fn find_card<'a>(
    read: &'a Found<Cards>,
    away: Option<&'a Away>,
    key: &str,
) -> Option<&'a CollectionCard> {
    let here = ready(read).and_then(|cards| cards.find(key));
    here.or_else(|| Some(&away.filter(|away| away.card.id.0 == key)?.card))
}

fn card_lists(screen: Screen) -> AnyView {
    let sample = NodeRef::<html::Div>::new();
    measure(sample, screen.line);
    let held = held_line();
    let titles = move || {
        let listed = screen.listed.read();
        let sections = listed.sections.iter();
        sections
            .map(|section| section.title.to_owned())
            .collect::<Vec<_>>()
    };
    let section = move |key: String| {
        let title = {
            let listed = screen.listed.read_untracked();
            let mut titles = listed.sections.iter().map(|section| section.title);
            titles.find(|title| *title == key)
        };
        title.map(|title| card_list(screen, title, held)).into_any()
    };
    let cut = move || {
        let count = describe(screen.listed.read().cut?);
        Some(view! {
            <p class="deck-hint">
                {format!(
                    "A lista mostra as primeiras {count}. Use a busca ou os filtros para ver as outras.",
                )}
            </p>
        })
    };
    // O número mais largo é o que deixa menos espaço às marcas.
    let quantity = move || {
        let read = screen.read.read();
        ready(&read)?.all.iter().map(|card| card.quantity).max()
    };
    // Todas as marcas que uma linha pode ter, cada uma na sua forma mais larga.
    let marks = mark_pieces(vec!["Etched", "DMG", "Proxy", "Troca"]);
    view! {
        <div class="line-sample" node_ref=sample aria-hidden="true">
            <div class="card-line"><div class="card-open">
                <span class="card-thumb"></span>
                <span class="card-text">
                    <span class="card-name">"Ág"</span>
                    <span class="line-tags">"Ág"</span>
                    <span class="card-meta">{marks}</span>
                </span>
                </div>
                <span class="card-quantity">{quantity}</span>
            </div>
        </div>
        {keyed(titles, section)}
        {cut}
    }
    .into_any()
}

/// Um trecho da lista. O das incertas abre e fecha.
fn card_list(screen: Screen, title: &'static str, held: Held) -> AnyView {
    let Screen {
        read,
        listed,
        look,
        line,
        ..
    } = screen;
    let copies = move || screen.with_section(title, |section| describe(section.totals));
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
                .filter_map(|at| Some(cards.all.get(*at)?.id.0.clone()))
                .collect()
        })
    };
    let find = move |key: &str| {
        let read = read.read();
        let cards = ready(&read)?;
        let at = cards.all.iter().position(|card| card.id.0 == key)?;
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
                (line, held),
                keys,
                find,
                move || listed.track(),
                move |id| card_line(screen, id),
            )}
        </section>
    }
    .into_any()
}

/// A sigla e o número, com o idioma: a inglesa e a portuguesa são linhas diferentes.
fn edition(card: &CollectionCard) -> String {
    let lang = card.printing.as_ref().map(|printing| &*printing.lang);
    let code = code(card);
    lang.map_or_else(
        || code.clone(),
        |lang| format!("{code} · {}", lang_name(lang)),
    )
}

fn code(card: &CollectionCard) -> String {
    match &card.printing {
        Some(printing) => format!(
            "{} {}",
            // A sigla é só de letras sem acento e números, e a tabela dos outros pesa 3 KB.
            printing.set_code.to_ascii_uppercase(),
            printing.collector_number
        ),
        // A edição está escolhida, e os dados dela ainda não chegaram.
        None if card.printing_id.is_some() => "Buscando a edição".to_owned(),
        None => "Sem edição".to_owned(),
    }
}

/// O que distingue uma cópia da outra. O comum, que a linha não mostra, só com `says_all`.
fn card_marks(card: &CollectionCard, says_all: bool) -> Vec<&'static str> {
    let is = (card.proxy, card.for_trade);
    marks(card.finish, card.condition, is, says_all)
}

fn marks(
    finish: CardFinish,
    condition: CardCondition,
    (is_proxy, is_for_trade): (bool, bool),
    says_all: bool,
) -> Vec<&'static str> {
    let has_finish = says_all || finish != CardFinish::Nonfoil;
    let has_condition = says_all || condition != CardCondition::NearMint;
    let marks = [
        has_finish.then(|| finish_label(finish)),
        has_condition.then(|| condition.code()),
        is_proxy.then_some("Proxy"),
        is_for_trade.then_some("Troca"),
    ];
    marks.into_iter().flatten().collect()
}

/// Os pedaços de uma linha de texto, cada um com a classe dele.
fn pieces(pieces: Vec<(&'static str, String)>) -> Vec<AnyView> {
    let pieces = pieces.into_iter();
    pieces
        .map(|(class, text)| view! { <span class=class>{text}</span> }.into_any())
        .collect()
}

fn mark_pieces(marks: Vec<&'static str>) -> Vec<AnyView> {
    let marks = marks.into_iter();
    pieces(marks.map(|mark| ("card-finish", mark.to_owned())).collect())
}

/// A miniatura. Sem a ficha não há: o id guardado pode ser de outra carta.
fn thumb(card: Memo<Option<CollectionCard>>) -> AnyView {
    let src = Memo::new(move |_| {
        let card = card.read();
        card_image(&card.as_ref()?.printing.as_ref()?.id, SMALL, false)
    });
    picture("card-thumb", src)
}

fn card_line(screen: Screen, id: String) -> AnyView {
    let Screen {
        read,
        labels,
        says_place,
        pressed,
        viewer,
        picking,
        picked,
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
        screen.place_name(Some(id))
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
        let mut parts = vec![card.shown_name().to_owned(), copies, edition(&card)];
        parts.extend(card_marks(&card, true).into_iter().map(str::to_owned));
        parts.extend(place());
        parts.extend(tags());
        Some(parts.join(", "))
    };
    let marks = move || {
        let card = card.read();
        Some(mark_pieces(card_marks(card.as_ref()?, false)))
    };
    let below = move || {
        let card = card.read();
        let card = card.as_ref()?;
        let mut parts = vec![("line-edition", code(card))];
        // O botão da linha diz o nome inteiro a quem ouve.
        let lang = card.printing.as_ref().map(|printing| &printing.lang);
        parts.extend(lang.map(|lang| ("line-lang", short_lang(lang))));
        parts.extend(place().map(|place| ("line-place", place)));
        let tags = tags();
        let more = tags.len().saturating_sub(MOST_TAGS);
        let tags = tags.into_iter().take(MOST_TAGS);
        parts.extend(tags.map(|tag| ("line-tag", tag)));
        if more > 0 {
            parts.push(("line-tag", format!("+{more}")));
        }
        Some(pieces(parts))
    };
    let (mine, number) = (id.clone(), line_number(screen, id.clone(), card));
    let is_picked = Memo::new(move |_| picking.is_open() && picked.read().contains(&mine));
    let open = move |event: ev::MouseEvent| {
        // Um arrasto que o navegador contou como toque: a lista andou embaixo do dedo.
        let (top, has_moved) = pressed.get_value();
        let is_still = !has_moved && (scroll_top() - top).abs() < STILL;
        if event.detail() != 0 && !is_still {
            return;
        }
        if untrack(|| picking.is_open()) {
            picked.update(|picked| {
                if !picked.remove(&id) {
                    picked.insert(id.clone());
                }
            });
        } else {
            opens_window();
            viewer.get_value().open(id.clone());
        }
    };
    view! {
        <div class="card-line" class:picked=is_picked>
        <button
            type="button"
            class="card-open"
            aria-label=spoken
            aria-pressed=move || picking.is_open().then(|| is_picked.get().to_string())
            on:click=open
        >
            {thumb(card)}
            <span class="card-text">
                <span class="card-name">{move || card.read().as_ref().map(|card| card.shown_name().to_owned())}</span>
                <span class="line-tags">{below}</span>
                <span class="card-meta">{marks}</span>
            </span>
        </button>
        {number}
        </div>
    }
    .into_any()
}

#[cfg(all(test, target_arch = "wasm32"))]
mod browser_tests;
