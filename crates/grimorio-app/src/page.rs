//! Entrada das telas no `WebView` do aplicativo, montada pelo trunk.

#[cfg(target_arch = "wasm32")]
fn main() {
    use leptos::prelude::*;

    // Sem isto, um pânico aparece no console só como "unreachable".
    std::panic::set_hook(Box::new(|info| leptos::logging::error!("{info}")));
    // O banco do aplicativo ainda não está ligado às telas.
    mount_to_body(|| view! { <grimorio_ui::App stores=None/> });
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {}
