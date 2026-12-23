//! Passagem entre as linhas do banco e os tipos do `grimorio-core`.

use grimorio_core::card_meta::{Color, card_colors};
use grimorio_core::collection::{CollectionCard, CollectionCardId, LocationId};
use grimorio_core::csv::{CardCondition, CardFinish};
use grimorio_core::deck_import::CardZone;
use grimorio_core::decks::{CardKey, DeckCard, DeckCardId, DeckId, Printing};
use grimorio_core::tags::TagKey;
use rusqlite::types::Type;
use rusqlite::{Connection, Error, OptionalExtension, Result, Row, params};

use crate::lines::NOW;

/// Colunas lidas por [`deck_card`], na ordem dela.
pub(crate) const DECK_CARD: &str = "
    SELECT c.id, c.deck_id, c.zone, c.name, c.quantity, c.finish, c.proxy,
           c.oracle_id, c.printing_id, c.added_at,
           p.id, p.oracle_id, p.set_code, p.collector_number, p.lang, p.name,
           p.printed_name, p.type_line, p.oracle_text, p.mana_cost,
           p.mana_value, p.colors, p.color_identity, p.layout, p.has_back, c.tags
    FROM deck_cards c LEFT JOIN printings p ON p.id = c.printing_id";

/// Colunas lidas por [`collection_card`], na ordem dela.
pub(crate) const COLLECTION_CARD: &str = "
    SELECT c.id, c.location_id, c.name, c.quantity, c.finish, c.condition, c.proxy,
           c.for_trade, c.oracle_id, c.printing_id, c.added_at,
           p.id, p.oracle_id, p.set_code, p.collector_number, p.lang, p.name,
           p.printed_name, p.type_line, p.oracle_text, p.mana_cost,
           p.mana_value, p.colors, p.color_identity, p.layout, p.has_back, c.tags
    FROM collection c LEFT JOIN printings p ON p.id = c.printing_id";

/// Colunas lidas por [`printing`], na ordem dela.
pub(crate) const PRINTING: &str = "
    SELECT p.id, p.oracle_id, p.set_code, p.collector_number, p.lang, p.name,
           p.printed_name, p.type_line, p.oracle_text, p.mana_cost,
           p.mana_value, p.colors, p.color_identity, p.layout, p.has_back
    FROM printings p";

pub(crate) fn deck_card(row: &Row<'_>) -> Result<DeckCard> {
    Ok(DeckCard {
        id: DeckCardId(row.get(0)?),
        deck_id: DeckId(row.get(1)?),
        zone: code(row, 2, CardZone::from_code)?,
        name: row.get(3)?,
        quantity: row.get(4)?,
        finish: code(row, 5, CardFinish::from_code)?,
        proxy: row.get(6)?,
        oracle_id: row.get(7)?,
        printing_id: row.get(8)?,
        added_at: row.get(9)?,
        printing: match row.get(10)? {
            Some(id) => Some(printing(row, id, 10)?),
            None => None,
        },
        tags: tags(row, 25)?,
    })
}

pub(crate) fn collection_card(row: &Row<'_>) -> Result<CollectionCard> {
    Ok(CollectionCard {
        id: CollectionCardId(row.get(0)?),
        location: row.get::<_, Option<String>>(1)?.map(LocationId),
        name: row.get(2)?,
        quantity: row.get(3)?,
        finish: code(row, 4, CardFinish::from_code)?,
        condition: code(row, 5, CardCondition::from_code)?,
        proxy: row.get(6)?,
        for_trade: row.get(7)?,
        oracle_id: row.get(8)?,
        printing_id: row.get(9)?,
        added_at: row.get(10)?,
        printing: match row.get(11)? {
            Some(id) => Some(printing(row, id, 11)?),
            None => None,
        },
        tags: tags(row, 26)?,
    })
}

