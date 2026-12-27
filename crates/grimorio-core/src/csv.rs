//! O CSV de coleção: a leitura do que outros programas exportam (`ManaBox`,
//! Moxfield, Helvault, o Grimório antigo) e a escrita, no formato do Grimório antigo.

use std::borrow::Cow;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::collection::{CollectionCard, CsvCard, LocationId, NewCollectionCard};
use crate::import::{MOST_ROWS, scryfall_id};
use crate::search::{FoundCard, Progress, Search, SearchError};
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

    /// Lê o acabamento como outros programas o escrevem, sem contar caixa, acento, espaço nem
    /// hífen. `None` quando não se reconhece.
    fn from_text(text: &str) -> Option<Self> {
        let key = fold_accents(text).replace(|c| is_space(c) || matches!(c, '-' | '_'), "");
        match &*key {
            "normal" | "nonfoil" | "regular" | "false" | "no" | "nao" | "0" => Some(Self::Nonfoil),
            "foil" | "true" | "yes" | "sim" | "1" => Some(Self::Foil),
            "etched" | "foiletched" | "etchedfoil" => Some(Self::Etched),
            _ => None,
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
    /// O que está na coluna da coleção, quando ela traz nomes e não siglas: serve para mostrar, e
    /// não para achar a impressão.
    pub set_name: Option<String>,
    pub collector_number: Option<String>,
    pub finish: CardFinish,
    pub quantity: u32,
    pub condition: CardCondition,
    pub scryfall_id: Option<String>,
    /// Como está no arquivo.
    pub language: Option<String>,
    pub proxy: bool,
}

/// O idioma que o arquivo diz de uma carta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CsvLanguage {
    /// Não diz.
    Unsaid,
    /// O código do Scryfall.
    Known(&'static str),
    /// Diz um que não se reconhece.
    Unknown,
}

/// Os idiomas em que há carta: o código do Scryfall e como os programas os escrevem, sem
/// acento, espaço nem pontuação.
const LANGUAGES: [(&str, &[&str]); 17] = [
    ("en", &["english", "ingles", "enus"]),
    (
        "pt",
        &[
            "portuguese",
            "portugues",
            "ptbr",
            "portuguesbrasil",
            "portuguesebrazil",
            "brazilianportuguese",
        ],
    ),
    ("es", &["spanish", "espanol", "espanhol", "sp"]),
    ("fr", &["french", "francais", "frances"]),
    ("de", &["german", "deutsch", "alemao"]),
    ("it", &["italian", "italiano"]),
    ("ja", &["japanese", "japones", "jp"]),
    ("ko", &["korean", "coreano", "kr"]),
    ("ru", &["russian", "russo"]),
    (
        "zhs",
        &[
            "simplifiedchinese",
            "chinesesimplified",
            "schinese",
            "zhcn",
            "zhhans",
            "cs",
        ],
    ),
    (
        "zht",
        &[
            "traditionalchinese",
            "chinesetraditional",
            "tchinese",
            "zhtw",
            "zhhant",
            "ct",
        ],
    ),
    ("he", &["hebrew"]),
    ("la", &["latin"]),
    ("grc", &["ancientgreek"]),
    ("ar", &["arabic"]),
    ("sa", &["sanskrit"]),
    ("ph", &["phyrexian"]),
];

impl CsvRow {
    pub fn language(&self) -> CsvLanguage {
        let Some(text) = &self.language else {
            return CsvLanguage::Unsaid;
        };
        let key = condition_key(text);
        let mut all = LANGUAGES.iter();
        let found = all.find(|(code, names)| *code == key || names.contains(&&*key));
        found.map_or(CsvLanguage::Unknown, |(code, _)| CsvLanguage::Known(code))
    }

    /// O id da impressão, se é um que o Scryfall aceita.
    pub fn printing_id(&self) -> Option<String> {
        let id = self.scryfall_id.as_deref();
        id.and_then(scryfall_id)
    }

    /// O arquivo diz que carta física é, e não só o nome dela? O inglês sozinho não diz: há
    /// programa que o põe em todas.
    pub fn has_edition(&self) -> bool {
        let cells = [
            &self.set_code,
            &self.set_name,
            &self.collector_number,
            &self.scryfall_id,
        ];
        let is_foreign = !matches!(
            self.language(),
            CsvLanguage::Unsaid | CsvLanguage::Known("en")
        );
        is_foreign || cells.into_iter().any(Option::is_some)
    }

    /// A linha como está no arquivo, sem conferir: com o id, se há um, ou só com o nome,
    /// pendente de edição. É o que o usuário pode escolher para as de [`CsvCards::left`].
    pub fn unchecked(&self, location: Option<LocationId>) -> CsvCard {
        CsvCard {
            printing_id: self.printing_id(),
            ..self.with(None, location)
        }
    }

    fn with(&self, found: Option<&FoundCard>, location: Option<LocationId>) -> CsvCard {
        CsvCard {
            card: NewCollectionCard {
                name: found.map_or(&self.name, |found| &found.name).clone(),
                location,
                quantity: self.quantity,
                finish: self.finish,
                condition: self.condition,
                proxy: self.proxy,
                for_trade: false,
                printing: found.map(|found| found.printing.clone()),
            },
            printing_id: None,
        }
    }
}

/// Tem forma de sigla de coleção do Scryfall?
pub fn is_set_code(text: &str) -> bool {
    (2..=8).contains(&text.len()) && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// O que se soube da edição de uma linha.
#[derive(Debug, Clone, PartialEq)]
pub enum CsvFound {
    /// É a impressão que o arquivo diz.
    Card(Box<FoundCard>),
    /// Vale o id, que é de uma impressão só dos jogos digitais: a ficha vem depois.
    Id,
    /// Vale o id, e o nome ficou sem conferir: é outro que os da impressão, num idioma que não é
    /// o inglês, e não há índice de nomes que o diga. Sem a carta, a ficha vem depois.
    OtherName(Option<Box<FoundCard>>),
    /// O arquivo só diz o nome.
    NoEdition,
    /// Nenhuma impressão é a que o arquivo diz.
    Lost,
    /// O usuário escolhe: a carta saiu mais de uma vez naquela coleção, e o arquivo não diz o
    /// número; ou o id do arquivo é desta impressão, que não é a que ele escreve, e a escrita
    /// não se achou.
    Versions(Option<Box<FoundCard>>),
    Unreached(SearchError),
}

/// A busca das edições de um CSV.
pub trait CsvSearch {
    /// Uma resposta para cada linha, na mesma ordem. As que só têm nome não vão à
    /// rede. O que o arquivo escreve vale mais que o id dele. A rede que cai no meio não perde o que já foi achado.
    ///
    /// `progress` é chamado no começo, com o que já se sabe, e a cada lote.
    fn resolve_csv(
        &self,
        rows: Vec<CsvRow>,
        progress: Box<dyn Fn(Progress)>,
    ) -> Search<Vec<CsvFound>>;
}

/// O arquivo pronto para gravar. A edição diz que carta física a pessoa tem: nenhuma é
/// inventada, e nenhuma se perde calada.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CsvCards {
    /// O que vai a `CollectionImport::import_csv`.
    pub cards: Vec<CsvCard>,
    /// Estão em `cards`, pendentes: a edição que o arquivo diz não se achou. A tela mostra a
    /// lista, com coleção, número e idioma de cada uma.
    pub lost_editions: Vec<CsvRow>,
    /// Também pendentes em `cards`: o usuário confere a versão.
    pub versions: Vec<CsvVersion>,
    /// Ficaram de fora, porque não se soube a resposta. A tela oferece tentar de novo só estas.
    pub left: Vec<CsvLeft>,
    /// Quantas entraram pelo id sem que nada escrito o confirme: o arquivo só traz o nome da
    /// coleção, que não se confere. A tela diz.
    pub unchecked_sets: u32,
    /// Quantas entraram pelo id com um nome que não se pôde conferir: ver
    /// [`CsvFound::OtherName`]. A tela diz.
    pub unchecked_names: u32,
}

/// Uma linha de que o usuário confere a versão.
#[derive(Debug, Clone, PartialEq)]
pub struct CsvVersion {
    /// A posição em [`CsvCards::cards`].
    pub card: usize,
    /// Com a edição escrita no arquivo.
    pub row: CsvRow,
    /// A impressão do id do arquivo, quando é outra.
    pub by_id: Option<FoundCard>,
}

/// Uma linha sem resposta do Scryfall.
#[derive(Debug, Clone, PartialEq)]
pub struct CsvLeft {
    pub row: CsvRow,
    /// `None` se ela nem foi perguntada.
    pub error: Option<SearchError>,
}

/// Junta as linhas às respostas de [`CsvSearch::resolve_csv`], na mesma ordem.
pub fn csv_cards(rows: &[CsvRow], answers: &[CsvFound], location: Option<&LocationId>) -> CsvCards {
    let mut all = CsvCards::default();
    let answers = answers.iter().map(Some).chain(std::iter::repeat(None));
    for (row, answer) in rows.iter().zip(answers) {
        let error = match answer {
            Some(CsvFound::Unreached(error)) => Some(error.clone()),
            None => None,
            Some(answer) => {
                let location = location.cloned();
                let is_unchecked = row.set_name.is_some()
                    && row.collector_number.is_none()
                    && row.language() == CsvLanguage::Unsaid
                    && matches!(
                        answer,
                        CsvFound::Card(_) | CsvFound::Id | CsvFound::OtherName(_)
                    );
                all.unchecked_sets += u32::from(is_unchecked);
                all.unchecked_names += u32::from(matches!(answer, CsvFound::OtherName(_)));
                all.cards.push(match answer {
                    CsvFound::Card(found) | CsvFound::OtherName(Some(found)) => {
                        row.with(Some(&**found), location)
                    }
                    CsvFound::Id | CsvFound::OtherName(None) => row.unchecked(location),
                    _ => row.with(None, location),
                });
                match answer {
                    CsvFound::Lost => all.lost_editions.push(row.clone()),
                    CsvFound::Versions(by_id) => all.versions.push(CsvVersion {
                        card: all.cards.len() - 1,
                        row: row.clone(),
                        by_id: by_id.as_deref().cloned(),
                    }),
                    _ => {}
                }
                continue;
            }
        };
        let row = row.clone();
        all.left.push(CsvLeft { row, error });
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

/// Acabamento que não se reconheceu. A carta entra como comum, e a tela deve mostrar o aviso.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownFinish {
    /// Posição da carta em [`ParsedCollection::rows`].
    pub row: usize,
    /// O que veio na célula.
    pub text: String,
}

/// Célula de proxy que não se reconheceu. A carta entra como real, e a tela deve mostrar o aviso.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownProxy {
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
    /// Acaba antes do nome ou da quantidade, ou o arquivo acaba no meio dela.
    Short,
    /// A quantidade não é um número de cópias.
    Quantity,
    NoName,
    /// Título de uma parte da lista ("Sideboard"), que o Grimório antigo escreve como linha
    /// sem quantidade: não é carta.
    Title,
}

/// Por que não se lê nada do arquivo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CsvError {
    /// Linhas demais para ser uma coleção: mais que [`MOST_ROWS`].
    TooManyLines,
    /// Nenhuma coluna diz o nome da carta: não é um CSV de coleção, ou é de um programa que
    /// não se conhece.
    NoNames,
}

