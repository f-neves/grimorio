//! O que o navegador já sabe fazer, para a página não levar as próprias tabelas.

use grimorio_core::unicode::{Form, use_decomposer};
use js_sys::{JsString, Number};

/// As regras de nome passam a usar as tabelas do Unicode do navegador. A
/// [`App`](crate::App) já chama. Fora do navegador, não faz nada.
pub fn use_browser_unicode() {
    if cfg!(target_arch = "wasm32") {
        use_decomposer(|text, form| {
            let form = match form {
                Form::Canonical => "NFD",
                Form::Compatibility => "NFKD",
            };
            JsString::from(text).normalize(form).into()
        });
    }
}

/// O número com as casas pedidas e vírgula.
pub(crate) fn decimal(value: f64, places: u8) -> String {
    let text = Number::from(value).to_fixed(places);
    text.map_or_else(
        |_| String::new(),
        |text| String::from(text).replace('.', ","),
    )
}

/// O número com ponto de milhar.
pub(crate) fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            text.push('.');
        }
        text.push(digit);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::grouped;

    #[test]
    fn thousands_have_a_dot() {
        let texts = [0, 12, 999, 1_000, 34_567, 1_234_567].map(grouped);
        assert_eq!(texts, ["0", "12", "999", "1.000", "34.567", "1.234.567"]);
    }
}
