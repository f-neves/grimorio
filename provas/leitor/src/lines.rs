//! As linhas de texto de uma faixa da carta, pela rede que as acha (PP-OCRv6 tiny).

use rten::{Model, Value};

use crate::image::{Homography, Image, Point, Quad, Smooth};
use crate::shape::{Dot, bounds, contours, hull, smallest_rect};
use crate::{Fault, Lane};

/// Pontos por milímetro da faixa que a rede olha.
const SCALE: f64 = 10.0;
/// Acima disto o ponto é texto.
const INK: f32 = 0.2;
/// E a caixa, na média, tem de passar disto.
const SURE: f64 = 0.4;
/// Quanto a caixa cresce: a rede marca só o miolo da linha.
const GROW: f64 = 1.4;

/// Uma faixa da carta, em milímetros.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Zone {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) width: f64,
    pub(crate) height: f64,
}

/// Uma linha achada: os cantos no quadro, a proporção e o lugar na carta, em milímetros.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Line {
    pub(crate) quad: Quad,
    pub(crate) ratio: f64,
    pub(crate) left: f64,
    /// O meio da altura.
    pub(crate) y: f64,
    pub(crate) width: f64,
    pub(crate) height: f64,
}

impl Line {
    /// Estica na direção do texto, em milímetros.
    pub(crate) fn stretched(&self, left: f64, right: f64) -> Self {
        let [a, b, c, d] = self.quad;
        let part = |mm: f64| (mm / self.width) as f32;
        let along = |from: Point, to: Point, k: f32| {
            Point::new(from.x + (to.x - from.x) * k, from.y + (to.y - from.y) * k)
        };
        let width = self.width + left + right;
        Self {
            quad: [
                along(a, b, -part(left)),
                along(b, a, -part(right)),
                along(c, d, -part(right)),
                along(d, c, -part(left)),
            ],
            ratio: self.ratio * width / self.width,
            left: self.left - left,
            width,
            ..*self
        }
    }

    /// Só o começo, até `width` milímetros.
    pub(crate) fn start(&self, width: f64) -> Self {
        let [a, b, c, d] = self.quad;
        let k = (width / self.width).min(1.0);
        let along = |from: Point, to: Point| {
            Point::new(
                from.x + (to.x - from.x) * k as f32,
                from.y + (to.y - from.y) * k as f32,
            )
        };
        Self {
            quad: [a, along(a, b), along(d, c), d],
            ratio: self.ratio * k,
            width: self.width * k,
            ..*self
        }
    }

    /// Só o fim, os últimos `width` milímetros.
    pub(crate) fn end(&self, width: f64) -> Self {
        let cut = (self.width - width).max(0.0);
        self.stretched(-cut, 0.0)
    }

    /// Duas linhas que saíram numa caixa só.
    pub(crate) fn halves(&self) -> [Self; 2] {
        let [a, b, c, d] = self.quad;
        let (left, right) = (a.middle(d), b.middle(c));
        let half = |quad, y| Self {
            quad,
            y,
            ratio: self.ratio * 2.0,
            height: self.height / 2.0,
            ..*self
        };
        [
            half([a, b, right, left], self.y - self.height / 4.0),
            half([left, right, c, d], self.y + self.height / 4.0),
        ]
    }
}

