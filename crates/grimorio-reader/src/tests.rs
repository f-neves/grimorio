//! Contas conferidas em figuras desenhadas. Nenhuma foto entra no repositório.

use crate::image::{Homography, Image, Point, Quad, Smooth};
use crate::lines::Line;
use crate::lines::Zone;
use crate::read::{
    EdgeSearch, LOW_NAME, NAME, Part, Patterns, beside, is_cut, is_word, names, parted,
    read_at_edge, read_foot, slashed,
};
use crate::session::{Maker, Proxy, asked, hints_proxy, maker_in};
use crate::shape::{area, bounds, contours, hull, perimeter, simplify, smallest_rect};
use crate::watch::piece_in;
use crate::{
    Change, Look, News, Session, Shot, Spot, Step, Teller, View, Watcher, alike, find_card,
    height_of, name_in,
};
use grimorio_core::csv::CardFinish;
use grimorio_core::scan::{
    CardNo, Decision, Limits, ModernFooter, Moment, NameBook, Outcome, Print, PrintKind, PrintLang,
    PrintLook, ProxySign, ScanCard, ScanIndex, ScanMode, TextLine,
};
use grimorio_core::storage::StoreError;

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

/// Dois quadros lisos antes: o seguinte sem contorno já se procura com margem.
fn due() -> EdgeSearch {
    let mut edge = EdgeSearch::default();
    let mut blank = Image::new(1080, 1440, 1);
    blank.data.fill(90);
    for _ in 0..2 {
        let read = read_at_edge(&blank, &mut edge, |_| {
            Ok((Part::default(), Part::default()))
        });
        assert!(!read.unwrap_or_else(|error| panic!("{error}")).spot.found);
    }
    edge
}

#[test]
fn the_edge_is_searched_after_two_misses_and_then_one_in_three() {
    let mut img = Image::new(1080, 1440, 1);
    img.data.fill(40);
    let mut whole = img.clone();
    paint(&mut img, &card(Point::new(560.0, 712.0), 1430.0, 0.0), 210);
    paint(&mut whole, &card(Point::new(560.0, 700.0), 900.0, 0.0), 210);
    // Em que quadros se procurou com margem.
    let searched = |edge: &mut EdgeSearch, frames: &[(&Image, bool)]| {
        let mut at_edge = Vec::new();
        for (at, (img, has_name)) in frames.iter().enumerate() {
            let read = read_at_edge(img, edge, |spot| {
                if spot.at_edge {
                    at_edge.push(at);
                }
                let mut name = Part::default();
                if *has_name {
                    name.lines.push(line_of("Quiet Harbor"));
                }
                Ok((name, Part::default()))
            });
            read.unwrap_or_else(|error| panic!("{error}"));
        }
        at_edge
    };
    let mut edge = EdgeSearch::default();
    assert_eq!(searched(&mut edge, &[(&img, false); 10]), [2, 5, 8]);
    // Com nome, todos. O primeiro sem ele volta a uma em cada três.
    let mut edge = EdgeSearch::default();
    assert_eq!(searched(&mut edge, &[(&img, true); 5]), [2, 3, 4]);
    assert_eq!(searched(&mut edge, &[(&img, false); 5]), [0, 3]);
    // O contorno comum recomeça a conta.
    assert_eq!(searched(&mut edge, &[(&whole, true)]), []);
    assert_eq!(searched(&mut edge, &[(&img, true); 4]), [2, 3]);
}

/// A carta que encosta na borda do quadro só se acha com margem em volta, e só vale se o nome sai.
#[test]
fn a_card_at_the_edge_counts_only_with_its_name() {
    let mut img = Image::new(1080, 1440, 1);
    img.data.fill(40);
    let drawn = card(Point::new(560.0, 712.0), 1430.0, 0.0);
    paint(&mut img, &drawn, 210);
    assert_eq!(find_card(&img), None);
    // O que se tentou ler, e o que ficou.
    let read_in = |img: &Image, has_name: bool, low: bool| {
        let mut tried = Vec::new();
        // Já é a vez dela: dois quadros sem contorno vieram antes.
        let mut edge = due();
        let got = read_at_edge(img, &mut edge, |spot| {
            tried.push((spot.found, spot.at_edge));
            let mut name = Part {
                low,
                ..Part::default()
            };
            if has_name {
                name.lines.push(line_of("Quiet Harbor"));
            }
            Ok((name, Part::default()))
        });
        (tried, got.unwrap_or_else(|error| panic!("{error}")).spot)
    };
    let read = |img: &Image, has_name| read_in(img, has_name, false);
    let (tried, spot) = read(&img, true);
    assert_eq!(tried, [(true, true)]);
    let far = spot.card.iter().zip(drawn).map(|(a, b)| a.distance(b));
    let far = far.fold(0.0, f32::max);
    assert!(far < 12.0, "{:?} e não {drawn:?}", spot.card);
    let (tried, spot) = read(&img, false);
    assert_eq!(tried, [(true, true), (false, false)]);
    assert!(!spot.found && !spot.at_edge);
    // O nome de baixo pode ser o rodapé.
    assert_eq!(read_in(&img, true, true).0, [(true, true), (false, false)]);

    // A que não encosta na borda se lê uma vez, com nome ou sem ele. O quadro liso também.
    let mut img = Image::new(1080, 1440, 1);
    img.data.fill(40);
    paint(&mut img, &card(Point::new(560.0, 700.0), 900.0, 0.0), 210);
    assert_eq!(read(&img, false).0, [(true, false)]);
    img.data.fill(90);
    assert_eq!(read(&img, true).0, [(false, false)]);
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
        hint: None,
        has_text: true,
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

/// Uma caixa de texto: onde começa, o meio da altura, a largura e a altura, em milímetros.
fn text_box(left: f64, y: f64, width: f64, height: f64) -> Line {
    Line {
        quad: Quad::default(),
        ratio: width / height,
        left,
        y,
        width,
        height,
    }
}

#[test]
fn mana_costs_are_not_words() {
    for text in ["2", "O", "OO", "OOOO", "3●", "1G", "", "#书", "{2}"] {
        assert!(!is_word(text), "{text}");
    }
    for text in ["Ooze", "Vida", "树语师"] {
        assert!(is_word(text), "{text}");
    }
}

#[test]
fn a_piece_of_a_name_is_not_a_name() {
    // "Visionário de Llanowar" e "Pontífice do Flagelo", com a moldura no meio de duas cartas.
    for piece in [
        text_box(-0.6, 13.9, 12.4, 2.5),
        text_box(-1.4, 9.9, 6.1, 3.8),
    ] {
        assert!(is_cut(&piece, &piece, NAME, false) && is_cut(&piece, &piece, NAME, true));
    }
    let whole = text_box(1.0, 6.0, 55.9, 3.6);
    // "Dread Return" com o começo coberto.
    let end = text_box(16.6, 9.0, 10.3, 3.5);
    assert!(is_cut(&end, &end, NAME, true));
    // "(...) Forest.)" no texto de regras, e "Pântano" no pé da carta de arte inteira.
    let (rule, low) = (
        text_box(3.4, 70.0, 10.7, 3.0),
        text_box(22.9, 70.0, 30.6, 4.0),
    );
    assert!(is_cut(&rule, &rule, LOW_NAME, true) && !is_cut(&low, &low, LOW_NAME, true));
    assert!(!is_cut(&whole, &whole, NAME, true), "o custo veio junto");
    assert!(is_cut(&whole, &whole, NAME, false));
    let name = text_box(6.6, 9.7, 32.7, 3.7);
    assert!(!is_cut(&name, &name, NAME, false));
}

/// Uma caixa e o que se lê nela, ou nada: esquerda, meio da altura, largura, altura.
type Seen<'a> = (f64, f64, f64, f64, Option<&'a str>);

/// Os nomes que saem destas caixas, e quantas foram lidas.
fn read_boxes(seen: &[Seen], zone: Zone, found: bool) -> (Vec<String>, usize) {
    let boxes: Vec<_> = seen
        .iter()
        .map(|&(left, y, width, height, _)| text_box(left, y, width, height))
        .collect();
    let mut count = 0;
    let out = names(&boxes, zone, found, |line| {
        count += 1;
        let at = boxes.iter().position(|one| one == line);
        let text = at.and_then(|at| seen[at].4);
        Ok(text.map(line_of))
    });
    let out = out.unwrap_or_else(|error| panic!("{error}"));
    (out.whole.into_iter().map(|line| line.text).collect(), count)
}

fn top(seen: &[Seen]) -> Vec<String> {
    read_boxes(seen, NAME, true).0
}

fn line_of(text: &str) -> TextLine {
    TextLine {
        text: text.to_owned(),
        area: [0.1, 0.9, 0.5, 0.92],
        confidence: Some(0.9),
    }
}

const NOTHING: [&str; 0] = [];

#[test]
fn the_words_of_one_name_make_one_name() {
    // "Scavenging Ooze", como a rede achou: a segunda palavra um pouco mais alta.
    let ooze = (21.3, 5.4, 9.2, 3.3, Some("Ooze"));
    let scavenging = (3.4, 6.0, 19.6, 3.5, Some("Scavenging"));
    assert_eq!(top(&[ooze, scavenging]), ["Scavenging Ooze"]);
    // O nome impresso embaixo do outro.
    let name = (6.6, 9.7, 32.7, 3.7, Some("Mercador Cinzento"));
    let below = (6.6, 13.5, 10.0, 2.5, Some("Gray Merchant"));
    assert_eq!(top(&[name, below]), ["Mercador Cinzento", "Gray Merchant"]);
}

#[test]
fn a_box_that_was_not_read_leaves_no_name() {
    let words = [(4.0, "Big"), (11.0, "War"), (19.0, "Hammer")];
    for lost in 0..3 {
        for text in [None, Some("."), Some("O")] {
            let seen: Vec<Seen> = (0..3)
                .map(|at| {
                    let (left, word) = words[at];
                    let width = [7.0, 8.0, 15.0][at];
                    (
                        left,
                        9.0,
                        width,
                        3.5,
                        if at == lost { text } else { Some(word) },
                    )
                })
                .collect();
            assert_eq!(top(&seen), NOTHING, "{lost} {text:?}");
        }
    }
}

#[test]
fn the_mana_cost_is_known_by_its_place() {
    let name = (6.6, 9.7, 20.0, 3.7, Some("War Hammer"));
    for text in [None, Some("2"), Some("OO")] {
        let cost = (50.4, 9.8, 6.3, 3.6, text);
        assert_eq!(top(&[name, cost]), ["War Hammer"], "{text:?}");
        // Encostado no nome comprido, também.
        let long = (6.0, 9.7, 38.0, 3.7, Some("Hapatra, the Desert Fang"));
        let close = (43.0, 9.8, 13.5, 3.6, text);
        assert_eq!(top(&[long, close]), ["Hapatra, the Desert Fang"]);
        // Sem o contorno, o mesmo lugar pode ser de outra carta.
        assert_eq!(read_boxes(&[name, cost], NAME, false).0, NOTHING);
        // Longe da beira direita não é custo.
        let middle = (33.0, 9.8, 6.3, 3.6, text);
        assert_eq!(top(&[name, middle]), NOTHING, "{text:?}");
    }
    let far = [name, (50.4, 9.8, 6.3, 3.6, Some("2"))];
    assert_eq!(read_boxes(&far, NAME, true).1, 1, "o custo longe não se lê");
    // Com o meio coberto, a última palavra fica no lugar do custo.
    let last = (42.5, 9.8, 9.0, 3.6, Some("Fogo"));
    assert_eq!(top(&[name, last]), NOTHING);
    let long = (6.0, 9.7, 36.0, 3.7, Some("Renascimento do Cemitério"));
    let last = (41.5, 9.8, 9.0, 3.6, Some("Terror"));
    assert_eq!(top(&[long, last]), ["Renascimento do Cemitério Terror"]);
}

#[test]
fn a_short_word_is_part_of_the_name() {
    let (faith, grief) = (
        (6.0, 9.0, 10.0, 3.5, Some("Faith")),
        (19.0, 9.0, 10.0, 3.5, Some("Grief")),
    );
    for word in ["&", "O", "a", "e"] {
        let seen = [faith, (16.0, 9.0, 3.2, 3.5, Some(word)), grief];
        assert_eq!(top(&seen), [format!("Faith {word} Grief")]);
    }
}

#[test]
fn a_far_piece_of_the_line_leaves_no_name() {
    let start = (4.0, 9.0, 19.0, 3.5, Some("War Hammer"));
    let far = (24.2, 9.0, 11.8, 3.5, Some("of Doom"));
    let small = (23.0, 9.0, 12.0, 2.3, Some("of Doom"));
    let dust = (25.0, 9.2, 0.8, 0.5, None);
    for more in [far, small, dust] {
        assert_eq!(top(&[start, more]), NOTHING);
        assert_eq!(top(&[more, start]), NOTHING);
    }
    // Entre os 13,5 e os 24 mm, onde a caixa sozinha não começa nome nenhum.
    let short = (4.0, 9.0, 9.0, 3.5, Some("Fog"));
    assert_eq!(top(&[short, (15.0, 9.0, 9.0, 3.5, Some("Bank"))]), NOTHING);
}

