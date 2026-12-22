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

type Retry = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone)]
struct Report {
    title: &'static str,
    text: String,
    retry: Option<Retry>,
}

#[derive(Clone, Copy)]
pub(crate) struct Failure {
    modal: Modal,
    report: RwSignal<Option<Report>>,
}

impl Failure {
    pub(crate) fn new() -> Self {
        Self {
            modal: Modal::new(),
            report: RwSignal::new(None),
        }
    }

    /// Diz o que não deu certo. `retry` só é oferecido se repetir puder resolver.
    pub(crate) fn report(self, title: &'static str, error: &StoreError, retry: Retry) {
        leptos::logging::error!("{title}: {error}");
        self.report.set(Some(Report {
            title,
            text: format!("{} Nada foi mudado.", explain(error)),
            retry: can_retry(error).then_some(retry),
        }));
        self.modal.open();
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
    let Failure { modal, report } = failure;
    let title = Signal::derive(move || report.read().as_ref().map_or("", |r| r.title).to_owned());
    let text = move || report.read().as_ref().map(|report| report.text.clone());
    let retry = move || {
        let retry = report.read().as_ref()?.retry.clone()?;
        let on_click = move || {
            let retry = retry.clone();
            modal.close_then(move || retry());
        };
        Some(view! { <Button on_click>"Tentar de novo"</Button> })
    };
    view! {
        <Dialog modal title>
            <p class="dialog-message" role="alert">
                {text}
            </p>
            <div class="dialog-buttons">
                <Button kind=ButtonKind::Ghost on_click=move || modal.close()>
                    "Fechar"
                </Button>
                {retry}
            </div>
        </Dialog>
    }
}
