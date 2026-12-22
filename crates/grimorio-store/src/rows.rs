//! Passagem entre as linhas do banco e os tipos do `grimorio-core`.

use grimorio_core::card_meta::{Color, card_colors};
use grimorio_core::csv::CardFinish;
use grimorio_core::deck_import::CardZone;
use grimorio_core::decks::{DeckCard, DeckCardId, DeckId, Printing};
use rusqlite::types::Type;
use rusqlite::{Connection, Error, Result, Row, params};

/// Colunas lidas por [`deck_card`], na ordem dela.
pub(crate) const DECK_CARD: &str = "
    SELECT c.id, c.deck_id, c.zone, c.name, c.quantity, c.finish, c.proxy,
           c.oracle_id, c.printing_id, c.added_at,
           p.id, p.oracle_id, p.set_code, p.collector_number, p.lang, p.name,
           p.printed_name, p.type_line, p.oracle_text, p.mana_cost,
           p.mana_value, p.colors, p.color_identity, p.layout, p.has_back
    FROM deck_cards c LEFT JOIN printings p ON p.id = c.printing_id";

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
            Some(id) => Some(printing(row, id)?),
            None => None,
        },
    })
}

fn printing(row: &Row<'_>, id: String) -> Result<Printing> {
    Ok(Printing {
        id,
        oracle_id: row.get(11)?,
        set_code: row.get(12)?,
        collector_number: row.get(13)?,
        lang: row.get(14)?,
        name: row.get(15)?,
        printed_name: row.get(16)?,
        type_line: row.get(17)?,
        oracle_text: row.get(18)?,
        mana_cost: row.get(19)?,
        mana_value: row.get(20)?,
        colors: colors(row, 21)?,
        color_identity: colors(row, 22)?,
        layout: row.get(23)?,
        has_back: row.get(24)?,
    })
}

fn colors(row: &Row<'_>, column: usize) -> Result<Vec<Color>> {
    let letters: String = row.get(column)?;
    Ok(card_colors(Some(&letters), None, false))
}

/// Código desconhecido é erro: trocar por um padrão perderia o dado.
fn code<T>(row: &Row<'_>, column: usize, parse: fn(&str) -> Option<T>) -> Result<T> {
    let text: String = row.get(column)?;
    parse(&text).ok_or_else(|| {
        let reason = format!("código desconhecido: {text}");
        Error::FromSqlConversionFailure(column, Type::Text, reason.into())
    })
}

/// Grava os dados da impressão, trocando os que houver.
pub(crate) fn save_printing(conn: &Connection, printing: &Printing) -> Result<()> {
    let letters = |colors: &[Color]| colors.iter().map(|c| c.letter()).collect::<String>();
    conn.prepare_cached(
        "INSERT OR REPLACE INTO printings
           (id, oracle_id, set_code, collector_number, lang, name, printed_name,
            type_line, oracle_text, mana_cost, mana_value, colors,
            color_identity, layout, has_back)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
    )?
    .execute(params![
        printing.id,
        printing.oracle_id,
        printing.set_code,
        printing.collector_number,
        printing.lang,
        printing.name,
        printing.printed_name,
        printing.type_line,
        printing.oracle_text,
        printing.mana_cost,
        printing.mana_value,
        letters(&printing.colors),
        letters(&printing.color_identity),
        printing.layout,
        printing.has_back,
    ])?;
    Ok(())
}
