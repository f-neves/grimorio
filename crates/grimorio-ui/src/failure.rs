//! O aviso de gravação que falhou. É da casca, e não de uma tela: a resposta pode
//! chegar depois que a pessoa mudou de tela.

#![expect(unreachable_pub, reason = "a macro component troca pub(crate) por pub")]

use std::sync::Arc;

use grimorio_core::storage::StoreError;
use leptos::{html, prelude::*};

use crate::{
    access::Access,
    dialogs::Dialog,
    modal::Modal,
    parts::Button,
    writes::{Fate, Targets, Write},
};

pub(crate) type Retry = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone)]
struct Report {
    number: u32,
    title: &'static str,
    /// De que deck, ou de que carta, era a gravação.
    name: String,
    /// O que a gravação mudava.
    targets: Targets,
    text: String,
    retry: Option<Retry>,
    /// De quem pediu para acompanhar a gravação.
    fate: Option<ArcRwSignal<Fate>>,
    /// O que ela passa a dizer, sem oferecer repetir, se o banco sai e volta.
    doubt: Option<&'static str>,
}

#[derive(Clone, Copy)]
pub(crate) struct Failure {
    pub(crate) access: Access,
    modal: Modal,
    /// As que a pessoa ainda não viu, da mais velha para a mais nova.
    reports: RwSignal<Vec<Report>>,
    /// Quantas já houve.
    count: StoredValue<u32>,
}

impl Failure {
    pub(crate) fn new(access: Access) -> Self {
        Self {
            access,
            modal: Modal::new(),
            reports: RwSignal::new(Vec::new()),
            count: StoredValue::new(0),
        }
    }

    /// Diz o que não deu certo. `retry` só é oferecido se repetir puder resolver.
    pub(crate) fn report<S>(self, write: Write<S>, error: &StoreError, retry: Option<Retry>) {
        let Write {
            title,
            name,
            targets,
            fate,
            ..
        } = write;
        let is_known = !is_unsure(error);
        self.tell(title, name, targets, (error, is_known), retry, fate);
    }

    /// O mesmo, para quem não grava pela fila de [`Write`]. Com o erro vai se é certo que nada foi
    /// gravado.
    pub(crate) fn tell(
        self,
        title: &'static str,
        name: String,
        targets: Targets,
        (error, is_known): (&StoreError, bool),
        retry: Option<Retry>,
        fate: Option<ArcRwSignal<Fate>>,
    ) {
        leptos::logging::error!("{title}: {error}");
        let text = self.why(error, is_known);
        let retry = retry.filter(|_| can_retry(error));
        self.say(title, name, targets, text, retry, fate);
    }

    /// O mesmo, com o texto já pronto.
    pub(crate) fn say(
        self,
        title: &'static str,
        name: String,
        targets: Targets,
        text: String,
        retry: Option<Retry>,
        fate: Option<ArcRwSignal<Fate>>,
    ) {
        self.count.update_value(|count| *count += 1);
        let report = Report {
            number: self.count.get_value(),
            title,
            name,
            targets,
            text,
            retry,
            fate,
            doubt: None,
        };
        self.reports.update(|reports| reports.push(report));
        self.modal.open_when_free();
    }

    /// A última falha só se pode repetir enquanto o banco não sai: depois, ela diz `text`.
    pub(crate) fn doubt_when_lost(self, text: &'static str) {
        self.reports.update(|reports| {
            if let Some(report) = reports.last_mut() {
                report.doubt = Some(text);
            }
        });
    }

    /// O banco saiu e voltou: as que não se podem repetir depois disso.
    pub(crate) fn doubt_all(self) {
        let has_doubt = |report: &Report| report.doubt.is_some();
        if self
            .reports
            .with_untracked(|reports| reports.iter().any(has_doubt))
        {
            self.reports.update(|reports| {
                for report in reports {
                    if let Some(text) = report.doubt.take() {
                        text.clone_into(&mut report.text);
                        report.retry = None;
                    }
                }
            });
        }
    }

    /// O que houve com a mudança, e por quê.
    pub(crate) fn why(self, error: &StoreError, is_known: bool) -> String {
        if is_known {
            format!("Nada foi mudado. {}", self.access.explain(error))
        } else if *error == StoreError::Interrupted {
            // A tela já está relendo.
            "O banco deste aparelho caiu antes de responder. A mudança pode não ter sido gravada."
                .to_owned()
        } else {
            let why = self.access.explain(error);
            format!("A mudança pode não ter sido gravada. {why}")
        }
    }

    /// O aviso está na tela?
    pub(crate) fn is_open(self) -> bool {
        self.modal.is_open()
    }

    /// As falhas que esperam a janela aberta fechar, numa linha.
    pub(crate) fn held(self) -> String {
        if self.modal.is_open() {
            return String::new();
        }
        self.reports.read().iter().map(heading).collect()
    }

    /// Alguma das que esperam pode ser repetida?
    pub(crate) fn can_retry_held(self) -> bool {
        let is_held = !self.modal.is_open();
        is_held
            && self
                .reports
                .read()
                .iter()
                .any(|report| report.retry.is_some())
    }

