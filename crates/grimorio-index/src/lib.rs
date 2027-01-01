//! O índice de nomes: todas as cartas de papel, com o nome em inglês e em português, num
//! arquivo `SQLite` pronto para o aparelho abrir.
//!
//! O mesmo conjunto de cartas dá sempre o mesmo arquivo: tudo é gravado em ordem.

mod prints;
mod totals;

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt;
use std::iter::once;
use std::path::Path;

use grimorio_core::card_meta::Color;
use grimorio_core::decks::{CardKey, Printing};
use grimorio_core::text::search_name;
use grimorio_scryfall::{BulkCard, BulkToken};
use rusqlite::{Connection, Transaction, params};

use prints::{Names, Prints};
pub use prints::{PRINTS_FORMAT, old_sets};

/// A versão do formato, em `user_version` e no nome do arquivo.
pub const FORMAT: u32 = 1;

const SCHEMA: &str = include_str!("schema.sql");

#[derive(Debug)]
pub enum IndexError {
    /// Uma linha dos dados que não se entende.
    Line(String),
    /// Um nome que a busca não acharia, por estar gravado de outro jeito.
    Name(String),
    /// Um idioma que não está em `scan::LANGS`: entra no fim da lista.
    Lang(String),
    /// Os dados acabaram antes do fim, ou continuaram depois dele.
    Cut,
    /// O arquivo pronto não acha um nome que tem de estar nele.
    Missing(&'static str),
    /// Pediu-se o arquivo das impressões, e elas não foram juntadas.
    NoPrints,
    /// O arquivo não pôde ser gravado.
    File(rusqlite::Error),
}

impl fmt::Display for IndexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Line(detail) => write!(f, "linha que não se entende: {detail}"),
            Self::Name(name) => write!(
                f,
                "nome fora da forma da busca (minúsculas, sem acento): \"{name}\""
            ),
            Self::Lang(lang) => write!(f, "idioma que o índice não conhece: \"{lang}\""),
            Self::Cut => write!(f, "os dados não acabam onde deviam"),
            Self::Missing(name) => write!(f, "o arquivo não acha \"{name}\""),
            Self::NoPrints => write!(f, "as impressões não foram juntadas"),
            Self::File(error) => write!(f, "arquivo do índice: {error}"),
        }
    }
}

impl Error for IndexError {}

impl From<rusqlite::Error> for IndexError {
    fn from(error: rusqlite::Error) -> Self {
        Self::File(error)
    }
}

/// O idioma, com o inglês na frente, e o nome impresso, se não é o inglês.
type Shown = (bool, Option<String>);

/// As cartas lidas até agora.
#[derive(Debug)]
pub struct Index {
    /// Quando o Scryfall gerou os dados.
    updated_at: String,
    /// Pelo `oracle_id`. De cada nome que a carta mostra, a melhor impressão.
    cards: BTreeMap<String, BTreeMap<Shown, BulkCard>>,
    /// As que têm alguma impressão que não é de teste de jogo.
    common: BTreeSet<String>,
    /// Só se o arquivo delas foi pedido: são mais de cem mil.
    prints: Option<Prints>,
    list: List,
}

/// Onde se está nos dados. Sem colchetes, uma carta por linha, não há como saber se acabaram.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum List {
    None,
    Open,
    Closed,
}

impl Index {
    pub fn new(updated_at: &str) -> Self {
        Self {
            updated_at: updated_at.to_owned(),
            cards: BTreeMap::new(),
            common: BTreeSet::new(),
            prints: None,
            list: List::None,
        }
    }

    /// Junta também as impressões, para [`Index::write_prints`].
    #[must_use]
    pub fn with_prints(mut self) -> Self {
        self.prints = Some(Prints::default());
        self
    }

    /// Lê uma linha dos dados em massa, que traz uma carta. O arquivo pode vir como lista
    /// JSON, com colchetes e vírgulas nas pontas.
    pub fn read_line(&mut self, line: &str) -> Result<(), IndexError> {
        let line = line.trim().trim_end_matches(',');
        self.list = match (line, self.list) {
            ("", _) => return Ok(()),
            ("[", List::None) if self.cards.is_empty() => List::Open,
            ("]", List::Open) => List::Closed,
            ("[" | "]", _) | (_, List::Closed) => return Err(IndexError::Cut),
            (_, list) => list,
        };
        if matches!(line, "[" | "]") {
            return Ok(());
        }
        let card = BulkCard::read(line).map_err(|error| IndexError::Line(error.to_string()))?;
        if let Some(card) = card {
            self.add(card);
        } else if let Some(prints) = &mut self.prints
            && let Some(token) =
                BulkToken::read(line).map_err(|error| IndexError::Line(error.to_string()))?
        {
            prints.add_token(token);
        }
        Ok(())
    }

    /// Acabaram os dados. A lista que abriu tem de ter fechado.
    pub fn finish(&self) -> Result<(), IndexError> {
        if self.list == List::Open {
            return Err(IndexError::Cut);
        }
        Ok(())
    }

