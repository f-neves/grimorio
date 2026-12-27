//! A imagem e as contas de ponto: cinza, encolher, desfocar e endireitar.
//!
//! As contas seguem as do `OpenCV`, com que a medida das 120 cartas foi feita.

/// Um ponto da imagem, em pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
    pub fn distance(self, other: Self) -> f32 {
        (self.x - other.x).hypot(self.y - other.y)
    }
    pub fn middle(self, other: Self) -> Self {
        Self::new(
            f32::midpoint(self.x, other.x),
            f32::midpoint(self.y, other.y),
        )
    }
}

/// Quatro cantos: topo-esquerda, topo-direita, base-direita e base-esquerda.
pub type Quad = [Point; 4];

/// Pontos de oito bits, linha por linha. Com três canais, azul, verde e vermelho.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub channels: usize,
    pub data: Vec<u8>,
}

impl Image {
    pub fn new(width: usize, height: usize, channels: usize) -> Self {
        Self {
            width,
            height,
            channels,
            data: vec![0; width * height * channels],
        }
    }

    /// `None` se o tamanho não bate com os pontos.
    pub fn from_data(width: usize, height: usize, channels: usize, data: Vec<u8>) -> Option<Self> {
        let whole = width.checked_mul(height)?.checked_mul(channels)?;
        (whole > 0 && whole == data.len()).then_some(Self {
            width,
            height,
            channels,
            data,
        })
    }

    pub fn gray(&self) -> Self {
        if self.channels == 1 {
            return self.clone();
        }
        let data = self
            .data
            .as_chunks::<3>()
            .0
            .iter()
            .map(|p| {
                let sum = u32::from(p[0]) * 3735 + u32::from(p[1]) * 19235 + u32::from(p[2]) * 9798;
                ((sum + (1 << 14)) >> 15) as u8
            })
            .collect();
        Self {
            width: self.width,
            height: self.height,
            channels: 1,
            data,
        }
    }

    /// Encolhe uma imagem cinza, com a média da área que cada ponto novo cobre.
    pub fn shrink(&self, scale: f64) -> Self {
        let size = |side: usize| ((side as f64 * scale).round_ties_even() as usize).max(1);
        let (width, height) = (size(self.width), size(self.height));
        let (across, down) = (
            shares(self.width, width, scale),
            shares(self.height, height, scale),
        );
        let mut out = Self::new(width, height, 1);
        // Primeiro as linhas, somadas inteiras; depois as colunas.
        let mut sum = vec![0f32; self.width];
        for (parts, to) in down.iter().zip(out.data.chunks_exact_mut(width)) {
            sum.fill(0.0);
            for (i, line) in self.data[parts.from * self.width..]
                .chunks_exact(self.width)
                .take(parts.count)
                .enumerate()
            {
                let weight = parts.weight(i);
                sum.iter_mut()
                    .zip(line)
                    .for_each(|(sum, &v)| *sum += weight * f32::from(v));
            }
            for (to, parts) in to.iter_mut().zip(&across) {
                let cells = &sum[parts.from..][..parts.count];
                let whole: f32 = cells
                    .iter()
                    .enumerate()
                    .map(|(i, v)| parts.weight(i) * v)
                    .sum();
                *to = nearest(whole) as u8;
            }
        }
        out
    }
    /// O desfoque de 5 por 5, com pesos 1, 4, 6, 4 e 1.
    pub fn blur(&self) -> Self {
        let (w, h) = (self.width, self.height);
        let mut half = vec![0u16; w * h];
        for (line, to) in self.data.chunks_exact(w).zip(half.chunks_exact_mut(w)) {
            for x in 0..w {
                let at = |d: isize| u16::from(line[mirror(x as isize + d, w)]);
                to[x] = at(-2) + at(2) + 4 * (at(-1) + at(1)) + 6 * at(0);
            }
        }
        let mut out = Self::new(w, h, 1);
        for y in 0..h {
            let line = |d: isize| &half[mirror(y as isize + d, h) * w..][..w];
            let (a, b, c, d, e) = (line(-2), line(-1), line(0), line(1), line(2));
            for (x, to) in out.data[y * w..][..w].iter_mut().enumerate() {
                let sum = u32::from(a[x])
                    + u32::from(e[x])
                    + 4 * (u32::from(b[x]) + u32::from(d[x]))
                    + 6 * u32::from(c[x]);
                *to = ((sum + 128) >> 8) as u8;
            }
        }
        out
    }

