//! Trazer os dados do Grimório atual: escolher o backup, mandá-lo ao banco em pedaços, ver o
//! que há nele, escolher o que entra, responder à pergunta do banco e ler o resumo.
//!
//! O estado vive com a tela, e não com a janela: fechá-la no meio pergunta antes de largar o
//! arquivo, e o resumo continua lá para quem a reabre.

use std::{
    cell::RefCell,
    rc::Rc,
    sync::atomic::{AtomicU32, Ordering},
    time::Duration,
};

use grimorio_core::{
    backup::{ATTEMPT_TAKEN, BackupAnswer, BackupEntered, BackupQuestion, BackupStore, MOST_BYTES},
    collection::ImportId,
    import::{ImportChoice, ImportDone, ImportTotals},
    storage::StoreError,
};
use js_sys::{Date, Promise};
use leptos::{
    ev, html,
    prelude::*,
    task::spawn_local,
    wasm_bindgen::JsValue,
    web_sys::{self, ReadableStreamDefaultReader},
};
use leptos_router::NavigateOptions;
use wasm_bindgen_futures::JsFuture;

use crate::{
    DialogNotices, Notices,
    access::Access,
    backup_text::{
        Question, bring, choices, entered, entered_before, found, left_out, lost_edition, notices,
        question, renamed,
    },
    browser::decimal,
    card_data::CardData,
    collection_file::{next_part, open_file},
    deck_code::CollectionCode,
    deck_list::DeckList,
    dialogs::{Dialog, Placement},
    modal::{Modal, navigate},
    open_deck::OpenDecks,
    parts::{Button, ButtonKind},
};

/// Quanto do arquivo vai de cada vez, em bytes.
const PART: u32 = 1024 * 1024;

/// Enquanto isto não passa, o sim da pergunta não vale: ela pode aparecer debaixo do segundo
/// toque de quem tocou duas vezes em "Trazer".
const HOLD: Duration = Duration::from_millis(600);

/// Quando o banco não tem mais o arquivo, como depois de outra aba o usar.
const LOST: &str = "O arquivo se perdeu no caminho. Escolha de novo.";
const NO_SPACE: &str = "Falta espaço neste aparelho. Libere espaço e tente de novo.";

/// O fim da frase, quando o banco diz que a tentativa não entrou.
const NOTHING: &str = "Nada foi gravado.";
/// E quando nem isso ele responde. Vale mesmo depois de abrir a página de novo: sem a tentativa,
/// é a pergunta do banco que reconhece o arquivo.
const UNKNOWN: &str = "Não dá para saber se os dados entraram. Escolha o mesmo arquivo de novo: se eles já entraram, o Grimório avisa antes de gravar outra vez.";

thread_local! {
    /// A tentativa de cada arquivo com cada escolha. Ela vale até entrar, mesmo que a pessoa
    /// saia da tela ou escolha outro arquivo no meio: é o que não deixa o mesmo entrar duas
    /// vezes quando não se sabe se entrou.
    static ATTEMPTS: RefCell<Vec<(String, ImportId)>> = const { RefCell::new(Vec::new()) };
}

const FELL_AGAIN: &str = "O banco deste aparelho caiu de novo com este arquivo. Feche o Grimório, abra de novo e tente outra vez. Se ele continuar caindo, o arquivo pode ter um problema: faça outro backup no Grimório atual.";

/// Quantos arquivos seguidos derrubaram o banco antes de chegar inteiros.
static FALLS: AtomicU32 = AtomicU32::new(0);

/// Muda a cada arquivo, seja qual for a janela que o mandou: o banco só guarda um, e quem
/// ficou para trás não pode largar o do outro.
static TURN: AtomicU32 = AtomicU32::new(0);

fn next_turn() -> u32 {
    TURN.fetch_add(1, Ordering::Relaxed) + 1
}

/// O arquivo ainda é o desta vez?
fn still(turn: u32) -> Result<(), Stop> {
    if TURN.load(Ordering::Relaxed) == turn {
        Ok(())
    } else {
        Err(Stop::Dropped)
    }
}

