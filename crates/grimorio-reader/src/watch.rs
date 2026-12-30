//! Acompanha a carta que está na câmera: a mesma, outra, saiu ou voltou.
//!
//! A leitura soma quadros, e quadros de duas cartas nunca podem ir para a mesma soma.

use crate::image::{Homography, Image, Point, Quad, Smooth};

/// Lado da arte encolhida, e de cada ponto dela no recorte.
const SIDE: usize = 48;
const CELL: usize = 3;
/// Quanto uma arte pode andar sobre a outra: o contorno pula de um quadro para o outro.
const SLIDE: usize = 8;
/// A arte de cartas diferentes fica abaixo disto (a maior das 119 trocas deu 0,62).
const SAME_ART: f32 = 0.70;
/// O nome da mesma carta fica acima disto, e o de outra abaixo.
const SAME_NAME: f32 = 0.65;
/// Que parte das letras do pedaço, na ordem, está no nome de que ele saiu.
const SAME_PIECE: f32 = 0.7;
/// Menos letras que isto não é nome: é um pedaço. Há carta de três, como "Fog".
const LETTERS: usize = 3;
/// Quantos quadros seguidos sem carta dizem que ela saiu.
const GONE: u8 = 2;
/// Quantos quadros de outra arte, iguais entre si e com o mesmo nome, dizem que é outra edição.
const RENEWED: u8 = 2;
/// O mesmo, sem nome: quantos quadros iguais entre si, dizem que a carta é outra.
const UNNAMED: u8 = 3;
/// Depois de quantos quadros seguidos sem dono a leitura recomeça: uns dois segundos.
const STUCK: u8 = 5;

/// A arte de um quadro, encolhida e sem as manchas largas de luz.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Art(Vec<f32>);

impl Art {
    /// `gray` é o quadro cinza. `None` se os cantos não fecham uma carta.
    pub(crate) fn of(gray: &Image, card: &Quad) -> Option<Self> {
        let unit = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].map(|(x, y)| Point::new(x, y));
        let plane = Homography::between(&unit, card)?;
        let corners = [(2.0, 8.0), (61.0, 8.0), (61.0, 54.0), (2.0, 54.0)]
            .map(|(x, y): (f32, f32)| plane.point(Point::new(x / 63.0, y / 88.0)));
        let side = (SIDE * CELL) as f32;
        let frame = unit.map(|p| Point::new(p.x * side, p.y * side));
        let map = Homography::between(&frame, &corners)?;
        let big = gray.warp(&map, SIDE * CELL, SIDE * CELL, Smooth::Linear);
        let mut small = vec![0f32; SIDE * SIDE];
        for (y, line) in big.data.as_chunks::<{ SIDE * CELL }>().0.iter().enumerate() {
            for (x, cell) in line.as_chunks::<CELL>().0.iter().enumerate() {
                small[y / CELL * SIDE + x] += cell.iter().map(|&v| f32::from(v)).sum::<f32>();
            }
        }
        for v in &mut small {
            *v /= (CELL * CELL) as f32;
        }
        // Tira a média em volta e divide pelo contraste em volta.
        let mean = soften(&small, 3.0);
        let detail: Vec<f32> = small.iter().zip(&mean).map(|(v, m)| v - m).collect();
        let force = soften(&detail.iter().map(|v| v * v).collect::<Vec<_>>(), 3.0);
        let even: Vec<f32> = detail
            .iter()
            .zip(&force)
            .map(|(v, f)| v / (f.max(0.0).sqrt() + 4.0))
            .collect();
        Some(Self(soften(&even, 0.8)))
    }

    /// De -1 a 1, no melhor encaixe do miolo desta sobre a outra.
    pub(crate) fn likeness(&self, other: &Self) -> f32 {
        let core = SIDE - 2 * SLIDE;
        let window = |art: &Self, left: usize, top: usize| {
            let mut cells = Vec::with_capacity(core * core);
            for y in top..top + core {
                cells.extend_from_slice(&art.0[y * SIDE + left..][..core]);
            }
            let mean = cells.iter().sum::<f32>() / cells.len() as f32;
            for v in &mut cells {
                *v -= mean;
            }
            let long = cells.iter().map(|v| v * v).sum::<f32>().sqrt();
            (cells, long)
        };
        let (mine, long) = window(self, SLIDE, SLIDE);
        let mut best = -1f32;
        for top in 0..=2 * SLIDE {
            for left in 0..=2 * SLIDE {
                let (its, its_long) = window(other, left, top);
                let both: f32 = mine.iter().zip(&its).map(|(a, b)| a * b).sum();
                best = best.max(both / (long * its_long).max(1e-6));
            }
        }
        best
    }
}

