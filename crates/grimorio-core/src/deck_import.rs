//! Leitura de lista de deck em texto: Moxfield, Archidekt, Arena e texto
//! simples.

use serde::{Deserialize, Serialize};

use crate::csv::CardFinish;
use crate::text::{is_space, lines, normalize_name, trim, trim_end};

/// Parte do deck em que a carta está.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CardZone {
    Main,
    Side,
    Maybe,
    Commander,
    Companion,
}

impl CardZone {
    /// Código gravado no banco.
    pub fn code(self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::Side => "side",
            Self::Maybe => "maybe",
            Self::Commander => "commander",
            Self::Companion => "companion",
        }
    }

    /// Zona depois de um título que não diz a zona. Comandante e companheiro são
    /// poucas cartas: um título depois da carta abre o deck principal. Antes dela,
    /// é um grupo de dentro, como no sideboard e no maybeboard.
    fn after_title(self, filled: bool) -> Self {
        match self {
            Self::Commander | Self::Companion if filled => Self::Main,
            other => other,
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        [
            Self::Main,
            Self::Side,
            Self::Maybe,
            Self::Commander,
            Self::Companion,
        ]
        .into_iter()
        .find(|zone| zone.code() == code)
    }
}

/// Uma linha da lista.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedEntry {
    pub quantity: u32,
    /// Nome sem edição, número, marca de foil nem etiqueta.
    pub name: String,
    pub zone: CardZone,
    /// Sigla da edição, como veio na lista.
    pub set_code: Option<String>,
    /// Número de colecionador. Só vem junto de uma edição.
    pub collector_number: Option<String>,
    /// Pela marca `*F*` ou `*E*`. `Nonfoil` quando a lista não marca nada.
    pub finish: CardFinish,
    /// A linha original. Quem resolve o nome tenta primeiro por ela: há carta com
    /// parêntese no nome, como "Hazmat Suit (Used)".
    pub raw: String,
}

/// O que a tela deve mostrar para o usuário conferir.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WarningKind {
    /// Parece título de seção, mas não se sabe de qual. A linha não virou carta.
    /// As seguintes ficam na zona de antes ou, depois da carta do comandante ou
    /// do companheiro, no deck principal.
    UnknownSection,
    /// Linha sem quantidade numa lista que usa quantidade. Entrou como uma
    /// cópia, mas pode ser um título.
    MissingQuantity,
}

/// Aviso sobre uma linha.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListWarning {
    /// Número da linha, a partir de 1.
    pub line: usize,
    pub raw: String,
    pub kind: WarningKind,
}

/// Uma linha que não virou carta nem trocou a zona.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IgnoredLine {
    /// Número da linha, a partir de 1.
    pub line: usize,
    pub raw: String,
}

/// O que se leu da lista.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedList {
    pub entries: Vec<ParsedEntry>,
    pub warnings: Vec<ListWarning>,
    /// Comentário, bloco "About", título de grupo por tipo e linha sem nome. As vazias e
    /// as que têm aviso não estão aqui.
    pub ignored: Vec<IgnoredLine>,
    /// Há linha em branco entre as cartas e nada que diga a zona: se a segunda parte era o
    /// sideboard, foi para o deck principal.
    pub has_loose_part: bool,
    /// Nenhuma carta, e a lista termina dentro do bloco "About": falta o título depois dele.
    pub is_only_about: bool,
}