#[test]
fn a_name_starts_where_it_was_read() {
    let seen = [
        (4.0, 9.0, 20.0, 3.5, None),
        (24.0, 9.0, 7.0, 3.5, Some("War")),
        (31.0, 9.0, 15.0, 3.5, Some("Hammer")),
    ];
    assert_eq!(top(&seen), NOTHING);
    assert_eq!(top(&seen[1..]), NOTHING);
}

#[test]
fn the_whole_line_counts_at_the_bottom_too() {
    let low = |seen: &[Seen]| read_boxes(seen, LOW_NAME, true).0;
    let name = (22.0, 70.0, 20.0, 3.8, Some("War Hammer"));
    assert_eq!(low(&[name]), ["War Hammer"]);
    assert_eq!(low(&[(8.0, 70.0, 12.0, 3.2, Some("Equip")), name]), NOTHING);
    assert_eq!(low(&[name, (44.0, 70.0, 9.0, 3.2, None)]), NOTHING);
}

#[test]
fn what_is_near_the_name_and_is_not_text_of_it() {
    // Medidas das fotos: a leitura miúda por cima dos ideogramas, os enfeites da moldura, e os
    // rabiscos da arte.
    let kanji = (5.9, 7.7, 23.2, 3.7, Some("斡旋屋一家の潜伏先"));
    let small = [(8.9, 6.4, 4.9, 1.1, None), (13.5, 6.4, 2.6, 0.9, None)];
    assert_eq!(top(&[small[0], small[1], kanji]), ["斡旋屋一家の潜伏先"]);
    let name = (7.8, 4.8, 12.9, 3.5, Some("Stargaze"));
    let frill = [(13.6, 1.1, 4.8, 1.3, None), (49.2, 2.5, 3.0, 1.6, None)];
    let cost = [(49.8, 6.0, 2.9, 2.3, None), (52.0, 6.2, 4.9, 2.9, None)];
    assert_eq!(
        top(&[frill[0], frill[1], name, cost[0], cost[1]]),
        ["Stargaze"]
    );
    let name = (3.6, 5.1, 29.2, 3.9, Some("Talismã Imaculado"));
    let drawn = (4.6, 12.0, 21.8, 5.1, Some("书"));
    assert_eq!(
        top(&[name, (43.5, 10.9, 6.5, 1.4, None), drawn]),
        ["Talismã Imaculado"]
    );
    // O símbolo da terra de arte inteira, e o tipo embaixo do nome.
    let swamp = [
        (16.0, 69.8, 4.9, 1.9, None),
        (25.1, 70.9, 28.4, 5.1, Some("PÂNTANO")),
        (25.4, 74.8, 23.9, 2.5, Some("TERRENO BÁSICO")),
        (16.2, 76.2, 4.8, 2.5, None),
    ];
    assert_eq!(read_boxes(&swamp, LOW_NAME, true).0, ["PÂNTANO"]);
}

#[test]
fn the_hint_is_the_widest_piece() {
    // Sem o contorno, com o enfeite da moldura em cima e o custo ao lado.
    let seen = [
        text_box(12.6, 2.9, 5.1, 2.5),
        text_box(32.2, 1.9, 5.9, 1.9),
        text_box(12.4, 6.8, 19.4, 3.6),
        // Chega à beira da faixa.
        text_box(50.0, 6.8, 6.9, 3.6),
    ];
    let got = names(&seen, NAME, false, |line| {
        Ok(Some(line_of(if line.width > 9.0 {
            "Shared Roots"
        } else {
            "000"
        })))
    });
    let got = got.unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(
        (got.whole.len(), got.hint.as_deref()),
        (0, Some("Shared Roots"))
    );
}

#[test]
fn a_piece_of_a_name_shows_that_the_card_changed() {
    let mut watcher = Watcher::default();
    let mut see = |name: &str, hint: &str, kind| {
        let hint = piece_in(hint);
        watcher.see(Look {
            hint,
            ..look(name, picture(kind, 1.0, 0))
        })
    };
    assert_eq!(see("Scavenging Ooze", "", 1), Change::New);
    assert_eq!(see("", "Ooze", 2), Change::Unsure, "pode ser a mesma");
    // A mesma arte, para a conta, e outro nome: o rodapé dela não soma na de antes.
    assert_eq!(see("", "Talismã", 1), Change::Unsure);
    assert_eq!(see("", "Ooze", 1), Change::Same);
    assert_eq!(see("", "Talismã", 2), Change::New);
}

#[test]
fn an_ornament_does_not_take_the_place_of_the_name() {
    let seen = [
        (0.0, 3.0, 5.0, 2.5, Some("~")),
        (0.0, 5.5, 5.0, 2.0, Some("~")),
        (4.0, 9.0, 20.0, 3.5, Some("War Hammer")),
    ];
    assert_eq!(top(&seen), ["War Hammer"]);
}

/// Cartas inventadas: a 1 e a 2, que também se chama "Porto Calmo" e tem duas edições.
struct Fake {
    names: NameBook,
    prints: Vec<Print>,
}

impl ScanIndex for Fake {
    fn names(&self) -> &NameBook {
        &self.names
    }
    fn has_set(&self, set: &str) -> bool {
        self.prints.iter().any(|print| print.printed_set == set)
    }
    fn at(&self, set: &str, number: &str) -> Result<Vec<Print>, StoreError> {
        let is_it = |print: &&Print| print.printed_set == set && print.printed_number == number;
        Ok(self.prints.iter().filter(is_it).cloned().collect())
    }
    fn printings(&self, card: CardNo) -> Result<Vec<Print>, StoreError> {
        let all = self.prints.iter().filter(|print| print.card == card);
        Ok(all.cloned().collect())
    }
    fn prints(&self, pairs: &[(String, String)]) -> Result<Vec<Option<Print>>, StoreError> {
        let find = |(set, number): &(String, String)| {
            let mut all = self.prints.iter();
            all.find(|print| print.set == *set && print.number == *number)
        };
        Ok(pairs.iter().map(|pair| find(pair).cloned()).collect())
    }
    fn updated_at(&self) -> &'static str {
        "2026-01-01T10:00:00+00:00"
    }
}

fn fake() -> Fake {
    let print = |card: u32, name: &str, set: &str, number: &str| Print {
        card: CardNo(card),
        oracle_id: format!("oracle-{card}"),
        name: name.to_owned(),
        set: set.to_owned(),
        number: number.to_owned(),
        set_name: set.to_uppercase(),
        released_at: "2024-01-01".to_owned(),
        kind: PrintKind::Regular,
        printed_set: set.to_owned(),
        printed_number: number.to_owned(),
        printed_total: None,
        modern_footer: ModernFooter::Yes,
        has_token: false,
        has_named_token: false,
        titles: Vec::new(),
        has_english_pt: false,
        langs: vec![PrintLang {
            lang: "en".to_owned(),
            id: Some(format!("{set}-{number}")),
            finishes: vec![CardFinish::Nonfoil],
        }],
        finishes: vec![CardFinish::Nonfoil],
        look: PrintLook::default(),
    };
    let old = Print {
        released_at: "2005-07-29".to_owned(),
        printed_total: Some(350),
        ..print(3, "War Hammer", "9xd", "283")
    };
    Fake {
        names: NameBook::new([
            ("Lantern Keeper", CardNo(1), "en"),
            ("Quiet Harbor", CardNo(2), "en"),
            ("Porto Calmo", CardNo(2), "pt"),
            ("War Hammer", CardNo(3), "en"),
            ("Amber Colossus", CardNo(4), "en"),
        ]),
        prints: vec![
            print(1, "Lantern Keeper", "soa", "71"),
            print(1, "Lantern Keeper", "neo", "50"),
            print(2, "Quiet Harbor", "soa", "72"),
            print(2, "Quiet Harbor", "neo", "123"),
            print(3, "War Hammer", "neo", "50"),
            print(4, "Amber Colossus", "neo", "200"),
            old.clone(),
            Print {
                number: "283★".to_owned(),
                finishes: vec![CardFinish::Foil],
                ..old
            },
        ],
    }
}

/// O que entrou, se algo entrou.
fn entry(outcome: &Outcome) -> Option<String> {
    match outcome {
        Outcome::EnterCard(card) => Some(card.name.clone()),
        Outcome::Enter(print) => Some(format!("{} {}", print.set, print.number)),
        Outcome::AskFinish { prints } => Some(format!("só o acabamento de {}", prints[0].number)),
        _ => None,
    }
}

/// Passa os quadros, todos com a mesma arte: o nome e o rodapé, ou nada na câmera. Devolve a
/// mudança, o que entrou no modo do nome e o que entrou no da edição.
fn play(frames: &[Option<(&str, &str)>]) -> Vec<(Change, Option<String>, Option<String>)> {
    let index = fake();
    let limits = [ScanMode::Name, ScanMode::Printing].map(|mode| Limits {
        mode,
        set: None,
        finish: None,
        patience_ms: 1_500,
    });
    let mut sessions = [(); 2].map(|()| Session::default());
    let mut out = Vec::new();
    for (at_ms, frame) in (0..).step_by(100).zip(frames) {
        let lines = |text: &str| -> Vec<TextLine> {
            let all = text
                .lines()
                .filter(|line| !line.is_empty())
                .zip([0.93, 0.96]);
            all.map(|(text, top)| TextLine {
                area: [0.05, top, 0.4, top + 0.02],
                ..line_of(text)
            })
            .collect()
        };
        let shot = frame.map_or_else(Shot::default, |(name, foot)| Shot {
            at_ms: 0,
            found: true,
            height: 850.0,
            name: lines(name),
            foot: lines(foot),
            view: picture(4, 1.0, 0),
            ..Shot::default()
        });
        let mut entered = [None, None];
        let mut change = Change::Gone;
        for ((session, limits), entered) in sessions.iter_mut().zip(&limits).zip(&mut entered) {
            let shot = Shot {
                at_ms,
                ..shot.clone()
            };
            let step = session.push(shot, &index, limits, "2026-12-27");
            let step = step.unwrap_or_else(|error| panic!("{error}"));
            change = step.change;
            *entered = step.decision.as_ref().and_then(|own| entry(&own.outcome));
        }
        let [name, print] = entered;
        out.push((change, name, print));
    }
    out
}

#[test]
fn a_card_that_came_back_forgets_the_last_one() {
    let foot = "R 0072\nSOA EN";
    let steps = play(&[
        Some(("Quiet", foot)),
        None,
        None,
        Some(("", "")),
        Some(("Quiet Harbor", foot)),
    ]);
    assert_eq!(steps[3].0, Change::Back);
    let mut watcher = Watcher::default();
    let mut see = |name: &str| watcher.see(look(name, picture(4, 1.0, 0)));
    assert_eq!(see("Lantern Keeper"), Change::New);
    watcher.see(Look::default());
    watcher.see(Look::default());
    let mut see = |name: &str| watcher.see(look(name, picture(4, 1.0, 0)));
    // Voltou sem nome legível: o nome da que saiu não serve para estranhar o desta.
    assert_eq!([see(""), see("Quiet Harbor")], [Change::Back, Change::Same]);
}

#[test]
fn a_card_from_before_opens_in_the_second_frame() {
    let mut watcher = Watcher::default();
    let mut see = |name: &str, kind| {
        let change = watcher.see(look(name, picture(kind, 1.0, 0)));
        (change, watcher.unbroken_from())
    };
    assert_eq!(see("Lantern Keeper", 1), (Change::New, 1));
    assert_eq!(see("Quiet Harbor", 2), (Change::New, 1));
    // As duas à vista: o nome vai e volta, e não abre nada.
    assert_eq!(see("Lantern Keeper", 1), (Change::Unsure, 1));
    assert_eq!(see("Quiet Harbor", 2), (Change::Same, 1));
    assert_eq!(see("Lantern Keeper", 1), (Change::Unsure, 1));
    assert_eq!(see("Lantern Keeper", 1), (Change::New, 1));
    // Um quadro sem nome no meio não apaga o primeiro.
    assert_eq!(see("Quiet Harbor", 2), (Change::Unsure, 1));
    assert_eq!(see("", 2), (Change::Unsure, 1));
    assert_eq!(see("Quiet Harbor", 2), (Change::New, 1));
}

#[test]
fn the_unbroken_run_starts_again_when_the_camera_is_empty() {
    let mut watcher = Watcher::default();
    // O nome que reaparece aos poucos, e o que se confunde com outro, não mudam nada.
    let names = [
        ("Lantern Keeper", 1),
        ("Lantern Seeker", 2),
        ("Lant", 3),
        ("Lantern", 3),
    ];
    for (name, kind) in names {
        for _ in 0..3 {
            watcher.see(look(name, picture(kind, 1.0, 0)));
            assert_eq!(watcher.unbroken_from(), 1);
        }
    }
    watcher.see(Look::default());
    assert_eq!(watcher.see(Look::default()), Change::Gone);
    watcher.see(look("Lantern Keeper", picture(1, 1.0, 0)));
    let from = watcher.unbroken_from();
    assert!(from > 1);
    watcher.see(look("Quiet Harbor", picture(2, 1.0, 0)));
    assert_eq!(watcher.unbroken_from(), from);
}

