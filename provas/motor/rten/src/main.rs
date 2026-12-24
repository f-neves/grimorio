//! Os dois modelos no rten, em ponto flutuante.

#[path = "../../comum/io.rs"]
mod io;

use std::time::Instant;

use rten::{Model, Value};

fn main() -> Result<(), io::Failure> {
    let args = io::args()?;
    let expected = io::shape_of(&args.kind)?;

    let start = Instant::now();
    let model = Model::load_file(&args.model)?;
    let load = start.elapsed().as_secs_f64() * 1000.0;

    let mut times = Vec::new();
    for input in &args.inputs {
        let (shape, data) = io::read(input)?;
        if shape != expected {
            return Err(format!("{}: formato {shape:?}", input.display()).into());
        }
        let (output, ms) = io::timed(|| {
            let value = Value::from_shape(shape.as_slice(), data.clone())?;
            Ok(model.run_one(value.into(), None)?)
        })?;
        // O leitor de texto devolve [lote, passos, letras]; a rede da arte, [lote, 256].
        let (out_shape, values): (Vec<usize>, Vec<f32>) = if args.kind == "rec" {
            let (shape, values) = output.into_shape_vec::<f32, 3>()?;
            (shape.to_vec(), values)
        } else {
            let (shape, values) = output.into_shape_vec::<f32, 2>()?;
            (shape.to_vec(), values)
        };
        io::write(&args.out, input, &out_shape, &values)?;
        times.push(ms);
    }
    println!(
        "rten {} carga {load:.1} ms, {} entradas, mediana {:.3} ms",
        args.kind,
        times.len(),
        io::median(&mut times)
    );
    Ok(())
}
