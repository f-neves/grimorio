//! A tela de um deck: os números, os filtros, as cartas e o que se faz com elas.

#![expect(unreachable_pub, reason = "a macro component troca pub(crate) por pub")]

use std::{collections::HashSet, rc::Rc};

use grimorio_core::{
    card_meta::{Color, ColorMode, TypeGroup, uses_color_identity},
    card_sort::SortMode,
    csv::CardFinish,
    deck_import::CardZone,
    deck_stats::{CurveColumn, DeckStats, deck_stats},
    decks::{DeckCard, DeckCardId, DeckId},
    search::CardSearch,
    storage::StoreError,
};
use leptos::{ev, prelude::*, wasm_bindgen::JsCast, web_sys};
use leptos_router::hooks::use_params_map;

use crate::{
    DialogNotices, Notices,
    add_card::{AddCard, Cards, focus_on},
    browser::decimal,
    card_viewer::{CardViewer, ViewedCard, Viewer},
    deck_code::{Code, CodeError, DeckCode, ListCode},
    deck_list::DeckList,
    deck_view::{Filter, Order, Section, ZONES, colors, sections, zone_label},
    dialogs::{Action, ActionMenu, ConfirmDialog, Dialog, Placement},
    failure::can_retry,
    icons,
    images::{ART, SMALL, card_image},
    import_list::ImportSlots,
    modal::Modal,
    open_deck::{OpenDeck, OpenDecks},
    parts::{
        Badge, Button, ButtonKind, ColorPips, EmptyState, ErrorState, Icon, IconButton, Loading,
        Stepper, color_name, pip_class, typed_quantity,
    },
    shell::ScreenHeader,
    writes::Missing,
};

/// O que a lista de cartas mostra.
#[derive(Clone, PartialEq)]
enum Shown {
    Missing(Missing),
    Empty,
    /// Há cartas, e os filtros escondem todas.
    NothingFound,
    Cards,
}

/// O que é só desta visita à tela.
#[derive(Clone, Copy)]
struct Screen {
    deck: OpenDeck,
    /// As contas do deck inteiro, sem os filtros.
    stats: Memo<DeckStats>,
    filter: RwSignal<Filter>,
    order: RwSignal<Order>,
    /// As cartas marcadas. `None` fora do modo de seleção.
    picked: RwSignal<Option<HashSet<DeckCardId>>>,
    /// O modo de seleção, para o voltar sair dele antes de sair da tela.
    picking: Modal,
    /// As cartas de que tratam as janelas abaixo.
    targets: RwSignal<Vec<DeckCardId>>,
    add: Modal,
    import: Modal,
    deck_menu: Modal,
    sort_menu: Modal,
    card_menu: Modal,
    quantity: Modal,
    remove: Modal,
    clear: Modal,
    /// O que o leitor de tela ouve quando uma carta muda.
    said: RwSignal<String>,
}

impl Screen {
    fn new(deck: &OpenDeck) -> Self {
        let known = deck.known();
        let stats = move |_: Option<&DeckStats>| {
            known.with(|deck| deck_stats(deck.as_ref().map_or(&[], |deck| &deck.cards)))
        };
        Self {
            deck: *deck,
            stats: Memo::new(stats),
            filter: RwSignal::new(Filter::default()),
            order: RwSignal::new(Order::default()),
            picked: RwSignal::new(None),
            picking: Modal::new(),
            targets: RwSignal::new(Vec::new()),
            add: Modal::new(),
            import: Modal::new(),
            deck_menu: Modal::new(),
            sort_menu: Modal::new(),
            card_menu: Modal::new(),
            quantity: Modal::new(),
            remove: Modal::new(),
            clear: Modal::new(),
            said: RwSignal::new(String::new()),
        }
    }

    fn open(self, modal: Modal, cards: Vec<DeckCardId>) {
        self.targets.set(cards);
        modal.open();
    }

    fn with_cards<T>(self, f: impl FnOnce(&[DeckCard]) -> T) -> T {
        self.deck
            .known()
            .with(|deck| f(deck.as_ref().map_or(&[], |deck| &deck.cards)))
    }

    /// As cartas das janelas que ainda estão no deck.
    fn target_cards(self) -> Vec<DeckCard> {
        let targets: HashSet<_> = self.targets.get().into_iter().collect();
        self.with_cards(|cards| {
            let cards = cards.iter().filter(|card| targets.contains(&card.id));
            cards.cloned().collect()
        })
    }

    /// As cartas marcadas que ainda estão no deck.
    fn picked_cards(self) -> Vec<DeckCardId> {
        let picked = self.picked.read();
        let Some(picked) = &*picked else {
            return Vec::new();
        };
        self.with_cards(|cards| {
            let ids = cards.iter().map(|card| &card.id);
            ids.filter(|id| picked.contains(*id)).cloned().collect()
        })
    }

    fn toggle(self, id: &DeckCardId) {
        self.picked.update(|picked| {
            if let Some(picked) = picked
                && !picked.remove(id)
            {
                picked.insert(id.clone());
            }
        });
    }

    fn use_identity(self) -> bool {
        self.deck
            .summary()
            .is_some_and(|deck| uses_color_identity(deck.format.as_deref()))
    }

    fn start_picking(self) {
        self.picked.set(Some(HashSet::new()));
        self.picking.enter();
    }

    /// Diz o que mudou, sai da seleção e devolve o foco que tiver saído com a carta.
    fn done(self, what: String, card: Option<DeckCardId>) {
        self.said.set(what);
        self.stop_picking(card);
        self.picking.close();
    }

