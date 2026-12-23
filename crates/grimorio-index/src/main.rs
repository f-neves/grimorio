//! Lê os dados em massa do Scryfall (`all_cards`) na entrada padrão, já descomprimidos, e
//! grava o índice de nomes.
//!
//! Uso: `grimorio-index <arquivo novo> <updated_at>`

use std::error::Error;
use std::io::{BufRead, stdin};
use std::path::Path;
use std::process::ExitCode;

use grimorio_index::{Index, check};

/// Menos cartas que isto é dado cortado no meio. Em 22/12/2026 eram cerca de 34 mil.
const LEAST: usize = 30_000;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [path, updated_at] = &args[..] else {
        eprintln!("uso: grimorio-index <arquivo novo> <updated_at>");
        return ExitCode::from(2);
    };
    match run(Path::new(path), updated_at) {
        Ok(cards) => {
            println!("{cards} cartas em {path}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("erro: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(path: &Path, updated_at: &str) -> Result<usize, Box<dyn Error>> {
    if path.exists() {
        return Err("o arquivo já existe".into());
    }
    let mut index = Index::new(updated_at);
    for line in stdin().lock().lines() {
        index.read_line(&line?)?;
    }
    if index.len() < LEAST {
        return Err(format!("só {} cartas: os dados vieram cortados", index.len()).into());
    }
    index.write(path)?;
    check(path)?;
    Ok(index.len())
}
