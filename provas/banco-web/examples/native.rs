//! Apoio da prova, do lado nativo.
//!   native gera <arquivo.db>     cria um banco inventado, em modo WAL como o do aplicativo
//!   native confere <arquivo.db>  integridade e contagens
//!   native bateria               saída de `db::battery`, para comparar com o navegador
//!   native mede <arquivo.db>     150 mil nomes e busca por prefixo, em disco

use std::time::Instant;

use prova_banco_web::{db, sample};
use rusqlite::Connection;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["gera", path] => {
            let mut conn = Connection::open(path)?;
            let mode: String = conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))?;
            db::create_schema(&conn)?;
            db::save_decks(&mut conn, &sample::decks())?;
            db::replace_names(&mut conn, &sample::names(5_000))?;
            println!("journal_mode: {mode}");
            conn.close().map_err(|(_, e)| e)?;
        }
        ["confere", path] => {
            let conn = Connection::open(path)?;
            println!(
                "{}",
                serde_json::json!({
                    "integridade": db::integrity_check(&conn)?,
                    "decks": db::decks_with_counts(&conn)?,
                    "nomes": db::count(&conn, "card_names")?,
                })
            );
        }
        ["bateria"] => print!("{}", db::battery(&mut Connection::open_in_memory()?)?),
        ["mede", path] => {
            let mut conn = Connection::open(path)?;
            db::create_schema(&conn)?;
            let rows = sample::names(150_000);
            let start = Instant::now();
            db::replace_names(&mut conn, &rows)?;
            println!("gravar: {:?}", start.elapsed());
            for (label, sql) in [("LIKE", db::PREFIX_LIKE), ("faixa", db::PREFIX_RANGE)] {
                let start = Instant::now();
                let found = db::names_by_prefix(&conn, sql, "kadra", 25)?.len();
                println!(
                    "{label}: {:?}, {found} achados, {}",
                    start.elapsed(),
                    db::query_plan(&conn, sql)?
                );
            }
        }
        _ => return Err("uso: native gera|confere|mede <arquivo.db> ou native bateria".into()),
    }
    Ok(())
}
