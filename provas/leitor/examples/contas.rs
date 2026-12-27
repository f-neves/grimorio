//! Quanto leva cada conta de achar a carta, num quadro desenhado. Sem foto.
use leitor::{Homography, Image, Look, Point, Smooth, View, Watcher, find_card};
use std::hint::black_box;
use std::time::Instant;

fn time<T>(what: &str, mut work: impl FnMut() -> T) {
    let mut all: Vec<f64> = (0..15)
        .map(|_| {
            let start = Instant::now();
            black_box(work());
            start.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    all.sort_by(f64::total_cmp);
    println!("{what}: {:.1} ms (melhor {:.1})", all[7], all[0]);
}

fn main() {
    let mut img = Image::new(1080, 1440, 3);
    let mut seed = 7u32;
    for (i, v) in img.data.iter_mut().enumerate() {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let (x, y) = (i / 3 % 1080, i / 3 / 1080);
        let card = (200..860).contains(&x) && (260..1180).contains(&y);
        *v = if card { 180 } else { 60 } + (seed >> 27) as u8;
    }
    let gray = img.gray();
    let small = gray.shrink(640.0 / 1440.0);
    time("cinza", || img.gray());
    time("encolher", || gray.shrink(640.0 / 1440.0));
    time("desfocar", || small.blur());
    time("achar tudo", || find_card(&gray));
    let card = [
        (200.0, 260.0),
        (860.0, 260.0),
        (860.0, 1180.0),
        (200.0, 1180.0),
    ]
    .map(|(x, y)| Point::new(x, y));
    let mut watcher = Watcher::default();
    time("acompanhar", || {
        let view = View::new(gray.shrink(0.25), &card, 0.25);
        watcher.see(Look {
            found: true,
            name: Some("floresta".into()),
            has_foot: true,
            view,
        })
    });
    let q = [
        (200.0, 260.0),
        (860.0, 260.0),
        (860.0, 1180.0),
        (200.0, 1180.0),
    ]
    .map(|(x, y)| Point::new(x, y));
    let frame =
        [(0.0, 0.0), (576.0, 0.0), (576.0, 192.0), (0.0, 192.0)].map(|(x, y)| Point::new(x, y));
    if let Some(map) = Homography::between(&frame, &q) {
        time("faixa de 576 por 192", || {
            img.warp(&map, 576, 192, Smooth::Linear)
        });
        time("linha de 480 por 48", || {
            img.warp(&map, 480, 48, Smooth::Cubic)
        });
    }
}
