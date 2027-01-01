//! O índice de impressões: todas as de papel, pelo que trazem no rodapé.

use std::collections::{BTreeMap, BTreeSet};
use std::iter::once;
use std::path::Path;

use grimorio_core::csv::CardFinish;
use grimorio_core::scan::{LANGS, PrintLook};
use grimorio_core::text::name_key;
use grimorio_scryfall::{BulkCard, BulkToken};
use rusqlite::{Connection, Transaction, params};

use crate::totals::total;
use crate::{IndexError, uuid};

/// A versão do formato, em `user_version`.
pub const PRINTS_FORMAT: u32 = 3;

const SCHEMA: &str = include_str!("prints.sql");

/// Quantas edições só têm carta de antes do rodapé moderno, pelo código impresso. É nelas que ele
/// denuncia a proxy sem perguntar, e a conta do aparelho, em `PrintFile::open`, é a mesma. Se uma
/// ganha carta nova com o código antigo, sai da lista, e as proxies dela passam a perguntar.
pub fn old_sets(prints: &Path) -> Result<u32, IndexError> {
    let conn = Connection::open(prints)?;
    let count = conn.query_row(
        "SELECT COUNT(*) FROM (
           SELECT 1 FROM prints p WHERE p.kind <> 2
           GROUP BY COALESCE(p.footer_set, p.set_id)
           HAVING MIN(p.released_at) > 0
              AND MAX(p.released_at) < 20140701
              AND MAX(p.look & 7 IN (0, 4)) = 0)",
        [],
        |row| row.get(0),
    )?;
    Ok(count)
}

/// Daqui em diante o rodapé traz o idioma.
const WITH_LANG: &str = "2014-07-01";

/// Coleções em que a carta pode trazer o rodapé de outra. Quando o número no Scryfall não diz
/// de qual, a impressão conta como possível em todo rodapé da carta.
///
/// Conferido em 24/12/2026 nas imagens do Scryfall: "By Gnome Means" é `ulst 1` lá e traz
/// impresso "004/216 R, UST"; "Daxos, Blessed by the Sun" é `pmei 2020-2` e traz "009/254,
/// THB"; "Aeronaut Tinkerer" é `purl 8` e traz "043/269, M15". As da `plst` trazem o rodapé que
/// o número diz, e a Mystery Booster de 2019 (`mb1`, `fmb1`) está dentro dela.
const OLD_FOOTERS: [&str; 4] = ["plst", "pmei", "purl", "ulst"];

/// Promos com o código e o número de outra edição, que é uma destas: a que tem a carta no
/// mesmo número. Conferido carta por carta nas mesmas imagens, menos a `ugin`: seis de 26.
const BORROWED: [(&str, &[&str]); 10] = [
    ("ps14", &["m15"]),
    ("ps15", &["ori"]),
    ("ps16", &["bfz", "ogw", "soi", "emn"]),
    ("ps17", &["soi", "kld", "akh", "hou"]),
    ("ps18", &["kld", "akh", "xln", "m19"]),
    ("ps19", &["war"]),
    ("pss1", &["bfz"]),
    ("ptkdf", &["dtk"]),
    ("pxtc", &["xln"]),
    ("ugin", &["ktk", "frf"]),
];

/// Os baralhos do campeonato mundial, de `wc97` a `wc04`: carta de borda dourada que repete o
/// número e o total da original. O número no Scryfall é o dela, depois das iniciais do jogador:
/// `wc02 cr139sb` traz "139/350". Conferido em vinte imagens em 27/12/2026.
fn is_championship(code: &str) -> bool {
    let year = code.strip_prefix("wc");
    year.is_some_and(|year| year.len() == 2 && year.bytes().all(|digit| digit.is_ascii_digit()))
}

/// O que uma impressão traz no rodapé.
enum Footer<'a> {
    /// O tipo, como vai no arquivo, o código e o número.
    Of(i64, &'a str, String),
    /// O de outra impressão da carta, sem que se saiba qual.
    Unknown,
}