/// O que a janela mostra.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Pick,
    Send,
    /// O arquivo chegou, e o banco o lê.
    Read,
    Choose,
    /// O banco já tem dados, e pergunta antes de gravar.
    Ask,
    Save,
    /// Entrou, mas a resposta com o resumo se perdeu.
    Entered,
    /// Já tinha entrado antes, e nada foi gravado agora.
    Already,
    Done,
}

/// Por que o arquivo não chegou ao fim.
enum Stop {
    /// A pessoa desistiu, ou saiu da tela.
    Dropped,
    Unreadable,
    Refused(StoreError),
}

impl From<StoreError> for Stop {
    fn from(error: StoreError) -> Self {
        Self::Refused(error)
    }
}

#[derive(Clone, Copy)]
struct Backup {
    store: StoredValue<Rc<dyn BackupStore>, LocalStorage>,
    access: Access,
    list: DeckList,
    decks: OpenDecks,
    collection: CollectionCode,
    data: CardData,
    modal: Modal,
    /// A pergunta antes de largar o arquivo.
    leaving: Modal,
    step: RwSignal<Step>,
    /// O arquivo escolhido, pelo [`mark_of`].
    mark: StoredValue<String>,
    /// Por que é preciso escolher de novo.
    problem: RwSignal<String>,
    /// O arquivo de que se espera o primeiro pedaço.
    reader: StoredValue<Option<ReadableStreamDefaultReader>, LocalStorage>,
    /// Quanto já foi, e o tamanho do arquivo. Sem tamanho, ainda se espera por ele.
    sent: RwSignal<(u32, u32)>,
    content: RwSignal<ImportTotals>,
    choice: RwSignal<ImportChoice>,
    question: RwSignal<Option<BackupQuestion>>,
    done: RwSignal<Option<ImportDone>>,
    /// O que se sabe do que entrou sem resumo.
    entered: RwSignal<Option<BackupEntered>>,
}

impl Backup {
    /// Há um arquivo no banco, inteiro ou em parte, que ainda não entrou?
    fn is_holding(step: Step) -> bool {
        matches!(step, Step::Send | Step::Read | Step::Choose | Step::Ask)
    }

    /// Manda o arquivo escolhido e mostra o que há nele.
    fn start(self, file: web_sys::File) {
        if self.step.get_untracked() != Step::Pick {
            return;
        }
        let turn = next_turn();
        let store = self.store.get_value();
        self.problem.set(String::new());
        self.question.set(None);
        self.sent.set((0, 0));
        self.step.set(Step::Send);
        spawn_local(async move {
            let stop = match self.send(&*store, &file, turn).await {
                Ok(content) => {
                    FALLS.store(0, Ordering::Relaxed);
                    self.content.set(content);
                    self.choice.set(ImportChoice::Everything);
                    self.step.set(Step::Choose);
                    return;
                }
                Err(stop) => stop,
            };
            let problem = match stop {
                // Quem largou já avisou o banco.
                Stop::Dropped => return,
                Stop::Unreadable => {
                    "Este arquivo não está no aparelho. Baixe-o antes e escolha de novo.".to_owned()
                }
                Stop::Refused(StoreError::Interrupted)
                    if FALLS.fetch_add(1, Ordering::Relaxed) > 0 =>
                {
                    FELL_AGAIN.to_owned()
                }
                // Com o banco noutra aba, ou caído, o que tinha chegado se foi.
                Stop::Refused(StoreError::InUse | StoreError::Interrupted) => LOST.to_owned(),
                Stop::Refused(error) => self.explain(&error),
            };
            if still(turn).is_err() {
                return;
            }
            // O que já chegou ocupa espaço até alguém largar.
            let _ = store.cancel().await;
            if still(turn).is_ok() {
                self.fail(problem);
            }
        });
    }

