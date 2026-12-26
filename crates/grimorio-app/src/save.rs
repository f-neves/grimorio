//! O "Salvar como" do Android, pedido pela página.

use js_sys::{Object, Reflect};
use wasm_bindgen::prelude::JsValue;
use wasm_bindgen_futures::JsFuture;

use crate::link::send;

/// Grava o texto, sem mudar nada, onde a pessoa escolher. `true` é que gravou e `false`, que ela
/// desistiu. O erro é a frase para a tela, que diz também se sobrou um arquivo incompleto.
///
/// `name` vai com a extensão, e `mime` é `text/csv` ou `text/plain`. É um pedido por vez. Se o
/// Android encerrar o aplicativo com o seletor aberto, a página recomeça e não há resposta.
#[expect(
    dead_code,
    reason = "a tela de exportar, que ainda não existe, é quem chama"
)]
pub(crate) async fn save_file(
    name: String,
    mime: &'static str,
    text: String,
) -> Result<bool, String> {
    let args = Object::new();
    for (key, value) in [
        ("name", JsValue::from(name)),
        ("mime", mime.into()),
        ("text", text.into()),
    ] {
        let _ = Reflect::set(&args, &key.into(), &value);
    }
    let answer = match send("save_file", &args) {
        Ok(answer) => JsFuture::from(answer).await,
        Err(error) => Err(error),
    };
    let broken = || "Não deu para confirmar se o arquivo foi salvo.".to_owned();
    match answer {
        Ok(saved) => saved.as_bool().ok_or_else(broken),
        Err(error) => Err(error.as_string().unwrap_or_else(broken)),
    }
}
