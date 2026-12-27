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

/// Conta o que muda. É desta conexão, a única que grava, e o que a transação desfaz sai da conta
/// junto. `times` é das linhas da coleção e das fichas que elas usam, para a leitura por partes.
/// `edits`, do que é da pessoa e a pergunta de uma importação olha: a coleção, sem as fichas, e
/// os nomes dos locais e dos decks. `opened` é outro a cada vez que o banco abre.
const COUNTER: &str = "
    CREATE TEMP TABLE line_changes (
      times INTEGER NOT NULL, edits INTEGER NOT NULL, opened TEXT NOT NULL
    ) STRICT;
    INSERT INTO line_changes VALUES (0, 0, hex(randomblob(16)));
    CREATE TEMP TRIGGER line_added AFTER INSERT ON main.collection
      BEGIN UPDATE line_changes SET times = times + 1, edits = edits + 1; END;
    CREATE TEMP TRIGGER line_changed AFTER UPDATE ON main.collection
      BEGIN UPDATE line_changes SET times = times + 1, edits = edits + (
        OLD.location_id IS NOT NEW.location_id OR OLD.printing_id IS NOT NEW.printing_id
        OR OLD.name IS NOT NEW.name OR OLD.finish IS NOT NEW.finish
        OR OLD.condition IS NOT NEW.condition OR OLD.proxy IS NOT NEW.proxy
        OR OLD.quantity IS NOT NEW.quantity OR OLD.for_trade IS NOT NEW.for_trade
        OR OLD.tags IS NOT NEW.tags OR OLD.added_at IS NOT NEW.added_at
        OR OLD.deleted_at IS NOT NEW.deleted_at); END;
    CREATE TEMP TRIGGER line_deleted AFTER DELETE ON main.collection
      BEGIN UPDATE line_changes SET times = times + 1, edits = edits + 1; END;
    CREATE TEMP TRIGGER line_card_saved AFTER INSERT ON main.printings
      WHEN EXISTS (SELECT 1 FROM collection WHERE printing_id = NEW.id AND deleted_at IS NULL)
      BEGIN UPDATE line_changes SET times = times + 1; END;
    CREATE TEMP TRIGGER place_renamed AFTER UPDATE OF name, deleted_at ON main.locations
      WHEN OLD.name IS NOT NEW.name OR OLD.deleted_at IS NOT NEW.deleted_at
      BEGIN UPDATE line_changes SET edits = edits + 1; END;
    CREATE TEMP TRIGGER deck_added AFTER INSERT ON main.decks
      BEGIN UPDATE line_changes SET edits = edits + 1; END;
    CREATE TEMP TRIGGER deck_renamed AFTER UPDATE OF name, deleted_at ON main.decks
      WHEN OLD.name IS NOT NEW.name OR OLD.deleted_at IS NOT NEW.deleted_at
      BEGIN UPDATE line_changes SET edits = edits + 1; END;";

const NO_COUNTER: &str = "
    DROP TRIGGER IF EXISTS temp.line_added;
    DROP TRIGGER IF EXISTS temp.line_changed;
    DROP TRIGGER IF EXISTS temp.line_deleted;
    DROP TRIGGER IF EXISTS temp.line_card_saved;
    DROP TRIGGER IF EXISTS temp.place_renamed;
    DROP TRIGGER IF EXISTS temp.deck_added;
    DROP TRIGGER IF EXISTS temp.deck_renamed;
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

/// O banco como está agora, para saber depois se a pessoa mudou algo. Só serve até ele fechar.
pub(crate) fn state(conn: &Connection) -> Outcome<String> {
    conn.query_row(
        "SELECT opened || ' ' || edits FROM line_changes",
        [],
        |row| row.get(0),
    )
    .map_err(failed)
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