#[test]
fn an_empty_camera_forgets_the_cards_before() {
    let mut watcher = Watcher::default();
    let mut see = |name: &str, kind| watcher.see(look(name, picture(kind, 1.0, 0)));
    assert_eq!(see("Lantern Keeper", 1), Change::New);
    assert_eq!(see("Quiet Harbor", 2), Change::New);
    watcher.see(Look::default());
    watcher.see(Look::default());
    let change = watcher.see(look("Lantern Keeper", picture(1, 1.0, 0)));
    assert_eq!((change, watcher.unbroken_from()), (Change::New, 3));
}

#[test]
fn without_the_art_the_doubt_stays() {
    let mut watcher = Watcher::default();
    let mut see = |name: &str| watcher.see(look(name, None));
    assert_eq!(see("Quiet"), Change::New);
    assert_eq!(see("Quiet Harbor"), Change::Unsure);
    assert_eq!(see("Quiet Harbor"), Change::New);
}

#[test]
fn a_piece_at_the_place_of_the_cost_is_read() {
    let name = (4.0, 9.0, 39.0, 3.5, Some("Lantern Keeper"));
    for text in ["’s Dawn", "'s", "of"] {
        assert_eq!(
            top(&[name, (45.2, 9.0, 8.8, 3.5, Some(text))]),
            NOTHING,
            "{text}"
        );
    }
    // Encostado: a palavra se junta, e o pedaço curto demais para se saber não dá nome.
    let close = |text| top(&[name, (43.2, 9.0, 8.8, 3.5, Some(text))]);
    assert_eq!(close("’s Dawn"), ["Lantern Keeper ’s Dawn"]);
    assert_eq!(close("of"), NOTHING);
    for text in ["1", "2O", "OO", "R", "书"] {
        assert_eq!(
            top(&[name, (45.2, 9.0, 8.8, 3.5, Some(text))]),
            ["Lantern Keeper"]
        );
    }
}

#[test]
fn a_word_inside_the_name_is_not_small_print() {
    let name = (4.0, 9.0, 30.0, 3.5, Some("War Hammer"));
    assert_eq!(top(&[name, (11.0, 9.1, 8.0, 3.5, Some("Great"))]), NOTHING);
    let words = [
        (4.0, 9.0, 8.0, 3.5, Some("War")),
        (12.0, 9.0, 4.0, 3.5, Some("//")),
        (16.0, 9.0, 15.0, 3.5, Some("Hammer")),
    ];
    assert_eq!(
        top(&words),
        ["War // Hammer"],
        "as regras dizem se o nome o tem"
    );
}

#[test]
fn a_word_at_the_place_of_the_symbol_leaves_no_name() {
    let low = |height, text| {
        let seen = [
            (16.0, 70.0, 5.0, height, text),
            (25.0, 70.0, 10.0, 3.8, Some("Wing")),
        ];
        read_boxes(&seen, LOW_NAME, true).0
    };
    assert_eq!(low(2.0, Some("Ember")), NOTHING);
    assert_eq!(low(3.2, None), NOTHING, "alta demais para o símbolo");
    assert_eq!(low(2.0, None), ["Wing"]);
}

#[test]
fn a_loose_letter_at_the_end_leaves_no_name() {
    let name = (4.0, 9.0, 20.0, 3.5, Some("War Hammer"));
    assert_eq!(top(&[name, (24.0, 9.0, 3.2, 3.5, Some("O"))]), NOTHING);
}

/// Uma carta depois da outra.
fn watch(frames: &[(&str, u32)], art: impl Fn(u32) -> Option<View>) -> Vec<Change> {
    let mut watcher = Watcher::default();
    let mut see = |&(name, kind): &(&str, u32)| watcher.see(look(name, art(kind)));
    frames.iter().map(&mut see).collect()
}

#[test]
fn a_reading_without_a_name_is_not_one_of_the_last() {
    let steps = watch(
        &[
            ("Lantern Keeper", 1),
            ("", 2),
            ("", 2),
            ("", 2),
            ("Quiet Harbor", 3),
            ("Lantern Keeper", 1),
            ("Lantern Keeper", 1),
        ],
        |kind| picture(kind, 1.0, 0),
    );
    assert_eq!(
        steps[3..],
        [Change::New, Change::New, Change::Unsure, Change::New]
    );
}

#[test]
fn a_piece_of_a_name_is_not_an_empty_camera() {
    let mut watcher = Watcher::default();
    let piece = || Look {
        hint: Some("quiet".to_owned()),
        ..Look::default()
    };
    watcher.see(look("Lantern Keeper", picture(1, 1.0, 0)));
    watcher.see(look("Quiet Harbor", picture(2, 1.0, 0)));
    assert_eq!(
        [watcher.see(piece()), watcher.see(piece())],
        [Change::Unsure; 2]
    );
    watcher.see(look("Lantern Keeper", picture(1, 1.0, 0)));
    let change = watcher.see(look("Lantern Keeper", picture(1, 1.0, 0)));
    assert_eq!((change, watcher.unbroken_from()), (Change::New, 1));
}

#[test]
fn an_empty_camera_forgets_the_other_name() {
    let mut watcher = Watcher::default();
    watcher.see(look("Lantern Keeper", None));
    assert_eq!(watcher.see(look("War Hammer", None)), Change::Unsure);
    watcher.see(Look::default());
    assert_eq!(watcher.see(look("War Hammer", None)), Change::Unsure);
}

#[test]
fn a_card_is_not_left_waiting() {
    let mut watcher = Watcher::default();
    let mut see = |name: &str, hint: &str| {
        watcher.see(Look {
            hint: piece_in(hint),
            ..look(name, None)
        })
    };
    see("Lantern Keeper", "");
    let changes: Vec<_> = (0..4)
        .flat_map(|_| [see("Quiet Harbor", ""), see("", "Quiet")])
        .collect();
    assert_eq!(changes[..4], [Change::Unsure; 4]);
    assert_eq!(
        changes[4..],
        [Change::New, Change::Unsure, Change::Same, Change::Unsure]
    );
}

#[test]
fn two_letters_that_do_not_fit_take_the_vote() {
    let mut see = {
        let mut watcher = Watcher::default();
        watcher.see(look("Lantern Keeper", picture(4, 1.0, 0)));
        move |hint: &str| {
            watcher.see(Look {
                hint: piece_in(hint),
                ..look("", picture(4, 1.0, 0))
            })
        }
    };
    assert_eq!(
        [see("Qu"), see("La"), see("~")],
        [Change::Unsure, Change::Same, Change::Same]
    );
}

#[test]
fn a_footer_before_the_name_stays_in_the_sum() {
    let mut watcher = Watcher::default();
    let mut see = |name: &str| watcher.see(look(name, None));
    assert_eq!([see(""), see("Quiet Harbor")], [Change::New, Change::Same]);
}

/// Um quadro sem imagem, com o nome e o rodapé escritos, uma linha em cada.
fn shot(name: &str, foot: &str) -> Shot {
    let lines = |text: &str| -> Vec<TextLine> {
        let all = text.lines().filter(|line| !line.is_empty());
        all.map(line_of).collect()
    };
    Shot {
        found: true,
        height: 850.0,
        name: lines(name),
        foot: lines(foot),
        ..Shot::default()
    }
}

/// Passa os quadros, um a cada 100 ms, no modo da edição.
fn steps_of(session: &mut Session, shots: &[Shot]) -> Vec<Step> {
    steps_in(&fake(), session, shots)
}

fn steps_in(index: &Fake, session: &mut Session, shots: &[Shot]) -> Vec<Step> {
    let limits = printing();
    let mut push = |(at_ms, shot): (u64, &Shot)| {
        let shot = Shot {
            at_ms,
            ..shot.clone()
        };
        let step = session.push(shot, index, &limits, "2026-01-02");
        step.unwrap_or_else(|error| panic!("{error}"))
    };
    (0..).step_by(100).zip(shots).map(&mut push).collect()
}

fn printing() -> Limits {
    Limits {
        mode: ScanMode::Printing,
        set: None,
        finish: None,
        patience_ms: 2_000,
    }
}

/// O que entrou em cada quadro.
fn entries(shots: &[Shot]) -> Vec<Option<String>> {
    let steps = steps_of(&mut Session::default(), shots);
    let own = |step: Step| step.decision.and_then(|own| entry(&own.outcome));
    steps.into_iter().map(own).collect()
}

const SOA: &str = "R 0072\nSOA EN";
const NEO: &str = "R 0123\nNEO EN";
const BOTH: &str = "R 0050\nNEO EN";

#[test]
fn a_frame_in_doubt_still_denies() {
    let harbor = |foot| shot("Quiet Harbor", foot);
    assert_eq!(
        entries(&[harbor(SOA), harbor(SOA)])[1].as_deref(),
        Some("soa 72")
    );
    // O do meio não tem nome nem arte: não se sabe de quem é, mas leu outra edição da carta.
    assert_eq!(
        entries(&[harbor(SOA), shot("", NEO), harbor(SOA)]),
        [None, None, None]
    );
    // O mesmo se é a leitura seguinte que abre: o que ficou no meio vale para ela.
    let keeper = shot("Lantern Keeper", "");
    let frames = [keeper, harbor(NEO), harbor(SOA), harbor(SOA), harbor(SOA)];
    assert_eq!(entries(&frames), [const { None }; 5]);
}

#[test]
fn two_names_on_the_same_footer_ask() {
    let hammer = || shot("War Hammer", BOTH);
    let alone = entries(&[hammer(), hammer()]);
    assert_eq!(alone[1].as_deref(), Some("neo 50"));
    let frames = [
        shot("Lantern Keeper", BOTH),
        hammer(),
        hammer(),
        hammer(),
        hammer(),
    ];
    assert_eq!(entries(&frames), [const { None }; 5]);
    // Com outro rodapé, o nome da carta de antes não pesa.
    let frames = [
        shot("Lantern Keeper", "U 0071\nSOA EN"),
        hammer(),
        hammer(),
        hammer(),
    ];
    assert_eq!(entries(&frames)[3].as_deref(), Some("neo 50"));
}

#[test]
fn the_same_number_written_another_way_is_the_same_footer() {
    let keeper = shot("Lantern Keeper", BOTH);
    for foot in ["050\nNEO EN", "050/302 R\nNEO EN", "R 50 / 302\nNEO EN"] {
        let hammer = || shot("War Hammer", foot);
        let mut frames = vec![keeper.clone()];
        frames.extend([(); 4].map(|()| hammer()));
        assert_eq!(entries(&frames), [const { None }; 5], "{foot}");
    }
    // O total e o ano não são o número da carta.
    let keeper = shot("Lantern Keeper", "050/302 R\nNEO EN\n™ & © 2024");
    let harbor = || shot("Quiet Harbor", "123/302 R\nNEO EN\n™ & © 2024");
    let frames = [keeper, harbor(), harbor(), harbor(), harbor()];
    assert_eq!(entries(&frames)[4].as_deref(), Some("neo 123"));
}

#[test]
fn a_name_read_in_doubt_denies_the_same_footer() {
    let hammer = || shot("War Hammer", BOTH);
    let doubt = |foot| {
        let harbor = shot("Quiet Harbor", "");
        let keeper = shot("Lantern Keeper", foot);
        [harbor, keeper, hammer(), hammer(), hammer(), hammer()]
    };
    let steps = steps_of(&mut Session::default(), &doubt(BOTH));
    let changes: Vec<_> = steps.iter().map(|step| step.change).collect();
    assert_eq!(
        changes[..4],
        [Change::New, Change::Unsure, Change::Unsure, Change::New]
    );
    assert_eq!(entries(&doubt(BOTH)), [const { None }; 6]);
    // Com outro rodapé, é a carta que saiu: não pesa.
    let entered = entries(&doubt("U 0071\nSOA EN"));
    assert_eq!(entered[5].as_deref(), Some("neo 50"));
}

/// O rodapé do quadro, com as linhas dadas de baixo para cima: o meio, a altura e o texto.
fn foot_of(boxes: &[(f64, f64, &str)], long: f32) -> Part {
    let boxes: Vec<_> = boxes
        .iter()
        .map(|&(y, height, text)| (4.0, y, height, text))
        .collect();
    foot_at(&boxes, long, true)
}

/// O mesmo, com o começo de cada linha antes do meio, e com o contorno achado ou não.
fn foot_at(boxes: &[(f64, f64, f64, &str)], long: f32, found: bool) -> Part {
    let lines: Vec<Line> = boxes
        .iter()
        .map(|&(left, y, height, _)| text_box(left, y, 8.0, height))
        .collect();
    let card = [
        (0.0, 0.0),
        (63.0, 0.0),
        (63.0, 63.0 * long),
        (0.0, 63.0 * long),
    ];
    let spot = Spot {
        card: card.map(|(x, y)| Point::new(x, y)),
        found,
        ..Spot::default()
    };
    let find = Patterns::new().unwrap_or_else(|error| panic!("{error}"));
    let mut out = Part::default();
    let read = |line: &Line| {
        let own = boxes.iter().find(|(_, y, ..)| (y - line.y).abs() < 0.01);
        Ok(own.map(|(.., text)| (line_of(text), Vec::new())))
    };
    read_foot(&mut out, &lines, &spot, &find, read).unwrap_or_else(|error| panic!("{error}"));
    out
}

