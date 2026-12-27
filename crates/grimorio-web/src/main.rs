//! Entrada do site: monta as telas do `grimorio-ui` na página.

#[cfg(all(not(debug_assertions), target_arch = "wasm32"))]
mod cards;
#[cfg(debug_assertions)]
mod memory;
#[cfg(all(not(debug_assertions), target_arch = "wasm32"))]
mod save;

use grimorio_ui::Advice;
use leptos::prelude::*;

const ADVICE: Advice = Advice {
    update: "Recarregue a página para atualizar.",
    restart: "Se continuar assim, feche as outras abas do Grimório e recarregue esta.",
    unreached: "Confira a internet e tente de novo.",
    saved: "O arquivo foi para o navegador. Se não aparecer nos downloads, exporte de novo.",
};

fn main() {
    // Sem isto, um pânico aparece no console só como "unreachable".
    std::panic::set_hook(Box::new(|info| leptos::logging::error!("{info}")));
    // Na montagem de desenvolvimento, um banco de mentira que falha quando se pede.
    #[cfg(debug_assertions)]
    let stores = Some(memory::stores(ADVICE));
    #[cfg(all(not(debug_assertions), target_arch = "wasm32"))]
    let stores = {
        use std::rc::Rc;

        let (decks, access) = grimorio_web::page::open();
        let ours = decks.clone();
        let backups = decks.clone();
        let collection = decks.clone();
        let imports = decks.clone();
        Some(grimorio_ui::Stores {
            decks: Rc::new(decks),
            access: Rc::new(access),
            cards: Rc::new(move || {
                let decks = ours.clone();
                Box::pin(async move { cards::card_search(&decks).await })
            }),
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
            save: Rc::new(|name, mime, text| {
                Box::pin(std::future::ready(save::download(&name, mime, &text)))
            }),
            advice: ADVICE,
            // O site não lê cartas.
            scan: None,
        })
    };
    // Fora do navegador só se confere que compila.
    #[cfg(all(not(debug_assertions), not(target_arch = "wasm32")))]
    let stores = None;
    mount_to_body(move || view! { <grimorio_ui::App stores/> });
}
