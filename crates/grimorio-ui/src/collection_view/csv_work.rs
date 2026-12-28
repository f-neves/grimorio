//! Importar um arquivo de coleção, no pedaço de "Trazer meus dados": escolher, conferir o que se
//! leu, procurar as edições, dizer para onde vai, responder à pergunta do banco e ler como ficou.
//!
//! O estado vive com a tela, e não com a janela: fechá-la no meio pergunta antes de largar o
//! arquivo. Até a gravação nada entra, nem o local novo.

use std::{sync::Arc, time::Duration};

use grimorio_core::{
    collection::{
        CollectionImport, CollectionWritten, CsvAnswer, CsvCard, CsvQuestion, ImportId, Imported,
        ImportedLine, LocationId, Place, Shelves,
    },
    csv::{CsvCards, CsvFound, CsvLeft, CsvRow, csv_cards},
    import::{ImportConfirmation, ImportOverlap, ImportTotals},
    search::{Progress, SearchError},
    storage::StoreError,
};
use leptos::{
    ev, html,
    prelude::*,
    task::spawn_local,
    web_sys::{self, ReadableStreamDefaultReader},
};
use wasm_bindgen_futures::JsFuture;

use super::{
    act::quiet,
    card_work::CardWork,
    change::{Bank, Done, Edits, Effects, Errand, Words},
    csv_choice::{Choice, Loose, loose},
    file_work::today,
    goal::Goal,
    place_work::named,
    ready, rest,
};
use crate::{
    Notices,
    add_card::ask,
    backup::{button, list, new_attempt, notices_here, page, row, say},
    backup_text::count,
    card_data::CardData,
    collection_file::{
        CsvFile, Notice, amount, left_lines, open_file, read_file, unchecked, unsolved,
    },
    deck_code::{Changes, ImportStores},
    dialogs::Dialog,
    failure::{can_retry, is_unsure},
    modal::Modal,
    parts::{Button, ButtonKind},
};

/// O que o pedaço precisa da tela.
pub(crate) struct CsvWork {
    pub(super) modal: Modal,
    /// O conteúdo da janela.
    pub(super) body: RwSignal<Option<ViewFn>>,
    /// Os locais da lista.
    pub(super) edits: Edits,
    pub(super) changes: Changes,
    /// Põe na fila da página.
    pub(super) push: fn(Errand),
    /// A janela de editar as cartas.
    pub(super) cards: fn(CardWork) -> AnyView,
    pub(super) stores: ImportStores,
}

/// O que a janela mostra.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Pick,
    Read,
    Check,
    Search,
    /// O que ficou por resolver das edições.
    Unsolved,
    Goal,
    /// A coleção já tem cartas, e o banco pergunta antes de gravar.
    Ask,
    Save,
    Failed,
    End,
}

/// Para onde vão as cartas.
#[derive(Clone)]
enum Target {
    /// Um local com este nome, que ainda pode não existir.
    Named(String),
    /// Este, com o nome dele. `None` é "Sem local".
    Known(Option<LocationId>, String),
}

/// Uma importação, do sim da pessoa até a resposta do banco. Repetida, é a mesma, e nada se soma
/// duas vezes.
#[derive(Clone)]
struct Attempt {
    id: ImportId,
    /// Ainda sem o local.
    cards: Arc<Vec<CsvCard>>,
    target: Target,
    /// O local, depois que se sabe qual é.
    place: Option<LocationId>,
    /// A pergunta a que a pessoa disse sim, e quantas vezes o banco tinha saído até então.
    accepted: Option<(ImportTotals, ImportOverlap, u32)>,
    /// Quantas vezes o banco tinha saído quando esta foi a ele pela última vez.
    lost: u32,
    /// Já foi ao banco, e não se sabe se entrou.
    is_unsure: bool,
}

impl Attempt {
    fn located(&self, place: Option<&LocationId>) -> Vec<CsvCard> {
        let mut cards = Vec::clone(&self.cards);
        for card in &mut cards {
            card.card.location = place.cloned();
        }
        cards
    }

    /// "em "Caixa"", ou "em "Sem local"".
    fn place_name(&self) -> String {
        format!("em \"{}\"", self.target.name())
    }

    async fn send(&mut self, bank: &Bank, store: &dyn CollectionImport) -> Result<CsvAnswer, Stop> {
        let send = |cards, confirmation: Option<ImportConfirmation>| {
            store.import_csv(self.id.clone(), cards, confirmation)
        };
        let lost = bank.changes.lost.get_untracked();
        self.lost = lost;
        if self.is_unsure {
            // A que pode ter entrado se repete igual. Só o nome do local se diz como está agora.
            if let Some(place) = &self.place {
                let shelves = bank.store.shelves().await?;
                if let Some(now) = shelves.locations.into_iter().find(|one| one.id == *place) {
                    self.target.rename(now.name);
                }
            }
        } else {
            // O sim de antes de o banco sair não vale mais: a coleção pode ser outra.
            let is_accepted = self.accepted.is_some_and(|(_, _, at)| at == lost);
            if !is_accepted || matches!(self.target, Target::Known(Some(_), _)) {
                let shelves = bank.store.shelves().await?;
                self.target.check(&shelves)?;
                // A pergunta vem antes de o local nascer. Vazia, a coleção não tem o que perguntar.
                if !is_accepted && shelves.all.copies + shelves.all.proxies > 0 {
                    return Ok(send(self.located(None), None).await?);
                }
            }
            self.place = match &self.target {
                Target::Known(place, _) => place.clone(),
                // O nome que já existe devolve o local que o tem.
                Target::Named(name) => Some(bank.store.create_location(name.clone()).await?.id),
            };
            // O banco saiu e voltou enquanto se conferia.
            if bank.changes.lost.get_untracked() != lost {
                return Err(StoreError::InUse.into());
            }
        }
        let cards = self.located(self.place.as_ref());
        let was_unsure = std::mem::replace(&mut self.is_unsure, true);
        let mut answer = store.import_csv(self.id.clone(), cards.clone(), None).await;
        if let Ok(CsvAnswer::Ask(question)) = &answer {
            let lost = bank.changes.lost.get_untracked();
            let now = (question.new, question.is_here, lost);
            // É a pergunta a que ela já respondeu: agora o arquivo vai com o local.
            if self.accepted == Some(now) {
                let yes = Some(question.confirmation.clone());
                answer = store.import_csv(self.id.clone(), cards, yes).await;
            }
        }
        self.is_unsure = match &answer {
            Ok(_) => false,
            Err(error) if is_unsure(error) => true,
            // O banco vê se esta tentativa já entrou antes de olhar as linhas: a recusa delas prova
            // que a primeira não entrou.
            Err(error) => was_unsure && can_retry(error),
        };
        match answer {
            Err(StoreError::NotFound) => Err(self.target.gone()),
            answer => Ok(answer?),
        }
    }
}

