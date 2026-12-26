//! O que a janela de pôr uma carta na coleção mostra, no pedaço de mudar a coleção: a busca e a
//! escolha da edição são as do deck, com a condição, o proxy e o local.

use grimorio_core::{
    collection::{LocationId, NewCollectionCard, Shelves},
    csv::CardCondition,
    search::FoundCard,
};
use leptos::prelude::*;

use super::{
    Found,
    act::{opens_window, saving, undo_bar},
    change::{Change, Edits, Words},
    ready,
};
use crate::{
    add_card::{Adding, Cards, Chosen, card_finder, choice_window, picker},
    collection_list::counted,
    deck_code::{Code, DeckCode},
    filters::mark_button,
    modal::Modal,
};

/// O que o pedaço precisa da tela.
pub(crate) struct AddWork {
    pub(super) modal: Modal,
    /// A da carta escolhida, por cima dela.
    pub(super) choice: Modal,
    /// O banco saiu e voltou, e as duas estão fechando: o que se escolheu não vale.
    pub(super) is_lost: RwSignal<bool>,
    /// Onde está a busca de cartas, que já chegou.
    pub(super) deck: DeckCode,
    /// A fila.
    pub(super) edits: Edits,
    /// O local em que ela começa.
    pub(super) place: Option<LocationId>,
}

/// O local escolhido, que fica de uma carta para a outra.
#[derive(Clone, Copy)]
struct Goal {
    place: RwSignal<Option<LocationId>>,
    /// Os que há, com "Sem local".
    all: Memo<Vec<(Option<LocationId>, String)>>,
}

impl Goal {
    fn new(shelves: RwSignal<Found<Shelves>>, place: Option<LocationId>) -> Self {
        let all = Memo::new(move |_| {
            let mut all = vec![(None, "Sem local".to_owned())];
            if let Some(shelves) = ready(&shelves.read()) {
                let locations = shelves.locations.iter();
                all.extend(locations.map(|one| (Some(one.id.clone()), one.name.clone())));
            }
            all
        });
        Self {
            place: RwSignal::new(place),
            all,
        }
    }

    /// Onde ele está na lista. `None` se saiu da coleção com a janela aberta.
    fn at(self) -> Option<usize> {
        let place = self.place.read();
        self.all.read().iter().position(|(id, _)| *id == *place)
    }

    /// Ele e o nome.
    fn chosen(self) -> Option<(Option<LocationId>, String)> {
        let at = self.at()?;
        self.all.read().get(at).cloned()
    }

    fn picker(self) -> AnyView {
        // O que saiu não passa a outro calado: a pessoa escolhe de novo.
        let is_gone = Memo::new(move |_| self.at().is_none());
        let labels = Memo::new(move |_| {
            let ask = is_gone.get().then(|| "Escolha o local".to_owned());
            let all = self.all.read();
            let names = all.iter().map(|(_, name)| name.clone());
            ask.into_iter().chain(names).collect::<Vec<_>>()
        });
        let pick = move |at: usize| {
            let at = at.checked_sub(usize::from(is_gone.get_untracked()));
            let all = self.all.read_untracked();
            if let Some((place, _)) = at.and_then(|at| all.get(at)) {
                self.place.set(place.clone());
            }
        };
        let trouble = move || {
            let text = "O local escolhido não existe mais. Escolha outro.";
            is_gone.get().then_some(text)
        };
        view! {
            {picker(
                "Local",
                labels.into(),
                Signal::derive(move || self.at().unwrap_or_default()),
                Callback::new(pick),
            )}
            <p class="deck-hint" role="status">
                {trouble}
            </p>
        }
        .into_any()
    }
}

const CONDITIONS: [(CardCondition, &str); 5] = [
    (CardCondition::NearMint, "NM · Praticamente nova"),
    (CardCondition::SlightlyPlayed, "SP · Pouco usada"),
    (CardCondition::ModeratelyPlayed, "MP · Usada"),
    (CardCondition::HeavilyPlayed, "HP · Muito usada"),
    (CardCondition::Damaged, "DMG · Danificada"),
];

fn condition_picker(condition: RwSignal<CardCondition>) -> AnyView {
    let at = move || {
        let now = condition.get();
        CONDITIONS.iter().position(|(one, _)| *one == now)
    };
    picker(
        "Condição",
        Signal::stored(CONDITIONS.map(|(_, label)| label.to_owned()).to_vec()),
        Signal::derive(move || at().unwrap_or_default()),
        Callback::new(move |at: usize| {
            if let Some((picked, _)) = CONDITIONS.get(at) {
                condition.set(*picked);
            }
        }),
    )
}