    /// O título de cada falha e como repetir.
    #[cfg(all(test, target_arch = "wasm32"))]
    pub(crate) fn told(self) -> Vec<(&'static str, Option<Retry>)> {
        let reports = self.reports.read_untracked();
        let told = reports
            .iter()
            .map(|report| (report.title, report.retry.clone()));
        told.collect()
    }

    /// Há uma gravação mais nova nestes alvos: repetir a que falhou a desfaria.
    pub(crate) fn outdate(self, targets: &Targets) {
        self.drop_retries(|report| !report.targets.is_disjoint(targets));
    }

    /// Quem pediu esta gravação já mudou o que ela gravaria.
    pub(crate) fn drop_retry(self, fate: &ArcRwSignal<Fate>) {
        self.drop_retries(|report| report.fate.as_ref() == Some(fate));
    }

    fn drop_retries(self, is_it: impl Fn(&Report) -> bool) {
        let is_old = |report: &Report| report.retry.is_some() && is_it(report);
        if self
            .reports
            .with_untracked(|reports| reports.iter().any(is_old))
        {
            self.reports.update(|reports| {
                let old = reports.iter_mut().filter(|report| is_old(report));
                old.for_each(|report| report.retry = None);
            });
        }
    }
}

/// Com este erro, a gravação pode ter entrado?
pub(crate) fn is_unsure(error: &StoreError) -> bool {
    matches!(error, StoreError::Interrupted | StoreError::Failed(_))
}

/// Repetir o mesmo pedido pode dar certo?
pub(crate) fn can_retry(error: &StoreError) -> bool {
    matches!(
        error,
        StoreError::InUse | StoreError::Interrupted | StoreError::NoSpace | StoreError::Failed(_)
    )
}

/// A linha que diz de que deck é a falha.
fn heading(report: &Report) -> String {
    let Report { title, name, .. } = report;
    if name.is_empty() {
        format!("{title}. ")
    } else {
        format!("\"{name}\": {title}. ")
    }
}

#[component]
pub(crate) fn FailureDialog(failure: Failure) -> impl IntoView {
    let Failure {
        access,
        modal,
        reports,
        ..
    } = failure;
    modal.on_closed(move || reports.set(Vec::new()));
    let is_one = move || reports.read().len() < 2;
    let title = Signal::derive(move || {
        let one = reports.read().first().map(|report| report.title);
        let one = one.filter(|_| is_one());
        one.unwrap_or("Nem tudo foi gravado").to_owned()
    });
    let close = NodeRef::<html::Button>::new();
    let retry = move |number: u32| {
        let find = move |report: &Report| report.number == number;
        let has_retry = move || {
            let reports = reports.read();
            let mut reports = reports.iter();
            reports.any(|report| find(report) && report.retry.is_some())
        };
        let on_click = move || {
            let report =
                reports.with_untracked(|reports| reports.iter().find(|r| find(r)).cloned());
            let Some(retry) = report.and_then(|report| report.retry) else {
                return;
            };
            if reports.with_untracked(Vec::len) == 1 {
                modal.close_then(move || retry());
            } else {
                // O botão com o foco sai com a linha.
                if let Some(close) = close.get_untracked() {
                    let _ = close.focus();
                }
                reports.update(|reports| reports.retain(|report| !find(report)));
                retry();
            }
        };
        move || {
            (has_retry() && !access.is_in_other_tab()).then(|| {
                view! {
                    <div class="dialog-buttons">
                        <Button on_click>"Tentar de novo"</Button>
                    </div>
                }
            })
        }
    };
    // Uma linha que já está na janela não é refeita quando chega outra: o foco fica.
    let row = move |report: Report| {
        let several = heading(&report);
        let Report { number, name, .. } = report;
        // Muda se o banco sai e volta com a janela aberta.
        let text = Memo::new(move |_| {
            let reports = reports.read();
            let mut reports = reports.iter();
            let report = reports.find(|report| report.number == number);
            report.map_or_default(|report| report.text.clone())
        });
        // Sozinha, o título da janela já diz o que não deu certo.
        let one = if name.is_empty() {
            name
        } else {
            format!("\"{name}\". ")
        };
        view! {
            <div>
                <p class="dialog-message" role="alert">
                    <strong>{move || if is_one() { one.clone() } else { several.clone() }}</strong>
                    {text}
                </p>
                {retry(number)}
            </div>
        }
    };
    view! {
        <Dialog modal title>
            // O foco começa no texto, e não num botão: quem abre a janela é o banco, e a
            // tecla que a pessoa já ia apertar a fecharia.
            <div class="dialog-start" tabindex="-1" autofocus>
                <For each=move || reports.get() key=|report| report.number children=row/>
            </div>
            <div class="dialog-buttons">
                <button
                    node_ref=close
                    type="button"
                    class="button ghost"
                    on:click=move |_| modal.close()
                >
                    "Fechar"
                </button>
            </div>
        </Dialog>
    }
}
