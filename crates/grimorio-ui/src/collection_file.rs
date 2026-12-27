//! O arquivo de coleção que se quer importar: lê-lo, e dizer o que há nele e o que nele não se
//! leu. Nada daqui fala com o banco nem com a internet.

use grimorio_core::csv::{
    CsvError, ParsedCollection, Skipped, SkippedLine, UnknownCondition, csv_text,
    parse_collection_csv,
};
use js_sys::Uint8Array;
use leptos::web_sys;
use wasm_bindgen_futures::JsFuture;

use crate::backup_text::count;

/// Em bytes. Quinhentas mil linhas, o que o leitor aceita, com cem letras cada.
const MOST_BYTES: f64 = 50.0 * 1024.0 * 1024.0;

/// Quanto se mostra de uma linha. Com uma aspa sem par, ela vai até o fim do arquivo.
const LONGEST: usize = 200;

const EMPTY: &str = "Este arquivo está vazio. Se ele está na nuvem ou numa mensagem, baixe-o antes e escolha de novo.";
const TOO_BIG: &str = "Este arquivo passa de 50 MB, grande demais para uma coleção. Escolha outro.";
const UNREADABLE: &str = "Não consegui ler este arquivo. Se ele está na nuvem ou numa mensagem, baixe-o antes e escolha de novo.";
const NOT_CSV: &str =
    "Este arquivo não é um CSV. Se é uma planilha, salve-a como CSV e escolha o arquivo novo.";
const NO_NAMES: &str = "Este arquivo não tem uma coluna com o nome das cartas, como \"Name\" ou \"Carta\". Escolha um CSV de coleção.";
const TOO_MANY_LINES: &str =
    "Este arquivo tem mais de 500 mil linhas, demais para uma coleção. Escolha outro.";
const NO_LINES: &str =
    "Este arquivo só tem os títulos das colunas, e nenhuma carta. Escolha outro.";

/// O que se leu de um arquivo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CsvFile {
    pub(crate) parsed: ParsedCollection,
    /// As linhas com letra que não se leu.
    damaged: Vec<usize>,
}

/// O que a pessoa precisa saber de parte das linhas.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Notice {
    pub(crate) title: String,
    /// Todas. Quem mostra é que as divide.
    pub(crate) lines: Vec<String>,
}

/// Lê o arquivo escolhido. O erro é a frase que a tela mostra.
pub(crate) async fn read_file(file: &web_sys::File) -> Result<CsvFile, &'static str> {
    // O que só existe na nuvem também chega com tamanho zero.
    if file.size() < 1.0 {
        return Err(EMPTY);
    }
    if file.size() > MOST_BYTES {
        return Err(TOO_BIG);
    }
    let bytes = JsFuture::from(file.array_buffer()).await;
    let bytes = bytes.map_err(|_| UNREADABLE)?;
    read(&Uint8Array::new(&bytes).to_vec())
}

fn read(bytes: &[u8]) -> Result<CsvFile, &'static str> {
    if bytes.is_empty() {
        return Err(EMPTY);
    }
    if !is_text(bytes) {
        return Err(NOT_CSV);
    }
    let text = csv_text(bytes);
    let parsed = parse_collection_csv(&text.text).map_err(|error| match error {
        CsvError::TooManyLines => TOO_MANY_LINES,
        CsvError::NoNames => NO_NAMES,
    })?;
    if parsed.rows.is_empty() && parsed.skipped.is_empty() {
        return Err(NO_LINES);
    }
    Ok(CsvFile {
        parsed,
        damaged: text.damaged,
    })
}

/// Planilha, foto e arquivo compactado têm o byte zero, que texto só tem em UTF-16.
fn is_text(bytes: &[u8]) -> bool {
    let is_wide = bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]);
    is_wide || !bytes.contains(&0)
}

impl CsvFile {
    /// Há carta a importar?
    pub(crate) fn has_cards(&self) -> bool {
        !self.parsed.rows.is_empty()
    }

    /// Quantas cartas há no arquivo.
    pub(crate) fn size(&self) -> String {
        if !self.has_cards() {
            return "Nenhuma linha deste arquivo tem uma carta que se possa importar.".to_owned();
        }
        let (mut cards, mut proxies) = (0, 0);
        for row in &self.parsed.rows {
            *(if row.proxy { &mut proxies } else { &mut cards }) += u64::from(row.quantity);
        }
        let mut parts = Vec::new();
        if cards > 0 {
            parts.push(count(cards, "carta", "cartas"));
        }
        if proxies > 0 {
            parts.push(count(proxies, "proxy", "proxies"));
        }
        let lines = count(self.parsed.rows.len() as u64, "linha", "linhas");
        format!("O arquivo tem {}, em {lines}.", parts.join(" e "))
    }