/// Por que a importação não foi ao fim.
enum Stop {
    Bank(StoreError),
    /// O local não é mais o que a tela mostrou: por quê.
    Place(String),
}

impl From<StoreError> for Stop {
    fn from(error: StoreError) -> Self {
        Self::Bank(error)
    }
}

impl Target {
    fn name(&self) -> &str {
        match self {
            Self::Named(name) | Self::Known(_, name) => name,
        }
    }

    fn rename(&mut self, now: String) {
        match self {
            Self::Named(name) | Self::Known(_, name) => *name = now,
        }
    }

    /// O local escolhido ainda é o que a tela mostrou?
    fn check(&self, shelves: &Shelves) -> Result<(), Stop> {
        let Self::Known(Some(id), name) = self else {
            return Ok(());
        };
        match shelves.locations.iter().find(|one| one.id == *id) {
            Some(now) if now.name == *name => Ok(()),
            Some(now) => Err(Stop::Place(format!(
                "Nada foi importado. O local \"{name}\" agora se chama \"{}\". Confira para onde vão as cartas.",
                now.name
            ))),
            None => Err(self.gone()),
        }
    }

    fn gone(&self) -> Stop {
        Stop::Place(format!(
            "Nada foi importado. O local \"{}\" não existe mais. Confira para onde vão as cartas.",
            self.name()
        ))
    }
}

/// O que do arquivo não foi ao banco.
struct Left {
    /// As de que não se soube a edição.
    lines: Vec<CsvLeft>,
    /// As que a leitura recusou.
    unread: Vec<String>,
}

/// Como acabou.
struct End {
    title: &'static str,
    /// As que entraram sem edição.
    loose: Vec<Loose>,
    lines: Vec<String>,
    /// Alguma entrou?
    has_cards: bool,
    /// Com o motivo.
    refused: Vec<String>,
    /// As linhas que a leitura recusou.
    unread: Vec<String>,
}

#[derive(Clone, Copy)]
struct Csv {
    modal: Modal,
    /// A pergunta antes de largar o arquivo.
    leaving: Modal,
    push: fn(Errand),
    stores: StoredValue<ImportStores, LocalStorage>,
    edits: Edits,
    notices: Notices,
    data: CardData,
    step: RwSignal<Step>,
    /// Por que é preciso escolher de novo, ou por que não gravou.
    problem: RwSignal<String>,
    /// Muda a cada arquivo: o que ainda se lê de um que a pessoa largou não vale.
    turn: StoredValue<u32>,
    /// O arquivo que se lê agora.
    reader: StoredValue<Option<ReadableStreamDefaultReader>, LocalStorage>,
    file: StoredValue<Option<(String, CsvFile)>>,
    /// As linhas que se importam agora, e a resposta de cada uma.
    rows: StoredValue<Vec<CsvRow>>,
    answers: StoredValue<Vec<CsvFound>>,
    cards: StoredValue<CsvCards>,
    /// As linhas que se perguntam.
    job: RwSignal<Option<Vec<usize>>>,
    progress: RwSignal<Progress>,
    /// As que ficaram sem resposta entram como estão no arquivo.
    takes_left: RwSignal<bool>,
    goal: Goal,
    /// O nome do local novo.
    name: RwSignal<String>,
    attempt: StoredValue<Option<Attempt>>,
    question: StoredValue<Option<CsvQuestion>>,
    end: StoredValue<Option<End>>,
    choice: Choice,
}

/// Na lista de destinos, o que não é nenhum dos locais.
const NEW: Place = Place::Everywhere;

/// Até onde vai o nome sugerido, em letras.
const LONGEST: usize = 60;

/// O nome do arquivo sem a extensão, ou o dia, se ele não diz nada.
fn suggested(file: &str, day: &str) -> String {
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    let stem: String = stem.trim().chars().take(LONGEST).collect();
    let stem = stem.trim();
    if stem.is_empty() {
        format!("Importado em {day}")
    } else {
        stem.to_owned()
    }
}

/// Pode entrar sem a resposta? A que tem id vale por ele, e a que o Scryfall recusa daria sempre o
/// mesmo.
fn can_go_unchecked(CsvLeft { row, error }: &CsvLeft) -> bool {
    row.printing_id().is_some() || matches!(error, Some(SearchError::Failed(_)))
}

fn amount_of<'a>(cards: impl Iterator<Item = &'a CsvCard>) -> String {
    let (mut real, mut proxies) = (0, 0);
    for CsvCard { card, .. } in cards {
        *(if card.proxy { &mut proxies } else { &mut real }) += u64::from(card.quantity);
    }
    amount(real, proxies)
}

/// O que a pergunta diz.
fn question_text(question: &CsvQuestion) -> String {
    let all = question.new.collection_copies;
    let here = question.is_here.collection_copies;
    let copies = count(all, "cópia", "cópias");
    match here {
        0 => format!(
            "Sua coleção já tem cartas, mas nenhuma igual às deste arquivo. Se continuar, {} a ela.",
            if all == 1 {
                "1 cópia se soma".to_owned()
            } else {
                format!("{copies} se somam")
            }
        ),
        1 if all == 1 => {
            "A cópia deste arquivo já está na sua coleção. Se continuar, ela fica em dobro."
                .to_owned()
        }
        here if here == all => format!(
            "As {copies} deste arquivo já estão na sua coleção. Se continuar, elas ficam em dobro."
        ),
        1 => format!(
            "1 das {copies} deste arquivo já está na sua coleção. Se continuar, ela fica em dobro."
        ),
        here => format!(
            "{} das {copies} deste arquivo já estão na sua coleção. Se continuar, elas ficam em dobro.",
            crate::browser::grouped(here)
        ),
    }
}

