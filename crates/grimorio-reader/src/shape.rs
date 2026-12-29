//! Contornos e formas: o que a imagem preta e branca tem, em pontos.

use crate::image::{Point, Quad};

/// Um ponto inteiro da imagem.
pub(crate) type Dot = (i32, i32);

/// Todos os contornos, de fora e dos buracos, com só os pontos em que a direção muda.
/// `ink` tem zero no fundo.
pub(crate) fn contours(ink: &[u8], width: usize, height: usize) -> Vec<Vec<Dot>> {
    // Uma borda vazia em volta: nenhum passo sai da imagem.
    let wide = width + 2;
    let mut map = vec![0i8; wide * (height + 2)];
    for (y, line) in ink.chunks_exact(width).enumerate() {
        for (to, &from) in map[(y + 1) * wide + 1..].iter_mut().zip(line) {
            *to = i8::from(from != 0);
        }
    }
    let w = wide as isize;
    let around = [1, 1 - w, -w, -w - 1, -1, w - 1, w, w + 1];
    let mut found = Vec::new();
    for y in 1..=height {
        let mut before = 0i8;
        for x in 1..=width + 1 {
            let here = map[y * wide + x];
            let outer = before == 0 && here == 1;
            let hole = here == 0 && before >= 1;
            if outer || hole {
                let start = y * wide + x - usize::from(hole);
                found.push(trace(&mut map, start, hole, &around, wide));
            }
            before = map[y * wide + x];
        }
    }
    found
}

/// Segue uma borda e marca por onde passou.
fn trace(map: &mut [i8], start: usize, hole: bool, around: &[isize; 8], wide: usize) -> Vec<Dot> {
    const SEEN: i8 = 2;
    const SEEN_RIGHT: i8 = -2;
    let step = |at: usize, side: usize| at.wrapping_add_signed(around[side]);
    let dot = |at: usize| ((at % wide) as i32 - 1, (at / wide) as i32 - 1);
    let from = if hole { 0 } else { 4 };
    let mut side = from;
    let first = loop {
        side = (side + 7) & 7;
        if map[step(start, side)] != 0 {
            break step(start, side);
        }
        if side == from {
            map[start] = SEEN_RIGHT;
            return vec![dot(start)];
        }
    };
    let mut out = Vec::new();
    let mut at = start;
    let mut last = side ^ 4;
    loop {
        let end = side;
        let next = loop {
            side += 1;
            if map[step(at, side & 7)] != 0 {
                break step(at, side & 7);
            }
        };
        side &= 7;
        if side > 0 && side - 1 < end {
            map[at] = SEEN_RIGHT;
        } else if map[at] == 1 {
            map[at] = SEEN;
        }
        if side != last {
            out.push(dot(at));
            last = side;
        }
        if next == start && at == first {
            return out;
        }
        at = next;
        side = (side + 4) & 7;
    }
}

