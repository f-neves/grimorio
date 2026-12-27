//! Contas conferidas em figuras desenhadas. Nenhuma foto entra no repositório.

use crate::image::{Homography, Image, Point, Quad, Smooth};
use crate::read::Patterns;
use crate::shape::{area, bounds, contours, hull, perimeter, simplify, smallest_rect};
use crate::{Change, Look, View, Watcher, alike, find_card, name_in};

/// Pinta um quadrilátero, com os cantos em volta, na ordem.
fn paint(img: &mut Image, quad: &Quad, tone: u8) {
    for y in 0..img.height {
        for x in 0..img.width {
            let p = Point::new(x as f32, y as f32);
            let is_in = (0..4).all(|i| {
                let (a, b) = (quad[i], quad[(i + 1) % 4]);
                (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x) >= 0.0
            });
            if is_in {
                img.data[y * img.width + x] = tone;
            }
        }
    }
}

/// Uma carta de `high` pontos de altura, girada.
fn card(center: Point, high: f32, degrees: f32) -> Quad {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let (w, h) = (high * 63.0 / 88.0 / 2.0, high / 2.0);
    [(-w, -h), (w, -h), (w, h), (-w, h)]
        .map(|(x, y)| Point::new(center.x + x * cos - y * sin, center.y + x * sin + y * cos))
}

#[test]
fn finds_a_drawn_card_at_any_small_angle() {
    // Em fundo claro o contorno sai um pouco por fora: a vizinhança mais clara entra junto.
    for (tone, ground, slack) in [(210, 40, 9.0), (30, 170, 40.0)] {
        for degrees in [-12.0, 0.0, 7.0] {
            let mut img = Image::new(1080, 1440, 1);
            img.data.fill(ground);
            let drawn = card(Point::new(560.0, 700.0), 900.0, degrees);
            paint(&mut img, &drawn, tone);
            let found = find_card(&img).unwrap_or_default();
            let far = found
                .iter()
                .zip(drawn)
                .map(|(a, b)| a.distance(b))
                .fold(0.0, f32::max);
            assert!(far < slack, "{tone} {degrees}: {found:?} e não {drawn:?}");
        }
    }
}

#[test]
fn ignores_what_is_not_a_card() {
    let mut img = Image::new(1080, 1440, 1);
    img.data.fill(90);
    assert_eq!(find_card(&img), None, "quadro liso");
    // Um quadrado, e uma carta cortada pela borda.
    let square = [
        (300.0, 300.0),
        (800.0, 300.0),
        (800.0, 800.0),
        (300.0, 800.0),
    ]
    .map(|(x, y)| Point::new(x, y));
    paint(&mut img, &square, 220);
    assert_eq!(find_card(&img), None, "quadrado");
    img.data.fill(90);
    paint(&mut img, &card(Point::new(300.0, 700.0), 900.0, 0.0), 220);
    assert_eq!(find_card(&img), None, "carta cortada");
}

#[test]
fn a_ring_has_two_borders() {
    let mut ink = vec![0u8; 20 * 20];
    for y in 4..14 {
        for x in 3..15 {
            ink[y * 20 + x] = u8::from(!(6..11).contains(&y) || !(6..12).contains(&x));
        }
    }
    ink[17 * 20 + 18] = 1;
    let found: Vec<_> = contours(&ink, 20, 20)
        .iter()
        .map(|dots| bounds(dots))
        .collect();
    assert_eq!(found, [(3, 4, 12, 10), (5, 5, 8, 7), (18, 17, 1, 1)]);
}

