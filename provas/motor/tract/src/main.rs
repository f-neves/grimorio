//! Os dois modelos no tract, em ponto flutuante, com o formato de entrada fixo.

#[path = "../../comum/io.rs"]
mod io;

use std::time::Instant;

use tract_onnx::prelude::*;

fn main() -> Result<(), io::Failure> {
    let args = io::args()?;
    let [batch, channels, height, width] = io::shape_of(&args.kind)?;

    let start = Instant::now();
    // O arquivo do PaddleOCR traz dimensões com fração, que o tract lê errado (issue 2724).
    // Sem o `value_info`, o formato vem só da entrada declarada abaixo.
    let model = tract_onnx::onnx()
        .with_ignore_value_info(true)
        .model_for_path(&args.model)?
        .with_input_fact(0, f32::fact([batch, channels, height, width]).into())?
        .into_optimized()?
        .into_runnable()?;
    let load = start.elapsed().as_secs_f64() * 1000.0;

    let mut times = Vec::new();
    for input in &args.inputs {
        let (shape, data) = io::read(input)?;
        let tensor = Tensor::from_shape(&shape, &data)?;
        let (outputs, ms) = io::timed(|| Ok(model.run(tvec!(tensor.clone().into()))?))?;
        let view = outputs[0].to_plain_array_view::<f32>()?;
        let values: Vec<f32> = view.iter().copied().collect();
        io::write(&args.out, input, view.shape(), &values)?;
        times.push(ms);
    }
    println!(
        "tract {} carga {load:.1} ms, {} entradas, mediana {:.3} ms",
        args.kind,
        times.len(),
        io::median(&mut times)
    );
    Ok(())
}