fn tags(row: &Row<'_>, column: usize) -> Result<Vec<TagKey>> {
    let Some(text) = row.get_ref(column)?.as_str_or_null()? else {
        return Ok(Vec::new());
    };
    serde_json::from_str(text)
        .map_err(|error| Error::FromSqlConversionFailure(column, Type::Text, error.into()))
}

/// `first` é a coluna do id; as outras vêm na ordem da tabela.
pub(crate) fn printing(row: &Row<'_>, id: String, first: usize) -> Result<Printing> {
    Ok(Printing {
        id,
        oracle_id: row.get(first + 1)?,
        set_code: row.get(first + 2)?,
        collector_number: row.get(first + 3)?,
        lang: row.get(first + 4)?,
        name: row.get(first + 5)?,
        printed_name: row.get(first + 6)?,
        type_line: row.get(first + 7)?,
        oracle_text: row.get(first + 8)?,
        mana_cost: row.get(first + 9)?,
        mana_value: row.get(first + 10)?,
        colors: colors(row, first + 11)?,
        color_identity: colors(row, first + 12)?,
        layout: row.get(first + 13)?,
        has_back: row.get(first + 14)?,
    })
}

fn colors(row: &Row<'_>, column: usize) -> Result<Vec<Color>> {
    let letters: String = row.get(column)?;
    Ok(card_colors(Some(&letters), None, false))
}

/// Código desconhecido é erro: trocar por um padrão perderia o dado.
pub(crate) fn code<T>(row: &Row<'_>, column: usize, parse: fn(&str) -> Option<T>) -> Result<T> {
    let text: String = row.get(column)?;
    parse(&text).ok_or_else(|| {
        let reason = format!("código desconhecido: {text}");
        Error::FromSqlConversionFailure(column, Type::Text, reason.into())
    })
}

/// Grava os dados da impressão e leva a carta dela às linhas que a usam. Diz se
/// algo mudou.
pub(crate) fn save_printing(conn: &Connection, new: &Printing) -> Result<bool> {
    let saved = conn
        .prepare_cached("SELECT * FROM printings WHERE id = ?1")?
        .query_row([&new.id], |row| printing(row, row.get(0)?, 0))
        .optional()?;
    let mut changed = saved.as_ref() != Some(new);
    if changed {
        write_printing(conn, new)?;
        save_names(conn, new)?;
    }
    // O Scryfall às vezes troca o `oracle_id` de uma impressão.
    for table in ["deck_cards", "collection"] {
        changed |= conn
            .prepare_cached(&format!(
                "UPDATE {table} SET oracle_id = ?2
             WHERE printing_id = ?1 AND deleted_at IS NULL AND oracle_id IS NOT ?2"
            ))?
            .execute([&new.id, &new.oracle_id])?
            > 0;
    }
    if let Some(saved) = saved
        && saved.oracle_id != new.oracle_id
    {
        rename_card(conn, &saved.oracle_id, &new.oracle_id)?;
        move_shared(conn, &saved.oracle_id, &new.oracle_id)?;
    }
    Ok(changed)
}

/// Leva para o `oracle_id` novo os nomes que cada deck aprendeu, a não ser que ainda
/// haja impressão com o velho e linha do próprio deck com ele.
fn rename_card(conn: &Connection, old: &str, new: &str) -> Result<()> {
    let moves = "oracle_id = ?1 AND deleted_at IS NULL AND NOT (
           EXISTS (SELECT 1 FROM printings WHERE oracle_id = ?1)
           AND EXISTS (SELECT 1 FROM deck_cards c
                       WHERE c.deck_id = old.deck_id AND c.oracle_id = ?1
                         AND c.deleted_at IS NULL))";
    // O deck que já tem o nome com o novo fica com um só.
    conn.prepare_cached(&format!(
        "UPDATE deck_names AS old SET deleted_at = {NOW}
         WHERE {moves} AND EXISTS (
           SELECT 1 FROM deck_names new
           WHERE new.deck_id = old.deck_id AND new.name = old.name
             AND new.is_face = old.is_face AND new.oracle_id = ?2 AND new.deleted_at IS NULL)"
    ))?
    .execute([old, new])?;
    conn.prepare_cached(&format!(
        "UPDATE deck_names AS old SET oracle_id = ?2 WHERE {moves}"
    ))?
    .execute([old, new])?;
    Ok(())
}