impl Csv {
    /// Troca o que a janela mostra. O toque que sobra não vale no que aparece debaixo dele.
    fn go(self, step: Step) {
        if self.step.try_get_untracked().is_some() {
            quiet();
            self.step.set(step);
        }
    }

    fn is_holding(step: Step) -> bool {
        matches!(
            step,
            Step::Read | Step::Check | Step::Search | Step::Unsolved | Step::Goal | Step::Ask
        )
    }

    /// Lê o arquivo escolhido.
    fn start(self, file: web_sys::File) {
        if self.step.get_untracked() != Step::Pick {
            return;
        }
        self.turn.update_value(|turn| *turn += 1);
        let turn = self.turn.get_value();
        self.problem.set(String::new());
        self.go(Step::Read);
        spawn_local(async move {
            // A frase aparece antes de o arquivo grande prender a página.
            rest(Duration::from_millis(50)).await;
            let is_wanted = || self.turn.try_get_value() == Some(turn);
            if !is_wanted() {
                return;
            }
            let reader = open_file(&file);
            self.reader.set_value(Some(reader.clone()));
            let read = read_file(&reader, is_wanted).await;
            if !is_wanted() {
                return;
            }
            self.reader.set_value(None);
            match read {
                Ok(read) => {
                    let name = file.name();
                    self.name.set(suggested(&name, &today()));
                    self.goal.place.set(NEW);
                    self.file.set_value(Some((name, read)));
                    self.go(Step::Check);
                }
                Err(problem) => {
                    self.problem.set(problem.to_owned());
                    self.go(Step::Pick);
                }
            }
        });
    }

    /// Para a leitura, para não segurar a nuvem de onde o arquivo vem.
    fn stop_reading(self) {
        self.turn.update_value(|turn| *turn += 1);
        let reader = self.reader.try_update_value(Option::take);
        if let Some(reader) = reader.flatten() {
            // Ninguém espera pela resposta, e o erro já não diz nada a quem desistiu.
            spawn_local(async move {
                let _ = JsFuture::from(reader.cancel()).await;
            });
        }
    }

    /// Larga o arquivo. Nada dele entrou.
    fn drop_file(self) {
        self.stop_reading();
        self.stop_search();
        self.problem.set(String::new());
        self.file.set_value(None);
        self.rows.set_value(Vec::new());
        self.answers.set_value(Vec::new());
        self.cards.set_value(CsvCards::default());
        self.takes_left.set(false);
        self.attempt.set_value(None);
        self.question.set_value(None);
        self.end.set_value(None);
        self.choice.restart(None, Place::Unplaced);
        self.go(Step::Pick);
    }

    fn search_file(self) {
        let rows = self
            .file
            .with_value(|file| file.as_ref().map(|(_, file)| file.parsed.rows.clone()));
        self.search_rows(rows.unwrap_or_default());
    }

    fn search_rows(self, rows: Vec<CsvRow>) {
        let unknown = CsvFound::Unreached(SearchError::Offline);
        self.answers.set_value(vec![unknown; rows.len()]);
        let all = (0..rows.len()).collect();
        self.rows.set_value(rows);
        self.takes_left.set(false);
        self.look_up(all);
    }

    /// Pergunta a edição destas linhas.
    fn look_up(self, at: Vec<usize>) {
        self.progress.set(Progress {
            done: 0,
            total: at.len(),
        });
        // As duas dividiriam a mesma fila de pedidos, e cada uma demoraria o dobro.
        self.data.hold();
        self.job.set(Some(at));
        self.go(Step::Search);
    }

    fn stop_search(self) {
        self.job.set(None);
        self.data.release();
    }

    /// As que ficaram sem resposta, pela posição.
    fn unreached(self) -> Vec<usize> {
        self.answers.with_value(|answers| {
            let is_left = |found: &CsvFound| matches!(found, CsvFound::Unreached(_));
            let answers = answers.iter().enumerate();
            let left = answers.filter(|(_, found)| is_left(found));
            left.map(|(at, _)| at).collect()
        })
    }

    /// As respostas chegaram.
    fn settle(self, at: &[usize], found: Vec<CsvFound>) {
        self.answers.update_value(|answers| {
            for (at, found) in at.iter().zip(found) {
                answers[*at] = found;
            }
        });
        let cards = self.rows.with_value(|rows| {
            self.answers
                .with_value(|found| csv_cards(rows, found, None))
        });
        let has_doubts = !cards.left.is_empty()
            || self
                .rows
                .with_value(|rows| !unsolved(rows, &cards).is_empty());
        self.cards.set_value(cards);
        self.stop_search();
        self.go(if has_doubts {
            Step::Unsolved
        } else {
            Step::Goal
        });
    }

    /// O que vai ao banco, com as que a pessoa mandou entrar como estão.
    fn chosen(self) -> Vec<CsvCard> {
        let takes_left = self.takes_left.get();
        self.cards.with_value(|cards| {
            let left = cards.left.iter();
            let left = left.filter(|left| takes_left && can_go_unchecked(left));
            let left = left.map(|left| left.row.unchecked(None));
            cards.cards.iter().cloned().chain(left).collect()
        })
    }

    /// As que entraram sem edição.
    fn loose(self, sent: &[CsvCard], entered: &[ImportedLine]) -> Vec<Loose> {
        let takes_left = self.takes_left.get_untracked();
        let (rows, answers) = (self.rows.read_value(), self.answers.read_value());
        let cards = self.cards.read_value();
        // Na ordem de [`Csv::chosen`].
        let known = rows.iter().zip(&*answers);
        let known = known.filter(|(_, found)| !matches!(found, CsvFound::Unreached(_)));
        let left = cards.left.iter();
        let left = left.filter(|left| takes_left && can_go_unchecked(left));
        let sent_rows = known.map(|(row, _)| row).chain(left.map(|left| &left.row));
        loose(sent, entered, sent_rows, &cards)
    }

