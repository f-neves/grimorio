//! Entrada das telas no `WebView` do aplicativo, montada pelo trunk.

#[cfg(target_arch = "wasm32")]
mod link;

#[cfg(target_arch = "wasm32")]
fn main() {
    use std::rc::Rc;

    use grimorio_scryfall::{Fetch, Scryfall};
    use grimorio_ui::{Advice, Stores};
    use leptos::prelude::*;

    // Sem isto, um pânico aparece no console só como "unreachable".
    std::panic::set_hook(Box::new(|info| leptos::logging::error!("{info}")));
    let (decks, access) = link::open();
    // Enquanto a política do `tauri.conf.json` não libera a rede, só acha o que o
    // aparelho já viu, e o índice de nomes não se baixa.
    let ours = Rc::new(decks.clone());
    let cards = Scryfall::new(Rc::new(Fetch), ours.clone(), ours);
    let stores = Stores {
        decks: Rc::new(decks),
        access: Rc::new(access),
        cards: Rc::new(cards),
        advice: Advice {
            update: "Atualize o aplicativo.",
            restart: "Se continuar assim, feche o aplicativo e abra de novo.",
        },
    };
    mount_to_body(move || view! { <grimorio_ui::App stores=Some(stores)/> });
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {}
