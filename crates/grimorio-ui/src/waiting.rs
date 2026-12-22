//! O aviso de que o banco demora. É da casca: vale em qualquer tela.

#![expect(unreachable_pub, reason = "a macro component troca pub(crate) por pub")]

use std::time::Duration;

use leptos::prelude::*;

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
}

impl Waiting {
    pub(crate) fn new() -> Self {
        Self {
            started: StoredValue::new(0),
            open: StoredValue::new(Vec::new()),
            late: RwSignal::new(Vec::new()),
        }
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
pub(crate) fn WaitingNotice(waiting: Waiting) -> impl IntoView {
    let text = move || {
        let late = waiting.late.read();
        let last = late
            .iter()
            .map(|(_, kind)| *kind)
            .max_by_key(|kind| *kind == Kind::Write)?;
        let text = match last {
            Kind::Read => "O banco deste aparelho está demorando para responder.",
            Kind::Write => {
                "O banco deste aparelho está demorando. As últimas mudanças ainda não foram gravadas: recarregar ou fechar a página agora as perde."
            }
        };
        Some(view! { <p class="waiting">{text}</p> })
    };
    // Já está na página quando o texto chega: é assim que o leitor de tela o lê.
    view! { <div role="status">{text}</div> }
}
