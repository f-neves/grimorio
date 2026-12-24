//! O CSV de coleção: a leitura do que outros programas exportam (`ManaBox`,
//! Moxfield, Helvault, o Grimório antigo) e a escrita, no formato do Grimório antigo.

use std::borrow::Cow;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::collection::{CollectionCard, CsvCard, LocationId, NewCollectionCard};
use crate::deck_import::{CardZone, ParsedEntry};
use crate::decks::{NewDeckCard, NewPrinting, Printing};
use crate::import::{MOST_ROWS, is_scryfall_id, uuid};
use crate::search::{Resolution, ResolvedEntry, SearchError};
use crate::text::{fold_accents, is_space, trim};

/// Acabamento da carta física.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum CardFinish {
    #[default]
    Nonfoil,
    Foil,
    Etched,
}

impl CardFinish {
    /// Código gravado no banco.
    pub fn code(self) -> &'static str {
        match self {
            Self::Nonfoil => "nonfoil",
            Self::Foil => "foil",
            Self::Etched => "etched",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        [Self::Nonfoil, Self::Foil, Self::Etched]
            .into_iter()
            .find(|finish| finish.code() == code)
    }

    fn parse(cell: &str) -> Self {
        match trim(cell).to_lowercase().as_str() {
            "foil" | "true" | "yes" => Self::Foil,
            "etched" => Self::Etched,
            _ => Self::Nonfoil,
        }
    }
}

/// Estado da carta física.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum CardCondition {
    #[default]
    NearMint,
    SlightlyPlayed,
    ModeratelyPlayed,
    HeavilyPlayed,
    Damaged,
}

impl CardCondition {
    /// Código gravado no banco.
    pub fn code(self) -> &'static str {
        match self {
            Self::NearMint => "NM",
            Self::SlightlyPlayed => "SP",
            Self::ModeratelyPlayed => "MP",
            Self::HeavilyPlayed => "HP",
            Self::Damaged => "DMG",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        [
            Self::NearMint,
            Self::SlightlyPlayed,
            Self::ModeratelyPlayed,
            Self::HeavilyPlayed,
            Self::Damaged,
        ]
        .into_iter()
        .find(|condition| condition.code() == code)
    }

    /// Lê a condição como outros programas a escrevem: "LP", "Lightly Played",
    /// `lightly_played`, "NM/M" ou "Near Mint Foil". `None` quando o nome é
    /// desconhecido ou muda de sentido conforme a loja, como "Good" e "Played".
    pub fn from_text(text: &str) -> Option<Self> {
        let key = condition_key(text);
        match split_finish(&key).0 {
            "nm" | "nearmint" | "m" | "mint" | "nmm" | "mnm" => Some(Self::NearMint),
            "sp" | "slightlyplayed" | "lp" | "lightlyplayed" | "lightplayed"
            | "goodlightlyplayed" => Some(Self::SlightlyPlayed),
            "mp" | "moderatelyplayed" => Some(Self::ModeratelyPlayed),
            "hp" | "heavilyplayed" | "heavyplayed" => Some(Self::HeavilyPlayed),
            "dmg" | "d" | "damaged" => Some(Self::Damaged),
            _ => None,
        }
    }
}

/// A condição sem acento, espaço nem pontuação, em minúsculas.
fn condition_key(text: &str) -> String {
    fold_accents(text)
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect()
}

/// Há loja que escreve o acabamento junto da condição: "Lightly Played Foil".
fn split_finish(key: &str) -> (&str, CardFinish) {
    if let Some(rest) = key.strip_suffix("nonfoil") {
        (rest, CardFinish::Nonfoil)
    } else if let Some(rest) = key.strip_suffix("foil") {
        (rest, CardFinish::Foil)
    } else {
        (key, CardFinish::Nonfoil)
    }
}

/// Uma linha do CSV.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CsvRow {
    pub name: String,
    pub set_code: Option<String>,
    pub collector_number: Option<String>,
    pub finish: CardFinish,
    pub quantity: u32,
    pub condition: CardCondition,
    pub scryfall_id: Option<String>,
    pub proxy: bool,
}

