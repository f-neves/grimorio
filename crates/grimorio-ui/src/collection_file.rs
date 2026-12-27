//! O arquivo de coleção que se quer importar: lê-lo, e dizer o que há nele e o que nele não se
//! leu, também depois de procurar as edições. Nada daqui fala com o banco nem com a internet.

use grimorio_core::{
    csv::{
        CsvCards, CsvError, CsvLeft, CsvRow, CsvVersion, ParsedCollection, Skipped, SkippedLine,
        UnknownCondition, UnknownFinish, UnknownProxy, csv_text, parse_collection_csv,
    },
    search::SearchError,
};
use js_sys::{Reflect, Uint8Array};
use leptos::{
    wasm_bindgen::{JsCast, JsValue},
    web_sys::{self, ReadableStreamDefaultReader},
};
use wasm_bindgen_futures::JsFuture;

use crate::{backup_text::count, list_check::edition};

/// Em bytes. Quinhentas mil linhas, o que o leitor aceita, com cem letras cada.
const MOST_BYTES: usize = 50 * 1024 * 1024;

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

/// Começa a ler o arquivo escolhido. Quem desiste dele chama `cancel` no leitor, que larga a nuvem.
///
/// Não pergunta o tamanho, a data nem corta o arquivo: no Android, `size`, `lastModified` e `slice`
/// esperam quem o guarda com a página parada, e uma nuvem que não responde a prenderia.
pub(crate) fn open_file(file: &web_sys::File) -> ReadableStreamDefaultReader {
    file.stream().get_reader().unchecked_into()
}

/// Lê até o fim, enquanto o arquivo ainda se quer. O erro é a frase que a tela mostra.
pub(crate) async fn read_file(
    reader: &ReadableStreamDefaultReader,
    is_wanted: impl Fn() -> bool,
) -> Result<CsvFile, &'static str> {
    let mut bytes = Vec::new();
    // O que falha no meio é erro, e não um arquivo mais curto.
    while let Some(part) = next_part(reader).await.map_err(|_| UNREADABLE)? {
        bytes.extend(part.to_vec());
        if bytes.len() > MOST_BYTES {
            // Ninguém espera pela resposta: o que falta não se lê mais.
            let _ = reader.cancel();
            return Err(TOO_BIG);
        }
    }
    // O leitor cancelado também chega ao fim, com o que já tinha lido.
    if !is_wanted() {
        return Err(UNREADABLE);
    }
    read(&bytes)
}

/// O pedaço seguinte, sem parar a página à espera dele. `None` no fim do arquivo.
pub(crate) async fn next_part(
    reader: &ReadableStreamDefaultReader,
) -> Result<Option<Uint8Array>, JsValue> {
    let part = JsFuture::from(reader.read()).await?;
    if Reflect::get(&part, &"done".into())?.is_truthy() {
        return Ok(None);
    }
    Reflect::get(&part, &"value".into())?.dyn_into().map(Some)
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
        let lines = count(self.parsed.rows.len() as u64, "linha", "linhas");
        format!("O arquivo tem {}, em {lines}.", amount(cards, proxies))
    }

    /// As linhas que não entram, com o motivo. Os títulos não contam: não são cartas.
    pub(crate) fn refused(&self) -> Vec<String> {
        let lines = self.parsed.skipped.iter();
        let lines = lines.filter(|line| line.why != Skipped::Title);
        lines.map(skipped_line).collect()
    }

    /// O que se diz antes de gravar, o que mais custa primeiro.
    pub(crate) fn notices(&self) -> Vec<Notice> {
        let ParsedCollection {
            rows,
            unknown_conditions,
            unknown_finishes,
            unknown_proxies,
            skipped,
            unused_columns,
            has_quantity,
            is_old_list,
        } = &self.parsed;
        let titles = skipped.iter().filter(|line| line.why == Skipped::Title);
        let titles: Vec<_> = titles.map(line_text).collect();
        // A carta e o que veio na célula que não se reconheceu.
        let cell = |row: usize, text: &str| {
            let name = rows.get(row).map_or("", |row| &row.name);
            format!("{}: \"{}\"", short(name), short(text))
        };
        let conditions = unknown_conditions.iter();
        let conditions = conditions.map(|UnknownCondition { row, text }| cell(*row, text));
        let finishes = unknown_finishes.iter();
        let finishes = finishes.map(|UnknownFinish { row, text }| cell(*row, text));
        let proxies = unknown_proxies.iter();
        let proxies = proxies.map(|UnknownProxy { row, text }| cell(*row, text));
        let mut notices = Vec::new();
        let mut add = |title: String, lines: Vec<String>| {
            if !lines.is_empty() {
                notices.push(Notice { title, lines });
            }
        };
        if *is_old_list {
            add(
                "É a lista do Grimório antigo".to_owned(),
                vec!["Ela não diz proxy, condição nem local: as cartas entram como reais e NM, no local que você escolher.".to_owned()],
            );
        }
        let refused = self.refused();
        add(
            many(refused.len(), "linha não entra", "linhas não entram"),
            refused,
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
                unknown_proxies.len(),
                "carta entra como real: não reconheci o que diz a coluna de proxy",
                "cartas entram como reais: não reconheci o que diz a coluna de proxy",
            ),
            proxies.collect(),
        );
        add(
            many(
                unknown_conditions.len(),
                "carta entra como NM: não reconheci a condição",
                "cartas entram como NM: não reconheci a condição",
            ),
            conditions.collect(),
        );
        add(
            many(
                unknown_finishes.len(),
                "carta entra como comum: não reconheci o acabamento",
                "cartas entram como comuns: não reconheci o acabamento",
            ),
            finishes.collect(),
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
            titles,
        );
        notices
    }
}