    /// As que ficam de fora.
    fn left_out(self) -> Vec<CsvLeft> {
        let takes_left = self.takes_left.get_untracked();
        self.cards.with_value(|cards| {
            let left = cards.left.iter();
            let left = left.filter(|left| !(takes_left && can_go_unchecked(left)));
            left.cloned().collect()
        })
    }

    /// As linhas que a leitura recusou. Quem importa depois as que ficaram de fora já as viu.
    fn unread(self) -> Vec<String> {
        self.file
            .with_value(|file| {
                let (_, file) = file.as_ref()?;
                Some(file.refused())
            })
            .unwrap_or_default()
    }

    fn target(self) -> Option<Target> {
        let (place, name) = self.goal.chosen()?;
        Some(match place {
            Place::Location(id) => Target::Known(Some(id), name),
            Place::Unplaced => Target::Known(None, name),
            Place::Everywhere => {
                let name = self.name.read().trim().to_owned();
                if name.is_empty() {
                    return None;
                }
                Target::Named(name)
            }
        })
    }

    /// Confirmou a lista e o destino: nasce a tentativa.
    fn confirm(self) {
        let Some(target) = untrack(|| self.target()) else {
            return;
        };
        self.attempt.set_value(Some(Attempt {
            id: new_attempt(),
            cards: Arc::new(untrack(|| self.chosen())),
            target,
            place: None,
            accepted: None,
            lost: 0,
            is_unsure: false,
        }));
        self.save(Step::Goal);
    }

    /// Disse sim à pergunta.
    fn accept(self) {
        let asked = self
            .question
            .with_value(|question| Some((question.as_ref()?.new, question.as_ref()?.is_here)));
        self.attempt.update_value(|attempt| {
            if let Some(attempt) = attempt {
                // De quando a pergunta veio, e não de agora: se o banco saiu depois, pergunta-se
                // outra vez.
                attempt.accepted = asked.map(|(new, is_here)| (new, is_here, attempt.lost));
            }
        });
        self.save(Step::Ask);
    }

    /// `from` é o passo do botão: o segundo toque da mesma hora chega antes de ele sair da página.
    fn save(self, from: Step) {
        let Some(mut attempt) = self.attempt.get_value() else {
            return;
        };
        if self.step.get_untracked() != from {
            return;
        }
        self.problem.set(String::new());
        self.go(Step::Save);
        self.notices.access.revive();
        let store = self.stores.with_value(|stores| stores.cards.clone());
        let left = Left {
            lines: self.left_out(),
            unread: self.unread(),
        };
        (self.push)(Errand {
            targets: Arc::default(),
            run: Box::new(move |bank| {
                Box::pin(async move {
                    let answer = attempt.send(&bank, &*store).await;
                    self.finish(attempt, answer, &left)
                })
            }),
        });
    }

    fn finish(self, attempt: Attempt, answer: Result<CsvAnswer, Stop>, left: &Left) -> Effects {
        let failure = self.notices.failure;
        let is_here = self.step.try_get_untracked().is_some();
        let tell = |text: String| {
            failure.say(
                "Importar arquivo",
                String::new(),
                Arc::default(),
                text,
                None,
                None,
            );
        };
        match answer {
            Ok(CsvAnswer::Done(imported)) => {
                let done = self.show_end(&attempt, imported, left);
                self.data.check();
                Effects::Moved(Some(done))
            }
            Ok(CsvAnswer::Ask(question)) => {
                if is_here {
                    self.attempt.set_value(Some(attempt));
                    self.question.set_value(Some(question));
                    self.go(Step::Ask);
                } else {
                    tell("Nada foi importado: a tela fechou antes da pergunta.".to_owned());
                }
                Effects::Nothing
            }
            Err(Stop::Place(text)) => {
                if is_here {
                    self.attempt.set_value(None);
                    self.problem.set(text);
                    self.go(Step::Goal);
                } else {
                    tell(text);
                }
                // Os locais da tela podem ser os de antes.
                Effects::Stale
            }
            Err(Stop::Bank(error)) => {
                let is_known = !attempt.is_unsure;
                let text = failure.why(&error, is_known);
                if !is_here {
                    tell(text);
                } else if is_known && !can_retry(&error) {
                    // Repetir daria o mesmo: o local, por exemplo, pode ter saído.
                    self.attempt.set_value(None);
                    self.problem.set(text);
                    self.go(Step::Goal);
                } else {
                    self.attempt.set_value(Some(attempt));
                    self.problem.set(text);
                    self.go(Step::Failed);
                }
                if is_known {
                    Effects::Nothing
                } else {
                    Effects::Moved(None)
                }
            }
        }
    }

    /// Mostra como acabou, e diz o que a barra da tela passa a dizer.
    fn show_end(self, attempt: &Attempt, imported: Imported, left: &Left) -> Done {
        let Imported {
            lines,
            is_repeated,
            written: CollectionWritten { undo, shelves, .. },
        } = imported;
        // A que já tinha entrado: o local pode ter saído depois dela, e as cartas foram soltas.
        let is_gone = attempt.place.as_ref().is_some_and(|place| {
            let mut locations = shelves.locations.iter();
            is_repeated && !locations.any(|one| one.id == *place)
        });
        let place = attempt.place.clone().filter(|_| !is_gone);
        let is_here = self.step.try_get_untracked().is_some();
        let loose = if is_here {
            self.loose(&attempt.cards, &lines)
        } else {
            Vec::new()
        };
        let (mut entered, mut refused) = (Vec::new(), Vec::new());
        for (card, line) in attempt.cards.iter().zip(lines) {
            match line {
                ImportedLine::Added(_) => entered.push(card),
                ImportedLine::Refused(why) => refused.push(format!("{} ({why})", card.card.name)),
            }
        }
        let Left { lines, unread } = left;
        let is_partial = !refused.is_empty() || !lines.is_empty() || !unread.is_empty();
        let what = amount_of(entered.iter().copied());
        let (name, at) = (attempt.target.name(), attempt.place_name());
        let mut said = Vec::new();
        if is_repeated {
            said.push(
                "Já tinha entrado na primeira tentativa. Nada foi somado de novo.".to_owned(),
            );
        }
        said.push(if entered.is_empty() {
            "Nenhuma carta entrou.".to_owned()
        } else if is_gone {
            format!(
                "Na coleção: {what}. O local \"{name}\" não existe mais: o que estava nele foi para \"Sem local\"."
            )
        } else {
            format!("Na coleção: {what}, {at}.")
        });
        let title = if is_partial {
            "Importado em parte"
        } else {
            "Importado"
        };
        let words = Words {
            done: if is_gone {
                format!("{title}: {what}. O local \"{name}\" não existe mais")
            } else {
                format!("{title}: {what}, {at}")
            },
            undone: format!("{what} fora da coleção"),
        };
        if is_here {
            let at = place.clone().map_or(Place::Unplaced, Place::Location);
            self.choice.restart(Some(attempt.id.clone()), at);
            self.attempt.set_value(None);
            self.question.set_value(None);
            self.end.set_value(Some(End {
                title,
                has_cards: !entered.is_empty(),
                loose,
                lines: said,
                refused,
                unread: unread.clone(),
            }));
            // As que ficaram de fora vão depois para o mesmo local.
            if let (Target::Named(_), Some(place)) = (&attempt.target, place) {
                self.goal.place.set(Place::Location(place));
            }
            self.go(Step::End);
        }
        Done::imported(words, undo, attempt.id.clone())
    }