/// As linhas da faixa, de cima para baixo.
pub(crate) fn lines(
    net: &Model,
    lane: &Lane,
    img: &Image,
    card: &Quad,
    zone: Zone,
) -> Result<Vec<Line>, Fault> {
    if img.channels != 3 {
        return Err(Fault::Colors);
    }
    let side = |mm: f64| (mm * SCALE / 32.0).round_ties_even() as usize * 32;
    let (width, height) = (side(zone.width), side(zone.height));
    let square = [
        Point::new(0.0, 0.0),
        Point::new(1.0, 0.0),
        Point::new(1.0, 1.0),
        Point::new(0.0, 1.0),
    ];
    let Some(plane) = Homography::between(&square, card) else {
        return Ok(Vec::new());
    };
    let (x1, y1) = (zone.x + zone.width, zone.y + zone.height);
    let corners = [(zone.x, zone.y), (x1, zone.y), (x1, y1), (zone.x, y1)]
        .map(|(x, y)| plane.point(Point::new((x / 63.0) as f32, (y / 88.0) as f32)));
    let (w, h) = (width as f32, height as f32);
    let frame = [
        Point::new(0.0, 0.0),
        Point::new(w, 0.0),
        Point::new(w, h),
        Point::new(0.0, h),
    ];
    let Some(map) = Homography::between(&frame, &corners) else {
        return Ok(Vec::new());
    };
    let patch = img.warp(&map, width, height, Smooth::Linear);

    let score = run(net, lane, &patch)?;
    let ink: Vec<u8> = score.iter().map(|&p| u8::from(p > INK)).collect();
    let mm = width as f64 / zone.width;
    let mut found = Vec::new();
    for dots in contours(&ink, width, height) {
        let Some(mut rect) = smallest_rect(&hull(&dots)) else {
            continue;
        };
        if rect.width.min(rect.height) < 2.0 || inside_mean(&score, width, &dots) < SURE {
            continue;
        }
        let grow = rect.width * rect.height * GROW / (rect.width + rect.height);
        rect.width += grow;
        rect.height += grow;
        let quad = rect.corners();
        found.push(Line {
            quad: quad.map(|p| map.point(p)),
            ratio: rect.width / rect.height,
            left: (rect.center.0 - rect.width / 2.0) / mm + zone.x,
            y: rect.center.1 / mm + zone.y,
            width: rect.width / mm,
            height: rect.height / mm,
        });
    }
    found.sort_by(|a, b| a.y.total_cmp(&b.y));
    Ok(found)
}

/// Passa a faixa pela rede: um número por ponto, de 0 a 1.
fn run(net: &Model, lane: &Lane, patch: &Image) -> Result<Vec<f32>, Fault> {
    // As médias da rede. Ela foi treinada com o azul primeiro.
    const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
    const SPREAD: [f32; 3] = [0.229, 0.224, 0.225];
    let mut input = Vec::with_capacity(patch.data.len());
    for c in 0..3 {
        input.extend(
            patch
                .data
                .iter()
                .skip(c)
                .step_by(3)
                .map(|&v| (f32::from(v) / 255.0 - MEAN[c]) / SPREAD[c]),
        );
    }
    let input =
        Value::from_shape([1, 3, patch.height, patch.width], input).map_err(|_| Fault::Shape)?;
    let out = net.run_one(input.into(), lane.options())?;
    let out = out.into_tensor::<f32>().ok_or(Fault::Shape)?.into_data();
    if out.len() == patch.width * patch.height {
        Ok(out)
    } else {
        Err(Fault::Shape)
    }
}

/// A média dos pontos dentro do contorno, com ele junto.
fn inside_mean(score: &[f32], width: usize, dots: &[Dot]) -> f64 {
    let (left, top, w, h) = bounds(dots);
    // Uma volta livre em torno: o que se alcança por ela está fora.
    let (wide, high) = (w as usize + 2, h as usize + 2);
    let mut cell = vec![0u8; wide * high];
    let place = |(x, y): Dot| (y - top + 1) as usize * wide + (x - left + 1) as usize;
    for (&a, &b) in dots.iter().zip(dots.iter().cycle().skip(1)) {
        // Entre dois pontos do contorno a linha é reta ou na diagonal.
        let step = ((b.0 - a.0).signum(), (b.1 - a.1).signum());
        let mut at = a;
        cell[place(at)] = 1;
        while at != b {
            at = (at.0 + step.0, at.1 + step.1);
            cell[place(at)] = 1;
        }
    }
    let mut todo = vec![0usize];
    cell[0] = 2;
    while let Some(i) = todo.pop() {
        let (x, y) = (i % wide, i / wide);
        let next = [
            (x > 0, i.wrapping_sub(1)),
            (x + 1 < wide, i + 1),
            (y > 0, i.wrapping_sub(wide)),
            (y + 1 < high, i + wide),
        ];
        for (fits, j) in next {
            if fits && cell[j] == 0 {
                cell[j] = 2;
                todo.push(j);
            }
        }
    }
    let (mut sum, mut count) = (0.0, 0u32);
    for (i, _) in cell.iter().enumerate().filter(|&(_, &c)| c != 2) {
        let (x, y) = (i % wide + left as usize - 1, i / wide + top as usize - 1);
        sum += f64::from(score[y * width + x]);
        count += 1;
    }
    if count == 0 {
        0.0
    } else {
        sum / f64::from(count)
    }
}
