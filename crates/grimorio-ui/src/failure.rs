//! O aviso de gravação que falhou. É da casca, e não de uma tela: a resposta pode
//! chegar depois que a pessoa mudou de tela.

#![expect(unreachable_pub, reason = "a macro component troca pub(crate) por pub")]

use std::sync::Arc;

use grimorio_core::storage::StoreError;
use leptos::{html, prelude::*};

use crate::{dialogs::Dialog, modal::Modal, parts::Button, writes::Write};

pub(crate) type Retry = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone)]
struct Report {
    number: u32,
    title: &'static str,
    /// De que deck era a gravação.
    name: String,
    /// O que a gravação mudava.
    target: String,
    text: String,
    retry: Option<Retry>,
}

#[derive(Clone, Copy)]
pub(crate) struct Failure {
    modal: Modal,
    /// As que a pessoa ainda não viu, da mais velha para a mais nova.
    reports: RwSignal<Vec<Report>>,
    /// Quantas já houve.
    count: StoredValue<u32>,
}

impl Failure {
    pub(crate) fn new() -> Self {
        Self {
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
            target,
            ..
        } = write;
        self.count.update_value(|count| *count += 1);
        leptos::logging::error!("{title}: {error}");
        let report = Report {
            number: self.count.get_value(),
            title,
            name,
            target,
            text: match error {
                // Pode ter entrado. A tela já está relendo.
                StoreError::Interrupted => "O banco deste aparelho caiu antes de responder. A mudança pode não ter sido gravada: confira antes de tentar de novo.".to_owned(),
                _ => format!("{} Nada foi mudado.", explain(error)),
            },
            retry: retry.filter(|_| can_retry(error)),
        };
        self.reports.update(|reports| reports.push(report));
        self.modal.open();
    }

    /// Há uma gravação mais nova neste alvo: repetir a que falhou a desfaria.
    pub(crate) fn outdate(self, target: &str) {
        let is_old = |report: &Report| report.target == target && report.retry.is_some();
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

/// Repetir o mesmo pedido pode dar certo?
pub(crate) fn can_retry(error: &StoreError) -> bool {
    matches!(
        error,
        StoreError::InUse | StoreError::Interrupted | StoreError::Failed(_)
    )
}

const GENERIC: &str = "O banco deste aparelho não respondeu como devia.";

/// O erro do banco, para quem usa o programa.
pub(crate) fn explain(error: &StoreError) -> String {
    match error {
        StoreError::InUse => "O Grimório está aberto em outra aba. Feche a outra aba.".to_owned(),
        StoreError::NewerSchema { .. } => {
            "Os dados deste aparelho são de uma versão mais nova do Grimório. Recarregue a página para atualizar."
                .to_owned()
        }
        StoreError::NotFound => "Ele não existe mais.".to_owned(),
        StoreError::Invalid(reason) => format!("O pedido não foi aceito: {reason}."),
        StoreError::Unsupported => {
            "Este navegador não deixa o Grimório guardar dados no aparelho. Atualize o navegador ou abra em outro, fora da janela anônima."
                .to_owned()
        }
        // `Failed`, `Interrupted` e o que vier depois.
        _ => GENERIC.to_owned(),
    }
}

#[component]
pub(crate) fn FailureDialog(failure: Failure) -> impl IntoView {
    let Failure { modal, reports, .. } = failure;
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
            has_retry().then(|| {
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
        let Report {
            number,
            title,
            name,
            text,
            ..
        } = report;
        let heading = format!("\"{name}\": {title}. ");
        view! {
            <div>
                <p class="dialog-message" role="alert">
                    {move || (!is_one()).then(|| view! { <strong>{heading.clone()}</strong> })}
                    {text}
                </p>
                {retry(number)}
            </div>
        }
    };
    view! {
        <Dialog modal title>
            <For each=move || reports.get() key=|report| report.number children=row/>
            <div class="dialog-buttons">
                <button
                    node_ref=close
                    type="button"
                    class="button ghost"
                    autofocus
                    on:click=move |_| modal.close()
                >
                    "Fechar"
                </button>
            </div>
        </Dialog>
    }
}
