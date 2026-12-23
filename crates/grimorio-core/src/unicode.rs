//! Separação das letras em base e acentos.
//!
//! As tabelas do Unicode pesam perto de 100 KB, e o navegador já as tem. Fora do
//! WebAssembly elas vêm sempre com o crate; nele, só com a feature `unicode-tables`,
//! que é a do worker do banco. A página é montada sem ela, e quem a abre entrega a
//! forma do navegador em [`use_decomposer`].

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

#[cfg(any(feature = "unicode-tables", not(target_arch = "wasm32")))]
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

#[cfg(not(any(feature = "unicode-tables", not(target_arch = "wasm32"))))]
#[expect(
    clippy::panic,
    reason = "uma chave errada se grava calada e some da busca"
)]
fn from_tables(_: &str, _: Form) -> Cow<'_, str> {
    panic!(
        "grimorio-core sem as tabelas do Unicode: ligue a feature `unicode-tables` ou chame `use_decomposer` antes de comparar nomes"
    )
}

#[cfg(test)]
mod tests {
    /// Fora do WebAssembly não há feature a ligar: ninguém precisa lembrar dela.
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn native_builds_always_have_the_tables() {
        use crate::text::normalize_name;

        assert_eq!(normalize_name("Âncora do Éter"), "ancora do eter");
    }
}
