//! Mede no aparelho o leitor inteiro, com o motor da montagem: achar a carta, o nome e o rodapé,
//! com o nome e o rodapé em duas threads.
//!
//! O aplicativo o roda como um programa à parte, uma vez por medida: assim o pico de memória é só
//! daquela medida, e a primeira leitura é mesmo a primeira. Tempos em milissegundos, memória em KB.
//!
//!   leitura <achar.onnx> <ler.onnx> <letras.txt> <quadros.bin> <threads por fila> <segundos>
//!
//! Os quadros vêm seguidos no arquivo: largura e altura (u32) e os pontos em azul, verde e vermelho.
//! Com zero segundos, passa por eles uma vez e diz os textos. Com mais, repete até dar o tempo e
//! só dá os números: é o uso que esquenta o celular.

use std::error::Error;
use std::fs::File;
use std::io::{BufReader, Read};
use std::time::{Duration, Instant};

use leitor::{Image, Lane, Part, Reader, Reading};

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let [finder, reader, letters, frames, threads, seconds] = args[..] else {
        return Err("uso: leitura <achar> <ler> <letras> <quadros> <threads> <segundos>".into());
    };
    let threads = threads.parse()?;
    let limit = Duration::from_secs(seconds.parse()?);

    let start = Instant::now();
    let reader = Reader::new(
        std::fs::read(finder)?,
        std::fs::read(reader)?,
        &std::fs::read_to_string(letters)?,
    )?;
    let lanes = [Lane::new(threads), Lane::new(threads)];
    let load = ms(start.elapsed());
    let ready = reader.plans();

    // Uma linha por quadro: até o nome, o quadro inteiro e as cinco partes.
    let mut times: Vec<[f64; 7]> = Vec::new();
    let begin = Instant::now();
    loop {
        let mut file = BufReader::new(File::open(frames)?);
        let mut count = 0;
        // Abrir o quadro fica fora do relógio.
        while let Some(img) = next(&mut file)? {
            count += 1;
            let start = Instant::now();
            let mut named = Duration::ZERO;
            let got =
                reader.read_split(&img, [&lanes[0], &lanes[1]], |_, _| named = start.elapsed())?;
            let whole = start.elapsed();
            times.push([
                ms(named),
                ms(whole),
                ms(got.spot.took),
                ms(got.name.finding),
                ms(got.name.reading),
                ms(got.foot.finding),
                ms(got.foot.reading),
            ]);
            if limit.is_zero() {
                println!("texto {count}: {}", said(&got));
            }
        }
        if count == 0 {
            return Err("nenhum quadro".into());
        }
        if begin.elapsed() >= limit {
            break;
        }
    }

    // A primeira leitura conta à parte: é a que a pessoa sente ao abrir a câmera.
    let (first, rest) = times.split_first().ok_or("nenhum quadro")?;
    // Mediana, 9 em cada 10 e pior.
    let spread = |column: usize| {
        let mut all: Vec<f64> = rest.iter().map(|row| row[column]).collect();
        all.sort_by(f64::total_cmp);
        [0.5, 0.9, 1.0].map(|part| {
            let at = (all.len() as f64 * part).ceil() as usize;
            let value = all.get(at.saturating_sub(1)).copied();
            format!("{:.0}", value.unwrap_or(first[column]))
        })
    };
    if limit.is_zero() {
        let each: Vec<String> = times
            .iter()
            .map(|row| format!("{:.0}/{:.0}", row[0], row[1]))
            .collect();
        println!("cada quadro: {}", each.join(" "));
    }
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let peak = status.lines().find_map(|line| line.strip_prefix("VmHWM:"));
    println!(
        "quadros={} carga={load:.0} primeira={:.0}/{:.0} nome={} inteiro={} partes={} planos_novos={} pico_kb={}",
        times.len(),
        first[0],
        first[1],
        spread(0).join("/"),
        spread(1).join("/"),
        [2, 3, 4, 5, 6].map(|at| spread(at)[0].clone()).join("+"),
        reader.plans() - ready,
        peak.map_or("?", |value| value.trim().trim_end_matches(" kB")),
    );
    Ok(())
}

/// O próximo quadro do arquivo, ou nada no fim.
fn next(file: &mut impl Read) -> Result<Option<Image>, Box<dyn Error>> {
    let mut side = [0u8; 4];
    match file.read_exact(&mut side) {
        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        done => done?,
    }
    let width = u32::from_le_bytes(side) as usize;
    file.read_exact(&mut side)?;
    let height = u32::from_le_bytes(side) as usize;
    let mut data = vec![0; width * height * 3];
    file.read_exact(&mut data)?;
    let img = Image::from_data(width, height, 3, data);
    Ok(Some(img.ok_or("quadro sem tamanho")?))
}

fn said(got: &Reading) -> String {
    let join = |part: &Part| {
        let lines: Vec<&str> = part.lines.iter().map(|line| line.text.as_str()).collect();
        lines.join(" | ")
    };
    let card = if got.spot.found { "" } else { "sem contorno; " };
    format!("{card}{} // {}", join(&got.name), join(&got.foot))
}

fn ms(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.0
}
