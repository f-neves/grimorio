//! Lê os dados em massa do Scryfall (`all_cards`) na entrada padrão, já descomprimidos, e
//! grava o índice de nomes e, se pedido, o de impressões.
//!
//! Uso: `grimorio-index <arquivo novo> <updated_at> [<arquivo novo das impressões>
//! <lista de edições do Scryfall, em JSON>]`

use std::error::Error;
use std::fs::read_to_string;
use std::io::{BufRead, stdin};
use std::path::Path;
use std::process::ExitCode;

use grimorio_index::{Index, check};

/// Menos cartas que isto é dado cortado no meio. Em 22/12/2026 eram cerca de 34 mil.
const LEAST: usize = 30_000;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (path, updated_at, prints) = match &args[..] {
        [path, updated_at] => (path, updated_at, None),
        [path, updated_at, prints, sets] => {
            (path, updated_at, Some((Path::new(prints), Path::new(sets))))
        }
        _ => {
            eprintln!(
                "uso: grimorio-index <arquivo novo> <updated_at> [<das impressões> <edições>]"
            );
            return ExitCode::from(2);
        }
    };
    match run(Path::new(path), updated_at, prints) {
        Ok(index) => {
            println!("{} cartas em {path}", index.len());
            if let Some((prints, _)) = prints {
                println!("{} impressões em {}", index.prints(), prints.display());
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("erro: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(
    path: &Path,
    updated_at: &str,
    prints: Option<(&Path, &Path)>,
) -> Result<Index, Box<dyn Error>> {
    if path.exists() || prints.is_some_and(|(prints, _)| prints.exists()) {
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
    if let Some((prints, sets)) = prints {
        index.read_sets(&read_to_string(sets)?)?;
        index.write_prints(prints)?;
    }
    Ok(index)
}