impl CsvRow {
    /// O que perguntar a `CardSearch::resolve_list`. `None` quando o arquivo já diz a impressão:
    /// ela não vai à rede, e a linha volta no idioma que tinha.
    pub fn entry(&self) -> Option<ParsedEntry> {
        self.printing_id().is_none().then(|| ParsedEntry {
            quantity: self.quantity,
            name: self.name.clone(),
            zone: CardZone::Main,
            set_code: self.set_code.clone(),
            collector_number: self
                .collector_number
                .clone()
                .filter(|_| self.set_code.is_some()),
            finish: self.finish,
            raw: self.name.clone(),
        })
    }

    /// A linha só com o nome, pendente de edição. É o que o usuário pode escolher para as de
    /// [`CsvCards::left`].
    pub fn pending(&self, location: Option<LocationId>) -> CsvCard {
        self.with_printing(None, None, location)
    }

    fn with_printing(
        &self,
        name: Option<&str>,
        printing: Option<&Printing>,
        location: Option<LocationId>,
    ) -> CsvCard {
        CsvCard {
            card: NewCollectionCard {
                name: name.unwrap_or(&self.name).to_owned(),
                location,
                quantity: self.quantity,
                finish: self.finish,
                condition: self.condition,
                proxy: self.proxy,
                for_trade: false,
                printing: printing.cloned(),
            },
            printing_id: self.printing_id(),
        }
    }

    fn printing_id(&self) -> Option<String> {
        let id = self.scryfall_id.as_deref();
        id.filter(|id| is_scryfall_id(id)).and_then(uuid)
    }

    /// O arquivo diz que carta física é, e não só o nome dela?
    fn has_edition(&self) -> bool {
        let cells = [&self.set_code, &self.collector_number, &self.scryfall_id];
        cells.into_iter().any(Option::is_some)
    }
}

/// O arquivo pronto para gravar. A edição diz que carta física a pessoa tem: nenhuma é
/// inventada, e nenhuma se perde calada.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CsvCards {
    /// O que vai a `CollectionStore::import_csv`.
    pub cards: Vec<CsvCard>,
    /// Estão em `cards`, pendentes: a edição que o arquivo diz não se achou, ou o nome serve a
    /// mais de uma carta. A tela mostra a lista, com a edição de cada uma.
    pub lost_editions: Vec<CsvRow>,
    /// Ficaram de fora, porque não se soube a resposta. A tela oferece tentar de novo só estas.
    pub left: Vec<CsvLeft>,
}

/// Uma linha sem resposta do Scryfall.
#[derive(Debug, Clone, PartialEq)]
pub struct CsvLeft {
    pub row: CsvRow,
    /// `None` se ela nem foi perguntada.
    pub error: Option<SearchError>,
}

/// Junta as linhas às respostas de `CardSearch::resolve_list` para as que têm
/// [`CsvRow::entry`], na mesma ordem.
pub fn csv_cards(
    rows: &[CsvRow],
    answers: &[ResolvedEntry],
    location: Option<&LocationId>,
) -> CsvCards {
    let mut all = CsvCards::default();
    let mut answers = answers.iter();
    for row in rows {
        if row.printing_id().is_some() {
            all.cards.push(row.pending(location.cloned()));
            continue;
        }
        let found: Option<&NewDeckCard> = match answers.next().map(|answer| &answer.resolution) {
            Some(Resolution::Found(card)) => Some(card),
            Some(Resolution::OtherEdition(_) | Resolution::Ambiguous(_) | Resolution::NotFound) => {
                None
            }
            error @ (None | Some(Resolution::Unreached(_))) => {
                let error = match error {
                    Some(Resolution::Unreached(error)) => Some(error.clone()),
                    _ => None,
                };
                let row = row.clone();
                all.left.push(CsvLeft { row, error });
                continue;
            }
        };
        // A edição sugerida não é a que a pessoa tem.
        let printing = match found.and_then(|card| card.printing.as_ref()) {
            Some(NewPrinting::Asked(printing)) => Some(printing),
            Some(NewPrinting::Suggested(_)) | None => None,
        };
        if printing.is_none() && row.has_edition() {
            all.lost_editions.push(row.clone());
        }
        let name = found.map(|card| &*card.name);
        let card = row.with_printing(name, printing, location.cloned());
        all.cards.push(card);
    }
    all
}