    fn add(&mut self, card: BulkCard) {
        if let Some(prints) = &mut self.prints {
            prints.add(&card);
        }
        let printing = &card.printing;
        if !card.is_playtest {
            self.common.insert(printing.oracle_id.clone());
        }
        let is_english = printing.lang == "en";
        // A portuguesa sem nome impresso não acrescenta nome nenhum.
        let is_useful = is_english || (printing.lang == "pt" && printing.printed_name.is_some());
        if !is_useful {
            return;
        }
        let shown = (!is_english, printing.printed_name.clone());
        let all = self.cards.entry(printing.oracle_id.clone()).or_default();
        let today = self.updated_at.get(..10).unwrap_or_default();
        if all
            .get(&shown)
            .is_none_or(|old| rank(old, today) < rank(&card, today))
        {
            all.insert(shown, card);
        }
    }

    /// Quantas cartas há.
    pub fn len(&self) -> usize {
        self.cards.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cards.is_empty()
    }

    /// Quantas impressões há, contando uma só em todos os idiomas, quantas delas são de edição
    /// só de promos, e quantas fichas. Zero se não foram pedidas.
    pub fn prints(&self) -> [usize; 3] {
        let prints = self.prints.as_ref();
        prints.map_or([0; 3], |all| [all.len(), all.promos(), all.tokens()])
    }

    /// Grava o índice de impressões, num arquivo que não pode existir ainda. Só depois de
    /// [`Index::with_prints`].
    pub fn write_prints(&self, path: &Path) -> Result<(), IndexError> {
        let prints = self.prints.as_ref().ok_or(IndexError::NoPrints)?;
        prints.write(path, &self.updated_at, &self.other_names())
    }

    /// Os nomes que não saem do nome em inglês da carta, na forma da busca.
    fn other_names(&self) -> Names<'_> {
        let mut found = Names::new();
        for all in self.cards.values() {
            for (at, BulkCard { printing, .. }) in all.values().enumerate() {
                let english = &printing.name;
                let own: BTreeSet<_> = once(&**english)
                    .chain(english.split(" // "))
                    .map(search_name)
                    .collect();
                let names = names(printing, at == 0).into_iter();
                let names = names
                    .map(|(name, _)| name)
                    .filter(|name| !own.contains(name));
                let names = names.map(|name| (printing.lang == "pt", name));
                let card = found.entry(&printing.oracle_id).or_default();
                card.extend(names);
            }
        }
        for (oracle_id, is_pt, title) in self.prints.iter().flat_map(Prints::titles) {
            let title = search_name(title);
            let card = found.entry(oracle_id).or_default();
            if ![false, true]
                .map(|is_pt| card.contains(&(is_pt, title.clone())))
                .contains(&true)
            {
                card.insert((is_pt, title));
            }
        }
        found
    }

    /// As molduras e as bordas dos dados que o programa não conhece, e em quantas impressões.
    /// Entram no arquivo como "outra".
    pub fn strange_looks(&self) -> impl Iterator<Item = (&str, usize)> {
        let all = self.prints.iter().flat_map(Prints::strange_looks);
        all.map(|(look, times)| (&**look, *times))
    }

    /// Grava o arquivo, que não pode existir ainda.
    pub fn write(&self, path: &Path) -> Result<(), IndexError> {
        let mut conn = Connection::open(path)?;
        conn.pragma_update(None, "page_size", 4096)?;
        conn.pragma_update(None, "user_version", FORMAT)?;
        let tx = conn.transaction()?;
        tx.execute_batch(SCHEMA)?;
        tx.execute("INSERT INTO about VALUES (?1)", [&self.updated_at])?;
        self.write_cards(&tx)?;
        tx.commit()?;
        conn.execute_batch("VACUUM")?;
        Ok(())
    }

    fn write_cards(&self, tx: &Transaction<'_>) -> Result<(), IndexError> {
        let mut card =
            tx.prepare("INSERT INTO cards VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)")?;
        let mut row =
            tx.prepare("INSERT INTO printings VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)")?;
        let mut playtest = tx.prepare("INSERT INTO playtest VALUES (?1)")?;
        let mut name = tx.prepare("INSERT INTO names VALUES (?1, ?2, ?3)")?;
        // Pela ordem do nome, as parecidas ficam perto e comprimem melhor.
        let mut all: Vec<_> = self.cards.values().filter(|all| !all.is_empty()).collect();
        let first = |all: &BTreeMap<Shown, BulkCard>| {
            let first = all.values().next().map(|card| &card.printing);
            first.map(|printing| (printing.name.clone(), printing.oracle_id.clone()))
        };
        all.sort_by_cached_key(|all| first(all));
        let mut printing_id = 0_i64;
        for (card_id, all) in (1_i64..).zip(all) {
            for (at, BulkCard { printing, .. }) in all.values().enumerate() {
                if at == 0 {
                    card.execute(params![
                        card_id,
                        uuid(&printing.oracle_id)?,
                        printing.name,
                        printing.type_line,
                        printing.oracle_text,
                        printing.mana_cost,
                        printing.mana_value,
                        letters(&printing.colors),
                        letters(&printing.color_identity),
                    ])?;
                    if !self.common.contains(&printing.oracle_id) {
                        playtest.execute([card_id])?;
                    }
                }
                printing_id += 1;
                row.execute(params![
                    printing_id,
                    card_id,
                    uuid(&printing.id)?,
                    printing.set_code,
                    printing.collector_number,
                    printing.lang,
                    printing.printed_name,
                    printing.layout,
                    printing.has_back,
                ])?;
                for (text, is_face) in names(printing, at == 0) {
                    if !is_searchable(&text) {
                        return Err(IndexError::Name(text));
                    }
                    name.execute(params![text, is_face, printing_id])?;
                }
            }
        }
        Ok(())
    }
}

