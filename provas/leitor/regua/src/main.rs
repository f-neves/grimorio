//! A régua do leitor. Os quadros vêm pelo cano: esta ferramenta não abre nem grava foto.
//!
//!   regua ler <achar.onnx> <ler.onnx> <letras.txt> [duas]
//! Entrada: largura e altura (u32) e os pontos em azul, verde e vermelho. Saída: uma linha JSON por
//! quadro. Com `duas`, o nome e o rodapé andam em duas threads.
//!
//!   regua decidir <impressões> <pasta dos nomes> <quadros.json> <encolhidos> <decisões.json>
//! Passa filas de quadros já lidos pelo acompanhamento e pelas regras do núcleo. Os quadros
//! encolhidos a um quarto, em cinza e de 270 por 360, vêm um atrás do outro num arquivo.
use std::collections::BTreeMap;
use std::error::Error;
use std::io::{Read, Write};
use std::path::Path;
use std::time::Instant;

use grimorio_core::scan::{Decision, Limits, PATIENCE_MS, ScanMode, TextLine};
use grimorio_store::{CardFolder, PrintFile};
use leitor::{Image, Lane, Point, Reader, Session, Shot, View};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct Line {
    text: String,
    area: [f32; 4],
    confidence: Option<f32>,
}

#[derive(Serialize, Deserialize)]
struct Frame {
    found: bool,
    nome: Vec<Line>,
    rodape: Vec<Line>,
    #[serde(default)]
    quad: [[f32; 2]; 4],
    /// O lugar deste quadro no arquivo dos encolhidos.
    #[serde(default, skip_serializing)]
    mini: Option<usize>,
}

#[derive(Serialize)]
struct Report {
    #[serde(flatten)]
    frame: Frame,
    low: bool,
    /// Achar a carta, linhas do nome, nome, linhas do rodapé, rodapé.
    ms: [f64; 5],
    /// Até o nome, e o quadro inteiro, pelo relógio.
    ate_nome: f64,
    inteiro: f64,
    recortes: u32,
}

#[derive(Deserialize)]
struct Jobs {
    frames: BTreeMap<String, Frame>,
    /// Quadros em ordem, com a hora de cada um.
    jobs: BTreeMap<String, Vec<(String, u64)>>,
}

#[derive(Serialize)]
struct Answer {
    reading: u64,
    change: String,
    /// Só o nome; a impressão; a impressão com a promessa de que não há promo.
    decisions: Vec<Decision>,
}

fn save(lines: Vec<TextLine>) -> Vec<Line> {
    lines
        .into_iter()
        .map(|l| Line {
            text: l.text,
            area: l.area,
            confidence: l.confidence,
        })
        .collect()
}

fn load(lines: &[Line]) -> Vec<TextLine> {
    lines
        .iter()
        .map(|l| TextLine {
            text: l.text.clone(),
            area: l.area,
            confidence: l.confidence,
        })
        .collect()
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["ler", finder, reader, letters] => read(finder, reader, letters, false),
        ["ler", finder, reader, letters, "duas"] => read(finder, reader, letters, true),
        ["decidir", prints, cards, frames, minis, out] => decide(prints, cards, frames, minis, out),
        _ => Err("uso: regua ler | decidir".into()),
    }
}

fn read(finder: &str, reader: &str, letters: &str, split: bool) -> Result<(), Box<dyn Error>> {
    let reader = Reader::new(
        std::fs::read(finder)?,
        std::fs::read(reader)?,
        &std::fs::read_to_string(letters)?,
    )?;
    let lanes = [Lane::new(1), Lane::new(1)];
    let (mut input, mut output) = (std::io::stdin().lock(), std::io::stdout().lock());
    let mut size = [0u8; 8];
    while input.read_exact(&mut size).is_ok() {
        let [a, b, c, d, e, f, g, h] = size;
        let (width, height) = (
            u32::from_le_bytes([a, b, c, d]) as usize,
            u32::from_le_bytes([e, f, g, h]) as usize,
        );
        let mut data = vec![0u8; width * height * 3];
        input.read_exact(&mut data)?;
        let img = Image::from_data(width, height, 3, data).ok_or("quadro sem tamanho")?;
        let start = Instant::now();
        let mut first = None;
        let got = if split {
            reader.read_split(&img, [&lanes[0], &lanes[1]], |_, _| {
                first = Some(start.elapsed())
            })?
        } else {
            reader.read(&img, &lanes[0])?
        };
        let whole = start.elapsed();
        let (spot, name, foot) = (got.spot, got.name, got.foot);
        let ms = |t: std::time::Duration| t.as_secs_f64() * 1000.0;
        let report = Report {
            low: name.low,
            ms: [
                spot.took,
                name.finding,
                name.reading,
                foot.finding,
                foot.reading,
            ]
            .map(ms),
            ate_nome: ms(first.unwrap_or(spot.took + name.finding + name.reading)),
            inteiro: ms(whole),
            recortes: name.cuts + foot.cuts,
            frame: Frame {
                found: spot.found,
                nome: save(name.lines),
                rodape: save(foot.lines),
                quad: spot.card.map(|p| [p.x, p.y]),
                mini: None,
            },
        };
        serde_json::to_writer(&mut output, &report)?;
        output.write_all(b"\n")?;
        output.flush()?;
    }
    Ok(())
}

fn decide(
    prints: &str,
    cards: &str,
    frames: &str,
    minis: &str,
    out: &str,
) -> Result<(), Box<dyn Error>> {
    let index = PrintFile::open(Path::new(prints), &CardFolder::new(cards))?;
    let input: Jobs = serde_json::from_slice(&std::fs::read(frames)?)?;
    let minis = std::fs::read(minis)?;
    let view = |frame: &Frame| {
        let data = minis
            .as_chunks::<{ 270 * 360 }>()
            .0
            .get(frame.mini?)?
            .to_vec();
        let card = frame.quad.map(|[x, y]| Point::new(x, y));
        View::new(Image::from_data(270, 360, 1, data)?, &card, 0.25)
    };
    let limits = [
        (ScanMode::Name, false),
        (ScanMode::Printing, false),
        (ScanMode::Printing, true),
    ]
    .map(|(mode, no_promos)| Limits {
        mode,
        set: None,
        no_promos,
        patience_ms: PATIENCE_MS,
    });
    let mut all: BTreeMap<&str, Vec<Answer>> = BTreeMap::new();
    for (id, queue) in &input.jobs {
        let mut session = Session::default();
        let mut answers = Vec::new();
        for (key, at_ms) in queue {
            let frame = input.frames.get(key).ok_or("falta um quadro")?;
            let shot = Shot {
                at_ms: *at_ms,
                found: frame.found,
                name: load(&frame.nome),
                foot: load(&frame.rodape),
                view: view(frame),
            };
            let step = session.push(shot, &index, &limits)?;
            answers.push(Answer {
                reading: step.reading,
                change: format!("{:?}", step.change),
                decisions: step.decisions,
            });
        }
        all.insert(id, answers);
    }
    std::fs::write(out, serde_json::to_vec(&all)?)?;
    Ok(())
}
