//! O que se pode mudar numa carta da coleção, e como saber se a mudança entrou. Tudo o que a
//! mudança não cita fica como está: o local, as outras marcas e as cópias que ficaram de fora.

use std::{collections::HashSet, sync::Arc};

use grimorio_core::{
    collection::{
        CollectionCard, CollectionCardId, CollectionEdit, CollectionStore, CollectionWritten,
        CopiesEdit, LocationId, SomeCopies,
    },
    csv::{CardCondition, CardFinish},
    decks::Printing,
    storage::Reply,
    tags::TagEdit,
    text::normalize_name,
};

use super::change::{Line, Remake};
use crate::collection_list::by_key;

/// Uma mudança, a mesma em todas as cartas escolhidas.
#[derive(Clone)]
pub(super) enum Wish {
    Condition(CardCondition),
    Finish(CardFinish),
    /// A edição, e o acabamento em que ela existe.
    Edition(Box<Printing>, CardFinish),
    Proxy(bool),
    Trade(bool),
    /// Só em linhas inteiras: a linha não se divide por elas.
    Tags(TagEdit),
}

impl Wish {
    /// Como a carta fica.
    pub(super) fn apply(&self, card: &CollectionCard) -> CollectionCard {
        let mut card = card.clone();
        match self {
            Self::Condition(condition) => card.condition = *condition,
            Self::Finish(finish) => card.finish = *finish,
            Self::Edition(printing, finish) => {
                card.printing_id = Some(printing.id.clone());
                card.oracle_id = Some(printing.oracle_id.clone());
                card.printing = Some(Printing::clone(printing));
                card.finish = *finish;
            }
            Self::Proxy(proxy) => card.proxy = *proxy,
            Self::Trade(for_trade) => card.for_trade = *for_trade,
            Self::Tags(edit) => {
                card.tags.retain(|tag| !edit.take.contains(tag));
                for tag in &edit.put {
                    if !card.tags.contains(tag) {
                        card.tags.push(tag.clone());
                    }
                }
            }
        }
        card
    }

    /// A carta já é assim?
    pub(super) fn is_in(&self, card: &CollectionCard) -> bool {
        Line::of(&self.apply(card)) == Line::of(card)
    }
}

/// O que faz duas linhas do banco serem a mesma.
type Kin = (
    Option<LocationId>,
    String,
    CardFinish,
    CardCondition,
    bool,
    bool,
);

fn kin(card: &CollectionCard) -> Kin {
    let printing = card.printing_id.clone();
    (
        card.location.clone(),
        printing.unwrap_or_else(|| normalize_name(&card.name)),
        card.finish,
        card.condition,
        card.proxy,
        card.for_trade,
    )
}

/// A linha a que as cópias desta se juntam com a mudança, se as etiquetas dela são outras: elas ficam
/// com as da linha.
pub(super) fn joined<'a>(
    wish: &Wish,
    card: &CollectionCard,
    all: &'a [CollectionCard],
) -> Option<&'a CollectionCard> {
    let goal = kin(&wish.apply(card));
    let twin = all
        .iter()
        .find(|other| other.id != card.id && kin(other) == goal)?;
    let is_same =
        twin.tags.len() == card.tags.len() && twin.tags.iter().all(|tag| card.tags.contains(tag));
    (!is_same).then_some(twin)
}

/// Uma mudança nestas linhas, ou só em `part` cópias da única que há.
pub(super) struct Edited {
    wish: Wish,
    cards: Vec<CollectionCard>,
    part: Option<u32>,
    /// Quantas cópias já eram como elas vão ficar, nos mesmos locais. `None` se não se sabe.
    there: Option<u64>,
}

impl Edited {
    /// `all` são as cartas da tela. As que já são assim ficam de fora.
    pub(super) fn new(
        wish: Wish,
        mut cards: Vec<CollectionCard>,
        part: Option<u32>,
        all: &[CollectionCard],
    ) -> Self {
        cards.retain(|card| !wish.is_in(card));
        let mut edited = Self {
            wish,
            cards,
            part,
            there: None,
        };
        // A carta aberta que já saiu da lista tem as iguais a ela em outro local.
        let lines = by_key(all);
        let mut ids = edited.cards.iter().map(|card| &*card.id.0);
        if ids.all(|id| lines.contains_key(id)) {
            edited.there = Some(edited.alike(all));
        }
        edited
    }