    /// Tira as marcas. O foco que estava na barra ou na carta que saiu vai para a carta
    /// dada ou para o menu do deck.
    fn stop_picking(self, card: Option<DeckCardId>) {
        self.picked.set(None);
        request_animation_frame(move || {
            let page = document();
            let is_lost = page
                .active_element()
                .is_none_or(|active| active.tag_name() == "BODY");
            let row = card.map(|card| format!("[data-key=\"{}\"] .card-menu", card.0));
            let find = |selector: &str| page.query_selector(selector).ok().flatten();
            let button = row.and_then(|row| find(&row));
            let button = button.or_else(|| find(".screen-header .icon-button:last-child"));
            let button = button.and_then(|b| b.dyn_into::<web_sys::HtmlElement>().ok());
            if let Some(button) = button.filter(|_| is_lost) {
                let _ = button.focus();
            }
        });
    }
}

/// Tira os filtros. O botão que faz isso some, e o foco vai para o grupo da busca: no
/// campo, ele abriria o teclado do celular.
fn clear_filters(filter: RwSignal<Filter>) {
    filter.set(Filter::default());
    let group = document().query_selector(".search-row").ok().flatten();
    if let Some(group) = group.and_then(|group| group.dyn_into::<web_sys::HtmlElement>().ok()) {
        let _ = group.focus();
    }
}

/// O nome da carta, ou quantas são.
fn describe(cards: &[DeckCard]) -> String {
    match cards {
        [card] => card.name.clone(),
        cards => format!("{} cartas", cards.len()),
    }
}

fn copies(count: u64) -> String {
    let noun = if count == 1 { "carta" } else { "cartas" };
    format!("{count} {noun}")
}

#[component]
pub(crate) fn DeckScreen() -> impl IntoView {
    let params = use_params_map();
    let id = Memo::new(move |_| DeckId(params.read().get("id").unwrap_or_default()));
    let decks = use_context::<OpenDecks>().zip(use_context::<DeckCode>());
    if let Some((_, code)) = decks {
        code.load();
    }
    move || match decks {
        Some((decks, code)) => match code.get() {
            Code::Ready((view, cards)) => view(&decks.open(&id.read()), cards),
            Code::Loading => view! {
                <ScreenHeader title="Deck" parent="/"/>
                <div class="content">
                    <Loading/>
                </div>
            }
            .into_any(),
            Code::Missing(error) => {
                // Sem este código nenhum deck se abriu: só a lista pode estar gravando.
                let list = expect_context::<DeckList>();
                view! {
                    <ScreenHeader title="Deck" parent="/"/>
                    <div class="content">
                        <MissingCode
                            error
                            what="a tela do deck"
                            is_writing=Signal::derive(move || list.is_writing())
                            on_retry=move |()| code.load()
                        />
                    </div>
                }
                .into_any()
            }
        },
        None => view! {
            <ScreenHeader title="Deck" parent="/"/>
            <div class="content">
                <EmptyState title="Em construção" text="Os decks ainda não têm banco."/>
            </div>
        }
        .into_any(),
    }
}

/// Um pedaço do código não chegou.
#[component]
fn MissingCode(
    error: CodeError,
    /// O que não abriu.
    what: &'static str,
    /// Falta gravar algo? Recarregar agora o perderia.
    is_writing: Signal<bool>,
    #[prop(into)] on_retry: Callback<()>,
) -> impl IntoView {
    let access = expect_context::<Notices>().access;
    match error {
        CodeError::Outdated => {
            let wait = move || {
                is_writing
                    .get()
                    .then_some("Falta gravar uma mudança. Espere um instante para recarregar.")
            };
            let reload = || {
                let _ = window().location().reload();
            };
            view! {
                <ErrorState
                    title=format!("Recarregue para abrir {what}")
                    text=access.explain(&StoreError::OutdatedPage)
                />
                <Button disabled=is_writing on_click=reload>
                    "Recarregar"
                </Button>
                <p class="state-text" role="status">
                    {wait}
                </p>
            }
            .into_any()
        }
        CodeError::Unreached => view! {
            <ErrorState
                title=format!("Não consegui abrir {what}")
                text=access.advice.unreached
                on_retry
            />
        }
        .into_any(),
    }
}

/// Tudo daqui para baixo vai no pedaço do deck (`deck_code.rs`).
pub(crate) fn deck_view(deck: &OpenDeck, cards: Rc<dyn CardSearch>) -> AnyView {
    let deck = *deck;
    provide_context(Cards::new(cards));
    view! { <OpenedDeck deck/> }.into_any()
}

/// A janela de importar uma lista. O que vai dentro dela é outro pedaço, pedido na primeira
/// vez que ela abre. Se ele não chega, o deck continua aberto.
#[component]
fn ImportWindow(modal: Modal, deck: OpenDeck, done: RwSignal<String>) -> impl IntoView {
    let code = ListCode::new();
    let slots = ImportSlots {
        deck,
        modal,
        done,
        body: RwSignal::new(None),
    };
    Effect::new(move || {
        if modal.is_open() {
            untrack(|| code.load());
        }
    });
    let decks = expect_context::<OpenDecks>();
    let is_writing = Signal::derive(move || decks.is_writing());
    // O botão tocado some, e o foco iria com ele.
    let retry = move |()| {
        focus_on(".part-wait");
        code.load();
    };
    let wait = move || match code.get() {
        Code::Missing(error) => {
            view! { <MissingCode error what="a importação" is_writing on_retry=retry/> }.into_any()
        }
        _ => view! { <Loading/> }.into_any(),
    };
    let inside = move || match slots.body.get() {
        Some(body) => body.run(),
        None => view! {
            <div class="part-wait" tabindex="-1" autofocus>
                {wait}
            </div>
            <DialogNotices/>
            <div class="dialog-buttons">
                <Button kind=ButtonKind::Ghost on_click=move || modal.close()>
                    "Cancelar"
                </Button>
            </div>
        }
        .into_any(),
    };
    view! {
        <Dialog modal title="Importar lista" placement=Placement::Full>
            {inside}
        </Dialog>
        // As perguntas da importação, que vivem com a tela.
        {move || match code.get() {
            Code::Ready(view) => Some(view(&slots)),
            _ => None,
        }}
    }
}

