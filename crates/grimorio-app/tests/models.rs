//! As duas redes de verdade abrem e rodam com as operações que o aplicativo leva.
//!
//! Elas não ficam no repositório. Quem as baixa, no CI, é o `tools/ci/reader-models.sh`:
//! `cargo test -p grimorio-app --test models -- --ignored`, com `READER_MODELS` na pasta delas.

#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::unwrap_used, reason = "teste")]

use std::path::PathBuf;

use grimorio_app::eye::Sight;
use grimorio_app::heard::Measure;
use grimorio_app::sight::{Eyes, letters};
use grimorio_frame::{RawFrame, RawPlane};

#[test]
#[ignore = "pede as redes, que ficam fora do repositório"]
fn the_real_nets_open_and_run() {
    let folder = PathBuf::from(std::env::var_os("READER_MODELS").unwrap());
    let net = |name| std::fs::read(folder.join(name)).unwrap();
    // Uma operação que falte aparece aqui, com o nome.
    let mut eyes = Eyes::new(net("achar.onnx"), net("ler.onnx"), &letters()).unwrap();

    let plane = |long, row| RawPlane {
        data: vec![128; long],
        row,
        step: 1,
    };
    let frame = RawFrame {
        width: 1280,
        height: 960,
        degrees: 90,
        planes: [
            plane(1280 * 960, 1280),
            plane(640 * 480, 640),
            plane(640 * 480, 640),
        ],
        ..RawFrame::default()
    };
    let mut measure = Measure::default();
    let (read, _) = eyes.see(&frame, &mut measure).unwrap().unwrap();
    assert!(!read.found && measure.outline > 0.0);

    // Uma carta inventada, com um nome desenhado: a rede de ler também roda, e lê o que está ali.
    let (read, _) = eyes.see(&card("LAMP OIL"), &mut measure).unwrap().unwrap();
    let name: Vec<_> = read.name.iter().map(|line| line.text.clone()).collect();
    assert!(read.found, "o contorno");
    assert!(
        name.iter().any(|line| line.replace(' ', "") == "LAMPOIL"),
        "{name:?}"
    );
}

/// As letras do nome, em 5 por 7 pontos.
fn letter(sign: char) -> [&'static str; 7] {
    match sign {
        'L' => [
            "#    ", "#    ", "#    ", "#    ", "#    ", "#    ", "#####",
        ],
        'A' => [
            " ### ", "#   #", "#   #", "#####", "#   #", "#   #", "#   #",
        ],
        'M' => [
            "#   #", "## ##", "# # #", "# # #", "#   #", "#   #", "#   #",
        ],
        'P' => [
            "#### ", "#   #", "#   #", "#### ", "#    ", "#    ", "#    ",
        ],
        'O' => [
            " ### ", "#   #", "#   #", "#   #", "#   #", "#   #", " ### ",
        ],
        'I' => [
            " ### ", "  #  ", "  #  ", "  #  ", "  #  ", "  #  ", " ### ",
        ],
        _ => ["     "; 7],
    }
}

/// Um quadro em pé, com uma carta preta de miolo claro sobre uma mesa cinza, e o nome no alto.
fn card(name: &str) -> RawFrame {
    let (width, height) = (960, 1280);
    let mut light = vec![150; width * height];
    let mut fill = |left: usize, top: usize, wide: usize, high: usize, tone: u8| {
        for y in top..top + high {
            light[y * width + left..][..wide].fill(tone);
        }
    };
    fill(110, 120, 740, 1034, 20);
    fill(144, 154, 672, 940, 225);
    fill(170, 280, 620, 440, 90);
    for (at, sign) in name.chars().enumerate() {
        for (y, line) in letter(sign).iter().enumerate() {
            for (x, _) in line.chars().enumerate().filter(|(_, dot)| *dot == '#') {
                fill(190 + at * 30 + x * 5, 190 + y * 5, 5, 5, 20);
            }
        }
    }
    let plane = |data: Vec<u8>, row| RawPlane { data, row, step: 1 };
    let color = || vec![128; width * height / 4];
    RawFrame {
        width,
        height,
        planes: [
            plane(light, width),
            plane(color(), width / 2),
            plane(color(), width / 2),
        ],
        ..RawFrame::default()
    }
}
