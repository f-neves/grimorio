//! A tela Decks: a grade, o menu de cada deck e as janelas que ele abre.

#![expect(unreachable_pub, reason = "a macro component troca pub(crate) por pub")]

use grimorio_core::{
    card_meta::Color,
    decks::{DeckId, DeckSummary, OverLimit},
    storage::StoreError,
};
use leptos::{html, prelude::*};
use leptos_router::NavigateOptions;

use crate::{
    deck_list::DeckList,
    dialogs::{Action, ActionMenu, ConfirmDialog, Dialog, Placement, PromptDialog},
    failure::{can_retry, explain},
    icons,
    modal::{Modal, navigate},
    parts::{Badge, Button, EmptyState, ErrorState, Icon, Loading, OrnamentRule},
    shell::{ScreenHeader, Tabs},
    sortable::{SortableGrid, Sorter},
};

/// Os formatos oferecidos. Qualquer outro se escreve em "Outro".
const FORMATS: [&str; 11] = [
    "Commander",
    "Standard",
    "Pioneer",
    "Modern",
    "Legacy",
    "Vintage",
    "Pauper",
    "Brawl",
    "Historic",
    "Limited",
    "Casual",
];

/// O que a grade mostra.
#[derive(Clone, PartialEq)]
enum Shown {
    Loading,
    Failed(StoreError),
    Empty,
    Decks,
}

#[component]
pub(crate) fn Decks() -> impl IntoView {
    view! {
        <ScreenHeader title="Decks"/>
        <Tabs/>
        <div class="content">
            {match use_context::<DeckList>() {
                Some(list) => view! { <DeckGrid list/> }.into_any(),
                None => {
                    view! {
                        <EmptyState title="Em construção" text="Os decks ainda não têm banco."/>
                    }
                        .into_any()
                }
            }}
        </div>
    }
}

#[component]
fn DeckGrid(list: DeckList) -> impl IntoView {
    list.load();
    let state = list.state();
    let shown = Memo::new(move |_| match &*state.read() {
        None => Shown::Loading,
        Some(Err(error)) => Shown::Failed(error.clone()),
        Some(Ok(decks)) if decks.is_empty() => Shown::Empty,
        Some(Ok(_)) => Shown::Decks,
    });

    let menu = DeckMenu::new();
    let create = Modal::new();
    let add_button = NodeRef::<html::Button>::new();
    let created = Callback::new(|deck: DeckSummary| {
        // Quem já foi para outra tela não é puxado de volta.
        if window().location().pathname().as_deref() == Ok("/") {
            navigate(&deck_href(&deck.id), NavigateOptions::default());
        }
    });
    let deleted = Callback::new(move |()| {
        if let Some(button) = add_button.get_untracked() {
            let _ = button.focus();
        }
    });
    let sorter = Sorter::new(move |(id, to)| list.move_to(&DeckId(id), to));

    let grid = move || match shown.get() {
        Shown::Loading => view! { <Loading/> }.into_any(),
        Shown::Failed(error) => view! { <ReadError list error/> }.into_any(),
        Shown::Empty => view! {
            <EmptyState title="Nenhum deck" text="Toque no + para criar o primeiro."/>
        }
        .into_any(),
        Shown::Decks => {
            let each = move || state.get().and_then(Result::ok).unwrap_or_default();
            view! {
                <SortableGrid sorter class="deck-grid">
                    <ForEnumerate
                        each
                        key=|deck| deck.id.0.clone()
                        children=move |index, deck| view! { <DeckTile list menu sorter index deck/> }
                    />
                </SortableGrid>
            }
            .into_any()
        }
    };
    let can_create = move || matches!(shown.get(), Shown::Empty | Shown::Decks);

    view! {
        {grid}
        {move || {
            can_create()
                .then(|| {
                    view! {
                        <button
                            node_ref=add_button
                            type="button"
                            class="fab"
                            aria-label="Novo deck"
                            on:click=move |_| create.open()
                        >
                            <Icon path=icons::PLUS/>
                        </button>
                    }
                })
        }}
        <PromptDialog
            modal=create
            title="Novo deck"
            placeholder="Nome do deck"
            confirm_label="Criar"
            on_confirm=move |name| list.create(name, created)
        />
        <DeckDialogs list menu deleted/>
    }
}