#[component]
fn OpenedDeck(deck: OpenDeck) -> impl IntoView {
    deck.load();
    let screen = Screen::new(&deck);
    screen.picking.on_closed(move || screen.stop_picking(None));
    let name = Memo::new(move |_| {
        let summary = deck.summary();
        summary.map_or_else(|| "Deck".to_owned(), |deck| deck.name)
    });
    let sections = Memo::new(move |_| {
        let (filter, order) = (screen.filter.read(), screen.order.get());
        let use_identity = screen.use_identity();
        screen.with_cards(|cards| sections(cards, &filter, order, use_identity))
    });
    let order = Memo::new(move |_| {
        let sections = sections.read();
        let ids = sections.iter().flat_map(|section| &section.cards);
        ids.map(|id| id.0.clone()).collect::<Vec<_>>()
    });
    let viewer = Viewer::new(order, move |key| {
        screen.with_cards(|cards| {
            let card = cards.iter().find(|card| card.id.0 == key)?;
            let printing = card.printing.as_ref();
            Some(ViewedCard {
                name: card.name.clone(),
                printing: card.printing_id.clone(),
                has_back: printing.is_some_and(|printing| printing.has_back),
            })
        })
    });
    viewer.on_closed(|key| focus_row(&key));
    let shown = Memo::new(move |_| match deck.missing() {
        Some(missing) => Shown::Missing(missing),
        None if screen.with_cards(<[DeckCard]>::is_empty) => Shown::Empty,
        None if sections.read().is_empty() => Shown::NothingFound,
        None => Shown::Cards,
    });
    // Aberto pelo endereço, antes da leitura não se sabe nem o nome.
    let is_known = Memo::new(move |_| deck.summary().is_some());
    let is_read = Memo::new(move |_| !matches!(*shown.read(), Shown::Missing(_)));
    let has_cards = Memo::new(move |_| matches!(*shown.read(), Shown::NothingFound | Shown::Cards));

    // As seções já mostram quantas são; quem não as vê ouve o resultado do filtro.
    let found = Memo::new(move |_| {
        if !has_cards.get() || *screen.filter.read() == Filter::default() {
            return String::new();
        }
        match sections.read().iter().map(|section| section.copies).sum() {
            0 => "Nenhuma carta encontrada".to_owned(),
            1 => "1 carta encontrada".to_owned(),
            count => format!("{count} cartas encontradas"),
        }
    });

    // O que a lista colada deixou no deck.
    let imported = RwSignal::new(String::new());

    let list = move || match shown.get() {
        Shown::Missing(Missing::Loading) => view! { <Loading/> }.into_any(),
        Shown::Missing(Missing::Failed(error)) => view! { <ReadError deck error/> }.into_any(),
        Shown::Empty => view! {
            <EmptyState title="Grimório vazio" text="Toque no + para pôr a primeira carta."/>
        }
        .into_any(),
        Shown::NothingFound => view! {
            <EmptyState title="Nada encontrado" text="Nenhuma carta do deck passa pelos filtros."/>
            <Button
                kind=ButtonKind::Outline
                on_click=move || clear_filters(screen.filter)
            >
                "Limpar filtros"
            </Button>
        }
        .into_any(),
        Shown::Cards => view! { <CardList screen sections viewer/> }.into_any(),
    };

    view! {
        <ScreenHeader title=name parent="/">
            {move || {
                is_read
                    .get()
                    .then(|| {
                        let on_click = move || screen.deck_menu.open();
                        view! { <IconButton icon=icons::DOTS label="Menu do deck" on_click/> }
                    })
            }}
        </ScreenHeader>
        // Fica embaixo na tela, e antes das cartas para quem anda pelo teclado.
        {move || screen.picked.read().is_some().then(|| view! { <PickBar screen/> })}
        <div class="content deck-layout">
            <div class="deck-panel">
                {move || is_known.get().then(|| view! { <Hero deck/> })}
                {move || has_cards.get().then(|| view! { <Numbers screen/> <Filters screen/> })}
            </div>
            <div class="deck-cards" on:keydown=move |event| step_rows(&event)>
                <p class="deck-hint deck-done" role="status">
                    {imported}
                </p>
                {list}
            </div>
        </div>
        {move || {
            (is_read.get() && screen.picked.read().is_none())
                .then(|| {
                    view! {
                        <button
                            type="button"
                            class="fab"
                            aria-label="Adicionar carta"
                            on:click=move |_| screen.add.open()
                        >
                            <Icon path=icons::PLUS/>
                        </button>
                    }
                })
        }}
        <AddCard modal=screen.add add=move |card| deck.add_card(card)/>
        <ImportWindow modal=screen.import deck done=imported/>
        <DeckDialogs screen name/>
        <CardDialogs screen/>
        <CardViewer viewer/>
        <p class="unseen" role="status">
            {screen.said}
        </p>
        <p class="unseen found" role="status">
            {found}
        </p>
    }
}