#[test]
fn the_hull_and_its_smallest_rect() {
    let dots = [(0, 0), (4, 2), (10, 0), (10, 5), (10, 8), (3, 3), (0, 8)];
    let around = hull(&dots);
    assert_eq!(around.len(), 4, "{around:?}");
    assert!((area(&around) - 80.0).abs() < 1e-9 && (perimeter(&around) - 36.0).abs() < 1e-9);
    assert_eq!(simplify(&around, 0.5).len(), 4);
    let rect = smallest_rect(&around).map(|r| (r.width, r.height, r.angle));
    assert_eq!(rect, Some((10.0, 8.0, 0.0)));
    // Um losango: o menor retângulo fica a 45 graus.
    let tilted =
        smallest_rect(&hull(&[(5, 0), (10, 5), (5, 10), (0, 5)])).map(|r| r.width * r.height);
    assert!(tilted.is_some_and(|area| (area - 50.0).abs() < 1e-6));
    assert_eq!(smallest_rect(&hull(&[(3, 3)])), None);
}

#[test]
fn straightening_keeps_the_dots_and_repeats_the_edge() {
    let data = (0..12 * 9 * 3).map(|i| (i * 7 % 251) as u8).collect();
    let img = Image::from_data(12, 9, 3, data).unwrap_or_else(|| Image::new(12, 9, 3));
    let at = |x: f32, y: f32| Point::new(x, y);
    let same = [at(0.0, 0.0), at(12.0, 0.0), at(12.0, 9.0), at(0.0, 9.0)];
    let moved = same.map(|p| at(p.x + 40.0, p.y - 40.0));
    for smooth in [Smooth::Linear, Smooth::Cubic] {
        let map = Homography::between(&same, &same);
        assert_eq!(
            map.map(|map| img.warp(&map, 12, 9, smooth)),
            Some(img.clone())
        );
        // Toda fora, à direita e acima: só o canto se repete.
        let far = Homography::between(&same, &moved).map(|map| img.warp(&map, 12, 9, smooth));
        let corner = &img.data[11 * 3..12 * 3];
        assert!(far.is_some_and(|far| far.data.as_chunks::<3>().0.iter().all(|dot| dot == corner)));
    }
    let line = [at(0.0, 0.0), at(1.0, 0.0), at(2.0, 0.0), at(3.0, 0.0)];
    assert_eq!(Homography::between(&line, &same), None);
}

#[test]
fn shrinking_is_the_mean_of_the_area() {
    let img = Image::from_data(
        4,
        4,
        1,
        vec![0, 4, 8, 8, 4, 8, 8, 8, 100, 100, 0, 0, 100, 100, 0, 0],
    );
    assert_eq!(
        img.map(|img| img.shrink(0.5).data),
        Some(vec![4, 8, 100, 0])
    );
    let flat = Image::from_data(9, 9, 1, vec![77; 81]);
    assert_eq!(
        flat.map(|img| img.shrink(4.0 / 9.0).data),
        Some(vec![77; 16])
    );
}

/// Uma arte qualquer, sempre a mesma para o mesmo número, vista com a luz e o lugar dados.
fn picture(kind: u32, light: f32, shift: usize) -> Option<View> {
    let mut img = Image::new(630, 880, 1);
    let mut seed = kind.wrapping_mul(2_654_435_761) | 1;
    let blocks: Vec<f32> = (0..64 * 90)
        .map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 25) as f32
        })
        .collect();
    for y in 0..880 {
        for x in 0..630 {
            let tone = blocks[y / 30 * 64 + (x + shift) / 30];
            img.data[y * 630 + x] = (40.0 + tone * light) as u8;
        }
    }
    let card = [(0.0, 0.0), (630.0, 0.0), (630.0, 880.0), (0.0, 880.0)];
    View::new(img, &card.map(|(x, y)| Point::new(x, y)), 1.0)
}

fn look(name: &str, view: Option<View>) -> Look {
    Look {
        found: true,
        name: name_in([name]),
        has_foot: true,
        view,
    }
}