    /// Recorta endireitando: `map` leva o ponto do recorte ao ponto desta imagem.
    /// Fora da imagem vale o ponto da borda.
    pub fn warp(&self, map: &Homography, width: usize, height: usize, smooth: Smooth) -> Self {
        let mut out = Self::new(width, height, self.channels);
        let n = self.channels;
        for (y, line) in out.data.chunks_exact_mut(width * n).enumerate() {
            for (x, to) in line.chunks_exact_mut(n).enumerate() {
                let (sx, sy) = map.at(x as f64, y as f64);
                match smooth {
                    Smooth::Linear => self.linear(sx, sy, to),
                    Smooth::Cubic => self.cubic(sx, sy, to),
                }
            }
        }
        out
    }

    fn linear(&self, x: f64, y: f64, to: &mut [u8]) {
        let (x0, y0) = (floor(x), floor(y));
        let (fx, fy) = ((x - f64::from(x0)) as f32, (y - f64::from(y0)) as f32);
        let (left, right) = (self.column(x0), self.column(x0 + 1));
        let (top, low) = (self.line(y0), self.line(y0 + 1));
        let mix = |line: &[u8], c: usize| {
            let (a, b) = (f32::from(line[left + c]), f32::from(line[right + c]));
            a + fx * (b - a)
        };
        for (c, to) in to.iter_mut().enumerate() {
            let (top, low) = (mix(top, c), mix(low, c));
            *to = nearest(top + fy * (low - top)) as u8;
        }
    }

    fn cubic(&self, x: f64, y: f64, to: &mut [u8]) {
        let (left, top) = (floor(x), floor(y));
        let wx = cubic_weights((x - f64::from(left)) as f32);
        let wy = cubic_weights((y - f64::from(top)) as f32);
        let xs = [-1, 0, 1, 2].map(|d| self.column(left + d));
        let ys = [-1, 0, 1, 2].map(|d| self.line(top + d));
        for (c, to) in to.iter_mut().enumerate() {
            let mut sum = 0.0;
            for (line, down) in ys.iter().zip(wy) {
                let at = |i: usize| wx[i] * f32::from(line[xs[i] + c]);
                sum += down * (at(0) + at(1) + at(2) + at(3));
            }
            *to = nearest(sum) as u8;
        }
    }

