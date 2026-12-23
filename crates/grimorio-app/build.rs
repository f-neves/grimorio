//! Prepara o Tauri, só quando o alvo é o Android.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        // O Tauri lê esta pasta ao compilar, mesmo numa conferência sem as telas.
        let _ = std::fs::create_dir_all("dist");
        tauri_build::build();
    }
    // O `tools/split` precisa das relocações para separar a página publicada.
    let is_wasm = std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32");
    if is_wasm && std::env::var("PROFILE").as_deref() == Ok("release") {
        println!("cargo::rustc-link-arg-bin=page=--emit-relocs");
    }
}
