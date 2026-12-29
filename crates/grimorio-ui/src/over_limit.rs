//! O aviso do limite de cópias: o que não coube num deck, e o que já estava acima. É da casca: a
//! resposta pode chegar depois que a pessoa saiu da tela.

#![expect(unreachable_pub, reason = "a macro component troca pub(crate) por pub")]

use grimorio_core::decks::{LeftOut, OverLimit};
use leptos::prelude::*;

use crate::{dialogs::Dialog, modal::Modal, parts::Button};

/// Com mais cartas que isto, a lista do que não coube só aparece ao tocar no resumo.
const LISTED: usize = 3;

/// O que não coube de um pedido.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Rest {
    card: LeftOut,
    /// Saía do maybeboard, e continua lá.
    stays: bool,
}

/// O que dizer de um deck.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
struct Told {
    name: String,
    rests: Vec<Rest>,
    /// As que já passavam do limite.
    over: Vec<OverLimit>,
}

impl Told {
    /// Junta o que chegou depois. Uma carta que não coube não se repete entre as que passavam.
    fn merge(&mut self, new: Self) {
        self.name = new.name;
        for rest in new.rests {
            let is_same =
                |old: &&mut Rest| old.stays == rest.stays && old.card.name == rest.card.name;
            match self.rests.iter_mut().find(is_same) {
                Some(Rest { card, .. }) => {
                    card.entered = card.entered.saturating_add(rest.card.entered);
                    card.left_out = card.left_out.saturating_add(rest.card.left_out);
                    card.limit = rest.card.limit;
                }
                None => self.rests.push(rest),
            }
        }
        for card in new.over {
            match self.over.iter_mut().find(|old| old.name == card.name) {
                Some(old) => *old = card,
                None => self.over.push(card),
            }
        }
        let rests = &self.rests;
        self.over
            .retain(|over| rests.iter().all(|rest| rest.card.name != over.name));
    }

    /// Numa linha, para quem está com outra janela aberta.
    fn heading(&self) -> String {
        let name = &self.name;
        if self.rests.is_empty() {
            format!("\"{name}\": há cartas acima do limite do formato. ")
        } else {
            format!("\"{name}\": nem tudo entrou, por causa do limite do formato. ")
        }
    }
}

/// O que não coube de uma carta.
pub(crate) fn rest_text(card: &LeftOut, stays: bool) -> String {
    let LeftOut {
        name,
        entered,
        left_out,
        limit,
        ..
    } = card;
    let entered = match entered {
        0 => "não entrou nenhuma".to_owned(),
        1 => "entrou 1".to_owned(),
        _ => format!("entraram {entered}"),
    };
    let rest = match (left_out, stays) {
        (1, false) => "1 ficou de fora".to_owned(),
        (_, false) => format!("{left_out} ficaram de fora"),
        (1, true) => "1 continua no maybeboard".to_owned(),
        (_, true) => format!("{left_out} continuam no maybeboard"),
    };
    format!("{name}: {entered}, e {rest}. O limite é {limit}.")
}

/// Quantas cópias de uma carta o deck aceita, e quantas ainda cabem.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Room {
    pub(crate) limit: u32,
    pub(crate) free: u32,
}

impl Room {
    pub(crate) fn text(self) -> String {
        let limit = match self.limit {
            1 => "1 cópia desta carta".to_owned(),
            limit => format!("{limit} cópias desta carta, somando todas as edições"),
        };
        let free = match self.free {
            0 => "Não cabe mais nenhuma.".to_owned(),
            1 => "Cabe mais 1.".to_owned(),
            free => format!("Cabem mais {free}."),
        };
        format!("O deck aceita até {limit}. {free}")
    }

