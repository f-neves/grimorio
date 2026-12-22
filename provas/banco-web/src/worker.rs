//! Lado do navegador: roda num worker dedicado e guarda a conexão aberta.
//! A página só conversa por mensagem, com um pedido por caso de uso.

use std::cell::RefCell;

use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use sqlite_wasm_rs::WasmOsCallback;
use sqlite_wasm_rs::vfs::VfsFilesManager;
use sqlite_wasm_rs::vfs::transfer::DbTransfer;
use sqlite_wasm_vfs::sahpool::{OpfsSAHError, OpfsSAHPoolCfgBuilder, OpfsSAHPoolUtil, install};
use wasm_bindgen::{JsCast, prelude::*};

use crate::{db, sample};

const VFS: &str = "prova-sahpool";

/// O que a tela precisa distinguir.
#[derive(Debug, Serialize)]
#[serde(tag = "kind", content = "detail", rename_all = "snake_case")]
enum StoreError {
    /// Outra aba está com o banco.
    InUse(String),
    /// Navegador sem OPFS, ou fora de um worker.
    Unsupported,
    Sqlite(String),
    Other(String),
}

impl From<OpfsSAHError> for StoreError {
    fn from(error: OpfsSAHError) -> Self {
        match &error {
            OpfsSAHError::NotSupported => Self::Unsupported,
            OpfsSAHError::Opfs { value, .. }
                if js_sys::Reflect::get(value, &"name".into())
                    .ok()
                    .and_then(|n| n.as_string())
                    .as_deref()
                    == Some("NoModificationAllowedError") =>
            {
                Self::InUse(error.to_string())
            }
            _ => Self::Other(error.to_string()),
        }
    }
}

impl From<rusqlite::Error> for StoreError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sqlite(error.to_string())
    }
}

impl From<serde_json::Error> for StoreError {
    fn from(error: serde_json::Error) -> Self {
        Self::Other(error.to_string())
    }
}

impl From<StoreError> for JsValue {
    fn from(error: StoreError) -> Self {
        serde_json::to_string(&error).unwrap_or_default().into()
    }
}

type Outcome<T> = Result<T, StoreError>;

struct Open {
    pool: OpfsSAHPoolUtil,
    name: String,
    conn: Option<Connection>,
}

thread_local! {
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
}

fn connect(name: &str) -> Outcome<Connection> {
    let conn = Connection::open_with_flags_and_vfs(name, OpenFlags::default(), VFS)?;
    db::create_schema(&conn)?;
    Ok(conn)
}

fn with_open<T>(run: impl FnOnce(&mut Open) -> Outcome<T>) -> Outcome<T> {
    OPEN.with(|cell| match cell.borrow_mut().as_mut() {
        Some(open) => run(open),
        None => Err(StoreError::Other("banco fechado".into())),
    })
}

fn with_conn<T>(run: impl FnOnce(&mut Connection) -> Outcome<T>) -> Outcome<T> {
    with_open(|open| match open.conn.as_mut() {
        Some(conn) => run(conn),
        None => Err(StoreError::Other("sem conexão".into())),
    })
}

fn now() -> f64 {
    js_sys::global()
        .unchecked_into::<web_sys::WorkerGlobalScope>()
        .performance()
        .map_or(0.0, |p| p.now())
}

#[wasm_bindgen]
pub async fn open(name: String) -> Result<(), JsValue> {
    let cfg = OpfsSAHPoolCfgBuilder::new()
        .vfs_name(VFS)
        .directory("prova-banco")
        .initial_capacity(12)
        .build();
    let pool = install::<WasmOsCallback>(&cfg, false)
        .await
        .map_err(StoreError::from)?;
    let conn = connect(&name)?;
    OPEN.set(Some(Open {
        pool,
        name,
        conn: Some(conn),
    }));
    Ok(())
}

/// Versão, chaves estrangeiras e o modo de journal que sobra quando se pede WAL.
#[wasm_bindgen]
pub fn info() -> Result<String, JsValue> {
    Ok(with_conn(|conn| {
        let text = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, String>(0));
        Ok(serde_json::json!({
            "sqlite_version": text("SELECT sqlite_version()")?,
            "journal_mode": text("PRAGMA journal_mode")?,
            "journal_mode_depois_de_pedir_wal": text("PRAGMA journal_mode = WAL")?,
            "synchronous": conn.query_row("PRAGMA synchronous", [], |r| r.get::<_, i64>(0))?,
            "plano_like": db::query_plan(conn, db::PREFIX_LIKE)?,
            "plano_faixa": db::query_plan(conn, db::PREFIX_RANGE)?,
        })
        .to_string())
    })?)
}

#[wasm_bindgen]
pub fn save_sample_decks() -> Result<(), JsValue> {
    Ok(with_conn(|conn| {
        Ok(db::save_decks(conn, &sample::decks())?)
    })?)
}

#[wasm_bindgen]
pub fn decks_with_counts() -> Result<String, JsValue> {
    Ok(with_conn(|conn| {
        Ok(serde_json::to_string(&db::decks_with_counts(conn)?)?)
    })?)
}

