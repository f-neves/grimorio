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

/// Limite próprio das cartas cujo texto deixa ter qualquer número de cópias,
/// ou um número maior. `None` para as outras.
pub fn any_number_limit(english_name: Option<&str>) -> Option<CopyLimit> {
    let key: String = fold_accents(english_name?)
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    match key.as_str() {
        "relentlessrats"
        | "ratcolony"
        | "shadowbornapostle"
        | "persistentpetitioners"
        | "dragonsapproach"
        | "slimeagainsthumanity"
        | "templarknight" => Some(CopyLimit::Unlimited),
        "sevendwarves" => Some(CopyLimit::AtMost(7)),
        "nazgul" => Some(CopyLimit::AtMost(9)),
        _ => None,
    }
}

/// Limite de uma carta num deck: terreno básico, regra própria, formato.
pub fn copy_limit(format: Option<&str>, english_name: Option<&str>, is_basic: bool) -> CopyLimit {
    if is_basic {
        return CopyLimit::Unlimited;
    }
    any_number_limit(english_name).unwrap_or_else(|| format_profile(format).max_copies)
}
