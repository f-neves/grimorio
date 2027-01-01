//! Quanto detalhe fino e quanta luz há na carta. Servem só para o aviso na tela: nenhuma resposta
//! depende deles.

use crate::image::{Homography, Image, Point, Quad};

/// O meio da carta, em milímetros: esquerda, topo, direita e base. Há texto e desenho em todas.
const MIDDLE: [f32; 4] = [6.0, 50.0, 57.0, 80.0];
/// Menos pontos que isto não dizem nada.
const FEW: usize = 400;

/// Abaixo desta luz média, de 0 a 255, falta luz.
const DARK: f32 = 60.0;
/// Abaixo desta nitidez, na pior das duas direções, o quadro está tremido ou fora de foco.
const SOFT: f32 = 0.34;
/// Quantos quadros ruins seguidos pedem um aviso.
const LONG: u32 = 4;

/// O que falta aos últimos quadros.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lack {
    Light,
    Steadiness,
}

/// Quantos quadros seguidos saíram ruins, de cada jeito. O quadro sem a medida recomeça a conta.
#[derive(Debug, Default)]
pub(crate) struct Poor {
    dark: u32,
    soft: u32,
}

impl Poor {
    pub(crate) fn add(&mut self, light: Option<f32>, sharpness: Option<f32>) {
        let next = |count: u32, is_poor: bool| if is_poor { count + 1 } else { 0 };
        self.dark = next(self.dark, light.is_some_and(|own| own < DARK));
        self.soft = next(self.soft, sharpness.is_some_and(|own| own < SOFT));
    }

    /// A luz vem primeiro: com pouca, a câmera expõe por mais tempo, e a mão treme mais. Sem lanterna
    /// por acender, não há o que pedir dela.
    pub(crate) const fn lack(&self, can_light: bool) -> Option<Lack> {
        if can_light && self.dark >= LONG {
            Some(Lack::Light)
        } else if self.soft >= LONG {
            Some(Lack::Steadiness)
        } else {
            None
        }
    }
}

/// A luz média dentro da carta, de 0 a 255. `small` é o quadro em cinza já encolhido, `card` vem na
/// medida do quadro inteiro, e `scale` diz quanto `small` encolheu.
pub fn light(small: &Image, card: &Quad, scale: f32) -> Option<f32> {
    let [a, b, c, d] = card.map(|p| Point::new(p.x * scale, p.y * scale));
    // O maior retângulo em pé que cabe entre os cantos.
    let (left, right) = (a.x.max(d.x) as usize, b.x.min(c.x) as usize);
    let (top, bottom) = (a.y.max(b.y) as usize, c.y.min(d.y) as usize);
    let (right, bottom) = (right.min(small.width), bottom.min(small.height));
    if small.channels != 1 || right <= left || bottom <= top {
        return None;
    }
    let lines = small.data.chunks_exact(small.width);
    let lines = lines.take(bottom).skip(top);
    let sum: u32 = lines
        .flat_map(|line| &line[left..right])
        .map(|&dot| u32::from(dot))
        .sum();
    Some(sum as f32 / ((right - left) * (bottom - top)) as f32)
}

/// A maior mudança entre pontos vizinhos, dividida pela de pontos a quatro de distância. Na imagem
/// fora de foco a primeira cai muito mais. `gray` é o quadro em cinza, e `card`, os cantos nele.
/// Primeiro ao longo das linhas, depois de cima para baixo: o tremido só apaga o detalhe na direção
/// em que a mão andou.
pub fn sharpness(gray: &Image, card: &Quad) -> Option<[f32; 2]> {
    let whole = [(0.0, 0.0), (63.0, 0.0), (63.0, 88.0), (0.0, 88.0)].map(|(x, y)| Point::new(x, y));
    let map = Homography::between(&whole, card)?;
    let [left, top, right, bottom] = MIDDLE;
    let corners = [(left, top), (right, top), (right, bottom), (left, bottom)]
        .map(|(x, y)| map.point(Point::new(x, y)));
    let least = |side: fn(&Point) -> f32| corners.iter().map(side).fold(f32::MAX, f32::min);
    let most = |side: fn(&Point) -> f32| corners.iter().map(side).fold(0.0, f32::max);
    let (from, to) = (
        least(|p| p.x) as usize,
        (most(|p| p.x) as usize).min(gray.width),
    );
    let (first, last) = (
        least(|p| p.y) as usize,
        (most(|p| p.y) as usize).min(gray.height),
    );
    if gray.channels != 1 || to < from + 5 || last < first + 5 || (to - from) * (last - first) < FEW
    {
        return None;
    }
    let lines = gray.data.chunks_exact(gray.width).take(last).skip(first);
    let lines = lines.map(|line| &line[from..to]);
    let across = |apart: usize| {
        let pairs = lines.clone().map(|line| (line, &line[apart..]));
        high(&changes(pairs))
    };
    let down = |apart: usize| high(&changes(lines.clone().zip(lines.clone().skip(apart))));
    Some([across(1) / (across(4) + 1.0), down(1) / (down(4) + 1.0)])
}