#[component]
fn ReadError(deck: OpenDeck, error: StoreError) -> impl IntoView {
    let access = expect_context::<Notices>().access;
    let title = "Não consegui ler o deck";
    let text = access.explain(&error);
    if can_retry(&error) {
        let on_retry = move |()| {
            access.revive();
            deck.load();
        };
        view! { <ErrorState title text on_retry/> }.into_any()
    } else {
        view! { <ErrorState title text/> }.into_any()
    }
}

/// A arte da capa, com o nome, o formato, as cores e a contagem.
#[component]
fn Hero(deck: OpenDeck) -> impl IntoView {
    let summary = Memo::new(move |_| deck.summary());
    let art = Memo::new(move |_| {
        let deck = summary.get()?;
        card_image(&deck.cover.or(deck.commander)?, ART, false)
    });
    // Enquanto grava, a contagem é a da tela, e não a que o banco disse por último.
    let count = move || {
        let read = deck.known().with(|deck| {
            let cards = &deck.as_ref()?.cards;
            Some(cards.iter().map(|card| u64::from(card.quantity)).sum())
        });
        read.or_else(|| Some(summary.read().as_ref()?.card_count))
            .map(copies)
    };
    let info = move || {
        let deck = summary.get()?;
        Some(view! {
            <p class="deck-name">{deck.name}</p>
            <div class="deck-numbers">
                {deck.format.map(|label| view! { <Badge label/> })}
                {deck.is_virtual.then(|| view! { <Badge label="Virtual"/> })}
                <ColorPips colors=deck.colors/> <span class="deck-count">{count}</span>
            </div>
        })
    };
    view! {
        <div class="hero" aria-busy=move || deck.is_writing().to_string()>
            {move || {
                art.get().map(|src| view! { <img class="hero-art" src=src alt="" decoding="async"/> })
            }}
            <div class="deck-info">{info}</div>
            {move || deck.is_writing().then(|| view! { <span class="deck-note">"Gravando…"</span> })}
        </div>
    }
}

/// Terrenos, custo médio e a curva. Tocar numa coluna filtra por ela.
#[component]
fn Numbers(screen: Screen) -> impl IntoView {
    let stats = screen.stats;
    let line = move || {
        let DeckStats {
            lands,
            back_lands,
            average_mana_value,
            ..
        } = stats.get();
        let average = average_mana_value.map(|value| decimal(value, 2));
        // Contam como a carta da frente, e são uma saída a mais para quem precisa de terreno.
        let back = (back_lands > 0).then(|| format!(", mais {back_lands} no verso"));
        view! {
            <p class="deck-stats">
                <span>"Terrenos " <strong>{lands}</strong> {back}</span>
                {average
                    .map(|average| view! { <span>"Custo médio " <strong>{average}</strong></span> })}
            </p>
        }
    };
    let curve = move || {
        let curve = &stats.read().curve;
        let columns = curve.columns();
        let highest = columns.iter().map(|column| column.copies).max();
        let highest = highest.unwrap_or(1).max(1);
        let bar = |column: CurveColumn| {
            let CurveColumn {
                mana_value,
                copies: count,
                is_last,
            } = column;
            let filter = screen.filter;
            let is_on = Signal::derive(move || filter.read().columns.contains(&mana_value));
            let toggle = move |()| filter.update(|filter| flip(&mut filter.columns, mana_value));
            let height = format!("calc(48px * {count} / {highest})");
            let label = if is_last {
                format!("{mana_value}+")
            } else {
                mana_value.to_string()
            };
            let spoken = format!("Custo {label}: {}", copies(count));
            let content = view! {
                <span>{count}</span>
                <span class="curve-bar" style:height=height></span>
                <span>{label}</span>
            };
            mark_button(
                "curve-column",
                Some(spoken),
                Some(is_on),
                Callback::new(toggle),
                content.into_any(),
            )
        };
        let bars = columns.into_iter().map(bar).collect_view();
        let left_out = curve.left_out;
        view! {
            <div class="curve" role="group" aria-label="Curva de mana">
                {bars}
            </div>
            {(left_out > 0)
                .then(|| {
                    view! { <p class="deck-hint">{copies(left_out)} " sem dados, fora da curva"</p> }
                })}
        }
    };
    view! {
        {line}
        {curve}
    }
}

/// Um botão que marca ou desmarca algo. Função comum, e não um botão escrito em cada
/// lugar: cada um que o Leptos monta pesa alguns KB no pacote.
fn mark_button(
    class: &'static str,
    spoken: Option<String>,
    is_on: Option<Signal<bool>>,
    run: Callback<()>,
    content: AnyView,
) -> impl IntoView {
    view! {
        <button
            type="button"
            class=class
            aria-label=spoken
            aria-pressed=move || is_on.map(|is_on| is_on.get().to_string())
            on:click=move |_| run.run(())
        >
            {content}
        </button>
    }
}

/// Põe se não estava, tira se estava.
fn flip<T: PartialEq>(items: &mut Vec<T>, item: T) {
    let before = items.len();
    items.retain(|other| *other != item);
    if items.len() == before {
        items.push(item);
    }
}

