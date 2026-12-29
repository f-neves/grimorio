//! Tarefas do repositório, chamadas por `cargo xtask <comando>`.
//!
//! - `scan`: varre arquivos versionados e commits atrás do que não pode entrar
//!   no repositório. Confere também que só a passagem do quadro da câmera pode pedir `unsafe`.
//! - `wasm <dist>`: confere o tamanho e as extensões do WebAssembly do site
//!   ou do aplicativo montado.
//! - `account`: confere, antes da montagem, o endereço e a chave da conta que entram nela.
//! - `account <tauri.conf.json> <saída>`: o mesmo, e escreve o que muda na política de
//!   segurança do aplicativo.
//! - `keys <dist>`: confere que o que foi montado não leva chave secreta da conta.

mod account;
mod keys;
mod lints;
#[path = "../../crates/grimorio-supabase/src/public.rs"]
mod public;
mod scan;
mod wasm;

use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args[..] {
        ["scan"] => scan::run(),
        ["wasm", dist] => wasm::run(Path::new(dist)),
        ["account"] => account::check(),
        ["account", tauri, out] => account::policy(Path::new(tauri), Path::new(out)),
        ["keys", dist] => keys::run(Path::new(dist)),
        _ => {
            eprintln!(
                "uso: cargo xtask scan | wasm <dist> | account [<tauri.conf.json> <saída>] | keys <dist>"
            );
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("erro: {msg}");
            ExitCode::FAILURE
        }
    }
}