/// Lê a lista colada. Linha vazia e comentário não viram carta; título de seção,
/// em inglês ou português, troca a zona; linha sem quantidade vale uma cópia.
pub fn parse_deck_list(text: &str) -> ParsedList {
    let mut list = ParsedList::default();
    let mut zone = CardZone::Main;
    // Se a zona atual já recebeu carta desde o título dela, ou se o título diz
    // que ela não tem nenhuma.
    let mut filled = false;
    // Dentro do bloco "About" do Arena, tudo é pulado até o próximo título.
    let mut skipping = false;
    let mut without_quantity = Vec::new();
    let mut uses_quantity = false;
    // Para a parte solta: algo já disse a zona, e há linha em branco desde a última carta.
    let (mut has_zones, mut has_gap, mut has_parts) = (false, false, false);

    for (number, raw) in (1..).zip(lines(text)) {
        let line = trim(raw);
        if line.is_empty() {
            has_gap = true;
            continue;
        }
        let ignored = IgnoredLine {
            line: number,
            raw: raw.to_owned(),
        };
        let warning = |kind| ListWarning {
            line: number,
            raw: raw.to_owned(),
            kind,
        };
        // Antes do comentário, para aceitar "// Sideboard".
        match header(line) {
            Some(Header::Skip) => {
                skipping = true;
                list.ignored.push(ignored);
                continue;
            }
            Some(Header::Zone(next)) => {
                (zone, filled) = (next, says_empty(line));
                skipping = false;
                has_zones = true;
                continue;
            }
            None => {}
        }
        if skipping {
            list.ignored.push(ignored);
            continue;
        }
        // Também antes do comentário: "// Creatures (2)".
        if is_type_title(line) {
            zone = zone.after_title(filled);
            has_zones = true;
            list.ignored.push(ignored);
            continue;
        }
        if line.starts_with('#') || line.starts_with("//") {
            // No alto, é o nome da lista. Entre as cartas, separa grupos.
            has_zones |= !list.entries.is_empty();
            list.ignored.push(ignored);
            continue;
        }
        let (line, line_zone) = match strip_sideboard_mark(line) {
            Some(rest) => (rest, CardZone::Side),
            None => (line, zone),
        };
        let quantity = split_quantity(line);
        if quantity.is_none() && looks_like_title(line) {
            list.warnings.push(warning(WarningKind::UnknownSection));
            zone = zone.after_title(filled);
            has_zones = true;
            continue;
        }
        let card = clean_card(quantity.map_or(line, |(_, rest)| rest));
        if card.name.is_empty() {
            list.ignored.push(ignored);
            continue;
        }
        if quantity.is_some() {
            uses_quantity = true;
        } else {
            without_quantity.push(warning(WarningKind::MissingQuantity));
        }
        let card_zone = card.zone.unwrap_or(line_zone);
        filled |= card_zone == zone;
        has_zones |= card_zone != zone;
        has_parts |= has_gap && !list.entries.is_empty();
        has_gap = false;
        list.entries.push(ParsedEntry {
            quantity: quantity.map_or(1, |(amount, _)| amount),
            name: card.name.to_owned(),
            zone: card_zone,
            set_code: card.set_code.map(str::to_owned),
            collector_number: card.collector_number.map(str::to_owned),
            finish: card.finish,
            raw: raw.to_owned(),
        });
    }
    if uses_quantity {
        list.warnings.append(&mut without_quantity);
        list.warnings.sort_by_key(|warning| warning.line);
    }
    list.has_loose_part = has_parts && !has_zones;
    list.is_only_about = skipping && list.entries.is_empty();
    list
}

/// A linha diz quantas cópias?
pub fn has_quantity(raw: &str) -> bool {
    let line = trim(raw);
    split_quantity(strip_sideboard_mark(line).unwrap_or(line)).is_some()
}

enum Header {
    Zone(CardZone),
    Skip,
}

/// Título de seção, com ou sem "//", ":" e contagem: "// Sideboard (15)".
fn header(line: &str) -> Option<Header> {
    match title_key(line).as_str() {
        "about" => Some(Header::Skip),
        "deck" | "mainboard" | "main" | "decklist" | "lista" => Some(Header::Zone(CardZone::Main)),
        key => other_zone(key).map(Header::Zone),
    }
}

/// Zona fora do deck principal, pelo nome normalizado.
fn other_zone(key: &str) -> Option<CardZone> {
    match key {
        "commander" | "commanders" | "comandante" | "comandantes" => Some(CardZone::Commander),
        "companion" | "companheiro" => Some(CardZone::Companion),
        "sideboard" | "reserva" | "sb" => Some(CardZone::Side),
        "maybeboard" | "maybe" | "considering" | "considerando" => Some(CardZone::Maybe),
        _ => None,
    }
}