/// A edição a sugerir é a que compara maior: a comum mais fácil de ter na mão. O resto só
/// desempata, para a escolha não depender da ordem dos dados.
type Rank<'a> = ([bool; 4], &'a str, Reverse<[&'a str; 3]>);

fn rank<'a>(card: &'a BulkCard, today: &str) -> Rank<'a> {
    let printing = &card.printing;
    // A coleção anunciada já tem cartas nos dados antes de sair.
    let is_out = card.has_image && card.released_at.as_str() <= today;
    let is_regular = is_out && card.is_regular;
    (
        [
            is_regular && card.is_plain,
            is_regular,
            is_out,
            card.has_image,
        ],
        &card.released_at,
        Reverse([&printing.set_code, &printing.collector_number, &printing.id]),
    )
}

/// Os nomes por que a impressão é achada, com a regra do banco do usuário. O inglês fica só
/// na primeira da carta: as outras já são achadas pelo nome que mostram.
fn names(printing: &Printing, is_first: bool) -> BTreeSet<(String, bool)> {
    let key = match &printing.printed_name {
        Some(printed) if !is_first => CardKey::new(printed, None, None, None),
        _ => CardKey::new(&printing.name, None, None, Some(printing)),
    };
    let whole = key.names().iter().map(|name| (search_name(name), false));
    let faces = key.faces().iter().map(|face| (search_name(face), true));
    whole.chain(faces).collect()
}

/// As letras latinas de U+00C0 a U+017F que não são outra letra com acento.
const WHOLE: &str = "×ðøþß÷đħıĳĸŀŉŋœŧſł";

/// Está na forma em que a busca procura? Não usa as tabelas do Unicode de propósito: se elas
/// faltarem na montagem do programa, o nome sai com acento e é aqui que se percebe.
fn is_searchable(name: &str) -> bool {
    !name.chars().any(|c| {
        let is_upper = !c.to_lowercase().eq([c]);
        let is_mark = matches!(c, '\u{300}'..='\u{36f}');
        let is_accented = matches!(c, '\u{c0}'..='\u{17f}' | '\u{1e00}'..='\u{1eff}');
        is_upper || is_mark || (is_accented && !WHOLE.contains(c))
    })
}

/// Nomes que não saem do jogo, e como a busca os procura.
const KNOWN: [(&str, &str); 3] = [
    ("relampago", "Relâmpago"),
    ("lim-dul's vault", "Lim-Dûl's Vault"),
    ("jotun grunt", "Jötun Grunt"),
];

/// Procura no arquivo pronto alguns nomes com acento.
pub fn check(path: &Path) -> Result<(), IndexError> {
    let conn = Connection::open(path)?;
    let mut find = conn.prepare(
        "SELECT 1 FROM names n JOIN printings p ON p.id = n.printing JOIN cards c ON c.id = p.card
         WHERE n.name = ?1 AND n.is_face = 0 AND COALESCE(p.printed_name, c.name) = ?2",
    )?;
    for (name, shown) in KNOWN {
        if !find.exists([name, shown])? {
            return Err(IndexError::Missing(name));
        }
    }
    Ok(())
}

fn letters(colors: &[Color]) -> String {
    colors.iter().map(|color| color.letter()).collect()
}

/// Os 16 bytes de um uuid.
fn uuid(text: &str) -> Result<Vec<u8>, IndexError> {
    let digits: Option<Vec<u32>> = text
        .chars()
        .filter(|c| *c != '-')
        .map(|c| c.to_digit(16))
        .collect();
    let bytes: Option<Vec<u8>> = digits.filter(|digits| digits.len() == 32).map(|digits| {
        let pairs = digits.chunks(2);
        pairs
            .filter_map(|pair| u8::try_from(pair[0] * 16 + pair[1]).ok())
            .collect()
    });
    bytes.ok_or_else(|| IndexError::Line(format!("uuid inválido: {text}")))
}

#[cfg(test)]
mod tests {
    use super::is_searchable;

    /// Não depende de o programa saber tirar acento: os nomes entram como sairiam se ele
    /// não soubesse.
    #[test]
    fn a_name_the_search_would_miss_is_refused() {
        for name in [
            "relâmpago",
            "relampago\u{301}",
            "Relampago",
            "ferroada do æther",
            "jötun grunt",
            "ệ",
        ] {
            assert!(!is_searchable(name), "{name}");
        }
        for name in [
            "relampago",
            "lim-dul's vault",
            "_____",
            "søren ® ×2",
            "稲妻",
        ] {
            assert!(is_searchable(name), "{name}");
        }
    }
}