    /// Importa só as que ficaram de fora, com outra tentativa.
    fn import_left(self) {
        let left = self.left_out();
        self.end.set_value(None);
        self.choice.restart(None, Place::Unplaced);
        self.file.set_value(None);
        self.search_rows(left.into_iter().map(|left| left.row).collect());
    }

    /// A janela fechou.
    fn on_closed(self) {
        match self.step.get_untracked() {
            Step::Save => self.modal.open(),
            Step::End => self.drop_file(),
            step if Self::is_holding(step) => self.leaving.open(),
            _ => {}
        }
    }
}

fn state(work: CsvWork) -> Csv {
    let choice = Choice::new(work.edits, work.changes, work.push, work.cards);
    let CsvWork {
        modal,
        edits,
        push,
        stores,
        ..
    } = work;
    let first = vec![(NEW, "Local novo".to_owned())];
    Csv {
        modal,
        leaving: Modal::new(),
        push,
        stores: StoredValue::new_local(stores),
        edits,
        notices: expect_context(),
        data: expect_context(),
        step: RwSignal::new(Step::Pick),
        problem: RwSignal::new(String::new()),
        turn: StoredValue::new(0),
        reader: StoredValue::new_local(None),
        file: StoredValue::new(None),
        rows: StoredValue::new(Vec::new()),
        answers: StoredValue::new(Vec::new()),
        cards: StoredValue::new(CsvCards::default()),
        job: RwSignal::new(None),
        progress: RwSignal::new(Progress::default()),
        takes_left: RwSignal::new(false),
        goal: Goal::new("Para onde vão as cartas", edits.shelves, NEW, first),
        name: RwSignal::new(String::new()),
        attempt: StoredValue::new(None),
        question: StoredValue::new(None),
        end: StoredValue::new(None),
        choice,
    }
}

/// Pergunta ao Scryfall o que [`Csv::job`] pede.
fn follow_job(csv: &Csv, changes: Changes) {
    let csv = *csv;
    // A busca das fichas larga a fila no passo seguinte dela.
    let is_clear = Memo::new(move |_| changes.fetching.get() == 0);
    // Trocar ou tirar o pedido larga o anterior: é assim que ele se cancela.
    Effect::new(move || {
        let Some(at) = csv.job.get().filter(|_| is_clear.get()) else {
            return;
        };
        let rows = csv.rows.with_value(|rows| {
            let rows = at.iter().filter_map(|at| rows.get(*at));
            rows.cloned().collect()
        });
        let progress = move |now| {
            let _ = csv.progress.try_set(now);
        };
        let search = csv.stores.with_value(|stores| stores.search.clone());
        ask(search.resolve_csv(rows, Box::new(progress)), move |found| {
            csv.settle(&at, found);
        });
    });
}

/// O conteúdo da janela, o campo do arquivo e a pergunta antes de o largar.
pub(crate) fn csv_work(work: CsvWork) -> AnyView {
    let CsvWork {
        modal,
        body,
        changes,
        ..
    } = work;
    let csv = state(work);
    on_cleanup(move || {
        csv.stop_reading();
        csv.data.release();
    });
    follow_job(&csv, changes);
    modal.on_closed(move || csv.on_closed());
    // Só a resposta "largar" larga o arquivo: fechar a pergunta volta a ele.
    csv.leaving.on_closed(move || {
        let is_over = csv.step.get_untracked() == Step::Pick;
        if !is_over || !csv.problem.read_untracked().is_empty() {
            modal.open();
        }
    });
    // Fora da janela: o WebView 113 a fecharia junto com a escolha do arquivo, quando a pessoa
    // desiste dela.
    let field = NodeRef::<html::Input>::new();
    let picked = move |_: ev::Event| {
        let Some(field) = field.get_untracked() else {
            return;
        };
        let file = field.files().and_then(|files| files.get(0));
        // Sem isto, escolher de novo o mesmo arquivo não avisa ninguém.
        field.set_value("");
        if let Some(file) = file {
            if !untrack(|| modal.is_open()) {
                modal.open();
            }
            csv.start(file);
        }
    };
    let content = move || match csv.step.get() {
        Step::Pick => pick(&csv, field),
        Step::Read => wait("Lendo o arquivo", vec![cancel(&csv)]),
        Step::Check => check(&csv),
        Step::Search => searching(&csv),
        Step::Unsolved => unsolved_page(&csv),
        Step::Goal => goal_page(&csv),
        Step::Ask => ask_page(&csv),
        Step::Save => wait("Gravando. Não feche o Grimório", Vec::new()),
        Step::Failed => failed(&csv),
        Step::End => end_page(&csv),
    };
    // O Enter segurado não vale no passo seguinte: só o que se aperta.
    let on_key = move |event: ev::KeyboardEvent| {
        if event.repeat() && event.key() == "Enter" {
            event.prevent_default();
        }
    };
    let inside = move || {
        view! {
            <div class="place-work" on:keydown:capture=on_key>
                {content}
            </div>
        }
    };
    body.set(Some(inside.into()));
    let drop_it = move || {
        csv.drop_file();
        csv.leaving.close();
    };
    view! {
        <input
            node_ref=field
            type="file"
            class="unseen"
            data-csv-field=""
            tabindex="-1"
            aria-hidden="true"
            on:change=picked
        />
        {csv.choice.window()}
        <Dialog modal=csv.leaving title="Largar este arquivo?">
            <p class="dialog-message">"O que ainda não foi gravado não entra."</p>
            <div class="dialog-buttons">
                <Button kind=ButtonKind::Ghost on_click=move || csv.leaving.close()>
                    "Continuar"
                </Button>
                <Button kind=ButtonKind::Danger on_click=drop_it>
                    "Largar"
                </Button>
            </div>
        </Dialog>
    }
    .into_any()
}

