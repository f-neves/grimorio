//! Quanto detalhe fino há na carta. Só se mede: nenhuma regra usa este número.

use crate::image::{Homography, Image, Point, Quad};

/// O meio da carta, em milímetros: esquerda, topo, direita e base. Há texto e desenho em todas.
const MIDDLE: [f32; 4] = [6.0, 50.0, 57.0, 80.0];
/// Menos pontos que isto não dizem nada.
const FEW: usize = 400;

/// A maior mudança entre pontos vizinhos, dividida pela de pontos a quatro de distância. Na imagem
/// fora de foco a primeira cai muito mais. `gray` é o quadro em cinza, e `card`, os cantos nele.
pub fn sharpness(gray: &Image, card: &Quad) -> Option<f32> {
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
    if gray.channels != 1 || to < from + 5 || last <= first || (to - from) * (last - first) < FEW {
        return None;
    }
    let (mut near, mut far) = ([0usize; 256], [0usize; 256]);
    for line in gray.data.chunks_exact(gray.width).take(last).skip(first) {
        let line = &line[from..to];
        count(line, 1, &mut near);
        count(line, 4, &mut far);
    }
    Some(high(&near) / (high(&far) + 1.0))
}

fn count(line: &[u8], apart: usize, into: &mut [usize; 256]) {
    for (a, b) in line.iter().zip(&line[apart..]) {
        into[usize::from(a.abs_diff(*b))] += 1;
    }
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
        assert_eq!(sharp, Some(160.0 / 161.0));
        let soft = sharpness(&gray.blur(), &card);
        assert!(soft < sharp, "{soft:?}");
        assert!(sharpness(&Image::new(300, 400, 1), &card).is_some_and(|flat| flat < 0.01));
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
