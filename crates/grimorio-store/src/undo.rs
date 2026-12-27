//! As gravações da coleção que ainda se podem desfazer. Ficam na memória: o banco que reabre
//! não desfaz o que veio antes.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use grimorio_core::collection::CollectionCardId;
use grimorio_core::storage::StoreError;
use grimorio_core::undo::{CollectionUndo, UndoLine, WriteId};

use crate::Outcome;

/// Quantas linhas mexidas se guardam ao todo. A última gravação fica, tenha quantas tiver.
pub(crate) const MOST_LINES: usize = 50_000;

/// O que a linha tinha e a tela não vê.
#[derive(Debug, Clone, Default)]
pub(crate) struct Hidden {
    pub(crate) oracle_id: Option<String>,
    /// Sem etiqueta, e nunca mexeram nelas: vale a automática.
    pub(crate) is_automatic: bool,
}

/// Uma linha mexida.
#[derive(Debug, Clone)]
pub(crate) struct Kept {
    pub(crate) line: UndoLine,
    pub(crate) hidden: Hidden,
}

pub(crate) type KeptLines = BTreeMap<CollectionCardId, Kept>;

#[derive(Debug)]
struct Write {
    id: WriteId,
    /// A importação que a fez, se foi uma.
    import: Option<String>,
    lines: KeptLines,
}

#[derive(Debug, Default)]
pub(crate) struct Ledger {
    writes: VecDeque<Write>,
}

impl Ledger {
    pub(crate) fn keep(&mut self, id: WriteId, import: Option<&str>, lines: KeptLines) {
        self.writes.push_back(Write {
            id,
            import: import.map(str::to_owned),
            lines,
        });
        let mut count: usize = self.writes.iter().map(|write| write.lines.len()).sum();
        while count > MOST_LINES && self.writes.len() > 1 {
            let old = self.writes.pop_front();
            count -= old.map_or(0, |write| write.lines.len());
        }
    }

    /// O que esta importação mudou, se ainda se lembra.
    pub(crate) fn of_import(&self, import: &str) -> Option<(&WriteId, &KeptLines)> {
        let mut writes = self.writes.iter();
        let write = writes.find(|write| write.import.as_deref() == Some(import))?;
        Some((&write.id, &write.lines))
    }

    /// Cada gravação só se desfaz uma vez: a linha que saiu numa e já voltou pode ter saído
    /// de novo por outro motivo.
    pub(crate) fn forget(&mut self, writes: &[WriteId]) {
        self.writes.retain(|write| !writes.contains(&write.id));
    }

    pub(crate) fn clear(&mut self) {
        self.writes.clear();
    }

    /// As linhas a desfazer. O que a tela mandou tem de ser o que saiu daqui: uma linha a mais
    /// ou a menos criaria cópias.
    pub(crate) fn find(&self, undo: &CollectionUndo) -> Outcome<KeptLines> {
        let mut all = KeptLines::new();
        let mut seen = BTreeSet::new();
        for id in &undo.writes {
            // Desfeita duas vezes, a mesma gravação criaria cópias.
            if !seen.insert(&id.0) {
                return Err(altered());
            }
            let write = self.writes.iter().find(|write| write.id == *id);
            for (id, next) in &write.ok_or(StoreError::CannotUndo)?.lines {
                let mut kept = next.clone();
                if let Some(before) = all.remove(id) {
                    if before.line.now != next.line.was {
                        return Err(altered());
                    }
                    kept.line.was = before.line.was;
                    kept.hidden = before.hidden;
                }
                if kept.line.was != kept.line.now {
                    all.insert(id.clone(), kept);
                }
            }
        }
        let is_same = all.len() == undo.lines.len()
            && all
                .iter()
                .all(|(id, kept)| undo.lines.get(id) == Some(&kept.line));
        if is_same { Ok(all) } else { Err(altered()) }
    }
}

/// O que a tela recebe de uma gravação, para a devolver se o usuário desistir.
pub(crate) fn shown(id: &WriteId, lines: &KeptLines) -> CollectionUndo {
    let lines = lines.iter();
    CollectionUndo {
        lines: lines
            .map(|(id, kept)| (id.clone(), kept.line.clone()))
            .collect(),
        writes: vec![id.clone()],
    }
}

fn altered() -> StoreError {
    StoreError::Invalid("o desfazer não é o que o banco deu".into())
}

#[cfg(test)]
mod tests {
    use grimorio_core::collection::CollectionCardId;
    use grimorio_core::undo::{UndoLine, WriteId};

    use super::{Hidden, Kept, KeptLines, Ledger, MOST_LINES};

    #[test]
    fn old_writes_are_forgotten() {
        let line = Kept {
            line: UndoLine {
                was: None,
                now: None,
            },
            hidden: Hidden::default(),
        };
        let lines = |count: usize| -> KeptLines {
            let ids = (0..count).map(|n| CollectionCardId(n.to_string()));
            ids.map(|id| (id, line.clone())).collect()
        };
        let mut ledger = Ledger::default();
        let mut kept = |name: &str, count: usize| -> Vec<String> {
            ledger.keep(WriteId(name.to_owned()), None, lines(count));
            let ids = ledger.writes.iter().map(|write| write.id.0.clone());
            ids.collect()
        };
        assert_eq!(kept("um", 1), ["um"]);
        assert_eq!(kept("dois", MOST_LINES - 1), ["um", "dois"]);
        assert_eq!(kept("três", 1), ["dois", "três"]);
        // A última fica, tenha quantas tiver.
        assert_eq!(kept("quatro", MOST_LINES + 1), ["quatro"]);
    }
}