/// Condição que não se reconheceu. A carta entra como `NearMint`, e a tela deve
/// mostrar o aviso.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownCondition {
    /// Posição da carta em [`ParsedCollection::rows`].
    pub row: usize,
    /// O que veio na célula.
    pub text: String,
}

/// Linha do arquivo que não virou carta. A tela mostra todas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedLine {
    /// A linha do arquivo em que ela começa, a partir de 1.
    pub line: usize,
    /// Como está no arquivo.
    pub text: String,
    pub why: Skipped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Skipped {
    /// Menos células que o cabeçalho: o arquivo está cortado, ou falta um separador.
    Short,
    /// A quantidade não é um número de cópias.
    Quantity,
    NoName,
}

/// O arquivo tem linhas demais para ser uma coleção: mais que [`MOST_ROWS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TooManyLines;

impl fmt::Display for TooManyLines {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("o arquivo tem mais de 500 mil linhas")
    }
}

impl std::error::Error for TooManyLines {}

/// O que se leu do arquivo.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedCollection {
    pub rows: Vec<CsvRow>,
    pub unknown_conditions: Vec<UnknownCondition>,
    pub skipped: Vec<SkippedLine>,
}

/// O texto de um arquivo: UTF-8 ou, se não for, Windows-1252, em que o Excel grava o CSV no
/// Windows em português.
pub fn csv_text(bytes: &[u8]) -> Cow<'_, str> {
    /// De 0x80 a 0x9F, onde ele difere do Unicode.
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž',
        '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '\u{2014}', '˜', '™', 'š', '›', 'œ',
        '\u{9d}', 'ž', 'Ÿ',
    ];
    if let Ok(text) = str::from_utf8(bytes) {
        return Cow::Borrowed(text);
    }
    let letter = |byte: &u8| match byte {
        0x80..=0x9f => HIGH[usize::from(byte - 0x80)],
        _ => char::from(*byte),
    };
    Cow::Owned(bytes.iter().map(letter).collect())
}

/// Lê o CSV, separado por vírgula, ponto e vírgula ou tabulação, com as colunas
/// em qualquer ordem. Aceita a linha `sep=;` no começo. Sem coluna de nome, não
/// há o que ler. Sem coluna de quantidade, ou com a célula vazia, é uma cópia; sem
/// acabamento, vale o que estiver junto da condição. A linha sem nome, cortada ou com
/// quantidade ilegível não entra, e vai em [`ParsedCollection::skipped`].
pub fn parse_collection_csv(text: &str) -> Result<ParsedCollection, TooManyLines> {
    let (text, declared) = split_separator_line(text);
    let first = if declared.is_some() { 2 } else { 1 };
    declared
        .into_iter()
        .chain([',', ';', '\t'])
        .find_map(|separator| parse_with(text, separator, first))
        .unwrap_or_else(|| Ok(ParsedCollection::default()))
}

/// Separa a linha `sep=;`, que o Excel usa para dizer o separador. Ela pode vir
/// entre aspas e com separadores sobrando, como em `"sep=;",,`.
fn split_separator_line(text: &str) -> (&str, Option<char>) {
    let (line, rest) = text.split_once('\n').unwrap_or((text, ""));
    let line = line.trim_start_matches(|c| is_space(c) || c == '"');
    let mut chars = match line.split_at_checked(4) {
        Some((key, value)) if key.eq_ignore_ascii_case("sep=") => value.chars(),
        _ => return (text, None),
    };
    let separator = chars.next().filter(|&c| c == '\t' || !is_space(c));
    let is_leftover = |c| Some(c) == separator || is_space(c) || matches!(c, '"' | ',' | ';');
    if separator.is_some() && chars.all(is_leftover) {
        (rest, separator)
    } else {
        (text, None)
    }
}

