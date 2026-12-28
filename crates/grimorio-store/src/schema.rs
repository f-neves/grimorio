//! Esquema do banco (ADR 0008).

use grimorio_core::storage::StoreError;
use rusqlite::Connection;

use crate::{Outcome, failed};

/// Uma migração por versão. A posição na lista, a partir de 1, é o
/// `user_version` que ela deixa. Migração publicada não muda mais.
const MIGRATIONS: [&str; 7] = [
    include_str!("migrations/0001.sql"),
    include_str!("migrations/0002.sql"),
    include_str!("migrations/0003.sql"),
    include_str!("migrations/0004.sql"),
    include_str!("migrations/0005.sql"),
    include_str!("migrations/0006.sql"),
    include_str!("migrations/0007.sql"),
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
    const DATA: [&str; 6] = [
        include_str!("migrations/dados/0001.sql"),
        include_str!("migrations/dados/0002.sql"),
        include_str!("migrations/dados/0003.sql"),
        include_str!("migrations/dados/0004.sql"),
        include_str!("migrations/dados/0005.sql"),
        include_str!("migrations/dados/0006.sql"),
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

    /// Um banco desta versão, com os dados dela.
    fn filled(version: usize) -> Connection {
        let mut conn = Connection::open_in_memory().unwrap();
        for (at, data) in DATA[..version].iter().enumerate() {
            migrate_to(&mut conn, &MIGRATIONS[..=at]).unwrap();
            conn.execute_batch(data).unwrap();
        }
        conn
    }

    #[test]
    fn the_batch_tables_come_whole_or_not_at_all() {
        let mut conn = filled(6);
        let state = |conn: &Connection| -> (u32, u32) {
            let sql = "SELECT (SELECT user_version FROM pragma_user_version),
                              (SELECT COUNT(*) FROM sqlite_master)";
            let read = |row: &rusqlite::Row<'_>| Ok((row.get(0)?, row.get(1)?));
            conn.query_row(sql, [], read).unwrap()
        };
        let tables = tables(&conn);
        let before = (state(&conn), rows(&conn, &tables));
        // Cai depois de cada comando.
        let ends = MIGRATIONS[6].match_indices(";\n").map(|(at, _)| at + 1);
        let ends: Vec<_> = ends.collect();
        assert!(ends.len() >= 4, "{}", ends.len());
        for end in ends {
            let mut broken = MIGRATIONS;
            let half = format!("{} SELECT queda();", &MIGRATIONS[6][..end]);
            broken[6] = &half;
            migrate_to(&mut conn, &broken).unwrap_err();
            assert_eq!((state(&conn), rows(&conn, &tables)), before);
        }
        migrate_to(&mut conn, &MIGRATIONS).unwrap();
        assert_eq!(state(&conn).0, 7);
        assert_eq!(rows(&conn, &tables), before.1);
    }

    #[test]
    fn two_faced_cards_keep_the_colors_of_the_front() {
        // O leiaute, o custo, as cores gravadas e as que ficam.
        let cases = [
            // Esika, Westvale Abbey e Search for Azcanta.
            ("modal_dfc", "{1}{G}{G} // {W}{U}{B}{R}{G}", "WUBRG", "G"),
            ("transform", "", "B", ""),
            ("transform", "{1}{U}", "U", "U"),
            // Híbrido e phyrexiano, certos e com a cor do verso.
            ("transform", "{2}{G/W}", "WG", "WG"),
            ("modal_dfc", "{B/R}{2/U} // {G}", "UBRG", "UBR"),
            ("transform", "{1}{R/P}", "RG", "R"),
            ("transform", "{3}", "", ""),
            // Nas outras a cor já era a da carta, esteja ou não no custo.
            ("split", "{1}{R} // {1}{U}", "UR", "UR"),
            ("adventure", "{2}{R} // {1}{R}", "R", "R"),
            ("reversible_card", "", "WUBRG", "WUBRG"),
            ("normal", "", "G", "G"),
        ];
        let mut conn = filled(5);
        let insert = "INSERT INTO printings VALUES
            (?1, 'o', 's', '1', 'en', 'A // B', NULL, 'Land // Land', '', ?3, 2, ?4, 'WUBRG', ?2, 1, 0)";
        for (at, (layout, cost, colors, _)) in cases.iter().enumerate() {
            let id = format!("caso-{at:02}");
            conn.execute(insert, (id, layout, cost, colors)).unwrap();
        }
        // Custo desconhecido não existe: a coluna não aceita.
        let no_cost = ("sem-custo", "transform", None::<&str>, "B");
        conn.execute(insert, no_cost).unwrap_err();

        let tables = tables(&conn);
        let before = rows(&conn, &tables);
        // Interrompida depois de escrever, volta inteira à 5.
        let mut broken = MIGRATIONS;
        let half = format!("{} SELECT queda();", MIGRATIONS[5]);
        broken[5] = &half;
        migrate_to(&mut conn, &broken).unwrap_err();
        let version = |conn: &Connection| -> u32 {
            let read = conn.query_row("PRAGMA user_version", [], |row| row.get(0));
            read.unwrap()
        };
        assert_eq!(version(&conn), 5);
        assert_eq!(rows(&conn, &tables), before);

        migrate_to(&mut conn, &MIGRATIONS[..6]).unwrap();
        assert_eq!(version(&conn), 6);
        let colors: Vec<String> = conn
            .prepare("SELECT colors FROM printings WHERE id LIKE 'caso-%' ORDER BY id")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(colors, cases.map(|(.., expected)| expected));
        let after = rows(&conn, &tables);

        // Repetida, não muda nada.
        conn.pragma_update(None, "user_version", 5).unwrap();
        migrate_to(&mut conn, &MIGRATIONS[..6]).unwrap();
        assert_eq!(rows(&conn, &tables), after);

        // Com as cores de antes de volta, o banco é o mesmo: nada mais mudou.
        for (at, (_, _, colors, _)) in cases.iter().enumerate() {
            let back = "UPDATE printings SET colors = ?2 WHERE id = ?1";
            let id = format!("caso-{at:02}");
            conn.execute(back, (id, colors)).unwrap();
        }
        assert_eq!(rows(&conn, &tables), before);
    }

    #[test]
    fn every_version_goes_up_with_its_data() {
        assert_eq!(DATA.len() + 1, MIGRATIONS.len());
        for version in 1..MIGRATIONS.len() {
            let conn = filled(version);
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
