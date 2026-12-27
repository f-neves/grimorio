//! Entrega um arquivo à pessoa, pelos downloads do navegador.

use std::time::Duration;

use js_sys::Array;
use leptos::prelude::{document, set_timeout};
use wasm_bindgen::{JsCast, prelude::JsValue};
use web_sys::{Blob, BlobPropertyBag, HtmlAnchorElement, Url};

/// Quanto o endereço do arquivo vale depois do pedido.
const KEEP: Duration = Duration::from_secs(60);

/// O navegador não conta se a pessoa ficou com ele: `true` é só que o pedido saiu.
pub(crate) fn download(name: &str, mime: &str, text: &str) -> Result<bool, String> {
    let sent = || -> Result<(), JsValue> {
        let options = BlobPropertyBag::new();
        options.set_type(mime);
        let parts = Array::of1(&text.into());
        let file = Blob::new_with_str_sequence_and_options(&parts, &options)?;
        let address = Url::create_object_url_with_blob(&file)?;
        let link: HtmlAnchorElement = document().create_element("a")?.unchecked_into();
        link.set_href(&address);
        link.set_download(name);
        link.click();
        set_timeout(
            move || {
                let _ = Url::revoke_object_url(&address);
            },
            KEEP,
        );
        Ok(())
    };
    match sent() {
        Ok(()) => Ok(true),
        Err(error) => {
            leptos::logging::error!("exportar: {error:?}");
            Err("O navegador não deixou baixar o arquivo.".to_owned())
        }
    }
}