/// A leitura falhou.
#[component]
fn ReadError(list: DeckList, error: StoreError) -> impl IntoView {
    let title = "Não consegui ler os decks";
    let text = explain(&error);
    if can_retry(&error) {
        view! { <ErrorState title text on_retry=move |()| list.load()/> }.into_any()
    } else {
        view! { <ErrorState title text/> }.into_any()
    }
}

fn deck_href(id: &DeckId) -> String {
    format!("/deck/{}", id.0)
}

/// O endereço da imagem de uma impressão, no Scryfall.
fn card_image(printing: &str) -> Option<String> {
    let (first, second) = (printing.get(0..1)?, printing.get(1..2)?);
    Some(format!(
        "https://cards.scryfall.io/normal/front/{first}/{second}/{printing}.jpg"
    ))
}

fn color_name(color: Color) -> &'static str {
    match color {
        Color::White => "branco",
        Color::Blue => "azul",
        Color::Black => "preto",
        Color::Red => "vermelho",
        Color::Green => "verde",
    }
}

#[component]
fn DeckTile(
    list: DeckList,
    menu: DeckMenu,
    sorter: Sorter,
    index: ReadSignal<usize>,
    deck: DeckSummary,
) -> impl IntoView {
    let id = deck.id.clone();
    // Só este deck: uma mudança em outro não refaz este.
    let deck = Memo::new(move |old: Option<&DeckSummary>| {
        let found = list.find(&deck.id).or_else(|| old.cloned());
        found.unwrap_or_else(|| deck.clone())
    });
    let broken = RwSignal::new(None::<String>);
    let image = Memo::new(move |_| {
        let deck = deck.read();
        let printing = deck.cover.as_deref().or(deck.commander.as_deref());
        printing.and_then(card_image)
    });
    let cover = move || match image
        .get()
        .filter(|image| broken.read().as_ref() != Some(image))
    {
        Some(image) => {
            let failed = image.clone();
            view! {
                <img
                    class="deck-cover"
                    src=image
                    alt=""
                    loading="lazy"
                    decoding="async"
                    draggable="false"
                    on:error=move |_| broken.set(Some(failed.clone()))
                />
            }
            .into_any()
        }
        None => view! { <span class="deck-cover empty" aria-hidden="true">"✦"</span> }.into_any(),
    };
    let info = move || {
        let deck = deck.get();
        let names: Vec<_> = deck.colors.iter().copied().map(color_name).collect();
        let pips = deck.colors.iter().map(|color| {
            view! { <span class=format!("pip {}", color.letter().to_ascii_lowercase())></span> }
        });
        let cards = if deck.card_count == 1 {
            "carta"
        } else {
            "cartas"
        };
        view! {
            <span class="deck-name">{deck.name}</span>
            {deck.format.map(|label| view! { <Badge label/> })}
            <span class="deck-numbers">
                {(!names.is_empty())
                    .then(|| {
                        view! {
                            <span class="pips" role="img" aria-label=names.join(", ")>
                                {pips.collect_view()}
                            </span>
                        }
                    })}
                {deck
                    .is_virtual
                    .then(|| {
                        view! {
                            <span class="deck-virtual" role="img" aria-label="Virtual" title="Virtual">
                                <Icon path=icons::GHOST/>
                            </span>
                        }
                    })} <span>{deck.card_count} " " {cards}</span>
            </span>
        }
    };
    let open_menu = {
        let id = id.clone();
        move |_| menu.open(id.clone())
    };
    view! {
        <li
            class="deck-tile"
            class:dragged=move || sorter.is_dragged(index.get())
            style:transform=move || sorter.transform(index.get())
            data-key=id.0.clone()
        >
            <a class="deck-link" href=deck_href(&id)>
                {cover}
                <span class="deck-info">{info}</span>
            </a>
            <button
                type="button"
                class="icon-button deck-menu"
                aria-label=move || format!("Menu de {}", deck.read().name)
                on:click=open_menu
            >
                <Icon path=icons::DOTS/>
            </button>
        </li>
    }
}

