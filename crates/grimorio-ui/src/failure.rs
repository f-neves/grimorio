//! O aviso de gravação que falhou. É da casca, e não de uma tela: a resposta pode
//! chegar depois que a pessoa mudou de tela.

#![expect(unreachable_pub, reason = "a macro component troca pub(crate) por pub")]

use std::sync::Arc;

use grimorio_core::storage::StoreError;
use leptos::prelude::*;

use crate::{
    dialogs::Dialog,
    modal::Modal,
    parts::{Button, ButtonKind},
};

pub(crate) type Retry = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone)]
struct Report {
    title: &'static str,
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
}

impl Failure {
    pub(crate) fn new() -> Self {
        Self {
            modal: Modal::new(),
            reports: RwSignal::new(Vec::new()),
        }
    }

    /// Diz o que não deu certo. `retry` só é oferecido se repetir puder resolver.
    pub(crate) fn report(
        self,
        title: &'static str,
        target: String,
        error: &StoreError,
        retry: Option<Retry>,
    ) {
        leptos::logging::error!("{title}: {error}");
        let report = Report {
            title,
            target,
            text: format!("{} Nada foi mudado.", explain(error)),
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
    matches!(error, StoreError::InUse | StoreError::Failed(_))
}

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
        StoreError::Failed(_) => "O banco deste aparelho não respondeu como devia.".to_owned(),
    }
}

#[component]
pub(crate) fn FailureDialog(failure: Failure) -> impl IntoView {
    let Failure { modal, reports } = failure;
    modal.on_closed(move || reports.set(Vec::new()));
    let is_one = move || reports.read().len() < 2;
    let title = Signal::derive(move || {
        let one = reports.read().first().map(|report| report.title);
        let one = one.filter(|_| is_one());
        one.unwrap_or("Nem tudo foi gravado").to_owned()
    });
    let retry = move |at: usize| {
        let retry = reports.read().get(at)?.retry.clone()?;
        let on_click = move || {
            let retry = retry.clone();
            if reports.with_untracked(Vec::len) == 1 {
                modal.close_then(move || retry());
            } else {
                reports.update(|reports| drop(reports.remove(at)));
                retry();
            }
        };
        Some(view! { <Button on_click>"Tentar de novo"</Button> })
    };
    let rows = move || {
        let row = |(at, report): (usize, &Report)| {
            let title = (!is_one()).then(|| view! { <strong>{report.title} ". "</strong> });
            view! {
                <p class="dialog-message" role="alert">
                    {title}
                    {report.text.clone()}
                </p>
                {(!is_one())
                    .then(|| view! { <div class="dialog-buttons">{retry(at)}</div> })}
            }
        };
        reports.read().iter().enumerate().map(row).collect_view()
    };
    view! {
        <Dialog modal title>
            {rows}
            <div class="dialog-buttons">
                <Button kind=ButtonKind::Ghost on_click=move || modal.close()>
                    "Fechar"
                </Button>
                {move || is_one().then(|| retry(0))}
            </div>
        </Dialog>
    }
}
