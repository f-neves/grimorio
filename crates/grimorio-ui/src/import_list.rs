//! Importar uma lista colada: ler, procurar as cartas, conferir linha a linha e gravar.
//!
//! O que se conferiu vive na tela do deck, e não na janela: fechá-la por qualquer
//! caminho, também o voltar do navegador, ainda deixa voltar à lista.

use grimorio_core::{
    deck_import::{ListWarning, ParsedEntry, WarningKind, parse_deck_list},
    decks::{NewDeckCard, NewPrinting},
    search::{Progress, Resolution, ResolvedEntry},
};
use leptos::{ev, html, prelude::*};

use crate::{
    DialogNotices,
    add_card::{Cards, ask, finish_label, focus_on, thumb},
    deck_view::zone_label,
    dialogs::{Dialog, Placement},
    list_check::{Line, Need, Totals, corrected, edition, exchange, plural},
    modal::Modal,
    open_deck::OpenDeck,
    parts::{Button, ButtonKind},
};

/// Linhas a perguntar. Com `at`, só elas, e as respostas vão para esses lugares.
#[derive(Clone, PartialEq)]
struct Job {
    entries: Vec<ParsedEntry>,
    at: Option<Vec<usize>>,
}

#[derive(Clone, Copy)]
struct Import {
    deck: OpenDeck,
    cards: Cards,
    modal: Modal,
    /// A pergunta antes de largar o que se conferiu.
    leaving: Modal,
    /// A pergunta antes de trocar as quantidades.
    replacing: Modal,
    text: RwSignal<String>,
    /// Nada para importar no que se colou.
    is_blank: RwSignal<bool>,
    job: RwSignal<Option<Job>>,
    progress: RwSignal<Progress>,
    /// Vazia antes de a busca responder.
    lines: RwSignal<Vec<Line>>,
    /// A ordem na tela: primeiro as que pedem algo. Não muda enquanto se corrige, para a
    /// linha não fugir de quem está nela.
    order: RwSignal<Vec<usize>>,
    warnings: RwSignal<Vec<ListWarning>>,
}

impl Import {
    fn is_checking(self) -> bool {
        !self.lines.read().is_empty()
    }

    fn is_searching(self) -> bool {
        self.job.read().is_some()
    }

    /// A linha está sendo procurada de novo?
    fn is_asked(self, at: usize) -> bool {
        let job = self.job.read();
        let places = job.as_ref().and_then(|job| job.at.as_ref());
        places.is_some_and(|places| places.contains(&at))
    }

    fn read_list(self) {
        let list = parse_deck_list(&self.text.read_untracked());
        self.is_blank.set(list.entries.is_empty());
        if !list.entries.is_empty() {
            self.warnings.set(list.warnings);
            self.search(list.entries, None);
        }
    }

    fn search(self, entries: Vec<ParsedEntry>, at: Option<Vec<usize>>) {
        self.progress.set(Progress {
            done: 0,
            total: entries.len(),
        });
        self.job.set(Some(Job { entries, at }));
    }

    /// Pergunta de novo só pelas que a rede não respondeu.
    fn search_unreached(self) {
        let (at, entries) = self.lines.with_untracked(|lines| {
            let lines = lines.iter().enumerate();
            let unreached = lines.filter(|(_, line)| line.need() == Need::Again);
            unreached.map(|(at, line)| (at, line.entry.clone())).unzip()
        });
        self.search(entries, Some(at));
    }

    fn place(self, at: Option<Vec<usize>>, found: Vec<ResolvedEntry>) {
        let found = found.into_iter().map(Line::from);
        if let Some(at) = at {
            self.lines.update(|lines| {
                for (at, line) in at.into_iter().zip(found) {
                    if let Some(old) = lines.get_mut(at) {
                        *old = line;
                    }
                }
            });
            return;
        }
        let lines: Vec<Line> = found.collect();
        let mut order: Vec<usize> = (0..lines.len()).collect();
        order
            .sort_by_key(|at| lines[*at].need() == Need::Nothing && lines[*at].notice().is_empty());
        self.order.set(order);
        self.lines.set(lines);
    }