/// O deck cujo menu foi aberto, e as janelas dele.
#[derive(Clone, Copy)]
struct DeckMenu {
    deck: RwSignal<Option<DeckId>>,
    actions: Modal,
    rename: Modal,
    format: Modal,
    other_format: Modal,
    delete: Modal,
    over_limit: Modal,
}

impl DeckMenu {
    fn new() -> Self {
        Self {
            deck: RwSignal::new(None),
            actions: Modal::new(),
            rename: Modal::new(),
            format: Modal::new(),
            other_format: Modal::new(),
            delete: Modal::new(),
            over_limit: Modal::new(),
        }
    }

    fn open(self, id: DeckId) {
        self.deck.set(Some(id));
        self.actions.open();
    }
}

/// Devolve o foco ao botão do menu: mudar de lugar na página o tira.
fn focus_menu_of(id: DeckId) {
    request_animation_frame(move || {
        let selector = format!("[data-key=\"{}\"] .deck-menu", id.0);
        let button = document().query_selector(&selector).ok().flatten();
        if let Some(button) = button.and_then(|button| {
            use leptos::wasm_bindgen::JsCast;
            button.dyn_into::<leptos::web_sys::HtmlElement>().ok()
        }) {
            let _ = button.focus();
        }
    });
}

#[component]
fn DeckDialogs(list: DeckList, menu: DeckMenu, deleted: Callback<()>) -> impl IntoView {
    let deck = Memo::new(move |_| list.find(menu.deck.read().as_ref()?));
    let name = Signal::derive(move || deck.get().map_or_default(|deck| deck.name));
    let current = move || deck.get().and_then(|deck| deck.format);
    let over = RwSignal::new(Vec::<OverLimit>::new());

    let actions = Signal::derive(move || deck_actions(list, menu));
    let rename = move |name: String| {
        if let Some(deck) = deck.get_untracked().filter(|deck| deck.name != name) {
            list.rename(deck.id, name);
        }
    };
    let show_over = Callback::new(move |cards: Vec<OverLimit>| {
        if !cards.is_empty() {
            over.set(cards);
            menu.over_limit.open();
        }
    });
    let set_format = Callback::new(move |format: Option<String>| {
        if let Some(deck) = deck.get_untracked().filter(|deck| deck.format != format) {
            list.set_format(deck.id, format, show_over);
        }
    });
    let delete = move |()| {
        if let Some(id) = menu.deck.get_untracked() {
            list.delete(id, deleted);
        }
    };
    let over_rows = move || {
        let row = |card: OverLimit| {
            view! { <li>{card.name} ": " {card.copies} " de " {card.limit}</li> }
        };
        over.get().into_iter().map(row).collect_view()
    };

    view! {
        <ActionMenu modal=menu.actions title=name actions/>
        <PromptDialog
            modal=menu.rename
            title="Renomear deck"
            initial=name
            placeholder="Nome do deck"
            on_confirm=rename
        />
        <Dialog modal=menu.format title="Formato do deck" placement=Placement::Sheet>
            <OrnamentRule/>
            <FormatList menu current=Signal::derive(current) set_format/>
        </Dialog>
        <PromptDialog
            modal=menu.other_format
            title="Outro formato"
            initial=Signal::derive(move || {
                current().filter(|format| !is_listed(format)).unwrap_or_default()
            })
            placeholder="Ex.: Oathbreaker"
            on_confirm=move |format: String| set_format.run(Some(format))
        />
        <ConfirmDialog
            modal=menu.delete
            title="Excluir deck"
            message=Signal::derive(move || {
                format!("Excluir \"{}\"? As cartas do deck saem junto. A coleção não muda.", name.get())
            })
            confirm_label="Excluir"
            destructive=true
            on_confirm=delete
        />
        <Dialog modal=menu.over_limit title="Acima do limite do formato">
            <p class="dialog-message">"Nada foi cortado. Estas cartas têm mais cópias do que o formato aceita:"</p>
            <ul class="over-limit">{over_rows}</ul>
            <div class="dialog-buttons">
                <Button on_click=move || menu.over_limit.close()>"Entendi"</Button>
            </div>
        </Dialog>
    }
}

