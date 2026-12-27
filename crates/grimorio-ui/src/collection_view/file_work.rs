//! O que a janela de exportar mostra, no pedaço de mudar a coleção: o que vai, em que formato, o
//! que o arquivo não leva e o que houve com ele.

use std::sync::Arc;

use grimorio_core::{
    collection::{CollectionCard, Place},
    csv::{CsvSeparator, write_collection_csv, write_collection_text},
    storage::StoreError,
};
use js_sys::Date;
use leptos::{ev, prelude::*, task::spawn_local};

use super::{
    Found, Store,
    act::quiet,
    change::{Edits, is_saving},
    goal::Goal,
    reading,
};
use crate::{
    Notices, Saver,
    access::Access,
    add_card::picker,
    card_data::CardData,
    collection_list::{copies, counted, describe},
    deck_code::{Changes, DeckCode},
    modal::Modal,
};

/// O que o pedaço precisa da tela.
pub(crate) struct FileWork {
    pub(super) modal: Modal,
    /// Os locais da lista.
    pub(super) edits: Edits,
    pub(super) store: Store,
    pub(super) changes: Changes,
    /// O que ela começa a exportar.
    pub(super) place: Place,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Comma,
    Semicolon,
    Text,
}

const FORMATS: [(Format, &str); 3] = [
    (Format::Comma, "CSV, com vírgula"),
    (Format::Semicolon, "CSV, com ponto e vírgula (Excel)"),
    (Format::Text, "Texto, uma carta por linha"),
];

impl Format {
    fn write(self, cards: &[CollectionCard]) -> String {
        match self {
            Self::Comma => write_collection_csv(cards, CsvSeparator::Comma),
            Self::Semicolon => write_collection_csv(cards, CsvSeparator::Semicolon),
            Self::Text => write_collection_text(cards),
        }
    }

    /// O tipo e a extensão.
    fn kind(self) -> (&'static str, &'static str) {
        match self {
            Self::Text => ("text/plain", "txt"),
            _ => ("text/csv", "csv"),
        }
    }

    /// Os dois CSV saem com o mesmo nome: é isto que os distingue.
    fn name(self) -> &'static str {
        match self {
            Self::Comma => "CSV com vírgula",
            Self::Semicolon => "CSV com ponto e vírgula",
            Self::Text => "texto",
        }
    }

    /// O que o arquivo não leva.
    fn leaves(self) -> &'static str {
        match self {
            Self::Text => {
                "O arquivo não leva o local, as etiquetas, a marca de troca nem o idioma de cada carta."
            }
            _ => "O arquivo não leva o local, as etiquetas nem a marca de troca de cada carta.",
        }
    }

    /// Como sai a carta sem ficha.
    fn bare(self) -> &'static str {
        match self {
            Self::Text => "só com o nome, sem coleção nem número",
            _ => "só com o nome e o id, sem coleção, número nem idioma",
        }
    }
}

/// O que se leu do banco, e o que se queria quando se leu.
#[derive(PartialEq)]
struct Lines {
    wish: Wish,
    cards: Vec<CollectionCard>,
}

impl Lines {
    fn place(&self) -> Option<&Place> {
        self.wish.as_ref().map(|(place, ..)| place)
    }
}

/// O lugar e quantas vezes ele pode ter mudado. `None` com uma mudança por gravar.
type Wish = Option<(Place, u32, u32)>;

/// Em que pé está o arquivo.
#[derive(Clone, PartialEq)]
enum Fate {
    Waiting,
    /// O formato e o nome com que ele sai.
    Saving(String),
    /// O que houve com ele, e o formato e o nome com que saiu.
    Done {
        said: String,
        is_saved: bool,
    },
}

/// Em que pé está a busca das fichas que faltam.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Search {
    Idle,
    /// Pergunta ao banco se há o que pedir.
    Asking,
    Coming,
    /// Não há o que pedir agora.
    Nothing,
    Failed,
}

fn is_bare(card: &CollectionCard) -> bool {
    card.printing_id.is_some() && card.printing.is_none()
}

/// "grimorio-caixa-a-2026-12-26.csv". Só letras e números: o resto pode não valer em nome de
/// arquivo.
fn file_name(place: &str, day: &str, extension: &str) -> String {
    const LONGEST: usize = 40;
    let words = place.split(|c: char| !c.is_alphanumeric());
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    let place: String = words.join("-").to_lowercase();
    let place: String = place.chars().take(LONGEST).collect();
    let parts = ["grimorio", place.trim_matches('-'), day];
    let parts: Vec<_> = parts.into_iter().filter(|part| !part.is_empty()).collect();
    format!("{}.{extension}", parts.join("-"))
}