#[test]
fn the_reader_sees_two_footers() {
    let texts = |lines: &[TextLine]| -> Vec<String> {
        lines.iter().map(|line| line.text.clone()).collect()
    };
    let (code, number) = ((85.0, 1.4, "NEO EN"), (83.0, 1.4, "R 0123"));
    let one = foot_of(&[code, number], 1.4);
    assert!(!one.has_two);
    assert_eq!(texts(&one.lines), ["NEO EN", "R 0123"]);
    // A carta de trás aparece por baixo, com o rodapé inteiro ou com uma linha só.
    let behind = [(91.0, 1.4, "SOA EN"), (89.0, 1.4, "R 0072")];
    let two = foot_of(&[behind[0], behind[1], code, number], 1.4);
    assert!(two.has_two);
    assert_eq!(texts(&two.other), ["NEO EN", "R 0123"]);
    let half = foot_of(&[(87.0, 1.4, "SOA EN"), code, number], 1.4);
    assert!(half.has_two);
    // O contorno que abraça as duas basta.
    assert!(foot_of(&[code, number], 1.6).has_two);
}

#[test]
fn the_card_is_not_another_one() {
    let texts = |lines: &[TextLine]| -> Vec<String> {
        lines.iter().map(|line| line.text.clone()).collect()
    };
    let (code, number) = ((4.0, 85.0, 1.8, "MOM*PT"), (4.0, 83.0, 1.8, "C 0177"));
    // O ano da linha legal, na altura do código, não toma o lugar do número.
    let year = (34.0, 84.5, 1.8, "&0202");
    for boxes in [
        [code, year, number],
        [(34.0, 85.5, 1.8, "TM&202"), code, number],
    ] {
        let one = foot_at(&boxes, 1.4, true);
        assert!(!one.has_two, "{:?}", one.other);
        assert_eq!(texts(&one.lines), ["MOM*PT", "C 0177"]);
    }
    // Noutra altura é a de outra carta, por cima ou por baixo.
    for y in [79.0, 89.0] {
        let mut boxes = [code, number, (34.0, y, 1.8, "TM&202")];
        boxes.sort_by(|a, b| b.1.total_cmp(&a.1));
        assert!(foot_at(&boxes, 1.4, true).has_two, "{y}");
    }
    // E também se a desta carta é a linha comprida das antigas.
    let old: (f64, f64, f64, &str) = (14.0, 84.0, 1.8, "1996 Wizards 12/350");
    for (y, has_two) in [(84.5, false), (79.0, true), (89.0, true)] {
        let mut boxes = [old, (34.0, y, 1.8, "TM&202")];
        boxes.sort_by(|a, b| b.1.total_cmp(&a.1));
        assert_eq!(foot_at(&boxes, 1.4, true).has_two, has_two, "{y}");
    }
    // Quatro algarismos à direita, sem o sinal, continuam a ser número.
    let bare = (34.0, 84.5, 1.8, "0202");
    assert!(foot_at(&[code, bare, number], 1.4, true).has_two);
    // A ponta do texto de regras, cortada na beira de cima da faixa.
    let tip = |height| (8.0, 74.0 + height / 2.0, height, "053");
    assert!(!foot_at(&[code, number, tip(0.7)], 1.4, true).has_two);
    assert!(foot_at(&[code, number, tip(0.7)], 1.4, false).has_two);
    assert!(foot_at(&[code, number, tip(1.8)], 1.4, true).has_two);
    assert!(foot_at(&[code, number, (8.0, 78.0, 1.0, "0053")], 1.4, true).has_two);
}

#[test]
fn the_space_the_net_did_not_write() {
    let find = Patterns::new().unwrap_or_else(|error| panic!("{error}"));
    // O passo de cada sinal até o seguinte, como sai nas fotos.
    let read = |text: &str, steps: &[u8]| {
        let mut at = 0.0;
        let place = |(sign, step): (char, &u8)| {
            at += f64::from(*step) / 100.0;
            (sign.to_string(), at)
        };
        parted(
            &text.chars().zip(steps).map(place).collect::<Vec<_>>(),
            &find,
        )
    };
    assert_eq!(read("JMPEN", &[1, 3, 3, 8, 3]), "JMP EN");
    assert_eq!(read("M3C*ENIo", &[1, 3, 4, 4, 4, 4, 11, 2]), "M3C*EN Io");
    assert_eq!(read("PIPENAN", &[1, 3, 3, 9, 3, 12, 3]), "PIP EN AN");
    // Nome de gente: as letras têm todas a mesma distância.
    assert_eq!(read("ALLENM", &[1, 3, 3, 3, 2, 5]), "ALLENM");
    assert_eq!(read("LORENZO", &[1, 4, 3, 3, 3, 3, 3]), "LORENZO");
    // No limite exato, com posições que a vírgula não guarda exatas.
    assert_eq!(read("HOBEN", &[7, 7, 7, 14, 7]), "HOB EN");
    // O que já veio separado, e o que não é a linha do código, não mudam.
    assert_eq!(read("SOA EN X", &[1, 3, 3, 4, 4, 3, 4, 8]), "SOA EN X");
    assert_eq!(read("SOA•EN", &[1, 3, 3, 4, 4, 3]), "SOA•EN");
    assert_eq!(read("U 0071", &[1, 5, 5, 3, 3, 3]), "U 0071");
    assert_eq!(read("", &[]), "");
}

#[test]
fn the_slash_the_net_did_not_write() {
    // Cada passo é a distância até o sinal de antes.
    let read = |text: &str, steps: &[u8]| {
        let mut at = 0.0;
        let place = |(sign, step): (char, &u8)| {
            at += f64::from(*step) / 100.0;
            (sign.to_string(), at)
        };
        slashed(&text.chars().zip(steps).map(place).collect::<Vec<_>>())
    };
    assert_eq!(read("t82249", &[1, 4, 16, 27, 16, 16]), "t 82/249");
    assert_eq!(read("82249", &[1, 16, 27, 16, 17]), " 82/249");
    // O mesmo texto com o vão noutro lugar é outra fração. Nada vem do que existe no índice.
    assert_eq!(read("82249", &[1, 27, 16, 16, 16]), "82249");
    assert_eq!(read("82249", &[1, 16, 16, 27, 16]), " 822/49");
    // O 1 é estreito. Antes, depois e longe da barra.
    assert_eq!(read("111158", &[1, 17, 16, 26, 16, 17]), " 111/158");
    assert_eq!(read("81249", &[1, 13, 24, 16, 16]), " 81/249");
    assert_eq!(read("82149", &[1, 16, 24, 13, 16]), " 82/149");
    assert_eq!(read("19249", &[1, 13, 25, 16, 16]), " 19/249");
    // Dois vãos parecidos, ou nenhum.
    assert_eq!(read("87143", &[1, 22, 26, 22, 21]), "87143");
    assert_eq!(read("82249", &[1, 21, 22, 21, 16]), "82249");
    assert_eq!(read("145165", &[1, 24, 16, 16, 24, 16]), "145165");
    // Poucos algarismos, muitos, ou outra coisa no fim.
    assert_eq!(read("271", &[1, 27, 16]), "271");
    assert_eq!(read("1993249", &[1, 16, 16, 16, 27, 16, 16]), "1993249");
    assert_eq!(read("82249t", &[1, 16, 27, 16, 16, 16]), "82249t");
    assert_eq!(read("82 249", &[1, 16, 9, 18, 16, 16]), " 82/249");
    assert_eq!(read("", &[]), "");
}

/// A linha comprida das antigas: o que sai dela, e o que sai do pedaço do número.
fn old_line(whole: &str, again: &str, left: f64) -> (String, u32) {
    let find = Patterns::new().unwrap_or_else(|error| panic!("{error}"));
    let line = text_box(left, 84.0, 40.0, 1.8);
    let spot = Spot {
        card: [(0.0, 0.0), (63.0, 0.0), (63.0, 88.0), (0.0, 88.0)].map(|(x, y)| Point::new(x, y)),
        found: true,
        ..Spot::default()
    };
    let mut out = Part::default();
    let read = |part: &Line| {
        // A segunda leitura é a única alargada.
        let is_wider = part.ratio / part.width > 1.2 * line.ratio / line.width;
        let is_start = part.width < 15.0 && !is_wider;
        let text = match (is_wider, is_start) {
            (true, _) => again,
            (_, true) => "1993",
            _ => whole,
        };
        if is_wider {
            // O número acaba a três quartos do que se leu.
            assert!(part.left > left + 10.0 && part.left + part.width < left + 40.0);
        }
        Ok(Some((line_of(text), vec![("9".to_owned(), 0.75)])))
    };
    read_foot(&mut out, &[line], &spot, &find, read).unwrap_or_else(|error| panic!("{error}"));
    (out.lines[0].text.clone(), out.cuts)
}

#[test]
fn the_old_number_is_read_again() {
    let text = |whole, again| old_line(whole, again, 12.0).0;
    // Faltou a barra, ou um algarismo.
    assert_eq!(
        text("1993 Coast 82249", "Coast 82/249"),
        "1993 Coast 82/249"
    );
    assert_eq!(text("1993 Cone83350", "ne.283/350"), "1993 ne.283/350");
    // As duas não concordam: o quadro não prova número nenhum.
    assert_eq!(
        text("1993 Coas 11 8024", "Coast 86/244"),
        "1993 Coas 11 8024"
    );
    assert_eq!(
        text("1993 Coast 104274", "Coast 164/274"),
        "1993 Coast 104274"
    );
    // A segunda também não deu a fração.
    assert_eq!(text("1993 Coast 82249", "Coast 82 249"), "1993 Coast 82249");
    // A primeira não viu o bastante para confirmar a segunda.
    assert_eq!(text("1993 Coast", "Coast 2/71"), "1993 Coast");
    assert_eq!(
        text("1993 Coast LLC 112", "Coast 86/2"),
        "1993 Coast LLC 112"
    );
    // Com a fração na primeira, não se lê de novo. Nem na linha legal das cartas de hoje.
    let cuts = |whole, left| old_line(whole, "Coast 82/249", left).1;
    assert_eq!(
        cuts("1993 Coast 82/249", 12.0) + 1,
        cuts("1993 Coast 82249", 12.0)
    );
    assert_eq!(cuts("1993 Coast", 12.0), cuts("1993 Coast 82/249", 12.0));
    assert_eq!(
        cuts("1993 Coast 82249", 28.0) + 1,
        cuts("1993 Coast 82249", 12.0)
    );
}

#[test]
fn another_footer_in_sight_proves_nothing() {
    let two = Shot {
        other_foot: shot("", NEO).foot,
        has_two: true,
        ..shot("Quiet Harbor", SOA)
    };
    assert_eq!(
        entries(&[two.clone(), two.clone(), two]),
        [const { None }; 3]
    );
    // O contorno comprido demais, sem o segundo rodapé lido, também não prova.
    let long = Shot {
        has_two: true,
        ..shot("Quiet Harbor", SOA)
    };
    assert_eq!(
        entries(&[long.clone(), long.clone(), long]),
        [const { None }; 3]
    );
}

#[test]
fn a_small_card_never_enters_alone() {
    let big = |foot: &str| shot("Quiet Harbor", foot);
    let small = |foot: &str| Shot {
        height: 590.0,
        ..big(foot)
    };
    let lost = |foot: &str| Shot {
        found: false,
        ..big(foot)
    };
    let kinds: [&dyn Fn(&str) -> Shot; 2] = [&small, &lost];
    for weak in kinds {
        // Trinta quadros passam do prazo. Sai a pergunta, com a impressão lida na frente.
        let steps = steps_of(&mut Session::default(), &vec![weak(SOA); 30]);
        let ends: Vec<_> = steps
            .iter()
            .filter_map(|step| step.decision.as_ref())
            .collect();
        assert!(ends.iter().all(|own| entry(&own.outcome).is_none()));
        assert!(!ends[2].is_final);
        // Depois do prazo a pergunta já saiu, e o que vem a seguir precisa da prova inteira.
        let last = ends.iter().find(|own| own.is_final);
        let last = last.unwrap_or_else(|| panic!("sem resposta"));
        assert!(ends.last().is_some_and(|own| !own.is_final));
        let Outcome::AskPrint { prints, .. } = &last.outcome else {
            panic!("{:?}", last.outcome);
        };
        assert_eq!((&*prints[0].set, &*prints[0].number), ("soa", "72"));
        assert!(prints.len() > 1);
        // Um fraco não conta como o segundo, nem impede dois bons.
        assert_eq!(entries(&[weak(SOA), big(SOA)]), [const { None }; 2]);
        let enough = entries(&[weak(SOA), big(SOA), big(SOA)]);
        assert_eq!(enough[2].as_deref(), Some("soa 72"));
        // Mas desmente.
        assert_eq!(
            entries(&[weak(NEO), big(SOA), big(SOA)]),
            [const { None }; 3]
        );
    }
    let steps = steps_of(&mut Session::default(), &[small(SOA), big(SOA), lost(SOA)]);
    let notes: Vec<_> = steps.iter().map(|step| step.small).collect();
    assert_eq!(notes, [true, false, false]);
}

