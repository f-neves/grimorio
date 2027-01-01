//! O quadro da câmera lido pelas redes, com o tempo de cada parte.

use std::time::{Duration, Instant};

use grimorio_core::scan::TextLine;
use grimorio_frame::{RawFrame, RawPlane};
use grimorio_reader::{
    EdgeSearch, Fault, Frame, Image, Lane, Part, Plane, Reader, Shot, Turn, View, height_of, light,
    sharpness,
};
use jpeg_encoder::{ColorType, Encoder};

use crate::album::Photo;
use crate::eye::{Fallible, Sight, ms};
use crate::heard::Measure;

/// Quanto o quadro se encolhe para acompanhar a carta. É o das medidas do leitor.
const SMALL: f64 = 0.25;

/// Os sinais que a rede sabe ler, um por linha, na ordem dela. O travessão está pelo código, porque a
/// varredura do repositório o recusa.
pub fn letters() -> String {
    include_str!("../models/letras.txt").replace("\nU+2014\n", "\n\u{2014}\n")
}

/// As redes e as duas filas delas: nome e rodapé andam ao mesmo tempo.
#[derive(Debug)]
pub struct Eyes {
    reader: Reader,
    lanes: [Lane; 2],
    edge: EdgeSearch,
}

/// O quadro em cores, com o rodapé, de que a linha da direita precisa.
#[derive(Debug)]
pub struct Kept {
    image: Image,
    foot: Part,
}

/// Com menos do que isto as letras miúdas do rodapé começam a borrar.
const QUALITY: u8 = 90;

impl Photo for Kept {
    fn jpeg(&self) -> Option<Vec<u8>> {
        let sides = [self.image.width, self.image.height];
        let [width, height] = sides.map(|side| u16::try_from(side).ok());
        let mut jpeg = Vec::new();
        Encoder::new(&mut jpeg, QUALITY)
            .encode(&self.image.data, width?, height?, ColorType::Bgr)
            .ok()?;
        Some(jpeg)
    }
}

impl Eyes {
    pub fn new(finder: Vec<u8>, reader: Vec<u8>, letters: &str) -> Fallible<Self> {
        let reader = Reader::new(finder, reader, letters).map_err(|error| failed(&error))?;
        let lanes = [Lane::new(1), Lane::new(1)];
        Ok(Self {
            reader,
            lanes,
            edge: EdgeSearch::default(),
        })
    }
}

fn failed(fault: &Fault) -> String {
    format!("O leitor de cartas falhou: {fault}.")
}

fn took(time: Duration) -> f32 {
    time.as_secs_f32() * 1000.0
}

fn image_of(frame: &RawFrame) -> Option<Image> {
    fn plane(raw: &RawPlane) -> Plane<'_> {
        Plane {
            data: &raw.data,
            row: raw.row,
            step: raw.step,
        }
    }
    let [light, blue, red] = &frame.planes;
    Frame {
        width: frame.width,
        height: frame.height,
        light: plane(light),
        blue: plane(blue),
        red: plane(red),
        turn: Turn::from_degrees(frame.degrees)?,
    }
    .to_image()
}

impl Sight for Eyes {
    type Kept = Kept;

    fn see(&mut self, frame: &RawFrame, measure: &mut Measure) -> Fallible<Option<(Shot, Kept)>> {
        let start = Instant::now();
        let Some(image) = image_of(frame) else {
            return Ok(None);
        };
        measure.copying = took(frame.copying);
        measure.color = ms(start);
        let lanes = [&self.lanes[0], &self.lanes[1]];
        let read = self
            .reader
            .read_split(&image, lanes, &mut self.edge, |_, _| {});
        let read = read.map_err(|fault| failed(&fault))?;
        let (spot, name, foot) = (read.spot, read.name, read.foot);
        let gray = image.gray();
        let height = height_of(&spot.card);
        measure.outline = took(spot.took);
        measure.name = took(name.finding + name.reading);
        measure.foot = took(foot.finding + foot.reading);
        measure.has_outline = spot.found;
        measure.has_foot = !foot.lines.is_empty();
        measure.height = height / f32::from(u16::try_from(image.height).unwrap_or(u16::MAX));
        let sharp = sharpness(&gray, &spot.card).filter(|_| spot.found);
        // A imagem que se guarda segue escolhida como antes, pela nitidez ao longo das linhas.
        measure.sharpness = sharp.map(|[across, _]| across);
        let small = gray.shrink(SMALL);
        let read = Shot {
            at_ms: 0,
            found: spot.found,
            height,
            name: name.lines,
            hint: name.hint,
            foot: foot.lines.clone(),
            other_foot: foot.other.clone(),
            has_two: foot.has_two,
            has_text: name.has_text || foot.has_text,
            light: light(&small, &spot.card, 0.25),
            sharpness: sharp.map(|[across, down]| across.min(down)),
            can_light: false,
            view: View::new(small, &spot.card, 0.25),
        };
        Ok(Some((read, Kept { image, foot })))
    }

    fn maker(&mut self, kept: &Kept) -> Fallible<Option<TextLine>> {
        let line = self.reader.maker(&kept.image, &kept.foot, &self.lanes[0]);
        line.map_err(|fault| failed(&fault))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_letter_is_in_its_place() {
        let all = letters();
        let all: Vec<&str> = all.split('\n').collect();
        assert_eq!((all.len(), all[698]), (18708, "\u{2014}"));
        assert_eq!(&all[..3], ["!", "\"", "#"]);
    }

    #[test]
    fn a_frame_becomes_a_jpeg() {
        let of = |width| {
            let image = Image::new(width, 32, 3);
            let foot = Part::default();
            Kept { image, foot }.jpeg()
        };
        let jpeg = of(48).unwrap_or_default();
        assert!(jpeg.starts_with(&[0xff, 0xd8]) && jpeg.ends_with(&[0xff, 0xd9]));
        assert_eq!(of(70_000), None);
    }

    #[test]
    fn a_frame_that_does_not_fit_has_no_image() {
        let plane = |long, row| RawPlane {
            data: vec![128; long],
            row,
            step: 1,
        };
        let good = RawFrame {
            width: 4,
            height: 2,
            degrees: 90,
            planes: [plane(8, 4), plane(2, 2), plane(2, 2)],
            ..RawFrame::default()
        };
        let sides = image_of(&good).map(|image| (image.width, image.height));
        assert_eq!(sides, Some((2, 4)));
        let tilted = RawFrame {
            degrees: 45,
            ..good.clone()
        };
        let short = RawFrame { width: 40, ..good };
        assert!(image_of(&tilted).is_none() && image_of(&short).is_none());
    }
}
