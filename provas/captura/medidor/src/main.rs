//! Mede no aparelho o leitor de texto, a rede da arte e a busca, com o motor do `engine.rs`.
//!
//! O aplicativo o roda como um programa à parte, uma vez por medida: assim o pico de memória é
//! só daquela medida, e a primeira leitura é mesmo a primeira. Sai uma linha, com tempos em
//! milissegundos e memória em KB. O texto lido nunca sai.
//!
//!   medidor rede <modelo.onnx> <recortes.bin> <altura> <largura> <voltas>
//!   medidor busca <vetores> <voltas>

use std::error::Error;
use std::hint::black_box;
use std::io::Write;
use std::time::Instant;

use engine::Engine;

mod engine;

const SIDES: usize = 256;

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["rede", model, inputs, height, width, laps] => {
            net(model, inputs, height.parse()?, width.parse()?, laps.parse()?)
        }
        ["busca", vectors, laps] => search(vectors.parse()?, laps.parse()?),
        _ => Err("uso: medidor rede <modelo> <recortes> <altura> <largura> <voltas> | busca <vetores> <voltas>".into()),
    }
}

/// Os recortes vêm seguidos no arquivo: três canais de `altura` por `largura`, um byte por ponto.
fn net(
    model: &str,
    inputs: &str,
    height: usize,
    width: usize,
    laps: usize,
) -> Result<(), Box<dyn Error>> {
    let bytes = std::fs::read(inputs)?;
    let size = 3 * height * width;
    let crops: Vec<&[u8]> = bytes.chunks_exact(size).collect();
    if crops.is_empty() {
        return Err("nenhum recorte".into());
    }
    let start = Instant::now();
    let shape = [1, 3, height, width];
    let model = Engine::load(model, shape)?;
    let load = ms(start);

    // Todos os recortes contam, mesmo quando são mais que as voltas pedidas.
    let laps = laps.max(crops.len());
    let mut check = Check::default();
    // Só o CI pede: os números da rede, inteiros, para comparar um motor com o outro.
    let mut dump = std::env::var_os("MEDIDOR_VALORES")
        .map(std::fs::File::create)
        .transpose()?;
    let mut first = 0.0;
    let mut times = Vec::with_capacity(laps);
    for lap in 0..=laps {
        let crop = crops[lap % crops.len()];
        let start = Instant::now();
        // A conta dos pontos entra no tempo: o produto também a faz.
        let pixels: Vec<f32> = crop
            .iter()
            .map(|&point| f32::from(point) / 127.5 - 1.0)
            .collect();
        let output = black_box(model.run(shape, pixels)?);
        // A primeira conta à parte: é a que a pessoa sente ao abrir a câmera.
        if lap == 0 {
            first = ms(start)
        } else {
            times.push(ms(start))
        }
        // Fora do relógio: tempo bom de uma conta errada não vale nada.
        let values = Engine::read(output)?;
        if values.is_empty() || values.iter().any(|value| !value.is_finite()) {
            return Err(format!("a rede devolveu valor inválido no recorte {lap}").into());
        }
        if lap < crops.len() {
            check.add(&values, width);
            if let Some(dump) = &mut dump {
                for value in &values {
                    dump.write_all(&value.to_le_bytes())?;
                }
            }
        }
    }
    let Check { sum, peaks } = check;
    report(
        &format!("carga={load:.1} primeira={first:.1} soma={sum:.2} picos={peaks:016x}"),
        &mut times,
    )
}

/// O resumo do que a rede respondeu em todos os recortes, para comparar um motor com o outro no
/// mesmo arquivo. O leitor de texto escolhe uma letra por passo; o resumo é dessas escolhas, e o
/// texto não se recupera dele.
#[derive(Default)]
struct Check {
    sum: f64,
    peaks: u64,
}

/// Quantas letras o leitor conhece, em cada tamanho. Outra rede conta como um passo só.
const LETTERS: [usize; 2] = [18_710, 6_906];

impl Check {
    fn add(&mut self, values: &[f32], width: usize) {
        // Ao quadrado: as notas do leitor somam 1 em cada passo, e a soma simples daria sempre igual.
        self.sum += values
            .iter()
            .map(|&value| f64::from(value).powi(2))
            .sum::<f64>();
        let row = LETTERS
            .into_iter()
            // Um passo a cada 8 pontos de largura.
            .find(|letters| values.len() == width / 8 * letters)
            .unwrap_or(values.len());
        for step in values.chunks_exact(row) {
            let peak = step
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(b.1))
                .map_or(0, |(at, _)| at as u64);
            self.peaks = (self.peaks ^ peak)
                .wrapping_mul(0x0100_0000_01b3)
                .rotate_left(5);
        }
    }
}

/// Varredura simples: o produto escalar de um vetor contra todos, em inteiros de 8 bits.
fn search(vectors: usize, laps: usize) -> Result<(), Box<dyn Error>> {
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut random = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed.to_le_bytes()[0].cast_signed()
    };
    let index: Vec<i8> = (0..vectors * SIDES).map(|_| random()).collect();
    let mut times = Vec::with_capacity(laps);
    for lap in 0..laps {
        // O vetor procurado sai do próprio índice, então a resposta certa é conhecida.
        let wanted = (lap * 7919) % vectors;
        let query = &index[wanted * SIDES..(wanted + 1) * SIDES];
        let start = Instant::now();
        let best = index
            .chunks_exact(SIDES)
            .enumerate()
            .map(|(at, row)| (dot(query, row), at))
            .max();
        times.push(ms(start));
        if best.map(|(_, at)| at) != Some(wanted) {
            return Err("a busca errou o próprio vetor".into());
        }
    }
    report(&format!("vetores={vectors}"), &mut times)
}

fn dot(a: &[i8], b: &[i8]) -> i32 {
    a.iter()
        .zip(b)
        .map(|(&a, &b)| i32::from(a) * i32::from(b))
        .sum()
}

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

fn report(before: &str, times: &mut [f64]) -> Result<(), Box<dyn Error>> {
    times.sort_by(f64::total_cmp);
    let Some(worst) = times.last() else {
        return Err("nenhuma volta".into());
    };
    let middle = (times[(times.len() - 1) / 2] + times[times.len() / 2]) / 2.0;
    let status = std::fs::read_to_string("/proc/self/status")?;
    let read = |name: &str| {
        let value = status.lines().find_map(|line| line.strip_prefix(name));
        value.map_or("?", |value| value.trim().trim_end_matches(" kB"))
    };
    // As threads contam a principal, que só espera enquanto as do rten trabalham. O tract usa só ela.
    println!(
        "{before} mediana={middle:.1} pior={worst:.1} voltas={} pico_kb={} threads={}",
        times.len(),
        read("VmHWM:"),
        read("Threads:"),
    );
    Ok(())
}
