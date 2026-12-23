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
            self.decks.update(|decks| merge(decks, deck, cards));
            self.modal.open_when_free();
        }
    }
}

/// Um aviso por deck, com a última conta de cada carta.
fn merge(decks: &mut Vec<(String, Vec<OverLimit>)>, name: String, cards: Vec<OverLimit>) {
    let is_same = |(_, old): &&mut (String, Vec<OverLimit>)| {
        old.first().map(|card| &card.deck_id) == cards.first().map(|card| &card.deck_id)
    };
    let Some((known, old)) = decks.iter_mut().find(is_same) else {
        decks.push((name, cards));
        return;
    };
    *known = name;
    for card in cards {
        match old.iter_mut().find(|old| old.name == card.name) {
            Some(old) => *old = card,
            None => old.push(card),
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

#[cfg(test)]
mod tests {
    use grimorio_core::decks::{DeckId, OverLimit};

    use super::merge;

    #[test]
    fn a_deck_is_warned_about_once() {
        let over = |deck: &str, name: &str, copies| OverLimit {
            deck_id: DeckId(deck.to_owned()),
            name: name.to_owned(),
            copies,
            limit: 4,
        };
        let mut decks = Vec::new();
        for copies in 5..10 {
            merge(
                &mut decks,
                "Burn".to_owned(),
                vec![over("a", "Shock", copies)],
            );
        }
        merge(&mut decks, "Burn".to_owned(), vec![over("a", "Raio", 5)]);
        // Outro deck com o mesmo nome continua à parte.
        merge(&mut decks, "Burn".to_owned(), vec![over("b", "Shock", 6)]);
        let cards = vec![over("a", "Shock", 9), over("a", "Raio", 5)];
        let expected = [
            ("Burn".to_owned(), cards),
            ("Burn".to_owned(), vec![over("b", "Shock", 6)]),
        ];
        assert_eq!(decks, expected);
    }
}
