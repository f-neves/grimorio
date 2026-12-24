//! Sem motor nenhum: lê as entradas e as devolve. Serve de base para medir quanto
//! cada motor soma ao programa.

#[path = "../../comum/io.rs"]
mod io;

fn main() -> Result<(), io::Failure> {
    let args = io::args()?;
    let shape = io::shape_of(&args.kind)?;
    let mut times = Vec::new();
    for input in &args.inputs {
        let (found, data) = io::read(input)?;
        if found != shape {
            return Err(format!("{}: formato {found:?}", input.display()).into());
        }
        let (copy, ms) = io::timed(|| Ok(data.clone()))?;
        io::write(&args.out, input, &found, &copy)?;
        times.push(ms);
    }
    println!("base {} {} entradas, mediana {:.3} ms", args.kind, times.len(), io::median(&mut times));
    Ok(())
}
