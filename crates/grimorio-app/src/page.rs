//! Entrada das telas no `WebView` do aplicativo, montada pelo trunk.

#[cfg(target_arch = "wasm32")]
mod link;

#[cfg(target_arch = "wasm32")]
mod cards;

#[cfg(target_arch = "wasm32")]
mod prints;

#[cfg(target_arch = "wasm32")]
mod reader;

#[cfg(target_arch = "wasm32")]
mod save;

#[cfg(target_arch = "wasm32")]
fn main() {
    use std::rc::Rc;

    use grimorio_ui::{Advice, LoadCards, Stores};
    use leptos::prelude::*;

    // Sem isto, um pânico aparece no console só como "unreachable".
    std::panic::set_hook(Box::new(|info| leptos::logging::error!("{info}")));
    let (decks, access) = link::open();
    let prints = prints::keep_prints(&decks, &access);
    let ours = decks.clone();
    let backups = decks.clone();
    let collection = decks.clone();
    let imports = decks.clone();
    let cards: LoadCards = Rc::new(move || {
        let decks = ours.clone();
        Box::pin(async move { cards::card_search(&decks).await })
    });
    let searches = Rc::clone(&cards);
    let stores = Stores {
        decks: Rc::new(decks),
        access: Rc::new(access),
        cards,
        backups: Rc::new(move || {
            let store = backups.clone();
            Box::pin(async move { cards::backup_store(&store).await })
        }),
        collection: Rc::new(move || {
            let store = collection.clone();
            Box::pin(async move { cards::collection_store(&store).await })
        }),
        imports: Rc::new(move || {
            let store = imports.clone();
            Box::pin(async move { cards::import_stores(&store).await })
        }),
        save: Rc::new(|name, mime, text| Box::pin(save::save_file(name, mime, text))),
        advice: Advice {
            update: "Atualize o aplicativo.",
            restart: "Se continuar assim, feche o aplicativo e abra de novo.",
            unreached: "Tente de novo. Se continuar assim, feche o aplicativo e abra de novo.",
            saved: "O arquivo foi salvo.",
        },
        scan: Some(Rc::new(move || {
            let (cards, prints) = (Rc::clone(&searches), prints.clone());
            Box::pin(reader::scan_stores(cards, prints))
        })),
    };
    mount_to_body(move || view! { <grimorio_ui::App stores=Some(stores)/> });
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {}