/// Entre 600 e 650 pontos: três quadros que digam o mesmo, cada um sozinho.
#[test]
fn a_card_a_bit_small_needs_three_frames_that_agree() {
    let big = |foot: &str| shot("Quiet Harbor", foot);
    let near = |foot: &str| Shot {
        height: 620.0,
        ..big(foot)
    };
    let last = |shots: &[Shot]| entries(shots).pop().flatten();
    let soa = Some("soa 72");
    assert_eq!(entries(&[near(SOA), near(SOA)]), [const { None }; 2]);
    assert_eq!(last(&[near(SOA), near(SOA), near(SOA)]).as_deref(), soa);
    // O bom conta entre os três, e dois bons bastam como sempre.
    assert_eq!(last(&[near(SOA), big(SOA)]), None);
    assert_eq!(last(&[near(SOA), big(SOA), near(SOA)]).as_deref(), soa);
    assert_eq!(last(&[near(SOA), big(SOA), big(SOA)]).as_deref(), soa);
    // O pequeno demais não conta, e o que diz outra coisa desmente.
    let small = Shot {
        height: 590.0,
        ..big(SOA)
    };
    assert_eq!(last(&[near(SOA), near(SOA), small]), None);
    assert_eq!(last(&[near(NEO), near(SOA), near(SOA), near(SOA)]), None);
    assert_eq!(last(&[near(NEO), big(SOA), big(SOA)]), None);
    // Metade do rodapé num quadro e metade no outro não são três quadros iguais.
    let halves = [near("0072 C"), near("SOA EN"), near("0072 C"), near(SOA)];
    assert_eq!(last(&halves), None);
    let steps = steps_of(&mut Session::default(), &[near(SOA)]);
    assert!(!steps[0].small);
}

/// A "Quiet Harbor" antiga, em que o rodapé moderno denuncia a proxy.
fn with_old() -> Fake {
    let mut index = fake();
    let of_today = index.prints[2].clone();
    index.prints.push(Print {
        set: "old".to_owned(),
        number: "195".to_owned(),
        printed_set: "old".to_owned(),
        printed_number: "195".to_owned(),
        printed_total: Some(215),
        released_at: "1997-01-01".to_owned(),
        modern_footer: ModernFooter::Never,
        ..of_today
    });
    index
}

/// A edição que só os quadros fracos leram não está provada, e a proxy não pode ser certa.
#[test]
fn weak_frames_never_mark_a_proxy() {
    let index = with_old();
    let modern = "195/215 C\nOLD EN";
    let strong = |foot: &str| shot("Quiet Harbor", foot);
    let weak = |foot: &str| Shot {
        height: 590.0,
        ..strong(foot)
    };
    let last = |shots: &[Shot]| {
        let steps = steps_in(&index, &mut Session::default(), shots);
        let ends: Vec<_> = steps.into_iter().filter_map(|step| step.decision).collect();
        let own = ends.iter().find(|own| own.is_final).or(ends.last());
        own.unwrap_or_else(|| panic!("sem resposta")).clone()
    };
    let signs = |decision: &Decision| -> Vec<_> {
        let marks = decision.proxies.iter();
        marks.map(|mark| (mark.set.clone(), mark.sign)).collect()
    };
    let doubt = [("old".to_owned(), ProxySign::Doubt)];
    let decision = last(&vec![weak(modern); 30]);
    let Outcome::AskPrint { prints, .. } = &decision.outcome else {
        panic!("{decision:?}");
    };
    assert_eq!(prints[0].set, "old");
    assert!(decision.is_final);
    assert_eq!(signs(&decision), doubt);
    // A dúvida dos quadros bons não vira a certeza dos fracos, nem outra pergunta.
    let old = strong("195/215 C");
    let decision = last(&[weak(modern), weak(modern), old.clone(), old]);
    assert!(
        matches!(&decision.outcome, Outcome::AskProxy(print) if print.set == "old"),
        "{decision:?}"
    );
    assert_eq!(signs(&decision), doubt);
    // Nos bons, a certeza continua.
    let decision = last(&[strong(modern), strong(modern)]);
    assert!(matches!(&decision.outcome, Outcome::Enter(print) if print.set == "old"));
    assert_eq!(signs(&decision)[0].1, ProxySign::Certain);
    // A carta que sai antes da resposta vira pergunta, e a marca vira dúvida.
    let left = asked(decision, &index).unwrap_or_else(|error| panic!("{error}"));
    assert!(matches!(left.outcome, Outcome::AskPrint { .. }));
    assert!(left.is_first_likely);
    assert_eq!(signs(&left), doubt);
}

#[test]
fn two_frames_that_say_proxy_mark_the_card() {
    for (text, maker) in [
        ("POLITE FROG PROXIES", Some(Maker::Proxy)),
        ("PoliteFrogProxies", Some(Maker::Proxy)),
        ("Proxy", Some(Maker::Proxy)),
        ("Proxy, not for sale", Some(Maker::Proxy)),
        ("POLIE FROG PRONIES", None),
        ("Proxima", None),
        ("", None),
        ("TM & © 2024 Wizards of the Coast", Some(Maker::Original)),
    ] {
        assert_eq!(maker_in(text), maker, "{text}");
    }
    // Os quadros da carta e a linha da direita de cada um, lida só se a sessão pede.
    let marks = |session: &mut Session, shots: &[(Shot, &str)]| -> Vec<(bool, Proxy)> {
        let own = |(shot, maker): &(Shot, &str)| {
            let step = steps_of(session, std::slice::from_ref(shot)).remove(0);
            let asked = session.wants_maker();
            let said = asked.map(|reading| session.push_maker(reading, &line_of(maker)));
            (asked.is_some(), said.unwrap_or(step.proxy))
        };
        shots.iter().map(own).collect()
    };
    let harbor = || shot("Quiet Harbor", SOA);
    let play = |makers: &[&str]| {
        let shots: Vec<_> = makers.iter().map(|maker| (harbor(), *maker)).collect();
        marks(&mut Session::default(), &shots)
    };
    let (proxy, legal) = ("Frog Proxies", "Wizards of the Coast");
    let (no, once, certain) = (Proxy::No, Proxy::Once, Proxy::Certain);
    // A carta entra no segundo quadro: a linha do primeiro não se lê, e a do segundo sim.
    assert_eq!(
        play(&[proxy, proxy, "Frog Pronies", proxy, legal]),
        [
            (false, no),
            (true, once),
            (true, once),
            (true, certain),
            (false, certain)
        ]
    );
    // A linha legal num quadro só já impede a marca, venha antes ou depois.
    assert_eq!(
        play(&["", legal, proxy, proxy])[1..],
        [(true, no), (false, no), (false, no)]
    );
    assert_eq!(
        play(&["", proxy, legal, proxy])[1..],
        [(true, once), (true, no), (false, no)]
    );

    // O quadro com duas cartas à vista não conta, e outra carta começa do zero.
    let mut session = Session::default();
    let two = Shot {
        has_two: true,
        ..harbor()
    };
    let next = || (shot("Lantern Keeper", "U 0071\nSOA EN"), proxy);
    let own = || (harbor(), proxy);
    let seen = marks(
        &mut session,
        &[own(), own(), (two, proxy), next(), next(), next()],
    );
    let states: Vec<_> = seen.iter().map(|(_, state)| *state).collect();
    assert_eq!(states[..3], [no, once, once]);
    assert_eq!(states[5], once);
    assert!(!seen[2].0);
    // A linha que chega atrasada, de outra leitura, não conta, e o mesmo quadro não conta duas vezes.
    let mut session = Session::default();
    steps_of(&mut session, &[harbor(), harbor()]);
    let reading = session.wants_maker().unwrap_or_default();
    assert_eq!(session.push_maker(reading + 1, &line_of(proxy)), no);
    assert_eq!(session.push_maker(reading, &line_of(proxy)), once);
    assert_eq!(session.push_maker(reading, &line_of(proxy)), once);
    // Sem resposta, a linha se lê do terceiro quadro da leitura em diante.
    let mut asking = Session::default();
    let nameless = shot("Quiet Harbor", "");
    steps_of(&mut asking, &[0; 2].map(|_| nameless.clone()));
    assert_eq!(asking.wants_maker(), None);
    steps_of(&mut asking, std::slice::from_ref(&nameless));
    assert!(asking.wants_maker().is_some());
    // Outra carta conta os quadros dela.
    let other = shot("War Hammer", "");
    let steps = steps_of(&mut asking, &[other.clone(), other]);
    assert!(steps.iter().any(|step| step.change == Change::New));
    assert_eq!(asking.wants_maker(), None);
    // Sem carta à vista não há o que ler.
    steps_of(
        &mut session,
        &[Shot::default(), Shot::default(), Shot::default()],
    );
    assert_eq!(session.wants_maker(), None);
}
#[test]
fn the_right_line_is_level_with_the_footer() {
    let text = TextLine {
        area: [0.0, 83.1 / 88.0, 0.2, 84.9 / 88.0],
        ..line_of("SOA EN")
    };
    let (rules, legal) = (
        text_box(30.0, 78.0, 20.0, 1.8),
        text_box(40.0, 84.5, 18.0, 1.8),
    );
    let found = |own: &[TextLine]| {
        let line = beside(
            &[rules, legal],
            &[text_box(3.0, 84.0, 8.0, 1.8), rules],
            own,
        );
        line.map(|line| line.left)
    };
    assert_eq!(found(&[text]), Some(40.0));
    assert_eq!(found(&[]), None);
}

#[test]
fn the_height_is_the_mean_of_the_sides() {
    let card = card(Point::new(500.0, 700.0), 800.0, 12.0);
    assert!((height_of(&card) - 800.0).abs() < 0.1);
}

#[test]
fn two_frames_in_a_row_say_it_is_crowded() {
    let one = shot("Quiet Harbor", SOA);
    let two = Shot {
        has_two: true,
        ..one.clone()
    };
    let other = Shot {
        has_two: true,
        ..shot("Lantern Keeper", NEO)
    };
    let crowded = |shots: &[Shot]| -> Vec<bool> {
        let steps = steps_of(&mut Session::default(), shots);
        steps.iter().map(|step| step.crowded).collect()
    };
    let twos = [two.clone(), two.clone(), two.clone()];
    assert_eq!(crowded(&twos), [false, true, true]);
    // Um só é ruído, e o primeiro sem o sinal apaga o aviso.
    let mixed = [two.clone(), one.clone(), two.clone(), two.clone(), one];
    assert_eq!(crowded(&mixed), [false, false, false, true, false]);
    // Outra carta começa do zero. O primeiro quadro dela ainda não se sabe de quem é.
    let changed = [two.clone(), two, other.clone(), other.clone(), other];
    assert_eq!(crowded(&changed), [false, true, true, false, true]);
}

#[test]
fn a_box_that_was_not_read_is_not_an_empty_camera() {
    let mut watcher = Watcher::default();
    watcher.see(look("Lantern Keeper", None));
    let text = || Look {
        has_text: true,
        ..Look::default()
    };
    for _ in 0..4 {
        assert_ne!(watcher.see(text()), Change::Gone);
    }
    // Duas letras lidas como nome inteiro também são texto.
    let two = Shot {
        found: false,
        ..shot("Qu", "")
    };
    let keeper = shot("Lantern Keeper", "");
    let steps = steps_of(
        &mut Session::default(),
        &[keeper.clone(), two.clone(), two, keeper],
    );
    assert!(
        steps
            .iter()
            .all(|step| step.change != Change::Gone && step.unbroken_from == 1)
    );
    let unread = Shot {
        has_text: true,
        ..Shot::default()
    };
    let keeper = shot("Lantern Keeper", "");
    let steps = steps_of(&mut Session::default(), &[keeper, unread.clone(), unread]);
    assert!(steps.iter().all(|step| step.change != Change::Gone));
}

#[test]
fn the_clock_answers() {
    let late = |session: &mut Session, ms| {
        let now = Moment {
            ms,
            today: "2026-01-02",
        };
        let got = session.answer_late(now, &fake(), &printing());
        got.unwrap_or_else(|error| panic!("{error}"))
    };
    // Só um pedaço do nome, para sempre: nada chega às regras.
    let mut session = Session::default();
    let piece = Shot {
        hint: Some("Quiet".to_owned()),
        ..shot("", "")
    };
    assert!(late(&mut session, 9_000).is_none(), "ainda não há carta");
    steps_of(&mut session, &vec![piece; 5]);
    assert!(late(&mut session, 1_900).is_none());
    let got = late(&mut session, 2_000);
    assert!(got.is_some_and(|own| own.is_final && own.outcome == Outcome::NoAnswer));
    assert!(late(&mut session, 2_100).is_none(), "uma resposta só");
    // O nome que vai e vem abre leituras, e nenhuma dura o prazo: ele conta da primeira.
    let (one, two) = (shot("Lantern Keeper", ""), shot("Quiet Harbor", ""));
    let frames: Vec<Shot> = (0..24)
        .map(|at| if at / 2 % 2 == 0 { &one } else { &two }.clone())
        .collect();
    let steps = steps_of(&mut Session::default(), &frames);
    let is_final = |step: &Step| step.decision.as_ref().is_some_and(|own| own.is_final);
    assert_eq!(steps.iter().position(is_final), Some(20));
    // Com a câmera vazia não há o que responder.
    let mut session = Session::default();
    steps_of(&mut session, &[one, Shot::default(), Shot::default()]);
    assert!(late(&mut session, 9_000).is_none());
}