    async fn send(
        self,
        store: &dyn BackupStore,
        file: &web_sys::File,
        turn: u32,
    ) -> Result<ImportTotals, Stop> {
        // No Android, perguntar o tamanho ou a data e cortar o arquivo param a página até quem o
        // guarda responder. Só se pergunta a quem já mandou um pedaço.
        let reader = open_file(file);
        self.reader.set_value(Some(reader.clone()));
        let first = next_part(&reader).await;
        still(turn)?;
        self.stop_waiting();
        if !matches!(first, Ok(Some(_))) {
            return Err(Stop::Unreadable);
        }
        self.mark.set_value(mark_of(file));
        // Arquivo que só existe na nuvem chega com tamanho zero, ou falha ao ser lido.
        let size = file.size();
        if size < 1.0 {
            return Err(Stop::Unreadable);
        }
        if size > f64::from(MOST_BYTES) {
            let reason = "o arquivo passa de 500 MB";
            return Err(StoreError::Invalid(reason.into()).into());
        }
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "é um número inteiro entre 1 e 500 MB"
        )]
        let size = size as u32;
        self.sent.set((0, size));
        store.begin(size).await?;
        let mut at = 0;
        while at < size {
            still(turn)?;
            let end = size.min(at + PART);
            let part = read_part(file, at, end).await.ok_or(Stop::Unreadable)?;
            still(turn)?;
            store.append(at, part).await?;
            still(turn)?;
            at = end;
            self.sent.set((at, size));
        }
        self.step.set(Step::Read);
        let content = store.read().await?;
        still(turn)?;
        Ok(content)
    }

    /// Por que não deu, numa frase inteira.
    fn explain(self, error: &StoreError) -> String {
        match error {
            StoreError::ArrivalLost => LOST.to_owned(),
            StoreError::NoSpace => NO_SPACE.to_owned(),
            StoreError::Invalid(reason) => sentence(reason),
            error => self.access.explain(error),
        }
    }

    fn fail(self, problem: String) {
        self.problem.set(problem);
        self.step.set(Step::Pick);
    }

    /// Larga o leitor do primeiro pedaço, para não segurar a nuvem de onde o arquivo vem.
    fn stop_waiting(self) {
        let reader = self.reader.try_update_value(Option::take);
        if let Some(reader) = reader.flatten() {
            spawn_local(async move {
                let _ = JsFuture::from(reader.cancel()).await;
            });
        }
    }

    /// Larga o arquivo. Nada dele entrou.
    fn drop_file(self) {
        let step = self.step.try_get_untracked();
        if !step.is_some_and(Self::is_holding) {
            return;
        }
        next_turn();
        self.stop_waiting();
        self.question.set(None);
        self.problem.set(String::new());
        self.step.set(Step::Pick);
        let cancel = self.store.with_value(|store| store.cancel());
        spawn_local(async move {
            let _ = cancel.await;
        });
    }

    /// Grava o que foi escolhido, ou traz a pergunta do banco.
    fn save(self) {
        // O segundo clique da mesma hora chega antes de o botão sair da página.
        if !matches!(self.step.get_untracked(), Step::Choose | Step::Ask) {
            return;
        }
        self.step.set(Step::Save);
        let turn = TURN.load(Ordering::Relaxed);
        let store = self.store.get_value();
        let choice = self.choice.get_untracked();
        let mark = self.mark.with_value(|file| format!("{choice:?} {file}"));
        let mut attempt = attempt_of(&mark);
        let confirmation = self
            .question
            .with_untracked(|question| Some(question.as_ref()?.confirmation.clone()));
        spawn_local(async move {
            let finish =
                |attempt: &ImportId| store.finish(attempt.clone(), choice, confirmation.clone());
            let mut answer = finish(&attempt).await;
            // Outro arquivo de mesmo nome, tamanho e data já entrou com ela. Nada foi gravado, e
            // este continua à espera no banco.
            if matches!(&answer, Err(StoreError::Invalid(reason)) if *reason == ATTEMPT_TAKEN) {
                forget_attempt(&mark);
                attempt = attempt_of(&mark);
                answer = finish(&attempt).await;
            }
            let step = match answer {
                Ok(BackupAnswer::Done(done)) => {
                    let _ = self.done.try_set(Some(done));
                    Step::Done
                }
                Ok(BackupAnswer::Already(entered)) => {
                    let _ = self.entered.try_set(Some(entered));
                    Step::Already
                }
                Ok(BackupAnswer::Ask(question)) => {
                    let _ = self.question.try_set(Some(question));
                    Step::Ask
                }
                // O erro não diz se entrou: a tentativa diz.
                Err(error) => match store.entered(attempt).await {
                    Ok(Some(entered)) => {
                        let _ = self.entered.try_set(Some(entered));
                        Step::Entered
                    }
                    asked => {
                        if still(turn).is_ok() {
                            let _ = store.cancel().await;
                        }
                        let why = self.explain(&error);
                        let and = if asked.is_ok() { NOTHING } else { UNKNOWN };
                        let _ = self.problem.try_set(format!("{why} {and}"));
                        Step::Pick
                    }
                },
            };
            if matches!(step, Step::Done | Step::Entered | Step::Already) {
                // Trazer outra vez, daqui em diante, é de propósito.
                forget_attempt(&mark);
            }
            // As outras telas mudam mesmo que a pessoa já tenha saído desta.
            if step != Step::Ask {
                self.list.reread();
                self.decks.reread();
                self.collection.reread();
            }
            if !matches!(step, Step::Ask | Step::Pick) {
                self.data.check();
            }
            // Ninguém ficou para responder à pergunta.
            if self.step.try_set(step).is_some() && step == Step::Ask && still(turn).is_ok() {
                let _ = store.cancel().await;
            }
        });
    }

    /// Volta ao começo, para trazer outro arquivo.
    fn restart(self) {
        self.done.set(None);
        self.entered.set(None);
        self.question.set(None);
        self.step.set(Step::Pick);
    }
}

