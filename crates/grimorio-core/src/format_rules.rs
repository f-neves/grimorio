//! Quantas cópias da mesma carta um deck aceita, conforme o formato.
//!
//! Vale para o cadastro. A quantidade mudada à mão não passa por aqui.

use crate::card_meta::is_singleton_format;
use crate::text::{fold_accents, has_word};

/// Limite de cópias. A ordem é a do tamanho: `Unlimited` é o maior.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CopyLimit {
    AtMost(u32),
    Unlimited,
}

/// Regras de um formato.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FormatProfile {
    /// Uma cópia por nome.
    pub singleton: bool,
    /// Cópias de uma carta que não é terreno básico nem tem regra própria.
    pub max_copies: CopyLimit,
}

/// Regras do formato, que é texto livre. Formato desconhecido não tem limite.
pub fn format_profile(format: Option<&str>) -> FormatProfile {
    const OPEN: [&str; 7] = [
        "limited", "draft", "sealed", "cube", "casual", "freeform", "any",
    ];
    const FOUR_OF: [&str; 15] = [
        "standard",
        "pioneer",
        "modern",
        "legacy",
        "vintage",
        "pauper",
        "penny",
        "historic",
        "alchemy",
        "explorer",
        "timeless",
        "premodern",
        "frontier",
        "block",
        "extended",
    ];
    let lower = format.unwrap_or_default().to_lowercase();
    let singleton = !has_word(&lower, &OPEN) && is_singleton_format(format);
    let max_copies = if singleton {
        CopyLimit::AtMost(1)
    } else if !has_word(&lower, &OPEN) && has_word(&lower, &FOUR_OF) {
        CopyLimit::AtMost(4)
    } else {
        CopyLimit::Unlimited
    };
    FormatProfile {
        singleton,
        max_copies,
    }
}

/// Limite próprio de uma carta, pelo texto de regras em inglês: "A deck can have
/// any number of cards named" ou "A deck can have up to seven cards named".
///
/// O texto tem de ser o `oracle_text` do Scryfall, em inglês. O texto impresso
/// na carta, que pode ser antigo ou de outra língua, não serve.
///
/// Duas cartas têm limite de uma cópia e ficam sem regra de propósito, por não
/// serem de jogo comum: "Vazal, the Compleat" e "Once More with Feeling".
pub fn limit_from_text(oracle_text: &str) -> Option<CopyLimit> {
    const NUMBERS: [&str; 20] = [
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
        "twenty",
    ];
    let text = oracle_text.to_lowercase();
    let (_, rule) = text.split_once("a deck can have ")?;
    let (amount, _) = rule.split_once(" cards named ")?;
    if amount == "any number of" {
        return Some(CopyLimit::Unlimited);
    }
    let amount = amount.strip_prefix("up to ")?;
    let spelled = (1..).zip(NUMBERS).find(|(_, word)| *word == amount);
    spelled
        .map(|(number, _)| number)
        .or_else(|| amount.parse().ok())
        .map(CopyLimit::AtMost)
}

/// O mesmo limite pelo nome em inglês, para quando não há texto de regras. A
/// lista é a das cartas que existiam em 22/12/2026.
pub fn limit_from_name(english_name: &str) -> Option<CopyLimit> {
    let key: String = fold_accents(english_name)
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    match key.as_str() {
        "cidtimelessartificer"
        | "dragonsapproach"
        | "hareapparent"
        | "persistentpetitioners"
        | "ratcolony"
        | "relentlessrats"
        | "shadowbornapostle"
        | "slimeagainsthumanity"
        | "sphinxsapproach"
        | "tempesthawk"
        | "templarknight" => Some(CopyLimit::Unlimited),
        "sevendwarves" => Some(CopyLimit::AtMost(7)),
        "nazgul" => Some(CopyLimit::AtMost(9)),
        _ => None,
    }
}

/// O que se sabe da carta para decidir quantas cópias ela aceita.
#[derive(Debug, Clone, Copy, Default)]
pub struct CopyRules<'a> {
    pub english_name: Option<&'a str>,
    /// O `oracle_text` do Scryfall, em inglês, nunca o texto impresso. Quando
    /// existe, a lista de nomes não é usada.
    pub oracle_text: Option<&'a str>,
    pub is_basic: bool,
}

/// Limite de uma carta num deck: terreno básico, regra própria, formato.
pub fn copy_limit(format: Option<&str>, card: CopyRules<'_>) -> CopyLimit {
    if card.is_basic {
        return CopyLimit::Unlimited;
    }
    let own = match card.oracle_text.filter(|text| !text.is_empty()) {
        Some(text) => limit_from_text(text),
        None => card.english_name.and_then(limit_from_name),
    };
    own.unwrap_or_else(|| format_profile(format).max_copies)
}
