use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::Connection;
use serde::Serialize;

const DB_NAME: &str = "mtgdecks.db";

#[derive(Debug, PartialEq, Serialize)]
pub struct DeckSummary {
    pub id: i64,
    pub name: String,
    pub cards: i64,
}

#[derive(Debug, Serialize)]
pub struct DatabaseInfo {
    pub source: String,
    pub wal_bytes: u64,
    pub user_version: i64,
    pub integrity: String,
    pub sqlite: String,
}

fn source(data_dir: &Path) -> PathBuf {
    data_dir.join("files/SQLite").join(DB_NAME)
}

fn wal_of(db: &Path) -> PathBuf {
    let mut name = db.as_os_str().to_owned();
    name.push("-wal");
    name.into()
}

/// Copia o banco e o `-wal` para `prova/` e abre a cópia. O `-shm` fica de
/// fora: o SQLite o refaz a partir do `-wal`.
fn open_copy(data_dir: &Path, purpose: &str) -> Result<Connection, String> {
    let from = source(data_dir);
    if !from.is_file() {
        return Err(format!("banco não encontrado em {}", from.display()));
    }
    let dir = data_dir.join("prova").join(purpose);
    if dir.exists() {
        fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    }
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let to = dir.join(DB_NAME);
    fs::copy(&from, &to).map_err(|e| e.to_string())?;
    let wal = wal_of(&from);
    if wal.is_file() {
        fs::copy(&wal, wal_of(&to)).map_err(|e| e.to_string())?;
    }
    Connection::open(&to).map_err(|e| e.to_string())
}

pub fn list_decks(data_dir: &Path) -> Result<Vec<DeckSummary>, String> {
    query_decks(&open_copy(data_dir, "decks")?).map_err(|e| e.to_string())
}

fn query_decks(db: &Connection) -> rusqlite::Result<Vec<DeckSummary>> {
    db.prepare(
        "SELECT d.id, d.name,
                COALESCE((SELECT SUM(quantity) FROM deck_cards c WHERE c.deck_id = d.id), 0)
         FROM decks d
         ORDER BY IFNULL(d.sort_order, 999999), d.created_at DESC",
    )?
    .query_map([], |row| {
        Ok(DeckSummary { id: row.get(0)?, name: row.get(1)?, cards: row.get(2)? })
    })?
    .collect()
}

pub fn database_info(data_dir: &Path) -> Result<DatabaseInfo, String> {
    let from = source(data_dir);
    let db = open_copy(data_dir, "info")?;
    let one = |sql: &str| db.query_row(sql, [], |row| row.get::<_, String>(0)).map_err(|e| e.to_string());
    Ok(DatabaseInfo {
        wal_bytes: fs::metadata(wal_of(&from)).map_or(0, |m| m.len()),
        source: from.display().to_string(),
        user_version: db
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(|e| e.to_string())?,
        integrity: one("PRAGMA integrity_check")?,
        sqlite: one("SELECT sqlite_version()")?,
    })
}