/// Desfoca, com a borda espelhada.
fn soften(cells: &[f32], spread: f32) -> Vec<f32> {
    let reach = (spread * 4.0).ceil() as isize;
    let mut weights: Vec<f32> = (-reach..=reach)
        .map(|d| (-0.5 * (d as f32 / spread).powi(2)).exp())
        .collect();
    let whole: f32 = weights.iter().sum();
    for w in &mut weights {
        *w /= whole;
    }
    let last = SIDE as isize - 1;
    let place = |at: isize| {
        let at = at.abs();
        (if at > last { 2 * last - at } else { at }) as usize
    };
    let pass = |cells: &[f32], at: &dyn Fn(usize, usize) -> usize| {
        let mut out = vec![0f32; SIDE * SIDE];
        for line in 0..SIDE {
            for x in 0..SIDE {
                out[at(line, x)] = weights
                    .iter()
                    .zip(-reach..)
                    .map(|(w, d)| w * cells[at(line, place(x as isize + d))])
                    .sum();
            }
        }
        out
    };
    let half = pass(cells, &|line, x| line * SIDE + x);
    pass(&half, &|line, x| x * SIDE + line)
}

/// Quanto dois textos têm em comum, na ordem, de 0 a 1.
pub fn alike(one: &str, other: &str) -> f32 {
    let (a, b): (Vec<char>, Vec<char>) = (one.chars().collect(), other.chars().collect());
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let mut row = vec![0u16; b.len() + 1];
    for x in &a {
        let mut before = 0;
        for (j, y) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = if x == y {
                before + 1
            } else {
                above.max(row[j])
            };
            before = above;
        }
    }
    2.0 * f32::from(row[b.len()]) / (a.len() + b.len()) as f32
}

/// O pedaço pode ser deste nome?
fn holds(name: &str, piece: &str) -> bool {
    let long = |text: &str| text.chars().count() as f32;
    let common = alike(name, piece) * (long(name) + long(piece)) / 2.0;
    common >= SAME_PIECE * long(piece)
}

/// Há letras bastantes para ser um nome?
fn has_letters(text: &str) -> bool {
    text.chars().filter(|c| c.is_alphabetic()).count() >= LETTERS
}

/// A primeira linha que pode ser um nome, em minúsculas.
pub fn name_in<'a>(lines: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let mut lines = lines.into_iter();
    lines
        .find(|text| has_letters(text))
        .map(|text| text.trim().to_lowercase())
}

/// Um pedaço de nome, em minúsculas e sem sinais. Uma letra já serve para desmentir.
pub(crate) fn piece_in(text: &str) -> Option<String> {
    let is_kept = |c: &char| c.is_alphanumeric() || c.is_whitespace();
    let piece: String = text.chars().filter(is_kept).collect();
    let piece = piece.trim().to_lowercase();
    piece.contains(char::is_alphabetic).then_some(piece)
}

/// A carta como o quadro a mostra, para comparar com o quadro seguinte.
#[derive(Debug, Clone)]
pub struct View {
    /// O quadro em cinza, encolhido.
    small: Image,
    /// Os cantos, na medida de `small`.
    card: Quad,
    art: Art,
}

impl View {
    /// `card` vem na medida do quadro inteiro, e `scale` diz quanto `small` encolheu.
    pub fn new(small: Image, card: &Quad, scale: f32) -> Option<Self> {
        let card = card.map(|p| Point::new(p.x * scale, p.y * scale));
        let art = Art::of(&small, &card)?;
        Some(Self { small, card, art })
    }

