//! Esquema do banco (ADR 0008).

use grimorio_core::storage::StoreError;
use rusqlite::Connection;

use crate::{Outcome, failed};

/// Uma migração por versão. A posição na lista, a partir de 1, é o
/// `user_version` que ela deixa. Migração publicada não muda mais.
const MIGRATIONS: [&str; 1] = [include_str!("migrations/0001.sql")];

/// Liga as chaves estrangeiras, cujo padrão difere entre os dois lados, e aplica
/// as migrações que faltam, cada uma na sua transação.
pub(crate) fn prepare(conn: &mut Connection) -> Outcome<()> {
    conn.execute_batch("PRAGMA foreign_keys = ON")
        .map_err(failed)?;
    let found: u32 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(failed)?;
    let mut version = 0;
    for migration in MIGRATIONS {
        version += 1;
        if version <= found {
            continue;
        }
        let tx = conn.transaction().map_err(failed)?;
        tx.execute_batch(migration).map_err(failed)?;
        tx.pragma_update(None, "user_version", version)
            .map_err(failed)?;
        tx.commit().map_err(failed)?;
    }
    if found > version {
        return Err(StoreError::NewerSchema {
            found,
            supported: version,
        });
    }
    Ok(())
}
