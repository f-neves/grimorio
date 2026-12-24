//! A coleção lida por partes: o banco lê tudo de uma vez, responde a primeira parte e guarda o
//! resto até a página pedir.

use std::vec::IntoIter;

use grimorio_core::collection::{CollectionCard, CollectionPart, Place};
use grimorio_core::storage::StoreError;
use rusqlite::Connection;

use crate::{Outcome, Store, failed};

/// Quantas leituras ficam guardadas. A seguinte larga a que está parada há mais tempo, e não a
/// que começou primeiro: cada parte pedida põe a leitura no fim da fila.
const MOST_READS: usize = 4;

/// Conta o que muda nas linhas da coleção e nas fichas que elas usam. É desta conexão, a única
/// que grava, e o que a transação desfaz sai da conta junto.
const COUNTER: &str = "
    CREATE TEMP TABLE line_changes (times INTEGER NOT NULL) STRICT;
    INSERT INTO line_changes VALUES (0);
    CREATE TEMP TRIGGER line_added AFTER INSERT ON main.collection
      BEGIN UPDATE line_changes SET times = times + 1; END;
    CREATE TEMP TRIGGER line_changed AFTER UPDATE ON main.collection
      BEGIN UPDATE line_changes SET times = times + 1; END;
    CREATE TEMP TRIGGER line_deleted AFTER DELETE ON main.collection
      BEGIN UPDATE line_changes SET times = times + 1; END;
    CREATE TEMP TRIGGER line_card_saved AFTER INSERT ON main.printings
      WHEN EXISTS (SELECT 1 FROM collection WHERE printing_id = NEW.id AND deleted_at IS NULL)
      BEGIN UPDATE line_changes SET times = times + 1; END;";

const NO_COUNTER: &str = "
    DROP TRIGGER IF EXISTS temp.line_added;
    DROP TRIGGER IF EXISTS temp.line_changed;
    DROP TRIGGER IF EXISTS temp.line_deleted;
    DROP TRIGGER IF EXISTS temp.line_card_saved;
    DROP TABLE IF EXISTS temp.line_changes;";

/// O que falta de uma leitura.
pub(crate) struct Rest {
    /// O número que a página deu.
    read: u32,
    cards: IntoIter<CollectionCard>,
    /// A conta das mudanças quando ela foi feita.
    changes: i64,
}

pub(crate) fn count_changes(conn: &Connection) -> Outcome<()> {
    conn.execute_batch(COUNTER).map_err(failed)
}

/// Deixa a conexão como veio, para quem a recebe de volta.
pub(crate) fn stop_counting(conn: &Connection) {
    // Só falha se a conexão já não serve, e aí nada se perde.
    let _ = conn.execute_batch(NO_COUNTER);
}

impl Store {
    /// Lê o lugar inteiro e devolve até `most` linhas. `read` é o número desta leitura.
    pub fn begin_cards(&mut self, read: u32, place: &Place, most: u32) -> Outcome<CollectionPart> {
        self.drop_cards(read);
        let rest = Rest {
            read,
            cards: self.collection_cards(place)?.into_iter(),
            changes: self.line_changes()?,
        };
        self.answer_part(rest, most)
    }

    pub fn next_cards(&mut self, read: u32, most: u32) -> Outcome<CollectionPart> {
        let at = self.reads.iter().position(|rest| rest.read == read);
        // Com erro, a leitura já saiu daqui.
        let rest = self.reads.remove(at.ok_or(StoreError::ReadDropped)?);
        self.answer_part(rest, most)
    }

    /// A página desistiu da leitura.
    pub fn drop_cards(&mut self, read: u32) {
        self.reads.retain(|rest| rest.read != read);
    }

    /// Quantas leituras ainda têm partes guardadas.
    pub fn held_reads(&self) -> usize {
        self.reads.len()
    }

    fn answer_part(&mut self, mut rest: Rest, most: u32) -> Outcome<CollectionPart> {
        let cards = rest.cards.by_ref().take(most.max(1) as usize).collect();
        let has_more = !rest.cards.as_slice().is_empty();
        let is_outdated = !has_more && self.line_changes()? != rest.changes;
        if has_more {
            if self.reads.len() == MOST_READS {
                self.reads.remove(0);
            }
            self.reads.push(rest);
        }
        Ok(CollectionPart {
            cards,
            has_more,
            is_outdated,
        })
    }

    fn line_changes(&self) -> Outcome<i64> {
        self.conn
            .prepare_cached("SELECT times FROM line_changes")
            .and_then(|mut select| select.query_row([], |row| row.get(0)))
            .map_err(failed)
    }
}
