//! A tela Decks: a grade, o menu de cada deck e as janelas que ele abre.

#![expect(unreachable_pub, reason = "a macro component troca pub(crate) por pub")]

use grimorio_core::{
    card_meta::Color,
    decks::{DeckId, DeckSummary},
    storage::StoreError,
};
use leptos::{html, prelude::*, wasm_bindgen::JsCast, web_sys};
use leptos_router::NavigateOptions;

use crate::{
    Notices,
    access::Access,
    deck_list::DeckList,
    dialogs::{Action, ActionMenu, ConfirmDialog, Dialog, Placement, PromptDialog},
    failure::can_retry,
    icons,
    modal::{Modal, navigate},
    parts::{Badge, EmptyState, ErrorState, Icon, Loading, OrnamentRule},
    shell::{ScreenHeader, Tabs},
    sortable::{SortableGrid, Sorter},
    writes::Mark,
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
    let access = expect_context::<Notices>().access;
    let shown = Memo::new(move |_| match &*state.read() {
        None => Shown::Loading,
        // Quando abrir, a lista é lida de novo.
        Some(Err(_)) if access.is_coming() => Shown::Loading,
        Some(Err(error)) => Shown::Failed(error.clone()),
        Some(Ok(decks)) if decks.is_empty() => Shown::Empty,
        Some(Ok(_)) => Shown::Decks,
    });

    let menu = DeckMenu::new();
    let create = Modal::new();
    let add_button = NodeRef::<html::Button>::new();
    let said = menu.said;
    let sorter = Sorter::new(move |(id, to)| move_deck(list, said, &DeckId(id), to));
    let created = Callback::new(move |deck: DeckSummary| {
        // Quem já está fazendo outra coisa não é interrompido.
        let is_here = window().location().pathname().as_deref() == Ok("/");
        if is_here && !Modal::any_open() && !sorter.is_dragging() {
            navigate(&deck_href(&deck.id), NavigateOptions::default());
        }
    });
    let deleted = Callback::new(move |id: DeckId| {
        // O foco sai junto com o deck, a não ser que a pessoa já o tenha levado.
        if let Some(button) = add_button.get_untracked().filter(|_| has_focus(&id)) {
            let _ = button.focus();
        }
    });
    let keys = Memo::new(move |_| {
        let decks = state.read();
        let decks = decks.iter().flatten().flatten();
        decks.map(|deck| deck.id.0.clone()).collect::<Vec<_>>()
    });
    Effect::new(move || sorter.follow(&keys.read()));

    let grid = move || match shown.get() {
        Shown::Loading => view! { <Loading/> }.into_any(),
        Shown::Failed(error) => view! { <ReadError list access error/> }.into_any(),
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
    // Para as provas do CI (CONTRACTS.md).
    let state_name = move || match shown.get() {
        Shown::Loading => "loading",
        Shown::Failed(_) => "failed",
        Shown::Empty => "empty",
        Shown::Decks => "ready",
    };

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
                            data-new-deck=""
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
        <p class="unseen" role="status" data-decks=state_name>
            {said}
        </p>
    }
}

/// A leitura falhou.
#[component]
fn ReadError(list: DeckList, access: Access, error: StoreError) -> impl IntoView {
    let title = "Não consegui ler os decks";
    let text = access.explain(&error);
    if can_retry(&error) {
        let on_retry = move |()| {
            access.revive();
            list.load();
        };
        view! { <ErrorState title text on_retry/> }.into_any()
    } else {
        view! { <ErrorState title text/> }.into_any()
    }
}

/// O deck com o foco é este, ou nenhum?
fn has_focus(id: &DeckId) -> bool {
    let Some(active) = document().active_element() else {
        return true;
    };
    let tile = active.closest(&format!("[data-key=\"{}\"]", id.0));
    active.tag_name() == "BODY" || matches!(tile, Ok(Some(_)))
}

/// Muda o deck de lugar e diz onde ficou.
fn move_deck(list: DeckList, said: RwSignal<String>, id: &DeckId, to: usize) {
    if list.mark(id) == Some(Mark::Deleting) {
        return;
    }
    list.move_to(id, to);
    let count = list
        .state()
        .with_untracked(|decks| decks.iter().flatten().flatten().count());
    let name = untrack(|| list.find(id)).map_or_default(|deck| deck.name);
    said.set(format!("{name}: posição {} de {count}", to + 1));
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
    let mark = {
        let id = id.clone();
        Memo::new(move |_| list.mark(&id))
    };
    // Ainda não existe, ou está de saída: não abre nem muda.
    let is_fixed = move || matches!(mark.get(), Some(Mark::Creating | Mark::Deleting));
    let is_doubtful = {
        let id = id.clone();
        Memo::new(move |_| list.is_doubtful(&id))
    };
    let note = move || {
        let text = match mark.get()? {
            _ if is_doubtful.get() => "Conferindo…",
            Mark::Deleting => "Excluindo…",
            Mark::Creating | Mark::Saving => "Gravando…",
        };
        Some(view! { <span class="deck-note">{text}</span> })
    };
    let key = {
        let id = id.clone();
        // Sem chave não se arrasta.
        move || (mark.get() != Some(Mark::Creating)).then(|| id.0.clone())
    };
    let href = {
        let id = id.clone();
        move || (!is_fixed()).then(|| deck_href(&id))
    };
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
            <span class="deck-name" data-deck-name="">{deck.name}</span>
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
        move |_| {
            if !untrack(is_fixed) {
                menu.open(id.clone());
            }
        }
    };
    view! {
        <li
            class="deck-tile"
            class:dragged=move || sorter.is_dragged(index.get())
            style:transform=move || sorter.transform(index.get())
            data-key=key
            aria-busy=move || mark.get().is_some().to_string()
        >
            <a class="deck-link" href=href>
                {cover} {note}
                <span class="deck-info">{info}</span>
            </a>
            <button
                type="button"
                class="icon-button deck-menu"
                aria-label=move || format!("Menu de {}", deck.read().name)
                aria-disabled=move || is_fixed().to_string()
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
    /// O que o leitor de tela ouve quando um deck muda de lugar.
    said: RwSignal<String>,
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
            said: RwSignal::new(String::new()),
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
        let button = button.and_then(|button| button.dyn_into::<web_sys::HtmlElement>().ok());
        if let Some(button) = button {
            let _ = button.focus();
        }
    });
}

#[component]
fn DeckDialogs(list: DeckList, menu: DeckMenu, deleted: Callback<DeckId>) -> impl IntoView {
    // O deck pode sair da lista com a janela dele aberta: o que a pessoa pediu ainda vai
    // ao banco, que diz por que não deu.
    let deck = Memo::new(move |old: Option<&Option<DeckSummary>>| {
        let id = menu.deck.get()?;
        let last = || old?.clone().filter(|old| old.id == id);
        list.find(&id).or_else(last)
    });
    let name = Signal::derive(move || deck.get().map_or_default(|deck| deck.name));
    let current = move || deck.get().and_then(|deck| deck.format);

    let actions = Signal::derive(move || deck_actions(list, menu));
    let rename = move |name: String| {
        if let Some(deck) = deck.get_untracked().filter(|deck| deck.name != name) {
            list.rename(deck.id, name);
        }
    };
    let set_format = Callback::new(move |format: Option<String>| {
        if let Some(deck) = deck.get_untracked().filter(|deck| deck.format != format) {
            list.set_format(deck.id, format);
        }
    });
    let delete = move |()| {
        if let Some(id) = menu.deck.get_untracked() {
            list.delete(id, deleted);
        }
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
            move_deck(list, menu.said, &id, to);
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
