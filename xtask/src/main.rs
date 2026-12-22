//! Tarefas do repositório, chamadas por `cargo xtask <comando>`.
//!
//! - `scan`: varre arquivos versionados e commits atrás do que não pode entrar
//!   no repositório.
//! - `wasm <dist>`: confere o tamanho e as extensões do WebAssembly do site
//!   montado.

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
        _ => {
            eprintln!("uso: cargo xtask scan | wasm <dist>");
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