fn mode_label(mode: ColorMode) -> &'static str {
    match mode {
        ColorMode::Subset => "Só estas cores",
        ColorMode::Exact => "Exatamente estas",
        ColorMode::Contains => "Com todas estas",
    }
}

fn next_mode(mode: ColorMode) -> ColorMode {
    match mode {
        ColorMode::Subset => ColorMode::Exact,
        ColorMode::Exact => ColorMode::Contains,
        ColorMode::Contains => ColorMode::Subset,
    }
}

/// A busca, a contagem por tipo e as cores. No celular, os dois últimos abrem num
/// botão.
#[component]
fn Filters(screen: Screen) -> impl IntoView {
    let filter = screen.filter;
    let is_open = RwSignal::new(false);
    let has_proxies =
        Memo::new(move |_| screen.with_cards(|cards| cards.iter().any(|card| card.proxy)));
    let types = Memo::new(move |_| screen.stats.read().types.clone());
    // O que muda no filtro quando se toca no botão.
    let change = move |change: fn(&mut Filter)| Callback::new(move |()| filter.update(change));
    let type_chip = move |(group, count): (TypeGroup, u64)| {
        let is_on = Signal::derive(move || filter.read().types.contains(&group));
        let toggle = move |()| filter.update(|filter| flip(&mut filter.types, group));
        let content = view! { {group.label()} " " <strong>{count}</strong> };
        mark_button(
            "chip",
            None,
            Some(is_on),
            Callback::new(toggle),
            content.into_any(),
        )
    };
    // `None` é o incolor.
    let color_button = move |color: Option<Color>| {
        let is_on = Signal::derive(move || {
            let colors = &filter.read().colors;
            color.map_or(colors.colorless, |color| colors.colors.contains(&color))
        });
        let toggle = move |()| {
            filter.update(|filter| match color {
                Some(color) => flip(&mut filter.colors.colors, color),
                None => filter.colors.colorless = !filter.colors.colorless,
            });
        };
        let pip = color.map_or("pip c", pip_class);
        mark_button(
            "color-button",
            Some(color.map_or("incolor", color_name).to_owned()),
            Some(is_on),
            Callback::new(toggle),
            view! { <span class=pip></span> }.into_any(),
        )
    };
    let proxy_button = move || {
        (has_proxies.get() || filter.read().only_proxy).then(|| {
            mark_button(
                "icon-button filter-button",
                Some("Só proxies".to_owned()),
                Some(Signal::derive(move || filter.read().only_proxy)),
                change(|filter| filter.only_proxy = !filter.only_proxy),
                view! { <Icon path=icons::PROXY/> }.into_any(),
            )
        })
    };
    let mode_button = mark_button(
        "chip",
        None,
        None,
        change(|filter| filter.color_mode = next_mode(filter.color_mode)),
        (move || mode_label(filter.read().color_mode)).into_any(),
    );
    let clear_button = move || {
        (*filter.read() != Filter::default()).then(|| {
            let clear = Callback::new(move |()| clear_filters(filter));
            mark_button("chip", None, None, clear, "Limpar filtros".into_any())
        })
    };
    view! {
        <div class="search-row" role="group" aria-label="Busca e filtros" tabindex="-1">
            <input
                class="field"
                type="search"
                placeholder="Buscar no deck"
                aria-label="Buscar no deck"
                autocomplete="off"
                prop:value=move || filter.read().search.clone()
                on:input:target=move |event| {
                    filter.update(|filter| filter.search = event.target().value());
                }
            />
            {proxy_button}
            <button
                type="button"
                class="icon-button filter-button more-filters"
                class:marked=move || filter.read().has_marks()
                aria-label="Filtros"
                aria-expanded=move || is_open.get().to_string()
                on:click=move |_| is_open.update(|is_open| *is_open = !*is_open)
            >
                <Icon path=icons::TUNE/>
            </button>
        </div>
        <div class="filters" class:open=is_open>
            <div class="chips" role="group" aria-label="Tipos">
                {move || types.get().into_iter().map(type_chip).collect_view()}
            </div>
            <div class="chips" role="group" aria-label="Cores">
                {Color::ALL.map(|color| color_button(Some(color))).collect_view()}
                {color_button(None)} {mode_button}
            </div>
            {clear_button}
        </div>
    }
}

/// A linha de baixo ou a de cima, também na seção ao lado.
fn next_row(row: &web_sys::Element, is_down: bool) -> Option<web_sys::Element> {
    let beside = |element: &web_sys::Element| {
        if is_down {
            element.next_element_sibling()
        } else {
            element.previous_element_sibling()
        }
    };
    beside(row).or_else(|| {
        let section = beside(&row.closest("section").ok()??)?;
        let edge = if is_down {
            ".card-row"
        } else {
            ".card-row:last-child"
        };
        section.query_selector(edge).ok()?
    })
}

/// O botão que abre a carta da linha. A que ainda não existe no banco o tem desligado.
fn open_button(row: &web_sys::Element) -> Option<web_sys::Element> {
    row.query_selector(".card-open:enabled").ok()?
}

/// O botão da primeira linha que se abre, daqui para baixo ou para cima.
fn next_button(row: &web_sys::Element, is_down: bool) -> Option<web_sys::Element> {
    let mut rows = std::iter::successors(next_row(row, is_down), |row| next_row(row, is_down));
    rows.find_map(|row| open_button(&row))
}