#[wasm_bindgen]
pub fn count(table: &str) -> Result<f64, JsValue> {
    Ok(with_conn(|conn| Ok(db::count(conn, table)? as f64))?)
}

/// JSON com `n` nomes inventados, no lugar do arquivo que viria da rede.
#[wasm_bindgen]
pub fn sample_names_json(n: usize) -> Result<String, JsValue> {
    Ok(serde_json::to_string(&sample::names(n)).map_err(StoreError::from)?)
}

#[wasm_bindgen]
pub fn import_names(json: &str) -> Result<String, JsValue> {
    let start = now();
    let rows: Vec<db::NameRow> = serde_json::from_str(json).map_err(StoreError::from)?;
    let parsed = now();
    with_conn(|conn| Ok(db::replace_names(conn, &rows)?))?;
    Ok(serde_json::json!({
        "linhas": rows.len(),
        "json_ms": parsed - start,
        "gravar_ms": now() - parsed,
    })
    .to_string())
}

/// A mesma carga com outros ajustes. Devolve o tempo de gravar, em milissegundos.
#[wasm_bindgen]
pub fn import_names_with(json: &str, options: &str) -> Result<f64, JsValue> {
    let rows: Vec<db::NameRow> = serde_json::from_str(json).map_err(StoreError::from)?;
    let options = serde_json::from_str(options).map_err(StoreError::from)?;
    let start = now();
    with_conn(|conn| Ok(db::replace_names_with(conn, rows, options)?))?;
    Ok(now() - start)
}

/// Tempo de cada busca, em milissegundos, medido dentro do worker.
#[wasm_bindgen]
pub fn time_prefix(prefix: &str, like: bool, limit: i32) -> Result<String, JsValue> {
    Ok(with_conn(|conn| {
        let sql = if like {
            db::PREFIX_LIKE
        } else {
            db::PREFIX_RANGE
        };
        let start = now();
        let found = db::names_by_prefix(conn, sql, prefix, limit.into())?.len();
        Ok(serde_json::json!({ "ms": now() - start, "achados": found }).to_string())
    })?)
}

#[wasm_bindgen]
pub fn search_prefix(prefix: &str, limit: i32) -> Result<String, JsValue> {
    Ok(with_conn(|conn| {
        let names = db::names_by_prefix(conn, db::PREFIX_RANGE, prefix, limit.into())?;
        Ok(serde_json::to_string(&names)?)
    })?)
}

#[wasm_bindgen]
pub fn integrity_check() -> Result<String, JsValue> {
    Ok(with_conn(|conn| Ok(db::integrity_check(conn)?))?)
}

fn close_conn(open: &mut Open) -> Outcome<()> {
    if let Some(conn) = open.conn.take() {
        conn.close().map_err(|(_, e)| e)?;
    }
    Ok(())
}

/// Exporta com a conexão fechada, como o VFS exige, e a reabre em seguida.
#[wasm_bindgen]
pub fn export_db() -> Result<Vec<u8>, JsValue> {
    Ok(with_open(|open| {
        close_conn(open)?;
        let bytes = open.pool.export_db(&open.name);
        open.conn = Some(connect(&open.name)?);
        Ok(bytes?)
    })?)
}

/// O que o VFS responde quando se tenta exportar com a conexão aberta.
#[wasm_bindgen]
pub fn export_while_open() -> Result<String, JsValue> {
    Ok(with_open(|open| {
        Ok(match open.pool.export_db(&open.name) {
            Ok(bytes) => format!("exportou {} bytes", bytes.len()),
            Err(e) => format!("{e}"),
        })
    })?)
}

/// Importa para um nome provisório, confere e só então troca o banco atual.
#[wasm_bindgen]
pub fn import_db(bytes: &[u8]) -> Result<String, JsValue> {
    const INCOMING: &str = "importando.db";
    Ok(with_open(|open| {
        open.pool.remove(INCOMING)?;
        open.pool.import_db(INCOMING, bytes)?;
        let conn = Connection::open_with_flags_and_vfs(INCOMING, OpenFlags::default(), VFS)?;
        let verdict = db::integrity_check(&conn);
        conn.close().map_err(|(_, e)| e)?;
        match verdict {
            Ok(text) if text == "ok" => {
                close_conn(open)?;
                open.pool.remove(&open.name)?;
                open.pool.rename(INCOMING, &open.name)?;
                open.conn = Some(connect(&open.name)?);
                Ok(text)
            }
            other => {
                open.pool.remove(INCOMING)?;
                Err(StoreError::Other(format!("arquivo recusado: {other:?}")))
            }
        }
    })?)
}

/// A bateria de `db::battery` num banco novo, gravado em OPFS.
#[wasm_bindgen]
pub fn battery() -> Result<String, JsValue> {
    const NAME: &str = "bateria.db";
    Ok(with_open(|open| {
        open.pool.remove(NAME)?;
        let mut conn = Connection::open_with_flags_and_vfs(NAME, OpenFlags::default(), VFS)?;
        let text = db::battery(&mut conn)?;
        conn.close().map_err(|(_, e)| e)?;
        open.pool.remove(NAME)?;
        Ok(text)
    })?)
}
