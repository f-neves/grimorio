//! O índice de impressões e o de nomes, como a câmera os consulta. Só no aparelho.

use std::collections::{BTreeMap, BTreeSet};
use std::iter::once;
use std::path::Path;

use grimorio_core::csv::CardFinish;
use grimorio_core::scan::{CardNo, LANGS, NameBook, Print, PrintKind, PrintLang, ScanIndex};
use grimorio_core::storage::StoreError;
use grimorio_core::text::name_key;
use rusqlite::{Connection, Params, Row};

use crate::folder::{SUFFIX, read_only};
use crate::{CardFolder, Outcome, cards, failed};

/// O formato que este programa lê.
const FORMAT: u32 = 2;

/// Os dois índices abertos. Os nomes ficam na memória.
#[derive(Debug)]
pub struct PrintFile {
    conn: Connection,
    updated_at: String,
    names: NameBook,
    /// O nome em inglês de cada carta. A que o índice de nomes não tem não aparece em resposta
    /// nenhuma.
    shown: BTreeMap<CardNo, String>,
    sets: BTreeSet<String>,
    /// Pela edição e pelo número, os nomes que só aquela impressão traz.
    titles: BTreeMap<(String, String), Vec<String>>,
}

impl PrintFile {
    /// `NotFound` se ainda não há índice de nomes no aparelho. Os dois têm de ser do mesmo dia:
    /// o nome que falta em um esconderia cartas sem avisar.
    pub fn open(prints: &Path, names: &CardFolder) -> Outcome<Self> {
        let conn = Connection::open_with_flags(prints, read_only()).map_err(failed)?;
        let date = date_of(&conn, FORMAT)?;
        let mut cards = BTreeMap::new();
        each(&conn, "SELECT oracle_id, id FROM cards", |row| {
            cards.insert(row.get::<_, Vec<u8>>(0)?, CardNo(row.get(1)?));
            Ok(())
        })?;
        let mut sets = BTreeSet::new();
        each(&conn, "SELECT code FROM sets", |row| {
            sets.insert(row.get(0)?);
            Ok(())
        })?;

        // Durante a troca do índice de nomes há dois.
        let mut found = Err(StoreError::NotFound);
        for name in names.names()?.iter().filter(|name| name.ends_with(SUFFIX)) {
            let file = names.open(name)?;
            match date_of(&file, cards::FORMAT) {
                Ok(other) if other == date => {
                    found = Ok(file);
                    break;
                }
                Ok(other) => {
                    let detail = format!("índice de nomes de {other}, e o de impressões de {date}");
                    found = Err(StoreError::Failed(detail));
                }
                Err(error) => found = Err(error),
            }
        }
        let names = found?;
        let mut shown = BTreeMap::new();
        each(&names, "SELECT oracle_id, name FROM cards", |row| {
            if let Some(card) = cards.get(&row.get::<_, Vec<u8>>(0)?) {
                shown.insert(*card, row.get(1)?);
            }
            Ok(())
        })?;
        let mut all: Vec<(String, CardNo, &str)> = Vec::new();
        let select = "SELECT c.oracle_id, n.name, p.lang, c.name FROM names n
                      JOIN printings p ON p.id = n.printing JOIN cards c ON c.id = p.card";
        each(&names, select, |row| {
            if let Some(card) = cards.get(&row.get::<_, Vec<u8>>(0)?) {
                let (name, lang): (String, String) = (row.get(1)?, row.get(2)?);
                let english: String = row.get(3)?;
                // A que só saiu em português também se acha pelo nome em inglês.
                let mut known = once(&*english).chain(english.split(" // "));
                let is_english = known.any(|english| name_key(english) == name_key(&name));
                let lang = LANGS.iter().find(|known| **known == lang);
                let lang = lang.filter(|_| !is_english).copied().unwrap_or("en");
                all.push((name, *card, lang));
            }
            Ok(())
        })?;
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
            conn,
            updated_at: date,
            names: NameBook::new(all.iter().map(|(name, card, lang)| (&**name, *card, *lang))),
            shown,
            sets,
        })
    }

    fn select(&self, filter: &str, values: impl Params) -> Outcome<Vec<Print>> {
        let sql = format!(
            "SELECT p.card, c.oracle_id, s.code, p.number, s.name, p.released_at, p.kind,
                    COALESCE(f.code, s.code), COALESCE(p.footer_number, p.number),
                    p.langs, p.finishes, p.id_en, p.id_pt,
                    CASE WHEN p.kind = 3 THEN NULL WHEN f.id IS NULL THEN s.printed_total
                         ELSE f.printed_total END,
                    p.has_token, c.has_token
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
        let lang = |(at, lang): (usize, &&str)| {
            let id = match *lang {
                "en" => ids[0].as_deref(),
                "pt" => ids[1].as_deref(),
                _ => None,
            };
            (bits & (1 << at) != 0).then(|| PrintLang {
                lang: (*lang).to_owned(),
                id: id.map(uuid),
            })
        };
        let key = (row.get(2)?, row.get(3)?);
        let titles = self.titles.get(&key).cloned().unwrap_or_default();
        let (set, number) = key;
        let finishes: u32 = row.get(10)?;
        let all = [CardFinish::Nonfoil, CardFinish::Foil, CardFinish::Etched];
        let all = all.into_iter().enumerate();
        Ok(Some(Print {
            card,
            oracle_id: uuid(&row.get::<_, Vec<u8>>(1)?),
            name: name.clone(),
            set,
            number,
            set_name: row.get(4)?,
            released_at: format!(
                "{:04}-{:02}-{:02}",
                date / 10_000,
                date / 100 % 100,
                date % 100
            ),
            kind: match row.get(6)? {
                1 => PrintKind::Promo,
                2 | 3 => PrintKind::Reprint,
                _ => PrintKind::Regular,
            },
            printed_set: row.get(7)?,
            printed_number: row.get(8)?,
            printed_total: row.get(13)?,
            has_token: row.get(14)?,
            has_named_token: row.get(15)?,
            titles,
            langs: LANGS.iter().enumerate().filter_map(lang).collect(),
            finishes: all
                .filter(|(at, _)| finishes & (1 << at) != 0)
                .map(|(_, finish)| finish)
                .collect(),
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
fn date_of(conn: &Connection, format: u32) -> Outcome<String> {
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