/// `None` quando este separador não mostra uma coluna de nome.
fn parse_with(
    text: &str,
    separator: char,
    line: usize,
) -> Option<Result<ParsedCollection, TooManyLines>> {
    let mut records = Records {
        text,
        separator,
        line,
    };
    let header: Vec<String> = records
        .next()?
        .cells
        .iter()
        .map(|cell| cell.to_lowercase().replace(is_space, ""))
        .collect();
    let column = |names: &[&str]| {
        names
            .iter()
            .find_map(|name| header.iter().position(|cell| cell == name))
    };
    let name_at = column(&["name", "cardname"])?;
    let set_at = column(&["setcode", "set", "edition", "setname"]);
    let number_at = column(&["collectornumber", "cardnumber", "number", "collector"]);
    let finish_at = column(&["foil", "finish", "printing"]);
    let quantity_at = column(&["quantity", "count", "qty", "amount"]);
    let condition_at = column(&["condition", "cond"]);
    let id_at = column(&["scryfallid", "scryfall"]);
    let proxy_at = column(&["proxy"]);

    let mut parsed = ParsedCollection::default();
    for Record { cells, line, text } in records {
        if parsed.rows.len() + parsed.skipped.len() >= MOST_ROWS as usize {
            return Some(Err(TooManyLines));
        }
        let cell = |at: Option<usize>| {
            at.and_then(|at| cells.get(at))
                .map_or("", |cell| plain(trim(cell)))
        };
        let filled = |at| Some(cell(at)).filter(|c| !c.is_empty()).map(str::to_owned);
        let mut skip = |why| {
            let text = trim(text).to_owned();
            parsed.skipped.push(SkippedLine { line, text, why });
        };
        if cells.iter().all(|cell| trim(cell).is_empty()) {
            continue;
        }
        if cells.len() < header.len() {
            skip(Skipped::Short);
            continue;
        }
        let Some(name) = filled(Some(name_at)) else {
            skip(Skipped::NoName);
            continue;
        };
        let Some(quantity) = parse_quantity(cell(quantity_at)) else {
            skip(Skipped::Quantity);
            continue;
        };
        let condition = filled(condition_at);
        let finish = match filled(finish_at) {
            Some(text) => CardFinish::parse(&text),
            None => split_finish(&condition_key(cell(condition_at))).1,
        };
        let known = condition.as_deref().map(CardCondition::from_text);
        if let (Some(text), Some(None)) = (condition, known) {
            let row = parsed.rows.len();
            parsed
                .unknown_conditions
                .push(UnknownCondition { row, text });
        }
        parsed.rows.push(CsvRow {
            name,
            set_code: filled(set_at),
            collector_number: filled(number_at),
            finish,
            quantity,
            condition: known.flatten().unwrap_or_default(),
            scryfall_id: filled(id_at),
            proxy: matches!(
                cell(proxy_at).to_ascii_lowercase().as_str(),
                "1" | "true" | "yes"
            ),
        });
    }
    Some(Ok(parsed))
}

/// Como a planilha reconhece uma fórmula.
const FORMULA: [char; 6] = ['=', '+', '-', '@', '\t', '\r'];

/// Sem o apóstrofo que [`cell`] põe antes do que pareceria fórmula.
fn plain(cell: &str) -> &str {
    let bare = cell.strip_prefix('\'');
    bare.filter(|bare| bare.starts_with(FORMULA))
        .unwrap_or(cell)
}

/// Uma célula a gravar. A que começa como fórmula leva um apóstrofo antes, que a planilha
/// entende como "isto é texto": o nome pode ter vindo de um arquivo de outra pessoa.
fn cell(text: &str) -> String {
    let mark = if text.starts_with(FORMULA) { "'" } else { "" };
    if text.contains(['"', ',', ';', '\n', '\r', '\t']) {
        format!("\"{mark}{}\"", text.replace('"', "\"\""))
    } else {
        format!("{mark}{text}")
    }
}