/// O que a barra diz quando a carta entra, e depois de desfeita.
fn words(name: &str, copies: u32, is_proxy: bool, place: Option<&str>) -> Words {
    let (one, many) = if is_proxy {
        ("proxy", "proxies")
    } else {
        ("cópia", "cópias")
    };
    let copies = (counted(copies.into(), one, many), copies == 1);
    let (copies, left) = (copies.0, if copies.1 { "saiu" } else { "saíram" });
    let (to, from) = match place {
        Some(place) => (format!("em {place}"), format!("de {place}")),
        None => ("sem local".to_owned(), "da coleção".to_owned()),
    };
    Words {
        done: format!("{name}: {copies} {to}"),
        undone: format!("{copies} de {name} {left} {from}"),
    }
}

/// O conteúdo da janela. Cada vez que ela abre, começa do zero.
pub(crate) fn add_work(work: AddWork) -> AnyView {
    let AddWork {
        modal,
        choice,
        is_lost,
        deck,
        edits,
        place,
    } = work;
    let Code::Ready((_, cards)) = untrack(|| deck.get()) else {
        return ().into_any();
    };
    let cards = Cards::new(cards);
    let goal = Goal::new(edits.shelves, place);
    // Estes não passam de uma carta para a outra.
    let condition = RwSignal::new(CardCondition::NearMint);
    let is_proxy = RwSignal::new(false);
    // A barra só diz algo aqui depois da primeira carta.
    let has_added = RwSignal::new(false);
    let add = move |chosen: Chosen| {
        let Some((location, place)) = untrack(|| goal.chosen()) else {
            return;
        };
        let Chosen {
            card: FoundCard { name, printing },
            finish,
            quantity,
        } = chosen;
        let proxy = is_proxy.get_untracked();
        let known = location.is_some().then_some(&*place);
        let words = words(&name, quantity, proxy, known);
        let title = format!("{name} · {place}");
        let card = NewCollectionCard {
            name,
            location,
            quantity,
            finish,
            condition: condition.get_untracked(),
            proxy,
            for_trade: false,
            printing: Some(printing),
        };
        choice.close_then(move || {
            if is_lost.get_untracked() {
                return;
            }
            has_added.set(true);
            edits.push(Change::Add(Box::new(card)), title, words, Vec::new());
        });
    };
    let layout = move |[edition, quantity, buttons]: [AnyView; 3]| {
        let proxy = mark_button(
            "chip",
            None,
            Some(is_proxy.into()),
            Callback::new(move |()| is_proxy.update(|is_proxy| *is_proxy = !*is_proxy)),
            "Proxy".into_any(),
        );
        view! {
            <div class="card-fields">
                {edition} {condition_picker(condition)} <div>{proxy}</div> {quantity}
            </div>
            // O local fica à vista com o botão, por mais que a janela role.
            <div class="choice-foot">
                {goal.picker()} <div class="dialog-buttons">{saving(edits)} {buttons}</div>
            </div>
        }
        .into_any()
    };
    let said = move |()| {
        let bar = move || has_added.get().then(|| undo_bar(edits));
        view! { <div class="add-said">{bar}</div> }.into_any()
    };
    let adding = Adding {
        cards,
        choice,
        card: RwSignal::new(None),
        opening: Callback::new(move |()| {
            condition.set(CardCondition::NearMint);
            is_proxy.set(false);
            opens_window();
        }),
        said: Callback::new(said),
        layout: Callback::new(layout),
        can: Signal::derive(move || edits.is_free() && goal.at().is_some()),
        add: Callback::new(add),
    };
    view! { <div class="collection-add">{card_finder(adding, modal)} {choice_window(adding)}</div> }
        .into_any()
}

#[cfg(test)]
mod tests {
    use super::words;

    #[test]
    fn it_says_what_came_in_and_where() {
        let one = words("Raio", 1, false, Some("Caixa A"));
        assert_eq!(one.done, "Raio: 1 cópia em Caixa A");
        assert_eq!(one.undone, "1 cópia de Raio saiu de Caixa A");
        let two = words("Raio", 2, true, None);
        assert_eq!(two.done, "Raio: 2 proxies sem local");
        assert_eq!(two.undone, "2 proxies de Raio saíram da coleção");
    }
}