/// Dez quadros de uma carta que só daria pergunta, e três da seguinte, sem câmera vazia no meio.
fn one_after_another() -> Vec<Shot> {
    let mut frames = vec![shot("Lantern Keeper", ""); 10];
    frames.extend(vec![shot("Amber Colossus", ""); 3]);
    frames
}

#[test]
fn an_entry_past_the_deadline_ends() {
    let mut session = Session::default();
    steps_of(&mut session, &one_after_another());
    let mut late = |ms| {
        let now = Moment {
            ms,
            today: "2026-01-02",
        };
        let got = session.answer_late(now, &fake(), &printing());
        let own = got.unwrap_or_else(|error| panic!("{error}"))?;
        Some((entry(&own.outcome), own.is_final))
    };
    let own = Some("neo 200".to_owned());
    assert_eq!(late(1_900), None);
    // O prazo conta da carta de antes. A que só tem uma impressão entra, e ainda não é final.
    assert_eq!(late(2_000), Some((own.clone(), false)));
    assert_eq!(late(3_000), Some((own.clone(), false)));
    // Sem quadro novo, acaba no prazo contado do quadro que abriu a leitura dela, e uma vez só.
    assert_eq!(late(3_100), Some((own, true)));
    assert_eq!(late(3_200), None);
}

#[test]
fn a_card_replaced_before_its_answer_only_changes_the_reading() {
    let mut session = Session::default();
    let steps = steps_of(&mut session, &one_after_another());
    // O primeiro quadro da nova ainda não a abre.
    let (old, new) = steps.split_at(11);
    assert_eq!(new[0].change, Change::New);
    assert!(new.iter().all(|step| step.reading == old[0].reading + 1));
    assert!(new.iter().all(|step| step.unbroken_from == old[0].reading));
    // A de antes teve o que perguntar, nunca como resposta final, e nada mais vem dela.
    let last = old[9].decision.as_ref().map(|own| &own.outcome);
    assert!(matches!(last, Some(Outcome::AskPrint { .. })), "{last:?}");
    let finals = old.iter().filter_map(|step| step.decision.as_ref());
    assert!(finals.into_iter().all(|own| !own.is_final));
}

#[test]
fn a_second_code_opens_its_line() {
    let find = Patterns::new().unwrap_or_else(|error| panic!("{error}"));
    for text in ["SOA·EN", "CLB *PT", "·NEO EN"] {
        assert!(find.starts_with_code(text), "{text}");
    }
    assert!(!find.starts_with_code("DAVID AUDEN"));
}

/// O que a tela ouve, em poucas palavras.
fn told(news: Vec<News>) -> Vec<String> {
    let tell = |news| match news {
        News::Name {
            reading,
            name,
            title,
        } => {
            let title = title.map(|title| format!(", impresso {title}"));
            format!("{reading} nome {name}{}", title.unwrap_or_default())
        }
        News::Unbroken { reading, from } => format!("{reading} desde {from}"),
        News::Decision { reading, decision } => {
            assert!(decision.is_final);
            match decision.outcome {
                Outcome::AskPrint { prints, .. } => {
                    let prints = prints
                        .iter()
                        .map(|own| format!(" {} {}", own.set, own.number));
                    format!("{reading} pergunta{}", prints.collect::<String>())
                }
                outcome => match entry(&outcome) {
                    Some(own) => format!("{reading} entra {own}"),
                    None => format!("{reading} nada"),
                },
            }
        }
        News::Gone { reading } => format!("{reading} saiu"),
        News::Hint(hint) => format!("aviso {hint:?}"),
        News::Proxy { reading, mark } => format!(
            "{reading} proxy {} {} {:?} {:?}",
            mark.set, mark.number, mark.sign, mark.clue
        ),
    };
    news.into_iter().map(tell).collect()
}

fn tell(teller: &mut Teller, steps: Vec<Step>) -> Vec<String> {
    tell_in(&fake(), teller, steps)
}

fn tell_in(index: &Fake, teller: &mut Teller, steps: Vec<Step>) -> Vec<String> {
    let step = |step| {
        let news = teller.step(step, index);
        told(news.unwrap_or_else(|error| panic!("{error}")))
    };
    steps.into_iter().flat_map(step).collect()
}

#[test]
fn a_reading_left_behind_asks_and_never_enters() {
    let steps = steps_of(&mut Session::default(), &one_after_another());
    let mut teller = Teller::default();
    let heard = tell(&mut teller, steps);
    assert_eq!(
        heard,
        [
            "1 desde 1",
            "1 nome Lantern Keeper",
            "1 pergunta soa 71 neo 50",
            "1 saiu",
            "2 desde 1",
            "2 nome Amber Colossus"
        ]
    );
    // Ela ia entrar, e fechar a câmera antes da última palavra a faz perguntar.
    let rest = teller
        .leave(&fake())
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(told(rest), ["2 pergunta neo 200", "2 saiu"]);
    let rest = teller
        .leave(&fake())
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(told(rest), Vec::<String>::new());
}

#[test]
fn a_reading_without_a_name_only_leaves() {
    let frames = [
        shot("", "borrão"),
        Shot::default(),
        Shot::default(),
        Shot::default(),
    ];
    let mut session = Session::default();
    let mut teller = Teller::default();
    let steps = steps_of(&mut session, &frames);
    assert_eq!(tell(&mut teller, steps), ["1 desde 1", "1 saiu"]);
}

/// As cenas sem carta da medida 042: a estampa da mesa, a mão e a carta que acabou de sair.
#[test]
fn what_is_not_a_card_is_not_counted_as_one() {
    let bare = |foot: &str| Shot {
        found: false,
        has_text: true,
        ..shot("", foot)
    };
    let hand = Shot {
        hint: Some("MM".to_owned()),
        ..bare("")
    };
    let heard = |shots: &[Shot]| {
        let steps = steps_of(&mut Session::default(), shots);
        tell(&mut Teller::default(), steps)
    };
    for scene in [bare(""), bare("Golbez"), hand.clone()] {
        assert_eq!(heard(&vec![scene; 40]), ["1 desde 1"]);
    }
    // Com o contorno ou com o nome ela é carta, e o aviso continua a vir, uma vez.
    let edge = shot("", "borrão");
    let named = Shot {
        found: false,
        ..shot("Zzyx Qwrt", "")
    };
    for card in [edge.clone(), named] {
        let told = heard(&vec![card; 40]);
        assert_eq!(told, ["1 desde 1", "1 nada"]);
    }
    // O prazo passou sem carta, e depois ela apareceu na mesma leitura.
    let late = [vec![bare("borrão"); 40], vec![edge; 3]].concat();
    assert_eq!(heard(&late), ["1 desde 1", "1 nada"]);
    // O rodapé que diz entre quais ela está pergunta como antes, com ou sem contorno.
    let foot = bare("U 0071\nSOA EN");
    assert_eq!(heard(&vec![foot; 40]), ["1 desde 1", "1 pergunta soa 71"]);
}

/// "Lendo de novo…" só sai da tela com a resposta seguinte: a carta pode ter saído sem a câmera ver.
#[test]
fn reading_again_hears_nothing_in_time_even_without_a_card() {
    let table = Shot {
        found: false,
        has_text: true,
        ..shot("", "")
    };
    let quiet = Vec::<String>::new();
    let (mut session, mut teller) = (Session::default(), Teller::default());
    let first = steps_of(&mut session, &vec![shot("Quiet Harbor", SOA); 2]);
    let heard = tell(&mut teller, first);
    assert_eq!(heard.last().map(String::as_str), Some("1 entra soa 72"));
    session.forget();
    teller.forget();
    let mut frame = |session: &mut Session, at_ms: u64, shot: &Shot| {
        let shot = Shot {
            at_ms,
            ..shot.clone()
        };
        let step = session.push(shot, &fake(), &printing(), "2026-01-02");
        tell(
            &mut teller,
            vec![step.unwrap_or_else(|error| panic!("{error}"))],
        )
    };
    // A mesa some e volta antes do prazo: a tela ainda espera.
    assert_eq!(frame(&mut session, 1_000, &table), ["2 desde 2"]);
    for at_ms in [1_100, 1_200, 1_300] {
        frame(&mut session, at_ms, &Shot::default());
    }
    assert_eq!(frame(&mut session, 2_000, &table), ["3 desde 3"]);
    assert_eq!(frame(&mut session, 3_900, &table), quiet);
    assert_eq!(frame(&mut session, 4_000, &table), ["3 nada"]);
    // Ouviu uma vez. Dali em diante a mesa não conta carta.
    for at_ms in [4_100, 4_200, 4_300] {
        frame(&mut session, at_ms, &Shot::default());
    }
    assert_eq!(frame(&mut session, 5_000, &table), ["4 desde 4"]);
    assert_eq!(frame(&mut session, 9_000, &table), quiet);
}

#[test]
fn a_reading_with_only_a_foot_leaves_a_question() {
    let frames = [
        shot("", "U 0071\nSOA EN"),
        Shot::default(),
        Shot::default(),
        Shot::default(),
    ];
    let steps = steps_of(&mut Session::default(), &frames);
    let first = steps[0].decision.as_ref();
    assert!(first.is_some_and(|own| !own.is_final && own.card.is_none()));
    let heard = tell(&mut Teller::default(), steps);
    assert_eq!(heard, ["1 desde 1", "1 pergunta soa 71", "1 saiu"]);
}

#[test]
fn a_frame_without_an_owner_does_not_reopen_the_reading() {
    let mut steps = steps_of(&mut Session::default(), &one_after_another());
    let mut teller = Teller::default();
    let mut stray = steps[1].clone();
    stray.change = Change::Unsure;
    let mut gone = stray.clone();
    (gone.change, gone.decision) = (Change::Gone, None);
    steps.truncate(1);
    steps.extend([gone, stray]);
    let heard = tell(&mut teller, steps);
    assert_eq!(heard.last().map(String::as_str), Some("1 saiu"));
}

#[test]
fn hints_are_told_once() {
    let steps = steps_of(&mut Session::default(), &one_after_another());
    let step = |small, crowded| Step {
        small,
        crowded,
        decision: None,
        ..steps[0].clone()
    };
    let gone = Step {
        change: Change::Gone,
        ..step(true, false)
    };
    let mut teller = Teller::default();
    let heard = tell(
        &mut teller,
        vec![
            step(true, false),
            step(true, false),
            step(true, true),
            step(false, false),
            step(true, false),
            gone,
            Step {
                reading: 2,
                change: Change::New,
                ..step(true, false)
            },
        ],
    );
    assert_eq!(
        heard,
        [
            "1 desde 1",
            "aviso Some(TooFar)",
            "aviso Some(TwoCards)",
            "aviso None",
            "aviso Some(TooFar)",
            "1 saiu",
            "2 desde 1",
            "aviso Some(TooFar)"
        ]
    );
}

/// Um quadro sem nada lido, escuro e tremido.
fn poor_shot() -> Shot {
    Shot {
        found: true,
        height: 850.0,
        has_text: true,
        light: Some(30.0),
        sharpness: Some(0.2),
        can_light: true,
        ..Shot::default()
    }
}

/// O que a tela ouve destes quadros, só os avisos.
fn hints_of(shots: &[Shot]) -> Vec<String> {
    let steps = steps_of(&mut Session::default(), shots);
    let heard = tell(&mut Teller::default(), steps).into_iter();
    heard.filter(|own| own.starts_with("aviso")).collect()
}

#[test]
fn four_poor_frames_ask_for_light_and_then_for_a_firm_hand() {
    let dark = "aviso Some(TooDark)";
    assert_eq!(hints_of(&vec![poor_shot(); 3]), [""; 0]);
    assert_eq!(hints_of(&vec![poor_shot(); 9]), [dark], "uma vez só");
    // Acesa a lanterna, e a imagem ainda ruim, o que falta é firmeza.
    let lit = Shot {
        can_light: false,
        ..poor_shot()
    };
    let heard = hints_of(&[vec![poor_shot(); 4], vec![lit.clone()]].concat());
    assert_eq!(heard, [dark, "aviso Some(Unsteady)"]);
    assert_eq!(hints_of(&vec![lit; 4]), ["aviso Some(Unsteady)"]);
    let good = Shot {
        light: Some(150.0),
        sharpness: Some(0.5),
        ..poor_shot()
    };
    let heard = hints_of(&[vec![poor_shot(); 4], vec![good]].concat());
    assert_eq!(heard, [dark, "aviso None"], "o quadro melhorou");
    // A mesa escura não é carta.
    let table = Shot {
        found: false,
        ..poor_shot()
    };
    assert_eq!(hints_of(&vec![table; 9]), [""; 0]);
    // Os de antes vêm primeiro.
    let far = Shot {
        height: 300.0,
        ..poor_shot()
    };
    assert_eq!(hints_of(&vec![far; 9]), ["aviso Some(TooFar)"]);
}