/// O que separa as células do CSV que se escreve.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CsvSeparator {
    /// O que o Grimório antigo e os outros programas leem.
    #[default]
    Comma,
    /// O que o Excel em português abre em colunas.
    Semicolon,
}

/// O CSV da coleção, como o Grimório antigo o escreve, com o nome em inglês. A marca de
/// ordem de bytes no começo faz a planilha ler os acentos.
pub fn write_collection_csv<'a>(
    cards: impl IntoIterator<Item = &'a CollectionCard>,
    separator: CsvSeparator,
) -> String {
    let separator = match separator {
        CsvSeparator::Comma => ",",
        CsvSeparator::Semicolon => ";",
    };
    let header = [
        "Name",
        "Set code",
        "Collector number",
        "Foil",
        "Quantity",
        "Condition",
        "Scryfall ID",
        "Proxy",
    ];
    let mut text = format!("\u{feff}{}", header.join(separator));
    for card in cards {
        let printing = card.printing.as_ref();
        let finish = Some(card.finish).filter(|finish| *finish != CardFinish::Nonfoil);
        let condition = Some(card.condition).filter(|c| *c != CardCondition::NearMint);
        let cells = [
            cell(printing.map_or(&card.name, |printing| &printing.name)),
            cell(&printing.map_or(String::new(), |p| p.set_code.to_uppercase())),
            cell(printing.map_or("", |printing| &printing.collector_number)),
            finish.map_or("", CardFinish::code).to_owned(),
            card.quantity.to_string(),
            condition.map_or("", CardCondition::code).to_owned(),
            cell(card.printing_id.as_deref().unwrap_or_default()),
            if card.proxy { "1" } else { "" }.to_owned(),
        ];
        text.push('\n');
        text.push_str(&cells.join(separator));
    }
    text
}

/// A coleção em texto, uma carta por linha, como o Grimório antigo a escreve:
/// `2 Opt (DMR) 60 [foil] {SP} [P]`. A lista colada lê de volta nome, edição e quantidade.
pub fn write_collection_text<'a>(cards: impl IntoIterator<Item = &'a CollectionCard>) -> String {
    let lines = cards.into_iter().map(|card| {
        let printing = card.printing.as_ref();
        let name = printing.map_or(&card.name, |printing| &printing.name);
        let mut line = format!("{} {name}", card.quantity);
        if let Some(printing) = printing {
            let set = printing.set_code.to_uppercase();
            line = format!("{line} ({set}) {}", printing.collector_number);
        }
        if card.finish != CardFinish::Nonfoil {
            line = format!("{line} [{}]", card.finish.code());
        }
        if card.condition != CardCondition::NearMint {
            line = format!("{line} {{{}}}", card.condition.code());
        }
        if card.proxy {
            line.push_str(" [P]");
        }
        line
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// O número de cópias: "3", "+3", "3x", "3.0" ou "3 cópias". Vazia, é uma. `None` se não dá para
/// saber: "abc", "2.9", "1e3", zero, negativo ou acima do que cabe em 32 bits.
fn parse_quantity(cell: &str) -> Option<u32> {
    if cell.is_empty() {
        return Some(1);
    }
    let text = cell.strip_prefix('+').unwrap_or(cell);
    let end = text.find(|c: char| !c.is_ascii_digit());
    let (digits, rest) = text.split_at(end.unwrap_or(text.len()));
    let is_number =
        matches!(rest, "" | "x" | "X" | ".0" | ".00" | ",0" | ",00") || rest.starts_with(is_space);
    let quantity = digits.parse().ok().filter(|_| is_number);
    quantity.filter(|quantity| *quantity > 0)
}

/// Os registros do arquivo, já em células. Linha em branco é pulada.
struct Records<'a> {
    text: &'a str,
    separator: char,
    /// A linha do arquivo em que `text` começa.
    line: usize,
}

struct Record<'a> {
    cells: Vec<String>,
    line: usize,
    text: &'a str,
}

impl<'a> Iterator for Records<'a> {
    type Item = Record<'a>;

    fn next(&mut self) -> Option<Record<'a>> {
        while !self.text.is_empty() {
            let (line, rest) = self.text.split_once('\n').unwrap_or((self.text, ""));
            if !trim(line).is_empty() {
                let (whole, line) = (self.text, self.line);
                let cells = self.record();
                let (text, _) = whole.split_at(whole.len() - self.text.len());
                self.line += text.matches('\n').count();
                return Some(Record { cells, line, text });
            }
            self.text = rest;
            self.line += 1;
        }
        None
    }
}

