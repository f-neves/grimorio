//! Leitura do CSV de coleção exportado por outros programas (`ManaBox`,
//! Moxfield, Helvault).

use crate::text::{is_space, lines, trim};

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

    /// Só reconhece os códigos daqui. O resto vira `NearMint`.
    fn parse(cell: &str) -> Self {
        match trim(cell).to_uppercase().as_str() {
            "SP" => Self::SlightlyPlayed,
            "MP" => Self::ModeratelyPlayed,
            "HP" => Self::HeavilyPlayed,
            "DMG" => Self::Damaged,
            _ => Self::NearMint,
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

/// Lê o CSV com as colunas em qualquer ordem. Sem coluna de nome, não há o que
/// ler. Linha sem nome é pulada; quantidade ausente ou inválida vale uma.
pub fn parse_collection_csv(text: &str) -> Vec<CsvRow> {
    let mut rows = lines(text).filter(|line| !trim(line).is_empty());
    let header: Vec<String> = split_line(rows.next().unwrap_or_default())
        .iter()
        .map(|cell| cell.to_lowercase().replace(is_space, ""))
        .collect();
    let column = |names: &[&str]| {
        names
            .iter()
            .find_map(|name| header.iter().position(|cell| cell == name))
    };
    let Some(name_at) = column(&["name", "cardname"]) else {
        return Vec::new();
    };
    let set_at = column(&["setcode", "set", "edition", "setname"]);
    let number_at = column(&["collectornumber", "cardnumber", "number", "collector"]);
    let finish_at = column(&["foil", "finish", "printing"]);
    let quantity_at = column(&["quantity", "count", "qty", "amount"]);
    let condition_at = column(&["condition", "cond"]);
    let id_at = column(&["scryfallid", "scryfall"]);
    let proxy_at = column(&["proxy"]);

    rows.filter_map(|line| {
        let cells = split_line(line);
        let cell = |at: Option<usize>| {
            at.and_then(|at| cells.get(at))
                .map_or("", |cell| trim(cell))
        };
        let filled = |at| Some(cell(at)).filter(|c| !c.is_empty()).map(str::to_owned);
        Some(CsvRow {
            name: filled(Some(name_at))?,
            set_code: filled(set_at),
            collector_number: filled(number_at),
            finish: CardFinish::parse(cell(finish_at)),
            quantity: parse_quantity(cell(quantity_at)),
            condition: CardCondition::parse(cell(condition_at)),
            scryfall_id: filled(id_at),
            proxy: matches!(
                cell(proxy_at).to_ascii_lowercase().as_str(),
                "1" | "true" | "yes"
            ),
        })
    })
    .collect()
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

/// Separa as células. Vírgula entre aspas não separa, e `""` entre aspas vale
/// uma aspa. Não junta célula com quebra de linha dentro.
fn split_line(line: &str) -> Vec<String> {
    let mut cells = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                cell.push('"');
            }
            '"' => quoted = !quoted,
            ',' if !quoted => cells.push(std::mem::take(&mut cell)),
            _ => cell.push(c),
        }
    }
    cells.push(cell);
    cells
}
