//! Esquema do banco (ADR 0008).

use grimorio_core::storage::StoreError;
use rusqlite::Connection;

use crate::{Outcome, failed};

/// Uma migração por versão. A posição na lista, a partir de 1, é o
/// `user_version` que ela deixa. Migração publicada não muda mais.
const MIGRATIONS: [&str; 5] = [
    include_str!("migrations/0001.sql"),
    include_str!("migrations/0002.sql"),
    include_str!("migrations/0003.sql"),
    include_str!("migrations/0004.sql"),
    include_str!("migrations/0005.sql"),
];

/// Memória para as páginas lidas do arquivo, em KiB. Com os 2 MiB do padrão, contar
/// uma coleção de 20 mil linhas relê o arquivo inteiro a cada gravação.
const CACHE: i64 = 16 * 1024;

/// Aplica as migrações que faltam e liga as chaves estrangeiras, cujo padrão
/// difere entre os dois lados.
pub(crate) fn prepare(conn: &mut Connection) -> Outcome<()> {
    // Negativo é o jeito do SQLite de dizer KiB, e não páginas.
    conn.pragma_update(None, "cache_size", -CACHE)
        .map_err(failed)?;
    migrate_to(conn, &MIGRATIONS)
}

fn migrate_to(conn: &mut Connection, migrations: &[&str]) -> Outcome<()> {
    // Refazer uma tabela apaga a antiga, e as chaves ligadas não deixam. Dentro
    // de uma transação o PRAGMA não faz nada, então muda antes dela.
    conn.pragma_update(None, "foreign_keys", false)
        .map_err(failed)?;
    let result = migrate(conn, migrations);
    conn.pragma_update(None, "foreign_keys", true)
        .map_err(failed)?;
    result
}

