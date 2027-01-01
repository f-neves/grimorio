//! Acha o contorno da carta. Ele só diz onde procurar as linhas de texto.

use crate::image::{Image, Point, Quad};
use crate::shape::{area, bounds, contours, hull, perimeter, quad_area, simplify, smallest_rect};

/// Largura sobre altura de uma carta.
const SHAPE: f64 = 63.0 / 88.0;
/// A carta ocupa pelo menos isto do quadro.
const SMALLEST: f64 = 0.06;
/// Quanto a proporção pode fugir.
const SLACK: f64 = 0.09;
/// Quanto se põe em volta do quadro na segunda procura, em cada lado.
const MARGIN: f64 = 0.08;
/// O lado maior da imagem em que se procura.
const SIDE: f64 = 640.0;

/// Os quatro cantos da carta, em pontos do quadro cinza.
pub fn find_card(gray: &Image) -> Option<Quad> {
    let scale = (SIDE / gray.width.max(gray.height) as f64).min(1.0);
    let small = gray.shrink(scale).blur();
    let (width, height) = (small.width as i32, small.height as i32);
    let whole = small.data.len() as f64;
    let mut best: Option<(f64, Quad)> = None;
    for ink in [edges(&small), split(&small), local(&small)] {
        for dots in contours(&ink, small.width, small.height) {
            let (x, y, w, h) = bounds(&dots);
            let inside = x > 1 && y > 1 && x + w < width - 1 && y + h < height - 1;
            if !inside || f64::from(w) * f64::from(h) < whole * SMALLEST {
                continue;
            }
            let around = hull(&dots);
            let corners = simplify(&around, 0.02 * perimeter(&around));
            let quad = if let [a, b, c, d] = corners[..] {
                [a, b, c, d].map(|(x, y)| Point::new(x as f32, y as f32))
            } else if let Some(rect) = smallest_rect(&around) {
                rect.corners()
            } else {
                continue;
            };
            let quad = upright(&quad);
            let covered = quad_area(&quad);
            if covered < whole * SMALLEST {
                continue;
            }
            let off = (f64::from(quad[0].distance(quad[1])) / f64::from(quad[0].distance(quad[3]))
                - SHAPE)
                .abs();
            let fill = area(&around) / covered;
            if off > SLACK || !(0.88..=1.1).contains(&fill) {
                continue;
            }
            let score = covered * (1.0 - off / SLACK * 0.4) * (1.0 - (1.04 - fill).max(0.0) * 2.0);
            if best.is_none_or(|(top, _)| score > top) {
                best = Some((score, quad));
            }
        }
    }
    best.map(|(_, quad)| {
        quad.map(|p| {
            Point::new(
                (f64::from(p.x) / scale) as f32,
                (f64::from(p.y) / scale) as f32,
            )
        })
    })
}

/// O contorno da carta que encosta na borda do quadro: a mesma procura, com [`MARGIN`] de preto em
/// volta. Os cantos podem cair um pouco fora do quadro.
pub(crate) fn find_card_at_edge(gray: &Image) -> Option<Quad> {
    let part = |side: usize| (side as f64 * MARGIN) as usize;
    let (across, down) = (part(gray.width), part(gray.height));
    let mut wide = Image::new(gray.width + 2 * across, gray.height + 2 * down, 1);
    let lines = wide.data.chunks_exact_mut(gray.width + 2 * across);
    for (to, from) in lines.skip(down).zip(gray.data.chunks_exact(gray.width)) {
        to[across..][..gray.width].copy_from_slice(from);
    }
    let own = |p: Point| Point::new(p.x - across as f32, p.y - down as f32);
    let card = find_card(&wide)?.map(own);
    // Os quatro lados na borda são o próprio quadro, que tem quase a forma de uma carta.
    let (right, low) = (gray.width as f32, gray.height as f32);
    let near = low * 0.01;
    let is_frame = card.iter().all(|p| {
        let is_side = p.x.abs() < near || (p.x - right).abs() < near;
        is_side && (p.y.abs() < near || (p.y - low).abs() < near)
    });
    (!is_frame).then_some(card)
}

