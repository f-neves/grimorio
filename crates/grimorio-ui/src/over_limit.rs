//! O aviso de cartas acima do limite de cópias. É da casca: a resposta pode chegar
//! depois que a pessoa saiu da tela.

#![expect(unreachable_pub, reason = "a macro component troca pub(crate) por pub")]

use grimorio_core::decks::OverLimit;
use leptos::prelude::*;

use crate::{dialogs::Dialog, modal::Modal, parts::Button};

#[derive(Clone, Copy)]
pub(crate) struct OverLimitNotice {
    modal: Modal,
    /// O nome de cada deck e as cartas dele.
    decks: RwSignal<Vec<(String, Vec<OverLimit>)>>,
}

impl OverLimitNotice {
    pub(crate) fn new() -> Self {
        Self {
            modal: Modal::new(),
            decks: RwSignal::new(Vec::new()),
        }
    }

    /// Os avisos que esperam a janela aberta fechar, numa linha.
    pub(crate) fn held(self) -> String {
        if self.modal.is_open() {
            return String::new();
        }
        let decks = self.decks.read();
        let line =
            |(name, _): &(String, _)| format!("\"{name}\": há cartas acima do limite do formato. ");
        decks.iter().map(line).collect()
    }

    /// Sem carta acima do limite, não faz nada.
    pub(crate) fn report(self, deck: String, cards: Vec<OverLimit>) {
        if !cards.is_empty() {
            self.decks.update(|decks| decks.push((deck, cards)));
            self.modal.open_when_free();
        }
    }
}

#[component]
pub(crate) fn OverLimitDialog(notice: OverLimitNotice) -> impl IntoView {
    let OverLimitNotice { modal, decks } = notice;
    modal.on_closed(move || decks.set(Vec::new()));
    let card =
        |card: OverLimit| view! { <li>{card.name} ": " {card.copies} " de " {card.limit}</li> };
    let deck = move |(name, cards): (String, Vec<OverLimit>)| {
        view! {
            <p class="dialog-message">
                {format!(
                    "Nada foi cortado de \"{name}\". Estas cartas têm mais cópias do que o formato aceita:",
                )}
            </p>
            <ul class="over-limit">{cards.into_iter().map(card).collect_view()}</ul>
        }
    };
    view! {
        <Dialog modal title="Acima do limite do formato">
            {move || decks.get().into_iter().map(deck).collect_view()}
            <div class="dialog-buttons">
                <Button on_click=move || modal.close()>"Entendi"</Button>
            </div>
        </Dialog>
    }
}