/// Esquerda, topo, largura e altura.
pub(crate) fn bounds(dots: &[Dot]) -> (i32, i32, i32, i32) {
    let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    for &(x, y) in dots {
        (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
    }
    if dots.is_empty() {
        (0, 0, 0, 0)
    } else {
        (x0, y0, x1 - x0 + 1, y1 - y0 + 1)
    }
}

/// A volta por fora, sem ponto no meio de uma reta. Começa onde o contorno começou, porque
/// `simplify` depende do primeiro ponto.
pub(crate) fn hull(dots: &[Dot]) -> Vec<Dot> {
    let mut sorted: Vec<(Dot, usize)> = dots.iter().copied().zip(0..).collect();
    sorted.sort_unstable();
    sorted.dedup_by_key(|one| one.0);
    if sorted.len() < 3 {
        return sorted.into_iter().map(|one| one.0).collect();
    }
    let turn = |a: Dot, b: Dot, c: Dot| {
        i64::from(b.0 - a.0) * i64::from(c.1 - a.1) - i64::from(b.1 - a.1) * i64::from(c.0 - a.0)
    };
    let half = |dots: &mut dyn Iterator<Item = (Dot, usize)>| {
        let mut out: Vec<(Dot, usize)> = Vec::new();
        for dot in dots {
            while out.len() > 1 && turn(out[out.len() - 2].0, out[out.len() - 1].0, dot.0) <= 0 {
                out.pop();
            }
            out.push(dot);
        }
        out.pop();
        out
    };
    let mut out = half(&mut sorted.iter().rev().copied());
    out.extend(half(&mut sorted.iter().copied()));
    let n = out.len();
    let rising = (0..n).filter(|&i| out[i].1 < out[(i + 1) % n].1).count();
    // Só uma quebra na volta: a ordem é a do contorno, e o começo fica logo depois dela.
    if n > 2 && (rising == 1 || rising == n - 1) {
        let up = rising == n - 1;
        if let Some(at) = (0..n).find(|&i| (out[i].1 < out[(i + 1) % n].1) != up) {
            out.rotate_left((at + 1) % n);
        }
    }
    out.into_iter().map(|one| one.0).collect()
}
pub(crate) fn perimeter(dots: &[Dot]) -> f64 {
    pairs(dots)
        .map(|(a, b)| f64::from(b.0 - a.0).hypot(f64::from(b.1 - a.1)))
        .sum()
}

pub(crate) fn area(dots: &[Dot]) -> f64 {
    let sum: i64 = pairs(dots)
        .map(|(a, b)| i64::from(a.0) * i64::from(b.1) - i64::from(b.0) * i64::from(a.1))
        .sum();
    sum.abs() as f64 / 2.0
}

pub(crate) fn quad_area(q: &Quad) -> f64 {
    let sum: f64 = (0..4)
        .map(|i| {
            let (a, b) = (q[i], q[(i + 1) % 4]);
            f64::from(a.x) * f64::from(b.y) - f64::from(b.x) * f64::from(a.y)
        })
        .sum();
    sum.abs() / 2.0
}

fn pairs(dots: &[Dot]) -> impl Iterator<Item = (Dot, Dot)> {
    dots.iter()
        .copied()
        .zip(dots.iter().copied().cycle().skip(1))
}

/// Tira os pontos a menos de `slack` da reta entre os vizinhos (Douglas e Peucker, fechado).
pub(crate) fn simplify(dots: &[Dot], slack: f64) -> Vec<Dot> {
    let count = dots.len();
    if count < 3 {
        return dots.to_vec();
    }
    let slack = slack * slack;
    let sub = |a: Dot, b: Dot| (f64::from(a.0 - b.0), f64::from(a.1 - b.1));
    // Os dois pontos mais longe um do outro, em três voltas.
    let (mut start, mut far, mut widest) = (0, 0, 0.0);
    for _ in 0..3 {
        start = (start + far) % count;
        (far, widest) = (0, 0.0);
        for step in 1..count {
            let (dx, dy) = sub(dots[(start + step) % count], dots[start]);
            let distance = dx * dx + dy * dy;
            if distance > widest {
                (far, widest) = (step, distance);
            }
        }
    }
    if widest <= slack {
        return vec![dots[start]];
    }
    let other = (start + far) % count;
    let mut todo = vec![(other, start), (start, other)];
    let mut out = Vec::new();
    while let Some((a, b)) = todo.pop() {
        let (dx, dy) = sub(dots[b], dots[a]);
        let (mut cut, mut widest) = (a, 0.0);
        let mut at = (a + 1) % count;
        while at != b {
            let (px, py) = sub(dots[at], dots[a]);
            let distance = (py * dx - px * dy).abs();
            if distance > widest {
                (cut, widest) = (at, distance);
            }
            at = (at + 1) % count;
        }
        if widest * widest <= slack * (dx * dx + dy * dy) {
            out.push(dots[a]);
        } else {
            todo.push((cut, b));
            todo.push((a, cut));
        }
    }
    straighten(&mut out, slack);
    out
}

/// A última volta: tira o ponto que ficou no meio de uma reta.
fn straighten(dots: &mut Vec<Dot>, slack: f64) {
    let mut at = 0;
    while at < dots.len() && dots.len() > 2 {
        let n = dots.len();
        let (before, here, after) = (dots[(at + n - 1) % n], dots[at], dots[(at + 1) % n]);
        let (dx, dy) = (f64::from(after.0 - before.0), f64::from(after.1 - before.1));
        let (px, py) = (f64::from(here.0 - before.0), f64::from(here.1 - before.1));
        let distance = (px * dy - py * dx).abs();
        let ahead = px * f64::from(after.0 - here.0) + py * f64::from(after.1 - here.1);
        if distance * distance <= 0.5 * slack * (dx * dx + dy * dy)
            && dx != 0.0
            && dy != 0.0
            && ahead >= 0.0
        {
            dots.remove(at);
        }
        at += 1;
    }
}

/// O menor retângulo em volta, em qualquer ângulo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Tilted {
    pub center: (f64, f64),
    /// O lado mais perto da horizontal.
    pub width: f64,
    pub height: f64,
    /// Em graus, de −45 a 45.
    pub angle: f64,
}

impl Tilted {
    pub(crate) fn corners(&self) -> Quad {
        let (sin, cos) = self.angle.to_radians().sin_cos();
        let (w, h) = (self.width / 2.0, self.height / 2.0);
        [(-w, -h), (w, -h), (w, h), (-w, h)].map(|(dx, dy)| {
            Point::new(
                (self.center.0 + dx * cos - dy * sin) as f32,
                (self.center.1 + dx * sin + dy * cos) as f32,
            )
        })
    }
}

/// Recebe a volta por fora. `None` com menos de dois pontos.
pub(crate) fn smallest_rect(hull: &[Dot]) -> Option<Tilted> {
    if hull.len() < 2 {
        return None;
    }
    let mut best: Option<(f64, Tilted)> = None;
    for (a, b) in pairs(hull) {
        let (dx, dy) = (f64::from(b.0 - a.0), f64::from(b.1 - a.1));
        let long = dx.hypot(dy);
        let (ux, uy) = (dx / long, dy / long);
        let (mut u0, mut u1, mut v0, mut v1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
        for &(x, y) in hull {
            let (x, y) = (f64::from(x), f64::from(y));
            let (u, v) = (x * ux + y * uy, y * ux - x * uy);
            (u0, u1, v0, v1) = (u0.min(u), u1.max(u), v0.min(v), v1.max(v));
        }
        let (w, h) = (u1 - u0, v1 - v0);
        if best.is_none_or(|(area, _)| w * h < area) {
            let (u, v) = (f64::midpoint(u0, u1), f64::midpoint(v0, v1));
            let raw = (uy.atan2(ux).to_degrees() + 45.0).rem_euclid(180.0) - 45.0;
            let (width, height, angle) = if raw > 45.0 {
                (h, w, raw - 90.0)
            } else {
                (w, h, raw)
            };
            best = Some((
                w * h,
                Tilted {
                    center: (u * ux - v * uy, u * uy + v * ux),
                    width,
                    height,
                    angle,
                },
            ));
        }
    }
    best.map(|(_, rect)| rect)
}
