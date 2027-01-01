//! Importar uma lista colada: ler, procurar as cartas, conferir linha a linha e gravar.
//!
//! O que se conferiu vive na tela do deck, e não na janela: fechá-la por qualquer
//! caminho, também o voltar do navegador, ainda deixa voltar à lista. Ela só sai quando o
//! banco confirma a gravação.

use grimorio_core::{
    deck_import::{IgnoredLine, ListWarning, ParsedEntry, WarningKind, parse_deck_list},
    decks::{NewDeckCard, NewPrinting},
    search::{Progress, Resolution, ResolvedEntry},
};
use leptos::{ev, html, prelude::*};

use crate::{
    DialogNotices,
    add_card::{Cards, ask, finish_label, focus_on, thumb},
    deck_view::zone_label,
    dialogs::Dialog,
    langs::lang_mark,
    list_check::{Exchange, Line, Need, Totals, code, corrected, edition, exchange, plural},
    modal::Modal,
    open_deck::{Imported, OpenDeck},
    parts::{Button, ButtonKind},
    writes::Fate,
};

/// Linhas a perguntar. Com `at`, só elas, e as respostas vão para esses lugares.
#[derive(Clone, PartialEq)]
struct Job {
    entries: Vec<ParsedEntry>,
    at: Option<Vec<usize>>,
    /// É a de "Procurar de novo", e não a de uma linha corrigida.
    is_again: bool,
}

/// O que a janela mostra.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Paste,
    Search,
    Check,
}

/// Uma gravação que se pediu, e o que dizer quando ela entrar.
#[derive(Clone)]
struct Saving {
    what: &'static str,
    imported: Imported,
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
    /// Por que não há nada para importar no que se colou.
    blank: RwSignal<&'static str>,
    job: RwSignal<Option<Job>>,
    progress: RwSignal<Progress>,
    /// Vazia antes de a busca responder.
    lines: RwSignal<Vec<Line>>,
    /// A ordem na tela: primeiro as que pedem algo. Não muda enquanto se corrige, para a
    /// linha não fugir de quem está nela.
    order: RwSignal<Vec<usize>>,
    warnings: RwSignal<Vec<ListWarning>>,
    ignored: RwSignal<Vec<IgnoredLine>>,
    has_loose_part: RwSignal<bool>,
    /// A última gravação desta lista. A falha a deixa aqui, com tudo o que se conferiu.
    saving: RwSignal<Option<Saving>>,
    /// O que a tela do deck diz depois que a janela fecha.
    done: RwSignal<String>,
}

impl Import {
    fn step(self) -> Step {
        if !self.lines.read().is_empty() {
            Step::Check
        } else if self.is_searching() {
            Step::Search
        } else {
            Step::Paste
        }
    }

    fn fate(self) -> Option<Fate> {
        let saving = self.saving.read();
        saving.as_ref().map(|saving| saving.imported.fate.get())
    }

    /// O banco ainda não respondeu, ou acabou de confirmar e a lista está saindo.
    fn is_saving(self) -> bool {
        matches!(self.fate(), Some(Fate::Waiting | Fate::Saved))
    }

    /// O que se conferiu vai mudar: a gravação que falhou não pode mais ser repetida, porque
    /// poria a lista antiga e levaria a nova.
    fn outdate(self) {
        let saving = self.saving.read_untracked();
        if let Some(saving) = &*saving {
            self.deck.drop_retry(&saving.imported);
        }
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
        self.blank.set(if list.is_only_about {
            "Tudo ficou no bloco \"About\", que não é lido. Escreva \"Deck\" numa linha antes das cartas."
        } else if list.entries.is_empty() {
            "Não achei nenhuma carta neste texto."
        } else {
            ""
        });
        if !list.entries.is_empty() {
            self.warnings.set(list.warnings);
            self.ignored.set(list.ignored);
            self.has_loose_part.set(list.has_loose_part);
            self.saving.set(None);
            self.search(list.entries, None, false);
        }
    }

    fn search(self, entries: Vec<ParsedEntry>, at: Option<Vec<usize>>, is_again: bool) {
        self.outdate();
        self.progress.set(Progress {
            done: 0,
            total: entries.len(),
        });
        self.job.set(Some(Job {
            entries,
            at,
            is_again,
        }));
    }

    /// Pergunta de novo só pelas que a rede não respondeu.
    fn search_unreached(self) {
        let (at, entries) = self.lines.with_untracked(|lines| {
            let lines = lines.iter().enumerate();
            let unreached = lines.filter(|(_, line)| line.need() == Need::Again);
            unreached.map(|(at, line)| (at, line.entry.clone())).unzip()
        });
        self.search(entries, Some(at), true);
    }

