//! Do quadro ao texto: que linhas valem a leitura, e em que ordem.

use std::time::{Duration, Instant};

use grimorio_core::scan::TextLine;
use regex::Regex;

use crate::engine::Net;
use crate::find::{find_card, guide};
use crate::image::{Homography, Image, Point, Quad, Smooth};
use crate::lines::{Line, Zone, lines};
use crate::{Fault, Lane};

const NAME: Zone = Zone {
    x: -1.0,
    y: 0.0,
    width: 58.0,
    height: 19.0,
};
const FOOT: Zone = Zone {
    x: -2.5,
    y: 74.0,
    width: 61.0,
    height: 20.0,
};
/// Onde fica o nome das cartas de arte inteira.
const LOW_NAME: Zone = Zone {
    x: 0.0,
    y: 58.0,
    width: 63.0,
    height: 24.0,
};
/// A altura da moldura da tela.
const GUIDE: f32 = 0.65;
/// Quanto se lê do começo de cada linha do rodapé: o código e o número cabem aí.
const START_MM: f64 = 8.0;
/// E quanto, quando o começo sai cortado no meio do código ou do número.
const MORE_MM: f64 = 13.0;
/// Quanto se lê do fim da linha comprida das cartas antigas.
const END_MM: f64 = 18.0;
/// E quanto se olha depois dele, onde a rede pode não ter visto o número.
const AFTER_MM: f64 = 6.0;
/// O código e o número ficam em linhas vizinhas. Daqui para cima é texto da carta.
const NEAR_MM: f64 = 5.0;
/// Altura do recorte que a rede de leitura recebe.
const TALL: usize = 48;
/// A menor largura dele. Um recorte mais curto é completado.
const NARROW: usize = 320;
/// As larguras que mais aparecem com `WIDE_STEP`.
const WIDTHS: [usize; 3] = [NARROW, 480, 640];
/// Um motor que monta um plano por tamanho pede poucos tamanhos: a largura sobe até o degrau.
const WIDE_STEP: usize = if cfg!(feature = "tract") { 160 } else { 1 };

/// Onde está a carta.
#[derive(Debug, Clone, Copy, Default)]
pub struct Spot {
    /// Os cantos dela, ou os da moldura da tela se `found` é falso.
    pub card: Quad,
    pub found: bool,
    pub took: Duration,
}

/// O que se leu numa parte da carta.
#[derive(Debug, Clone, Default)]
pub struct Part {
    pub lines: Vec<TextLine>,
    /// O nome saiu da parte de baixo da carta.
    pub low: bool,
    /// Achar as linhas.
    pub finding: Duration,
    /// Ler o que elas dizem.
    pub reading: Duration,
    /// Quantos pedaços a rede de leitura recebeu.
    pub cuts: u32,
}

/// O que se leu num quadro.
#[derive(Debug, Clone, Default)]
pub struct Reading {
    pub spot: Spot,
    pub name: Part,
    pub foot: Part,
}
#[derive(Debug)]
pub(crate) struct Patterns {
    code: Regex,
    number: Regex,
    old: Regex,
    old_hint: Regex,
    total: Regex,
    pub(crate) cut: Regex,
    pub(crate) end: Regex,
}

impl Patterns {
    pub(crate) fn new() -> Result<Self, Fault> {
        Ok(Self {
            code: Regex::new(
                r"[A-Z0-9]{3,4}\s*[·•*★.,\-:]?\s*(EN|PT|JP|JA|ES|FR|DE|IT)\b|[A-Z0-9]{3,4}\s*[·•*★.,\-:]\s*[A-Z]{2}",
            )?,
            number: Regex::new(r"\d{3,4}|\d+/\d+")?,
            old: Regex::new(r"(19|20)\d\d|Wiz")?,
            old_hint: Regex::new(r"\d|&|©")?,
            end: Regex::new(r"^\D*[A-Za-z]{3}.*\d+\s*/\s*\d+|^\D+$")?,
            total: Regex::new(r"\d+\s*/\s*\d+")?,
            cut: Regex::new(r"^[A-Z0-9]{3,4}\s*[·•*★.,\-:]?\s*[A-Z]?$|/\s*\d{0,2}$")?,
        })
    }
}

/// As duas redes e o que elas precisam. Serve a mais de uma thread ao mesmo tempo.
pub struct Reader {
    finder: Net,
    reader: Net,
    letters: Vec<String>,
    patterns: Patterns,
}

impl std::fmt::Debug for Reader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Reader")
            .field("letters", &self.letters.len())
            .finish_non_exhaustive()
    }
}

