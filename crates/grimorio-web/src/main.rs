//! Entrada do site: monta as telas do `grimorio-ui` na página.

fn main() {
    leptos::mount::mount_to_body(grimorio_ui::App);
}