    pub(super) fn cards(&self) -> &[CollectionCard] {
        &self.cards
    }

    /// Quantas destas cópias são como as mudadas vão ficar.
    fn alike(&self, all: &[CollectionCard]) -> u64 {
        let goals: HashSet<Kin> = self
            .cards
            .iter()
            .map(|card| kin(&self.after(card)))
            .collect();
        let alike = all.iter().filter(|card| goals.contains(&kin(card)));
        alike.map(|card| u64::from(card.quantity)).sum()
    }

    /// Quantas cópias mudam de linha.
    fn moved(&self) -> u64 {
        let moved = self
            .cards
            .iter()
            .filter(|card| kin(&self.after(card)) != kin(card));
        moved
            .map(|card| u64::from(self.part.unwrap_or(card.quantity)))
            .sum()
    }

    fn ids(&self) -> Vec<CollectionCardId> {
        self.cards.iter().map(|card| card.id.clone()).collect()
    }

    fn edit(&self) -> (Option<Printing>, Option<CardFinish>, Option<CardCondition>) {
        match &self.wish {
            Wish::Condition(condition) => (None, None, Some(*condition)),
            Wish::Finish(finish) => (None, Some(*finish), None),
            Wish::Edition(printing, finish) => {
                (Some(Printing::clone(printing)), Some(*finish), None)
            }
            _ => (None, None, None),
        }
    }
}

impl Remake for Edited {
    fn send(&self, store: &dyn CollectionStore) -> Reply<CollectionWritten> {
        let (printing, finish, condition) = self.edit();
        if let (Some(quantity), [card]) = (self.part, &*self.cards) {
            let card = card.id.clone();
            return store.edit_copies(CopiesEdit {
                copies: SomeCopies { card, quantity },
                printing,
                finish,
                condition,
                proxy: match self.wish {
                    Wish::Proxy(proxy) => Some(proxy),
                    _ => None,
                },
                for_trade: match self.wish {
                    Wish::Trade(for_trade) => Some(for_trade),
                    _ => None,
                },
                tags: TagEdit::default(),
            });
        }
        match &self.wish {
            Wish::Proxy(proxy) => store.set_proxy(self.ids(), *proxy),
            Wish::Trade(for_trade) => store.set_for_trade(self.ids(), *for_trade),
            Wish::Tags(edit) => store.tag_cards(self.ids(), edit.clone()),
            _ => {
                let edit = |card| CollectionEdit {
                    card,
                    printing: printing.clone(),
                    name: None,
                    finish,
                    condition,
                };
                store.edit_cards(self.ids().into_iter().map(edit).collect())
            }
        }
    }

    fn title(&self) -> &'static str {
        match self.wish {
            Wish::Condition(_) => "Não consegui mudar a condição",
            Wish::Finish(_) => "Não consegui mudar o acabamento",
            Wish::Edition(..) => "Não consegui mudar a edição",
            Wish::Proxy(_) => "Não consegui mudar a marca de proxy",
            Wish::Trade(_) => "Não consegui mudar a marca de troca",
            Wish::Tags(_) => "Não consegui mudar as etiquetas",
        }
    }

    fn cards(&self) -> &[CollectionCard] {
        &self.cards
    }

    fn after(&self, card: &CollectionCard) -> CollectionCard {
        self.wish.apply(card)
    }

    fn landed(&self, now: &[CollectionCard]) -> Option<bool> {
        let gained = self.alike(now).checked_sub(self.there?)?;
        let lines = by_key(now);
        let find = |card: &CollectionCard| lines.get(&*card.id.0).copied().flatten();
        let is_still = |card: &CollectionCard, quantity: u32| {
            let was = CollectionCard {
                quantity,
                ..card.clone()
            };
            find(card).is_some_and(|now| Line::of(now) == Line::of(&was))
        };
        let mut cards = self.cards.iter();
        if gained == 0 && cards.clone().all(|card| is_still(card, card.quantity)) {
            return Some(false);
        }
        let has_landed = gained == self.moved()
            && cards.all(|card| match self.part {
                Some(part) => is_still(card, card.quantity.saturating_sub(part)),
                // A que se juntou a outra saiu.
                None => find(card).is_none_or(|now| self.wish.is_in(now)),
            });
        has_landed.then_some(true)
    }
}

/// Para a fila.
pub(super) fn remake(edited: Edited) -> Arc<dyn Remake> {
    Arc::new(edited)
}

