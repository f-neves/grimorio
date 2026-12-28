//! O aviso de que o banco demora. É da casca: vale em qualquer tela.

#![expect(unreachable_pub, reason = "a macro component troca pub(crate) por pub")]

use std::time::Duration;

use leptos::prelude::*;

use crate::{access::Access, parts::Button};

/// Quanto se espera antes de avisar.
pub(crate) const PATIENCE: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Read,
    Write,
}

/// Um pedido que espera resposta.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Wait(u32);

/// Os pedidos sem resposta.
#[derive(Clone, Copy)]
pub(crate) struct Waiting {
    started: StoredValue<u32>,
    open: StoredValue<Vec<(Wait, Kind)>>,
    /// Os que já passaram da conta.
    late: RwSignal<Vec<(Wait, Kind)>>,
    /// Há mudança da coleção no banco, ou na fila.
    collection: RwSignal<bool>,
}

impl Waiting {
    pub(crate) fn new() -> Self {
        Self {
            started: StoredValue::new(0),
            open: StoredValue::new(Vec::new()),
            late: RwSignal::new(Vec::new()),
            collection: RwSignal::new(false),
        }
    }

    /// Quem conta as mudanças da coleção diz se falta gravar alguma.
    pub(crate) fn hold_collection(self, is_saving: bool) {
        if self.collection.get_untracked() != is_saving {
            self.collection.set(is_saving);
        }
    }

    pub(crate) fn is_collection_saving(self) -> bool {
        self.collection.get()
    }

    /// Uma gravação passou da conta?
    pub(crate) fn has_late_write(self) -> bool {
        let late = self.late.read();
        late.iter().any(|(_, kind)| *kind == Kind::Write)
    }

    pub(crate) fn start(self, kind: Kind) -> Wait {
        self.started.update_value(|started| *started += 1);
        let wait = Wait(self.started.get_value());
        self.open.update_value(|open| open.push((wait, kind)));
        set_timeout(
            move || {
                let is_open = self
                    .open
                    .with_value(|open| open.iter().any(|(other, _)| *other == wait));
                if is_open {
                    self.late.update(|late| late.push((wait, kind)));
                }
            },
            PATIENCE,
        );
        wait
    }

    pub(crate) fn end(self, wait: Wait) {
        self.open
            .update_value(|open| open.retain(|(other, _)| *other != wait));
        let is_late = |late: &Vec<(Wait, Kind)>| late.iter().any(|(other, _)| *other == wait);
        if self.late.with_untracked(is_late) {
            self.late
                .update(|late| late.retain(|(other, _)| *other != wait));
        }
    }
}

#[component]
pub(crate) fn WaitingNotice(waiting: Waiting, access: Access) -> impl IntoView {
    let text = Memo::new(move |_| {
        if waiting.has_late_write() {
            Some(
                "O banco deste aparelho está demorando. As últimas mudanças ainda não foram gravadas: fechar ou recarregar agora as perde.",
            )
        } else if access.is_slow() {
            Some("O banco deste aparelho está demorando para abrir.")
        } else if waiting.late.read().is_empty() {
            None
        } else {
            Some("O banco deste aparelho está demorando para responder.")
        }
    });
    let retry = move || {
        access.is_slow().then(|| {
            view! { <Button on_click=move || access.retry()>"Tentar de novo"</Button> }
        })
    };
    let notice = move || {
        let text = text.get()?;
        Some(view! {
            <div class="waiting">
                <p>{text}</p>
                {retry}
            </div>
        })
    };
    // Já está na página quando o texto chega: é assim que o leitor de tela o lê.
    view! { <div role="status">{notice}</div> }
}
