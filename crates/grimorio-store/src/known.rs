//! As cartas que o aparelho já viu, para achá-las sem rede.

use grimorio_core::decks::Printing;
use grimorio_core::text::{fits_a_name, normalize_name, search_name};
use rusqlite::{Connection, ToSql};

use crate::lines::{NOW, check_printing};
use crate::rows::{PRINTING, printing, save_printing};
use crate::{Outcome, Store, failed};

/// Quanto esperar para perguntar de novo por uma impressão que o Scryfall não conhece, em
/// milissegundos: 30 dias.
const ASK_AGAIN: i64 = 30 * 24 * 60 * 60 * 1000;

impl Store {
    pub fn known_by_names(&self, names: &[String]) -> Outcome<Vec<Vec<Printing>>> {
        let sql = format!(
            "{PRINTING} JOIN printing_names n ON n.printing_id = p.id
             WHERE n.name = ?1 AND n.is_face = ?2 ORDER BY p.id"
        );
        let find = |name: &String| {
            let name = name.replace('’', "'");
            // Os nomes estão guardados com "æ" ou com "ae", como a carta os mostra.
            let folded = search_name(&name);
            let joined = folded.replace("ae", "æ");
            let mut ways = vec![normalize_name(&name), folded, joined];
            ways.dedup();
            for is_face in [false, true] {
                for name in &ways {
                    let found = read(&self.conn, &sql, &[name, &is_face])?;
                    if !found.is_empty() {
                        return Ok(found);
                    }
                }
            }
            Ok(Vec::new())
        };
        names.iter().map(find).collect()
    }

    /// De cada carta, uma impressão por nome. Os nomes mais curtos primeiro, que são
    /// os mais próximos do texto.
    pub fn known_containing(&self, text: &str, limit: u32) -> Outcome<Vec<Printing>> {
        let (text, words) = words(&search_name(text));
        if !fits_a_name(&text) {
            return Ok(Vec::new());
        }
        let has = " AND instr(replace(n.name, 'æ', 'ae'), ?) > 0".repeat(words.len());
        let sql = format!(
            "{PRINTING} JOIN (
               SELECT MIN(n.printing_id) AS id, MIN(length(n.name)) AS size
               FROM printing_names n JOIN printings p ON p.id = n.printing_id
               WHERE n.is_face = 0{has}
               GROUP BY p.oracle_id, n.name
             ) found ON found.id = p.id
             GROUP BY p.id ORDER BY MIN(found.size), p.name, p.id LIMIT ?"
        );
        let mut values: Vec<&dyn ToSql> = words.iter().map(|word| -> &dyn ToSql { word }).collect();
        values.push(&limit);
        read(&self.conn, &sql, &values)
    }

    pub fn known_of_card(&self, oracle_id: &str) -> Outcome<Vec<Printing>> {
        let sql = format!("{PRINTING} WHERE p.oracle_id = ?1 ORDER BY p.id");
        read(&self.conn, &sql, &[&oracle_id])
    }

    pub fn remember(&mut self, printings: &[Printing]) -> Outcome<()> {
        self.learn(printings, &[])
    }

    pub fn missing_printings(&self) -> Outcome<Vec<String>> {
        // A marca com data no futuro é de um relógio que voltou: também venceu.
        let sql = format!(
            "SELECT id FROM (
               SELECT c.printing_id AS id FROM deck_cards c JOIN decks d ON d.id = c.deck_id
               WHERE c.deleted_at IS NULL AND d.deleted_at IS NULL
               UNION
               SELECT printing_id FROM collection WHERE deleted_at IS NULL
             ) used
             WHERE id IS NOT NULL
               AND NOT EXISTS (SELECT 1 FROM printings p WHERE p.id = used.id)
               AND NOT EXISTS (SELECT 1 FROM unknown_printings u WHERE u.id = used.id
                                 AND u.asked_at BETWEEN {NOW} - {ASK_AGAIN} AND {NOW})
             ORDER BY id"
        );
        self.conn
            .prepare_cached(&sql)
            .and_then(|mut select| select.query_map([], |row| row.get(0))?.collect())
            .map_err(failed)
    }

    pub fn learn(&mut self, printings: &[Printing], unknown: &[String]) -> Outcome<()> {
        self.write(|tx| {
            for printing in printings {
                check_printing(printing)?;
                save_printing(tx, printing).map_err(failed)?;
            }
            for id in unknown {
                // A ficha pode ter chegado por outro caminho enquanto se perguntava.
                tx.prepare_cached(&format!(
                    "INSERT OR REPLACE INTO unknown_printings (id, asked_at)
                     SELECT ?1, {NOW} WHERE NOT EXISTS (SELECT 1 FROM printings WHERE id = ?1)"
                ))
                .and_then(|mut insert| insert.execute([id]))
                .map_err(failed)?;
            }
            Ok(())
        })
    }
}

/// O texto digitado como os nomes são guardados, e as palavras dele. Sem letra nem número,
/// ele mesmo é a única palavra: há carta que se chama "_____".
pub(crate) fn words(text: &str) -> (String, Vec<String>) {
    let text = normalize_name(text);
    let words = text.split(|c: char| !c.is_alphanumeric());
    let words: Vec<_> = words
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect();
    let words = if words.is_empty() {
        vec![text.clone()]
    } else {
        words
    };
    (text, words)
}

pub(crate) fn read(conn: &Connection, sql: &str, values: &[&dyn ToSql]) -> Outcome<Vec<Printing>> {
    conn.prepare_cached(sql)
        .and_then(|mut select| {
            let rows = select.query_map(values, |row| printing(row, row.get(0)?, 0))?;
            rows.collect()
        })
        .map_err(failed)
}