/// O título normalizado, sem "//", ":" e contagem.
fn title_key(line: &str) -> String {
    let title = trim(line.trim_start_matches(['#', '/']));
    let title = trim(title.strip_suffix([':', '：']).unwrap_or(title));
    let title = strip_count_in_parens(title).unwrap_or(title);
    normalize_name(strip_count(title).unwrap_or(title))
}

/// Título com contagem zero: "Commander (0)".
fn says_empty(title: &str) -> bool {
    let title = trim(title.strip_suffix([':', '：']).unwrap_or(title));
    let title = title.strip_suffix(')').unwrap_or(title);
    let count = title.trim_end_matches('0');
    count.len() < title.len() && !count.ends_with(|c: char| c.is_ascii_digit())
}

/// Título de grupo por tipo: "Criaturas (10)".
fn is_type_title(line: &str) -> bool {
    matches!(
        title_key(line).as_str(),
        "creature"
            | "creatures"
            | "land"
            | "lands"
            | "instant"
            | "instants"
            | "sorcery"
            | "sorceries"
            | "instants and sorceries"
            | "artifact"
            | "artifacts"
            | "enchantment"
            | "enchantments"
            | "planeswalker"
            | "planeswalkers"
            | "battle"
            | "battles"
            | "spells"
            | "other"
            | "others"
            | "criaturas"
            | "terrenos"
            | "instantaneas"
            | "magicas instantaneas"
            | "feiticos"
            | "artefatos"
            | "encantamentos"
            | "batalhas"
            | "magicas"
            | "outros"
            | "outras"
    )
}

/// "Aceleração (12)" ou "Aceleração:". Quatro algarismos são um ano, e há carta
/// que termina assim: "Jakub Šlemr Bio (1999)".
fn looks_like_title(line: &str) -> bool {
    let digits = line.chars().filter(char::is_ascii_digit).count();
    line.ends_with([':', '：']) || (digits <= 3 && strip_count_in_parens(line).is_some())
}

/// "SB: 1 Negate" sem o "SB:".
fn strip_sideboard_mark(line: &str) -> Option<&str> {
    let (mark, rest) = line.split_once(':')?;
    mark.eq_ignore_ascii_case("sb").then(|| trim(rest))
}

/// "Reserva (15)" sem o "(15)".
fn strip_count_in_parens(title: &str) -> Option<&str> {
    let inner = title.strip_suffix(')')?;
    let rest = inner.trim_end_matches(|c: char| c.is_ascii_digit());
    (rest.len() < inner.len()).then_some(())?;
    rest.strip_suffix('(').map(trim_end)
}

/// "Reserva 15" sem o "15".
fn strip_count(title: &str) -> Option<&str> {
    let rest = title.trim_end_matches(|c: char| c.is_ascii_digit());
    (rest.len() < title.len() && rest.ends_with(is_space)).then(|| trim_end(rest))
}

/// "4 Nome", "4x Nome" ou "4 x Nome". Quantidade zero vira uma cópia; acima do
/// que cabe em 32 bits, fica no teto.
fn split_quantity(line: &str) -> Option<(u32, &str)> {
    let after_digits = line.trim_start_matches(|c: char| c.is_ascii_digit());
    let digits = line.get(..line.len() - after_digits.len())?;
    if digits.is_empty() {
        return None;
    }
    let after_space = after_digits.trim_start_matches(is_space);
    let name = after_space
        .strip_prefix(['x', 'X'])
        .and_then(spaced_name)
        .or_else(|| spaced_name(after_digits))?;
    Some((digits.parse().unwrap_or(u32::MAX).max(1), name))
}

/// O nome depois de pelo menos um espaço, se couber numa linha só.
fn spaced_name(text: &str) -> Option<&str> {
    let name = text.trim_start_matches(is_space);
    let one_line = !name.contains(['\r', '\u{2028}', '\u{2029}']);
    (name.len() < text.len() && !name.is_empty() && one_line).then_some(name)
}

struct CleanCard<'a> {
    name: &'a str,
    /// Zona pela categoria do Archidekt.
    zone: Option<CardZone>,
    set_code: Option<&'a str>,
    collector_number: Option<&'a str>,
    finish: CardFinish,
}

