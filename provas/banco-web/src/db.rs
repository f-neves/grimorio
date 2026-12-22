//! Esquema e consultas. Nada aqui sabe se roda nativo ou no navegador.

use rusqlite::{Connection, Result, params};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewCard {
    pub name: String,
    pub quantity: i64,
    pub zone: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewDeck {
    pub name: String,
    pub format: Option<String>,
    pub created_at: i64,
    pub cards: Vec<NewCard>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeckWithCount {
    pub id: i64,
    pub name: String,
    pub format: Option<String>,
    pub card_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NameRow {
    pub name_norm: String,
    pub lang: String,
    pub oracle_id: String,
    pub name_display: String,
}

/// Cria o esquema. `foreign_keys` é ligado à mão porque o padrão de compilação
/// difere: ligado no SQLite nativo do rusqlite, desligado no do navegador.
pub fn create_schema(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         CREATE TABLE IF NOT EXISTS decks (
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           name TEXT NOT NULL,
           format TEXT,
           created_at INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS deck_cards (
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           deck_id INTEGER NOT NULL REFERENCES decks(id) ON DELETE CASCADE,
           name TEXT NOT NULL,
           quantity INTEGER NOT NULL DEFAULT 1,
           zone TEXT NOT NULL DEFAULT 'main'
         );
         CREATE INDEX IF NOT EXISTS deck_cards_deck ON deck_cards (deck_id);
         CREATE TABLE IF NOT EXISTS card_names (
           name_norm TEXT NOT NULL,
           lang TEXT NOT NULL,
           oracle_id TEXT NOT NULL,
           name_display TEXT NOT NULL,
           source TEXT NOT NULL DEFAULT 'learned',
           PRIMARY KEY (name_norm, lang, oracle_id)
         );
         CREATE INDEX IF NOT EXISTS card_names_norm ON card_names (name_norm);",
    )
}

/// Grava os decks e as cartas numa transação só.
pub fn save_decks(conn: &mut Connection, decks: &[NewDeck]) -> Result<()> {
    let tx = conn.transaction()?;
    {
        let mut deck_stmt =
            tx.prepare_cached("INSERT INTO decks (name, format, created_at) VALUES (?1, ?2, ?3)")?;
        let mut card_stmt = tx.prepare_cached(
            "INSERT INTO deck_cards (deck_id, name, quantity, zone) VALUES (?1, ?2, ?3, ?4)",
        )?;
        for deck in decks {
            deck_stmt.execute(params![deck.name, deck.format, deck.created_at])?;
            let deck_id = tx.last_insert_rowid();
            for card in &deck.cards {
                card_stmt.execute(params![deck_id, card.name, card.quantity, card.zone])?;
            }
        }
    }
    tx.commit()
}

pub fn decks_with_counts(conn: &Connection) -> Result<Vec<DeckWithCount>> {
    let mut stmt = conn.prepare_cached(
        "SELECT d.id, d.name, d.format,
                COALESCE((SELECT SUM(quantity) FROM deck_cards c WHERE c.deck_id = d.id), 0)
         FROM decks d
         ORDER BY d.created_at DESC, d.id DESC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(DeckWithCount {
            id: r.get(0)?,
            name: r.get(1)?,
            format: r.get(2)?,
            card_count: r.get(3)?,
        })
    })?;
    rows.collect()
}

pub fn delete_deck(conn: &Connection, id: i64) -> Result<usize> {
    conn.execute("DELETE FROM decks WHERE id = ?1", [id])
}

pub fn count(conn: &Connection, table: &str) -> Result<i64> {
    conn.query_row(&format!("SELECT COUNT(*) FROM \"{table}\""), [], |r| {
        r.get(0)
    })
}

/// Ajustes da carga do índice de nomes, para achar onde está o custo.
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct LoadOptions {
    /// Memória de páginas, em KiB. O padrão do SQLite é 2000.
    pub cache_kib: i64,
    /// Grava na ordem da chave primária.
    pub sorted: bool,
    /// Mantém `card_names_norm`, que repete o começo da chave primária.
    pub extra_index: bool,
}

pub fn replace_names_with(
    conn: &mut Connection,
    mut rows: Vec<NameRow>,
    options: LoadOptions,
) -> Result<()> {
    conn.execute_batch(&format!("PRAGMA cache_size = -{}", options.cache_kib))?;
    conn.execute_batch(if options.extra_index {
        "CREATE INDEX IF NOT EXISTS card_names_norm ON card_names (name_norm)"
    } else {
        "DROP INDEX IF EXISTS card_names_norm"
    })?;
    if options.sorted {
        rows.sort_unstable_by(|a, b| {
            (&a.name_norm, &a.lang, &a.oracle_id).cmp(&(&b.name_norm, &b.lang, &b.oracle_id))
        });
    }
    replace_names(conn, &rows)
}

/// Troca o índice de nomes inteiro numa transação só.
pub fn replace_names(conn: &mut Connection, rows: &[NameRow]) -> Result<()> {
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM card_names", [])?;
    {
        let mut stmt = tx.prepare(
            "INSERT INTO card_names (name_norm, lang, oracle_id, name_display, source)
             VALUES (?1, ?2, ?3, ?4, 'slim')",
        )?;
        for r in rows {
            stmt.execute(params![r.name_norm, r.lang, r.oracle_id, r.name_display])?;
        }
    }
    tx.commit()
}

/// Busca por prefixo como o app e o site fazem hoje.
pub const PREFIX_LIKE: &str = "SELECT name_display FROM card_names
     WHERE name_norm LIKE replace(replace(replace(?1, '\\', '\\\\'), '%', '\\%'), '_', '\\_') || '%' ESCAPE '\\'
     ORDER BY name_norm, lang, oracle_id LIMIT ?2";

/// A mesma busca como faixa, que usa o índice.
pub const PREFIX_RANGE: &str = "SELECT name_display FROM card_names
     WHERE name_norm >= ?1 AND name_norm < ?1 || char(1114111)
     ORDER BY name_norm, lang, oracle_id LIMIT ?2";

pub fn names_by_prefix(
    conn: &Connection,
    sql: &str,
    prefix: &str,
    limit: i64,
) -> Result<Vec<String>> {
    let mut stmt = conn.prepare_cached(sql)?;
    let rows = stmt.query_map(params![prefix, limit], |r| r.get(0))?;
    rows.collect()
}

pub fn query_plan(conn: &Connection, sql: &str) -> Result<String> {
    let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?;
    let rows = stmt.query_map(params!["a", 1], |r| r.get::<_, String>(3))?;
    Ok(rows.collect::<Result<Vec<_>>>()?.join(" | "))
}

pub fn integrity_check(conn: &Connection) -> Result<String> {
    conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))
}