/// Leva o foco à linha da carta. Se ela não o aceita, à vizinha; se saiu do deck, ao menu.
fn focus_row(key: &str) {
    let row = document().query_selector(&format!("[data-key=\"{key}\"]"));
    let button = row.ok().flatten().and_then(|row| {
        let near = || next_button(&row, true).or_else(|| next_button(&row, false));
        open_button(&row).or_else(near)
    });
    match button.and_then(|button| button.dyn_into::<web_sys::HtmlElement>().ok()) {
        Some(button) => {
            let _ = button.focus();
        }
        None => focus_on(".screen-header .icon-button:last-child"),
    }
}

/// As setas para cima e para baixo passam o foco de carta em carta.
fn step_rows(event: &ev::KeyboardEvent) {
    let is_down = match &*event.key() {
        "ArrowDown" => true,
        "ArrowUp" => false,
        _ => return,
    };
    if event.ctrl_key() || event.alt_key() || event.meta_key() || event.shift_key() {
        return;
    }
    let target = event.target().and_then(|target| target.dyn_into().ok());
    let row = target.and_then(|target: web_sys::Element| target.closest(".card-row").ok()?);
    let Some(row) = row else {
        return;
    };
    // Na ponta a tela não rola: o foco sairia de vista.
    event.prevent_default();
    let button = next_button(&row, is_down);
    if let Some(button) = button.and_then(|b| b.dyn_into::<web_sys::HtmlElement>().ok()) {
        let _ = button.focus();
    }
}

#[component]
fn CardList(screen: Screen, sections: Memo<Vec<Section>>, viewer: Viewer) -> impl IntoView {
    let titles = move || {
        let sections = sections.read();
        sections
            .iter()
            .map(|section| section.title)
            .collect::<Vec<_>>()
    };
    let section = move |title: &'static str| {
        let section = Memo::new(move |_| {
            let sections = sections.read();
            sections
                .iter()
                .find(|section| section.title == title)
                .cloned()
        });
        let count = move || section.read().as_ref().map(|section| section.copies);
        let ids = move || section.get().map_or_default(|section| section.cards);
        view! {
            <section>
                <h2 class="rule">
                    <span class="rule-label">{title} " · " {count}</span>
                </h2>
                <ul class="card-list">
                    <For
                        each=ids
                        key=|id| id.0.clone()
                        children=move |id| view! { <CardRow screen viewer id/> }
                    />
                </ul>
            </section>
        }
    };
    view! { <For each=titles key=|title| *title children=section/> }
}

#[component]
fn CardRow(screen: Screen, viewer: Viewer, id: DeckCardId) -> impl IntoView {
    let id = StoredValue::new(id);
    let at = StoredValue::new(0);
    // Só esta carta: uma mudança em outra não refaz esta. Na saída, vale a última.
    let card = Memo::new(move |old: Option<&Option<DeckCard>>| {
        let card = id.with_value(|id| screen.deck.card(id, at));
        card.or_else(|| old.cloned().flatten())
    });
    let is_picking = Memo::new(move |_| screen.picked.read().is_some());
    let is_picked = Memo::new(move |_| {
        let picked = screen.picked.read();
        id.with_value(|id| picked.as_ref().is_some_and(|picked| picked.contains(id)))
    });
    let is_saving = Memo::new(move |_| id.with_value(|id| screen.deck.is_saving(id)));
    // Ainda não existe no banco: não se mexe nela.
    let is_new = id.with_value(OpenDeck::is_new);
    let name = move || {
        card.read()
            .as_ref()
            .map_or_default(|card| card.name.clone())
    };
    let image =
        Memo::new(move |_| card_image(card.read().as_ref()?.printing_id.as_ref()?, SMALL, false));
    let quantity = Memo::new(move |_| card.read().as_ref().map_or(0, |card| card.quantity));

    let thumb = move || {
        match image.get() {
        Some(src) => view! {
            <img class="card-thumb" src=src alt="" loading="lazy" decoding="async" draggable="false"/>
        }
        .into_any(),
        None => view! { <span class="card-thumb empty" aria-hidden="true">"✦"</span> }.into_any(),
    }
    };
    let meta = move || {
        let card = card.get()?;
        let colors = colors(&card, screen.use_identity()).to_vec();
        let set = card.printing.as_ref();
        let set = set.map(|printing| printing.set_code.to_uppercase());
        let finish = match card.finish {
            CardFinish::Nonfoil => None,
            CardFinish::Foil => Some("Foil"),
            CardFinish::Etched => Some("Etched"),
        };
        Some(view! {
            <ColorPips colors/>
            {set.map(|set| view! { <span>{set}</span> })}
            {card.printing.is_none().then(|| view! { <span class="card-pending">"Pendente"</span> })}
            {finish.map(|finish| view! { <span class="card-finish">{finish}</span> })}
            {card.proxy.then(|| view! { <span class="card-proxy">"Proxy"</span> })}
        })
    };
    let open = move |_| {
        let id = id.get_value();
        if is_picking.get_untracked() {
            screen.toggle(&id);
        } else if image.read_untracked().is_some() {
            viewer.open(id.0);
        } else {
            screen.open(screen.card_menu, vec![id]);
        }
    };
    let buttons = move || {
        let count = quantity.get();
        if is_picking.get() || is_new {
            return view! { <span class="card-quantity">{count}</span> }.into_any();
        }
        let change = move |_| screen.open(screen.quantity, vec![id.get_value()]);
        let menu = move |_| screen.open(screen.card_menu, vec![id.get_value()]);
        view! {
            {(count > 1)
                .then(|| {
                    view! {
                        <button
                            type="button"
                            class="card-quantity"
                            aria-label=move || format!("Quantidade de {}: {count}", name())
                            on:click=change
                        >
                            {count}
                        </button>
                    }
                })}
            <button
                type="button"
                class="icon-button card-menu"
                aria-label=move || format!("Menu de {}", name())
                on:click=menu
            >
                <Icon path=icons::DOTS/>
            </button>
        }
        .into_any()
    };
    let mark = move || {
        is_picking.get().then(|| {
            let icon = if is_picked.get() {
                icons::CHECK_CIRCLE
            } else {
                icons::CIRCLE
            };
            view! { <Icon path=icon/> }
        })
    };
    view! {
        <li
            class="card-row"
            class:picked=is_picked
            data-key=id.get_value().0
            aria-busy=move || is_saving.get().to_string()
        >
            <button
                type="button"
                class="card-open"
                disabled=is_new
                aria-pressed=move || is_picking.get().then(|| is_picked.get().to_string())
                on:click=open
            >
                {mark}
                {thumb}
                <span class="card-text">
                    <span class="card-name">{name}</span>
                    <span class="card-meta">
                        {meta}
                        {move || {
                            is_saving
                                .get()
                                .then(|| {
                                    let text = if id
                                        .with_value(|id| screen.deck.is_doubtful(id))
                                    {
                                        "Conferindo…"
                                    } else {
                                        "Gravando…"
                                    };
                                    view! { <span class="card-note">{text}</span> }
                                })
                        }}
                    </span>
                </span>
            </button>
            {buttons}
        </li>
    }
}