    /// As linhas só mudam de lugar quando termina a procura da lista ou a de "Procurar de
    /// novo", e nunca com o foco numa delas: quem escolhe ou corrige não a perde de vista.
    fn place(self, at: Option<Vec<usize>>, is_again: bool, found: Vec<ResolvedEntry>) {
        let found = found.into_iter().map(Line::from);
        if let Some(at) = at {
            self.lines.update(|lines| {
                for (at, line) in at.into_iter().zip(found) {
                    if let Some(old) = lines.get_mut(at) {
                        *old = line;
                    }
                }
            });
            if is_again && !is_in(".check-row") {
                self.sort();
            }
            return;
        }
        self.lines.set(found.collect());
        self.sort();
    }

    /// Põe primeiro as linhas que pedem algo.
    fn sort(self) {
        let order = self.lines.with_untracked(|lines| {
            let is_quiet = |line: &Line| line.need() == Need::Nothing && line.notice().is_empty();
            let mut order: Vec<usize> = (0..lines.len()).collect();
            order.sort_by_key(|at| is_quiet(&lines[*at]));
            order
        });
        if *self.order.read_untracked() != order {
            self.order.set(order);
        }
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
        self.ignored.set(Vec::new());
        self.has_loose_part.set(false);
    }

    /// Volta ao texto, sem perder o que se colou.
    fn rewrite(self) {
        self.outdate();
        self.saving.set(None);
        self.forget();
    }

    /// Entrega as cartas à fila de gravações do deck. O que se conferiu só sai quando o
    /// banco confirma.
    fn save(self, what: &'static str, write: fn(OpenDeck, Vec<NewDeckCard>) -> Imported) {
        // O botão só se desliga depois: um segundo clique na mesma hora poria tudo em dobro.
        if untrack(|| self.is_saving() || self.is_searching()) {
            return;
        }
        // O botão tocado se desliga.
        focus_on(".check-list");
        self.done.set(String::new());
        let imported = write(self.deck, self.new_cards());
        self.saving.set(Some(Saving { what, imported }));
    }

    /// O banco confirmou: a lista sai, e a tela do deck diz o que entrou.
    fn finish(self, Saving { what, imported }: Saving) {
        let total = imported.total.get_untracked();
        let total = total.map_or_default(|total| {
            let cards = plural(total, "carta", "cartas");
            format!(" O deck tem agora {cards}.")
        });
        let what = if imported.is_cut.get_untracked() {
            "A lista entrou até o limite de cópias do formato."
        } else {
            what
        };
        self.saving.set(None);
        self.forget();
        self.text.set(String::new());
        let say = move || self.done.set(format!("{what}{total}"));
        // Com a janela aberta, o leitor de tela não lê o resto da página.
        if self.modal.is_open() {
            self.modal.close_then(say);
        } else {
            say();
        }
    }
}

/// O foco está dentro de um destes?
fn is_in(selector: &str) -> bool {
    let active = document().active_element();
    active.is_some_and(|active| active.closest(selector).is_ok_and(|row| row.is_some()))
}

/// Quantas linhas da conferência entram na página a cada quadro.
const ROWS_PER_FRAME: usize = 40;

/// O que a tela do deck e a importação têm em comum. A janela é da tela, e o que vai dentro
/// dela chega depois, com o pedaço: assim ela é a mesma antes e depois, com o foco e o
/// voltar no lugar.
#[derive(Clone, Copy)]
pub(crate) struct ImportSlots {
    pub(crate) deck: OpenDeck,
    pub(crate) modal: Modal,
    /// O que dizer na tela do deck quando a lista entra.
    pub(crate) done: RwSignal<String>,
    /// O conteúdo da janela.
    pub(crate) body: RwSignal<Option<ViewFn>>,
}

/// Preenche a janela, e devolve as perguntas dela. Tudo daqui para baixo vai no pedaço de
/// "Trazer meus dados" (`deck_code.rs`).
pub(crate) fn import_list(slots: &ImportSlots) -> AnyView {
    let slots = *slots;
    view! { <ImportList slots/> }.into_any()
}

