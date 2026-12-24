//! Trazer os dados do Grimório atual: escolher o backup, mandá-lo ao banco em pedaços, ver o
//! que há nele, escolher o que entra, responder à pergunta do banco e ler o resumo.
//!
//! O estado vive com a tela, e não com a janela: fechá-la no meio pergunta antes de largar o
//! arquivo, e o resumo continua lá para quem a reabre.

use std::rc::Rc;

use grimorio_core::{
    backup::{BackupAnswer, BackupQuestion, BackupStore, MOST_BYTES},
    import::{ImportChoice, ImportDone, ImportTotals},
    storage::StoreError,
};
use js_sys::{Date, Promise};
use leptos::{
    ev, html,
    prelude::*,
    task::spawn_local,
    wasm_bindgen::{JsCast, JsValue},
    web_sys,
};
use leptos_router::NavigateOptions;
use wasm_bindgen_futures::JsFuture;

use crate::{
    DialogNotices, Notices,
    access::Access,
    backup_text::{
        Question, bring, choices, entered, found, left_out, lost_edition, notices, question,
        renamed,
    },
    browser::decimal,
    card_data::CardData,
    deck_list::DeckList,
    dialogs::Dialog,
    modal::{Modal, navigate},
    open_deck::OpenDecks,
    parts::{Button, ButtonKind},
};

/// Quanto do arquivo vai de cada vez, em bytes.
const PART: u32 = 1024 * 1024;

/// O que a tela Configurações e a importação têm em comum. A janela é da tela, e o que vai
/// dentro dela chega depois, com o pedaço.
#[derive(Clone, Copy)]
pub(crate) struct BackupSlots {
    pub(crate) modal: Modal,
    /// O conteúdo da janela.
    pub(crate) body: RwSignal<Option<ViewFn>>,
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
    data: CardData,
    modal: Modal,
    /// A pergunta antes de largar o arquivo.
    leaving: Modal,
    step: RwSignal<Step>,
    /// Muda a cada arquivo: o envio do anterior para.
    turn: StoredValue<u32>,
    /// Por que é preciso escolher de novo.
    problem: RwSignal<String>,
    /// Quanto já foi, e o tamanho do arquivo.
    sent: RwSignal<(u32, u32)>,
    content: RwSignal<ImportTotals>,
    choice: RwSignal<ImportChoice>,
    question: RwSignal<Option<BackupQuestion>>,
    done: RwSignal<Option<ImportDone>>,
}

impl Backup {
    /// Há um arquivo no banco, inteiro ou em parte, que ainda não entrou?
    fn is_holding(step: Step) -> bool {
        matches!(step, Step::Send | Step::Read | Step::Choose | Step::Ask)
    }

    fn still(self, turn: u32) -> Result<(), Stop> {
        if self.turn.try_get_value() == Some(turn) {
            Ok(())
        } else {
            Err(Stop::Dropped)
        }
    }

    fn next_turn(self) -> u32 {
        self.turn.update_value(|turn| *turn += 1);
        self.turn.get_value()
    }