    fn new_cards(self) -> Vec<NewDeckCard> {
        self.lines
            .with_untracked(|lines| lines.iter().filter_map(Line::card).collect())
    }

    fn forget(self) {
        self.job.set(None);
        self.lines.set(Vec::new());
        self.order.set(Vec::new());
        self.warnings.set(Vec::new());
    }

    /// Volta ao texto, sem perder o que se colou.
    fn rewrite(self) {
        self.forget();
    }

    /// Entrega as cartas à fila de gravações do deck. A falha tem o aviso dela, com o
    /// "Tentar de novo".
    fn save(self, write: fn(OpenDeck, Vec<NewDeckCard>)) {
        let cards = self.new_cards();
        self.forget();
        self.text.set(String::new());
        let deck = self.deck;
        self.modal.close_then(move || write(deck, cards));
    }
}

/// Quantas linhas da conferência entram na página a cada quadro.
const ROWS_PER_FRAME: usize = 40;

/// A janela de importar e as perguntas dela.
pub(crate) fn import_list(modal: Modal, deck: &OpenDeck) -> impl IntoView + use<> {
    let deck = *deck;
    view! { <ImportList modal deck/> }
}

#[component]
fn ImportList(modal: Modal, deck: OpenDeck) -> impl IntoView {
    let import = Import {
        deck,
        cards: expect_context::<Cards>(),
        modal,
        leaving: Modal::new(),
        replacing: Modal::new(),
        text: RwSignal::new(String::new()),
        is_blank: RwSignal::new(false),
        job: RwSignal::new(None),
        progress: RwSignal::new(Progress::default()),
        lines: RwSignal::new(Vec::new()),
        order: RwSignal::new(Vec::new()),
        warnings: RwSignal::new(Vec::new()),
    };
    // Trocar ou tirar o pedido larga o anterior: é assim que ele se cancela.
    Effect::new(move || {
        let Some(Job { entries, at }) = import.job.get() else {
            return;
        };
        let progress = move |now| {
            let _ = import.progress.try_set(now);
        };
        ask(
            import.cards.resolve_list(entries, Box::new(progress)),
            move |found| {
                import.place(at, found);
                import.job.set(None);
            },
        );
    });
    modal.on_closed(move || {
        if import.lines.with_untracked(Vec::is_empty) {
            import.job.set(None);
        } else {
            import.leaving.open();
        }
    });
    // Só a resposta "descartar" larga a lista: fechar a pergunta volta a ela.
    import.leaving.on_closed(move || {
        if import.lines.with_untracked(|lines| !lines.is_empty()) {
            import.modal.open();
        }
    });
    let body = move || {
        if import.is_checking() {
            view! { <CheckList import/> }.into_any()
        } else if import.is_searching() {
            view! { <SearchProgress import/> }.into_any()
        } else {
            view! { <PasteForm import/> }.into_any()
        }
    };
    // A mudança de passo troca o que está na janela, e o leitor de tela precisa saber.
    let said = move || {
        if import.is_searching() {
            "Procurando as cartas…".to_owned()
        } else if import.is_checking() {
            Totals::new(&import.lines.read()).text()
        } else {
            String::new()
        }
    };
    let losing = move || {
        let lines = plural(import.lines.read().len(), "linha", "linhas");
        format!("A lista tem {lines} e ainda não foi gravada.")
    };
    let discard = move || {
        import.forget();
        import.leaving.close();
    };
    view! {
        <Dialog modal title="Importar lista" placement=Placement::Full>
            {body}
            <p class="unseen" role="status">
                {said}
            </p>
        </Dialog>
        <Dialog modal=import.leaving title="Descartar a lista?">
            <p class="dialog-message">{losing}</p>
            <div class="dialog-buttons">
                <Button kind=ButtonKind::Ghost on_click=move || import.leaving.close()>
                    "Voltar à lista"
                </Button>
                <Button kind=ButtonKind::Danger on_click=discard>
                    "Descartar"
                </Button>
            </div>
        </Dialog>
        <Dialog modal=import.replacing title="Deixar com a quantidade da lista?">
            <ReplaceQuestion import/>
        </Dialog>
    }
}

