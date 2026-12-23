//! Separa o WebAssembly da página: `divisao <entrada.wasm> <principal.wasm> <pasta> <js principal>`.

use std::{env, path::Path};

fn main() -> eyre::Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    let [input, main, dir, module] = args.as_slice() else {
        eyre::bail!("uso: divisao <entrada.wasm> <principal.wasm> <pasta> <js principal>");
    };
    let wasm = std::fs::read(input)?;
    let mut options = wasm_split_cli_support::Options::new(&wasm);
    options.output_dir = Path::new(dir);
    options.main_out_path = Path::new(main);
    options.main_module = module;
    let split = wasm_split_cli_support::transform(options)?;
    for (name, files) in split.prefetch_map {
        println!("{name}: {}", files.join(", "));
    }
    Ok(())
}