/// Leva a marca de usada em múltiplos decks para o `oracle_id` novo, a não ser que
/// ainda haja impressão e linha com o velho. Linha de deck apagado não conta. Marcadas
/// as duas, fica a quantidade maior.
fn move_shared(conn: &Connection, old: &str, new: &str) -> Result<()> {
    let is_used = conn
        .prepare_cached(
            "SELECT 1 WHERE EXISTS (SELECT 1 FROM printings WHERE oracle_id = ?1) AND (
               EXISTS (SELECT 1 FROM collection WHERE oracle_id = ?1 AND deleted_at IS NULL)
               OR EXISTS (SELECT 1 FROM deck_cards c JOIN decks d ON d.id = c.deck_id
                          WHERE c.oracle_id = ?1 AND c.deleted_at IS NULL
                            AND d.deleted_at IS NULL))",
        )?
        .exists([old])?;
    if is_used {
        return Ok(());
    }
    let live = "AND deleted_at IS NULL";
    let is_marked = conn
        .prepare_cached(
            "UPDATE shared_cards SET quantity = MAX(quantity, (
               SELECT quantity FROM shared_cards WHERE oracle_id = ?1 AND deleted_at IS NULL))
             WHERE oracle_id = ?2 AND deleted_at IS NULL AND EXISTS (
               SELECT 1 FROM shared_cards WHERE oracle_id = ?1 AND deleted_at IS NULL)",
        )?
        .execute([old, new])?
        > 0;
    if is_marked {
        conn.prepare_cached(&format!(
            "UPDATE shared_cards SET deleted_at = {NOW} WHERE oracle_id = ?1 {live}"
        ))?
        .execute([old])?;
    } else {
        conn.prepare_cached(&format!(
            "UPDATE shared_cards SET oracle_id = ?2 WHERE oracle_id = ?1 {live}"
        ))?
        .execute([old, new])?;
    }
    Ok(())
}

/// A marca de digital fica como estava: quem a muda é quem recebe a ficha do Scryfall.
fn write_printing(conn: &Connection, new: &Printing) -> Result<()> {
    let letters = |colors: &[Color]| colors.iter().map(|c| c.letter()).collect::<String>();
    conn.prepare_cached(
        "INSERT OR REPLACE INTO printings
           (id, oracle_id, set_code, collector_number, lang, name, printed_name,
            type_line, oracle_text, mana_cost, mana_value, colors,
            color_identity, layout, has_back, is_digital)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15,
           COALESCE((SELECT is_digital FROM printings WHERE id = ?1), 0))",
    )?
    .execute(params![
        new.id,
        new.oracle_id,
        new.set_code,
        new.collector_number,
        new.lang,
        new.name,
        new.printed_name,
        new.type_line,
        new.oracle_text,
        new.mana_cost,
        new.mana_value,
        letters(&new.colors),
        letters(&new.color_identity),
        new.layout,
        new.has_back,
    ])?;
    conn.prepare_cached("DELETE FROM unknown_printings WHERE id = ?1")?
        .execute([&new.id])?;
    Ok(())
}

/// Refaz os nomes por que a impressão é achada.
fn save_names(conn: &Connection, new: &Printing) -> Result<()> {
    conn.prepare_cached("DELETE FROM printing_names WHERE printing_id = ?1")?
        .execute([&new.id])?;
    let key = CardKey::new(&new.name, None, None, Some(new));
    let mut insert = conn.prepare_cached(
        "INSERT INTO printing_names (name, is_face, printing_id) VALUES (?1, ?2, ?3)",
    )?;
    for (names, is_face) in [(key.names(), false), (key.faces(), true)] {
        for name in names {
            insert.execute(params![name, is_face, new.id])?;
        }
    }
    Ok(())
}