#[test]
fn follows_one_card_after_the_other() {
    let mut watcher = Watcher::default();
    let mut see =
        |name: &str, kind, light, shift| watcher.see(look(name, picture(kind, light, shift)));
    assert_eq!(see("Fog", 1, 1.0, 0), Change::New);
    assert_eq!(
        see("Fog", 1, 0.6, 12),
        Change::Same,
        "outra luz e um pouco para o lado"
    );
    assert_eq!(
        see("Fog", 9, 1.0, 0),
        Change::Unsure,
        "outra arte com o mesmo nome espera confirmar"
    );
    assert_eq!(see("Wood Elves", 2, 1.0, 0), Change::New);
    assert_eq!(
        see("Wood Eives", 2, 1.0, 0),
        Change::Same,
        "uma letra trocada"
    );
    assert_eq!(
        see("w", 2, 1.0, 0),
        Change::Same,
        "sem nome, com a mesma arte"
    );
    assert_eq!(see("", 3, 1.0, 0), Change::Unsure);
    assert_eq!(
        see("Wood Elves", 2, 1.0, 0),
        Change::Same,
        "era só um quadro ruim"
    );
    let blind = [3, 3, 3].map(|kind| see("", kind, 1.0, 0));
    assert_eq!(
        blind,
        [Change::Unsure, Change::Unsure, Change::New],
        "carta nova sem nome legível"
    );
}

#[test]
fn the_same_art_in_another_language_is_another_card() {
    let mut watcher = Watcher::default();
    let mut see = |name: &str| watcher.see(look(name, picture(4, 1.0, 0)));
    assert_eq!(see("Restauradora Krosana"), Change::New);
    assert_eq!(
        see("xq zvw jjk"),
        Change::Unsure,
        "um quadro mal lido não troca a carta"
    );
    assert_eq!(see("Restauradora Krosana"), Change::Same);
    assert_eq!(
        [see("Krosan Restorer"), see("Krosan Restorer")],
        [Change::Unsure, Change::New]
    );
}

#[test]
fn another_printing_on_top_of_the_same_name() {
    let mut watcher = Watcher::default();
    let mut see = |kind| watcher.see(look("Floresta", picture(kind, 1.0, 0)));
    assert_eq!(
        [see(5), see(6), see(6), see(6)],
        [Change::New, Change::Unsure, Change::Again, Change::Same]
    );
}

#[test]
fn a_card_that_left_and_came_back() {
    let mut watcher = Watcher::default();
    let card = |kind| look("Wood Elves", picture(kind, 1.0, 0));
    assert_eq!(watcher.see(card(2)), Change::New);
    assert_eq!(
        watcher.see(Look::default()),
        Change::Unsure,
        "um quadro vazio só não basta"
    );
    assert_eq!(watcher.see(card(2)), Change::Same);
    watcher.see(Look::default());
    assert_eq!(watcher.see(Look::default()), Change::Gone);
    assert_eq!(watcher.see(card(2)), Change::Back);
    assert_eq!(watcher.see(card(2)), Change::Same);
}

#[test]
fn texts_that_look_alike() {
    assert!(
        (alike("abcd", "abcd") - 1.0).abs() < 1e-6
            && alike("abc", "xyz") == 0.0
            && alike("", "a") == 0.0
    );
    assert!(alike("bogwater lumaret", "bogwater lumarer") > 0.9);
    assert_eq!(name_in(["12", "Opt "]), Some("opt".to_owned()));
}

#[test]
fn which_pieces_are_read_again() {
    let patterns = Patterns::new().unwrap_or_else(|error| panic!("{error}"));
    for cut in ["AER·P", "FDN·E", "STX.P", "M19*", "057/18", "0/"] {
        assert!(patterns.cut.is_match(cut), "{cut}");
    }
    for whole in ["AER·PT", "U 0222", "057/184 U", "Ilust. T", "Terese"] {
        assert!(!patterns.cut.is_match(whole), "{whole}");
    }
    // O fim serve se o número não pode ter começado antes dele.
    for end in [
        "of the Coast, Inc. 145/165",
        "t, LLC 86/244",
        "direitos reservados.",
    ] {
        assert!(patterns.end.is_match(end), "{end}");
    }
    for end in ["45/165", "c. 45/165", "3 Coast 89 249", ""] {
        assert!(!patterns.end.is_match(end), "{end}");
    }
}