fn many(lines: usize, one: &str, many: &str) -> String {
    count(lines as u64, one, many)
}

/// "400 cartas e 2 proxies".
pub(crate) fn amount(cards: u64, proxies: u64) -> String {
    let mut parts = Vec::new();
    if cards > 0 || proxies == 0 {
        parts.push(count(cards, "carta", "cartas"));
    }
    if proxies > 0 {
        parts.push(count(proxies, "proxy", "proxies"));
    }
    parts.join(" e ")
}

/// O que não se resolveu da edição das cartas que entram. `rows` são as linhas perguntadas.
pub(crate) fn unsolved(rows: &[CsvRow], cards: &CsvCards) -> Vec<Notice> {
    let CsvCards {
        lost_editions,
        versions,
        ..
    } = cards;
    let bare = rows.iter().filter(|row| !row.has_edition()).count();
    let mut notices = Vec::new();
    if !lost_editions.is_empty() {
        notices.push(Notice {
            title: many(
                lost_editions.len(),
                "linha sem edição: não achei a que o arquivo diz",
                "linhas sem edição: não achei a que o arquivo diz",
            ),
            lines: lost_editions.iter().map(lost_line).collect(),
        });
    }
    if !versions.is_empty() {
        notices.push(Notice {
            title: many(
                versions.len(),
                "linha sem edição: falta conferir a versão",
                "linhas sem edição: falta conferir a versão",
            ),
            lines: versions.iter().map(version_line).collect(),
        });
    }
    if bare > 0 {
        notices.push(Notice {
            title: many(bare, "linha sem edição", "linhas sem edição"),
            lines: vec!["O arquivo só diz o nome da carta.".to_owned()],
        });
    }
    notices.extend(unchecked(cards));
    notices
}

/// As que têm edição, e o que dela não se conferiu.
pub(crate) fn unchecked(cards: &CsvCards) -> Vec<Notice> {
    let CsvCards {
        unchecked_sets,
        unchecked_names,
        ..
    } = cards;
    let mut notices = Vec::new();
    if *unchecked_sets > 0 {
        notices.push(Notice {
            title: many(
                *unchecked_sets as usize,
                "linha vale só pelo id",
                "linhas valem só pelo id",
            ),
            lines: vec![
                "O arquivo só traz o nome da coleção, que não dá para conferir.".to_owned(),
            ],
        });
    }
    if *unchecked_names > 0 {
        notices.push(Notice {
            title: many(
                *unchecked_names as usize,
                "linha com um nome que não deu para conferir",
                "linhas com nomes que não deu para conferir",
            ),
            lines: vec![
                "O nome está em outro idioma. Vale a carta que o id do arquivo indica.".to_owned(),
            ],
        });
    }
    notices
}