/// Uma transação por migração, conferindo as chaves antes de cada `COMMIT`.
fn migrate(conn: &mut Connection, migrations: &[&str]) -> Outcome<()> {
    let found: u32 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(failed)?;
    let mut version = 0;
    for migration in migrations {
        version += 1;
        if version <= found {
            continue;
        }
        let tx = conn.transaction().map_err(failed)?;
        tx.execute_batch(migration).map_err(failed)?;
        let broken = tx
            .prepare("PRAGMA foreign_key_check")
            .and_then(|mut check| check.exists([]))
            .map_err(failed)?;
        if broken {
            return Err(StoreError::Failed(format!(
                "a migração {version} deixa linha apontando para o nada"
            )));
        }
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

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    use super::{MIGRATIONS, migrate_to};
    use crate::Store;

    /// O que entra no banco de cada versão antes de subir: linhas vivas, apagadas,
    /// juntadas a outra e já sincronizadas, em todas as tabelas dela.
    const DATA: [&str; 4] = [
        include_str!("migrations/dados/0001.sql"),
        include_str!("migrations/dados/0002.sql"),
        include_str!("migrations/dados/0003.sql"),
        include_str!("migrations/dados/0004.sql"),
    ];

    const REBUILD: &str = "
        CREATE TABLE new_decks (id TEXT PRIMARY KEY NOT NULL, name TEXT NOT NULL) STRICT;
        INSERT INTO new_decks SELECT id, name FROM decks;
        DROP TABLE decks;
        ALTER TABLE new_decks RENAME TO decks;";

    #[test]
    fn a_migration_can_rebuild_a_table() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate_to(&mut conn, &MIGRATIONS[..1]).unwrap();
        conn.execute_batch(
            "INSERT INTO decks (id, name, sort_order, created_at) VALUES ('d', 'Deck', 0, 0);
             INSERT INTO deck_cards (id, deck_id, zone, name, name_norm, finish, proxy, quantity,
               added_at) VALUES ('c', 'd', 'main', 'Opt', 'opt', 'nonfoil', 0, 1, 0);",
        )
        .unwrap();

        // A que perde o deck da carta não entra, e as chaves voltam ligadas.
        let broken = format!("{REBUILD} DELETE FROM decks;");
        let error = migrate_to(&mut conn, &[MIGRATIONS[0], &broken]).unwrap_err();
        assert!(error.to_string().contains("migração 2"), "{error}");
        let version = |conn: &Connection| -> (u32, u32, u32) {
            let read = |sql| conn.query_row(sql, [], |row| row.get(0)).unwrap();
            (
                read("PRAGMA user_version"),
                read("PRAGMA foreign_keys"),
                read("SELECT COUNT(*) FROM decks JOIN deck_cards ON deck_id = decks.id"),
            )
        };
        assert_eq!(version(&conn), (1, 1, 1));

        migrate_to(&mut conn, &[MIGRATIONS[0], REBUILD]).unwrap();
        assert_eq!(version(&conn), (2, 1, 1));
        conn.execute("DELETE FROM decks", []).unwrap_err();
    }

    /// As tabelas, com as colunas de cada uma.
    fn tables(conn: &Connection) -> Vec<(String, Vec<String>)> {
        let list = |sql: &str, table: &[&str]| -> Vec<String> {
            let mut select = conn.prepare(sql).unwrap();
            let names = select
                .query_map(rusqlite::params_from_iter(table), |row| row.get(0))
                .unwrap();
            names.collect::<Result<_, _>>().unwrap()
        };
        let all = "SELECT name FROM sqlite_schema WHERE type = 'table' ORDER BY name";
        let columns = |table: String| {
            let columns = list("SELECT name FROM pragma_table_info(?1)", &[&table]);
            (table, columns)
        };
        list(all, &[]).into_iter().map(columns).collect()
    }

    /// Tudo o que há nestas colunas, uma linha de texto por registro.
    fn rows(conn: &Connection, tables: &[(String, Vec<String>)]) -> Vec<String> {
        let mut all = Vec::new();
        for (table, columns) in tables {
            let quoted: Vec<_> = columns.iter().map(|c| format!("quote({c})")).collect();
            let sql = format!(
                "SELECT {} FROM {table} ORDER BY 1",
                quoted.join(" || ',' || ")
            );
            let mut select = conn.prepare(&sql).unwrap();
            let found = select.query_map([], |row| row.get::<_, String>(0)).unwrap();
            let found: Vec<_> = found
                .map(|row| format!("{table}: {}", row.unwrap()))
                .collect();
            assert!(!found.is_empty(), "{table} sem dados");
            all.extend(found);
        }
        all
    }

    #[test]
    fn every_version_goes_up_with_its_data() {
        assert_eq!(DATA.len() + 1, MIGRATIONS.len());
        for version in 1..MIGRATIONS.len() {
            let mut conn = Connection::open_in_memory().unwrap();
            for (at, data) in DATA[..version].iter().enumerate() {
                migrate_to(&mut conn, &MIGRATIONS[..=at]).unwrap();
                conn.execute_batch(data).unwrap();
            }
            let tables = tables(&conn);
            let before = rows(&conn, &tables);

            let store = Store::new(conn).unwrap();
            let decks = store.list_decks().unwrap();
            assert_eq!(decks.len(), 2);
            let deck = store.read_deck(&decks[0].id).unwrap();
            let cards: Vec<_> = deck.cards.iter().map(|c| (&*c.name, c.quantity)).collect();
            assert_eq!(cards, [("Optar", 4), ("Sem edição", 2)]);

            let conn = store.into_connection();
            assert_eq!(rows(&conn, &tables), before, "da versão {version}");
            let read = |sql| conn.query_row(sql, [], |row| row.get::<_, String>(0));
            assert_eq!(read("PRAGMA integrity_check").unwrap(), "ok");
            // As impressões que já estavam são de papel.
            let paper = "SELECT count(*) || ' ' || sum(is_digital) FROM printings";
            assert_eq!(read(paper).unwrap(), "2 0", "da versão {version}");
            let broken = conn
                .prepare("PRAGMA foreign_key_check")
                .unwrap()
                .exists([])
                .unwrap();
            assert!(!broken);
            let now = read("SELECT user_version || '' FROM pragma_user_version").unwrap();
            assert_eq!(now, MIGRATIONS.len().to_string());
        }
    }
}