/// Uma impressão num idioma.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Row {
    id: String,
    oracle_id: String,
    released_at: String,
    is_promo: bool,
    finishes: i64,
    look: i64,
    promo: Option<String>,
    /// Em inglês, com as duas faces.
    name: String,
    /// Em inglês, inteiro e de cada face.
    names: BTreeSet<String>,
    /// Os nomes que só ela traz.
    titles: BTreeSet<String>,
    /// Os impressos neste idioma.
    printed_names: BTreeSet<String>,
}

/// As impressões lidas até agora.
#[derive(Debug, Default)]
pub(crate) struct Prints {
    /// O nome de cada edição, pelo código.
    sets: BTreeMap<String, String>,
    /// As fichas: a edição delas, o número e o nome.
    tokens: BTreeSet<(String, String, String)>,
    /// Pela edição e pelo número, em cada idioma.
    rows: BTreeMap<(String, String), BTreeMap<String, Row>>,
    /// As molduras e as bordas que o programa não conhece, e em quantas impressões.
    strange_looks: BTreeMap<String, usize>,
}

/// Os outros nomes de cada carta, pelo `oracle_id`: se são em português, e o nome.
pub(crate) type Names<'a> = BTreeMap<&'a str, BTreeSet<(bool, String)>>;

impl Prints {
    pub(crate) fn add(&mut self, card: &BulkCard) {
        let printing = &card.printing;
        let name = self.sets.entry(printing.set_code.clone()).or_default();
        if name.is_empty() {
            name.clone_from(&card.set_name);
        }
        for look in &card.strange_looks {
            *self.strange_looks.entry(look.clone()).or_default() += 1;
        }
        let row = Row {
            id: printing.id.clone(),
            oracle_id: printing.oracle_id.clone(),
            released_at: card.released_at.clone(),
            is_promo: card.is_promo_set,
            names: once(&*printing.name)
                .chain(printing.name.split(" // "))
                .map(str::to_owned)
                .collect(),
            titles: card.titles.clone(),
            printed_names: card.printed_names.clone(),
            finishes: card.finishes.iter().map(|finish| finish_bit(*finish)).sum(),
            look: look_bits(&card.look),
            promo: card.look.promo.clone(),
            name: printing.name.clone(),
        };
        let key = (printing.set_code.clone(), printing.collector_number.clone());
        let langs = self.rows.entry(key).or_default();
        // Duas no mesmo idioma: fica a mesma, venham em que ordem vierem.
        if langs.get(&printing.lang).is_none_or(|old| row < *old) {
            langs.insert(printing.lang.clone(), row);
        }
    }

    pub(crate) fn add_token(&mut self, token: BulkToken) {
        for name in token.names {
            let number = digits(&token.number);
            self.tokens.insert((token.set.clone(), number, name));
        }
    }

    /// Há ficha com o nome, o código e o número que esta carta traz? A de `akh` está em `takh`
    /// no Scryfall, e mostra o código `AKH`.
    fn has_token(&self, set: &str, number: &str, names: &BTreeSet<String>) -> bool {
        names.iter().any(|name| {
            [format!("t{set}"), set.to_owned()].into_iter().any(|set| {
                let key = (set, number.to_owned(), name.clone());
                self.tokens.contains(&key)
            })
        })
    }

    /// Os nomes que só uma impressão traz, em inglês ou em português: o `oracle_id` da carta, se são
    /// da portuguesa, e o nome. Os das inglesas vêm antes. Não traz o nome em inglês, nem o das duas
    /// faces juntas, que a câmera não lê.
    pub(crate) fn titles(&self) -> impl Iterator<Item = (&str, bool, &String)> {
        let of = |(lang, is_pt): (&'static str, bool)| {
            let rows = self.rows.values().filter_map(move |langs| langs.get(lang));
            rows.flat_map(move |row| {
                let is_new =
                    |title: &&String| !row.names.contains(*title) && !title.contains(" // ");
                let titles = row.titles.iter().filter(is_new);
                titles.map(move |title| (&*row.oracle_id, is_pt, title))
            })
        };
        [("en", false), ("pt", true)].into_iter().flat_map(of)
    }