#[component]
fn ImportList(slots: ImportSlots) -> impl IntoView {
    let ImportSlots {
        deck,
        modal,
        done,
        body,
    } = slots;
    let import = Import {
        deck,
        cards: expect_context::<Cards>(),
        modal,
        leaving: Modal::new(),
        replacing: Modal::new(),
        text: RwSignal::new(String::new()),
        blank: RwSignal::new(""),
        job: RwSignal::new(None),
        progress: RwSignal::new(Progress::default()),
        lines: RwSignal::new(Vec::new()),
        order: RwSignal::new(Vec::new()),
        warnings: RwSignal::new(Vec::new()),
        ignored: RwSignal::new(Vec::new()),
        has_loose_part: RwSignal::new(false),
        saving: RwSignal::new(None),
        done,
    };
    // Trocar ou tirar o pedido larga o anterior: é assim que ele se cancela.
    Effect::new(move || {
        let Some(Job {
            entries,
            at,
            is_again,
        }) = import.job.get()
        else {
            return;
        };
        let progress = move |now| {
            let _ = import.progress.try_set(now);
        };
        ask(
            import.cards.resolve_list(entries, Box::new(progress)),
            move |found| {
                import.place(at, is_again, found);
                import.job.set(None);
            },
        );
    });
    Effect::new(move || {
        if import.fate() == Some(Fate::Saved) {
            // Num quadro depois do deck: tirar mil linhas e pôr outras mil de uma vez trava.
            request_animation_frame(move || {
                if let Some(saving) = import.saving.try_get_untracked().flatten() {
                    untrack(|| import.finish(saving));
                }
            });
        }
    });
    modal.on_closed(move || {
        if import.lines.with_untracked(Vec::is_empty) {
            import.job.set(None);
        } else if untrack(|| import.fate()).is_none() {
            import.leaving.open();
        }
        // Com a gravação a caminho, ou depois de uma falha, não há o que perguntar: o
        // conferido continua aqui, e a janela reabre nele.
    });
    // Só a resposta "descartar" larga a lista: fechar a pergunta volta a ela.
    import.leaving.on_closed(move || {
        if import.lines.with_untracked(|lines| !lines.is_empty()) {
            import.modal.open();
        }
    });
    // Um Memo: cada linha corrigida muda a lista, e não pode refazer a conferência.
    let step = Memo::new(move |_| import.step());
    let content = move || match step.get() {
        Step::Check => view! { <CheckList import/> }.into_any(),
        Step::Search => view! { <SearchProgress import/> }.into_any(),
        Step::Paste => view! { <PasteForm import/> }.into_any(),
    };
    // A mudança de passo troca o que está na janela, e o leitor de tela precisa saber.
    let said = move || {
        if import.is_searching() {
            "Procurando as cartas…".to_owned()
        } else if import.is_saving() {
            "Gravando…".to_owned()
        } else if step.get() == Step::Check {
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
        import.saving.set(None);
        import.forget();
        import.leaving.close();
    };
    let inside = move || {
        view! {
            {content}
            <p class="unseen" role="status">
                {said}
            </p>
        }
    };
    body.set(Some(inside.into()));
    view! {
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
    // O `autofocus` só vale quando a janela abre, e aqui ela pode já estar aberta.
    let field = NodeRef::<html::Textarea>::new();
    Effect::new(move || {
        if let Some(field) = field.get() {
            let _ = field.focus();
        }
    });
    view! {
        <form class="paste" on:submit=submit>
            <textarea
                node_ref=field
                class="field"
                aria-label="Lista de cartas"
                placeholder="4 Lightning Bolt (CLU) 141\n2 Counterspell\n\nSideboard\n3 Negate"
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
                {import.blank}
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
    // O campo do texto saiu da página com o foco.
    let node = NodeRef::<html::Div>::new();
    Effect::new(move || {
        if let Some(node) = node.get() {
            let _ = node.focus();
        }
    });
    view! {
        <div class="searching" node_ref=node tabindex="-1">
            <SearchBar import/>
            <DialogNotices/>
            <Button kind=ButtonKind::Outline on_click=move || import.job.set(None)>
                "Cancelar"
            </Button>
        </div>
    }
}

#[component]
fn SearchBar(import: Import) -> impl IntoView {
    let now = move || import.progress.get();
    view! {
        <p>{move || format!("Procurando as cartas: {} de {}", now().done, now().total)}</p>
        <progress
            aria-label="Linhas já procuradas"
            max=move || now().total.to_string()
            prop:value=move || now().done.to_string()
        ></progress>
    }
}

#[component]
fn CheckList(import: Import) -> impl IntoView {
    let totals = Memo::new(move |_| Totals::new(&import.lines.read()));
    let cannot_save = Signal::derive(move || {
        import.is_searching() || import.is_saving() || totals.get().ready == 0
    });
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
    // Um quadro depois: a barra que volta não pode ficar debaixo do dedo que ainda toca.
    let is_typing = RwSignal::new(false);
    let look = move |_: ev::FocusEvent| {
        request_animation_frame(move || {
            let _ = is_typing.try_set(is_in(".check-row .search-row"));
        });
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
    let ignored = move || {
        let lines = import.ignored.get();
        (!lines.is_empty()).then(|| {
            let count = plural(
                lines.len(),
                "linha não é carta e ficou",
                "linhas não são cartas e ficaram",
            );
            let rows = lines.into_iter().map(|IgnoredLine { line, raw }| {
                view! { <li>{format!("Linha {line}: \"{}\"", raw.trim())}</li> }
            });
            view! {
                <details class="check-ignored">
                    <summary>{count} " de fora"</summary>
                    <ul class="check-warnings">{rows.collect_view()}</ul>
                </details>
            }
        })
    };
    let failed = move || match import.fate() {
        Some(Fate::Failed) => "A lista não foi gravada. O que você conferiu continua aqui.",
        Some(Fate::Unknown) => {
            "Não dá para saber se a lista entrou. Olhe o deck antes de gravar de novo."
        }
        _ => "",
    };
    // A procura de uma linha só se vê nela mesma.
    let is_long = Memo::new(move |_| {
        let job = import.job.read();
        job.as_ref().is_some_and(|job| job.entries.len() > 1)
    });
    let again = move || {
        if is_long.get() {
            let cancel = move || {
                focus_on(".check-list");
                import.job.set(None);
            };
            return Some(
                view! {
                    <div class="searching">
                        <SearchBar import/>
                        <Button kind=ButtonKind::Outline on_click=cancel>
                            "Cancelar"
                        </Button>
                    </div>
                }
                .into_any(),
            );
        }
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
                    disabled=Signal::derive(move || import.is_searching() || import.is_saving())
                    on_click=run
                >
                    {label}
                </Button>
            }
            .into_any()
        })
    };
    view! {
        <div class="check-list" node_ref=node tabindex="-1" role="group" aria-label="Conferência da lista">
            <div class="search-head">
                <p>{move || totals.get().text()}</p>
                <p class="check-failed" role="alert">
                    {failed}
                </p>
                <DialogNotices/>
            </div>
            <Show when=move || import.has_loose_part.get()>
                <p class="deck-hint">
                    "A lista tem uma parte separada por linha em branco, sem título, e tudo foi para o deck principal. Se ela era o sideboard, volte ao texto e escreva \"Sideboard\" antes dela."
                </p>
            </Show>
            <Show when=has_warnings>
                <ul class="check-warnings">{titles}</ul>
            </Show>
            {ignored}
            {again}
            <Button
                kind=ButtonKind::Ghost
                disabled=Signal::derive(move || import.is_saving())
                on_click=move || import.rewrite()
            >
                "Voltar ao texto"
            </Button>
            <ul class="card-list" on:focusin=look on:focusout=look>
                <For each=rows key=|at| *at let:at>
                    <CheckRow import at/>
                </For>
            </ul>
            <div class="check-foot" class:typing=is_typing>
                <Button
                    disabled=cannot_save
                    on_click=move || import.save("Lista somada ao deck.", OpenDeck::add_cards)
                >
                    {move || if import.is_saving() { "Gravando…" } else { "Somar ao deck" }}
                </Button>
                <Button
                    kind=ButtonKind::Outline
                    disabled=cannot_save
                    on_click=move || import.replacing.open()
                >
                    "Deixar com a quantidade da lista"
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
            {printing
                .map(NewPrinting::printing)
                .map(|printing| {
                    view! {
                        <span>{code(printing)}</span>
                        {lang_mark(&printing.lang)}
                    }
                })}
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
        <li
            class="card-row check-row"
            class:pending=move || need.get() != Need::Nothing
            data-line=at
            tabindex="-1"
        >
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
        import.outdate();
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
            disabled=move || import.is_saving()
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
            focus_on(&format!("[data-line=\"{at}\"]"));
            import.search(vec![entry], Some(vec![at]), false);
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
                disabled=move || import.is_saving()
                bind:value=text
            />
            <button
                type="submit"
                class="button outline"
                disabled=move || {
                    import.is_searching() || import.is_saving() || text.read().trim().is_empty()
                }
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
        let format = import.deck.summary().and_then(|deck| deck.format);
        let Exchange {
            out,
            into,
            swapped,
            left_out,
        } = import.deck.known().with(|deck| {
            let cards = deck.as_ref().map_or(&[][..], |deck| &deck.cards);
            exchange(format.as_deref(), cards, &list)
        });
        let copies = |count, one: &str, many: &str| match count {
            0 => format!("nenhuma cópia {one}"),
            1 => format!("1 cópia {one}"),
            _ => format!("{count} cópias {many}"),
        };
        let swapped = match swapped {
            0 => String::new(),
            1 => " 1 cópia muda de edição ou de acabamento.".to_owned(),
            _ => format!(" {swapped} cópias mudam de edição ou de acabamento."),
        };
        let left_out = match left_out {
            0 => String::new(),
            _ => format!(
                " Pelo limite de cópias, {} de fora.",
                copies(left_out, "fica", "ficam")
            ),
        };
        format!(
            "Das cartas da lista, {} do deck e {}.{left_out}{swapped} As cartas que não estão na lista ficam como estão.",
            copies(out, "sai", "saem"),
            copies(into, "entra", "entram"),
        )
    };
    let confirm = move || {
        import.replacing.close_then(move || {
            import.save(
                "Quantidades trocadas pelas da lista.",
                OpenDeck::replace_cards,
            );
        });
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
