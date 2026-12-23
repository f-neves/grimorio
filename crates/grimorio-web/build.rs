//! Marca a montagem com um resumo do que define as mensagens entre a página e o
//! worker. Os dois saem da mesma montagem com a mesma marca, e um tipo mudado muda
//! a marca sem ninguém ter de lembrar.

use std::path::{Path, PathBuf};
use std::{env, fs, io};

const SOURCES: [&str; 5] = [
    "../grimorio-core/src",
    "../grimorio-calls/src",
    "src/envelope.rs",
    "src/lib.rs",
    "store-worker-loader.js",
];

fn main() -> io::Result<()> {
    let mut files = Vec::new();
    for source in SOURCES {
        println!("cargo::rerun-if-changed={source}");
        collect(Path::new(source), &mut files)?;
    }
    files.sort();
    // FNV-1a: basta que textos diferentes deem marcas diferentes.
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for file in files {
        for byte in fs::read(file)? {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    println!("cargo::rustc-env=GRIMORIO_PROTOCOL={hash:016x}");
    // O `tools/split` precisa das relocações para separar a página publicada.
    let is_wasm = env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32");
    if is_wasm && env::var("PROFILE").as_deref() == Ok("release") {
        println!("cargo::rustc-link-arg-bin=grimorio-web=--emit-relocs");
    }
    Ok(())
}

fn collect(path: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    if path.is_dir() {
        for entry in fs::read_dir(path)? {
            collect(&entry?.path(), files)?;
        }
    } else {
        files.push(path.to_owned());
    }
    Ok(())
}
