//! Em WebAssembly, sem a feature `unicode-tables` e sem o navegador no lugar dela, uma
//! chave de nome tem de falhar alto, também com texto sem acento.
#![cfg(all(target_arch = "wasm32", not(feature = "unicode-tables")))]

use grimorio_core::{collation::CollationKey, text::normalize_name};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen_test]
#[should_panic(expected = "sem as tabelas do Unicode")]
fn a_plain_search_key_panics() {
    normalize_name("Relampago");
}

#[wasm_bindgen_test]
#[should_panic(expected = "sem as tabelas do Unicode")]
fn an_accented_order_key_panics() {
    CollationKey::new("Relâmpago");
}
