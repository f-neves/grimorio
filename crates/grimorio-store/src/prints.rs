//! O índice de impressões, como a câmera o consulta. Só no aparelho.

use std::collections::{BTreeMap, BTreeSet};
use std::iter::once;
use std::path::Path;

use grimorio_core::csv::CardFinish;
use grimorio_core::print_index::PRINTS_FORMAT;
use grimorio_core::scan::{
    CardNo, LANGS, MODERN_FOOTER, ModernFooter, NameBook, Print, PrintBorder, PrintFrame,
    PrintKind, PrintLang, PrintLook, ScanIndex,
};
use grimorio_core::storage::StoreError;
use grimorio_core::text::search_name;
use rusqlite::{Connection, Params, Row};

use crate::folder::read_only;
use crate::{Outcome, failed};

/// O índice aberto. Os nomes ficam na memória.
#[derive(Debug)]
pub struct PrintFile {
    conn: Connection,
    updated_at: String,
    names: NameBook,
    /// O nome em inglês de cada carta.
    shown: BTreeMap<CardNo, String>,
    sets: BTreeSet<String>,
    /// Os códigos impressos que só há em carta de antes do rodapé moderno, fora as cópias da The
    /// List.
    old_sets: BTreeSet<String>,
    /// Pela edição e pelo número, os nomes que só aquela impressão traz.
    titles: BTreeMap<(String, String), Vec<String>>,
    /// Pela edição e pelo número, os idiomas em que ela não saiu nos acabamentos de sempre: o lugar
    /// em [`LANGS`] e os acabamentos.
    apart: BTreeMap<(String, String), Vec<(u8, u32)>>,
    /// Pela edição e pelo número, as antigas cuja portuguesa traz o nome em inglês.
    english_pt: BTreeSet<(String, String)>,
}

impl PrintFile {
    /// O arquivo traz tudo de que a câmera precisa: não depende do índice de nomes.
    pub fn open(prints: &Path) -> Outcome<Self> {
        let conn = Connection::open_with_flags(prints, read_only()).map_err(failed)?;
        let date = date_of(&conn, PRINTS_FORMAT)?;
        let mut sets = BTreeSet::new();
        each(&conn, "SELECT code FROM sets", |row| {
            sets.insert(row.get(0)?);
            Ok(())
        })?;
        let mut old_sets = BTreeSet::new();
        // Em `grimorio-index`, a conta que avisa quando a lista muda é a mesma.
        let select = "SELECT s.code FROM prints p
                      JOIN sets s ON s.id = COALESCE(p.footer_set, p.set_id)
                      WHERE p.kind <> 2 GROUP BY s.id
                      HAVING MIN(p.released_at) > 0
                         AND MAX(p.released_at) < 20140701
                         AND MAX(p.look & 7 IN (0, 4)) = 0";
        each(&conn, select, |row| {
            old_sets.insert(row.get(0)?);
            Ok(())
        })?;
        let mut shown = BTreeMap::new();
        let mut all: Vec<(String, CardNo, &str)> = Vec::new();
        each(&conn, "SELECT id, name FROM cards", |row| {
            let (card, name): (_, String) = (CardNo(row.get(0)?), row.get(1)?);
            // A que só saiu em português também se acha pelo nome em inglês.
            let whole = once(&*name).chain(name.split(" // ").filter(|face| *face != name));
            all.extend(whole.map(|name| (search_name(name), card, "en")));
            shown.insert(card, name);
            Ok(())
        })?;
        each(&conn, "SELECT card, is_pt, name FROM names", |row| {
            let lang = if row.get(1)? { "pt" } else { "en" };
            all.push((row.get(2)?, CardNo(row.get(0)?), lang));
            Ok(())
        })?;
        let mut apart: BTreeMap<(String, String), Vec<(u8, u32)>> = BTreeMap::new();
        let select = "SELECT s.code, f.number, f.lang, f.finishes FROM lang_finishes f
                      JOIN sets s ON s.id = f.set_id";
        each(&conn, select, |row| {
            let key = (row.get(0)?, row.get(1)?);
            let of_lang = (row.get(2)?, row.get(3)?);
            apart.entry(key).or_default().push(of_lang);
            Ok(())
        })?;
        let mut english_pt = BTreeSet::new();
        // O arquivo publicado antes desta tabela tem o mesmo formato.
        if conn.table_exists(None, "name_langs").map_err(failed)? {
            let select = "SELECT s.code, n.number FROM name_langs n JOIN sets s ON s.id = n.set_id
                          WHERE n.is_pt = 0 AND n.langs & 2";
            each(&conn, select, |row| {
                english_pt.insert((row.get(0)?, row.get(1)?));
                Ok(())
            })?;
        }
        let mut titles: BTreeMap<_, Vec<_>> = BTreeMap::new();
        let select = "SELECT s.code, t.number, t.name FROM titles t JOIN sets s ON s.id = t.set_id
                      ORDER BY t.name LIKE '% // %' DESC, t.name";
        each(&conn, select, |row| {
            let key = (row.get(0)?, row.get(1)?);
            titles.entry(key).or_default().push(row.get(2)?);
            Ok(())
        })?;
        Ok(Self {
            titles,
            apart,
            english_pt,
            conn,
            updated_at: date,
            names: NameBook::new(all.iter().map(|(name, card, lang)| (&**name, *card, *lang))),
            shown,
            sets,
            old_sets,
        })
    }