    /// O que se diz antes de gravar, o que mais custa primeiro.
    pub(crate) fn notices(&self) -> Vec<Notice> {
        let ParsedCollection {
            rows,
            unknown_conditions,
            skipped,
            unused_columns,
            has_quantity,
        } = &self.parsed;
        let (titles, skipped): (Vec<_>, Vec<_>) =
            skipped.iter().partition(|line| line.why == Skipped::Title);
        let condition = |UnknownCondition { row, text }: &UnknownCondition| {
            let name = rows.get(*row).map_or("", |row| &row.name);
            format!("{}: \"{}\"", short(name), short(text))
        };
        let mut notices = Vec::new();
        let mut add = |title: String, lines: Vec<String>| {
            if !lines.is_empty() {
                notices.push(Notice { title, lines });
            }
        };
        let many = |lines: usize, one: &str, many: &str| count(lines as u64, one, many);
        add(
            many(skipped.len(), "linha não entra", "linhas não entram"),
            skipped.into_iter().map(skipped_line).collect(),
        );
        add(
            many(
                self.damaged.len(),
                "linha tem letra estragada: confira o nome",
                "linhas têm letra estragada: confira os nomes",
            ),
            self.damaged
                .iter()
                .map(|at| format!("Linha {at}"))
                .collect(),
        );
        add(
            many(
                unknown_conditions.len(),
                "carta entra como NM: não reconheci a condição",
                "cartas entram como NM: não reconheci a condição",
            ),
            unknown_conditions.iter().map(condition).collect(),
        );
        if !has_quantity {
            add(
                "O arquivo não diz a quantidade".to_owned(),
                vec!["Cada linha entra como uma cópia.".to_owned()],
            );
        }
        add(
            many(
                unused_columns.len(),
                "coluna não foi lida",
                "colunas não foram lidas",
            ),
            unused_columns.iter().map(|title| short(title)).collect(),
        );
        add(
            many(
                titles.len(),
                "linha é título de uma parte da lista, e não carta",
                "linhas são títulos de partes da lista, e não cartas",
            ),
            titles.into_iter().map(line_text).collect(),
        );
        notices
    }
}

fn skipped_line(line: &SkippedLine) -> String {
    let why = match line.why {
        Skipped::Short => "está cortada",
        Skipped::Quantity => "a quantidade não é um número de cópias",
        Skipped::NoName => "não tem o nome da carta",
        Skipped::Title => "é um título",
    };
    format!("{} ({why})", line_text(line))
}

fn line_text(SkippedLine { line, text, .. }: &SkippedLine) -> String {
    format!("Linha {line}: {}", short(text))
}

fn short(text: &str) -> String {
    match text.char_indices().nth(LONGEST) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::{EMPTY, LONGEST, NO_LINES, NO_NAMES, NOT_CSV, Notice, read};

    fn notices(text: &str) -> Vec<Notice> {
        read(text.as_bytes()).unwrap().notices()
    }

    #[test]
    fn a_file_that_is_not_a_collection_says_what_it_is() {
        let why = |bytes: &[u8]| read(bytes).unwrap_err();
        assert_eq!(why(b""), EMPTY);
        assert_eq!(why(b"PK\x03\x04\x14\0\x06\0"), NOT_CSV);
        assert_eq!(why(b"Data,Valor\n1,2"), NO_NAMES);
        assert_eq!(why(b"Name,Quantity\n"), NO_LINES);
        // A planilha grava em UTF-16, que tem o byte zero e é texto.
        let wide = "\u{feff}Name\nOpt".encode_utf16();
        let wide: Vec<u8> = wide.flat_map(u16::to_le_bytes).collect();
        assert!(read(&wide).unwrap().has_cards());
    }

    #[test]
    fn the_size_keeps_proxies_apart() {
        let size = |text: &str| read(text.as_bytes()).unwrap().size();
        assert_eq!(
            size("Name,Quantity,Proxy\nOpt,1200,\nShock,1,1"),
            "O arquivo tem 1.200 cartas e 1 proxy, em 2 linhas."
        );
        assert_eq!(
            size("Name,Quantity,Proxy\nOpt,2,1"),
            "O arquivo tem 2 proxies, em 1 linha."
        );
        // Só linhas que não entram: não há o que importar, e se diz por quê.
        let none = read(b"Name,Quantity\nOpt,muitas").unwrap();
        assert!(!none.has_cards());
        assert!(none.size().starts_with("Nenhuma linha"));
        assert_eq!(none.notices().len(), 1);
    }

    #[test]
    fn everything_that_was_not_read_is_told() {
        let told = notices(
            "Name,Quantity,Condition,Location\nOpt,2,Good,Caixa\n,1,NM,\nShock,x,NM,\nBolt",
        );
        let told: Vec<_> = told
            .iter()
            .map(|Notice { title, lines }| (title.as_str(), lines.join("|")))
            .collect();
        assert_eq!(
            told,
            [
                (
                    "3 linhas não entram",
                    "Linha 3: ,1,NM, (não tem o nome da carta)|Linha 4: Shock,x,NM, (a quantidade não é um número de cópias)|Linha 5: Bolt (está cortada)".to_owned()
                ),
                (
                    "1 carta entra como NM: não reconheci a condição",
                    "Opt: \"Good\"".to_owned()
                ),
                ("1 coluna não foi lida", "Location".to_owned()),
            ]
        );
        assert_eq!(notices("Name,Quantity\nOpt,1"), []);
        assert_eq!(
            notices("Name\nOpt")[0].title,
            "O arquivo não diz a quantidade"
        );
    }

    #[test]
    fn titles_are_not_lost_cards() {
        let told = notices("Quantidade,Carta,Edição\n1,Opt,DMR\n,Sideboard,");
        assert_eq!(told.len(), 1);
        assert_eq!(
            told[0].title,
            "1 linha é título de uma parte da lista, e não carta"
        );
    }

    #[test]
    fn damaged_letters_and_endless_lines() {
        let told = read(b"\xef\xbb\xbfName,Quantity\nLim-D\xfbl,1\nOpt,1").unwrap();
        assert_eq!(told.notices()[0].lines, ["Linha 2"]);
        // Uma aspa sem par leva o resto do arquivo na mesma linha.
        let endless = format!("Quantity,Name\n\"{}", "é".repeat(5_000));
        let line = &notices(&endless)[0].lines[0];
        assert!(line.contains('…') && line.chars().count() < LONGEST + 50);
    }
}