    /// A arte é a mesma? O contorno às vezes pula da borda para a moldura de dentro com a carta
    /// parada: por isso vale também olhar um quadro com os cantos do outro.
    fn is_like(&self, other: &Self) -> bool {
        self.art.likeness(&other.art) >= SAME_ART
            || Art::of(&other.small, &self.card)
                .is_some_and(|art| self.art.likeness(&art) >= SAME_ART)
            || Art::of(&self.small, &other.card)
                .is_some_and(|art| art.likeness(&other.art) >= SAME_ART)
    }
}

/// O que há num quadro, para saber de que carta ele é.
#[derive(Debug, Clone, Default)]
pub struct Look {
    /// O contorno apareceu.
    pub found: bool,
    /// De [`name_in`].
    pub name: Option<String>,
    /// Um pedaço de nome, em minúsculas e sem sinais, quando o inteiro não saiu.
    pub hint: Option<String>,
    /// Há alguma caixa de texto no quadro, lida ou não.
    pub has_text: bool,
    pub view: Option<View>,
}

/// O que o quadro é para a carta que estava na câmera.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// A mesma. O quadro entra na soma.
    Same,
    /// Outra carta: a leitura recomeça neste quadro.
    New,
    /// Saiu, e voltou uma igual. Pode ser a mesma ou outra cópia, e a leitura recomeça.
    Back,
    /// O nome é o mesmo e a arte mudou: outra edição ou outra cópia por cima, ou a mesma carta que
    /// se mexeu. A leitura recomeça. Se sair a mesma impressão, só a pessoa sabe se são duas.
    Again,
    /// Não dá para dizer de quem é. O quadro não prova nada, só desmente.
    Unsure,
    /// Nada na câmera.
    Gone,
}

/// A memória do acompanhamento: a carta de agora.
#[derive(Debug, Default)]
pub struct Watcher {
    name: Option<String>,
    view: Option<View>,
    /// Já houve carta.
    is_open: bool,
    empty: u8,
    /// Outra arte, sem nome ou com o mesmo nome, e em quantos quadros seguidos.
    other: Option<(View, u8)>,
    /// Um nome diferente sobre a mesma arte: a mesma carta em outro idioma, ou só mal lido.
    renamed: Option<String>,
    /// Quantas leituras já se abriram.
    count: u64,
    /// A primeira delas desde que a câmera ficou vazia.
    first: u64,
    /// O último nome da leitura de antes, se a câmera não ficou vazia depois dela.
    before: Option<String>,
    /// Quantos quadros seguidos ficaram sem dono.
    unsure: u8,
    /// Esse mesmo nome, visto de novo num quadro só.
    returning: Option<String>,
}

impl Watcher {
    /// O número da primeira leitura desde a última vez em que a câmera ficou vazia. Dela até a de
    /// agora, uma carta que se repete pode ser outra cópia ou a mesma, que não saiu.
    pub const fn unbroken_from(&self) -> u64 {
        self.first
    }

    /// Há carta na câmera, até onde se sabe.
    pub const fn is_here(&self) -> bool {
        self.is_open && self.empty < GONE
    }

    /// Esquece a carta de agora: o próximo quadro com carta abre outra leitura, mesmo que seja ela.
    pub fn forget(&mut self) {
        // A esquecida não liga a seguinte a si mesma. Às de antes dela, sim: a carta pode ser uma delas,
        // que não saiu.
        let is_first = self.first == self.count;
        *self = Self {
            count: self.count,
            first: self.first + u64::from(is_first),
            empty: self.empty,
            ..Self::default()
        };
    }

    pub fn see(&mut self, look: Look) -> Change {
        let has_words = look.has_text || look.name.is_some() || look.hint.is_some();
        if !look.found && !has_words {
            self.empty = self.empty.saturating_add(1);
            self.other = None;
            self.returning = None;
            self.renamed = None;
            return if self.empty >= GONE {
                Change::Gone
            } else {
                Change::Unsure
            };
        }
        let was_gone = std::mem::take(&mut self.empty) >= GONE;
        let change = self.compare(&look, was_gone);
        if change == Change::Unsure {
            self.unsure += 1;
            if self.unsure < STUCK {
                return change;
            }
            // A de antes não se vê há muito: quem está na câmera não pode ficar esperando.
            return self.open(look, Change::New, was_gone);
        }
        self.unsure = 0;
        if change != Change::Same {
            return self.open(look, change, was_gone);
        }
        self.other = None;
        self.returning = None;
        self.name = look.name.or_else(|| self.name.take());
        self.view = look.view.or_else(|| self.view.take());
        change
    }

