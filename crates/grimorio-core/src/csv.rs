//! O CSV de coleção: a leitura do que outros programas exportam (`ManaBox`,
//! Moxfield, Helvault, o Grimório antigo) e a escrita, no formato do Grimório antigo.

use serde::{Deserialize, Serialize};

use crate::collection::{CollectionCard, CsvCard, LocationId, NewCollectionCard};
use crate::deck_import::{CardZone, ParsedEntry};
use crate::decks::{NewDeckCard, NewPrinting};
use crate::import::uuid;
use crate::search::Resolution;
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

    /// A linha a gravar, com a resposta de [`Self::entry`]. Sem carta certa, ou se a edição do
    /// arquivo não existe, entra só com o nome, para o usuário escolher: nenhuma se perde, e
    /// nenhuma muda de edição calada.
    pub fn card(&self, found: Option<&Resolution>, location: Option<LocationId>) -> CsvCard {
        let found: Option<&NewDeckCard> = match found {
            Some(Resolution::Found(card)) => Some(card),
            _ => None,
        };
        let printing = found.and_then(|card| card.printing.as_ref());
        CsvCard {
            card: NewCollectionCard {
                name: found.map_or(&self.name, |card| &card.name).clone(),
                location,
                quantity: self.quantity,
                finish: self.finish,
                condition: self.condition,
                proxy: self.proxy,
                for_trade: false,
                printing: printing.map(NewPrinting::printing).cloned(),
            },
            printing_id: self.printing_id(),
        }
    }

    fn printing_id(&self) -> Option<String> {
        self.scryfall_id.as_deref().and_then(uuid)
    }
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
                .map_or("", |cell| plain(trim(cell)))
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

/// O CSV da coleção, como o Grimório antigo o escreve, com o nome em inglês. A marca de
/// ordem de bytes no começo faz a planilha ler os acentos.
pub fn write_collection_csv<'a>(cards: impl IntoIterator<Item = &'a CollectionCard>) -> String {
    let mut text = String::from(
        "\u{feff}Name,Set code,Collector number,Foil,Quantity,Condition,Scryfall ID,Proxy",
    );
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
        text.push_str(&cells.join(","));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collection::CollectionCardId;
    use crate::decks::Printing;
    use crate::search::SearchError;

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
        let text = write_collection_csv(&[opt(), card("Lim-Dûl's Vault")]);
        let lines: Vec<_> = text.lines().collect();
        assert_eq!(
            lines,
            [
                "\u{feff}Name,Set code,Collector number,Foil,Quantity,Condition,Scryfall ID,Proxy",
                &format!("Opt,DMR,60,foil,3,HP,{ID},1"),
                "Lim-Dûl's Vault,,,,1,,,",
            ]
        );
        assert_eq!(write_collection_csv(&[]).lines().count(), 1);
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
        let text = write_collection_csv(&cards);
        for line in text.lines().skip(1) {
            assert!(!line.trim_start_matches('"').starts_with(FORMULA), "{line}");
        }
        let read = parse_collection_csv(&text).rows;
        let read: Vec<_> = read.iter().map(|row| &*row.name).collect();
        assert_eq!(read, names);
    }

    #[test]
    fn a_row_becomes_a_card() {
        let text = write_collection_csv(&[opt()]);
        let row = &parse_collection_csv(&text).rows[0];
        // O id basta: não vai à rede.
        assert_eq!(row.entry(), None);
        let place = Some(LocationId("caixa".to_owned()));
        let line = row.card(None, place.clone());
        assert_eq!(line.printing_id.as_deref(), Some(ID));
        assert_eq!((line.card.quantity, line.card.location), (3, place));
        assert_eq!(line.card.condition, CardCondition::HeavilyPlayed);
        assert!(line.card.proxy && line.card.printing.is_none());

        let row = &parse_collection_csv("Name,Set,Number,Scryfall ID\nOptar,DMR,60,x").rows[0];
        let entry = row.entry().unwrap();
        assert_eq!(entry.set_code.as_deref(), Some("DMR"));
        assert_eq!(entry.collector_number.as_deref(), Some("60"));
        let found = Box::new(NewDeckCard {
            name: "Opt".to_owned(),
            zone: CardZone::Main,
            quantity: 1,
            finish: CardFinish::Nonfoil,
            proxy: false,
            printing: opt().printing.map(NewPrinting::Asked),
        });
        let line = row.card(Some(&Resolution::Found(found.clone())), None);
        assert_eq!((&*line.card.name, line.printing_id), ("Opt", None));
        assert_eq!(line.card.printing, opt().printing);
        // Outra edição não entra calada, e a que não se achou não se perde.
        for other in [
            Resolution::OtherEdition(found),
            Resolution::NotFound,
            Resolution::Unreached(SearchError::Offline),
        ] {
            let line = row.card(Some(&other), None);
            assert_eq!((&*line.card.name, line.card.printing), ("Optar", None));
        }
    }
}