    fn column(&self, x: i32) -> usize {
        (x.max(0) as usize).min(self.width - 1) * self.channels
    }
    fn line(&self, y: i32) -> &[u8] {
        let wide = self.width * self.channels;
        &self.data[(y.max(0) as usize).min(self.height - 1) * wide..][..wide]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Smooth {
    Linear,
    Cubic,
}

fn mirror(at: isize, side: usize) -> usize {
    let last = side as isize - 1;
    if last == 0 {
        return 0;
    }
    let at = at.abs();
    (if at > last { 2 * last - at } else { at }).clamp(0, last) as usize
}

fn cubic_weights(x: f32) -> [f32; 4] {
    const A: f32 = -0.75;
    let first = ((A * (x + 1.0) - 5.0 * A) * (x + 1.0) + 8.0 * A) * (x + 1.0) - 4.0 * A;
    let second = ((A + 2.0) * x - (A + 3.0)) * x * x + 1.0;
    let z = 1.0 - x;
    let third = ((A + 2.0) * z - (A + 3.0)) * z * z + 1.0;
    [first, second, third, 1.0 - first - second - third]
}

/// De que pontos antigos sai um ponto novo. O primeiro e o último podem entrar só em parte.
#[derive(Debug, Clone, Copy)]
struct Share {
    from: usize,
    count: usize,
    first: f32,
    inner: f32,
    last: f32,
}

impl Share {
    fn weight(&self, at: usize) -> f32 {
        if at == 0 {
            self.first
        } else if at + 1 == self.count {
            self.last
        } else {
            self.inner
        }
    }
}

fn shares(from: usize, to: usize, scale: f64) -> Vec<Share> {
    let step = 1.0 / scale;
    (0..to)
        .map(|at| {
            let start = at as f64 * step;
            let end = start + step;
            let cell = step.min(from as f64 - start);
            let last = (end.floor() as usize).min(from - 1);
            let first = (start.ceil() as usize).min(last);
            let inner = (1.0 / cell) as f32;
            let before = first as f64 - start;
            let after = end - last as f64;
            let has_before = before > 1e-3 && first > 0;
            let has_after = after > 1e-3;
            let begin = first - usize::from(has_before);
            Share {
                from: begin,
                count: (last + usize::from(has_after) - begin).max(1),
                first: if has_before {
                    (before / cell) as f32
                } else {
                    inner
                },
                inner,
                last: if has_after {
                    (after.min(1.0).min(cell) / cell) as f32
                } else {
                    inner
                },
            }
        })
        .collect()
}

/// O inteiro mais perto; no meio, o par. Vale até 4 milhões, e não chama função da máquina.
pub(crate) fn nearest(v: f32) -> f32 {
    const PUSH: f32 = 12_582_912.0;
    (v + PUSH) - PUSH
}

/// O inteiro abaixo.
fn floor(v: f64) -> i32 {
    let whole = v as i32;
    whole - i32::from(f64::from(whole) > v)
}
/// A conta que leva um plano ao outro, para endireitar a carta.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Homography([f64; 9]);

impl Homography {
    /// A que leva cada canto de `from` ao de `to`. `None` se três cantos estão em linha.
    pub fn between(from: &Quad, to: &Quad) -> Option<Self> {
        let mut rows = [[0f64; 9]; 8];
        for (i, (a, b)) in from.iter().zip(to).enumerate() {
            let (x, y, u, v) = (
                f64::from(a.x),
                f64::from(a.y),
                f64::from(b.x),
                f64::from(b.y),
            );
            rows[i] = [x, y, 1.0, 0.0, 0.0, 0.0, -x * u, -y * u, u];
            rows[i + 4] = [0.0, 0.0, 0.0, x, y, 1.0, -x * v, -y * v, v];
        }
        for col in 0..8 {
            let best =
                (col..8).max_by(|&a, &b| rows[a][col].abs().total_cmp(&rows[b][col].abs()))?;
            rows.swap(col, best);
            let pivot = rows[col];
            if pivot[col].abs() < 1e-12 {
                return None;
            }
            for (i, row) in rows.iter_mut().enumerate() {
                if i != col {
                    let k = row[col] / pivot[col];
                    row.iter_mut().zip(pivot).for_each(|(a, b)| *a -= k * b);
                }
            }
        }
        let mut m = [1f64; 9];
        for (i, row) in rows.iter().enumerate() {
            m[i] = row[8] / row[i];
        }
        Some(Self(m))
    }

    pub fn at(&self, x: f64, y: f64) -> (f64, f64) {
        let m = &self.0;
        let w = m[6] * x + m[7] * y + m[8];
        let k = if w == 0.0 { 0.0 } else { 1.0 / w };
        (
            (m[0] * x + m[1] * y + m[2]) * k,
            (m[3] * x + m[4] * y + m[5]) * k,
        )
    }

    pub fn point(&self, p: Point) -> Point {
        let (x, y) = self.at(f64::from(p.x), f64::from(p.y));
        Point::new(x as f32, y as f32)
    }
}
