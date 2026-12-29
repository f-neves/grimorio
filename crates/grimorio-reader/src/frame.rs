//! O quadro como a câmera do Android o entrega, em YUV 4:2:0, e a imagem que o leitor lê.

use crate::image::Image;

/// Um dos três planos do quadro.
#[derive(Debug, Clone, Copy)]
pub struct Plane<'a> {
    pub data: &'a [u8],
    /// De uma linha à seguinte, em bytes. O fim da linha pode ser enchimento.
    pub row: usize,
    /// De um ponto ao seguinte. Nos planos de cor costuma ser 2, com o outro plano no meio.
    pub step: usize,
}

impl Plane<'_> {
    /// Os pontos cabem no que veio? A última linha pode vir sem o enchimento.
    fn holds(&self, width: usize, height: usize) -> bool {
        let last = |count: usize, step: usize| count.checked_sub(1)?.checked_mul(step);
        let Some(across) = last(width, self.step) else {
            return false;
        };
        let end = last(height, self.row).and_then(|down| down.checked_add(across));
        self.step > 0 && across < self.row && end.is_some_and(|end| end < self.data.len())
    }
}

/// Quanto girar o quadro para a carta ficar em pé, no sentido do relógio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Turn {
    None,
    Right,
    Half,
    Left,
}

impl Turn {
    /// O que a câmera do Android diz, em graus.
    pub const fn from_degrees(degrees: i32) -> Option<Self> {
        match degrees {
            0 => Some(Self::None),
            90 => Some(Self::Right),
            180 => Some(Self::Half),
            270 => Some(Self::Left),
            _ => None,
        }
    }
}

/// Um quadro da câmera: a luz no tamanho inteiro e as duas cores na metade.
#[derive(Debug, Clone, Copy)]
pub struct Frame<'a> {
    pub width: usize,
    pub height: usize,
    pub light: Plane<'a>,
    pub blue: Plane<'a>,
    pub red: Plane<'a>,
    pub turn: Turn,
}

impl Frame<'_> {
    /// A imagem em pé, em azul, verde e vermelho. `None` se o tamanho não bate com os pontos.
    ///
    /// As cores são as do JFIF, como no JPEG, e se espalham com três partes do ponto mais perto e uma
    /// do seguinte, em cada direção.
    pub fn to_image(&self) -> Option<Image> {
        let (width, height) = (self.width, self.height);
        let (wide, high) = (width.div_ceil(2), height.div_ceil(2));
        let is_whole = self.light.holds(width, height)
            && self.blue.holds(wide, high)
            && self.red.holds(wide, high);
        if !is_whole {
            return None;
        }
        // O tamanho cabe: a luz já tem mais pontos do que isto.
        let is_lying = matches!(self.turn, Turn::Right | Turn::Left);
        let mut out = if is_lying {
            Image::new(height, width, 3)
        } else {
            Image::new(width, height, 3)
        };
        let (mut blues, mut reds) = (vec![0; wide], vec![0; wide]);
        for y in 0..height {
            mix_rows(&self.blue, y, high, &mut blues);
            mix_rows(&self.red, y, high, &mut reds);
            let light = &self.light.data[y * self.light.row..];
            // Onde cai o primeiro ponto da linha, e o passo até o seguinte.
            let (first, step) = match self.turn {
                Turn::None => (y * width, 1),
                Turn::Half => ((height - y) * width - 1, -1),
                Turn::Right => (height - 1 - y, height.cast_signed()),
                Turn::Left => ((width - 1) * height + y, -height.cast_signed()),
            };
            for x in 0..width {
                let color = color(
                    light[x * self.light.step],
                    mix_across(&blues, x),
                    mix_across(&reds, x),
                );
                let to = first.wrapping_add_signed(x.cast_signed() * step) * 3;
                out.data[to..to + 3].copy_from_slice(&color);
            }
        }
        Some(out)
    }
}

/// O ponto vizinho na metade do tamanho: o de antes para os pares, o de depois para os ímpares.
fn beside(at: usize, count: usize) -> usize {
    let own = at / 2;
    if at.is_multiple_of(2) {
        own.saturating_sub(1)
    } else {
        (own + 1).min(count - 1)
    }
}

/// Uma linha de cor na altura da linha `y` da luz, em quartos.
fn mix_rows(plane: &Plane<'_>, y: usize, high: usize, out: &mut [i32]) {
    let line = |at: usize| plane.data[at * plane.row..].iter().step_by(plane.step);
    let pairs = line(y / 2).zip(line(beside(y, high)));
    for (out, (&near, &far)) in out.iter_mut().zip(pairs) {
        *out = 3 * i32::from(near) + i32::from(far);
    }
}

/// A cor no ponto `x` da luz, em dezesseis avos.
fn mix_across(line: &[i32], x: usize) -> i32 {
    3 * line[x / 2] + line[beside(x, line.len())]
}

