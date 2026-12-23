//! Leitura do CSV de coleção exportado por outros programas (`ManaBox`,
//! Moxfield, Helvault).

use serde::{Deserialize, Serialize};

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

/// Condição que não se reconheceu. A carta entra como `NearMint`, e a tela deve
/// mostrar o aviso.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownCondition {
    /// Posição da carta em [`ParsedCollection::rows`].
    pub row: usize,
    /// O que veio na célula.
    pub text: String,
}

/// O que se leu do arquivo.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedCollection {
    pub rows: Vec<CsvRow>,
    pub unknown_conditions: Vec<UnknownCondition>,
}

/// Lê o CSV, separado por vírgula, ponto e vírgula ou tabulação, com as colunas
/// em qualquer ordem. Aceita a linha `sep=;` no começo. Sem coluna de nome, não
/// há o que ler. Linha sem nome é pulada; quantidade ausente ou inválida vale
/// uma; sem acabamento, vale o que estiver junto da condição.
pub fn parse_collection_csv(text: &str) -> ParsedCollection {
    let (text, declared) = split_separator_line(text);
    declared
        .into_iter()
        .chain([',', ';', '\t'])
        .find_map(|separator| parse_with(text, separator))
        .unwrap_or_default()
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
fn parse_with(text: &str, separator: char) -> Option<ParsedCollection> {
    let mut records = Records { text, separator };
    let header: Vec<String> = records
        .next()?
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
    for cells in records {
        let cell = |at: Option<usize>| {
            at.and_then(|at| cells.get(at))
                .map_or("", |cell| trim(cell))
        };
        let filled = |at| Some(cell(at)).filter(|c| !c.is_empty()).map(str::to_owned);
        let Some(name) = filled(Some(name_at)) else {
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
            quantity: parse_quantity(cell(quantity_at)),
            condition: known.flatten().unwrap_or_default(),
            scryfall_id: filled(id_at),
            proxy: matches!(
                cell(proxy_at).to_ascii_lowercase().as_str(),
                "1" | "true" | "yes"
            ),
        });
    }
    Some(parsed)
}

/// O número do começo da célula: "3 cópias" vale 3. Acima do que cabe em 32
/// bits, fica no teto.
fn parse_quantity(cell: &str) -> u32 {
    let text = cell.strip_prefix('+').unwrap_or(cell);
    let rest = text.trim_start_matches(|c: char| c.is_ascii_digit());
    match text.get(..text.len() - rest.len()) {
        None | Some("") => 1,
        Some(digits) => digits.parse().unwrap_or(u32::MAX).max(1),
    }
}

/// Os registros do arquivo, já em células. Linha em branco é pulada.
struct Records<'a> {
    text: &'a str,
    separator: char,
}

impl Iterator for Records<'_> {
    type Item = Vec<String>;

    fn next(&mut self) -> Option<Vec<String>> {
        while !self.text.is_empty() {
            let (line, rest) = self.text.split_once('\n').unwrap_or((self.text, ""));
            if !trim(line).is_empty() {
                return Some(self.record());
            }
            self.text = rest;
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