    /// O que o quadro é para a leitura aberta. Não abre nem soma nada.
    fn compare(&mut self, look: &Look, was_gone: bool) -> Change {
        let Look {
            name, hint, view, ..
        } = look;
        if !self.is_open {
            return Change::New;
        }
        let same_name = match (&self.name, name) {
            (Some(old), Some(new)) => Some(alike(old, new) >= SAME_NAME),
            _ => None,
        };
        let arts = self.view.as_ref().zip(view.as_ref());
        // Sem arte para comparar, fica o que o nome diz.
        let same_art = arts.map_or(same_name == Some(true), |(old, new)| old.is_like(new));
        // Sem uma das artes não se sabe se a carta mudou: a dúvida é a mesma da arte igual.
        let may_be_same = same_art || arts.is_none();
        // O pedaço não diz que carta é, mas basta para dizer que não é a de antes.
        let piece = hint.as_deref().filter(|_| name.is_none());
        let is_other = (self.name.as_deref().zip(piece)).is_some_and(|(old, new)| !holds(old, new));
        let renamed = self.renamed.take();
        if may_be_same && !was_gone {
            if same_name == Some(false) {
                let is_again = renamed
                    .zip(name.as_deref())
                    .is_some_and(|(old, new)| alike(&old, new) >= SAME_NAME);
                if is_again {
                    return Change::New;
                }
                self.renamed.clone_from(name);
                return Change::Unsure;
            }
            if is_other {
                // O rodapé deste quadro pode já ser o da outra carta.
                return Change::Unsure;
            }
        }
        if same_art && same_name != Some(false) {
            return if was_gone { Change::Back } else { Change::Same };
        }
        // Nada diz que a leitura, ainda sem nome, era de outra: o rodapé dela segue na soma.
        let is_blank = self.name.is_none() && (name.is_some() || self.view.is_none());
        if is_blank && arts.is_none() && !was_gone {
            return Change::Same;
        }
        let is_new = was_gone
            || (is_other && piece.is_some_and(has_letters))
            || same_name == Some(false)
            || (self.name.is_none() && name.is_some());
        if is_new {
            // Com duas cartas à vista o nome vai e vem: a de antes tem de aparecer duas vezes.
            if let Some(new) = name.as_deref().filter(|_| !was_gone)
                && (self.before.as_ref()).is_some_and(|old| alike(old, new) >= SAME_NAME)
                && self
                    .returning
                    .take()
                    .is_none_or(|old| alike(&old, new) < SAME_NAME)
            {
                self.returning.clone_from(name);
                return Change::Unsure;
            }
            return Change::New;
        }
        // Outra arte com o mesmo nome, ou sem nome lido: outra edição da carta, ou só um quadro
        // ruim. Espera a arte nova se repetir.
        let Some(view) = view else {
            return Change::Unsure;
        };
        let count = match self.other.take() {
            Some((old, count)) if old.is_like(view) => count + 1,
            _ => 1,
        };
        let (enough, change) = if same_name.is_some() {
            (RENEWED, Change::Again)
        } else {
            (UNNAMED, Change::New)
        };
        if count >= enough {
            return change;
        }
        self.other = Some((view.clone(), count));
        Change::Unsure
    }

    fn open(&mut self, look: Look, change: Change, was_gone: bool) -> Change {
        let count = self.count + 1;
        let before = self.name.take().or_else(|| self.before.take());
        *self = Self {
            name: look.name,
            view: look.view,
            is_open: true,
            count,
            first: if was_gone || count == 1 {
                count
            } else {
                self.first
            },
            before: before.filter(|_| !was_gone),
            ..Self::default()
        };
        change
    }
}