fn action(kind: ButtonKind, label: &str, run: impl Fn() + Send + Sync + 'static) -> AnyView {
    button(kind, label.to_owned(), Callback::new(move |()| run()))
}

fn cancel(csv: &Csv) -> AnyView {
    let csv = *csv;
    action(ButtonKind::Ghost, "Cancelar", move || {
        csv.drop_file();
        csv.modal.close();
    })
}

/// Os botões, à vista também com uma lista comprida.
fn foot(buttons: Vec<AnyView>) -> AnyView {
    view! { <div class="check-foot">{notices_here()} {row(buttons)}</div> }.into_any()
}

fn wait(label: &'static str, buttons: Vec<AnyView>) -> AnyView {
    let mut parts = vec![say("backup-wait", &format!("{label}…")), notices_here()];
    if !buttons.is_empty() {
        parts.push(row(buttons));
    }
    page(label, parts)
}

fn trouble(csv: &Csv) -> AnyView {
    let csv = *csv;
    view! {
        <p class="check-failed" role="alert">
            {csv.problem}
        </p>
    }
    .into_any()
}

/// Quantas linhas de uma lista aparecem de início, e quantas a mais a cada toque.
const FEW: usize = 5;
const MORE: usize = 200;

fn notice(Notice { title, lines }: Notice) -> AnyView {
    let shown = RwSignal::new(FEW);
    let total = lines.len();
    let lines = StoredValue::new(lines);
    let inside = move || {
        let shown = shown.get();
        lines.with_value(|lines| {
            let lines = lines.iter().take(shown).cloned();
            list("check-warnings", lines.collect())
        })
    };
    view! {
        <div>
            <h3 class="backup-title">{title}</h3>
            {inside}
            {more(shown, total)}
        </div>
    }
    .into_any()
}

fn more(shown: RwSignal<usize>, total: usize) -> AnyView {
    let button = move || {
        (shown.get() < total).then(|| {
            let left = count((total - shown.get()) as u64, "linha", "linhas");
            action(
                ButtonKind::Outline,
                &format!("Mostrar mais: faltam {left}"),
                move || {
                    shown.update(|shown| *shown += MORE);
                },
            )
        })
    };
    button.into_any()
}

/// As que entraram sem edição, cada uma com o botão que a escolhe.
fn loose_part(csv: &Csv, all: Vec<Loose>) -> AnyView {
    let choice = csv.choice;
    let shown = RwSignal::new(FEW);
    let total = all.len();
    let title = count(
        total as u64,
        "carta entrou sem edição",
        "cartas entraram sem edição",
    );
    let all = StoredValue::new(all);
    let rows = move || {
        let shown = shown.get();
        all.with_value(|all| {
            let rows = all.iter().take(shown).cloned();
            rows.map(|line| choice.row(line)).collect_view()
        })
    };
    view! {
        <div>
            <h3 class="backup-title">{title}</h3>
            <p class="deck-hint">
                "Escolha a edição agora ou depois: elas ficam marcadas na coleção."
            </p>
            <ul class="card-list">{rows}</ul>
            {more(shown, total)}
        </div>
    }
    .into_any()
}

/// Como desfazer. O desfazer pode sair com a janela aberta, se o banco cai.
fn undo_hint(csv: &Csv, has_loose: bool) -> AnyView {
    let choice = csv.choice;
    let text = move || match (choice.has_undo(), has_loose) {
        (false, _) => "Esta importação não dá para desfazer.",
        (true, false) => {
            "Para desfazer, feche esta janela e toque em \"Desfazer\" antes de sair da tela Coleção."
        }
        (true, true) => {
            "Para desfazer tudo, também as edições que você escolher aqui, feche esta janela e toque em \"Desfazer\" antes de sair da tela Coleção."
        }
    };
    view! { <p>{text}</p> }.into_any()
}

fn pick(csv: &Csv, field: NodeRef<html::Input>) -> AnyView {
    let csv = *csv;
    let choose = move || {
        if let Some(field) = field.get_untracked() {
            field.click();
        }
    };
    page(
        "Escolher o arquivo",
        vec![
            trouble(&csv),
            say(
                "",
                "Traga uma coleção de um arquivo CSV, como o que o Moxfield, o Archidekt e o próprio Grimório exportam.",
            ),
            say(
                "deck-hint",
                "Antes de gravar, você confere o que foi lido e escolhe o local. Se o arquivo está na nuvem ou numa mensagem, baixe-o antes.",
            ),
            notices_here(),
            row(vec![
                action(ButtonKind::Ghost, "Cancelar", move || csv.modal.close()),
                action(ButtonKind::Primary, "Escolher arquivo", choose),
            ]),
        ],
    )
}

fn check(csv: &Csv) -> AnyView {
    let csv = *csv;
    let mut parts = Vec::new();
    let mut has_cards = false;
    csv.file.with_value(|file| {
        if let Some((name, file)) = file {
            has_cards = file.has_cards();
            parts.push(say("file-name", name));
            parts.push(say("", &file.size()));
            parts.extend(file.notices().into_iter().map(notice));
        }
    });
    let other = action(
        if has_cards {
            ButtonKind::Ghost
        } else {
            ButtonKind::Primary
        },
        "Escolher outro",
        move || csv.drop_file(),
    );
    let mut buttons = vec![cancel(&csv), other];
    if has_cards {
        buttons.push(action(ButtonKind::Primary, "Continuar", move || {
            if csv.step.get_untracked() == Step::Check {
                csv.search_file();
            }
        }));
    }
    parts.push(foot(buttons));
    page("O que há no arquivo", parts)
}