#[test]
fn an_answer_ends_the_call_for_light() {
    let read = Shot {
        name: shot("Quiet Harbor", SOA).name,
        foot: shot("Quiet Harbor", SOA).foot,
        ..poor_shot()
    };
    // A que entra antes do quarto quadro nem chega a pedir.
    assert_eq!(hints_of(&vec![read.clone(); 9]), [""; 0]);
    let heard = hints_of(&[vec![poor_shot(); 4], vec![read; 5]].concat());
    assert_eq!(heard, ["aviso Some(TooDark)", "aviso None"]);
    // O "nada" do prazo não a cala; a pergunta do prazo, sim, sem esperar quadro novo.
    let steps = steps_of(&mut Session::default(), &vec![poor_shot(); 4]);
    let Some(nothing) = steps[3].decision.clone() else {
        panic!("sem resposta")
    };
    let mut teller = Teller::default();
    tell(&mut teller, steps);
    let hint = |news: &[News]| news.iter().any(|one| matches!(one, News::Hint(None)));
    let late = |outcome| Decision {
        outcome,
        is_final: true,
        ..nothing.clone()
    };
    assert!(!hint(&teller.decided(late(Outcome::NoAnswer))));
    let asked = Outcome::AskPrint {
        prints: fake().prints,
        has_more: false,
    };
    assert!(hint(&teller.decided(late(asked))));
}

#[test]
fn the_last_word_comes_once() {
    let mut steps = steps_of(&mut Session::default(), &one_after_another());
    steps.truncate(3);
    for decision in steps.iter_mut().filter_map(|step| step.decision.as_mut()) {
        decision.is_final = true;
    }
    let heard = tell(&mut Teller::default(), steps);
    assert_eq!(heard, ["1 desde 1", "1 pergunta soa 71 neo 50"]);
}

/// O prazo faz perguntar, e a carta continua na câmera: com as provas inteiras, ela entra.
#[test]
fn a_card_in_doubt_enters_when_the_proof_comes() {
    let good = || shot("Quiet Harbor", SOA);
    let small = || Shot {
        height: 500.0,
        ..good()
    };
    let heard = |rest: &[Shot]| {
        let shots = [vec![small(); 30], rest.to_vec()].concat();
        let steps = steps_of(&mut Session::default(), &shots);
        let heard = tell(&mut Teller::default(), steps).into_iter();
        let own = heard.filter(|own| !own.starts_with("aviso"));
        own.collect::<Vec<_>>()
    };
    let asked = [
        "1 desde 1",
        "1 nome Quiet Harbor",
        "1 pergunta soa 72 neo 123",
    ];
    assert_eq!(heard(&[good()]), asked, "um quadro bom só não basta");
    let entered = heard(&[good(), good(), good()]);
    assert_eq!(entered[..3], asked);
    assert_eq!(entered[3..], ["1 entra soa 72"]);
    // A que desmente segue desmentindo.
    let other = shot("Quiet Harbor", NEO);
    assert_eq!(heard(&[other, good(), good(), good()]), asked);
}

/// O que a tela ouve se estas forem as respostas de uma leitura só, todas finais.
fn told_after(outcomes: Vec<(Outcome, bool)>) -> Vec<String> {
    let index = fake();
    let steps = steps_of(&mut Session::default(), &[shot("Quiet Harbor", SOA)]);
    let step = |(outcome, is_named): (Outcome, bool)| {
        let mut decision = steps[0].decision.clone().unwrap_or_else(|| panic!("?"));
        let first = match &outcome {
            Outcome::Enter(print) | Outcome::AskProxy(print) => Some(print.card),
            Outcome::AskPrint { prints, .. } => prints.first().map(|print| print.card),
            _ => None,
        };
        let card = first.filter(|_| is_named);
        decision.card = card.map(|card| ScanCard {
            card,
            ..decision.card.clone().unwrap_or_else(|| panic!("?"))
        });
        (decision.outcome, decision.is_final) = (outcome, true);
        Step {
            decision: Some(decision),
            ..steps[0].clone()
        }
    };
    let steps = outcomes.into_iter().map(step).collect();
    let mut heard = tell_in(&index, &mut Teller::default(), steps);
    assert_eq!(heard.remove(0), "1 desde 1");
    heard
}

#[test]
fn a_doubt_only_changes_for_the_better() {
    let all = fake().prints;
    let find = |set: &str, number: &str| {
        let mut all = all.iter();
        let own = all.find(|print| print.set == set && print.number == number);
        own.unwrap_or_else(|| panic!("{set} {number}")).clone()
    };
    let enter = |set, number| (Outcome::Enter(Box::new(find(set, number))), true);
    let ask = |prints: &[(&str, &str)], has_more, is_named| {
        let prints = prints.iter().map(|(set, number)| find(set, number));
        let prints = prints.collect();
        (Outcome::AskPrint { prints, has_more }, is_named)
    };
    let harbor = [("soa", "72"), ("neo", "123")];
    let both = [("soa", "71"), ("soa", "72"), ("neo", "123")];
    let question = "1 pergunta soa 72 neo 123";
    // A mesma carta entra, ainda que por uma impressão que não estava na lista.
    let heard = told_after(vec![ask(&harbor[..1], false, true), enter("neo", "123")]);
    assert_eq!(heard, ["1 pergunta soa 72", "1 entra neo 123"]);
    // Outra carta, posta no lugar sem a câmera ver, não apaga a pergunta: com o nome, sem ele, e com a
    // lista cortada.
    for (has_more, is_named) in [(false, true), (false, false), (true, true), (true, false)] {
        let doubt = ask(&harbor, has_more, is_named);
        let heard = told_after(vec![doubt.clone(), enter("soa", "71")]);
        assert_eq!(heard, [question], "{has_more} {is_named}");
        assert_eq!(told_after(vec![doubt, enter("soa", "72")]).len(), 2);
    }
    // Sem nome e com duas cartas na lista, só a impressão que estava nela.
    let doubt = || ask(&both, false, false);
    assert_eq!(told_after(vec![doubt(), enter("neo", "50")]).len(), 1);
    assert_eq!(told_after(vec![doubt(), enter("soa", "71")]).len(), 2);
    // A pergunta encolhe uma vez, e depois só a entrada a muda. O que entrou não muda mais.
    let heard = told_after(vec![
        (Outcome::NoAnswer, false),
        doubt(),
        ask(&harbor, false, true),
        ask(&harbor[..1], false, true),
        enter("soa", "72"),
        enter("neo", "123"),
        doubt(),
        (Outcome::NoAnswer, false),
    ]);
    let last = [question, "1 entra soa 72"];
    assert_eq!(heard[heard.len() - 2..], last);
    assert_eq!(heard.len(), 4, "{heard:?}");
    // Nem maior, nem igual, nem com outra opção.
    let small = || ask(&harbor, false, true);
    for other in [small(), doubt(), ask(&[("soa", "71")], false, true)] {
        assert_eq!(told_after(vec![small(), other]), [question]);
    }
    // Cortada, a lista de duas cartas não encolhe; a de uma, sim.
    let cut = ask(&both, true, false);
    assert_eq!(told_after(vec![cut, small()]).len(), 1);
    let cut = ask(&harbor, true, true);
    assert_eq!(
        told_after(vec![cut, ask(&harbor[..1], false, true)]).len(),
        2
    );
    let proxy = || (Outcome::AskProxy(Box::new(find("soa", "72"))), true);
    let heard = told_after(vec![small(), proxy(), proxy(), enter("soa", "72")]);
    assert_eq!(heard.len(), 3, "{heard:?}");
}

#[test]
fn a_refused_card_starts_from_nothing_and_never_enters_again() {
    let harbor = || shot("Quiet Harbor", SOA);
    let mut session = Session::default();
    let mut teller = Teller::default();
    let first = steps_of(&mut session, &[harbor(), harbor()]);
    assert_eq!(
        tell(&mut teller, first),
        ["1 desde 1", "1 nome Quiet Harbor", "1 entra soa 72"]
    );
    session.refuse("soa".to_owned(), "72".to_owned());
    session.forget();
    teller.forget();
    // Um quadro só não prova: os dois de antes já não contam.
    let again = steps_of(&mut session, &[harbor()]);
    assert_eq!((again[0].reading, again[0].change), (2, Change::New));
    assert_eq!(
        tell(&mut teller, again),
        ["2 desde 2", "2 nome Quiet Harbor"]
    );
    let again = steps_of(&mut session, &[harbor(), harbor()]);
    assert_eq!(tell(&mut teller, again), ["2 pergunta soa 72 neo 123"]);
    // Sair por um instante não a deixa entrar.
    let gone = || Shot::default();
    let back = steps_of(&mut session, &[gone(), gone(), harbor(), harbor()]);
    let heard = tell(&mut teller, back);
    assert_eq!(
        heard.last().map(|own| &**own),
        Some("3 pergunta soa 72 neo 123")
    );
}

#[test]
fn another_card_after_a_refused_one_enters_as_always() {
    let mut session = Session::default();
    steps_of(
        &mut session,
        &[shot("Quiet Harbor", SOA), shot("Quiet Harbor", SOA)],
    );
    session.refuse("soa".to_owned(), "72".to_owned());
    session.forget();
    let hammer = || shot("War Hammer", BOTH);
    let steps = steps_of(&mut session, &[hammer(), hammer()]);
    let own = |step: &Step| step.decision.as_ref().and_then(|own| entry(&own.outcome));
    assert_eq!(
        steps.iter().map(own).collect::<Vec<_>>(),
        [None, Some("neo 50".to_owned())]
    );
}

#[test]
fn the_reading_after_a_refused_one_still_knows_the_card_before_it() {
    let mut session = Session::default();
    let keeper = || shot("Lantern Keeper", "U 0071\nSOA EN");
    let hammer = || shot("War Hammer", BOTH);
    let steps = steps_of(&mut session, &[keeper(), hammer(), hammer()]);
    assert_eq!(steps[2].reading, 2);
    session.forget();
    let steps = steps_of(&mut session, &[keeper()]);
    assert_eq!((steps[0].reading, steps[0].unbroken_from), (3, 1));
}

#[test]
fn nothing_of_the_refused_reading_is_told_later() {
    let mut session = Session::default();
    let mut teller = Teller::default();
    let steps = steps_of(&mut session, &vec![shot("Lantern Keeper", ""); 2]);
    tell(&mut teller, steps);
    assert!(session.is_here());
    session.forget();
    teller.forget();
    assert!(!session.is_here());
    let steps = steps_of(&mut session, &[Shot::default(), Shot::default()]);
    assert_eq!(tell(&mut teller, steps), Vec::<String>::new());
    let rest = teller
        .leave(&fake())
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(told(rest), Vec::<String>::new());
}

/// A mesma arte de [`picture`], mais de perto: o zoom mudou de um quadro para o outro.
fn zoomed(kind: u32, by: f32) -> Option<View> {
    let mut img = Image::new(630, 880, 1);
    let mut seed = kind.wrapping_mul(2_654_435_761) | 1;
    let blocks: Vec<f32> = (0..64 * 90)
        .map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 25) as f32
        })
        .collect();
    let (width, height) = (630.0 / by, 880.0 / by);
    for y in 0..height as usize {
        for x in 0..width as usize {
            let at = |own: usize| (own as f32 * by) as usize / 30;
            img.data[y * 630 + x] = (40.0 + blocks[at(y) * 64 + at(x)]) as u8;
        }
    }
    let card = [(0.0, 0.0), (width, 0.0), (width, height), (0.0, height)];
    View::new(img, &card.map(|(x, y)| Point::new(x, y)), 1.0)
}

#[test]
fn a_change_of_zoom_keeps_the_reading_and_never_joins_two_cards() {
    for (before, after) in [(2.0, 1.0), (1.0, 2.0), (1.5, 1.0), (3.0, 1.5)] {
        let mut watcher = Watcher::default();
        let mut see = |name: &str, kind, by| watcher.see(look(name, zoomed(kind, by)));
        assert_eq!(see("Quiet Harbor", 4, before), Change::New);
        let same = [see("Quiet Harbor", 4, after), see("", 4, before)];
        assert_eq!(same, [Change::Same; 2], "{before} e {after}");
        // Outra carta no mesmo instante em que o zoom muda, com o nome lido ou não.
        assert_ne!(see("", 9, after), Change::Same, "{before} e {after}");
        assert_eq!(see("War Hammer", 9, before), Change::New);
    }
}