/// No aplicativo a pessoa pode trocar o nome, e a página não fica sabendo.
fn suggested(format: Format, name: &str) -> String {
    format!("Formato: {}. Nome sugerido: {name}.", format.name())
}

pub(super) fn today() -> String {
    let now = Date::new_0();
    let (month, day) = (now.get_month() + 1, now.get_date());
    format!("{}-{month:02}-{day:02}", now.get_full_year())
}

/// "312 cartas · 2 proxies em 57 linhas."
fn size(cards: &[CollectionCard]) -> String {
    let totals = copies(cards);
    let copies = if totals.copies == 0 {
        counted(totals.proxies, "proxy", "proxies")
    } else {
        describe(totals)
    };
    let lines = counted(cards.len() as u64, "linha", "linhas");
    format!("{copies} em {lines}.")
}

/// Lê as cartas do lugar escolhido, e de novo quando elas podem ter mudado.
fn read_lines(
    store: Store,
    changes: Changes,
    goal: Goal,
    tries: RwSignal<u32>,
) -> (Memo<Option<Arc<Lines>>>, Memo<Option<StoreError>>) {
    let access = expect_context::<Notices>().access;
    let wish: Memo<Wish> = Memo::new(move |_| {
        let (again, tries, place) = (changes.again.get(), tries.get(), goal.place.get());
        // A lista que não se releu não importa: a janela lê o banco por conta própria.
        (!is_saving()).then_some((place, again, tries))
    });
    let read = reading(
        changes,
        move || wish.track(),
        move || {
            let wish = wish.get_untracked();
            let place = wish.as_ref().map(|(place, ..)| place.clone());
            let reply = place.map(|place| store.with_value(|store| store.cards(place)));
            Box::pin(async move {
                let Some(reply) = reply else {
                    let cards = Vec::new();
                    return Ok((Lines { wish, cards }, false));
                };
                let read = reply.await?;
                let cards = read.cards;
                Ok((Lines { wish, cards }, read.is_outdated))
            })
        },
        |put| put(),
    );
    // Só o que se leu do lugar escolhido, e depois da última mudança, vai para o arquivo. Com o
    // banco em outra aba, ou ainda voltando de lá, não se sabe o que mudou: ao abrir, lê-se de novo.
    let lines = Memo::new(move |_| match &*read.read() {
        _ if access.is_coming() => None,
        Found::Ready(lines, _) if lines.wish.is_some() && lines.wish == *wish.read() => {
            Some(Arc::clone(lines))
        }
        _ => None,
    });
    let error = Memo::new(move |_| {
        let is_waiting = lines.read().is_some() || wish.read().is_none() || access.is_coming();
        if is_waiting {
            return None;
        }
        read.read().error().cloned()
    });
    (lines, error)
}

/// O arquivo que se prepara.
#[derive(Clone, Copy)]
struct Draft {
    access: Access,
    /// A tela de trás, que diz o que houve se a janela já fechou.
    edits: Edits,
    goal: Goal,
    format: RwSignal<Format>,
    lines: Memo<Option<Arc<Lines>>>,
    /// Por que não se leu.
    error: Memo<Option<StoreError>>,
    fate: RwSignal<Fate>,
    /// O que foi no último arquivo.
    sent: StoredValue<Option<(Format, Arc<Lines>)>>,
    tries: RwSignal<u32>,
}

impl Draft {
    fn is_saving(self) -> bool {
        matches!(*self.fate.read(), Fate::Saving(_))
    }

    fn can_export(self) -> bool {
        let lines = self.lines.read();
        let has_cards = lines.as_ref().is_some_and(|lines| !lines.cards.is_empty());
        !self.is_saving() && has_cards && self.goal.at().is_some()
    }

    fn press(self) {
        if untrack(|| self.is_saving()) {
            return;
        }
        if self.error.with_untracked(Option::is_some) {
            // O toque que sobra não exporta o que acabou de chegar.
            quiet();
            self.access.revive();
            self.tries.update(|tries| *tries += 1);
        } else if untrack(|| self.can_export()) {
            // Nem baixa outro.
            quiet();
            self.export();
        }
    }

    fn export(self) {
        let chosen = untrack(|| self.goal.chosen());
        let (Some(lines), Some((_, name))) = (self.lines.get_untracked(), chosen) else {
            return;
        };
        let format = self.format.get_untracked();
        let (mime, extension) = format.kind();
        let name = file_name(&name, &today(), extension);
        let what = suggested(format, &name);
        self.fate.set(Fate::Saving(what.clone()));
        send(&self, (name, mime, format.write(&lines.cards)), what);
        self.sent.set_value(Some((format, lines)));
    }