/// A barra do modo de seleção.
#[component]
fn PickBar(screen: Screen) -> impl IntoView {
    let count = Memo::new(move |_| screen.picked_cards().len());
    let label = move || match count.get() {
        1 => "1 selecionada".to_owned(),
        count => format!("{count} selecionadas"),
    };
    let access = expect_context::<Notices>().access;
    // O Esc de uma janela é dela, e o de um campo limpa o texto. Segurar a tecla fecha a
    // janela e continua chegando aqui: a repetição não conta. Com a tela coberta pelo
    // aviso de outra aba, a seleção de baixo fica como está.
    let listener = window_event_listener(ev::keydown, move |event| {
        let active = document().active_element();
        let is_typing = active.is_some_and(|active| active.tag_name() == "INPUT");
        let is_covered = untrack(|| access.is_in_other_tab());
        let is_ours = !event.repeat() && !is_typing && !is_covered && !Modal::any_open();
        if event.key() == "Escape" && is_ours {
            screen.picking.close();
        }
    });
    on_cleanup(move || listener.remove());
    let act = move || {
        let cards = untrack(|| screen.picked_cards());
        screen.open(screen.card_menu, cards);
    };
    view! {
        <div class="pick-bar" role="toolbar" aria-label="Seleção">
            <Button kind=ButtonKind::Ghost on_click=move || screen.picking.close()>
                "Cancelar"
            </Button>
            <span role="status">{label}</span>
            <Button
                kind=ButtonKind::Outline
                disabled=Signal::derive(move || count.get() == 0)
                on_click=act
            >
                "Ações"
            </Button>
        </div>
    }
}

fn action(
    label: impl Into<String>,
    icon: &'static str,
    run: impl Fn() + Send + Sync + 'static,
) -> Action {
    Action {
        label: label.into(),
        icon: Some(icon),
        destructive: false,
        run: Callback::new(move |()| run()),
    }
}

/// O menu do deck, o da ordem e a pergunta antes de esvaziar.
#[component]
fn DeckDialogs(screen: Screen, name: Memo<String>) -> impl IntoView {
    let deck = screen.deck;
    let actions = move || {
        let is_virtual = deck.summary().is_some_and(|deck| deck.is_virtual);
        let label = if is_virtual {
            "Tirar a marca de virtual"
        } else {
            "Marcar como virtual"
        };
        let import = action("Importar lista", icons::TRAY_DOWN, move || {
            screen.import.open();
        });
        let toggle = action(label, icons::GHOST, move || deck.set_virtual(!is_virtual));
        if screen.with_cards(<[DeckCard]>::is_empty) {
            return vec![import, toggle];
        }
        vec![
            action("Selecionar várias", icons::SELECT_ALL, move || {
                screen.start_picking();
            }),
            action("Ordenar", icons::SORT, move || screen.sort_menu.open()),
            import,
            toggle,
            Action {
                destructive: true,
                ..action("Esvaziar deck", icons::TRASH, move || screen.clear.open())
            },
        ]
    };
    let orders = move || {
        let order = screen.order.get();
        let by_type = if order.by_type {
            "Separar por tipo: sim"
        } else {
            "Separar por tipo: não"
        };
        let mut actions = vec![action(by_type, icons::VIEW_GRID, move || {
            screen.order.update(|order| order.by_type = !order.by_type);
        })];
        actions.extend(SortMode::ALL.map(|sort| {
            let icon = if sort == order.sort {
                icons::CHECK_CIRCLE
            } else {
                icons::CIRCLE
            };
            action(sort.title(), icon, move || {
                screen.order.update(|order| order.sort = sort);
            })
        }));
        actions
    };
    let message = move || {
        format!(
            "Remover todas as cartas de \"{}\"? O deck continua existindo. Não dá para desfazer.",
            name.get()
        )
    };
    let clear = move |()| {
        deck.clear();
        screen.done("O deck ficou vazio".to_owned(), None);
    };
    view! {
        <ActionMenu modal=screen.deck_menu title=name actions=Signal::derive(actions)/>
        <ActionMenu modal=screen.sort_menu title="Ordenar" actions=Signal::derive(orders)/>
        <ConfirmDialog
            modal=screen.clear
            title="Esvaziar deck"
            message=Signal::derive(message)
            confirm_label="Esvaziar"
            destructive=true
            on_confirm=clear
        />
    }
}