impl fmt::Display for CsvError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::TooManyLines => "o arquivo tem mais de 500 mil linhas",
            Self::NoNames => "o arquivo não tem uma coluna com o nome das cartas",
        })
    }
}

impl std::error::Error for CsvError {}

/// O que se leu do arquivo.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedCollection {
    pub rows: Vec<CsvRow>,
    pub unknown_conditions: Vec<UnknownCondition>,
    pub unknown_finishes: Vec<UnknownFinish>,
    pub unknown_proxies: Vec<UnknownProxy>,
    pub skipped: Vec<SkippedLine>,
    /// Os títulos das colunas que não se leram, como estão no arquivo. A tela os mostra antes de
    /// gravar: pode haver ali algo que a pessoa não quer perder.
    pub unused_columns: Vec<String>,
    /// Há coluna de quantidade. Sem ela, cada linha é uma cópia, e a tela diz isso.
    pub has_quantity: bool,
    /// É a lista que o Grimório antigo salva, pelo cabeçalho inteiro e na ordem dele. Garante que
    /// o arquivo não tem coluna de proxy, de condição nem de local.
    pub is_old_list: bool,
}

/// O texto de um arquivo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CsvText<'a> {
    pub text: Cow<'a, str>,
    /// As linhas, a partir de 1, com byte que não é da codificação do arquivo. No lugar dele
    /// fica `\u{fffd}`, e a tela avisa.
    pub damaged: Vec<usize>,
}

