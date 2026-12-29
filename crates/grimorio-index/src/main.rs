//! Lê os dados em massa do Scryfall (`all_cards`) na entrada padrão, já descomprimidos, e
//! grava o índice de nomes e, se pedido, o de impressões.
//!
//! Uso: `grimorio-index <arquivo novo> <updated_at> [<arquivo novo das impressões>]`

use std::error::Error;
use std::io::{BufRead, stdin};
use std::path::Path;
use std::process::ExitCode;

use grimorio_index::{Index, check, old_sets};

/// Menos cartas que isto é dado cortado no meio. Em 22/12/2026 eram cerca de 34 mil.
const LEAST: usize = 30_000;
/// O mesmo para o arquivo das impressões. Em 24/12/2026 eram 104.554, 8.544 e 3.349. A ficha com mais
/// de um nome conta uma vez.
const LEAST_PRINTS: [(&str, usize); 3] = [
    ("impressões", 95_000),
    ("impressões de promos", 7_500),
    ("fichas", 3_000),
];

/// As edições só de cartas de antes do rodapé moderno, em 28/12/2026. Outro número não impede nada:
/// alguém confere se a mudança é dos dados. As doze com carta de 2014 têm o rodapé antigo
/// nas imagens vistas: todas da `j14` e duas de cada outra. Em nenhuma há carta moderna noutro idioma: as três alemãs que o Scryfall diz de moldura
/// 2015 (`chk` 93 e 131, `bok` 3) têm a antiga.
const OLD_SETS: u32 = 240;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (path, updated_at, prints) = match &args[..] {
        [path, updated_at] => (path, updated_at, None),
        [path, updated_at, prints] => (path, updated_at, Some(Path::new(prints))),
        _ => {
            eprintln!("uso: grimorio-index <arquivo novo> <updated_at> [<das impressões>]");
            return ExitCode::from(2);
        }
    };
    match run(Path::new(path), updated_at, prints) {
        Ok(index) => {
            println!("{} cartas em {path}", index.len());
            if let Some(prints) = prints {
                let [all, promos, tokens] = index.prints();
                let shown = prints.display();
                println!("{all} impressões ({promos} de promos) e {tokens} fichas em {shown}");
                for (look, times) in index.strange_looks() {
                    println!(
                        "::warning::aparência que o programa não conhece: {look}, {times} vezes"
                    );
                }
                match old_sets(prints) {
                    Ok(OLD_SETS) => {}
                    Ok(found) => println!(
                        "::warning::edições só de cartas antigas, para a regra da proxy: {found}, e eram {OLD_SETS}"
                    ),
                    Err(error) => println!("::warning::edições antigas sem contar: {error}"),
                }
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("erro: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(path: &Path, updated_at: &str, prints: Option<&Path>) -> Result<Index, Box<dyn Error>> {
    if path.exists() || prints.is_some_and(Path::exists) {
        return Err("o arquivo já existe".into());
    }
    let mut index = Index::new(updated_at);
    if prints.is_some() {
        index = index.with_prints();
    }
    for line in stdin().lock().lines() {
        index.read_line(&line?)?;
    }
    index.finish()?;
    if index.len() < LEAST {
        return Err(format!("só {} cartas: os dados vieram cortados", index.len()).into());
    }
    for ((what, least), found) in LEAST_PRINTS.into_iter().zip(index.prints()) {
        if prints.is_some() && found < least {
            return Err(format!("só {found} {what}: os dados vieram cortados").into());
        }
    }
    index.write(path)?;
    check(path)?;
    if let Some(prints) = prints {
        index.write_prints(prints)?;
    }
    Ok(index)
}