/// Bateria curta que roda igual nos dois lados. Devolve o resultado em texto,
/// para comparar o nativo com o navegador byte a byte. Exige um banco vazio.
pub fn battery(conn: &mut Connection) -> Result<String> {
    use std::fmt::Write;
    let mut out = String::new();
    let mut log = |label: &str, value: String| {
        let _ = writeln!(out, "{label}: {value}");
    };
    create_schema(conn)?;
    log("versao", rusqlite::version().to_owned());
    save_decks(conn, &crate::sample::decks())?;
    log("decks", format!("{:?}", decks_with_counts(conn)?));
    log("apagados", delete_deck(conn, 1)?.to_string());
    log(
        "cartas depois da cascata",
        count(conn, "deck_cards")?.to_string(),
    );

    // Lote com erro no meio: nada dele pode ficar.
    let row = crate::sample::names(1).remove(0);
    let failure = replace_names(conn, &[row.clone(), row]);
    log(
        "lote repetido",
        format!("{:?}", failure.map_err(|e| e.sqlite_error_code())),
    );
    log(
        "nomes depois da falha",
        count(conn, "card_names")?.to_string(),
    );

    replace_names(conn, &crate::sample::names(2_000))?;
    for prefix in ["a", "ka", "são", "100%", "zzz"] {
        let like = names_by_prefix(conn, PREFIX_LIKE, prefix, 5)?;
        let range = names_by_prefix(conn, PREFIX_RANGE, prefix, 5)?;
        log(
            prefix,
            format!("{range:?} igual ao LIKE: {}", like == range),
        );
    }
    let types: (i64, f64, Vec<u8>, String, Option<i64>) = conn.query_row(
        "SELECT 9007199254740993, 0.1 + 0.2, x'00ff', upper('é') || lower('ABC'), NULL",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
    )?;
    log("tipos", format!("{types:?}"));
    log("integridade", integrity_check(conn)?);
    Ok(out)
}