    /// Por que não cabe mais, numa linha. `None` quando ainda cabe.
    pub(crate) fn full(self) -> Option<String> {
        (self.free == 0).then(|| format!("Não cabe mais nenhuma: o limite é {}.", self.limit))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct OverLimitNotice {
    modal: Modal,
    decks: RwSignal<Vec<Told>>,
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
        self.decks.read().iter().map(Told::heading).collect()
    }

    /// Diz o que não coube e o que está acima do limite. Sem nada disso, não faz nada.
    pub(crate) fn report(
        self,
        name: String,
        over: Vec<OverLimit>,
        left_out: Vec<LeftOut>,
        stays: bool,
    ) {
        if over.is_empty() && left_out.is_empty() {
            return;
        }
        let rests = left_out.into_iter().map(|card| Rest { card, stays });
        let told = Told {
            name,
            rests: rests.collect(),
            over,
        };
        self.decks.update(|decks| add(decks, told));
        self.modal.open_when_free();
    }
}

/// Um aviso por deck, com a última conta de cada carta.
fn add(decks: &mut Vec<Told>, new: Told) {
    let deck_of = |told: &Told| {
        let rest = told.rests.first().map(|rest| &rest.card.deck_id);
        rest.or(told.over.first().map(|card| &card.deck_id))
            .cloned()
    };
    let id = deck_of(&new);
    if let Some(old) = decks.iter_mut().find(|old| deck_of(old) == id) {
        old.merge(new);
    } else {
        let mut told = Told::default();
        told.merge(new);
        decks.push(told);
    }
}

/// O que se mostra de um deck: o que não coube e o que já passava.
fn parts(told: &Told) -> Vec<AnyView> {
    let Told { name, rests, over } = told;
    let mut parts = Vec::new();
    if !rests.is_empty() {
        let copies = rests.iter().map(|rest| u64::from(rest.card.left_out));
        let summary = (rests.len() > LISTED).then(|| {
            let (count, copies) = (rests.len(), copies.sum::<u64>());
            format!("{count} cartas passaram do limite: {copies} cópias ficaram de fora")
        });
        let rows = rests.iter().map(|rest| rest_text(&rest.card, rest.stays));
        parts.push(part(
            format!("Nem tudo entrou em \"{name}\", por causa do limite de cópias do formato."),
            summary,
            rows.collect(),
        ));
    }
    if !over.is_empty() {
        let row = |card: &OverLimit| format!("{}: {} de {}", card.name, card.copies, card.limit);
        // Junto do que ficou de fora, a frase é só das que já passavam.
        let message = if rests.is_empty() {
            format!(
                "Nada foi cortado de \"{name}\". Estas cartas têm mais cópias do que o formato aceita:"
            )
        } else {
            "Estas já passavam do limite, e continuam acima dele:".to_owned()
        };
        parts.push(part(message, None, over.iter().map(row).collect()));
    }
    parts
}

/// Uma frase e a lista dela. Com resumo, a lista só aparece ao tocar nele.
fn part(message: String, summary: Option<String>, rows: Vec<String>) -> AnyView {
    let rows = rows.into_iter().map(|row| view! { <li>{row}</li> });
    let list = view! { <ul class="over-limit">{rows.collect_view()}</ul> }.into_any();
    let list = match summary {
        Some(summary) => view! {
            <details class="over-limit-more">
                <summary>{summary}</summary>
                {list}
            </details>
        }
        .into_any(),
        None => list,
    };
    view! {
        <p class="dialog-message">{message}</p>
        {list}
    }
    .into_any()
}

#[component]
pub(crate) fn OverLimitDialog(notice: OverLimitNotice) -> impl IntoView {
    let OverLimitNotice { modal, decks } = notice;
    modal.on_closed(move || decks.set(Vec::new()));
    view! {
        <Dialog modal title="Limite de cópias">
            {move || decks.read().iter().flat_map(parts).collect_view()}
            <div class="dialog-buttons">
                <Button on_click=move || modal.close()>"Entendi"</Button>
            </div>
        </Dialog>
    }
}

#[cfg(test)]
mod tests {
    use grimorio_core::decks::{DeckId, LeftOut, OverLimit};

    use super::{Rest, Room, Told, add, rest_text};

    fn over(deck: &str, name: &str, copies: u64) -> OverLimit {
        OverLimit {
            deck_id: DeckId(deck.to_owned()),
            name: name.to_owned(),
            copies,
            limit: 4,
        }
    }

    fn rest(name: &str, entered: u32, left_out: u32) -> Rest {
        let card = LeftOut {
            deck_id: DeckId("a".to_owned()),
            name: name.to_owned(),
            entered,
            left_out,
            limit: 4,
        };
        Rest { card, stays: false }
    }

    fn told(rests: Vec<Rest>, over: Vec<OverLimit>) -> Told {
        Told {
            name: "Burn".to_owned(),
            rests,
            over,
        }
    }

    #[test]
    fn a_deck_is_warned_about_once() {
        let mut decks = Vec::new();
        for copies in 5..10 {
            add(
                &mut decks,
                told(Vec::new(), vec![over("a", "Shock", copies)]),
            );
        }
        add(&mut decks, told(Vec::new(), vec![over("a", "Raio", 5)]));
        // Outro deck com o mesmo nome continua à parte.
        add(&mut decks, told(Vec::new(), vec![over("b", "Shock", 6)]));
        let cards = vec![over("a", "Shock", 9), over("a", "Raio", 5)];
        let expected = [
            told(Vec::new(), cards),
            told(Vec::new(), vec![over("b", "Shock", 6)]),
        ];
        assert_eq!(decks, expected);
    }

    #[test]
    fn what_did_not_fit_adds_up_and_is_said_once() {
        let mut decks = Vec::new();
        let first = told(vec![rest("Raio", 1, 2)], vec![over("a", "Raio", 5)]);
        add(&mut decks, first);
        let next = told(vec![rest("Raio", 0, 1)], vec![over("a", "Shock", 6)]);
        add(&mut decks, next);
        let expected = told(vec![rest("Raio", 1, 3)], vec![over("a", "Shock", 6)]);
        assert_eq!(decks, [expected]);
    }

    #[test]
    fn it_says_how_many_came_in() {
        let text =
            |entered, left_out, stays| rest_text(&rest("Raio", entered, left_out).card, stays);
        assert_eq!(
            text(2, 1, false),
            "Raio: entraram 2, e 1 ficou de fora. O limite é 4."
        );
        assert_eq!(
            text(0, 3, false),
            "Raio: não entrou nenhuma, e 3 ficaram de fora. O limite é 4."
        );
        assert_eq!(
            text(1, 2, true),
            "Raio: entrou 1, e 2 continuam no maybeboard. O limite é 4."
        );
    }

    #[test]
    fn it_says_how_many_still_fit() {
        let text = |limit, free| Room { limit, free }.text();
        assert_eq!(
            text(1, 0),
            "O deck aceita até 1 cópia desta carta. Não cabe mais nenhuma."
        );
        assert_eq!(
            text(4, 3),
            "O deck aceita até 4 cópias desta carta, somando todas as edições. Cabem mais 3."
        );
        let full = |free| Room { limit: 4, free }.full();
        assert_eq!(full(1), None);
        assert_eq!(
            full(0).as_deref(),
            Some("Não cabe mais nenhuma: o limite é 4.")
        );
    }
}
