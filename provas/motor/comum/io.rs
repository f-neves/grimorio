//! Tensores em arquivo, iguais para os três programas e para o Python:
//! quantas dimensões (u32), cada dimensão (u32) e os valores (f32), tudo em little-endian.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

pub type Failure = Box<dyn std::error::Error>;

pub struct Args {
    pub kind: String,
    pub model: PathBuf,
    pub inputs: Vec<PathBuf>,
    pub out: PathBuf,
}

/// `<rec|embed> <modelo.onnx> <pasta de entrada> <pasta de saída>`
pub fn args() -> Result<Args, Failure> {
    let args: Vec<String> = std::env::args().collect();
    let [_, kind, model, input, out] = args.as_slice() else {
        return Err("uso: <rec|embed> <modelo.onnx> <entrada> <saida>".into());
    };
    let mut inputs: Vec<PathBuf> = fs::read_dir(input)?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|end| end == "bin"))
        .collect();
    inputs.sort();
    if inputs.is_empty() {
        return Err(format!("nenhuma entrada em {input}").into());
    }
    fs::create_dir_all(out)?;
    Ok(Args {
        kind: kind.clone(),
        model: model.into(),
        inputs,
        out: out.into(),
    })
}

/// O formato de entrada de cada modelo: lote, canais, altura e largura.
pub fn shape_of(kind: &str) -> Result<[usize; 4], Failure> {
    match kind {
        "rec" => Ok([1, 3, 48, 320]),
        "embed" => Ok([1, 3, 448, 320]),
        other => Err(format!("modelo desconhecido: {other}").into()),
    }
}

pub fn read(path: &Path) -> Result<(Vec<usize>, Vec<f32>), Failure> {
    let bytes = fs::read(path)?;
    let word = |at: usize| -> Result<u32, Failure> {
        let part = bytes.get(at * 4..at * 4 + 4).ok_or("arquivo curto")?;
        Ok(u32::from_le_bytes([part[0], part[1], part[2], part[3]]))
    };
    let dims = word(0)? as usize;
    let mut shape = Vec::with_capacity(dims);
    for at in 0..dims {
        shape.push(word(1 + at)? as usize);
    }
    let start = (1 + dims) * 4;
    let data: Vec<f32> = bytes[start..]
        .chunks_exact(4)
        .map(|part| f32::from_le_bytes([part[0], part[1], part[2], part[3]]))
        .collect();
    if data.len() != shape.iter().product::<usize>() {
        return Err(format!("{}: tamanho não bate com o formato", path.display()).into());
    }
    Ok((shape, data))
}

pub fn write(folder: &Path, input: &Path, shape: &[usize], data: &[f32]) -> Result<(), Failure> {
    let mut bytes = Vec::with_capacity((1 + shape.len() + data.len()) * 4);
    bytes.extend((shape.len() as u32).to_le_bytes());
    for side in shape {
        bytes.extend((*side as u32).to_le_bytes());
    }
    for value in data {
        bytes.extend(value.to_le_bytes());
    }
    let name = input.file_name().ok_or("entrada sem nome")?;
    fs::write(folder.join(name), bytes)?;
    Ok(())
}

/// Roda três vezes e devolve a última saída com o menor tempo, em milissegundos.
pub fn timed<T>(mut run: impl FnMut() -> Result<T, Failure>) -> Result<(T, f64), Failure> {
    let mut best = f64::MAX;
    let mut last = None;
    for _ in 0..3 {
        let start = Instant::now();
        last = Some(run()?);
        best = best.min(start.elapsed().as_secs_f64() * 1000.0);
    }
    Ok((last.ok_or("não rodou")?, best))
}

/// Mediana dos tempos, para a linha de resumo.
pub fn median(times: &mut [f64]) -> f64 {
    times.sort_by(f64::total_cmp);
    times[times.len() / 2]
}