    /// Manda o arquivo escolhido e mostra o que há nele.
    fn start(self, file: web_sys::File) {
        if self.step.get_untracked() != Step::Pick {
            return;
        }
        let turn = self.next_turn();
        let store = self.store.get_value();
        self.problem.set(String::new());
        self.question.set(None);
        self.sent.set((0, 0));
        self.step.set(Step::Send);
        spawn_local(async move {
            let stop = match self.send(&*store, &file, turn).await {
                Ok(content) => {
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
                Stop::Refused(error) => self.explain(&error),
            };
            // O que já chegou ocupa espaço até alguém largar.
            let _ = store.cancel().await;
            if self.still(turn).is_ok() {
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
            self.still(turn)?;
            let end = size.min(at + PART);
            let part = read_part(file, at, end).await.ok_or(Stop::Unreadable)?;
            self.still(turn)?;
            store.append(at, part).await?;
            self.still(turn)?;
            at = end;
            self.sent.set((at, size));
        }
        self.step.set(Step::Read);
        let content = store.read().await?;
        self.still(turn)?;
        Ok(content)
    }

    /// Por que não deu, numa frase inteira.
    fn explain(self, error: &StoreError) -> String {
        match error {
            StoreError::Invalid(reason) => sentence(reason),
            error => self.access.explain(error),
        }
    }

    fn fail(self, problem: String) {
        self.problem.set(problem);
        self.step.set(Step::Pick);
    }

    /// Larga o arquivo. Nada dele entrou.
    fn drop_file(self) {
        let step = self.step.try_get_untracked();
        if !step.is_some_and(Self::is_holding) {
            return;
        }
        self.next_turn();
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
        let store = self.store.get_value();
        let choice = self.choice.get_untracked();
        let confirmation = self
            .question
            .with_untracked(|question| Some(question.as_ref()?.confirmation.clone()));
        spawn_local(async move {
            // Quando a resposta se perde, é a data do último que diz se entrou.
            let before = store.last().await;
            let step = match store.finish(choice, confirmation).await {
                Ok(BackupAnswer::Done(done)) => {
                    let _ = self.done.try_set(Some(done));
                    Step::Done
                }
                Ok(BackupAnswer::Ask(question)) => {
                    let _ = self.question.try_set(Some(question));
                    Step::Ask
                }
                Err(error) => {
                    let is_refused = matches!(error, StoreError::Invalid(_));
                    let after = store.last().await;
                    let has_entered = match (before, after) {
                        _ if is_refused => Some(false),
                        (Ok(before), Ok(after)) => Some(before != after),
                        _ => None,
                    };
                    if has_entered == Some(true) {
                        Step::Entered
                    } else {
                        let _ = store.cancel().await;
                        let why = self.explain(&error);
                        let _ = self.problem.try_set(if has_entered.is_none() {
                            format!("{why} Não dá para saber se os dados entraram: olhe seus decks antes de tentar de novo.")
                        } else {
                            format!("{why} Nada foi gravado.")
                        });
                        Step::Pick
                    }
                }
            };
            // As outras telas mudam mesmo que a pessoa já tenha saído desta.
            if matches!(step, Step::Done | Step::Entered | Step::Pick) {
                self.list.reread();
                self.decks.reread();
            }
            if matches!(step, Step::Done | Step::Entered) {
                self.data.check();
            }
            // Ninguém ficou para responder à pergunta.
            if self.step.try_set(step).is_some() && step == Step::Ask {
                let _ = store.cancel().await;
            }
        });
    }

    /// Volta ao começo, para trazer outro arquivo.
    fn restart(self) {
        self.done.set(None);
        self.question.set(None);
        self.step.set(Step::Pick);
    }
}

/// A frase do banco, com maiúscula e ponto.
fn sentence(reason: &str) -> String {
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

/// O dia, como se escreve no Brasil.
fn day(at: i64) -> String {
    #[expect(clippy::cast_precision_loss, reason = "uma data cabe em 53 bits")]
    let at = JsValue::from_f64(at as f64);
    Date::new(&at)
        .to_locale_date_string("pt-BR", &JsValue::UNDEFINED)
        .into()
}

/// Liga a importação do backup à tela Configurações.
pub(crate) type BackupView = fn(&BackupSlots, Rc<dyn BackupStore>) -> AnyView;

/// Preenche a janela, e devolve a pergunta dela. Tudo daqui para baixo vai no pedaço de
/// "Trazer meus dados" (`deck_code.rs`).
pub(crate) fn import_backup(slots: &BackupSlots, store: Rc<dyn BackupStore>) -> AnyView {
    let slots = *slots;
    view! { <ImportBackup slots store/> }.into_any()
}

#[component]
fn ImportBackup(slots: BackupSlots, store: Rc<dyn BackupStore>) -> impl IntoView {
    let BackupSlots { modal, body } = slots;
    let backup = Backup {
        store: StoredValue::new_local(store),
        access: expect_context::<Notices>().access,
        list: expect_context::<DeckList>(),
        decks: expect_context::<OpenDecks>(),
        data: expect_context::<CardData>(),
        modal,
        leaving: Modal::new(),
        step: RwSignal::new(Step::Pick),
        turn: StoredValue::new(0),
        problem: RwSignal::new(String::new()),
        sent: RwSignal::new((0, 0)),
        content: RwSignal::new(ImportTotals::default()),
        choice: RwSignal::new(ImportChoice::Everything),
        question: RwSignal::new(None),
        done: RwSignal::new(None),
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
    let content = move || match backup.step.get() {
        Step::Pick => view! { <Pick backup/> }.into_any(),
        Step::Send => view! { <Send backup/> }.into_any(),
        Step::Read => view! {
            <Page label="Lendo o arquivo">
                <Busy text="Lendo o que há no arquivo…"/>
                <DialogNotices/>
                <CancelButton backup/>
            </Page>
        }
        .into_any(),
        Step::Choose => view! { <Choose backup/> }.into_any(),
        Step::Ask => view! { <Ask backup/> }.into_any(),
        Step::Save => view! {
            <Page label="Gravando">
                <Busy text="Gravando os seus dados. Não feche o Grimório."/>
                <DialogNotices/>
            </Page>
        }
        .into_any(),
        Step::Entered => view! {
            <Page label="Dados trazidos">
                <p>"Seus dados entraram, mas o resumo se perdeu no caminho."</p>
                <DialogNotices/>
                <EndButtons backup/>
            </Page>
        }
        .into_any(),
        Step::Done => view! { <Summary backup/> }.into_any(),
    };
    body.set(Some(content.into()));
    let drop_it = move || {
        backup.drop_file();
        backup.leaving.close();
    };
    view! {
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

/// Um passo. O anterior saiu da página com o foco, e é este que o leitor de tela lê.
#[component]
fn Page(label: &'static str, children: Children) -> impl IntoView {
    let node = NodeRef::<html::Div>::new();
    Effect::new(move || {
        if let Some(node) = node.get() {
            let _ = node.focus();
        }
    });
    view! {
        <div class="backup-step" node_ref=node tabindex="-1" role="group" aria-label=label>
            {children()}
        </div>
    }
}

/// Uma espera sem medida.
#[component]
fn Busy(text: &'static str) -> impl IntoView {
    view! {
        <p>{text}</p>
        <progress aria-label=text></progress>
    }
}

#[component]
fn CancelButton(backup: Backup) -> impl IntoView {
    let cancel = move || {
        backup.drop_file();
        backup.modal.close();
    };
    view! {
        <div class="dialog-buttons">
            <Button kind=ButtonKind::Ghost on_click=cancel>
                "Cancelar"
            </Button>
        </div>
    }
}

#[component]
fn Pick(backup: Backup) -> impl IntoView {
    let field = NodeRef::<html::Input>::new();
    let pick = move |_: ev::Event| {
        let files = field.get_untracked().and_then(|field| field.files());
        if let Some(file) = files.and_then(|files| files.get(0)) {
            backup.start(file);
        }
    };
    // Sem isto, escolher de novo o mesmo arquivo não avisa ninguém.
    let forget = move |_: ev::MouseEvent| {
        if let Some(field) = field.get_untracked() {
            field.set_value("");
        }
    };
    view! {
        <Page label="Escolher o backup">
            <p class="check-failed" role="alert">
                {backup.problem}
            </p>
            <p>
                "Traga seus decks e sua coleção do backup que o Grimório atual faz. Nem o backup nem o aplicativo atual mudam."
            </p>
            <ol class="backup-help">
                <li>
                    "No Grimório atual, em Configurações, vá a \"Backup e segurança\" e toque em \"Fazer backup agora\"."
                </li>
                <li>
                    "Ele fica na pasta de backup que você escolheu lá, num arquivo que começa com \"mtgdecks-backup\". Escolha aqui o mais novo."
                </li>
            </ol>
            <p class="deck-hint">
                "Se o arquivo está na nuvem ou numa mensagem, baixe-o antes. Depois de escolhido, ele pode levar alguns segundos para aparecer aqui."
            </p>
            <DialogNotices/>
            <div class="dialog-buttons">
                <Button kind=ButtonKind::Ghost on_click=move || backup.modal.close()>
                    "Cancelar"
                </Button>
                // Sem filtro de tipo: o Android pode não reconhecer o arquivo.
                <label class="button primary backup-file">
                    <input
                        node_ref=field
                        type="file"
                        class="unseen"
                        on:click=forget
                        on:change=pick
                    />
                    "Escolher arquivo"
                </label>
            </div>
        </Page>
    }
}

#[component]
fn Send(backup: Backup) -> impl IntoView {
    let megabytes = |bytes: u32| decimal(f64::from(bytes) / f64::from(PART), 1);
    let text = move || {
        let (sent, size) = backup.sent.get();
        format!(
            "Enviando o arquivo: {} de {} MB",
            megabytes(sent),
            megabytes(size)
        )
    };
    view! {
        <Page label="Enviando o arquivo">
            <p>{text}</p>
            <progress
                aria-label="Quanto do arquivo já foi"
                max=move || backup.sent.get().1.max(1).to_string()
                prop:value=move || backup.sent.get().0.to_string()
            ></progress>
            <p class="deck-hint">"Ele vai para o banco deste aparelho, e não para a internet."</p>
            <DialogNotices/>
            <CancelButton backup/>
        </Page>
    }
}

#[component]
fn Choose(backup: Backup) -> impl IntoView {
    let content = backup.content.get_untracked();
    let options = choices(&content);
    let radios = (options.len() > 1).then(|| {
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
        view! {
            <fieldset class="backup-choices">
                <legend>"O que trazer"</legend>
                {options.into_iter().map(radio).collect_view()}
            </fieldset>
        }
    });
    view! {
        <Page label="O que há no arquivo">
            <p>{found(&content)}</p>
            {radios}
            <p class="deck-hint">
                "O que já está aqui não é apagado. Depois de trazer, não há como desfazer."
            </p>
            <DialogNotices/>
            <CancelButton backup/>
            <Button on_click=move || backup.save()>
                {move || bring(&content, backup.choice.get())}
            </Button>
        </Page>
    }
}

#[component]
fn Ask(backup: Backup) -> impl IntoView {
    let choice = backup.choice.get_untracked();
    let Question { warnings, facts } = backup
        .question
        .with_untracked(|asked| asked.as_ref().map(|asked| question(asked, choice, day)))
        .unwrap_or_else(|| Question {
            warnings: Vec::new(),
            facts: Vec::new(),
        });
    // A escolha pode mudar, e aí a pergunta é outra.
    let back = move || {
        backup.question.set(None);
        backup.step.set(Step::Choose);
    };
    let warnings = warnings.into_iter();
    view! {
        <Page label="Já há dados neste aparelho">
            <p>"Já há dados neste aparelho. O arquivo se soma a eles, e nada é apagado."</p>
            {warnings.map(|line| view! { <p class="check-failed">{line}</p> }).collect_view()}
            <Lines lines=facts/>
            <p>"Não há como desfazer."</p>
            <DialogNotices/>
            <div class="dialog-buttons">
                <Button kind=ButtonKind::Ghost on_click=back>
                    "Voltar"
                </Button>
                <Button kind=ButtonKind::Danger on_click=move || backup.save()>
                    "Trazer mesmo assim"
                </Button>
            </div>
        </Page>
    }
}

#[component]
fn Lines(lines: Vec<String>) -> impl IntoView {
    let lines = lines.into_iter().map(|line| view! { <li>{line}</li> });
    view! { <ul class="check-warnings">{lines.collect_view()}</ul> }
}

/// Uma parte do resumo. Sem nada a dizer, não aparece.
#[component]
fn Part(
    title: &'static str,
    lines: Vec<String>,
    /// Quantas há além destas.
    #[prop(optional)]
    more: u32,
) -> impl IntoView {
    (!lines.is_empty()).then(|| {
        view! {
            <section class="backup-part">
                <h3>{title}</h3>
                <Lines lines/>
                {(more > 0).then(|| view! { <p class="deck-hint">{format!("E mais {more}.")}</p> })}
            </section>
        }
    })
}

#[component]
fn Summary(backup: Backup) -> impl IntoView {
    let done = backup.done.get_untracked();
    let parts = done.map(|ImportDone { summary, .. }| {
        let lost = &summary.lost_editions;
        let left = &summary.left_out;
        view! {
            <Part title="O que entrou" lines=entered(&summary)/>
            <Part title="Decks com outro nome" lines=renamed(&summary)/>
            <Part
                title="Cartas que perderam a edição"
                lines=lost.first.iter().map(lost_edition).collect()
                more=lost.more
            />
            <Part
                title="O que ficou de fora"
                lines=left.first.iter().map(left_out).collect()
                more=left.more
            />
            <Part title="Bom saber" lines=notices(&summary)/>
        }
    });
    view! {
        <Page label="Dados trazidos">
            {parts} <p class="deck-hint">
                "As imagens que faltam chegam aos poucos, pela internet. Você já pode usar tudo."
            </p> <DialogNotices/> <EndButtons backup/>
        </Page>
    }
}

#[component]
fn EndButtons(backup: Backup) -> impl IntoView {
    let see = move || {
        backup
            .modal
            .close_then(|| navigate("/", NavigateOptions::default()));
    };
    view! {
        <div class="dialog-buttons">
            <Button kind=ButtonKind::Ghost on_click=move || backup.restart()>
                "Trazer outro"
            </Button>
            <Button on_click=see>"Ver meus decks"</Button>
        </div>
    }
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