    pub(crate) fn strange_looks(&self) -> &BTreeMap<String, usize> {
        &self.strange_looks
    }

    pub(crate) fn len(&self) -> usize {
        self.rows.len()
    }

    pub(crate) fn promos(&self) -> usize {
        let is_promo = |langs: &&BTreeMap<String, Row>| langs.values().any(|row| row.is_promo);
        self.rows.values().filter(is_promo).count()
    }

    /// Quantas fichas, contando uma vez a que tem mais de um nome.
    pub(crate) fn tokens(&self) -> usize {
        let all = self.tokens.iter().map(|(set, number, _)| (set, number));
        all.collect::<BTreeSet<_>>().len()
    }

    pub(crate) fn write(
        &self,
        path: &Path,
        updated_at: &str,
        names: &Names<'_>,
    ) -> Result<(), IndexError> {
        let mut conn = Connection::open(path)?;
        conn.pragma_update(None, "page_size", 4096)?;
        conn.pragma_update(None, "user_version", PRINTS_FORMAT)?;
        let tx = conn.transaction()?;
        tx.execute_batch(SCHEMA)?;
        tx.execute("INSERT INTO about VALUES (?1)", [updated_at])?;
        let cards = self.write_cards(&tx, names)?;
        self.write_rows(&tx, &cards)?;
        self.write_name_langs(&tx, names)?;
        tx.commit()?;
        conn.execute_batch("VACUUM")?;
        Ok(())
    }

    /// Devolve o id de cada carta no arquivo, pelo `oracle_id`.
    fn write_cards(
        &self,
        tx: &Transaction<'_>,
        names: &Names<'_>,
    ) -> Result<BTreeMap<&str, i64>, IndexError> {
        let mut card = tx.prepare("INSERT INTO cards VALUES (?1, ?2, ?3, ?4)")?;
        let mut other = tx.prepare("INSERT INTO names VALUES (?1, ?2, ?3)")?;
        let namesakes: BTreeSet<_> = self.tokens.iter().map(|(_, _, name)| name).collect();
        let mut all: BTreeMap<&str, (bool, &str)> = BTreeMap::new();
        for row in self.rows.values().flat_map(BTreeMap::values) {
            let has_token = row.names.iter().any(|name| namesakes.contains(name));
            let (old, _) = all.entry(&row.oracle_id).or_insert((false, &row.name));
            *old |= has_token;
        }
        let mut ids = BTreeMap::new();
        for (id, (oracle_id, (has_token, name))) in (1_i64..).zip(all) {
            card.execute(params![id, uuid(oracle_id)?, has_token, name])?;
            for (is_pt, name) in names.get(oracle_id).into_iter().flatten() {
                other.execute(params![id, is_pt, name])?;
            }
            ids.insert(oracle_id, id);
        }
        Ok(ids)
    }

