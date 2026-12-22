//! De onde vêm os dados: o comando do Tauri no aplicativo, dados inventados no navegador.

use js_sys::{Function, Promise, Reflect};
use serde::Deserialize;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Deck {
    pub id: u32,
    pub name: String,
    pub cards: u32,
}

/// Objeto que o Tauri 2 injeta no WebView. Ausente no navegador.
fn tauri_internals() -> Option<JsValue> {
    let internals = Reflect::get(&js_sys::global(), &"__TAURI_INTERNALS__".into()).ok()?;
    internals.is_object().then_some(internals)
}

pub fn source_name() -> &'static str {
    if tauri_internals().is_some() {
        "Tauri"
    } else {
        "navegador"
    }
}

async fn invoke(internals: &JsValue, command: &str) -> Result<JsValue, JsValue> {
    let invoke: Function = Reflect::get(internals, &"invoke".into())?.dyn_into()?;
    let promise: Promise = invoke.call1(internals, &command.into())?.dyn_into()?;
    JsFuture::from(promise).await
}

pub async fn list_decks() -> Result<Vec<Deck>, String> {
    let Some(internals) = tauri_internals() else {
        return Ok(sample_decks());
    };
    let value = invoke(&internals, "list_decks")
        .await
        .map_err(|error| error.as_string().unwrap_or_else(|| format!("{error:?}")))?;
    serde_wasm_bindgen::from_value(value).map_err(|error| error.to_string())
}

fn sample_decks() -> Vec<Deck> {
    [
        (1, "Elfos de Llanowar", 60),
        (2, "Dragões do Caos", 100),
        (3, "Controle azul", 75),
    ]
    .map(|(id, name, cards)| Deck {
        id,
        name: name.into(),
        cards,
    })
    .into()
}