#[test]
fn a_written_proxy_waits_for_the_last_word() {
    let own = shot("Quiet Harbor", "0072 C\nSOA EN");
    let steps = steps_of(&mut Session::default(), &vec![own; 3]);
    let is_final = |step: &&Step| step.decision.as_ref().is_some_and(|own| own.is_final);
    let (open, last) = (steps[0].clone(), steps.iter().find(is_final));
    let last = last.unwrap_or_else(|| panic!("sem resposta")).clone();
    let with = |step: &Step, proxy| Step {
        proxy,
        ..step.clone()
    };
    let quiet = Step {
        decision: None,
        ..last.clone()
    };
    let gone = Step {
        change: Change::Gone,
        ..with(&quiet, Proxy::No)
    };
    let (no, once, certain) = (Proxy::No, Proxy::Once, Proxy::Certain);
    let marks = |steps: Vec<Step>| -> Vec<String> {
        let heard = tell(&mut Teller::default(), steps).into_iter();
        let is_its = |one: &String| !one.contains("desde") && !one.contains("nome");
        heard.filter(is_its).collect()
    };
    let (enters, doubt) = ("1 entra soa 72", "1 proxy soa 72 Doubt Printed");
    let sure = "1 proxy soa 72 Certain Printed";

    // Antes da resposta não há o que marcar. A dúvida que cresceu na espera já sai certeza.
    let heard = marks(vec![
        with(&open, once),
        with(&open, certain),
        with(&last, certain),
    ]);
    assert_eq!(heard, [enters, sure]);
    // Depois, sai na hora, e uma vez cada.
    let after = [no, once, once, certain, certain].map(|proxy| with(&quiet, proxy));
    let mut steps = vec![open.clone(), last.clone()];
    steps.extend(after);
    assert_eq!(marks(steps), [enters, doubt, sure]);
    // A linha legal, lida antes da resposta, desfaz a dúvida.
    let heard = marks(vec![with(&open, once), with(&last, no)]);
    assert_eq!(heard, [enters]);
    // A carta que sai antes da resposta leva o sinal a cada opção, e nada passa à carta seguinte.
    let next = Step {
        reading: 2,
        change: Change::New,
        ..with(&last, no)
    };
    let heard = marks(vec![with(&open, certain), gone, next]);
    assert_eq!(heard.last().map(String::as_str), Some("2 entra soa 72"));
    assert_eq!(heard[heard.len() - 2], "1 saiu");
    assert!(heard[0].starts_with("1 pergunta soa 72"), "{heard:?}");
    let options = heard[0].split(' ').count() / 2 - 1;
    let marked = &heard[1..heard.len() - 2];
    assert!(options > 1);
    assert_eq!(marked.len(), options);
    assert!(marked.iter().all(|one| one.ends_with("Certain Printed")));
}

/// O sinal escrito no rodapé sugere a marca, e nunca a dá como certa.
#[test]
fn a_written_sign_only_hints_at_a_proxy() {
    for text in [
        "proxiesdouiu",
        "NOT FOR SALE",
        "NOTFORSALE",
        "Not. for sale",
        "C17-AI-E",
        "MH2-AI",
    ] {
        assert!(hints_proxy(text), "{text}");
    }
    for text in [
        "ORSALE",
        "FOR SALE",
        "sale not for",
        "NOT",
        "ZNR-BLC-",
        "MH2-EN",
        "SHAI-AIR",
        "Kai-AI",
        "C17 AI",
        "PRONIES",
        "",
    ] {
        assert!(!hints_proxy(text), "{text}");
    }
    let proxy = |shots: &[Shot]| {
        let step = steps_of(&mut Session::default(), shots).pop();
        step.map(|step| step.proxy)
    };
    let harbor = |foot: &str| shot("Quiet Harbor", foot);
    let sale = || harbor("0072 C\nSOA EN\nNOT FOR SALE");
    assert_eq!(proxy(&[sale()]), Some(Proxy::Once));
    assert_eq!(proxy(&[sale(), sale(), sale()]), Some(Proxy::Once));
    // Nem pelo nome, nem pelo rodapé de outra carta, nem com duas cartas à vista, nem na carta seguinte.
    assert_eq!(proxy(&[shot("Arcane Proxy", SOA)]), Some(Proxy::No));
    let two = Shot {
        has_two: true,
        ..sale()
    };
    assert_eq!(proxy(&[harbor(SOA), two]), Some(Proxy::No));
    let next = || shot("Lantern Keeper", "U 0071\nSOA EN");
    assert_eq!(proxy(&[sale(), next(), next()]), Some(Proxy::No));
    // A linha legal tira a sugestão. Dois "Proxy" inteiros dão a certeza, como sempre.
    let mut session = Session::default();
    steps_of(&mut session, &[sale(), sale()]);
    let own = |session: &mut Session, text: &str| {
        let asked = session.wants_maker();
        asked.map(|reading| session.push_maker(reading, &line_of(text)))
    };
    assert_eq!(own(&mut session, "Wizards of the Coast"), Some(Proxy::No));
    let mut session = Session::default();
    steps_of(&mut session, &[harbor(SOA), harbor(SOA)]);
    assert_eq!(own(&mut session, "proxiesdouiu"), Some(Proxy::Once));
}

/// Entre 600 e 650 pontos a estrela pede três quadros. Abaixo disso a carta não entra, e ela não diz nada.
#[test]
fn a_star_is_foil_only_in_a_card_that_enters() {
    let mut index = fake();
    for print in index.prints.iter_mut().filter(|print| print.number == "72") {
        let both = vec![CardFinish::Nonfoil, CardFinish::Foil];
        for lang in &mut print.langs {
            lang.finishes.clone_from(&both);
        }
        print.finishes = both;
    }
    let (star, dot, none) = ("0072 C\nSOA ★ EN", "0072 C\nSOA • EN", "0072 C\nSOA EN");
    let last = |height: f32, foots: &[&str]| {
        let own = |foot: &&str| Shot {
            height,
            ..shot("Quiet Harbor", foot)
        };
        let shots: Vec<Shot> = foots.iter().map(own).collect();
        let steps = steps_in(&index, &mut Session::default(), &shots);
        let decision = steps
            .into_iter()
            .filter_map(|step| step.decision)
            .next_back();
        let decision = decision.unwrap_or_else(|| panic!("sem decisão"));
        let is_entry = matches!(decision.outcome, Outcome::Enter(_));
        (is_entry, decision.is_foil, decision.maybe_foil)
    };
    assert_eq!(last(700.0, &[star; 2]), (true, true, true));
    assert_eq!(last(620.0, &[star; 3]), (true, true, true));
    assert_eq!(last(590.0, &[star; 30]), (false, false, true));
    // Dois quadros com a estrela não bastam, nem três com um ponto no meio.
    assert_eq!(last(620.0, &[star, none, star]), (true, false, true));
    assert_eq!(last(620.0, &[star, star, none]), (true, false, true));
    assert_eq!(last(620.0, &[dot, star, star, star]), (true, false, true));
    // A conta é de cada leitura: a estrela da carta de antes não vale para a seguinte.
    let small = |foot: &str| Shot {
        height: 620.0,
        ..shot("Quiet Harbor", foot)
    };
    let away = Shot::default();
    let shots = [
        vec![small(star); 3],
        vec![away; 4],
        vec![small(star), small(none), small(star)],
    ]
    .concat();
    let steps = steps_in(&index, &mut Session::default(), &shots);
    let foils: Vec<(u64, bool)> = steps
        .iter()
        .filter_map(|step| Some((step.reading, step.decision.as_ref()?.is_foil)))
        .collect();
    assert!(foils.contains(&(1, true)));
    assert!(!foils.contains(&(2, true)) && foils.contains(&(2, false)));
}

/// A cópia impressa traz a estrela da original, e não é foil.
#[test]
fn a_proxy_with_the_star_is_not_foil() {
    let mut index = with_old();
    let both = vec![CardFinish::Nonfoil, CardFinish::Foil];
    for print in index.prints.iter_mut().filter(|print| print.set == "old") {
        for lang in &mut print.langs {
            lang.finishes.clone_from(&both);
        }
        print.finishes.clone_from(&both);
    }
    let star = Shot {
        height: 620.0,
        ..shot("Quiet Harbor", "195/215 C\nOLD ★ EN")
    };
    let step = steps_in(&index, &mut Session::default(), &vec![star; 4]).pop();
    let decision = step.and_then(|step| step.decision);
    let decision = decision.unwrap_or_else(|| panic!("sem decisão"));
    assert!(matches!(decision.outcome, Outcome::Enter(_)));
    assert!(!decision.proxies.is_empty() && !decision.is_foil);
}

/// Entre 600 e 650 pontos, a marca certa de proxy pede três quadros, como a entrada.
#[test]
fn a_card_a_bit_small_needs_three_frames_to_be_a_proxy() {
    let index = with_old();
    let (old, modern) = ("195/215 C", "195/215 C\nOLD EN");
    let last = |height: f32, foots: &[&str]| {
        let own = |foot: &&str| Shot {
            height,
            ..shot("Quiet Harbor", foot)
        };
        let shots: Vec<Shot> = foots.iter().map(own).collect();
        let step = steps_in(&index, &mut Session::default(), &shots).pop();
        let decision = step.and_then(|step| step.decision);
        let decision = decision.unwrap_or_else(|| panic!("sem decisão"));
        let is_entry = matches!(decision.outcome, Outcome::Enter(_));
        let signs: Vec<_> = decision.proxies.iter().map(|mark| mark.sign).collect();
        (is_entry, signs)
    };
    let (sure, doubt) = (vec![ProxySign::Certain], vec![ProxySign::Doubt]);
    assert_eq!(last(700.0, &[old, modern, modern]), (true, sure.clone()));
    assert_eq!(last(620.0, &[old, modern, modern]), (false, doubt.clone()));
    assert_eq!(last(620.0, &[old, old, modern]), (false, doubt));
    assert_eq!(last(620.0, &[old, old, old]), (true, Vec::new()));
    assert_eq!(last(620.0, &[modern; 3]), (true, sure.clone()));
    assert_eq!(last(620.0, &[old, modern, modern, modern]), (true, sure));

    // Com a carta parada, a pergunta sai no prazo, sem quadro novo. Uma vez só, e o terceiro quadro
    // ainda traz a certeza.
    let mut session = Session::default();
    let own = |foot: &str| Shot {
        height: 620.0,
        ..shot("Quiet Harbor", foot)
    };
    steps_in(&index, &mut session, &[own(old), own(modern), own(modern)]);
    let mut late = |ms| {
        let now = Moment {
            ms,
            today: "2026-01-02",
        };
        let got = session.answer_late(now, &index, &printing());
        got.unwrap_or_else(|error| panic!("{error}"))
    };
    assert!(late(1_900).is_none());
    let asked = late(2_000).unwrap_or_else(|| panic!("sem pergunta no prazo"));
    assert!(asked.is_final && matches!(asked.outcome, Outcome::AskProxy(_)));
    assert!(late(2_100).is_none());
    let more = Shot {
        at_ms: 2_200,
        ..own(modern)
    };
    let step = session.push(more, &index, &printing(), "2026-01-02");
    let step = step.unwrap_or_else(|error| panic!("{error}"));
    let decision = step.decision.unwrap_or_else(|| panic!("sem decisão"));
    assert!(decision.is_final && matches!(decision.outcome, Outcome::Enter(_)));
}

/// O rodapé moderno numa carta antiga, que só se leu depois de ela entrar.
#[test]
fn a_modern_foot_read_after_the_entry_is_told() {
    let index = with_old();
    let (old, modern) = ("195/215 C", "195/215 C\nOLD EN");
    let heard = |foots: &[&str]| {
        let shots: Vec<Shot> = foots
            .iter()
            .map(|foot| shot("Quiet Harbor", foot))
            .collect();
        let steps = steps_in(&index, &mut Session::default(), &shots);
        let heard = tell_in(&index, &mut Teller::default(), steps).into_iter();
        let is_its = |one: &String| !one.contains("desde") && !one.contains("nome");
        heard.filter(is_its).collect::<Vec<_>>()
    };
    let (enters, doubt) = ("1 entra old 195", "1 proxy old 195 Doubt ModernFooter");
    assert_eq!(heard(&[old, old, old]), [enters]);
    assert_eq!(heard(&[old, old, modern]), [enters, doubt]);
    let sure = "1 proxy old 195 Certain ModernFooter";
    assert_eq!(
        heard(&[old, old, modern, modern, modern]),
        [enters, doubt, sure]
    );
    // O sinal que já veio com a resposta não se repete.
    assert_eq!(heard(&[modern, modern, modern]), [enters]);
}

/// Uma carta que saiu também com outro nome impresso, numa edição só.
#[test]
fn the_printed_name_goes_with_the_usual_one() {
    let mut index = fake();
    index.names = NameBook::new([
        ("Quiet Harbor", CardNo(2), "en"),
        ("Moonlit Bastion", CardNo(2), "en"),
    ]);
    index.prints.retain(|print| print.card == CardNo(2));
    index.prints[1].titles = vec!["Moonlit Bastion".to_owned()];
    let first_name = |names: &[&str]| {
        let (mut session, mut teller) = (Session::default(), Teller::default());
        let shots: Vec<Shot> = names.iter().map(|name| shot(name, "")).collect();
        let steps = steps_in(&index, &mut session, &shots);
        let heard = tell(&mut teller, steps);
        heard.into_iter().find(|own| own.contains("nome"))
    };
    let usual = Some("1 nome Quiet Harbor".to_owned());
    let printed = Some("1 nome Quiet Harbor, impresso Moonlit Bastion".to_owned());
    assert_eq!(first_name(&["Moonlit Bastion"]), printed);
    assert_eq!(first_name(&["Quiet Harbor"]), usual);
    // Com uma letra de diferença não se diz qual está na carta.
    assert_eq!(first_name(&["Moonlit Bastiom"]), usual);
}
