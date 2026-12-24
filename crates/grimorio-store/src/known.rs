//! As cartas que o aparelho já viu, para achá-las sem rede.

use grimorio_core::decks::Printing;
use grimorio_core::search::{LearnedPrinting, MissingPrinting, UnknownPrinting};
use grimorio_core::text::{fits_a_name, normalize_name, search_name};
use rusqlite::{Connection, ToSql};

use crate::lines::{NOW, check_printing};
use crate::rows::{PRINTING, printing, save_printing};
use crate::{Outcome, Store, failed};

/// Quanto esperar para perguntar de novo por uma impressão que ficou sem ficha, em
/// milissegundos: 30 dias.
const ASK_AGAIN: i64 = 30 * 24 * 60 * 60 * 1000;

impl Store {
    pub fn known_by_names(&self, names: &[String]) -> Outcome<Vec<Vec<Printing>>> {
        let sql = format!(
            "{PRINTING} JOIN printing_names n ON n.printing_id = p.id
             WHERE n.name = ?1 AND n.is_face = ?2 AND p.is_digital = 0 ORDER BY p.id"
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
               WHERE n.is_face = 0 AND p.is_digital = 0{has}
               GROUP BY p.oracle_id, n.name
             ) found ON found.id = p.id
             GROUP BY p.id ORDER BY MIN(found.size), p.name, p.id LIMIT ?"
        );
        let mut values: Vec<&dyn ToSql> = words.iter().map(|word| -> &dyn ToSql { word }).collect();
        values.push(&limit);
        read(&self.conn, &sql, &values)
    }

    pub fn known_of_card(&self, oracle_id: &str) -> Outcome<Vec<Printing>> {
        let sql = format!("{PRINTING} WHERE p.oracle_id = ?1 AND p.is_digital = 0 ORDER BY p.id");
        read(&self.conn, &sql, &[&oracle_id])
    }

    pub fn remember(&mut self, printings: &[Printing]) -> Outcome<()> {
        self.write(|tx| {
            let mut all = printings.iter();
            all.try_for_each(|printing| save(tx, printing, false))
        })
    }

    pub fn lacks_card_data(&self) -> Outcome<bool> {
        Ok(!self.missing_printings()?.is_empty())
    }

    pub fn missing_printings(&self) -> Outcome<Vec<MissingPrinting>> {
        // A marca com data no futuro é de um relógio que voltou: também venceu.
        let sql = format!(
            "SELECT id, name FROM (
               SELECT c.printing_id AS id, c.name
               FROM deck_cards c JOIN decks d ON d.id = c.deck_id
               WHERE c.deleted_at IS NULL AND d.deleted_at IS NULL
               UNION
               SELECT printing_id, name FROM collection WHERE deleted_at IS NULL
             ) used
             WHERE id IS NOT NULL
               AND NOT EXISTS (SELECT 1 FROM printings p WHERE p.id = used.id)
               AND NOT EXISTS (SELECT 1 FROM unknown_printings u WHERE u.id = used.id
                                 AND u.asked_at BETWEEN {NOW} - {ASK_AGAIN} AND {NOW})
             ORDER BY id, name"
        );
        let mut select = self.conn.prepare_cached(&sql).map_err(failed)?;
        let mut rows = select.query([]).map_err(failed)?;
        let mut missing: Vec<MissingPrinting> = Vec::new();
        while let Some(row) = rows.next().map_err(failed)? {
            let id: String = row.get(0).map_err(failed)?;
            let name = row.get(1).map_err(failed)?;
            match missing.last_mut().filter(|last| last.id == id) {
                Some(last) => last.names.push(name),
                None => missing.push(MissingPrinting {
                    id,
                    names: vec![name],
                }),
            }
        }
        Ok(missing)
    }

    pub fn printings_with_data(&self, limit: u32) -> Outcome<Vec<String>> {
        // Só UUID da versão 4: outro id faz o Scryfall recusar o pedido.
        let sql = "SELECT id FROM printings
                   WHERE length(id) = 36 AND id GLOB '*-*-4*-[89abAB]*-*' ORDER BY id LIMIT ?1";
        self.conn
            .prepare_cached(sql)
            .and_then(|mut select| select.query_map([limit], |row| row.get(0))?.collect())
            .map_err(failed)
    }

    pub fn learn(
        &mut self,
        printings: &[LearnedPrinting],
        unknown: &[UnknownPrinting],
    ) -> Outcome<()> {
        self.write(|tx| {
            for new in printings {
                save(tx, &new.printing, new.is_digital)?;
            }
            for UnknownPrinting { id, reason } in unknown {
                // A ficha pode ter chegado por outro caminho enquanto se perguntava.
                tx.prepare_cached(&format!(
                    "INSERT OR REPLACE INTO unknown_printings (id, asked_at, reason)
                     SELECT ?1, {NOW}, ?2 WHERE NOT EXISTS (SELECT 1 FROM printings WHERE id = ?1)"
                ))
                .and_then(|mut insert| insert.execute([id, reason]))
                .map_err(failed)?;
            }
            Ok(())
        })
    }
}

fn save(conn: &Connection, printing: &Printing, is_digital: bool) -> Outcome<()> {
    check_printing(printing)?;
    save_printing(conn, printing)
        .and_then(|_| {
            conn.prepare_cached(
                "UPDATE printings SET is_digital = ?2 WHERE id = ?1 AND is_digital <> ?2",
            )
        })
        .and_then(|mut update| update.execute((&printing.id, is_digital)))
        .map_err(failed)?;
    Ok(())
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