/// O que distingue um arquivo de outro sem o ler.
fn mark_of(file: &web_sys::File) -> String {
    format!("{} {} {}", file.size(), file.last_modified(), file.name())
}

/// A tentativa que o arquivo com esta escolha já tinha, ou uma nova.
fn attempt_of(mark: &str) -> ImportId {
    ATTEMPTS.with_borrow_mut(|kept| {
        if let Some((_, attempt)) = kept.iter().find(|(other, _)| other == mark) {
            return attempt.clone();
        }
        let attempt = new_attempt();
        kept.push((mark.to_owned(), attempt.clone()));
        attempt
    })
}

fn forget_attempt(mark: &str) {
    ATTEMPTS.with_borrow_mut(|kept| {
        if let Some(at) = kept.iter().position(|(other, _)| other == mark) {
            kept.swap_remove(at);
        }
    });
}

/// O identificador de uma tentativa de gravar.
pub(crate) fn new_attempt() -> ImportId {
    ImportId(
        window()
            .crypto()
            .map_or_else(|_| String::new(), |crypto| crypto.random_uuid()),
    )
}

/// A frase do banco, com maiúscula e ponto.
pub(crate) fn sentence(reason: &str) -> String {
    let mut letters = reason.chars();
    let first = letters.next().map(char::to_uppercase);
    first
        .into_iter()
        .flatten()
        .chain(letters)
        .chain(['.'])
        .collect()
}

/// Um pedaço do arquivo, em base64. `None` se ele não se deixa ler.
async fn read_part(file: &web_sys::File, start: u32, end: u32) -> Option<String> {
    let part = file.slice_with_f64_and_f64(start.into(), end.into()).ok()?;
    let reader = web_sys::FileReader::new().ok()?;
    let read = Promise::new(&mut |done, failed| {
        reader.set_onload(Some(&done));
        reader.set_onerror(Some(&failed));
        if let Err(error) = reader.read_as_data_url(&part) {
            let _ = failed.call1(&JsValue::NULL, &error);
        }
    });
    JsFuture::from(read).await.ok()?;
    let address = reader.result().ok()?.as_string()?;
    let (_, part) = address.split_once(";base64,")?;
    (!part.is_empty()).then(|| part.to_owned())
}