    fn select(&self, filter: &str, values: impl Params) -> Outcome<Vec<Print>> {
        let sql = format!(
            "SELECT p.card, c.oracle_id, s.code, p.number, s.name, p.released_at, p.kind,
                    COALESCE(f.code, s.code), COALESCE(p.footer_number, p.number),
                    p.langs, p.finishes, p.id_en, p.id_pt,
                    CASE WHEN p.kind = 3 THEN NULL WHEN f.id IS NULL THEN s.printed_total
                         ELSE f.printed_total END,
                    p.has_token, c.has_token, p.look, p.promo,
                    EXISTS (SELECT 1 FROM prints t WHERE t.kind = 2
                            AND t.footer_set = COALESCE(p.footer_set, p.set_id)
                            AND t.footer_number = COALESCE(p.footer_number, p.number))
                    OR EXISTS (SELECT 1 FROM prints t WHERE t.kind = 3 AND t.card = p.card)
             FROM prints p JOIN cards c ON c.id = p.card JOIN sets s ON s.id = p.set_id
             LEFT JOIN sets f ON f.id = p.footer_set
             WHERE {filter} ORDER BY s.code, p.number"
        );
        let mut select = self.conn.prepare_cached(&sql).map_err(failed)?;
        let rows = select.query_map(values, |row| self.print(row));
        let rows: Result<Vec<_>, _> = rows.map_err(failed)?.collect();
        Ok(rows.map_err(failed)?.into_iter().flatten().collect())
    }

    fn print(&self, row: &Row<'_>) -> rusqlite::Result<Option<Print>> {
        let card = CardNo(row.get(0)?);
        let Some(name) = self.shown.get(&card) else {
            return Ok(None);
        };
        let date: u32 = row.get(5)?;
        let bits: u32 = row.get(9)?;
        let ids: [Option<Vec<u8>>; 2] = [row.get(11)?, row.get(12)?];
        let key = (row.get(2)?, row.get(3)?);
        let finishes: u32 = row.get(10)?;
        let apart = self.apart.get(&key).map_or(&[][..], Vec::as_slice);
        let lang = |(at, lang): (usize, &&str)| {
            let own = apart.iter().find(|(place, _)| usize::from(*place) == at);
            let id = match *lang {
                "en" => ids[0].as_deref(),
                "pt" => ids[1].as_deref(),
                _ => None,
            };
            (bits & (1 << at) != 0).then(|| PrintLang {
                lang: (*lang).to_owned(),
                id: id.map(uuid),
                finishes: finishes_of(own.map_or(finishes, |(_, own)| *own)),
            })
        };
        let titles = self.titles.get(&key).cloned().unwrap_or_default();
        let has_english_pt = self.english_pt.contains(&key);
        let (set, number) = key;
        let look: u32 = row.get(16)?;
        let frame = PrintFrame::from_code(look & 7);
        let released_at = format!(
            "{:04}-{:02}-{:02}",
            date / 10_000,
            date / 100 % 100,
            date % 100
        );
        let printed_set: String = row.get(7)?;
        let is_shared: bool = row.get(18)?;
        let modern_footer = if frame == PrintFrame::Y2015 || *released_at >= *MODERN_FOOTER {
            ModernFooter::Yes
        } else if is_shared || !self.old_sets.contains(&printed_set) {
            ModernFooter::Maybe
        } else {
            ModernFooter::Never
        };
        Ok(Some(Print {
            card,
            oracle_id: uuid(&row.get::<_, Vec<u8>>(1)?),
            name: name.clone(),
            set,
            number,
            set_name: row.get(4)?,
            released_at,
            kind: match row.get(6)? {
                1 => PrintKind::Promo,
                2 | 3 => PrintKind::Reprint,
                _ => PrintKind::Regular,
            },
            printed_set,
            printed_number: row.get(8)?,
            printed_total: row.get(13)?,
            has_token: row.get(14)?,
            has_named_token: row.get(15)?,
            titles,
            has_english_pt,
            langs: LANGS.iter().enumerate().filter_map(lang).collect(),
            finishes: finishes_of(finishes),
            look: PrintLook {
                frame,
                border: PrintBorder::from_code(look >> 3 & 7),
                is_full_art: look & (1 << 6) != 0,
                is_showcase: look & (1 << 7) != 0,
                is_extended: look & (1 << 8) != 0,
                promo: row.get(17)?,
            },
            modern_footer,
        }))
    }
}