    /// O último arquivo é o que a janela mostra agora? Enquanto ele se grava, a pessoa pode escolher
    /// outro, e podem chegar fichas.
    fn is_sent(self) -> bool {
        let format = self.format.get();
        let lines = self.lines.read();
        self.sent.with_value(|sent| {
            let sent = sent.as_ref().zip(lines.as_ref());
            sent.is_some_and(|((sent_as, sent), lines)| {
                *sent_as == format && sent.place() == lines.place() && sent.cards == lines.cards
            })
        })
    }

    fn label(self) -> &'static str {
        match &*self.fate.read() {
            Fate::Saving(_) => "Salvando…",
            _ if self.error.read().is_some() => "Tentar de novo",
            _ => "Exportar",
        }
    }

    fn said(self) -> String {
        match &*self.fate.read() {
            // Só dele: a conta do que se escolhe enquanto isso pareceria a do que sai.
            Fate::Saving(what) => {
                format!(
                    "Salvando o arquivo. {what} Se você fechar esta janela, a gravação continua."
                )
            }
            Fate::Done { said, .. } if self.is_sent() => said.clone(),
            Fate::Done { said, .. } => format!("{said} {}", self.ready()),
            Fate::Waiting => self.ready(),
        }
    }

    /// O que há para exportar.
    fn ready(self) -> String {
        // O botão repete a leitura: é dela que se fala.
        if let Some(error) = &*self.error.read() {
            return format!("Não consegui ler a coleção. {}", self.access.explain(error));
        }
        match &*self.lines.read() {
            Some(lines) if lines.cards.is_empty() => "Nenhuma carta para exportar.".to_owned(),
            Some(lines) => size(&lines.cards),
            // A lista já diz que o local saiu.
            None if self.goal.at().is_none() => String::new(),
            None => "Lendo as cartas…".to_owned(),
        }
    }

    fn format_picker(self) -> AnyView {
        let format = self.format;
        let picked = move || {
            let format = format.get();
            FORMATS.iter().position(|(one, _)| *one == format)
        };
        picker(
            "Formato",
            Signal::stored(FORMATS.map(|(_, label)| label.to_owned()).to_vec()),
            Signal::derive(move || picked().unwrap_or_default()),
            Callback::new(move |at: usize| {
                if let Some((picked, _)) = FORMATS.get(at) {
                    format.set(*picked);
                }
            }),
        )
    }
}

/// O conteúdo da janela. Cada vez que ela abre, começa do zero.
pub(crate) fn file_work(work: FileWork) -> AnyView {
    let FileWork {
        modal,
        edits,
        store,
        changes,
        place,
    } = work;
    let whole = vec![(Place::Everywhere, "Toda a coleção".to_owned())];
    let goal = Goal::new("O que exportar", edits.shelves, place, whole);
    let tries = RwSignal::new(0);
    let (lines, error) = read_lines(store, changes, goal, tries);
    let format = RwSignal::new(Format::Comma);
    let fate = RwSignal::new(Fate::Waiting);
    let draft = Draft {
        access: expect_context::<Notices>().access,
        edits,
        goal,
        format,
        lines,
        error,
        fate,
        sent: StoredValue::new(None),
        tries,
    };
    // O que houve é do arquivo de antes.
    Effect::new(move |has_run: Option<()>| {
        goal.place.track();
        format.track();
        if has_run.is_some() && !untrack(|| draft.is_saving()) {
            fate.set(Fate::Waiting);
        }
    });
    let is_stopped = move || draft.is_saving() || (!draft.can_export() && error.read().is_none());
    // O Enter segurado não exporta o que "Tentar de novo" acabou de trazer: só o que se aperta.
    let on_key = move |event: ev::KeyboardEvent| {
        if event.repeat() && event.key() == "Enter" {
            event.prevent_default();
        }
    };
    let close = move || match &*fate.read() {
        // Fechar não para a gravação.
        Fate::Saving(_) | Fate::Done { is_saved: true, .. } => "Fechar",
        _ => "Cancelar",
    };
    view! {
        {goal.picker()}
        {draft.format_picker()}
        <p class="deck-hint">{move || format.get().leaves()}</p>
        {bare_cards(changes, lines, format)}
        <p class="file-said" role="status">
            {move || draft.said()}
        </p>
        <div class="dialog-buttons">
            <button type="button" class="button ghost" on:click=move |_| modal.close()>
                {close}
            </button>
            <button
                type="button"
                class="button primary"
                aria-disabled=move || is_stopped().to_string()
                on:keydown=on_key
                on:click=move |_| draft.press()
            >
                {move || draft.label()}
            </button>
        </div>
    }
    .into_any()
}