/// A moldura da tela, para quando o contorno não aparece: `high` da altura, no centro.
pub fn guide(width: usize, height: usize, high: f32) -> Quad {
    let (x, y) = (width as f32 / 2.0, height as f32 / 2.0);
    let h = high * height as f32 / 2.0;
    let w = h * SHAPE as f32;
    [
        Point::new(x - w, y - h),
        Point::new(x + w, y - h),
        Point::new(x + w, y + h),
        Point::new(x - w, y + h),
    ]
}

/// Põe os cantos em ordem, com o lado curto em cima.
fn upright(p: &Quad) -> Quad {
    let first = |key: &dyn Fn(Point) -> f32| {
        p[1..].iter().fold(
            p[0],
            |best, &one| if key(one) < key(best) { one } else { best },
        )
    };
    let (tl, br) = (first(&|p| p.x + p.y), first(&|p| -(p.x + p.y)));
    let (tr, bl) = (first(&|p| p.y - p.x), first(&|p| p.x - p.y));
    if tl.distance(tr) > tl.distance(bl) {
        [bl, tl, tr, br]
    } else {
        [tl, tr, br, bl]
    }
}

/// As bordas (Canny, 40 e 120), engrossadas em um ponto.
fn edges(img: &Image) -> Vec<u8> {
    const LOW: i32 = 40;
    const HIGH: i32 = 120;
    const TAN_22: i32 = 13573;
    let (w, h) = (img.width, img.height);
    // Com uma volta de zeros.
    let wide = w + 2;
    let mut slope = vec![(0i32, 0i32); wide * (h + 2)];
    let mut force = vec![0i32; wide * (h + 2)];
    let line = |y: usize| &img.data[y.min(h - 1) * w..][..w];
    for y in 0..h {
        let (up, here, down) = (line(y.saturating_sub(1)), line(y), line(y + 1));
        let start = (y + 1) * wide + 1;
        let to = slope[start..].iter_mut().zip(&mut force[start..]).take(w);
        for (x, (slope, force)) in to.enumerate() {
            let (i, j) = (x.saturating_sub(1), (x + 1).min(w - 1));
            let at = |line: &[u8], x: usize| i32::from(line[x]);
            let right = at(up, j) + 2 * at(here, j) + at(down, j);
            let left = at(up, i) + 2 * at(here, i) + at(down, i);
            let low = at(down, i) + 2 * at(down, x) + at(down, j);
            let high = at(up, i) + 2 * at(up, x) + at(up, j);
            *slope = (right - left, low - high);
            *force = (right - left).abs() + (low - high).abs();
        }
    }
    let mut mark = vec![0u8; wide * (h + 2)];
    let mut strong = Vec::new();
    for y in 1..=h {
        for x in 1..=w {
            let i = y * wide + x;
            let m = force[i];
            if m <= LOW {
                continue;
            }
            let (dx, dy) = slope[i];
            let (across, down) = (dx.abs(), dy.abs() << 15);
            let flat = across * TAN_22;
            let peak = if down < flat {
                m > force[i - 1] && m >= force[i + 1]
            } else if down > flat + (across << 16) {
                m > force[i - wide] && m >= force[i + wide]
            } else if (dx ^ dy) < 0 {
                m > force[i - wide + 1] && m > force[i + wide - 1]
            } else {
                m > force[i - wide - 1] && m > force[i + wide + 1]
            };
            if peak {
                mark[i] = 1;
                if m > HIGH {
                    mark[i] = 2;
                    strong.push(i);
                }
            }
        }
    }
    while let Some(i) = strong.pop() {
        for j in [
            i - wide - 1,
            i - wide,
            i - wide + 1,
            i - 1,
            i + 1,
            i + wide - 1,
            i + wide,
            i + wide + 1,
        ] {
            if mark[j] == 1 {
                mark[j] = 2;
                strong.push(j);
            }
        }
    }
    let ink: Vec<u8> = mark
        .chunks_exact(wide)
        .skip(1)
        .take(h)
        .flat_map(|line| line[1..=w].iter().map(|&m| if m == 2 { 255 } else { 0 }))
        .collect();
    spread(&ink, w, 1, u8::max)
}