fn searching(csv: &Csv) -> AnyView {
    let csv = *csv;
    let text = move || {
        let Progress { done, total } = csv.progress.get();
        format!(
            "Procurando as edições: {} de {}",
            crate::browser::grouped(done as u64),
            count(total as u64, "linha", "linhas")
        )
    };
    let bar = view! {
        <p>{text}</p>
        <progress
            aria-label="Quanto já foi procurado"
            max=move || csv.progress.get().total.max(1).to_string()
            prop:value=move || csv.progress.get().done.to_string()
        ></progress>
    };
    let stop = move || {
        // As que ficaram de fora de um arquivo que já entrou não têm passo antes.
        if csv.file.with_value(Option::is_none) {
            csv.drop_file();
            csv.modal.close();
        } else {
            csv.stop_search();
            csv.go(Step::Check);
        }
    };
    page(
        "Procurando as edições",
        vec![
            bar.into_any(),
            say(
                "deck-hint",
                "Um arquivo grande pode levar alguns minutos. Nada foi gravado ainda.",
            ),
            notices_here(),
            row(vec![action(ButtonKind::Outline, "Cancelar", stop)]),
        ],
    )
}

fn unsolved_page(csv: &Csv) -> AnyView {
    let csv = *csv;
    let mut parts = Vec::new();
    let (left, unchecked) = csv.cards.with_value(|cards| {
        let left = left_lines(&cards.left);
        let unchecked = cards.left.iter().filter(|left| can_go_unchecked(left));
        (left, unchecked.count())
    });
    let has_left = !left.is_empty();
    if has_left {
        let title = count(
            left.len() as u64,
            "linha fica de fora: não consegui conferir a edição",
            "linhas ficam de fora: não consegui conferir a edição",
        );
        parts.push(notice(Notice { title, lines: left }));
    }
    if unchecked > 0 {
        let label = count(
            unchecked as u64,
            "linha entra mesmo assim, sem conferir: vale o id do arquivo ou, sem ele, só o nome",
            "linhas entram mesmo assim, sem conferir: vale o id do arquivo ou, sem ele, só o nome",
        );
        parts.push(
            view! {
                <label class="backup-choice">
                    <input
                        type="checkbox"
                        prop:checked=csv.takes_left
                        on:change:target=move |event| csv.takes_left.set(event.target().checked())
                    />
                    {label}
                </label>
            }
            .into_any(),
        );
    }
    let notices = csv
        .rows
        .with_value(|rows| csv.cards.with_value(|cards| unsolved(rows, cards)));
    parts.extend(notices.into_iter().map(notice));
    let mut buttons = vec![cancel(&csv)];
    if has_left {
        buttons.push(action(ButtonKind::Outline, "Tentar de novo", move || {
            if csv.step.get_untracked() == Step::Unsolved {
                csv.look_up(csv.unreached());
            }
        }));
    }
    let can = Memo::new(move |_| !csv.chosen().is_empty());
    buttons.push(still("Continuar", can.into(), move || {
        if csv.step.get_untracked() == Step::Unsolved {
            csv.go(Step::Goal);
        }
    }));
    parts.push(foot(buttons));
    page("O que ficou por resolver", parts)
}

/// O botão que grava. Parado, ele continua com o foco: `disabled` o tiraria.
fn still(label: &str, can: Signal<bool>, run: impl Fn() + 'static) -> AnyView {
    let label = label.to_owned();
    view! {
        <button
            type="button"
            class="button primary"
            aria-disabled=move || (!can.get()).to_string()
            on:click=move |_| {
                if can.get_untracked() {
                    run();
                }
            }
        >
            {label}
        </button>
    }
    .into_any()
}

fn goal_page(csv: &Csv) -> AnyView {
    let csv = *csv;
    let is_new = Memo::new(move |_| *csv.goal.place.read() == NEW);
    // O nome de um que já existe não promete um novo.
    let taken = move || {
        let shelves = csv.edits.shelves.read();
        let name = csv.name.read();
        let found = named(&ready(&shelves)?.locations, &name, None)?;
        Some(format!(
            "Já existe um local chamado \"{}\": as cartas vão para ele.",
            found.name
        ))
    };
    let field = move || {
        is_new.get().then(|| {
            view! {
                <label class="field-label">
                    <span>"Nome do local novo"</span>
                    <input class="field" type="text" autocomplete="off" bind:value=csv.name/>
                </label>
                <p class="deck-hint" role="status">
                    {taken}
                </p>
            }
        })
    };
    let what = untrack(|| amount_of(csv.chosen().iter()));
    let left = csv.left_out().len();
    let can = Memo::new(move |_| csv.target().is_some());
    let mut parts = vec![trouble(&csv), csv.goal.picker(), field.into_any()];
    if left > 0 {
        parts.push(say(
            "deck-hint",
            &count(left as u64, "linha fica de fora.", "linhas ficam de fora."),
        ));
    }
    parts.push(foot(vec![
        cancel(&csv),
        still(&format!("Importar {what}"), can.into(), move || {
            if csv.step.get_untracked() == Step::Goal {
                csv.confirm();
            }
        }),
    ]));
    page("Para onde vão as cartas", parts)
}

fn ask_page(csv: &Csv) -> AnyView {
    let csv = *csv;
    let (text, is_all, is_any) = csv.question.with_value(|question| {
        question.as_ref().map_or_default(|question| {
            let here = question.is_here.collection_copies;
            let is_all = here > 0 && here == question.new.collection_copies;
            (question_text(question), is_all, here > 0)
        })
    });
    let is_again = csv.attempt.with_value(|attempt| {
        attempt
            .as_ref()
            .is_some_and(|attempt| attempt.accepted.is_some())
    });
    let yes = move || csv.accept();
    let back = move || {
        csv.attempt.set_value(None);
        csv.go(Step::Goal);
    };
    let buttons = if is_all {
        // Em destaque, o que não dobra a coleção.
        vec![
            action(ButtonKind::Outline, "Importar mesmo assim", yes),
            action(ButtonKind::Primary, "Não importar", move || {
                csv.drop_file();
                csv.modal.close();
            }),
        ]
    } else {
        let (kind, label) = if is_any {
            (ButtonKind::Danger, "Importar mesmo assim")
        } else {
            (ButtonKind::Primary, "Importar")
        };
        vec![
            action(ButtonKind::Ghost, "Voltar", back),
            action(kind, label, yes),
        ]
    };
    let mut parts = vec![say(if is_any { "check-failed" } else { "" }, &text)];
    if is_again {
        parts.push(say(
            "",
            "A coleção pode ter mudado desde a sua resposta. Confira de novo.",
        ));
    }
    parts.push(foot(buttons));
    page("Sua coleção já tem cartas", parts)
}

