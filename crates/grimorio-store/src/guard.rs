//! A trava de quem traz decks e coleção de fora. O que vem se soma ao que há: se o banco já
//! tem as mesmas cartas, por qualquer caminho, a coleção dobraria sem o usuário saber.

use grimorio_core::collection::LocationId;
use grimorio_core::import::{ImportChoice, ImportConfirmation, ImportContent, ImportOverlap};
use grimorio_core::text::normalize_name;
use rusqlite::{Connection, OptionalExtension};

use crate::{Outcome, account, backup, collection, decks, failed};

/// Se o banco já tem algo desta escolha.
pub(crate) fn has_any(conn: &Connection, choice: ImportChoice) -> Outcome<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM decks WHERE deleted_at IS NULL),
                      EXISTS (SELECT 1 FROM collection WHERE deleted_at IS NULL)";
    let (decks, lines): (bool, bool) = conn
        .query_row(sql, [], |row| Ok((row.get(0)?, row.get(1)?)))
        .map_err(failed)?;
    Ok((choice.has_decks() && decks) || (choice.has_collection() && lines))
}

/// O sim a este conteúdo, com o banco como está agora.
///
/// Deixa de valer quando muda o número de decks ou de cópias da coleção, ou entra algo de um
/// backup ou da conta: a pergunta que o usuário leu já não diz a verdade.
pub(crate) fn confirmation(conn: &Connection, content: &str) -> Outcome<ImportConfirmation> {
    let sql = "SELECT (SELECT count(*) FROM decks WHERE deleted_at IS NULL), count(*),
                      total(quantity) FROM collection WHERE deleted_at IS NULL";
    let (decks, lines, copies): (u32, u32, f64) = conn
        .query_row(sql, [], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .map_err(failed)?;
    let last: Option<String> = conn
        .query_row(
            "SELECT id FROM imports
             WHERE substr(id, 1, length(?1)) = ?1 OR substr(id, 1, length(?2)) = ?2
             ORDER BY done_at DESC, rowid DESC LIMIT 1",
            [backup::PREFIX, account::PREFIX],
            |row| row.get(0),
        )
        .optional()
        .map_err(failed)?;
    let last = last.unwrap_or_default();
    let state = format!("{decks} {lines} {copies} {last}");
    Ok(ImportConfirmation::new(content, &state))
}

/// Quanto do que vem já está no banco, venha de onde vier.
pub(crate) fn overlap(conn: &Connection, content: &ImportContent) -> Outcome<ImportOverlap> {
    let taken = decks::names(conn)?;
    let mut overlap = ImportOverlap::default();
    for deck in content.decks.iter().filter(|deck| deck.into.is_none()) {
        overlap.decks += u32::from(taken.contains(&normalize_name(&deck.name)));
    }
    let places: Vec<Option<LocationId>> = content
        .locations
        .iter()
        .map(|place| collection::named_location(conn, &place.name))
        .collect::<Outcome<_>>()?;
    for owned in &content.collection {
        let place = owned.location.map(|at| places[at].as_ref());
        // Num local que não existe aqui não há linha nenhuma.
        if place != Some(None) && collection::has_line(conn, owned, place.flatten())? {
            overlap.add(owned);
        }
    }
    Ok(overlap)
}
