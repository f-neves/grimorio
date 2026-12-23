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