fn failed(csv: &Csv) -> AnyView {
    let csv = *csv;
    let is_unsure = csv
        .attempt
        .with_value(|attempt| attempt.as_ref().is_some_and(|attempt| attempt.is_unsure));
    let mut parts = vec![trouble(&csv)];
    let mut buttons = Vec::new();
    if is_unsure {
        parts.push(say(
            "",
            "Toque em \"Tentar de novo\" para saber. Se as cartas já entraram, nada se soma outra vez.",
        ));
        parts.push(say(
            "deck-hint",
            "Se preferir parar, largue o arquivo e olhe na coleção se as cartas entraram.",
        ));
        buttons.push(action(ButtonKind::Ghost, "Largar o arquivo", move || {
            csv.drop_file();
            csv.modal.close();
        }));
        buttons.push(action(ButtonKind::Ghost, "Fechar", move || {
            csv.modal.close();
        }));
    } else {
        buttons.push(action(ButtonKind::Ghost, "Voltar", move || {
            csv.attempt.set_value(None);
            csv.problem.set(String::new());
            csv.go(Step::Goal);
        }));
    }
    buttons.push(action(ButtonKind::Primary, "Tentar de novo", move || {
        csv.save(Step::Failed);
    }));
    parts.push(foot(buttons));
    page("Não consegui importar", parts)
}

fn end_page(csv: &Csv) -> AnyView {
    let csv = *csv;
    let mut parts = Vec::new();
    let mut title = "";
    csv.end.with_value(|end| {
        if let Some(end) = end {
            title = end.title;
            parts.push(view! { <h3 class="backup-title">{end.title}</h3> }.into_any());
            parts.extend(end.lines.iter().map(|line| say("", line)));
            if end.has_cards {
                parts.push(undo_hint(&csv, !end.loose.is_empty()));
            }
            if !end.refused.is_empty() {
                let lines = end.refused.clone();
                let title = count(
                    lines.len() as u64,
                    "linha não foi aceita",
                    "linhas não foram aceitas",
                );
                parts.push(notice(Notice { title, lines }));
            }
            if !end.unread.is_empty() {
                let lines = end.unread.clone();
                let title = count(
                    lines.len() as u64,
                    "linha do arquivo não entrou",
                    "linhas do arquivo não entraram",
                );
                parts.push(notice(Notice { title, lines }));
            }
        }
    });
    let left = left_lines(&csv.left_out());
    let has_left = !left.is_empty();
    if has_left {
        let title = count(
            left.len() as u64,
            "linha ficou de fora: não consegui conferir a edição",
            "linhas ficaram de fora: não consegui conferir a edição",
        );
        parts.push(notice(Notice { title, lines: left }));
    }
    let loose = csv
        .end
        .with_value(|end| end.as_ref().map(|end| end.loose.clone()));
    let loose = loose.unwrap_or_default();
    let unchecked = csv.cards.with_value(unchecked);
    if !loose.is_empty() || !unchecked.is_empty() {
        parts.push(say(
            "deck-hint",
            "O que está aqui embaixo some quando você fecha a janela.",
        ));
    }
    if !loose.is_empty() {
        parts.push(loose_part(&csv, loose));
    }
    parts.extend(unchecked.into_iter().map(notice));
    let mut buttons = vec![action(ButtonKind::Ghost, "Importar outro", move || {
        csv.drop_file();
    })];
    if has_left {
        buttons.push(action(
            ButtonKind::Outline,
            "Tentar as que ficaram de fora",
            move || {
                if csv.step.get_untracked() == Step::End {
                    csv.import_left();
                }
            },
        ));
    }
    buttons.push(action(ButtonKind::Primary, "Fechar", move || {
        csv.modal.close();
    }));
    parts.push(foot(buttons));
    page(title, parts)
}

#[cfg(test)]
mod tests {
    use grimorio_core::{
        collection::CsvQuestion,
        import::{ImportConfirmation, ImportOverlap, ImportTotals},
    };

    use super::{question_text, suggested};

    #[test]
    fn the_file_names_the_place() {
        let day = "2026-12-26";
        assert_eq!(suggested("Caixa vermelha.csv", day), "Caixa vermelha");
        assert_eq!(suggested("troca 1.2.csv", day), "troca 1.2");
        assert_eq!(suggested("coleção", day), "coleção");
        assert_eq!(suggested(" .csv", day), "Importado em 2026-12-26");
        assert_eq!(suggested(&"é".repeat(300), day).chars().count(), 60);
    }

    #[test]
    fn the_question_says_how_many_double() {
        let ask = |here, all| {
            question_text(&CsvQuestion {
                new: ImportTotals {
                    collection_copies: all,
                    ..ImportTotals::default()
                },
                is_here: ImportOverlap {
                    collection_copies: here,
                    ..ImportOverlap::default()
                },
                confirmation: ImportConfirmation::new("", ""),
            })
        };
        assert_eq!(
            ask(312, 400),
            "312 das 400 cópias deste arquivo já estão na sua coleção. Se continuar, elas ficam em dobro."
        );
        assert!(ask(1, 400).starts_with("1 das 400 cópias deste arquivo já está"));
        assert!(ask(1_400, 1_400).starts_with("As 1.400 cópias deste arquivo já estão"));
        assert!(ask(1, 1).starts_with("A cópia deste arquivo já está"));
        assert!(ask(0, 1).ends_with("Se continuar, 1 cópia se soma a ela."));
        assert!(ask(0, 9).ends_with("Se continuar, 9 cópias se somam a ela."));
    }
}
