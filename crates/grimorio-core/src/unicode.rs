//! Separação das letras em base e acentos.
//!
//! As tabelas do Unicode pesam perto de 100 KB, e o navegador já as tem. Com a
//! feature `unicode-tables`, ligada por padrão, elas vêm com o crate. Só a página é
//! montada sem ela, e quem a abre entrega a forma do navegador em [`use_decomposer`].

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
/// comparação de nomes: sem as tabelas e sem isto, a comparação entra em pânico, em
/// vez de gravar ou procurar uma chave com acento. Só a primeira chamada vale.
pub fn use_decomposer(decomposer: Decomposer) {
    let _ = DECOMPOSER.set(decomposer);
}

pub(crate) fn decompose(text: &str, form: Form) -> Cow<'_, str> {
    match DECOMPOSER.get() {
        // Texto sem acento também passa por aqui antes: sem de onde tirar a forma, o
        // engano aparece no primeiro nome, e não só no primeiro com acento.
        Some(_) if text.is_ascii() => Cow::Borrowed(text),
        Some(decomposer) => Cow::Owned(decomposer(text, form)),
        None => from_tables(text, form),
    }
}

#[cfg(feature = "unicode-tables")]
fn from_tables(text: &str, form: Form) -> Cow<'_, str> {
    use unicode_normalization::UnicodeNormalization;

    if text.is_ascii() {
        return Cow::Borrowed(text);
    }
    Cow::Owned(match form {
        Form::Canonical => text.nfd().collect(),
        Form::Compatibility => text.nfkd().collect(),
    })
}

#[cfg(not(feature = "unicode-tables"))]
#[expect(
    clippy::panic,
    reason = "uma chave errada se grava calada e some da busca"
)]
fn from_tables(_: &str, _: Form) -> Cow<'_, str> {
    panic!(
        "grimorio-core sem as tabelas do Unicode: ligue a feature `unicode-tables` ou chame `use_decomposer` antes de comparar nomes"
    )
}

// Só roda sozinho, sem a feature: `cargo test -p grimorio-core --no-default-features --lib unicode`.
#[cfg(all(test, not(feature = "unicode-tables")))]
mod tests {
    use crate::{collation::CollationKey, text::normalize_name};

    #[test]
    #[should_panic(expected = "sem as tabelas do Unicode")]
    fn a_search_key_without_tables_panics() {
        normalize_name("Relampago");
    }

    #[test]
    #[should_panic(expected = "sem as tabelas do Unicode")]
    fn an_order_key_without_tables_panics() {
        CollationKey::new("Relâmpago");
    }
}