/// Quantas vezes sai cada diferença entre os pontos de um lado e os do outro.
fn changes<'a>(pairs: impl Iterator<Item = (&'a [u8], &'a [u8])>) -> [usize; 256] {
    let mut counts = [0; 256];
    for (one, other) in pairs {
        for (a, b) in one.iter().zip(other) {
            counts[usize::from(a.abs_diff(*b))] += 1;
        }
    }
    counts
}

/// O valor que só um em cada cem passa, com a fração entre os dois lugares mais perto.
fn high(counts: &[usize; 256]) -> f32 {
    let total: usize = counts.iter().sum();
    let place = total.saturating_sub(1) as f64 * 0.99;
    let at = |rank: usize| {
        let mut left = rank;
        let found = counts.iter().position(|&count| {
            let is_here = left < count;
            left = left.saturating_sub(count);
            is_here
        });
        found.unwrap_or(0) as f64
    };
    let (low, up) = (at(place.floor() as usize), at(place.ceil() as usize));
    (low + (up - low) * place.fract()) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blurred_card_is_less_sharp() {
        let mut gray = Image::new(300, 400, 1);
        // Listras de quatro pontos.
        for (at, dot) in gray.data.iter_mut().enumerate() {
            *dot = if at % 300 / 4 % 2 == 0 { 40 } else { 200 };
        }
        let card = [(20.0, 20.0), (272.0, 20.0), (272.0, 372.0), (20.0, 372.0)]
            .map(|(x, y)| Point::new(x, y));
        let sharp = sharpness(&gray, &card);
        // De cima para baixo nada muda: as listras são em pé.
        assert_eq!(sharp, Some([160.0 / 161.0, 0.0]));
        let soft = sharpness(&gray.blur(), &card);
        assert!(soft < sharp, "{soft:?}");
        assert_eq!(sharpness(&Image::new(300, 400, 1), &card), Some([0.0; 2]));
        // As mesmas listras deitadas: a conta é a mesma, na outra direção.
        for (at, dot) in gray.data.iter_mut().enumerate() {
            *dot = if at / 300 / 4 % 2 == 0 { 40 } else { 200 };
        }
        assert_eq!(sharpness(&gray, &card), Some([0.0, 160.0 / 161.0]));
    }

    #[test]
    fn the_light_is_the_one_inside_the_card() {
        let mut small = Image::new(30, 40, 1);
        for (at, dot) in small.data.iter_mut().enumerate() {
            let (x, y) = (at % 30, at / 30);
            let is_inside = (5..25).contains(&x) && (10..38).contains(&y);
            *dot = if is_inside { 50 } else { 255 };
        }
        let card = |right: f32, low: f32| {
            [(20.0, 40.0), (right, 40.0), (right, low), (20.0, low)].map(|(x, y)| Point::new(x, y))
        };
        assert_eq!(light(&small, &card(100.0, 152.0), 0.25), Some(50.0));
        // O que passa da beira não conta.
        assert!(light(&small, &card(900.0, 900.0), 0.25).is_some_and(|own| own > 50.0));
        assert_eq!(light(&small, &card(20.0, 152.0), 0.25), None);
    }

    #[test]
    fn four_poor_frames_in_a_row_are_a_lack() {
        let after = |frames: &[(f32, f32)], can_light| {
            let mut poor = Poor::default();
            for &(light, sharpness) in frames {
                poor.add(Some(light), Some(sharpness));
            }
            poor.lack(can_light)
        };
        let (good, dark, soft, both) = ((60.0, 0.34), (59.0, 0.5), (150.0, 0.33), (59.0, 0.33));
        assert_eq!(after(&[good; 9], true), None, "no corte ainda é bom");
        assert_eq!(after(&[dark; 3], true), None);
        assert_eq!(after(&[dark; 4], true), Some(Lack::Light));
        assert_eq!(
            after(&[dark; 9], false),
            None,
            "não há lanterna por acender"
        );
        assert_eq!(after(&[soft; 4], true), Some(Lack::Steadiness));
        assert_eq!(after(&[both; 4], true), Some(Lack::Light));
        assert_eq!(after(&[both; 4], false), Some(Lack::Steadiness));
        assert_eq!(after(&[dark, dark, dark, good, dark], true), None);
        assert_eq!(after(&[soft, soft, soft, soft, good], true), None);
        let mut poor = Poor::default();
        for light in [Some(9.0), Some(9.0), Some(9.0), None, Some(9.0)] {
            poor.add(light, None);
        }
        assert_eq!(poor.lack(true), None, "sem a medida, recomeça");
    }

    #[test]
    fn the_place_between_two_values() {
        let mut counts = [0; 256];
        // 0, 1, ..., 100: o lugar é o 99. Com um a mais, fica entre dois.
        counts[..=100].fill(1);
        assert!((high(&counts) - 99.0).abs() < 1e-4);
        counts[101] = 1;
        assert!((high(&counts) - 99.99).abs() < 1e-4);
        assert!(high(&[0; 256]).abs() < 1e-6);
    }

    #[test]
    fn a_card_out_of_the_frame_has_no_number() {
        let gray = Image::new(300, 400, 1);
        let far = [
            (900.0, 900.0),
            (1000.0, 900.0),
            (1000.0, 1040.0),
            (900.0, 1040.0),
        ]
        .map(|(x, y)| Point::new(x, y));
        assert_eq!(sharpness(&gray, &far), None);
    }
}