/// Lê os bytes de um arquivo: UTF-8, UTF-16 com a marca ou, se não é nenhum, Windows-1252, em
/// que o Excel grava o CSV no Windows em português. É UTF-8 com defeito, e não outra
/// codificação, o que tem a marca dele ou pelo menos tantos acentos em UTF-8 quantos bytes ruins.
pub fn csv_text(bytes: &[u8]) -> CsvText<'_> {
    let is_marked = bytes.starts_with(&[0xef, 0xbb, 0xbf]);
    let text = match bytes {
        [0xff, 0xfe, rest @ ..] => Cow::Owned(utf16(rest, u16::from_le_bytes)),
        [0xfe, 0xff, rest @ ..] => Cow::Owned(utf16(rest, u16::from_be_bytes)),
        _ => match String::from_utf8_lossy(bytes) {
            Cow::Owned(_) if !is_marked && !is_mostly_utf8(bytes) => {
                Cow::Owned(windows_1252(bytes))
            }
            text => text,
        },
    };
    let lines = (1..).zip(text.split('\n'));
    let damaged = lines.filter(|(_, line)| line.contains('\u{fffd}'));
    CsvText {
        damaged: damaged.map(|(at, _)| at).collect(),
        text,
    }
}

/// Em Windows-1252, dois ou três símbolos seguidos que formem uma letra em UTF-8 são raros.
fn is_mostly_utf8(bytes: &[u8]) -> bool {
    let (mut accents, mut bad) = (0_usize, 0_usize);
    for chunk in bytes.utf8_chunks() {
        accents += chunk.valid().chars().filter(|c| !c.is_ascii()).count();
        bad += usize::from(!chunk.invalid().is_empty());
    }
    accents >= bad
}

fn utf16(bytes: &[u8], read: fn([u8; 2]) -> u16) -> String {
    let (pairs, odd) = bytes.as_chunks::<2>();
    let letters = char::decode_utf16(pairs.iter().map(|pair| read(*pair)));
    let letters = letters.map(|letter| letter.unwrap_or(char::REPLACEMENT_CHARACTER));
    let cut = odd.iter().map(|_| char::REPLACEMENT_CHARACTER);
    letters.chain(cut).collect()
}

fn windows_1252(bytes: &[u8]) -> String {
    /// De 0x80 a 0x9F, onde ele difere do Unicode.
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž',
        '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '\u{2014}', '˜', '™', 'š', '›', 'œ',
        '\u{9d}', 'ž', 'Ÿ',
    ];
    let letter = |byte: &u8| match byte {
        0x80..=0x9f => HIGH[usize::from(byte - 0x80)],
        _ => char::from(*byte),
    };
    bytes.iter().map(letter).collect()
}