impl Reader {
    /// `letters` tem uma letra por linha, na ordem da rede de leitura.
    pub fn new(finder: Vec<u8>, reader: Vec<u8>, letters: &str) -> Result<Self, Fault> {
        let mut table = vec![String::new()];
        table.extend(
            letters
                .split('\n')
                .map(|one| one.trim_end_matches('\r').to_owned()),
        );
        table.push(" ".to_owned());
        Ok(Self {
            finder: Net::load(finder, &[NAME, FOOT, LOW_NAME].map(Zone::size))?,
            reader: Net::load(reader, &WIDTHS.map(|wide| [TALL, wide]))?,
            letters: table,
            patterns: Patterns::new()?,
        })
    }

    /// Quantos planos os motores já montaram. Zero no que não precisa deles.
    pub fn plans(&self) -> usize {
        self.finder.plans() + self.reader.plans()
    }

    /// Onde está a carta neste quadro.
    pub fn spot(&self, img: &Image) -> Spot {
        let start = Instant::now();
        let card = find_card(&img.gray());
        Spot {
            found: card.is_some(),
            card: card.unwrap_or_else(|| guide(img.width, img.height, GUIDE)),
            took: start.elapsed(),
        }
    }

    /// Tudo em sequência, numa fila só.
    pub fn read(&self, img: &Image, lane: &Lane) -> Result<Reading, Fault> {
        let spot = self.spot(img);
        Ok(Reading {
            spot,
            name: self.name(img, &spot.card, lane)?,
            foot: self.foot(img, &spot.card, lane)?,
        })
    }

    /// Nome e rodapé ao mesmo tempo, cada um na sua fila. `on_name` recebe o nome assim que ele
    /// sai, sem esperar o rodapé.
    pub fn read_split(
        &self,
        img: &Image,
        lanes: [&Lane; 2],
        on_name: impl FnOnce(&Spot, &Part),
    ) -> Result<Reading, Fault> {
        let spot = self.spot(img);
        std::thread::scope(|scope| {
            let foot = scope.spawn(|| self.foot(img, &spot.card, lanes[1]));
            let name = self.name(img, &spot.card, lanes[0]);
            if let Ok(name) = &name {
                on_name(&spot, name);
            }
            let foot = foot.join().map_err(|_| Fault::Thread)?;
            Ok(Reading {
                spot,
                name: name?,
                foot: foot?,
            })
        })
    }

    /// As linhas do nome: as duas primeiras do topo ou, sem nenhuma, a maior de baixo.
    pub fn name(&self, img: &Image, card: &Quad, lane: &Lane) -> Result<Part, Fault> {
        let start = Instant::now();
        let mut out = Part::default();
        let mut found = lines(&self.finder, lane, img, card, NAME)?;
        found.retain(|l| l.width > 3.5 && l.height > 1.9 && l.left < 24.0);
        found.truncate(2);
        if found.is_empty() {
            out.low = true;
            found = lines(&self.finder, lane, img, card, LOW_NAME)?;
            found.retain(|l| l.height > 2.6 && l.width > 5.0);
            // No empate fica a de cima.
            found.sort_by(|a, b| b.height.total_cmp(&a.height));
            found.truncate(1);
        }
        out.finding = start.elapsed();
        let start = Instant::now();
        for line in &found {
            out.cuts += 1;
            out.lines.extend(self.text(img, lane, line)?);
        }
        out.reading = start.elapsed();
        Ok(out)
    }

