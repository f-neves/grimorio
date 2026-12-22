//! Leitura do CSV de coleção exportado por outros programas (`ManaBox`,
//! Moxfield, Helvault).

use crate::text::{fold_accents, is_space, trim};

/// Acabamento da carta física.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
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

    /// Lê a condição como outros programas a escrevem: "LP", "Lightly Played" ou
    /// `lightly_played`. `None` quando o nome é desconhecido ou muda de sentido
    /// conforme a loja, como "Good" e "Played".
    pub fn from_text(text: &str) -> Option<Self> {
        let key: String = fold_accents(text)
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .collect();
        match key.as_str() {
            "nm" | "nearmint" | "m" | "mint" => Some(Self::NearMint),
            "sp" | "slightlyplayed" | "lp" | "lightlyplayed" | "lightplayed"
            | "goodlightlyplayed" => Some(Self::SlightlyPlayed),
            "mp" | "moderatelyplayed" => Some(Self::ModeratelyPlayed),
            "hp" | "heavilyplayed" | "heavyplayed" => Some(Self::HeavilyPlayed),
            "dmg" | "d" | "damaged" => Some(Self::Damaged),
            _ => None,
        }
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
/// em qualquer ordem. Sem coluna de nome, não há o que ler. Linha sem nome é
/// pulada; quantidade ausente ou inválida vale uma.
pub fn parse_collection_csv(text: &str) -> ParsedCollection {
    [',', ';', '\t']
        .into_iter()
        .find_map(|separator| parse_with(text, separator))
        .unwrap_or_default()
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
            finish: CardFinish::parse(cell(finish_at)),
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

/// Os registros do arquivo, já em células. Registro em branco é pulado.
struct Records<'a> {
    text: &'a str,
    separator: char,
}

impl Iterator for Records<'_> {
    type Item = Vec<String>;

    fn next(&mut self) -> Option<Vec<String>> {
        while !self.text.is_empty() {
            let end = self.record_end();
            let (record, rest) = self.text.split_at_checked(end)?;
            self.text = rest.strip_prefix('\n').unwrap_or(rest);
            let record = match rest {
                "" => record,
                _ => record.strip_suffix('\r').unwrap_or(record),
            };
            if !trim(record).is_empty() {
                return Some(split_cells(record, self.separator));
            }
        }
        None
    }
}

impl Records<'_> {
    /// Onde acaba o registro: na primeira quebra de linha fora de aspas. Aspa que
    /// ficou aberta não engole o resto do arquivo.
    fn record_end(&self) -> usize {
        let mut quoted = false;
        for (at, byte) in self.text.bytes().enumerate() {
            match byte {
                b'"' => quoted = !quoted,
                b'\n' if !quoted || !self.closes_later(at) => return at,
                _ => {}
            }
        }
        self.text.len()
    }

    /// A aspa aberta antes de `at` fecha mais adiante, no fim de uma célula?
    fn closes_later(&self, at: usize) -> bool {
        let mut rest = self.text.get(at..).unwrap_or_default();
        while let Some((_, after)) = rest.split_once('"') {
            match after.strip_prefix('"') {
                Some(next) => rest = next,
                None => {
                    return after.is_empty()
                        || after.starts_with([self.separator, '\n'])
                        || after.starts_with("\r\n");
                }
            }
        }
        false
    }
}

/// Separa as células. Separador entre aspas não conta, e `""` entre aspas vale
/// uma aspa.
fn split_cells(record: &str, separator: char) -> Vec<String> {
    let mut cells = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = record.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                cell.push('"');
            }
            '"' => quoted = !quoted,
            _ if c == separator && !quoted => cells.push(std::mem::take(&mut cell)),
            _ => cell.push(c),
        }
    }
    cells.push(cell);
    cells
}
