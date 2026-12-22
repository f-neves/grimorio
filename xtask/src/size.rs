//! Teto de tamanho do WebAssembly do site (ADR 0002).

use std::ffi::OsStr;
use std::path::Path;

/// Soma dos `.wasm` do `dist/`, em bytes. A regra é a medida do CI mais 2%,
/// arredondada para cima ao milhar. Subir o teto é mudança à parte, com o motivo
/// no commit.
const MAX_WASM_BYTES: u64 = 216_000;

/// Mede o `dist/` e falha se o WebAssembly passar do teto.
pub(crate) fn run(dist: &Path) -> Result<(), String> {
    let size = wasm_bytes(dist).map_err(|e| format!("{}: {e}", dist.display()))?;
    println!("{}", check(size, MAX_WASM_BYTES)?);
    Ok(())
}

fn wasm_bytes(dir: &Path) -> std::io::Result<u64> {
    let mut total = 0;
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            total += wasm_bytes(&path)?;
        } else if path.extension() == Some(OsStr::new("wasm")) {
            total += entry.metadata()?.len();
        }
    }
    Ok(total)
}

fn check(size: u64, max: u64) -> Result<String, String> {
    if size == 0 {
        return Err("nenhum WebAssembly no dist/".to_owned());
    }
    if size > max {
        return Err(format!(
            "o WebAssembly tem {size} bytes e passou {} do teto de {max}. Se o aumento se justifica, o teto novo pela regra é {}, em xtask/src/size.rs",
            size - max,
            ceiling(size),
        ));
    }
    Ok(format!("WebAssembly: {size} bytes, teto de {max}"))
}

/// A medida mais 2%, arredondada para cima ao milhar.
fn ceiling(size: u64) -> u64 {
    (size * 102).div_ceil(100_000) * 1000
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ceiling_is_two_percent_rounded_up() {
        assert_eq!(ceiling(100_000), 102_000);
        assert_eq!(ceiling(100_001), 103_000);
        assert_eq!(ceiling(1), 1000);
    }

    #[test]
    fn only_above_the_ceiling_fails_and_says_by_how_much() {
        assert!(check(1000, 1000).is_ok());
        let error = check(1001, 1000).unwrap_err();
        assert!(
            error.contains("1001 bytes e passou 1 do teto de 1000"),
            "{error}"
        );
    }

    #[test]
    fn a_build_without_webassembly_fails() {
        assert!(check(0, 1000).is_err());
    }

    #[test]
    fn every_webassembly_counts_and_nothing_else() {
        let id = format!("size-{}", std::process::id());
        let dir = std::env::temp_dir().join(id);
        std::fs::create_dir_all(dir.join("area")).unwrap();
        std::fs::write(dir.join("a.wasm"), [0; 10]).unwrap();
        std::fs::write(dir.join("area/b.wasm"), [0; 5]).unwrap();
        std::fs::write(dir.join("a.js"), [0; 100]).unwrap();
        let total = wasm_bytes(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(total.unwrap(), 15);
    }
}