impl ScanIndex for PrintFile {
    fn names(&self) -> &NameBook {
        &self.names
    }

    fn has_set(&self, printed_set: &str) -> bool {
        self.sets.contains(printed_set)
    }

    fn at(&self, printed_set: &str, printed_number: &str) -> Outcome<Vec<Print>> {
        let own = "p.footer_set IS NULL AND p.kind <> 3 AND p.number = ?2
                   AND p.set_id = (SELECT id FROM sets WHERE code = ?1)";
        let twins = "p.footer_number = ?2
                     AND p.footer_set = (SELECT id FROM sets WHERE code = ?1)";
        let mut all = self.select(own, [printed_set, printed_number])?;
        all.extend(self.select(twins, [printed_set, printed_number])?);
        // As que trazem o rodapé de outra, sem que se saiba qual, podem ser qualquer uma da carta.
        let cards: BTreeSet<CardNo> = all.iter().map(|print| print.card).collect();
        for card in cards {
            let unknown = self.select("p.card = ?1 AND p.kind = 3", [card.0])?;
            all.extend(unknown.into_iter().map(|print| Print {
                printed_set: printed_set.to_owned(),
                printed_number: printed_number.to_owned(),
                ..print
            }));
        }
        Ok(all)
    }

    fn printings(&self, card: CardNo) -> Outcome<Vec<Print>> {
        self.select("p.card = ?1", [card.0])
    }

    fn prints(&self, pairs: &[(String, String)]) -> Outcome<Vec<Option<Print>>> {
        let own = "p.number = ?2 AND p.set_id = (SELECT id FROM sets WHERE code = ?1)";
        let find = |(set, number): &(String, String)| Ok(self.select(own, [set, number])?.pop());
        pairs.iter().map(find).collect()
    }

    fn updated_at(&self) -> &str {
        &self.updated_at
    }
}

/// O dia dos dados do arquivo, se ele é do formato que este programa lê.
pub(crate) fn date_of(conn: &Connection, format: u32) -> Outcome<String> {
    let version = conn.query_row("PRAGMA user_version", [], |row| row.get(0));
    let version: u32 = version.map_err(failed)?;
    if version != format {
        let detail = format!("índice no formato {version}, e não no {format}");
        return Err(StoreError::Failed(detail));
    }
    let date = conn.query_row("SELECT updated_at FROM about", [], |row| row.get(0));
    date.map_err(failed)
}

fn each(
    conn: &Connection,
    sql: &str,
    mut work: impl FnMut(&Row<'_>) -> rusqlite::Result<()>,
) -> Outcome<()> {
    let mut select = conn.prepare(sql).map_err(failed)?;
    let mut rows = select.query([]).map_err(failed)?;
    while let Some(row) = rows.next().map_err(failed)? {
        work(row).map_err(failed)?;
    }
    Ok(())
}

/// Um bit para cada acabamento.
fn finishes_of(bits: u32) -> Vec<CardFinish> {
    let all = [CardFinish::Nonfoil, CardFinish::Foil, CardFinish::Etched];
    let all = all.into_iter().enumerate();
    all.filter(|(at, _)| bits & (1 << at) != 0)
        .map(|(_, finish)| finish)
        .collect()
}

/// O uuid como o Scryfall o escreve.
fn uuid(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(36);
    for (at, byte) in bytes.iter().enumerate() {
        if matches!(at, 4 | 6 | 8 | 10) {
            text.push('-');
        }
        for digit in [byte >> 4, byte & 15] {
            text.extend(char::from_digit(digit.into(), 16));
        }
    }
    text
}