/// Os pesos do JFIF em 16 bits; a cor vem em dezesseis avos, com o zero em 128.
fn color(light: u8, blue: i32, red: i32) -> [u8; 3] {
    const HALF: i32 = 1 << 19;
    let light = (i32::from(light) << 20) + HALF;
    let (blue, red) = (blue - (128 << 4), red - (128 << 4));
    [
        light + 116_130 * blue,
        light - 22_554 * blue - 46_802 * red,
        light + 91_881 * red,
    ]
    .map(|sum| (sum >> 20).clamp(0, 255) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIGHT: [u8; 8] = [10, 20, 30, 40, 50, 60, 70, 80];

    fn plane(data: &[u8], row: usize, step: usize) -> Plane<'_> {
        Plane { data, row, step }
    }

    fn frame<'a>(light: Plane<'a>, blue: Plane<'a>, red: Plane<'a>, turn: Turn) -> Frame<'a> {
        Frame {
            width: 4,
            height: 2,
            light,
            blue,
            red,
            turn,
        }
    }

    fn lights(turn: Turn) -> Option<(usize, usize, Vec<u8>)> {
        let gray = [128; 2];
        let frame = frame(
            plane(&LIGHT, 4, 1),
            plane(&gray, 2, 1),
            plane(&gray, 2, 1),
            turn,
        );
        let img = frame.to_image()?;
        // Sem cor, os três canais são a luz.
        assert!(
            img.data
                .as_chunks::<3>()
                .0
                .iter()
                .all(|[b, g, r]| b == g && g == r)
        );
        Some((
            img.width,
            img.height,
            img.data.iter().copied().step_by(3).collect(),
        ))
    }

    #[test]
    fn turns_to_the_right_side() {
        assert_eq!(lights(Turn::None), Some((4, 2, LIGHT.to_vec())));
        assert_eq!(
            lights(Turn::Right),
            Some((2, 4, vec![50, 10, 60, 20, 70, 30, 80, 40]))
        );
        assert_eq!(
            lights(Turn::Half),
            Some((4, 2, vec![80, 70, 60, 50, 40, 30, 20, 10]))
        );
        assert_eq!(
            lights(Turn::Left),
            Some((2, 4, vec![40, 80, 30, 70, 20, 60, 10, 50]))
        );
        assert_eq!(
            [0, 90, 180, 270, 45, -90].map(Turn::from_degrees),
            [
                Some(Turn::None),
                Some(Turn::Right),
                Some(Turn::Half),
                Some(Turn::Left),
                None,
                None
            ]
        );
    }

    #[test]
    fn known_colors_come_back() {
        // As cores puras do JFIF, como o JPEG as escreve.
        for ([light, blue, red], [b, g, r]) in [
            ([76, 85, 255], [0, 0, 255]),
            ([150, 44, 21], [0, 255, 0]),
            ([29, 255, 107], [255, 0, 0]),
            ([255, 128, 128], [255, 255, 255]),
            ([0, 128, 128], [0, 0, 0]),
        ] {
            let got = color(light, i32::from(blue) * 16, i32::from(red) * 16);
            for (got, wanted) in got.into_iter().zip([b, g, r]) {
                assert!(i32::abs(i32::from(got) - wanted) <= 2, "{got} e {wanted}");
            }
        }
    }

    #[test]
    fn padding_and_mixed_planes_do_not_leak() {
        // Enchimento 255 no fim da linha, e as duas cores entremeadas, sem o último byte.
        let light = [10, 20, 30, 40, 255, 255, 50, 60, 70, 80];
        let mixed = [100, 200, 110, 210];
        let (blue, red) = ([100, 110], [200, 210]);
        let padded = frame(
            plane(&light, 6, 1),
            plane(&mixed[..3], 4, 2),
            plane(&mixed[1..], 4, 2),
            Turn::Right,
        );
        let tight = frame(
            plane(&LIGHT, 4, 1),
            plane(&blue, 2, 1),
            plane(&red, 2, 1),
            Turn::Right,
        );
        assert!(padded.to_image().is_some());
        assert_eq!(padded.to_image(), tight.to_image());
    }

    #[test]
    fn color_spreads_between_its_points() {
        let line = [0, 160];
        assert_eq!(
            [0, 1, 2, 3].map(|x| mix_across(&line, x)),
            [0, 160, 480, 640]
        );
        assert_eq!(mix_across(&[7], 0), 28);
    }

    #[test]
    fn a_frame_that_does_not_fit_is_refused() {
        let gray = [128; 2];
        let good = frame(
            plane(&LIGHT, 4, 1),
            plane(&gray, 2, 1),
            plane(&gray, 2, 1),
            Turn::None,
        );
        assert!(good.to_image().is_some());
        let light = |light| Frame { light, ..good };
        let blue = |blue| Frame { blue, ..good };
        for (what, bad) in [
            ("luz curta", light(plane(&LIGHT[..7], 4, 1))),
            ("linha menor que o quadro", light(plane(&LIGHT, 3, 1))),
            ("passo zero", light(plane(&LIGHT, 4, 0))),
            ("linha zero", light(plane(&LIGHT, 0, 1))),
            ("linha que estoura", light(plane(&LIGHT, usize::MAX, 1))),
            ("passo que estoura", light(plane(&LIGHT, 4, usize::MAX))),
            ("cor curta", blue(plane(&gray[..1], 2, 1))),
            ("cor vazia", blue(plane(&[], 2, 1))),
            (
                "vermelho curto",
                Frame {
                    red: plane(&gray[..1], 2, 1),
                    ..good
                },
            ),
            ("sem largura", Frame { width: 0, ..good }),
            ("sem altura", Frame { height: 0, ..good }),
            (
                "tamanho que estoura",
                Frame {
                    width: usize::MAX,
                    ..good
                },
            ),
        ] {
            assert_eq!(bad.to_image(), None, "{what}");
        }
    }

    #[test]
    fn odd_sizes_use_the_last_color_twice() {
        let gray = [128; 4];
        let odd = Frame {
            width: 3,
            height: 3,
            light: plane(&[9; 9], 3, 1),
            blue: plane(&gray, 2, 1),
            red: plane(&gray, 2, 1),
            turn: Turn::Left,
        };
        assert_eq!(odd.to_image().map(|img| img.data), Some(vec![9; 27]));
    }
}
