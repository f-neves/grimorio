//! O desfazer de uma gravação da coleção.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::collection::{CollectionCard, CollectionCardId, LocationId};
use crate::csv::{CardCondition, CardFinish};
use crate::tags::TagKey;

/// O que uma linha da coleção tem que é da pessoa. A ficha não entra: ela chega da internet
/// quando chega.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollectionLine {
    pub location: Option<LocationId>,
    pub name: String,
    pub quantity: u32,
    pub finish: CardFinish,
    pub condition: CardCondition,
    pub proxy: bool,
    pub for_trade: bool,
    pub printing_id: Option<String>,
    pub added_at: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<TagKey>,
}

impl CollectionLine {
    pub fn of(card: &CollectionCard) -> Self {
        Self {
            location: card.location.clone(),
            name: card.name.clone(),
            quantity: card.quantity,
            finish: card.finish,
            condition: card.condition,
            proxy: card.proxy,
            for_trade: card.for_trade,
            printing_id: card.printing_id.clone(),
            added_at: card.added_at,
            tags: card.tags.clone(),
        }
    }
}

/// Uma linha mexida, antes e depois da gravação.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoLine {
    /// `None` na que nasceu nela.
    pub was: Option<CollectionLine>,
    /// `None` na que saiu.
    pub now: Option<CollectionLine>,
}

/// Uma gravação que se pode desfazer. Quem lhe dá o nome é o banco.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WriteId(pub String);

/// Como desfazer uma gravação da coleção. O banco o faz, e a tela o devolve em
/// `CollectionStore::restore`, sem olhar dentro.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollectionUndo {
    pub lines: BTreeMap<CollectionCardId, UndoLine>,
    /// As gravações que ele junta, na ordem. O banco só desfaz as que lembra.
    pub writes: Vec<WriteId>,
}

impl CollectionUndo {
    /// Não há o que desfazer?
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// Este e o da gravação seguinte, num só. A linha que volta a ser o que era sai dele.
    ///
    /// # Errors
    ///
    /// Algo mudou uma das linhas entre as duas, ou os dois têm uma gravação em comum: não se
    /// juntam, e `later` volta como veio.
    pub fn then(mut self, later: Self) -> Result<Self, Self> {
        let follows = later.lines.iter().all(|(id, next)| {
            let line = self.lines.get(id);
            line.is_none_or(|line| line.now == next.was)
        });
        // Desfeita duas vezes, a mesma gravação criaria cópias.
        let is_repeated = later.writes.iter().any(|id| self.writes.contains(id));
        if !follows || is_repeated {
            return Err(later);
        }
        for (id, next) in later.lines {
            let was = match self.lines.remove(&id) {
                Some(line) => line.was,
                None => next.was,
            };
            if was != next.now {
                let line = UndoLine { was, now: next.now };
                self.lines.insert(id, line);
            }
        }
        self.writes.extend(later.writes);
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use super::{CollectionLine, CollectionUndo, UndoLine, WriteId};
    use crate::collection::CollectionCardId;
    use crate::csv::{CardCondition, CardFinish};

    fn line(quantity: u32) -> Option<CollectionLine> {
        (quantity > 0).then(|| CollectionLine {
            location: None,
            name: "Opt".to_owned(),
            quantity,
            finish: CardFinish::Nonfoil,
            condition: CardCondition::NearMint,
            proxy: false,
            for_trade: false,
            printing_id: None,
            added_at: 7,
            tags: Vec::new(),
        })
    }

    /// Cada linha com as cópias de antes e as de depois. Zero é a que não existe.
    fn undo(lines: &[(&str, u32, u32)]) -> CollectionUndo {
        let lines = lines.iter().map(|(id, was, now)| {
            let (was, now) = (line(*was), line(*now));
            (CollectionCardId((*id).to_owned()), UndoLine { was, now })
        });
        CollectionUndo {
            lines: lines.collect(),
            writes: Vec::new(),
        }
    }

    #[test]
    fn two_in_a_row_go_back_to_the_first() {
        let both = undo(&[("a", 4, 3)]).then(undo(&[("a", 3, 2), ("b", 1, 0)]));
        assert_eq!(both, Ok(undo(&[("a", 4, 2), ("b", 1, 0)])));
    }

    #[test]
    fn a_line_that_came_and_went_is_left_out() {
        let both = undo(&[("a", 4, 3), ("nova", 0, 1)]).then(undo(&[("nova", 1, 0)]));
        assert_eq!(both, Ok(undo(&[("a", 4, 3)])));
    }

    #[test]
    fn one_more_and_one_less_leave_nothing_to_undo() {
        let both = undo(&[("a", 4, 5)]).then(undo(&[("a", 5, 4)]));
        assert!(both.is_ok_and(|both| both.is_empty()));
    }

    #[test]
    fn a_change_in_between_keeps_them_apart() {
        let later = undo(&[("a", 9, 8), ("b", 1, 2)]);
        assert_eq!(undo(&[("a", 4, 3)]).then(later.clone()), Err(later));
        // Saiu numa, e na outra ainda existia.
        let later = undo(&[("a", 4, 3)]);
        assert_eq!(undo(&[("a", 4, 0)]).then(later.clone()), Err(later));
    }

    #[test]
    fn both_writes_are_remembered_in_order() {
        let of = |name: &str, undo: CollectionUndo| CollectionUndo {
            writes: vec![WriteId(name.to_owned())],
            ..undo
        };
        let one = of("um", undo(&[("a", 4, 5)]));
        let both = one.then(of("dois", undo(&[("a", 5, 4)]))).unwrap();
        assert!(both.is_empty());
        assert_eq!(both.writes, ["um", "dois"].map(|id| WriteId(id.to_owned())));
    }

    #[test]
    fn the_same_write_does_not_join_twice() {
        let of = |names: &[&str], lines| CollectionUndo {
            writes: names.iter().map(|id| WriteId((*id).to_owned())).collect(),
            ..undo(lines)
        };
        let one = of(&["um"], &[("a", 5, 4)]);
        let both = one.clone().then(of(&["dois"], &[("a", 4, 5), ("b", 3, 2)]));
        assert_eq!(both.unwrap().then(one.clone()), Err(one));
    }

    #[test]
    fn it_crosses_as_text() {
        let undo = CollectionUndo {
            writes: vec![WriteId("um".to_owned())],
            ..undo(&[("a", 4, 0), ("b", 0, 4)])
        };
        let text = serde_json::to_string(&undo).unwrap();
        assert_eq!(serde_json::from_str::<CollectionUndo>(&text).unwrap(), undo);
    }
}
