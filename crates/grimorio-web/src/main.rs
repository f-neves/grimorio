//! Entrada do site: monta as telas do `grimorio-ui` na página.

#[cfg(debug_assertions)]
mod memory;

use leptos::prelude::*;

fn main() {
    // Sem isto, um pânico aparece no console só como "unreachable".
    std::panic::set_hook(Box::new(|info| leptos::logging::error!("{info}")));
    #[cfg(debug_assertions)]
    let decks = Some(memory::store());
    #[cfg(not(debug_assertions))]
    let decks = None;
    mount_to_body(move || view! { <grimorio_ui::App decks/> });
}
