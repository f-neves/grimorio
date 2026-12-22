//! Prepara o Tauri, só quando o alvo é o Android.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        // O Tauri lê esta pasta ao compilar, mesmo numa conferência sem as telas.
        let _ = std::fs::create_dir_all("dist");
        tauri_build::build();
    }
}
