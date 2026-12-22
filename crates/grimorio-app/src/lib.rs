//! O aplicativo Android: a casca do Tauri que mostra as telas do `grimorio-ui`
//! num `WebView`. As telas entram pelo binário `page`, em WebAssembly.

#[cfg(target_os = "android")]
#[tauri::mobile_entry_point]
#[expect(clippy::expect_used, reason = "sem o Tauri não há tela para o erro")]
fn run() {
    tauri::Builder::default()
        .run(tauri::generate_context!())
        .expect("o Tauri não abriu");
}
