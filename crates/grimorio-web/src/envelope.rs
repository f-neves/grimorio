//! O que embrulha um pedido e a resposta dele entre a página e o worker: o número e
//! o texto. Faz parte da marca da montagem.

use js_sys::Array;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::JsValue;

pub(crate) fn wrap(id: u32, text: &str) -> JsValue {
    Array::of2(&id.into(), &text.into()).into()
}

/// `None` se a mensagem não é de um pedido.
pub(crate) fn open(message: &JsValue) -> Option<(u32, String)> {
    let message = message.dyn_ref::<Array>()?;
    // O número saiu de um `u32`, e o JavaScript o guarda exato.
    let id = format!("{}", message.get(0).as_f64()?).parse().ok()?;
    Some((id, message.get(1).as_string()?))
}