/// Avisa que as listas do resumo não ficam guardadas.
const FLEETING: &str = "Este resumo some quando você sai desta tela ou toca em \"Trazer outro\". O que está abaixo não aparece de novo.";

/// O dia, como se escreve no Brasil.
fn day(at: i64) -> String {
    #[expect(clippy::cast_precision_loss, reason = "uma data cabe em 53 bits")]
    let at = JsValue::from_f64(at as f64);
    Date::new(&at)
        .to_locale_date_string("pt-BR", &JsValue::UNDEFINED)
        .into()
}

/// Liga a importação do backup à tela Configurações.
pub(crate) type BackupView = fn(Modal, Rc<dyn BackupStore>) -> AnyView;

/// A janela, já aberta, e a pergunta antes de sair dela. Tudo daqui para baixo vai no pedaço de
/// "Trazer meus dados" (`deck_code.rs`).
pub(crate) fn import_backup(modal: Modal, store: Rc<dyn BackupStore>) -> AnyView {
    // Quem tocou no botão esperava por ela.
    modal.open();
    view! { <ImportBackup modal store/> }.into_any()
}

#[component]
fn ImportBackup(modal: Modal, store: Rc<dyn BackupStore>) -> impl IntoView {
    let backup = Backup {
        store: StoredValue::new_local(store),
        access: expect_context::<Notices>().access,
        list: expect_context::<DeckList>(),
        decks: expect_context::<OpenDecks>(),
        collection: expect_context::<CollectionCode>(),
        data: expect_context::<CardData>(),
        modal,
        leaving: Modal::new(),
        step: RwSignal::new(Step::Pick),
        mark: StoredValue::new(String::new()),
        problem: RwSignal::new(String::new()),
        reader: StoredValue::new_local(None),
        sent: RwSignal::new((0, 0)),
        content: RwSignal::new(ImportTotals::default()),
        choice: RwSignal::new(ImportChoice::Everything),
        question: RwSignal::new(None),
        done: RwSignal::new(None),
        entered: RwSignal::new(None),
    };
    // Quem sai da tela no meio larga o arquivo. A gravação já pedida vai até o fim.
    on_cleanup(move || backup.drop_file());
    modal.on_closed(move || match backup.step.get_untracked() {
        Step::Save => modal.open(),
        step if Backup::is_holding(step) => backup.leaving.open(),
        _ => {}
    });
    // Só a resposta "largar" larga o arquivo: fechar a pergunta volta a ele. E o que deu
    // errado enquanto ela estava aberta precisa ser lido.
    backup.leaving.on_closed(move || {
        let is_over = backup.step.get_untracked() == Step::Pick;
        if !is_over || !backup.problem.read_untracked().is_empty() {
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
            if !modal.is_open() {
                modal.open();
            }
            backup.start(file);
        }
    };
    let content = move || match backup.step.get() {
        Step::Pick => pick(&backup, field),
        Step::Send => send(&backup),
        Step::Read => page(
            "Lendo o arquivo",
            vec![
                say("backup-wait", "Lendo o arquivo…"),
                notices_here(),
                row(vec![cancel(&backup)]),
            ],
        ),
        Step::Choose => choose(&backup),
        Step::Ask => ask(&backup),
        Step::Save => page(
            "Gravando",
            vec![
                say(
                    "backup-wait",
                    "Gravando os seus dados. Não feche o Grimório.",
                ),
                notices_here(),
            ],
        ),
        Step::Entered => without_summary(&backup, "Dados trazidos"),
        Step::Already => without_summary(&backup, "Este backup já tinha entrado"),
        Step::Done => summary(&backup),
    };
    let drop_it = move || {
        backup.drop_file();
        backup.leaving.close();
    };
    view! {
        <input
            node_ref=field
            type="file"
            class="unseen"
            data-backup-field=""
            tabindex="-1"
            aria-hidden="true"
            on:change=picked
        />
        <Dialog modal title="Trazer meus dados" placement=Placement::Full>
            {content}
        </Dialog>
        <Dialog modal=backup.leaving title="Largar este arquivo?">
            <p class="dialog-message">"Nada dele foi gravado ainda."</p>
            <div class="dialog-buttons">
                <Button kind=ButtonKind::Ghost on_click=move || backup.leaving.close()>
                    "Continuar"
                </Button>
                <Button kind=ButtonKind::Danger on_click=drop_it>
                    "Largar"
                </Button>
            </div>
        </Dialog>
    }
}

// As peças abaixo entregam sempre o mesmo tipo. Cada combinação nova de elementos num `view!`
// é código a mais no arquivo, e aqui quase tudo é texto.

/// Um passo. O anterior saiu da página com o foco, e é este que o leitor de tela lê.
pub(crate) fn page(label: &'static str, parts: Vec<AnyView>) -> AnyView {
    let node = NodeRef::<html::Div>::new();
    Effect::new(move || {
        if let Some(node) = node.get() {
            let _ = node.focus();
        }
    });
    view! {
        <div class="backup-step" node_ref=node tabindex="-1" role="group" aria-label=label>
            {parts}
        </div>
    }
    .into_any()
}

pub(crate) fn say(class: &'static str, text: &str) -> AnyView {
    view! { <p class=class>{text.to_owned()}</p> }.into_any()
}

pub(crate) fn list(class: &'static str, lines: Vec<String>) -> AnyView {
    let lines = lines.into_iter().map(|line| view! { <li>{line}</li> });
    view! { <ul class=class>{lines.collect_view()}</ul> }.into_any()
}

pub(crate) fn notices_here() -> AnyView {
    DialogNotices().into_any()
}

pub(crate) fn row(buttons: Vec<AnyView>) -> AnyView {
    view! { <div class="dialog-buttons">{buttons}</div> }.into_any()
}

pub(crate) fn button(
    kind: ButtonKind,
    label: impl Into<Signal<String>>,
    run: Callback<()>,
) -> AnyView {
    let label = label.into();
    view! {
        <Button kind on_click=move || run.run(())>
            {move || label.get()}
        </Button>
    }
    .into_any()
}

fn cancel(backup: &Backup) -> AnyView {
    let backup = *backup;
    let run = move |()| {
        backup.drop_file();
        backup.modal.close();
    };
    button(ButtonKind::Ghost, "Cancelar".to_owned(), Callback::new(run))
}

fn pick(backup: &Backup, field: NodeRef<html::Input>) -> AnyView {
    let backup = *backup;
    let choose = move |_: ev::MouseEvent| {
        if let Some(field) = field.get_untracked() {
            field.click();
        }
    };
    let help = [
        "No Grimório atual, em Configurações, vá a \"Backup e segurança\" e toque em \"Fazer backup agora\".",
        "Ele fica na pasta de backup que você escolheu lá, num arquivo que começa com \"mtgdecks-backup\". Escolha aqui o mais novo.",
    ];
    // Sem filtro de tipo: o Android pode não reconhecer o arquivo.
    let file = view! {
        <button type="button" class="button primary backup-file" on:click=choose>
            "Escolher arquivo"
        </button>
    };
    let problem = view! {
        <p class="check-failed" role="alert">
            {backup.problem}
        </p>
    };
    page(
        "Escolher o backup",
        vec![
            problem.into_any(),
            say(
                "",
                "Traga seus decks e sua coleção do backup que o Grimório atual faz. Nem o backup nem o aplicativo atual mudam.",
            ),
            list("backup-help", help.map(str::to_owned).to_vec()),
            say(
                "deck-hint",
                "Se o arquivo está na nuvem ou numa mensagem, baixe-o antes. Depois de escolhido, ele pode levar alguns segundos para aparecer aqui.",
            ),
            notices_here(),
            row(vec![cancel(&backup), file.into_any()]),
        ],
    )
}

fn send(backup: &Backup) -> AnyView {
    let backup = *backup;
    let megabytes = |bytes: u32| decimal(f64::from(bytes) / f64::from(PART), 1);
    let text = move || {
        let (sent, size) = backup.sent.get();
        if size == 0 {
            return "Esperando o arquivo…".to_owned();
        }
        format!(
            "Enviando o arquivo: {} de {} MB",
            megabytes(sent),
            megabytes(size)
        )
    };
    let bar = view! {
        <p>{text}</p>
        <progress
            aria-label="Quanto do arquivo já foi"
            max=move || backup.sent.get().1.max(1).to_string()
            prop:value=move || backup.sent.get().0.to_string()
        ></progress>
    };
    page(
        "Enviando o arquivo",
        vec![
            bar.into_any(),
            say(
                "deck-hint",
                "Ele vai para o banco deste aparelho, e não para a internet.",
            ),
            notices_here(),
            row(vec![cancel(&backup)]),
        ],
    )
}

fn choose(backup: &Backup) -> AnyView {
    let backup = *backup;
    let content = backup.content.get_untracked();
    let options = choices(&content);
    let mut parts = vec![say("", &found(&content))];
    if options.len() > 1 {
        let radio = |(choice, label): (ImportChoice, &'static str)| {
            view! {
                <label class="backup-choice">
                    <input
                        type="radio"
                        name="backup-choice"
                        prop:checked=move || backup.choice.get() == choice
                        on:change=move |_| backup.choice.set(choice)
                    />
                    {label}
                </label>
            }
        };
        let radios = view! {
            <fieldset class="backup-choices">
                <legend>"O que trazer"</legend>
                {options.into_iter().map(radio).collect_view()}
            </fieldset>
        };
        parts.push(radios.into_any());
    }
    let label = Signal::derive(move || bring(&content, backup.choice.get()));
    parts.extend([
        say(
            "deck-hint",
            "O que já está aqui não é apagado. Depois de trazer, não há como desfazer.",
        ),
        notices_here(),
        button(
            ButtonKind::Primary,
            label,
            Callback::new(move |()| backup.save()),
        ),
        row(vec![cancel(&backup)]),
    ]);
    page("O que há no arquivo", parts)
}

fn ask(backup: &Backup) -> AnyView {
    let backup = *backup;
    let choice = backup.choice.get_untracked();
    let mut parts = vec![say(
        "",
        "Já há dados neste aparelho. O arquivo se soma a eles, e nada é apagado.",
    )];
    backup.question.with_untracked(|asked| {
        if let Some(asked) = asked {
            let Question { warnings, facts } = question(asked, choice, day);
            parts.extend(warnings.iter().map(|line| say("check-failed", line)));
            parts.push(list("check-warnings", facts));
        }
    });
    // A escolha pode mudar, e aí a pergunta é outra.
    let back = move |()| {
        backup.question.set(None);
        backup.step.set(Step::Choose);
    };
    let is_held = RwSignal::new(true);
    set_timeout(
        move || {
            let _ = is_held.try_set(false);
        },
        HOLD,
    );
    let confirm = view! {
        <Button kind=ButtonKind::Danger disabled=is_held on_click=move || backup.save()>
            "Trazer mesmo assim"
        </Button>
    };
    parts.extend([
        say("", "Não há como desfazer."),
        notices_here(),
        row(vec![
            button(ButtonKind::Ghost, "Voltar".to_owned(), Callback::new(back)),
            confirm.into_any(),
        ]),
    ]);
    page("Já há dados neste aparelho", parts)
}

/// O arquivo entrou, agora ou antes, e do que veio só se sabe o total.
fn without_summary(backup: &Backup, title: &'static str) -> AnyView {
    let backup = *backup;
    let entered = backup.entered.get_untracked();
    let is_new = backup.step.get_untracked() == Step::Entered;
    let totals = entered.and_then(|entered| entered.totals);
    let has = totals.map_or_default(|totals| (totals.decks > 0, totals.collection_lines > 0));
    let when = entered.map_or_default(|entered| day(entered.at));
    page(
        title,
        vec![
            say("", &entered_before(totals.as_ref(), is_new, &when)),
            notices_here(),
            end_buttons(&backup, has),
        ],
    )
}

fn summary(backup: &Backup) -> AnyView {
    let backup = *backup;
    let mut parts = Vec::new();
    let mut has = (false, false);
    // Sem nada a dizer, a parte não aparece.
    let mut add = |title: &'static str, hint: &'static str, lines: Vec<String>, more: u32| {
        if lines.is_empty() {
            return;
        }
        parts.push(view! { <h3 class="backup-title">{title}</h3> }.into_any());
        if !hint.is_empty() {
            parts.push(say("deck-hint", hint));
        }
        parts.push(list("check-warnings", lines));
        if more > 0 {
            parts.push(say("deck-hint", &format!("E mais {more}.")));
        }
    };
    backup.done.with_untracked(|done| {
        if let Some(ImportDone { summary, .. }) = done {
            let lost = &summary.lost_editions;
            let left = &summary.left_out;
            has = (!summary.decks.is_empty(), summary.collection_copies > 0);
            add("O que entrou", "", entered(summary), 0);
            let new_names = renamed(summary);
            // Antes das listas, que podem ser compridas.
            if !(new_names.is_empty() && lost.first.is_empty() && left.first.is_empty()) {
                add("Anote o que precisar", "", vec![FLEETING.to_owned()], 0);
            }
            add("Decks com outro nome", "", new_names, 0);
            add(
                "Cartas que perderam a edição",
                "",
                lost.first.iter().map(lost_edition).collect(),
                lost.more,
            );
            add(
                "O que ficou de fora",
                "",
                left.first.iter().map(left_out).collect(),
                left.more,
            );
            add("Bom saber", "", notices(summary), 0);
        }
    });
    parts.extend([
        say(
            "deck-hint",
            "As imagens que faltam chegam aos poucos, pela internet. Você já pode usar tudo.",
        ),
        notices_here(),
        end_buttons(&backup, has),
    ]);
    page("Dados trazidos", parts)
}

/// O que veio, decks e coleção, dá para ver dali. Sem nada, a tela deles diria que não veio.
fn end_buttons(backup: &Backup, (has_decks, has_collection): (bool, bool)) -> AnyView {
    let backup = *backup;
    let see = move |kind, label: &str, address: &'static str| {
        let go = move |()| {
            backup
                .modal
                .close_then(move || navigate(address, NavigateOptions::default()));
        };
        button(kind, label.to_owned(), Callback::new(go))
    };
    let mut buttons = vec![button(
        ButtonKind::Ghost,
        "Trazer outro".to_owned(),
        Callback::new(move |()| backup.restart()),
    )];
    if has_collection {
        let kind = if has_decks {
            ButtonKind::Outline
        } else {
            ButtonKind::Primary
        };
        buttons.push(see(kind, "Ver minha coleção", "/colecao"));
    }
    if has_decks {
        buttons.push(see(ButtonKind::Primary, "Ver meus decks", "/"));
    }
    if buttons.len() == 1 {
        buttons.push(button(
            ButtonKind::Primary,
            "Fechar".to_owned(),
            Callback::new(move |()| backup.modal.close()),
        ));
    }
    row(buttons)
}

#[cfg(test)]
mod tests {
    use super::sentence;

    #[test]
    fn the_reason_becomes_a_sentence() {
        assert_eq!(sentence("o arquivo está vazio"), "O arquivo está vazio.");
        assert_eq!(sentence("é outro"), "É outro.");
    }
}