#[component]
fn PasteForm(import: Import) -> impl IntoView {
    let submit = move |event: ev::SubmitEvent| {
        event.prevent_default();
        import.read_list();
    };
    view! {
        <form class="paste" on:submit=submit>
            <textarea
                class="field"
                aria-label="Lista de cartas"
                placeholder="4 Lightning Bolt\n2 Counterspell (CLU) 85\n\nSideboard\n3 Negate"
                autocomplete="off"
                autocapitalize="off"
                spellcheck="false"
                autofocus
                bind:value=import.text
            ></textarea>
            <p class="deck-hint">
                "Uma carta por linha, como o Moxfield, o Archidekt e o Arena exportam."
            </p>
            <p class="deck-hint" role="alert">
                {move || {
                    import.is_blank.get().then_some("Não achei nenhuma carta neste texto.")
                }}
            </p>
            <DialogNotices/>
            <div class="dialog-buttons">
                <Button kind=ButtonKind::Ghost on_click=move || import.modal.close()>
                    "Cancelar"
                </Button>
                <button
                    type="submit"
                    class="button primary"
                    disabled=move || import.text.read().trim().is_empty()
                >
                    "Conferir"
                </button>
            </div>
        </form>
    }
}

#[component]
fn SearchProgress(import: Import) -> impl IntoView {
    let now = move || import.progress.get();
    // O campo do texto saiu da página com o foco.
    let node = NodeRef::<html::Div>::new();
    Effect::new(move || {
        if let Some(node) = node.get() {
            let _ = node.focus();
        }
    });
    view! {
        <div class="searching" node_ref=node tabindex="-1">
            <p>{move || format!("Procurando as cartas: {} de {}", now().done, now().total)}</p>
            <progress
                aria-label="Linhas já procuradas"
                max=move || now().total.to_string()
                prop:value=move || now().done.to_string()
            ></progress>
            <DialogNotices/>
            <Button kind=ButtonKind::Outline on_click=move || import.job.set(None)>
                "Cancelar"
            </Button>
        </div>
    }
}

#[component]
fn CheckList(import: Import) -> impl IntoView {
    let totals = Memo::new(move |_| Totals::new(&import.lines.read()));
    let cannot_save = Signal::derive(move || import.is_searching() || totals.get().ready == 0);
    let node = NodeRef::<html::Div>::new();
    Effect::new(move || {
        if let Some(node) = node.get() {
            let _ = node.focus();
        }
    });
    // Mil linhas de uma vez travam a página de um celular por mais de meio segundo.
    let drawn = RwSignal::new(ROWS_PER_FRAME);
    Effect::new(move || {
        if drawn.get() < import.order.read().len() {
            request_animation_frame(move || {
                let _ = drawn.try_update(|drawn| *drawn += ROWS_PER_FRAME);
            });
        }
    });
    let rows = move || {
        let order = import.order.read();
        order.iter().copied().take(drawn.get()).collect::<Vec<_>>()
    };
    let titles = move || {
        let warnings = import.warnings.get();
        let rows = warnings.into_iter().map(|warning| {
            let ListWarning { line, raw, kind } = warning;
            let text = match kind {
                WarningKind::UnknownSection => "parece um título e não virou carta",
                WarningKind::MissingQuantity => "veio sem quantidade e vale 1 cópia",
            };
            view! { <li>{format!("Linha {line}, \"{}\": {text}.", raw.trim())}</li> }
        });
        rows.collect_view()
    };
    let has_warnings = move || !import.warnings.read().is_empty();
    let again = move || {
        let count = totals.get().unreached;
        (count > 0).then(|| {
            let label = if count == 1 {
                "Procurar de novo a que ficou sem resposta".to_owned()
            } else {
                format!("Procurar de novo as {count} que ficaram sem resposta")
            };
            let run = move || {
                focus_on(".check-list");
                import.search_unreached();
            };
            view! {
                <Button
                    kind=ButtonKind::Outline
                    disabled=Signal::derive(move || import.is_searching())
                    on_click=run
                >
                    {label}
                </Button>
            }
        })
    };
    view! {
        <div class="check-list" node_ref=node tabindex="-1" role="group" aria-label="Conferência da lista">
            <div class="search-head">
                <p>{move || totals.get().text()}</p>
                <DialogNotices/>
            </div>
            <Show when=has_warnings>
                <ul class="check-warnings">{titles}</ul>
            </Show>
            {again}
            <ul class="card-list">
                <For each=rows key=|at| *at let:at>
                    <CheckRow import at/>
                </For>
            </ul>
            <div class="check-foot">
                <Button disabled=cannot_save on_click=move || import.save(OpenDeck::add_cards)>
                    "Somar ao deck"
                </Button>
                <Button
                    kind=ButtonKind::Outline
                    disabled=cannot_save
                    on_click=move || import.replacing.open()
                >
                    "Deixar com a quantidade da lista"
                </Button>
                <Button kind=ButtonKind::Ghost on_click=move || import.rewrite()>
                    "Voltar ao texto"
                </Button>
            </div>
        </div>
    }
}