/// Tira do fim, em qualquer ordem, as marcas de acabamento `*F*` ou `*E*`, a
/// etiqueta `[Ramp]` e a cor `^Have,#37d67a^`. Depois, a edição com número
/// `(M11) 149` e as marcas de acabamento antes dela. Vale a última marca.
fn clean_card(text: &str) -> CleanCard<'_> {
    let mut name = trim(text);
    let (mut finish, mut tag, mut color) = (None, None, false);
    loop {
        if let Some((rest, mark)) = split_finish(name) {
            (name, finish) = (rest, finish.or(mark));
        } else if let Some((rest, inside)) = split_tag(name).filter(|_| tag.is_none()) {
            (name, tag) = (rest, Some(inside));
        } else if let Some(rest) = strip_color_mark(name).filter(|_| !color) {
            (name, color) = (rest, true);
        } else {
            break;
        }
    }
    let edition = split_edition(name);
    let mut name = trim(edition.map_or(name, |(name, ..)| name));
    while let Some((rest, mark)) = split_finish(name) {
        (name, finish) = (rest, finish.or(mark));
    }
    CleanCard {
        name,
        zone: tag.and_then(tag_zone),
        set_code: edition.map(|(_, set_code, _)| set_code),
        collector_number: edition.and_then(|(.., number)| number),
        finish: finish.unwrap_or(CardFinish::Nonfoil),
    }
}

/// Zona da primeira categoria do Archidekt, que é a principal:
/// `Commander{top}` ou `Maybeboard{noDeck}{noPrice},Counter`. Categoria própria
/// marcada `{noDeck}` está fora do deck, como o maybeboard.
fn tag_zone(tag: &str) -> Option<CardZone> {
    let main = tag.split(',').next()?;
    let (name, options) = main.split_once('{').unwrap_or((main, ""));
    let outside = options.split(['{', '}']).any(|option| option == "noDeck");
    other_zone(&normalize_name(name)).or(outside.then_some(CardZone::Maybe))
}

/// Outra letra entre asteriscos também sai do nome, mas não diz acabamento.
fn split_finish(name: &str) -> Option<(&str, Option<CardFinish>)> {
    let rest = name.strip_suffix('*')?;
    let before = rest.strip_suffix(|c: char| c.is_ascii_alphabetic())?;
    let finish = match rest.get(before.len()..)? {
        "F" | "f" => Some(CardFinish::Foil),
        "E" | "e" => Some(CardFinish::Etched),
        _ => None,
    };
    Some((trim_end(before.strip_suffix('*')?), finish))
}

fn split_tag(name: &str) -> Option<(&str, &str)> {
    let inner = name.strip_suffix(']')?;
    // A etiqueta vai do primeiro "[" depois do último "]" até o fim.
    let from = inner.rfind(']').map_or(0, |at| at + 1);
    let at = from + inner.get(from..)?.find('[')?;
    Some((trim_end(name.get(..at)?), inner.get(at + 1..)?))
}

fn strip_color_mark(name: &str) -> Option<&str> {
    let (rest, _) = name.strip_suffix('^')?.rsplit_once('^')?;
    Some(trim_end(rest))
}

/// "Nome (M11) 149" ou "Nome (M11)". A sigla tem de 2 a 6 letras ou números,
/// para não estragar nome que termina em parêntese longo.
fn split_edition(name: &str) -> Option<(&str, &str, Option<&str>)> {
    // Além de letras e números, os sinais que existem no Scryfall.
    let is_number = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '★' | '†' | 'Φ' | '_');
    let before_number = name.trim_end_matches(is_number);
    let (rest, number) = if before_number.len() < name.len() && before_number.ends_with(is_space) {
        (trim_end(before_number), name.get(before_number.len()..))
    } else {
        (name, None)
    };
    let inner = rest.strip_suffix(')')?;
    let before_set = inner.trim_end_matches(|c: char| c.is_ascii_alphanumeric());
    let set_code = inner.get(before_set.len()..)?;
    let before = before_set.strip_suffix('(')?;
    ((2..=6).contains(&set_code.len()) && before.ends_with(is_space))
        .then(|| (trim_end(before), set_code, number))
}