#[cfg(test)]
mod tests {
    use grimorio_core::{
        collection::{CollectionCard, CollectionCardId, LocationId},
        csv::{CardCondition, CardFinish},
        tags::{TagEdit, TagKey},
    };

    use super::{Edited, Wish, joined};
    use crate::collection_view::change::Remake;

    fn card(id: &str, quantity: u32, condition: CardCondition) -> CollectionCard {
        CollectionCard {
            id: CollectionCardId(id.to_owned()),
            location: Some(LocationId("caixa".to_owned())),
            name: "Opt".to_owned(),
            quantity,
            finish: CardFinish::Nonfoil,
            condition,
            proxy: false,
            for_trade: false,
            oracle_id: None,
            printing_id: None,
            printing: None,
            added_at: 0,
            tags: Vec::new(),
        }
    }

    const NEW: CardCondition = CardCondition::NearMint;
    const USED: CardCondition = CardCondition::HeavilyPlayed;

    /// Quatro novas e duas usadas, com as novas passando a usadas.
    fn worn(part: Option<u32>) -> Edited {
        let all = [card("a", 4, NEW), card("b", 2, USED)];
        Edited::new(Wish::Condition(USED), all[..1].to_vec(), part, &all)
    }

    #[test]
    fn an_edit_without_an_answer_is_told_by_both_lines() {
        let some = worn(Some(1));
        let now = |new, used| [card("a", new, NEW), card("b", used, USED)];
        assert_eq!(some.landed(&now(3, 3)), Some(true));
        assert_eq!(some.landed(&now(4, 2)), Some(false));
        // Uma das linhas diz outra coisa.
        assert_eq!(some.landed(&now(4, 3)), None);
        assert_eq!(some.landed(&now(3, 2)), None);

        let all = worn(None);
        assert_eq!(all.landed(&[card("b", 6, USED)]), Some(true));
        assert_eq!(all.landed(&[card("b", 2, USED)]), None);
        assert_eq!(all.landed(&now(4, 2)), Some(false));
    }

    #[test]
    fn a_card_out_of_the_list_leaves_the_doubt() {
        let away = Edited::new(
            Wish::Condition(USED),
            vec![card("a", 4, NEW)],
            None,
            &[card("b", 2, USED)],
        );
        assert_eq!(away.landed(&[card("a", 4, NEW), card("b", 2, USED)]), None);
    }

    #[test]
    fn only_the_cards_that_change_are_asked_for() {
        let all = [card("a", 4, NEW), card("b", 2, USED)];
        let edited = Edited::new(Wish::Condition(USED), all.to_vec(), None, &all);
        assert_eq!(edited.cards().len(), 1);
        // Nada além da condição muda.
        let after = edited.after(&all[0]);
        assert_eq!(
            CollectionCard {
                condition: NEW,
                ..after
            },
            all[0]
        );
    }

    #[test]
    fn a_copy_takes_the_tags_of_the_line_it_joins() {
        let tagged = |id, condition, tags: &[&str]| CollectionCard {
            tags: tags.iter().map(|tag| TagKey((*tag).to_owned())).collect(),
            ..card(id, 4, condition)
        };
        let wish = Wish::Condition(USED);
        let mine = tagged("a", NEW, &["ramp", "draw"]);
        let join = |other: CollectionCard| {
            let all = [mine.clone(), other];
            joined(&wish, &mine, &all).map(|twin| twin.id.0.clone())
        };
        assert_eq!(join(tagged("b", USED, &["ramp"])), Some("b".to_owned()));
        assert_eq!(join(tagged("b", USED, &[])), Some("b".to_owned()));
        assert_eq!(join(tagged("b", USED, &["draw", "ramp"])), None);
        // Não é a linha a que ela se junta.
        assert_eq!(join(tagged("b", NEW, &[])), None);
    }

    #[test]
    fn tags_without_an_answer_are_told_by_the_line() {
        let all = [card("a", 4, NEW)];
        let ramp = TagKey("ramp".to_owned());
        let edit = TagEdit {
            put: vec![ramp.clone()],
            take: Vec::new(),
        };
        let edited = Edited::new(Wish::Tags(edit), all.to_vec(), None, &all);
        let mut tagged = all[0].clone();
        tagged.tags.push(ramp);
        assert_eq!(edited.landed(&[tagged]), Some(true));
        assert_eq!(edited.landed(&all), Some(false));
        assert_eq!(edited.landed(&[]), None);
    }
}