/// Lê o CSV, separado por vírgula, ponto e vírgula ou tabulação, com as colunas
/// em qualquer ordem, em inglês ou com os títulos em português do Grimório antigo. Aceita a
/// linha `sep=;` no começo. Sem coluna de quantidade, ou com a célula vazia, é uma cópia; sem
/// acabamento, vale o que estiver junto da condição. A linha sem nome, cortada ou com
/// quantidade ilegível não entra, e vai em [`ParsedCollection::skipped`].
pub fn parse_collection_csv(text: &str) -> Result<ParsedCollection, CsvError> {
    let (text, declared) = split_separator_line(text);
    let first = if declared.is_some() { 2 } else { 1 };
    declared
        .into_iter()
        .chain([',', ';', '\t'])
        .find_map(|separator| parse_with(text, separator, first))
        .unwrap_or(Err(CsvError::NoNames))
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

/// Os cabeçalhos da lista do Grimório antigo: o de antes de ela dizer a edição, e o de depois.
const OLD_LISTS: [&[&str]; 2] = [
    &["quantidade", "carta"],
    &["quantidade", "carta", "edicao", "numero", "acabamento"],
];

/// Em que coluna está cada dado.
struct Columns {
    name: usize,
    set: Option<usize>,
    number: Option<usize>,
    finish: Option<usize>,
    quantity: Option<usize>,
    language: Option<usize>,
    condition: Option<usize>,
    id: Option<usize>,
    proxy: Option<usize>,
    count: usize,
    /// O título da coluna da coleção já diz que ela traz nomes.
    has_set_names: bool,
    /// Pode ser a lista do Grimório antigo, que tem os títulos dela entre as cartas.
    has_titles: bool,
    is_old_list: bool,
}

impl Columns {
    /// `None` sem coluna de nome.
    fn find(titles: &[String]) -> Option<Self> {
        let header = titles.iter();
        let header = header.map(|cell| fold_accents(cell).replace(is_space, ""));
        let header: Vec<String> = header.collect();
        let column = |names: &[&str]| {
            let mut names = names.iter();
            names.find_map(|name| header.iter().position(|cell| cell == name))
        };
        let quantity = [
            "quantity",
            "count",
            "qty",
            "amount",
            "quantidade",
            "qtd",
            "qtde",
        ];
        let number = [
            "collectornumber",
            "cardnumber",
            "number",
            "collector",
            "numero",
        ];
        let quantity = column(&quantity);
        let set = column(&["setcode", "set", "edition", "edicao", "setname"]);
        Some(Self {
            name: column(&["name", "cardname", "carta"])?,
            set,
            has_set_names: set.is_some_and(|at| header[at] == "setname"),
            number: column(&number),
            finish: column(&["foil", "finish", "printing", "acabamento"]),
            quantity,
            language: column(&["language", "lang", "idioma"]),
            condition: column(&["condition", "cond"]),
            id: column(&["scryfallid", "scryfall"]),
            proxy: column(&["proxy"]),
            count: header.len(),
            has_titles: quantity.is_some() && column(&["carta"]).is_some(),
            is_old_list: OLD_LISTS.iter().any(|old| header == *old),
        })
    }

    fn unused(&self, titles: &[String]) -> Vec<String> {
        let used = [
            Some(self.name),
            self.set,
            self.number,
            self.finish,
            self.quantity,
            self.language,
            self.condition,
            self.id,
            self.proxy,
        ];
        let titles = titles.iter().map(|title| trim(title)).enumerate();
        let unused = titles.filter(|(at, title)| !used.contains(&Some(*at)) && !title.is_empty());
        unused.map(|(_, title)| title.to_owned()).collect()
    }

    /// Por que a linha não entra, se não entra.
    fn refuse(&self, record: &Record<'_>) -> Option<Skipped> {
        let cells = &record.cells;
        let is_empty = |at: usize| cells.get(at).is_none_or(|cell| trim(cell).is_empty());
        // Há planilha que não grava as células vazias do fim.
        let last = self.name.max(self.quantity.unwrap_or_default());
        if cells.len() <= last || (record.is_cut && cells.len() < self.count) {
            Some(Skipped::Short)
        } else if is_empty(self.name) {
            Some(Skipped::NoName)
        } else if self.has_titles && (0..cells.len()).all(|at| at == self.name || is_empty(at)) {
            Some(Skipped::Title)
        } else {
            None
        }
    }
}

/// Passa a `set_name` o que não é sigla. Quem decide é a coluna, e não a linha: "Mirage" parece
/// sigla, e entre "Ice Age" e "Urza's Saga" é nome. Mas uma célula estragada entre muitas siglas
/// não faz delas nomes: só ela sai.
fn split_set_names(rows: &mut [CsvRow], are_names: bool) {
    let sets = rows.iter().filter_map(|row| row.set_code.as_deref());
    let (codes, others): (Vec<_>, Vec<_>) = sets.partition(|set| is_set_code(set));
    let (all, others) = (codes.len() + others.len(), others.len());
    let are_names = are_names || (others >= 2 && others * 20 > all);
    for row in rows {
        let is_name = |set: &mut String| are_names || !is_set_code(set);
        row.set_name = row.set_code.take_if(is_name);
    }
}

/// `None` quando este separador não mostra uma coluna de nome.
fn parse_with(
    text: &str,
    separator: char,
    line: usize,
) -> Option<Result<ParsedCollection, CsvError>> {
    let mut records = Records {
        text,
        separator,
        line,
    };
    let titles = records.next()?.cells;
    let columns = Columns::find(&titles)?;
    let mut parsed = ParsedCollection {
        unused_columns: columns.unused(&titles),
        has_quantity: columns.quantity.is_some(),
        is_old_list: columns.is_old_list,
        ..ParsedCollection::default()
    };
    for record in records {
        if parsed.rows.len() + parsed.skipped.len() >= MOST_ROWS as usize {
            return Some(Err(CsvError::TooManyLines));
        }
        let cell = |at: Option<usize>| {
            at.and_then(|at| record.cells.get(at))
                .map_or("", |cell| plain(trim(cell)))
        };
        let filled = |at| Some(cell(at)).filter(|c| !c.is_empty()).map(str::to_owned);
        if record.cells.iter().all(|cell| trim(cell).is_empty()) {
            continue;
        }
        let quantity = match columns.refuse(&record) {
            Some(why) => Err(why),
            None => parse_quantity(cell(columns.quantity)).ok_or(Skipped::Quantity),
        };
        let quantity = match quantity {
            Ok(quantity) => quantity,
            Err(why) => {
                let (line, text) = (record.line, trim(record.text).to_owned());
                parsed.skipped.push(SkippedLine { line, text, why });
                continue;
            }
        };
        let condition = filled(columns.condition);
        let finish = match filled(columns.finish) {
            Some(text) => CardFinish::from_text(&text).unwrap_or_else(|| {
                let row = parsed.rows.len();
                parsed.unknown_finishes.push(UnknownFinish { row, text });
                CardFinish::Nonfoil
            }),
            None => split_finish(&condition_key(cell(columns.condition))).1,
        };
        let known = condition.as_deref().map(CardCondition::from_text);
        if let (Some(text), Some(None)) = (condition, known) {
            let row = parsed.rows.len();
            parsed
                .unknown_conditions
                .push(UnknownCondition { row, text });
        }
        let proxy = is_proxy(cell(columns.proxy)).unwrap_or_else(|| {
            let (row, text) = (parsed.rows.len(), cell(columns.proxy).to_owned());
            parsed.unknown_proxies.push(UnknownProxy { row, text });
            false
        });
        parsed.rows.push(CsvRow {
            name: cell(Some(columns.name)).to_owned(),
            set_code: filled(columns.set),
            set_name: None,
            collector_number: filled(columns.number),
            finish,
            quantity,
            condition: known.flatten().unwrap_or_default(),
            scryfall_id: filled(columns.id),
            language: filled(columns.language),
            proxy,
        });
    }
    split_set_names(&mut parsed.rows, columns.has_set_names);
    Some(Ok(parsed))
}

/// A célula diz que a carta é proxy? Sem contar caixa nem acento. `None` se não se reconhece.
fn is_proxy(cell: &str) -> Option<bool> {
    match &*fold_accents(cell) {
        "1" | "true" | "yes" | "sim" | "x" | "proxy" | "verdadeiro" => Some(true),
        "" | "0" | "false" | "no" | "nao" | "falso" => Some(false),
        _ => None,
    }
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

/// O CSV da coleção, como o Grimório antigo o escreve, com o nome em inglês, e com o idioma no
/// fim: o antigo lê as colunas pelo nome e passa por ela. A marca de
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
        "Language",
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
            cell(printing.map_or("", |printing| &printing.lang)),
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
        let mut line = format!("{} {}", card.quantity, in_one_line(name));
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

/// O nome sem quebra de linha nem tabulação, que na lista colada seria outra carta.
fn in_one_line(name: &str) -> String {
    let is_break = |c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}');
    let parts = name.split(is_break).map(str::trim);
    let parts: Vec<_> = parts.filter(|part| !part.is_empty()).collect();
    parts.join(" ")
}

/// O que pode vir depois do número de cópias e de um espaço.
const COPIES: [&str; 12] = [
    "x", "copia", "copias", "copy", "copies", "carta", "cartas", "card", "cards", "un", "unidade",
    "unidades",
];

/// O número de cópias: "3", "+3", "3x", "3.0" ou "3 cópias". Vazia, é uma. `None` se não dá para
/// saber: "abc", "2.9", "1e3", "1 000", "1.000", zero, negativo ou acima do que cabe em 32 bits.
fn parse_quantity(cell: &str) -> Option<u32> {
    if cell.is_empty() {
        return Some(1);
    }
    let text = cell.strip_prefix('+').unwrap_or(cell);
    let end = text.find(|c: char| !c.is_ascii_digit());
    let (digits, rest) = text.split_at(end.unwrap_or(text.len()));
    let is_number = matches!(rest, "" | "x" | "X" | ".0" | ".00" | ",0" | ",00")
        || (rest.starts_with(is_space) && COPIES.contains(&&*fold_accents(trim(rest))));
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
    /// O arquivo acaba nela, sem quebra de linha.
    is_cut: bool,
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
                let is_cut = !text.ends_with('\n');
                return Some(Record {
                    cells,
                    line,
                    text,
                    is_cut,
                });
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
    use crate::decks::Printing;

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
                "\u{feff}Name,Set code,Collector number,Foil,Quantity,Condition,Scryfall ID,Proxy,Language",
                &format!("Opt,DMR,60,foil,3,HP,{ID},1,pt"),
                "Lim-Dûl's Vault,,,,1,,,,",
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

    #[test]
    fn what_is_exported_comes_back() {
        let finishes = [CardFinish::Nonfoil, CardFinish::Foil, CardFinish::Etched];
        let cards = finishes.map(|finish| CollectionCard { finish, ..opt() });
        for separator in [CsvSeparator::Comma, CsvSeparator::Semicolon] {
            let read = parse_collection_csv(&write_collection_csv(&cards, separator)).unwrap();
            assert_eq!((read.skipped, read.unused_columns), (vec![], vec![]));
            assert_eq!(
                (read.unknown_conditions, read.unknown_finishes),
                (vec![], vec![])
            );
            assert_eq!(read.unknown_proxies, []);
            let rows = read.rows.iter();
            assert_eq!(rows.map(|row| row.finish).collect::<Vec<_>>(), finishes);
            for row in &read.rows {
                assert_eq!((&*row.name, row.quantity, row.proxy), ("Opt", 3, true));
                assert_eq!(row.condition, CardCondition::HeavilyPlayed);
                assert_eq!(row.language(), CsvLanguage::Known("pt"));
                assert_eq!(row.printing_id().as_deref(), Some(ID));
            }
        }
    }

    /// Um nome com quebra de linha não vira outra carta na lista colada.
    #[test]
    fn a_name_is_one_line_of_text() {
        let names = [
            "Opt\n2 Island",
            "Opt\r\n2 Island",
            "Opt\t 2 Island",
            "\nOpt\u{2028}2 Island\n",
        ];
        for name in names {
            let text = write_collection_text(&[card(name), card("Cancel")]);
            assert_eq!(text, "1 Opt 2 Island\n1 Cancel", "{name:?}");
            let read = crate::deck_import::parse_deck_list(&text).entries;
            let read: Vec<_> = read
                .iter()
                .map(|card| (&*card.name, card.quantity))
                .collect();
            assert_eq!(read, [("Opt 2 Island", 1), ("Cancel", 1)]);
        }
    }

    fn rows(text: &str) -> Vec<CsvRow> {
        parse_collection_csv(text).unwrap().rows
    }

    fn place() -> LocationId {
        LocationId("caixa".to_owned())
    }

    #[test]
    fn a_found_edition_is_kept() {
        let rows = rows("Name,Set,Number,Quantity,Condition,Proxy\nOpt,DMR,60,3,HP,1");
        let found = FoundCard {
            name: "Optar".to_owned(),
            printing: opt().printing.unwrap(),
        };
        let answers = [CsvFound::Card(Box::new(found))];
        let all = csv_cards(&rows, &answers, Some(&place()));
        let CsvCard { card, printing_id } = &all.cards[0];
        assert_eq!((&*card.name, printing_id), ("Optar", &None));
        assert_eq!(card.printing, opt().printing);
        assert_eq!((card.quantity, &card.location), (3, &Some(place())));
        assert_eq!(card.condition, CardCondition::HeavilyPlayed);
        assert!(card.proxy);
        assert_eq!((all.lost_editions.len(), all.left.len()), (0, 0));
    }

    /// A edição diz que carta física é: não se inventa, e não se perde calada.
    #[test]
    fn an_edition_is_not_made_up_nor_lost() {
        let text = format!("Name,Set,Number,Scryfall ID\nOptar,DMR,60,{ID}");
        let rows = rows(&text);
        let offline = SearchError::Offline;
        for (answer, [cards, lost, versions, left]) in [
            (CsvFound::NoEdition, [1, 0, 0, 0]),
            (CsvFound::Lost, [1, 1, 0, 0]),
            (CsvFound::Versions(None), [1, 0, 1, 0]),
            (CsvFound::Unreached(offline.clone()), [0, 0, 0, 1]),
        ] {
            let all = csv_cards(&rows, std::slice::from_ref(&answer), None);
            assert_eq!(all.cards.len(), cards, "{answer:?}");
            for CsvCard { card, printing_id } in &all.cards {
                assert_eq!((&*card.name, &card.printing), ("Optar", &None));
                // O id que o Scryfall não conhece não fica.
                assert_eq!(printing_id, &None);
            }
            assert_eq!(all.lost_editions, rows[..lost]);
            let confirm = |row: &CsvRow| CsvVersion {
                card: 0,
                row: row.clone(),
                by_id: None,
            };
            let expected: Vec<_> = rows[..versions].iter().map(confirm).collect();
            assert_eq!(all.versions, expected);
            assert_eq!(all.left.len(), left);
        }
        // As duas edições ditas vão juntas, com o lugar da carta que entrou pendente.
        let other = FoundCard {
            name: "Optar".to_owned(),
            printing: opt().printing.unwrap(),
        };
        let answers = [
            CsvFound::NoEdition,
            CsvFound::Versions(Some(Box::new(other.clone()))),
        ];
        let twice = [rows[0].clone(), rows[0].clone()];
        let version = csv_cards(&twice, &answers, None).versions.remove(0);
        assert_eq!((version.card, version.by_id), (1, Some(other)));
        // Só o id: vale ele.
        let all = csv_cards(&rows, &[CsvFound::Id], None);
        assert_eq!(all.cards[0].printing_id.as_deref(), Some(ID));
        // Sem resposta, fica de fora com a edição, para tentar de novo.
        for (answers, error) in [
            (vec![CsvFound::Unreached(offline.clone())], Some(offline)),
            (Vec::new(), None),
        ] {
            let row = rows[0].clone();
            let left = csv_cards(&rows, &answers, None).left;
            assert_eq!(left, [CsvLeft { row, error }]);
        }
        let card = rows[0].unchecked(Some(place()));
        assert_eq!(card.printing_id.as_deref(), Some(ID));
    }

    #[test]
    fn what_a_row_says_of_its_edition() {
        let row = |line: &str| {
            let text = format!("Name,Set,Number,Language,Scryfall ID\n{line}");
            rows(&text).remove(0)
        };
        assert!(!row("Opt,,,,").has_edition());
        assert!(!row("Opt,,,English,").has_edition());
        for line in ["Opt,,,pt,", "Opt,dmr,,,", "Opt,,,,x", "Opt,,,klingon,"] {
            assert!(row(line).has_edition(), "{line}");
        }
        for (text, language) in [
            ("", CsvLanguage::Unsaid),
            ("EN", CsvLanguage::Known("en")),
            ("Português (Brasil)", CsvLanguage::Known("pt")),
            ("Portuguese", CsvLanguage::Known("pt")),
            ("pt-BR", CsvLanguage::Known("pt")),
            ("Chinese Simplified", CsvLanguage::Known("zhs")),
            ("klingon", CsvLanguage::Unknown),
        ] {
            assert_eq!(
                row(&format!("Opt,,,{text},")).language(),
                language,
                "{text}"
            );
        }
        assert_eq!(
            row(&format!("Opt,,,,{ID}")).printing_id().as_deref(),
            Some(ID)
        );
        for id in ["x", "0a1b2c3d-0000-1000-8000-00000000000a"] {
            assert_eq!(row(&format!("Opt,,,,{id}")).printing_id(), None);
        }
    }

    #[test]
    fn a_line_that_does_not_enter_is_told() {
        let why = |text: &str| -> Vec<(usize, Skipped)> {
            let parsed = parse_collection_csv(text).unwrap();
            assert_eq!(parsed.rows.len(), 1, "{text}");
            let skipped = parsed.skipped.iter();
            skipped.map(|line| (line.line, line.why)).collect()
        };
        let text = "sep=,\nName,Quantity,Set\nOpt,2,dmr\n\nElfo\n\"a\nb\",x,\n,3,\n,,\nIlha,0,";
        let expected = [
            (5, Skipped::Short),
            (6, Skipped::Quantity),
            (8, Skipped::NoName),
            (10, Skipped::Quantity),
        ];
        assert_eq!(why(text), expected);
        // As células vazias do fim podem faltar, menos na linha em que o arquivo acaba.
        assert_eq!(why("Name,Quantity,Set\nOpt,2\n"), []);
        let cut = "Name,Quantity,Set,Number\nOpt,2,dmr,60\nElfo,2,dm";
        assert_eq!(why(cut), [(3, Skipped::Short)]);
        for (cell, quantity) in [
            ("", Some(1)),
            ("3x", Some(3)),
            ("2.0", Some(2)),
            ("3 x", Some(3)),
            ("3 Cópias", Some(3)),
            ("1 cópia", Some(1)),
            ("2  copies", Some(2)),
            ("1 000", None),
            ("1\u{a0}000", None),
            ("1.000", None),
            ("1,000", None),
            ("1 000 cópias", None),
            ("2 ou 3", None),
            ("3 foil", None),
            ("x", None),
        ] {
            assert_eq!(parse_quantity(cell), quantity, "{cell}");
        }
    }

    /// O que não se reconhece entra como comum, e é dito.
    #[test]
    fn a_finish_is_read_or_told() {
        use CardFinish::{Etched, Foil, Nonfoil};
        for (finish, cells) in [
            (
                Nonfoil,
                "|normal|nonfoil|Non-Foil|REGULAR|false|no|não|Nao|0",
            ),
            (Foil, "foil| FOIL |true|yes|Sim|1"),
            (Etched, "etched|Foil Etched|etched foil"),
        ] {
            for cell in cells.split('|') {
                let parsed = parse_collection_csv(&format!("Name,Foil\nOpt,{cell}")).unwrap();
                assert_eq!(parsed.rows[0].finish, finish, "{cell}");
                assert_eq!(parsed.unknown_finishes, [], "{cell}");
            }
        }
        let text = "Name,Foil,Condition\nOpt,foil,\nShock,Surge Foil,\n,holo,\nIlha,?,NM Foil\nElfo,не foil,";
        let parsed = parse_collection_csv(text).unwrap();
        let told = parsed.unknown_finishes.iter();
        let told: Vec<_> = told.map(|one| (one.row, &*one.text)).collect();
        assert_eq!(told, [(1, "Surge Foil"), (2, "?"), (3, "не foil")]);
        let finishes: Vec<_> = parsed.rows.iter().map(|row| row.finish).collect();
        assert_eq!(finishes, [Foil, Nonfoil, Nonfoil, Nonfoil]);
    }

    /// O que não se reconhece entra como carta real, e é dito.
    #[test]
    fn a_proxy_is_read_or_told() {
        for (proxy, cells) in [
            (true, "1|true|YES|Sim|x|X|Proxy|VERDADEIRO"),
            (false, "|0|False|no|não|NAO|falso"),
        ] {
            for cell in cells.split('|') {
                let parsed = parse_collection_csv(&format!("Name,Proxy\nOpt,{cell}")).unwrap();
                assert_eq!(parsed.rows[0].proxy, proxy, "{cell}");
                assert_eq!(parsed.unknown_proxies, [], "{cell}");
            }
        }
        let text = "Name,Proxy,Foil\nOpt,sim,x\n,talvez,\nIlha,talvez,proxy";
        let parsed = parse_collection_csv(text).unwrap();
        let proxies: Vec<_> = parsed.rows.iter().map(|row| row.proxy).collect();
        assert_eq!(proxies, [true, false]);
        let text = "talvez".to_owned();
        assert_eq!(parsed.unknown_proxies, [UnknownProxy { row: 1, text }]);
        // No acabamento, "x" e "proxy" não dizem nada.
        let finishes = parsed.unknown_finishes.iter();
        let finishes: Vec<_> = finishes.map(|one| (one.row, &*one.text)).collect();
        assert_eq!(finishes, [(0, "x"), (1, "proxy")]);
    }

    #[test]
    fn a_name_that_was_not_checked_is_counted() {
        let rows = rows(&format!(
            "Name,Language,Scryfall ID\nOptar,pt,{ID}\nOptar,pt,{ID}\nOptar,pt,{ID}"
        ));
        let found = FoundCard {
            name: "Optar".to_owned(),
            printing: opt().printing.unwrap(),
        };
        let answers = [
            CsvFound::OtherName(Some(Box::new(found.clone()))),
            CsvFound::OtherName(None),
            CsvFound::Card(Box::new(found)),
        ];
        let all = csv_cards(&rows, &answers, None);
        assert_eq!((all.unchecked_names, all.cards.len()), (2, 3));
        assert_eq!(all.cards[0].card.printing, opt().printing);
        assert_eq!(all.cards[1].printing_id.as_deref(), Some(ID));
        assert_eq!((all.versions.len(), all.lost_editions.len()), (0, 0));
    }

    #[test]
    fn the_old_list_is_told_by_its_header() {
        for (header, is_old) in [
            ("Quantidade,Carta,Edição,Número,Acabamento", true),
            ("Quantidade,Carta", true),
            ("QUANTIDADE;carta;Edicao;Numero;Acabamento", true),
            ("Carta,Quantidade", false),
            ("Quantidade,Carta,Edição", false),
            ("Quantidade,Carta,Condição,Proxy", false),
            ("Quantidade,Carta,Edição,Número,Acabamento,Local", false),
            ("Count,Name,Edition", false),
            ("Name", false),
        ] {
            let parsed = parse_collection_csv(&format!("{header}\n")).unwrap();
            assert_eq!(parsed.is_old_list, is_old, "{header}");
        }
        let new = parse_collection_csv(&write_collection_csv(&[], CsvSeparator::Comma)).unwrap();
        assert!(!new.is_old_list);
    }

    /// Sem coluna de quantidade não há título, e o que não se lê é dito.
    #[test]
    fn columns_that_are_not_read_are_told() {
        let parsed = parse_collection_csv("Carta;Quantia;Local\nOpt;3;Caixa\nIlha;;\n").unwrap();
        assert_eq!(parsed.unused_columns, ["Quantia", "Local"]);
        assert!(!parsed.has_quantity);
        assert_eq!((parsed.rows.len(), parsed.skipped), (2, Vec::new()));
        // Com ela, só é título a linha que não diz mais nada.
        let text = "Quantidade,Carta,Edição\n,Sideboard,\n,Opt,DMR\n";
        let parsed = parse_collection_csv(text).unwrap();
        assert!(parsed.has_quantity && parsed.unused_columns.is_empty());
        assert_eq!((parsed.rows.len(), parsed.skipped.len()), (1, 1));
        assert_eq!(parsed.skipped[0].why, Skipped::Title);
    }

    #[test]
    fn a_column_of_set_names_has_no_codes() {
        let sets = |text: &str| -> Vec<_> {
            let rows = rows(text).into_iter();
            rows.map(|row| (row.set_code, row.set_name)).collect()
        };
        let text = |text: &str| Some(text.to_owned());
        // Quantas viram nome, com tantas siglas e tantas que não são.
        let names = |codes: usize, others: usize| {
            let lines = ["A,Mirage\n".repeat(codes), "A,dmr?\n".repeat(others)];
            let sets = sets(&format!("Name,Edition\nB,\n{}", lines.concat()));
            assert_eq!(sets[0], (None, None));
            let split = |(code, name): &(Option<_>, Option<_>)| code.is_some() != name.is_some();
            assert!(sets[1..].iter().all(split));
            sets.iter().filter(|(_, name)| name.is_some()).count()
        };
        for (codes, others, expected) in [
            (1, 0, 0),
            (0, 1, 1),
            (9, 1, 1),
            (8, 2, 10),
            // Uma em vinte ainda é célula estragada.
            (38, 2, 2),
            (37, 2, 39),
            (999, 1, 1),
            (990, 10, 10),
        ] {
            assert_eq!(names(codes, others), expected, "{codes} e {others}");
        }
        assert_eq!(sets("Name,Set Name\nA,Mirage"), [(None, text("Mirage"))]);
        assert_eq!(
            sets("Name,Set Name,Set Code\nA,Ice Age,ice\nB,X,CON_"),
            [(text("ice"), None), (text("CON_"), None)]
        );
        // O nome conta como edição escrita, e a que só ele diz entra pelo id sem conferir.
        let text = format!("Name,Edition,Number,Scryfall ID\nA,Ice Age,,{ID}\nB,Mirage,9,{ID}");
        let rows = rows(&text);
        assert!(rows.iter().all(CsvRow::has_edition));
        let answers = [CsvFound::Id, CsvFound::Id];
        assert_eq!(csv_cards(&rows, &answers, None).unchecked_sets, 1);
        let answers = [CsvFound::Lost, CsvFound::Lost];
        let all = csv_cards(&rows, &answers, None);
        assert_eq!((all.unchecked_sets, all.lost_editions), (0, rows));
    }

    #[test]
    fn a_file_has_a_limit() {
        let most = MOST_ROWS as usize;
        let text = format!("Name\n{}", "A\n".repeat(most));
        assert_eq!(parse_collection_csv(&text).unwrap().rows.len(), most);
        let error = parse_collection_csv(&(text + "A"));
        assert_eq!(error, Err(CsvError::TooManyLines));
        for text in ["", "a,b\n1,2"] {
            assert_eq!(parse_collection_csv(text), Err(CsvError::NoNames));
        }
    }

    #[test]
    fn the_encodings_are_read() {
        let read = |bytes: &[u8]| {
            let CsvText { text, damaged } = csv_text(bytes);
            (text.into_owned(), damaged)
        };
        let fine = |text: &str| (text.to_owned(), Vec::new());
        assert_eq!(read("Relâmpago".as_bytes()), fine("Relâmpago"));
        assert_eq!(read(b"Rel\xe2mpago \x80 \x93\x9f"), fine("Relâmpago € “Ÿ"));
        // Com a marca, um byte ruim é um defeito, e não outra codificação.
        assert_eq!(
            read(b"\xef\xbb\xbf\xc3\xa1\nb\xe2\nc"),
            ("\u{feff}á\nb\u{fffd}\nc".to_owned(), vec![2])
        );
        // Sem ela, os outros acentos dizem que é UTF-8.
        assert_eq!(
            read(b"\xc3\xa1 \xc3\xa7\nb\xe2\nc"),
            ("á ç\nb\u{fffd}\nc".to_owned(), vec![2])
        );
        // Um de cada ainda é UTF-8.
        assert_eq!(read(b"\xc3\xa1 \xe2").0, "á \u{fffd}");
        let units = || "\u{feff}Ação\n🔥".encode_utf16();
        let little: Vec<u8> = units().flat_map(u16::to_le_bytes).collect();
        let big: Vec<u8> = units().flat_map(u16::to_be_bytes).collect();
        for mut bytes in [little, big] {
            assert_eq!(read(&bytes), fine("Ação\n🔥"));
            bytes.push(0);
            assert_eq!(read(&bytes).1, [2]);
        }
    }
}
