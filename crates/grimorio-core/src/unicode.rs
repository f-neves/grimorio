//! Separação das letras em base e acentos.
//!
//! As tabelas do Unicode pesam perto de 100 KB, e o navegador já as tem. Com a
//! feature `unicode-tables` elas vêm com o crate: é o caso do banco, no worker e no
//! aparelho. A página é montada sem ela, e quem a abre entrega a forma do navegador
//! em [`use_decomposer`].

use std::{borrow::Cow, sync::OnceLock};

/// As duas formas do Unicode que as regras usam.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    /// NFD: "é" vira "e" e o acento.
    Canonical,
    /// NFKD: além disso, "²" vira "2" e "™" vira "TM".
    Compatibility,
}

/// Devolve o texto separado, na forma pedida.
pub type Decomposer = fn(&str, Form) -> String;

static DECOMPOSER: OnceLock<Decomposer> = OnceLock::new();

/// Troca as tabelas do crate por outra fonte. Tem de vir antes de qualquer
/// comparação de nomes: sem tabelas e sem isto, o texto com acento fica como está.
/// Só a primeira chamada vale.
pub fn use_decomposer(decomposer: Decomposer) {
    let _ = DECOMPOSER.set(decomposer);
}

pub(crate) fn decompose(text: &str, form: Form) -> Cow<'_, str> {
    if text.is_ascii() {
        return Cow::Borrowed(text);
    }
    match DECOMPOSER.get() {
        Some(decomposer) => Cow::Owned(decomposer(text, form)),
        None => from_tables(text, form),
    }
}

#[cfg(feature = "unicode-tables")]
fn from_tables(text: &str, form: Form) -> Cow<'_, str> {
    use unicode_normalization::UnicodeNormalization;

    Cow::Owned(match form {
        Form::Canonical => text.nfd().collect(),
        Form::Compatibility => text.nfkd().collect(),
    })
}

#[cfg(not(feature = "unicode-tables"))]
fn from_tables(text: &str, _: Form) -> Cow<'_, str> {
    Cow::Borrowed(text)
}