fn deck_actions(list: DeckList, menu: DeckMenu) -> Vec<Action> {
    let Some(id) = menu.deck.get() else {
        return Vec::new();
    };
    let (index, count) = list.state().with(|decks| {
        let decks = decks.iter().flatten().flatten();
        let index = decks.clone().position(|deck| deck.id == id);
        (index.unwrap_or_default(), decks.count())
    });
    let action = |label: &str, icon, run: Callback<()>| Action {
        label: label.to_owned(),
        icon: Some(icon),
        destructive: false,
        run,
    };
    let open = |modal: Modal| Callback::new(move |()| modal.open());
    let move_to = |to: usize| {
        let id = id.clone();
        Callback::new(move |()| {
            list.move_to(&id, to);
            focus_menu_of(id.clone());
        })
    };
    let mut actions = vec![
        action("Renomear", icons::PENCIL, open(menu.rename)),
        action("Definir formato", icons::CARDS_PLAYING, open(menu.format)),
    ];
    if index > 0 {
        let run = move_to(index - 1);
        actions.push(action("Mover para antes", icons::ARROW_LEFT, run));
    }
    if index + 1 < count {
        let run = move_to(index + 1);
        actions.push(action("Mover para depois", icons::ARROW_RIGHT, run));
    }
    actions.push(Action {
        destructive: true,
        ..action("Excluir deck", icons::TRASH, open(menu.delete))
    });
    actions
}

fn is_listed(format: &str) -> bool {
    FORMATS.contains(&format)
}

/// Nenhum, os formatos prontos e "Outro".
#[component]
fn FormatList(
    menu: DeckMenu,
    current: Signal<Option<String>>,
    set_format: Callback<Option<String>>,
) -> impl IntoView {
    let row = |label: String, checked: bool, run: Callback<()>| {
        let on_click = move |_| menu.format.close_then(move || run.run(()));
        view! {
            <button type="button" class="action" aria-pressed=checked.to_string() on:click=on_click>
                <span class="action-label">{label}</span>
                {checked.then(|| view! { <Icon path=icons::CHECK/> })}
            </button>
        }
    };
    let choose =
        move |format: Option<String>| Callback::new(move |()| set_format.run(format.clone()));
    let current = current.get();
    let format = current.as_deref();
    let other = format.filter(|format| !is_listed(format));
    let other_label = other.map_or("Outro…".to_owned(), |other| format!("Outro: {other}"));
    let listed = FORMATS.map(|name| {
        let run = choose(Some(name.to_owned()));
        row(name.to_owned(), format == Some(name), run)
    });
    view! {
        <div class="actions">
            {row("Nenhum".to_owned(), format.is_none(), choose(None))} {listed.collect_view()}
            {row(
                other_label,
                other.is_some(),
                Callback::new(move |()| menu.other_format.open()),
            )}
        </div>
    }
}

/// A tela de um deck, que ainda não foi feita.
#[component]
pub(crate) fn DeckScreen() -> impl IntoView {
    view! {
        <ScreenHeader title="Deck" parent="/"/>
        <div class="content">
            <EmptyState title="Em construção" text="As cartas do deck ainda não têm tela."/>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::card_image;

    #[test]
    fn image_address() {
        let address = card_image("824b2d73-2151-4e5e-9f05-8f63e2bdcaa9");
        let expected =
            "https://cards.scryfall.io/normal/front/8/2/824b2d73-2151-4e5e-9f05-8f63e2bdcaa9.jpg";
        assert_eq!(address.as_deref(), Some(expected));
        assert_eq!(card_image("8"), None);
        assert_eq!(card_image("çç"), None);
    }
}
