//! Prepara o Tauri, só quando o alvo é o Android, e diz à página de onde vêm os índices.

use serde_json::Value;

/// O outro endereço da política de rede, que não é o do site.
const SCRYFALL: &str = "https://api.scryfall.com";

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        // O Tauri lê esta pasta ao compilar, mesmo numa conferência sem as telas.
        let _ = std::fs::create_dir_all("dist");
        tauri_build::build();
        // A tabela de endereços da biblioteca, em formato compacto, poupa uns 590 kB no APK. Este o
        // Android lê desde o 6. O `relr`, menor ainda, só desde o 9, e o aplicativo abre no 8.
        println!("cargo::rustc-link-arg-cdylib=-Wl,--pack-dyn-relocs=android");
    }
    // O `tools/split` precisa das relocações para separar a página publicada.
    let is_wasm = std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32");
    if is_wasm {
        println!("cargo::rerun-if-changed=tauri.conf.json");
        println!("cargo::rustc-env=GRIMORIO_SITE={}", site());
    }
    if is_wasm && std::env::var("PROFILE").as_deref() == Ok("release") {
        println!("cargo::rustc-link-arg-bin=page=--emit-relocs");
    }
}

/// O endereço do site está só na política de rede do aplicativo: o que ela não libera não se baixa.
#[expect(clippy::expect_used, reason = "sem o endereço não há o que montar")]
fn site() -> String {
    let config = std::fs::read_to_string("tauri.conf.json").expect("falta o tauri.conf.json");
    let config: Value = serde_json::from_str(&config).expect("não se lê o tauri.conf.json");
    let allowed = &config["app"]["security"]["csp"]["connect-src"];
    let allowed = allowed.as_str().expect("a política não tem connect-src");
    let mut sites = allowed.split_whitespace();
    let site = sites.find(|one| one.starts_with("https://") && *one != SCRYFALL);
    site.expect("o connect-src não tem o endereço do site")
        .to_owned()
}
