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

#[cfg(test)]
mod tests {
    use js_sys::{Function, JSON, Reflect};
    use wasm_bindgen::prelude::JsValue;
    use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

    use super::save_file;

    wasm_bindgen_test_configure!(run_in_browser);

    /// Uma casca de mentira, que responde isto e guarda o que se pediu.
    fn shell(answer: &str) {
        let body = format!(
            "globalThis.asked = null;
             globalThis.__TAURI_INTERNALS__ = {{ invoke(...args) {{ asked = args; {answer} }} }};"
        );
        let set = Function::new_no_args(&body).call0(&JsValue::NULL);
        assert!(set.is_ok(), "{set:?}");
    }

    async fn save() -> Result<bool, String> {
        save_file("a.csv".to_owned(), "text/csv", "\u{feff}Ação\n1".to_owned()).await
    }

    #[wasm_bindgen_test]
    async fn the_answer_of_the_shell_comes_back() {
        const UNSURE: &str = "Não deu para confirmar se o arquivo foi salvo.";
        let full = "Falta espaço para salvar o arquivo.";
        let refused = format!("return Promise.reject('{full}');");
        for (answer, wanted) in [
            ("return Promise.resolve(true);", Ok(true)),
            ("return Promise.resolve(false);", Ok(false)),
            (refused.as_str(), Err(full)),
            // O que não é resposta não passa por salvo.
            ("return Promise.resolve(null);", Err(UNSURE)),
            ("return Promise.reject(new Error('x'));", Err(UNSURE)),
            ("throw new Error('x');", Err(UNSURE)),
            ("return 1;", Err(UNSURE)),
        ] {
            shell(answer);
            assert_eq!(save().await, wanted.map_err(str::to_owned), "{answer}");
        }
    }

    #[wasm_bindgen_test]
    async fn the_text_goes_as_it_is() {
        shell("return Promise.resolve(true);");
        assert_eq!(save().await, Ok(true));
        let asked = Reflect::get(&js_sys::global(), &"asked".into());
        let asked = asked.and_then(|asked| JSON::stringify(&asked));
        assert_eq!(
            asked.ok().and_then(|asked| asked.as_string()).as_deref(),
            Some(
                "[\"save_file\",{\"name\":\"a.csv\",\"mime\":\"text/csv\",\"text\":\"\u{feff}Ação\\n1\"}]"
            )
        );
    }
}