/// O que se pode fazer com as cartas escolhidas.
fn card_actions(screen: &Screen) -> Vec<Action> {
    let screen = *screen;
    let deck = screen.deck;
    let cards = screen.target_cards();
    if cards.is_empty() {
        return Vec::new();
    }
    let ids: Vec<DeckCardId> = cards.iter().map(|card| card.id.clone()).collect();
    let mut actions = Vec::new();
    if cards.len() == 1 {
        actions.push(action("Mudar quantidade", icons::NUMERIC, move || {
            screen.quantity.open();
        }));
    }
    for zone in ZONES {
        if cards.iter().all(|card| card.zone == zone) {
            continue;
        }
        let (ids, what) = (ids.clone(), describe(&cards));
        let label = zone_label(zone);
        actions.push(action(
            format!("Mover para {label}"),
            zone_icon(zone),
            move || {
                deck.move_cards(ids.clone(), zone);
                let moved = Some(ids.clone()).filter(|ids| ids.len() == 1);
                let moved = moved.and_then(|mut ids| ids.pop());
                screen.done(format!("{what}: {label}"), moved);
            },
        ));
    }
    for (proxy, label) in [(true, "Marcar como proxy"), (false, "Desmarcar proxy")] {
        if cards.iter().any(|card| card.proxy != proxy) {
            let (ids, what) = (ids.clone(), describe(&cards));
            let state = if proxy { "é proxy" } else { "não é proxy" };
            actions.push(action(label, icons::PROXY, move || {
                deck.set_proxy(ids.clone(), proxy);
                let moved = ids.first().filter(|_| ids.len() == 1).cloned();
                screen.done(format!("{what}: {state}"), moved);
            }));
        }
    }
    if let [card] = &*cards
        && let Some(printing) = card.printing_id.clone()
    {
        let cover = deck.summary().and_then(|deck| deck.cover);
        let is_cover = cover.as_ref() == Some(&printing);
        let label = if is_cover {
            "Tirar da capa"
        } else {
            "Usar como capa"
        };
        actions.push(action(label, icons::IMAGE, move || {
            deck.set_cover((!is_cover).then(|| printing.clone()));
        }));
    }
    actions.push(Action {
        destructive: true,
        ..action("Remover do deck", icons::TRASH, move || {
            screen.remove.open();
        })
    });
    actions
}

fn zone_icon(zone: CardZone) -> &'static str {
    match zone {
        CardZone::Commander => icons::CROWN,
        CardZone::Main => icons::CARDS,
        CardZone::Companion => icons::PAW,
        CardZone::Side => icons::SWAP,
        CardZone::Maybe => icons::HELP,
    }
}

/// As janelas sobre as cartas escolhidas.
#[component]
fn CardDialogs(screen: Screen) -> impl IntoView {
    // Enquanto a janela fecha, a carta pode já ter saído.
    let title = Memo::new(move |old: Option<&String>| {
        let cards = screen.target_cards();
        match old {
            Some(old) if cards.is_empty() => old.clone(),
            _ => describe(&cards),
        }
    });
    let remove = move |()| {
        let cards = untrack(|| screen.target_cards());
        let what = describe(&cards);
        screen
            .deck
            .remove(cards.into_iter().map(|card| card.id).collect());
        screen.done(format!("{what}: fora do deck"), None);
    };
    view! {
        <ActionMenu
            modal=screen.card_menu
            title
            actions=Signal::derive(move || card_actions(&screen))
        />
        <Dialog modal=screen.quantity title=Signal::derive(move || format!("Quantidade de {}", title.get()))>
            <QuantityForm screen/>
        </Dialog>
        <ConfirmDialog
            modal=screen.remove
            title="Remover do deck"
            message=Signal::derive(move || {
                format!("Remover {} do deck? A coleção não muda.", title.get())
            })
            confirm_label="Remover"
            destructive=true
            on_confirm=remove
        />
    }
}

#[component]
fn QuantityForm(screen: Screen) -> impl IntoView {
    let card = untrack(|| screen.target_cards()).into_iter().next();
    let before = card.as_ref().map_or(0, |card| card.quantity);
    let value = RwSignal::new(before.to_string());
    let typed = move || typed_quantity(&value.read());
    let submit = move |event: ev::SubmitEvent| {
        event.prevent_default();
        let (Some(quantity), Some(card)) = (untrack(typed), card.clone()) else {
            return;
        };
        screen.quantity.close_then(move || {
            if quantity != before {
                let text = format!("{}: {}", card.name, copies(quantity.into()));
                screen
                    .deck
                    .set_quantity(card.id.clone(), quantity, quantity > before);
                screen.done(text, Some(card.id));
            }
        });
    };
    view! {
        <form on:submit=submit>
            <Stepper value before autofocus=true/>
            <p class="deck-hint">"Com zero, a carta sai do deck."</p>
            <div class="dialog-buttons">
                <Button kind=ButtonKind::Ghost on_click=move || screen.quantity.close()>
                    "Cancelar"
                </Button>
                <button type="submit" class="button primary" disabled=move || typed().is_none()>
                    "Salvar"
                </button>
            </div>
        </form>
    }
}
