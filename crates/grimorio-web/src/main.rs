//! Entrada do site: monta as telas do `grimorio-ui` na página.

fn main() {
    // Sem isto, um pânico aparece no console só como "unreachable".
    std::panic::set_hook(Box::new(|info| leptos::logging::error!("{info}")));
    leptos::mount::mount_to_body(grimorio_ui::App);
}