    fn write_rows(
        &self,
        tx: &Transaction<'_>,
        cards: &BTreeMap<&str, i64>,
    ) -> Result<(), IndexError> {
        let mut set = tx.prepare("INSERT INTO sets VALUES (?1, ?2, ?3, ?4)")?;
        let mut sets = BTreeMap::new();
        for (id, (code, name)) in (1_i64..).zip(&self.sets) {
            set.execute(params![id, code, name, total(code)])?;
            sets.insert(&**code, id);
        }
        let mut title = tx.prepare("INSERT INTO titles VALUES (?1, ?2, ?3)")?;
        let mut print = tx.prepare(
            "INSERT INTO prints
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        )?;
        let mut apart = tx.prepare("INSERT INTO lang_finishes VALUES (?1, ?2, ?3, ?4)")?;
        for ((code, number), langs) in &self.rows {
            let main = langs.get("en").or_else(|| langs.get("pt"));
            let Some(main) = main.or_else(|| langs.values().next()) else {
                continue;
            };
            let footer = self.footer(code, number, main);
            let has_token = match &footer {
                Footer::Of(_, set, digits) => self.has_token(set, digits, &main.names),
                Footer::Unknown => false,
            };
            let is_own =
                matches!(&footer, Footer::Of(_, set, digits) if *set == code && digits == number);
            let (kind, footer) = match footer {
                Footer::Of(kind, set, digits) => (kind, (!is_own).then_some((set, digits))),
                Footer::Unknown => (3, None),
            };
            let mut finishes = 0;
            for row in langs.values() {
                finishes |= row.finishes;
            }
            let mut bits = 0_i64;
            for (lang, row) in langs {
                let at = LANGS.iter().position(|known| known == lang);
                let at = at.ok_or_else(|| IndexError::Lang(lang.clone()))?;
                bits |= 1 << at;
                if row.finishes != finishes {
                    let at = i64::try_from(at).unwrap_or_default();
                    apart.execute(params![sets.get(&**code), number, at, row.finishes])?;
                }
            }
            // O índice de nomes só tem os destes dois idiomas.
            let shown = ["en", "pt"].iter().filter_map(|lang| langs.get(*lang));
            let titles: BTreeSet<_> = shown.flat_map(|row| &row.titles).collect();
            for name in titles
                .into_iter()
                .filter(|name| !main.names.contains(*name))
            {
                title.execute(params![sets.get(&**code), number, name])?;
            }
            let id = |lang: &str| langs.get(lang).map(|row| uuid(&row.id)).transpose();
            print.execute(params![
                sets.get(&**code),
                number,
                cards.get(&*main.oracle_id),
                kind,
                main.released_at.replace('-', "").parse().unwrap_or(0_i64),
                bits,
                finishes,
                footer.as_ref().and_then(|(set, _)| sets.get(*set)),
                footer.as_ref().map(|(_, digits)| digits),
                id("en")?,
                id("pt")?,
                has_token,
                main.look,
                main.promo,
            ])?;
        }
        Ok(())
    }

    /// As antigas que trazem noutro idioma o nome em inglês ou o português da carta.
    fn write_name_langs(&self, tx: &Transaction<'_>, names: &Names<'_>) -> Result<(), IndexError> {
        let mut insert =
            tx.prepare("INSERT INTO name_langs SELECT id, ?2, ?3, ?4 FROM sets WHERE code = ?1")?;
        for ((code, number), langs) in &self.rows {
            let is_old = |row: &Row| !row.released_at.is_empty() && *row.released_at < *WITH_LANG;
            if !langs.values().all(is_old) {
                continue;
            }
            // O nome em inglês, o português e os bits de cada um.
            let mut bits = [0_i64; 2];
            for (lang, row) in langs.iter().filter(|(lang, _)| *lang != "en") {
                let others = names.get(&*row.oracle_id).into_iter().flatten();
                let keys = |is_pt| {
                    let own = others.clone().filter(move |(own, _)| *own == is_pt);
                    own.map(|(_, name)| name_key(name))
                };
                let english: BTreeSet<_> = row.names.iter().map(|name| name_key(name)).collect();
                let english: BTreeSet<_> = english.into_iter().chain(keys(false)).collect();
                let portuguese: BTreeSet<_> =
                    keys(true).filter(|key| !english.contains(key)).collect();
                let has = |known: &BTreeSet<String>| {
                    let mut own = row.printed_names.iter().map(|name| name_key(name));
                    own.any(|key| known.contains(&key))
                };
                let at = LANGS.iter().position(|known| known == lang);
                let bit = 1 << at.ok_or_else(|| IndexError::Lang(lang.clone()))?;
                if has(&english) {
                    bits[0] |= bit;
                }
                if lang != "pt" && has(&portuguese) {
                    bits[1] |= bit;
                }
            }
            for (is_pt, bits) in [false, true].into_iter().zip(bits) {
                if bits != 0 {
                    insert.execute(params![code, number, is_pt, bits])?;
                }
            }
        }
        Ok(())
    }