#[component]
fn CheckRow(import: Import, at: usize) -> impl IntoView {
    let line = Memo::new(move |_| import.lines.read().get(at).cloned());
    let need = Memo::new(move |_| line.read().as_ref().map_or(Need::Nothing, Line::need));
    let card = Memo::new(move |_| line.read().as_ref().and_then(Line::card));
    let image = move || {
        let card = card.read();
        let printing = card.as_ref().and_then(|card| card.printing.as_ref());
        thumb(printing.map_or("", |printing| &*printing.printing().id))
    };
    let name = move || {
        let line = line.read();
        let line = line.as_ref()?;
        let name = card
            .get()
            .map_or_else(|| line.entry.name.clone(), |card| card.name);
        Some(format!("{} {name}", line.entry.quantity))
    };
    let details = move || {
        let line = line.read();
        let line = line.as_ref()?;
        let card = card.read();
        let printing = card.as_ref().and_then(|card| card.printing.as_ref());
        let finish = finish_label(line.entry.finish);
        Some(view! {
            <span>{zone_label(line.entry.zone)}</span>
            {printing.map(|new| view! { <span>{edition(NewPrinting::printing(new))}</span> })}
            {(line.entry.finish != grimorio_core::csv::CardFinish::Nonfoil)
                .then(|| view! { <span class="card-finish">{finish}</span> })}
            {line.written().map(|raw| view! { <span>{format!("na lista: {raw}")}</span> })}
        })
    };
    let notice = move || {
        if import.is_asked(at) {
            return "Procurando…".to_owned();
        }
        line.read().as_ref().map_or_default(Line::notice)
    };
    // A escolha continua na linha depois de feita, para se poder trocar.
    let has_options = Memo::new(move |_| {
        let line = line.read();
        let resolution = line.as_ref().map(|line| &line.resolution);
        matches!(resolution, Some(Resolution::Ambiguous(_)))
    });
    view! {
        <li class="card-row check-row" class:pending=move || need.get() != Need::Nothing>
            {image}
            <div class="card-text">
                <span class="card-name">{name}</span>
                <span class="card-meta">{details}</span>
                <p class="check-notice" role="status">
                    {notice}
                </p>
                <Show when=move || has_options.get()>
                    <PickCard import at line/>
                </Show>
                <Show when=move || need.get() == Need::Fix>
                    <FixLine import at line/>
                </Show>
            </div>
        </li>
    }
}