/// O que o arquivo diz de uma linha que entrou sem edição.
pub(crate) fn loose_line(row: &CsvRow, version: Option<&CsvVersion>) -> String {
    match version {
        Some(version) => version_line(version),
        None if row.has_edition() => lost_line(row),
        None => short(&row.name),
    }
}

/// As linhas de que não se soube a edição, e que ficam de fora.
pub(crate) fn left_lines(left: &[CsvLeft]) -> Vec<String> {
    let line = |CsvLeft { row, error }: &CsvLeft| {
        let why = match error {
            None | Some(SearchError::Offline) => "sem internet",
            Some(SearchError::Busy) => "o Scryfall pediu para esperar",
            Some(SearchError::Failed(_)) => "o Scryfall não aceitou o pedido",
        };
        format!("{} ({why})", row_line(row))
    };
    left.iter().map(line).collect()
}

/// A carta e a edição, como o arquivo as escreve.
fn row_line(row: &CsvRow) -> String {
    let code = row.set_code.as_ref().map(|code| code.to_uppercase());
    let set = code.as_ref().or(row.set_name.as_ref());
    let cells = [set, row.collector_number.as_ref(), row.language.as_ref()];
    let cells: Vec<_> = cells
        .into_iter()
        .flatten()
        .map(|cell| short(cell))
        .collect();
    let name = short(&row.name);
    if cells.is_empty() {
        name
    } else {
        format!("{name}: {}", cells.join(" "))
    }
}

/// A que só tem o nome e o id não tem mais nada a mostrar.
fn lost_line(row: &CsvRow) -> String {
    let line = row_line(row);
    if row.set_code.is_some() || row.set_name.is_some() || row.collector_number.is_some() {
        line
    } else {
        format!("{line}. O Scryfall não conhece o id do arquivo")
    }
}

fn version_line(CsvVersion { row, by_id, .. }: &CsvVersion) -> String {
    let line = row_line(row);
    match by_id {
        Some(card) => format!(
            "{line}. O id do arquivo é de outra: {}, {}",
            short(&card.name),
            edition(&card.printing)
        ),
        None => format!("{line}. Há mais de uma nesta coleção"),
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
    use grimorio_core::csv::{CsvFound, csv_cards};
    use grimorio_core::search::SearchError;

    use super::{EMPTY, LONGEST, NO_LINES, NO_NAMES, NOT_CSV, Notice, left_lines, read, unsolved};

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
    fn the_old_list_says_what_it_lacks() {
        let told = notices("Quantidade,Carta,Edição,Número,Acabamento\n1,Opt,DMR,60,");
        assert_eq!(told.len(), 1);
        assert!(told[0].lines[0].contains("não diz proxy, condição nem local"));
    }

    #[test]
    fn each_line_without_an_edition_says_why() {
        let file = read(
            b"Name,Quantity,Edition,Collector Number,Language\nOpt,1,dmr,60,pt\nShock,1,,,\nBolt,1,m10,,\nIlha,1,xln,,\nPonder,1,m12,,",
        )
        .unwrap();
        let rows = file.parsed.rows;
        let answers = [
            CsvFound::Lost,
            CsvFound::NoEdition,
            CsvFound::Versions(None),
            CsvFound::Unreached(SearchError::Offline),
        ];
        let cards = csv_cards(&rows, &answers, None);
        let told = unsolved(&rows, &cards);
        let told: Vec<_> = told.iter().map(|one| one.lines.join("|")).collect();
        assert_eq!(
            told,
            [
                "Opt: DMR 60 pt",
                "Bolt: M10. Há mais de uma nesta coleção",
                "O arquivo só diz o nome da carta.",
            ]
        );
        // A que nem se perguntou também fica de fora.
        assert_eq!(
            left_lines(&cards.left),
            ["Ilha: XLN (sem internet)", "Ponder: M12 (sem internet)"]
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