impl Records<'_> {
    fn record(&mut self) -> Vec<String> {
        let mut cells = Vec::new();
        loop {
            cells.push(self.cell());
            if let Some(rest) = self.text.strip_prefix(self.separator) {
                self.text = rest;
            } else {
                self.text = self.text.strip_prefix('\n').unwrap_or(self.text);
                return cells;
            }
        }
    }

    /// Espaço que não separa célula nem linha.
    fn is_blank(&self, c: char) -> bool {
        is_space(c) && c != self.separator && c != '\n'
    }

    /// Lê uma célula e para no separador, na quebra de linha ou no fim do texto.
    /// Aspa só abre no começo da célula: em `borda 6"` ela é texto.
    fn cell(&mut self) -> String {
        let start = self.text.trim_start_matches(|c| self.is_blank(c));
        let mut value = String::new();
        if let Some(inside) = start.strip_prefix('"') {
            (value, self.text) = self.quoted(inside);
        }
        let end = self
            .text
            .find([self.separator, '\n'])
            .unwrap_or(self.text.len());
        let (plain, rest) = self.text.split_at(end);
        self.text = rest;
        value.push_str(plain);
        value
    }

    /// O que está entre aspas e o que vem depois delas; `""` vale uma aspa. Uma
    /// quebra de linha só entra se a aspa fecha no fim de uma célula. Senão, a
    /// aspa ficou aberta por engano e a célula vai até o fim da linha.
    fn quoted<'a>(&self, inside: &'a str) -> (String, &'a str) {
        let mut value = String::new();
        let mut rest = inside;
        while let Some((part, after)) = rest.split_once('"') {
            value.push_str(part);
            if let Some(next) = after.strip_prefix('"') {
                value.push('"');
                rest = next;
                continue;
            }
            let next = after.trim_start_matches(|c| self.is_blank(c));
            let ends_cell = next.is_empty() || next.starts_with([self.separator, '\n']);
            if ends_cell || !value.contains('\n') {
                return (value, after);
            }
            break;
        }
        let (line, _) = inside.split_once('\n').unwrap_or((inside, ""));
        let after = inside.strip_prefix(line).unwrap_or_default();
        (line.replace("\"\"", "\""), after)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collection::CollectionCardId;

    const ID: &str = "0a1b2c3d-0000-4000-8000-00000000000a";

    fn card(name: &str) -> CollectionCard {
        CollectionCard {
            id: CollectionCardId("linha".to_owned()),
            location: None,
            name: name.to_owned(),
            quantity: 1,
            finish: CardFinish::Nonfoil,
            condition: CardCondition::NearMint,
            proxy: false,
            for_trade: false,
            oracle_id: None,
            printing_id: None,
            printing: None,
            added_at: 0,
            tags: Vec::new(),
        }
    }

    fn opt() -> CollectionCard {
        let printing = Printing {
            id: ID.to_owned(),
            oracle_id: "opt".to_owned(),
            set_code: "dmr".to_owned(),
            collector_number: "60".to_owned(),
            lang: "pt".to_owned(),
            name: "Opt".to_owned(),
            printed_name: Some("Optar".to_owned()),
            type_line: "Instant".to_owned(),
            oracle_text: String::new(),
            mana_cost: "{U}".to_owned(),
            mana_value: 1.0,
            colors: Vec::new(),
            color_identity: Vec::new(),
            layout: "normal".to_owned(),
            has_back: false,
        };
        CollectionCard {
            quantity: 3,
            finish: CardFinish::Foil,
            condition: CardCondition::HeavilyPlayed,
            proxy: true,
            printing_id: Some(ID.to_owned()),
            printing: Some(printing),
            ..card("Optar")
        }
    }

    #[test]
    fn the_format_is_the_old_one() {
        let cards = [opt(), card("Lim-Dûl's Vault")];
        let text = write_collection_csv(&cards, CsvSeparator::Comma);
        let lines: Vec<_> = text.lines().collect();
        assert_eq!(
            lines,
            [
                "\u{feff}Name,Set code,Collector number,Foil,Quantity,Condition,Scryfall ID,Proxy",
                &format!("Opt,DMR,60,foil,3,HP,{ID},1"),
                "Lim-Dûl's Vault,,,,1,,,",
            ]
        );
        assert_eq!(
            write_collection_csv(&[], CsvSeparator::Comma)
                .lines()
                .count(),
            1
        );
        let text = write_collection_text(&[opt(), card("Lim-Dûl's Vault")]);
        assert_eq!(text, "3 Opt (DMR) 60 [foil] {HP} [P]\n1 Lim-Dûl's Vault");
    }

    /// Nenhuma célula começa como fórmula, e o que se escreve se lê igual.
    #[test]
    fn hostile_names_go_and_come_back() {
        let names = [
            "=HYPERLINK(\"http://exemplo\";\"clique\")",
            "+2 Mace",
            "-1",
            "@SUM(A1)",
            "Borrowing 100,000 Arrows",
            "\"Ach! Hans, Run!\"",
            "duas\nlinhas",
            "a;b",
            "'apóstrofo",
            "Æther Vial",
        ];
        let cards: Vec<_> = names.iter().map(|name| card(name)).collect();
        for separator in [CsvSeparator::Comma, CsvSeparator::Semicolon] {
            let text = write_collection_csv(&cards, separator);
            for line in text.lines().skip(1) {
                assert!(!line.trim_start_matches('"').starts_with(FORMULA), "{line}");
            }
            let read = parse_collection_csv(&text).unwrap();
            assert_eq!(read.skipped, []);
            let read: Vec<_> = read.rows.iter().map(|row| &*row.name).collect();
            assert_eq!(read, names);
        }
    }

    fn rows(text: &str) -> Vec<CsvRow> {
        parse_collection_csv(text).unwrap().rows
    }

    /// As linhas do arquivo com esta mesma resposta para cada uma que se pergunta.
    fn answered(rows: &[CsvRow], resolution: &Resolution) -> CsvCards {
        let entries = rows.iter().filter_map(CsvRow::entry);
        let answers = entries.map(|entry| ResolvedEntry {
            entry,
            resolution: resolution.clone(),
        });
        let place = LocationId("caixa".to_owned());
        csv_cards(rows, &answers.collect::<Vec<_>>(), Some(&place))
    }

    fn found(printing: Option<NewPrinting>) -> Box<NewDeckCard> {
        Box::new(NewDeckCard {
            name: "Opt".to_owned(),
            zone: CardZone::Main,
            quantity: 1,
            finish: CardFinish::Nonfoil,
            proxy: false,
            printing,
        })
    }

    #[test]
    fn a_row_with_the_id_is_not_asked() {
        let rows = rows(&write_collection_csv(&[opt()], CsvSeparator::Comma));
        assert_eq!(rows[0].entry(), None);
        let all = answered(&rows, &Resolution::NotFound);
        assert_eq!((all.lost_editions.len(), all.left.len()), (0, 0));
        let line = &all.cards[0];
        assert_eq!(line.printing_id.as_deref(), Some(ID));
        let place = Some(LocationId("caixa".to_owned()));
        assert_eq!((line.card.quantity, &line.card.location), (3, &place));
        assert_eq!(line.card.condition, CardCondition::HeavilyPlayed);
        assert!(line.card.proxy && line.card.printing.is_none());
    }

    /// O Scryfall recusaria o id: vale o nome com a edição.
    #[test]
    fn a_bad_id_goes_by_name() {
        for id in ["x", "0a1b2c3d-0000-1000-8000-00000000000a"] {
            let text = format!("Name,Set,Number,Scryfall ID\nOptar,DMR,60,{id}");
            let rows = rows(&text);
            let entry = rows[0].entry().unwrap();
            assert_eq!(entry.set_code.as_deref(), Some("DMR"));
            assert_eq!(entry.collector_number.as_deref(), Some("60"));
            let printing = opt().printing.map(NewPrinting::Asked);
            let all = answered(&rows, &Resolution::Found(found(printing)));
            let line = &all.cards[0];
            assert_eq!((&*line.card.name, &line.printing_id), ("Opt", &None));
            assert_eq!(line.card.printing, opt().printing);
            assert_eq!((all.lost_editions.len(), all.left.len()), (0, 0));
        }
    }

    /// A edição diz que carta física é: não se inventa, e não se perde calada.
    #[test]
    fn an_edition_is_not_made_up_nor_lost() {
        let rows = rows("Name,Set,Number\nOptar,DMR,60\nOptar,,");
        let suggested = || opt().printing.map(NewPrinting::Suggested);
        for (other, name) in [
            (Resolution::Found(found(suggested())), "Opt"),
            (Resolution::Found(found(None)), "Opt"),
            (Resolution::OtherEdition(found(suggested())), "Optar"),
            (Resolution::Ambiguous(Vec::new()), "Optar"),
            (Resolution::NotFound, "Optar"),
        ] {
            let all = answered(&rows, &other);
            assert_eq!(all.cards.len(), 2);
            for line in &all.cards {
                assert_eq!((&*line.card.name, &line.card.printing), (name, &None));
                assert_eq!(line.printing_id, None);
            }
            assert_eq!((&*all.lost_editions, &*all.left), (&rows[..1], &[][..]));
        }
        // Sem resposta, fica de fora com a edição, para tentar de novo.
        let all = answered(&rows, &Resolution::Unreached(SearchError::Offline));
        assert_eq!((all.cards.len(), all.lost_editions.len()), (0, 0));
        let left = |error: &Option<SearchError>| {
            let left = rows.iter().map(|row| CsvLeft {
                row: row.clone(),
                error: error.clone(),
            });
            left.collect::<Vec<_>>()
        };
        assert_eq!(all.left, left(&Some(SearchError::Offline)));
        assert_eq!(csv_cards(&rows, &[], None).left, left(&None));
    }

    #[test]
    fn a_line_that_does_not_enter_is_told() {
        let text = "sep=,\nName,Quantity,Set\nOpt,2,dmr\n\nElfo,2\n\"a\nb\",x,\n,3,\n,,\nIlha,0,";
        let parsed = parse_collection_csv(text).unwrap();
        assert_eq!(parsed.rows.len(), 1);
        let skipped = parsed.skipped.iter();
        let skipped: Vec<_> = skipped.map(|s| (s.line, &*s.text, s.why)).collect();
        assert_eq!(
            skipped,
            [
                (5, "Elfo,2", Skipped::Short),
                (6, "\"a\nb\",x,", Skipped::Quantity),
                (8, ",3,", Skipped::NoName),
                (10, "Ilha,0,", Skipped::Quantity),
            ]
        );
        for (cell, quantity) in [
            ("", Some(1)),
            ("3x", Some(3)),
            ("2.0", Some(2)),
            ("1.000", None),
            ("x", None),
        ] {
            assert_eq!(parse_quantity(cell), quantity, "{cell}");
        }
    }

    #[test]
    fn a_file_has_a_limit() {
        let most = MOST_ROWS as usize;
        let text = format!("Name\n{}", "A\n".repeat(most));
        assert_eq!(parse_collection_csv(&text).unwrap().rows.len(), most);
        assert_eq!(parse_collection_csv(&(text + "A")), Err(TooManyLines));
    }

    #[test]
    fn both_encodings_are_read() {
        assert_eq!(csv_text("Relâmpago".as_bytes()), "Relâmpago");
        assert_eq!(csv_text(b"Rel\xe2mpago \x80 \x93\x9f"), "Relâmpago € “Ÿ");
    }
}