/// Escolhe entre as cartas de mesmo nome.
#[component]
fn PickCard(import: Import, at: usize, line: Memo<Option<Line>>) -> impl IntoView {
    let options = move || {
        let line = line.read();
        let Some(Resolution::Ambiguous(cards)) = line.as_ref().map(|line| &line.resolution) else {
            return Vec::new();
        };
        let label = |printing: &grimorio_core::decks::Printing| {
            [&*printing.name, &*printing.type_line, &edition(printing)].join(" · ")
        };
        cards.iter().map(|card| label(&card.printing)).collect()
    };
    let picked = move || line.read().as_ref().and_then(|line| line.picked);
    let pick = move |index: i32| {
        // A primeira opção é "Escolha a carta".
        let picked = usize::try_from(index)
            .ok()
            .and_then(|index| index.checked_sub(1));
        import.lines.update(|lines| {
            if let Some(line) = lines.get_mut(at) {
                line.picked = picked;
            }
        });
    };
    let rows = options().into_iter().enumerate().map(|(at, text)| {
        view! { <option prop:selected=move || picked() == Some(at)>{text}</option> }
    });
    view! {
        <select
            class="field"
            aria-label="Escolha a carta"
            on:change:target=move |event| pick(event.target().selected_index())
        >
            <option prop:selected=move || picked().is_none()>"Escolha a carta"</option>
            {rows.collect_view()}
        </select>
    }
}

/// Corrige a linha ali mesmo e procura só ela.
#[component]
fn FixLine(import: Import, at: usize, line: Memo<Option<Line>>) -> impl IntoView {
    let raw = line.with_untracked(|line| {
        let line = line.as_ref();
        line.map_or_default(|line| line.entry.raw.trim().to_owned())
    });
    let text = RwSignal::new(raw);
    let is_wrong = RwSignal::new(false);
    let submit = move |event: ev::SubmitEvent| {
        event.prevent_default();
        let entry =
            line.with_untracked(|line| corrected(&text.read_untracked(), &line.as_ref()?.entry));
        is_wrong.set(entry.is_none());
        if let Some(entry) = entry {
            // A linha achada perde o campo, e o foco não pode ir com ele.
            focus_on(".check-list");
            import.search(vec![entry], Some(vec![at]));
        }
    };
    view! {
        <form class="search-row" on:submit=submit>
            <input
                class="field"
                type="text"
                aria-label="Corrigir a linha"
                autocomplete="off"
                autocapitalize="off"
                spellcheck="false"
                bind:value=text
            />
            <button
                type="submit"
                class="button outline"
                disabled=move || import.is_searching() || text.read().trim().is_empty()
            >
                "Procurar"
            </button>
        </form>
        <p class="deck-hint" role="alert">
            {move || is_wrong.get().then_some("Escreva uma carta só.")}
        </p>
    }
}

/// Diz o que sai e o que entra antes de trocar as quantidades.
#[component]
fn ReplaceQuestion(import: Import) -> impl IntoView {
    let message = move || {
        import.lines.track();
        let list = import.new_cards();
        let (out, into) = import
            .deck
            .known()
            .with(|deck| exchange(deck.as_ref().map_or(&[], |deck| &deck.cards), &list));
        let copies = |count, one: &str, many: &str| match count {
            0 => format!("nenhuma cópia {one}"),
            1 => format!("1 cópia {one}"),
            _ => format!("{count} cópias {many}"),
        };
        format!(
            "Das cartas da lista, {} do deck e {}. As cartas que não estão na lista ficam como estão.",
            copies(out, "sai", "saem"),
            copies(into, "entra", "entram"),
        )
    };
    let confirm = move || {
        import
            .replacing
            .close_then(move || import.save(OpenDeck::replace_cards));
    };
    view! {
        <p class="dialog-message">{message}</p>
        <p class="deck-hint">
            "Para começar do zero, use antes \"Esvaziar deck\", no menu do deck."
        </p>
        <div class="dialog-buttons">
            <Button kind=ButtonKind::Ghost on_click=move || import.replacing.close()>
                "Cancelar"
            </Button>
            <Button on_click=confirm>"Trocar"</Button>
        </div>
    }
}