/// Claro e escuro, no corte que melhor separa os dois (Otsu).
fn split(img: &Image) -> Vec<u8> {
    let mut count = [0u32; 256];
    img.data.iter().for_each(|&v| count[usize::from(v)] += 1);
    let share = 1.0 / img.data.len() as f64;
    let mean: f64 = count
        .iter()
        .enumerate()
        .map(|(v, &n)| v as f64 * f64::from(n))
        .sum::<f64>()
        * share;
    let (mut below, mut below_mean, mut best, mut cut) = (0.0, 0.0, 0.0, 0);
    for (v, &n) in count.iter().enumerate() {
        let p = f64::from(n) * share;
        below_mean *= below;
        below += p;
        let above = 1.0 - below;
        if below.min(above) < f64::from(f32::EPSILON)
            || below.max(above) > 1.0 - f64::from(f32::EPSILON)
        {
            continue;
        }
        below_mean = (below_mean + v as f64 * p) / below;
        let above_mean = (mean - below * below_mean) / above;
        let apart = below * above * (below_mean - above_mean).powi(2);
        if apart > best {
            (best, cut) = (apart, v);
        }
    }
    img.data
        .iter()
        .map(|&v| if usize::from(v) > cut { 255 } else { 0 })
        .collect()
}

/// O que é mais claro que a vizinhança de 37 por 37, com os vãos de até 7 pontos fechados.
fn local(img: &Image) -> Vec<u8> {
    const REACH: usize = 18;
    let (w, h) = (img.width, img.height);
    // Ímpar: a média nunca cai no meio.
    let area = ((2 * REACH + 1) * (2 * REACH + 1)) as u32;
    // Somas de cada coluna, que descem uma linha por vez. A borda repete o último ponto.
    let line = |y: isize| &img.data[y.clamp(0, h as isize - 1) as usize * w..][..w];
    let reach = REACH as isize;
    let mut down = vec![0u32; w];
    for y in -reach..=reach {
        down.iter_mut()
            .zip(line(y))
            .for_each(|(sum, &v)| *sum += u32::from(v));
    }
    let mut ink = Vec::with_capacity(w * h);
    for y in 0..h as isize {
        let at = |x: isize| down[x.clamp(0, w as isize - 1) as usize];
        let mut sum: u32 = (-reach..=reach).map(at).sum();
        for (x, &v) in line(y).iter().enumerate() {
            let mean = ((sum + area / 2) / area) as i32;
            ink.push(if i32::from(v) - mean > 5 { 255 } else { 0 });
            let x = x as isize;
            sum = sum + at(x + reach + 1) - at(x - reach);
        }
        let (old, new) = (line(y - reach), line(y + reach + 1));
        for ((sum, &old), &new) in down.iter_mut().zip(old).zip(new) {
            *sum = *sum + u32::from(new) - u32::from(old);
        }
    }
    let full = spread(&ink, w, 3, u8::max);
    spread(&full, w, 3, u8::min)
}

/// O maior ou o menor valor em volta. Fora da imagem nada conta.
fn spread(ink: &[u8], width: usize, reach: usize, pick: fn(u8, u8) -> u8) -> Vec<u8> {
    let height = ink.len() / width;
    let mut half = ink.to_vec();
    for (from, to) in ink.chunks_exact(width).zip(half.chunks_exact_mut(width)) {
        for d in 1..=reach.min(width - 1) {
            to[d..]
                .iter_mut()
                .zip(from)
                .for_each(|(a, &b)| *a = pick(*a, b));
            to.iter_mut()
                .zip(&from[d..])
                .for_each(|(a, &b)| *a = pick(*a, b));
        }
    }
    let mut out = half.clone();
    for d in 1..=reach.min(height - 1) {
        out[d * width..]
            .iter_mut()
            .zip(&half)
            .for_each(|(a, &b)| *a = pick(*a, b));
        out.iter_mut()
            .zip(&half[d * width..])
            .for_each(|(a, &b)| *a = pick(*a, b));
    }
    out
}
