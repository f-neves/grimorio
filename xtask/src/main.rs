//! Tarefas do repositório, chamadas por `cargo xtask <comando>`.
//!
//! - `scan`: varre arquivos versionados e commits atrás do que não pode entrar
//!   no repositório.

mod scan;

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args != ["scan"] {
        eprintln!("uso: cargo xtask scan");
        return ExitCode::from(2);
    }
    match scan::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("erro: {msg}");
            ExitCode::FAILURE
        }
    }
}
