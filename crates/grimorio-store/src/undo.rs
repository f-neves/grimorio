//! As gravações da coleção que ainda se podem desfazer. Ficam na memória: o banco que reabre
//! não desfaz o que veio antes.

use std::collections::{BTreeMap, VecDeque};

use grimorio_core::collection::CollectionCardId;
use grimorio_core::storage::StoreError;
use grimorio_core::undo::{CollectionUndo, UndoLine, WriteId};

use crate::Outcome;

/// Quantas linhas mexidas se guardam ao todo. A última gravação fica, tenha quantas tiver.
const MOST_LINES: usize = 50_000;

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

#[derive(Debug, Default)]
pub(crate) struct Ledger {
    writes: VecDeque<(WriteId, KeptLines)>,
}

impl Ledger {
    pub(crate) fn keep(&mut self, write: WriteId, lines: KeptLines) {
        self.writes.push_back((write, lines));
        let mut count: usize = self.writes.iter().map(|(_, lines)| lines.len()).sum();
        while count > MOST_LINES && self.writes.len() > 1 {
            let old = self.writes.pop_front();
            count -= old.map_or(0, |(_, lines)| lines.len());
        }
    }

    /// Cada gravação só se desfaz uma vez: a linha que saiu numa e já voltou pode ter saído
    /// de novo por outro motivo.
    pub(crate) fn forget(&mut self, writes: &[WriteId]) {
        self.writes.retain(|(id, _)| !writes.contains(id));
    }

    pub(crate) fn clear(&mut self) {
        self.writes.clear();
    }

    /// As linhas a desfazer. O que a tela mandou tem de ser o que saiu daqui: uma linha a mais
    /// ou a menos criaria cópias.
    pub(crate) fn find(&self, undo: &CollectionUndo) -> Outcome<KeptLines> {
        let mut all = KeptLines::new();
        for id in &undo.writes {
            let write = self.writes.iter().find(|(write, _)| write == id);
            let (_, lines) = write.ok_or(StoreError::CannotUndo)?;
            for (id, next) in lines {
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

fn altered() -> StoreError {
    StoreError::Invalid("o desfazer não é o que o banco deu".into())
}