    /// As linhas do rodapé, de baixo para cima, até ter o código e o número.
    pub fn foot(&self, img: &Image, card: &Quad, lane: &Lane) -> Result<Part, Fault> {
        let start = Instant::now();
        let mut out = Part::default();
        let mut found = Vec::new();
        for line in lines(&self.finder, lane, img, card, FOOT)? {
            if (line.left > 14.0 && line.width < 22.0) || line.width < 2.0 || line.height > 6.0 {
                continue;
            }
            if line.height > 3.1 && line.width / line.height < 7.0 {
                found.extend(line.halves());
            } else {
                found.push(line);
            }
        }
        found.sort_by(|a, b| b.y.total_cmp(&a.y));
        out.finding = start.elapsed();
        let start = Instant::now();
        let find = &self.patterns;
        let (mut code, mut number) = (false, false);
        // A altura da última linha que é mesmo do rodapé.
        let mut last: Option<f64> = None;
        for line in found.iter().take(5) {
            if last.is_some_and(|last| last - line.y > NEAR_MM) {
                break;
            }
            let begin = line.stretched(1.0, 0.0);
            out.cuts += 1;
            let Some(mut first) = self.text(img, lane, &begin.start(START_MM + 1.0))? else {
                continue;
            };
            if line.width > START_MM && find.cut.is_match(&first.text) {
                out.cuts += 1;
                let again = self.text(img, lane, &begin.start(MORE_MM + 1.0))?;
                first = again
                    .filter(|l| find.code.is_match(&l.text) || find.total.is_match(&l.text))
                    .unwrap_or(first);
            }
            let text = &first.text;
            let long = line.width > 25.0 && line.height < 2.4;
            if find.old.is_match(text) || (long && find.old_hint.is_match(text)) {
                // A linha comprida das cartas antigas, com o número no fim. O meio não se lê, se o
                // pedaço do fim começa numa palavra: aí o número está inteiro nele.
                let right = (60.0 - line.left - line.width).max(0.8);
                let mut whole = None;
                if line.width > END_MM + 5.0 {
                    out.cuts += 1;
                    let end = self.text(
                        img,
                        lane,
                        &line
                            .stretched(0.0, right.min(AFTER_MM))
                            .end(END_MM + right.min(AFTER_MM)),
                    )?;
                    if let Some(end) = end.filter(|l| find.end.is_match(&l.text)) {
                        let text = format!("{} {}", first.text, end.text);
                        whole = Some(TextLine { text, ..end });
                    }
                }
                let whole = if let Some(whole) = whole {
                    whole
                } else {
                    out.cuts += 1;
                    let left = (line.left - 1.0).clamp(0.8, 8.0);
                    self.text(img, lane, &line.stretched(left, right))?
                        .unwrap_or(first)
                };
                number |= find.total.is_match(&whole.text);
                last = Some(line.y);
                out.lines.push(whole);
                continue;
            }
            let has_code = find.code.is_match(text);
            let has_number = !has_code && find.number.is_match(text);
            code |= has_code;
            number |= has_number;
            if has_code || has_number {
                last = Some(line.y);
            }
            out.lines.push(first);
            if code && number {
                break;
            }
        }
        out.reading = start.elapsed();
        Ok(out)
    }
    /// Lê uma linha. `None` se não saiu letra nenhuma.
    fn text(&self, img: &Image, lane: &Lane, line: &Line) -> Result<Option<TextLine>, Fault> {
        let wide = ((TALL as f64 * line.ratio).round_ties_even() as usize).clamp(TALL, 1400);
        let (w, h) = (wide as f32, TALL as f32);
        let frame = [
            Point::new(0.0, 0.0),
            Point::new(w, 0.0),
            Point::new(w, h),
            Point::new(0.0, h),
        ];
        let Some(map) = Homography::between(&frame, &line.quad) else {
            return Ok(None);
        };
        let cut = img.warp(&map, wide, TALL, Smooth::Cubic);
        let (text, confidence) = self.letters(&cut, lane)?;
        let part = |x: f64, whole: f64| (x / whole) as f32;
        Ok((!text.is_empty()).then(|| TextLine {
            text,
            area: [
                part(line.left, 63.0),
                part(line.y - line.height / 2.0, 88.0),
                part(line.left + line.width, 63.0),
                part(line.y + line.height / 2.0, 88.0),
            ],
            confidence: Some(confidence),
        }))
    }

    /// O texto e a média das certezas.
    fn letters(&self, cut: &Image, lane: &Lane) -> Result<(String, f32), Fault> {
        if cut.channels != 3 {
            return Err(Fault::Colors);
        }
        let wide = cut.width.max(NARROW).next_multiple_of(WIDE_STEP);
        let mut input = vec![0f32; 3 * TALL * wide];
        for (y, line) in cut.data.chunks_exact(cut.width * 3).enumerate() {
            for (x, dot) in line.as_chunks::<3>().0.iter().enumerate() {
                for (c, &v) in dot.iter().enumerate() {
                    input[(c * TALL + y) * wide + x] = f32::from(v) / 127.5 - 1.0;
                }
            }
        }
        let out = self.reader.run([TALL, wide], input, lane)?;
        let classes = out.last;
        if classes != self.letters.len() {
            return Err(Fault::Shape);
        }
        let (mut text, mut sum, mut count, mut before) = (String::new(), 0.0, 0u16, 0);
        for step in out.data.chunks_exact(classes) {
            let (best, sure) =
                step.iter().enumerate().fold(
                    (0, f32::MIN),
                    |top, (i, &p)| if p > top.1 { (i, p) } else { top },
                );
            if best != 0 && best != before {
                text.push_str(&self.letters[best]);
                sum += sure;
                count += 1;
            }
            before = best;
        }
        let sure = if count == 0 {
            0.0
        } else {
            sum / f32::from(count)
        };
        Ok((text.trim().to_owned(), sure))
    }
}
