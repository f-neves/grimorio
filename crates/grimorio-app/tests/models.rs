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
}
