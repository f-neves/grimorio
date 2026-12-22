//! Entrada das telas no `WebView` do aplicativo, montada pelo trunk.

#[cfg(target_arch = "wasm32")]
mod link;

#[cfg(target_arch = "wasm32")]
fn main() {
    use std::rc::Rc;

    use grimorio_core::decks::DeckStore;
    use leptos::prelude::*;

    // Sem isto, um pânico aparece no console só como "unreachable".
    std::panic::set_hook(Box::new(|info| leptos::logging::error!("{info}")));
    let (decks, _) = link::open();
    let decks: Rc<dyn DeckStore> = Rc::new(decks);
    mount_to_body(move || view! { <grimorio_ui::App decks=Some(decks)/> });
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {}