/// Entrega o arquivo, e diz o que houve com ele, seja o que for que a janela mostre então. Se ela
/// já fechou, a barra da tela diz que deu certo, e um aviso, que não deu.
fn send(draft: &Draft, file: (String, &'static str, String), what: String) {
    let failure = expect_context::<Notices>().failure;
    let save = expect_context::<Saver>().0.get_value();
    let (fate, edits, saved) = (draft.fate, draft.edits, draft.access.advice.saved);
    let (name, mime, text) = file;
    spawn_local(async move {
        let end = save(name, mime, text).await;
        let is_saved = end == Ok(true);
        let end = match end {
            Ok(true) => saved.to_owned(),
            Ok(false) => "O arquivo não foi salvo.".to_owned(),
            Err(why) => why,
        };
        let said = format!("{end} {what}");
        match fate.try_set(Fate::Done { said, is_saved }) {
            Some(Fate::Done {
                said,
                is_saved: true,
            }) => edits.tell(said),
            Some(Fate::Done { said, .. }) => {
                failure.say("Exportar", String::new(), Arc::default(), said, None, None);
            }
            _ => (),
        }
    });
}

/// As cartas sem ficha saem do arquivo sem a edição: diz quantas são, e oferece buscá-las.
fn bare_cards(
    changes: Changes,
    lines: Memo<Option<Arc<Lines>>>,
    format: RwSignal<Format>,
) -> AnyView {
    let data = expect_context::<CardData>();
    let deck = expect_context::<DeckCode>();
    let search = RwSignal::new(Search::Idle);
    // A lista se lê de novo a cada mudança, e o aviso não pisca com ela.
    let bare = Memo::new(move |old: Option<&usize>| match &*lines.read() {
        Some(lines) => lines.cards.iter().filter(|card| is_bare(card)).count(),
        None => old.copied().unwrap_or_default(),
    });
    let is_fetching = Memo::new(move |_| changes.fetching.get() > 0);
    Effect::new(move |was_fetching: Option<bool>| {
        let is_fetching = is_fetching.get();
        let has_ended = was_fetching == Some(true) && !is_fetching;
        let is_coming = search.with(|search| *search == Search::Coming);
        // Se vieram todas, o aviso sai inteiro.
        if is_coming && (has_ended || deck.error().is_some()) {
            search.set(Search::Failed);
        }
        is_fetching
    });
    let is_busy =
        move || is_fetching.get() || matches!(search.get(), Search::Asking | Search::Coming);
    let fetch = move |_| {
        if untrack(is_busy) {
            return;
        }
        search.set(Search::Asking);
        spawn_local(async move {
            let next = match data.lacks().await {
                Ok(true) => {
                    data.fetch();
                    Search::Coming
                }
                Ok(false) => Search::Nothing,
                Err(_) => Search::Failed,
            };
            let _ = search.try_set(next);
        });
    };
    let advice = expect_context::<Notices>().access.advice;
    let said = move || {
        if is_busy() {
            return "Buscando as fichas…".to_owned();
        }
        match search.get() {
            Search::Nothing => "Não há mais fichas a buscar agora.".to_owned(),
            Search::Failed => format!("Não consegui buscar todas. {}", advice.unreached),
            _ => String::new(),
        }
    };
    let count = move || {
        let count = bare.get() as u64;
        let (cards, are) = (
            counted(count, "linha", "linhas"),
            if count == 1 { "está" } else { "estão" },
        );
        let go = if count == 1 { "Vai" } else { "Vão" };
        format!("{cards} {are} sem a ficha. {go} {}.", format.get().bare())
    };
    let has_any = Memo::new(move |_| bare.get() > 0);
    let inside = move || {
        has_any.get().then(|| {
            view! {
                <div class="file-bare">
                    <p class="dialog-message">{count}</p>
                    <button
                        type="button"
                        class="button outline"
                        aria-disabled=move || is_busy().to_string()
                        on:click=fetch
                    >
                        "Buscar as fichas"
                    </button>
                    <p class="deck-hint" role="status">
                        {said}
                    </p>
                </div>
            }
        })
    };
    inside.into_any()
}

#[cfg(test)]
mod tests {
    use super::file_name;

    #[test]
    fn a_file_name_has_only_letters_and_numbers() {
        let day = "2026-12-26";
        assert_eq!(
            file_name("Toda a coleção", day, "csv"),
            "grimorio-toda-a-coleção-2026-12-26.csv"
        );
        assert_eq!(
            file_name("  Caixa: A/B \"1\"?  ", day, "txt"),
            "grimorio-caixa-a-b-1-2026-12-26.txt"
        );
        assert_eq!(file_name("***", day, "csv"), "grimorio-2026-12-26.csv");
        let long = file_name(&"é ".repeat(100), day, "csv");
        assert_eq!(long.chars().count(), 9 + 39 + 15);
    }
}