    /// O que a carta traz impresso. A promo de coleção (`pneo 10p`) traz o código e o número da
    /// comum, e a The List (`plst NEO-10`), os da original.
    fn footer<'a>(&'a self, code: &'a str, number: &str, row: &Row) -> Footer<'a> {
        let origin = number.split_once('-').and_then(|(origin, number)| {
            let known = self.sets.get_key_value(&origin.to_lowercase());
            known.map(|(origin, _)| (&**origin, number))
        });
        if let Some((_, lenders)) = BORROWED.iter().find(|(set, _)| *set == code) {
            let number = digits(number);
            let has_it = |lender: &&&str| {
                let langs = self.rows.get(&((**lender).to_owned(), number.clone()));
                langs.is_some_and(|langs| langs.values().any(|own| own.oracle_id == row.oracle_id))
            };
            return match lenders.iter().find(has_it) {
                Some(lender) => Footer::Of(1, lender, number),
                None => Footer::Unknown,
            };
        }
        if is_championship(code)
            && let Some((original, number)) = self.original(number, row)
        {
            // Não é promo nem The List.
            return Footer::Of(0, original, number);
        }
        match origin {
            Some((origin, number)) => Footer::Of(2, self.parent(origin), digits(number)),
            None if OLD_FOOTERS.contains(&code) => Footer::Unknown,
            None if row.is_promo => Footer::Of(1, self.parent(code), digits(number)),
            None => Footer::Of(0, code, digits(number)),
        }
    }

    /// A edição e o número da carta que esta do campeonato repete: a mais nova que já tinha saído.
    fn original<'a>(&'a self, number: &str, row: &Row) -> Option<(&'a str, String)> {
        let start = number.find(|c: char| c.is_ascii_digit())?;
        let number = digits(&number[start..]);
        let same = self.sets.keys().filter_map(|set| {
            let langs = self.rows.get(&(set.clone(), number.clone()))?;
            let own = langs.values().find(|own| own.oracle_id == row.oracle_id)?;
            let is_older = !own.is_promo && own.released_at <= row.released_at;
            is_older.then_some((&*own.released_at, &**set))
        });
        same.max().map(|(_, set)| (set, number))
    }

    /// A edição de que esta é a de promos, ou ela mesma.
    fn parent<'a>(&'a self, code: &'a str) -> &'a str {
        let rest = code.strip_prefix('p').filter(|rest| rest.len() >= 3);
        rest.filter(|rest| self.sets.contains_key(*rest))
            .unwrap_or(code)
    }
}

/// O número sem o que o Scryfall acrescenta para separar as versões: "71★", "10p", "82a".
fn digits(number: &str) -> String {
    let end = number.find(|c: char| !c.is_ascii_digit());
    let start = &number[..end.unwrap_or(number.len())];
    let bare = start.trim_start_matches('0');
    if bare.is_empty() { number } else { bare }.to_owned()
}

fn look_bits(look: &PrintLook) -> i64 {
    let bits = look.frame.code() | (look.border.code() << 3);
    i64::from(bits)
        | (i64::from(look.is_full_art) << 6)
        | (i64::from(look.is_showcase) << 7)
        | (i64::from(look.is_extended) << 8)
}

fn finish_bit(finish: CardFinish) -> i64 {
    match finish {
        CardFinish::Nonfoil => 1,
        CardFinish::Foil => 2,
        CardFinish::Etched => 4,
    }
}
