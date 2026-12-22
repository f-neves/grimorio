//! Prova 2: scanner com a câmera atrás do WebView.

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_card_scanner::init())
        .run(tauri::generate_context!())
        .expect("o Tauri não iniciou");
}
