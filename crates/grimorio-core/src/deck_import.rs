//! Leitura de lista de deck em texto: Moxfield, Archidekt, Arena e texto
//! simples.

use crate::text::{is_space, lines, normalize_name, trim, trim_end};

/// Parte do deck em que a carta está.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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
    /// A linha original.
    pub raw: String,
}

/// Lê a lista colada. Linha vazia e comentário são ignorados; título de seção,
/// em inglês ou português, troca a zona; linha sem quantidade vale uma cópia.
pub fn parse_deck_list(text: &str) -> Vec<ParsedEntry> {
    let mut entries = Vec::new();
    let mut zone = CardZone::Main;
    // Dentro do bloco "About" do Arena, tudo é pulado até o próximo título.
    let mut skipping = false;

    for raw in lines(text) {
        let line = trim(raw);
        if line.is_empty() {
            continue;
        }
        // Antes do comentário, para aceitar "// Sideboard".
        match header(line) {
            Some(Header::Skip) => {
                skipping = true;
                continue;
            }
            Some(Header::Zone(next)) => {
                zone = next;
                skipping = false;
                continue;
            }
            None => {}
        }
        if skipping || line.starts_with('#') || line.starts_with("//") {
            continue;
        }
        let (quantity, rest) = split_quantity(line).unwrap_or((1, line));
        let card = clean_card(rest);
        if card.name.is_empty() {
            continue;
        }
        entries.push(ParsedEntry {
            quantity,
            name: card.name.to_owned(),
            zone,
            set_code: card.set_code.map(str::to_owned),
            collector_number: card.collector_number.map(str::to_owned),
            raw: raw.to_owned(),
        });
    }
    entries
}

enum Header {
    Zone(CardZone),
    Skip,
}

/// Título de seção, com ou sem "//", ":" e contagem: "// Sideboard (15)".
fn header(line: &str) -> Option<Header> {
    let title = trim(line.trim_start_matches(['#', '/']));
    let title = trim(title.strip_suffix([':', '：']).unwrap_or(title));
    let title = strip_count_in_parens(title).unwrap_or(title);
    let title = strip_count(title).unwrap_or(title);
    let zone = match normalize_name(title).as_str() {
        "about" => return Some(Header::Skip),
        "commander" | "commanders" | "comandante" | "comandantes" => CardZone::Commander,
        "companion" | "companheiro" => CardZone::Companion,
        "sideboard" | "reserva" | "sb" => CardZone::Side,
        "maybeboard" | "maybe" | "considering" | "considerando" => CardZone::Maybe,
        "deck" | "mainboard" | "main" | "decklist" | "lista" => CardZone::Main,
        _ => return None,
    };
    Some(Header::Zone(zone))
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
    set_code: Option<&'a str>,
    collector_number: Option<&'a str>,
}

/// Tira do fim, nesta ordem e uma vez cada: marca de foil `*F*`, etiqueta
/// `[Ramp]` e edição com número `(M11) 149`.
fn clean_card(text: &str) -> CleanCard<'_> {
    let name = trim(text);
    let name = strip_foil(name).unwrap_or(name);
    let name = strip_tag(name).unwrap_or(name);
    match split_edition(name) {
        Some((name, set_code, collector_number)) => CleanCard {
            name: trim(name),
            set_code: Some(set_code),
            collector_number,
        },
        None => CleanCard {
            name: trim(name),
            set_code: None,
            collector_number: None,
        },
    }
}

fn strip_foil(name: &str) -> Option<&str> {
    let rest = name.strip_suffix('*')?;
    let rest = rest.strip_suffix(|c: char| c.is_ascii_alphabetic())?;
    rest.strip_suffix('*').map(trim_end)
}

fn strip_tag(name: &str) -> Option<&str> {
    let inner = name.strip_suffix(']')?;
    // A etiqueta vai do primeiro "[" depois do último "]" até o fim.
    let from = inner.rfind(']').map_or(0, |at| at + 1);
    let at = from + inner.get(from..)?.find('[')?;
    name.get(..at).map(trim_end)
}

/// "Nome (M11) 149" ou "Nome (M11)". A sigla tem de 2 a 6 letras ou números,
/// para não estragar nome que termina em parêntese longo.
fn split_edition(name: &str) -> Option<(&str, &str, Option<&str>)> {
    let is_number = |c: char| c.is_ascii_alphanumeric() || c == '★' || c == '-';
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
