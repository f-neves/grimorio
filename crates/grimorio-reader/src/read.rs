//! Do quadro ao texto: que linhas valem a leitura, e em que ordem.

use std::time::{Duration, Instant};

use grimorio_core::scan::TextLine;
use regex::Regex;

use crate::engine::Net;
use crate::find::{find_card, find_card_at_edge, guide};
use crate::image::{Homography, Image, Point, Quad, Smooth};
use crate::lines::{Line, Zone, lines};
use crate::{Fault, Lane};

pub(crate) const NAME: Zone = Zone {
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
pub(crate) const LOW_NAME: Zone = Zone {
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
/// A segunda leitura do número das antigas: quanto se olha antes e depois da última letra lida, em
/// alturas da linha, e quanto a imagem se alarga. Nas fotos, alargar deu mais certas e menos erros do
/// que aumentar o contraste.
const AGAIN_BEFORE: f64 = 5.2;
const AGAIN_AFTER: f64 = 0.95;
const AGAIN_WIDER: f64 = 1.5;
/// Com menos algarismos do que isto no fim da linha, não há o que a segunda leitura confirme.
const AGAIN_DIGITS: usize = 4;
/// A barra que a rede não escreveu: quantas vezes a segunda maior distância entre os algarismos a dela
/// tem de ter.
const SLASH_GAP: f64 = 1.4;
/// O espaço que a rede não escreveu: quantas vezes o passo das letras do código há entre ele e o
/// idioma, e do idioma ao nome do ilustrador, onde fica o pincel. Nas fotos dá de 1,8 a 3,3 e de 3 em
/// diante; dentro de uma palavra, até 1,7.
const LANG_GAP: f64 = 2.0;
const BRUSH_GAP: f64 = 2.5;
/// A distância que dá o limite exato conta: a conta com vírgula erra no último algarismo.
const ROUNDING: f64 = 1e-9;
/// O código e o número ficam em linhas vizinhas. Daqui para cima é texto da carta.
const NEAR_MM: f64 = 5.0;
/// Quantas vezes a altura do rodapé lido o de outra carta pode ter. Nas pilhas montadas, com 1,3 o da
/// carta da frente ficava sem ler em quatro quadros, e nada avisava das duas cartas.
const OTHER_FOOT: f64 = 1.9;
/// O que encosta na beira de cima da faixa e tem menos que esta parte da altura do rodapé é a ponta de
/// uma linha do texto de regras. Nas fotos ela sai como número: "053", "110mm".
const TIP: f64 = 0.6;
const EDGE_TOP_MM: f64 = 0.6;
/// A linha "™ & © 2024 Wizards" fica à direita. Nas fotos ela começa dos 34 mm em diante.
const LEGAL_MM: f64 = 25.0;
/// Menos largo do que isto não cabe "Proxy".
const MAKER_MM: f64 = 4.0;
/// Mais comprido que isto, o contorno abraça duas cartas, uma saindo por baixo da outra. A carta mede
/// 1,40; dos 804 quadros ao vivo de uma carta só, dez passam.
const LONGEST: f32 = 1.5;
/// Quanto a caixa de uma palavra do nome entra na da seguinte, e quanto fica longe dela.
const TOUCH_MM: f64 = 4.0;
const GAP_MM: f64 = 1.0;
/// Nenhum nome inteiro começa antes disto, nas 804 fotos ao vivo de 27 e 28/12: o menor deu 0,9.
const START_FOUND_MM: f64 = 0.5;
/// O mesmo quando a carta não foi achada e vale a moldura da tela, que pode estar sobre duas.
const START_GUIDE_MM: f64 = 2.0;
/// E nenhum começa depois disto. Só um quadro das 804 passou, com 14,3: a caixa que começa mais
/// adiante é o que sobrou de um nome com o começo debaixo do reflexo ou do dedo.
const START_MOST_MM: f64 = 13.5;
/// Na faixa de baixo é o contrário: o nome vem depois do símbolo, dos 23 mm em diante, e o que
/// começa à esquerda é o texto de regras. "Forest" sozinha numa linha dele também é carta.
const LOW_START_MM: f64 = 15.0;
/// Quanto a caixa pode chegar perto da beira direita da faixa.
const EDGE_MM: f64 = 0.5;
/// O custo de mana fica encostado na beira direita. Nas mesmas fotos, com a carta achada, ele começa
/// dos 40,8 mm em diante e acaba depois dos 49,3.
const COST_LEFT_MM: f64 = 40.5;
const COST_RIGHT_MM: f64 = 49.0;
/// O que começa depois disto e longe do nome só pode ser o custo, e não se lê.
const COST_ONLY_MM: f64 = 45.0;
const NEAR_COST_MM: f64 = 10.0;
/// A leitura miúda por cima dos ideogramas: que parte da altura do nome ela tem, no máximo.
const SMALL: f64 = 0.5;
/// Quantas letras cabem, no mínimo, numa caixa tão larga quanto alta. O nome lido inteiro tem mais
/// de uma, até em japonês; com menos de metade, a rede só leu um pedaço.
const LETTERS_PER_HEIGHT: f64 = 0.8;
/// Até onde vai o espaço entre duas palavras com folga: mais longe, só conta o que está na linha.
const NEAR_WORD_MM: f64 = 10.0;
/// O símbolo grande das terras de arte inteira, à esquerda do nome: ele acaba antes disto, o nome
/// começa depois, e entre os dois há mais espaço do que entre duas palavras.
const SYMBOL_MM: f64 = 22.0;
const SYMBOL_GAP_MM: f64 = 3.0;
/// Que parte da altura do nome ele tem, no máximo. Nas fotos deu metade; uma palavra tem quase toda.
const SYMBOL_TALL: f64 = 0.6;
/// Altura do recorte que a rede de leitura recebe.
const TALL: usize = 48;
/// A menor largura dele. Um recorte mais curto é completado.
const NARROW: usize = 320;

/// Onde está a carta.
#[derive(Debug, Clone, Copy, Default)]
pub struct Spot {
    /// Os cantos dela, ou os da moldura da tela se `found` é falso.
    pub card: Quad,
    pub found: bool,
    /// Só com margem em volta do quadro: a carta encosta na borda dele.
    pub at_edge: bool,
    pub took: Duration,
}

/// Quantos quadros seguidos ficam sem contorno antes de se procurar com margem.
const PLAIN_MISSES: u32 = 2;
/// Quantos se pulam depois de a procura com margem não dar nome.
const SKIPPED: u32 = 2;

/// Quando vale procurar com margem. Ela custa tempo, e a mesa vazia também não tem contorno: só depois
/// de dois quadros seguidos sem ele, e, enquanto não der nome, uma vez em cada três.
#[derive(Debug, Clone, Default)]
pub struct EdgeSearch {
    /// Quadros seguidos sem contorno.
    misses: u32,
    /// Quantos ainda se pulam.
    skip: u32,
}

impl EdgeSearch {
    /// Conta este quadro, e diz se é a vez de procurar com margem.
    const fn is_due(&mut self, has_outline: bool) -> bool {
        if has_outline {
            self.misses = 0;
            self.skip = 0;
            return false;
        }
        self.misses = self.misses.saturating_add(1);
        if self.misses <= PLAIN_MISSES {
            return false;
        }
        if self.skip > 0 {
            self.skip -= 1;
            return false;
        }
        // Se o nome sair, `named` o desfaz.
        self.skip = SKIPPED;
        true
    }

    const fn named(&mut self) {
        self.skip = 0;
    }
}

/// O contorno que só apareceu com a margem vale se o nome se leu no topo dele. O de baixo pode ser o
/// rodapé, se o contorno é outro.
const fn is_kept(spot: &Spot, name: &Part) -> bool {
    !spot.at_edge || (!name.low && !name.lines.is_empty())
}

/// Acha a carta e lê. Sem o contorno, e quando é a vez, procura outra vez com margem em volta, e fica
/// com o que se leu ali só se o nome saiu; senão, lê na moldura da tela.
pub(crate) fn read_at_edge(
    gray: &Image,
    edge: &mut EdgeSearch,
    mut get: impl FnMut(&Spot) -> Result<(Part, Part), Fault>,
) -> Result<Reading, Fault> {
    let start = Instant::now();
    let first = find_card(gray);
    let second = if edge.is_due(first.is_some()) {
        find_card_at_edge(gray)
    } else {
        None
    };
    let took = start.elapsed();
    let own = |card, at_edge| Spot {
        card,
        found: true,
        at_edge,
        took,
    };
    let framed = Spot {
        card: guide(gray.width, gray.height, GUIDE),
        took,
        ..Spot::default()
    };
    if let Some(card) = second {
        let spot = own(card, true);
        let (name, foot) = get(&spot)?;
        if is_kept(&spot, &name) {
            edge.named();
            return Ok(Reading { spot, name, foot });
        }
    }
    let spot = first.map_or(framed, |card| own(card, false));
    let (name, foot) = get(&spot)?;
    Ok(Reading { spot, name, foot })
}

/// O que se leu numa parte da carta.
#[derive(Debug, Clone, Default)]
pub struct Part {
    pub lines: Vec<TextLine>,
    /// Um pedaço do nome, se ele não saiu inteiro. Só serve para notar que a carta é outra.
    pub hint: Option<String>,
    /// O nome saiu da parte de baixo da carta.
    pub low: bool,
    /// Achar as linhas.
    pub finding: Duration,
    /// Ler o que elas dizem.
    pub reading: Duration,
    /// Quantos pedaços a rede de leitura recebeu.
    pub cuts: u32,
    /// A rede viu alguma caixa de texto, ainda que não se leia.
    pub has_text: bool,
    /// No rodapé: as linhas que podem ser do de outra carta.
    pub other: Vec<TextLine>,
    /// No rodapé: parece haver duas cartas à vista, e não se sabe de qual delas é o que se leu.
    pub has_two: bool,
    /// No rodapé: a linha da direita, à altura do código ou do número. É a legal, ou a de quem fez a
    /// proxy. Quem a lê é [`Reader::maker`].
    pub(crate) right: Option<Line>,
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
    legal: Regex,
    place: Regex,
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
            place: Regex::new(
                r"^[^A-Za-z0-9]*([A-Z0-9]{3,4}?)([^A-Za-z0-9]*)(EN|PT|JP|JA|ES|FR|DE|IT)",
            )?,
            legal: Regex::new(r"^\D{0,4}[&©€]\D{0,3}0?20\d")?,
            cut: Regex::new(r"^[A-Z0-9]{3,4}\s*[·•*★.,\-:]?\s*[A-Z]?$|/\s*\d{0,2}$")?,
        })
    }
}

impl Patterns {
    /// O código abre a linha? No meio dela pode ser o nome do ilustrador: "DAVID AUDEN".
    pub(crate) fn starts_with_code(&self, text: &str) -> bool {
        let before = self.code.find(text).and_then(|own| text.get(..own.start()));
        before.is_some_and(|before| !before.contains(char::is_alphanumeric))
    }
}

/// Um sinal lido, e onde ele está no recorte: zero é a esquerda dele, e um, a direita.
pub(crate) type Sign = (String, f64);
/// Uma linha lida, e os sinais dela.
pub(crate) type Read = (TextLine, Vec<Sign>);

fn joined_signs(signs: &[Sign]) -> String {
    signs.iter().map(|(sign, _)| sign.as_str()).collect()
}

#[expect(clippy::doc_markdown, reason = "o que se leu, e não nome de código")]
/// A linha do código com o espaço que há na carta e a rede não escreveu: "JMPEN" e "M3C*ENIo" são
/// "JMP EN" e "M3C*EN Io". Vale a distância entre as letras: "LORENZO" fica como está.
pub(crate) fn parted(signs: &[Sign], find: &Patterns) -> String {
    let text = joined_signs(signs);
    let part = |at| find.place.captures(&text).and_then(|found| found.get(at));
    let (Some(code), Some(sign), Some(lang)) = (part(1), part(2), part(3)) else {
        return text;
    };
    // Em que sinal começa este ponto do texto.
    let mut starts = Vec::new();
    let mut end = 0;
    for (sign, _) in signs {
        starts.push(end);
        end += sign.len();
    }
    let index = |byte: usize| starts.iter().position(|start| *start == byte);
    let (Some(first), Some(after), Some(second)) =
        (index(code.start()), index(code.end()), index(lang.start()))
    else {
        return text;
    };
    let gap = |from: usize, to: usize| {
        let place = |at: usize| signs.get(at).map_or(0.0, |(_, at)| *at);
        place(to) - place(from)
    };
    let step = gap(first, after - 1) / (after - 1 - first) as f64;
    let next = index(lang.end());
    let is_glued = |at: &usize| {
        let sign = signs.get(*at);
        sign.is_some_and(|(sign, _)| sign.contains(char::is_alphanumeric))
    };
    let mut out = signs.to_vec();
    if let Some(next) = next.filter(is_glued)
        && gap(next - 1, next) + ROUNDING >= BRUSH_GAP * step
    {
        out.insert(next, (" ".to_owned(), 0.0));
    }
    if sign.is_empty() && gap(after - 1, second) + ROUNDING >= LANG_GAP * step {
        out.insert(second, (" ".to_owned(), 0.0));
    }
    joined_signs(&out)
}

/// Os algarismos depois da última letra.
fn last_digits(text: &str) -> String {
    let tail = text.rsplit(char::is_alphabetic).next().unwrap_or_default();
    tail.chars().filter(char::is_ascii_digit).collect()
}

/// A linha com a barra que há na carta e a rede não escreveu: "82249" é "82/249". O lugar sai só da
/// distância entre os algarismos do fim. Se ela não mostra um lugar só, a linha fica como está.
pub(crate) fn slashed(signs: &[Sign]) -> String {
    let is_digit = |sign: &str| sign.chars().all(|c| c.is_ascii_digit());
    let seen = signs.iter().filter(|(sign, _)| !sign.trim().is_empty());
    let seen: Vec<_> = seen.collect();
    let from = seen.iter().rposition(|(sign, _)| !is_digit(sign));
    let (before, digits) = seen.split_at(from.map_or(0, |at| at + 1));
    let gaps = digits.windows(2).enumerate();
    let mut gaps: Vec<_> = gaps
        .map(|(at, pair)| (pair[1].1 - pair[0].1, at + 1))
        .collect();
    gaps.sort_by(|a, b| b.0.total_cmp(&a.0));
    let is_length = (4..=6).contains(&digits.len());
    let place = match gaps[..] {
        [(first, at), (second, _), ..] if is_length && first + ROUNDING >= SLASH_GAP * second => {
            Some(at)
        }
        _ => None,
    };
    let place = place.filter(|at| *at <= 3 && (2..=3).contains(&(digits.len() - at)));
    let Some(place) = place else {
        return joined_signs(signs);
    };
    let text = |part: &[&Sign]| -> String { part.iter().map(|(sign, _)| sign.as_str()).collect() };
    let (number, total) = digits.split_at(place);
    format!("{} {}/{}", text(before), text(number), text(total))
}

/// O pedaço em volta do número da linha comprida, mais largo. `line` é o que se leu, e `signs` o que
/// saiu dela.
fn around_number(line: &Line, signs: &[Sign]) -> Option<Line> {
    let mut read = signs.iter().rev();
    let (_, at) = read.find(|(sign, _)| sign.contains(char::is_alphanumeric))?;
    let (last, right) = (line.left + at * line.width, line.left + line.width);
    let from = (last - AGAIN_BEFORE * line.height).max(line.left);
    let to = (last + AGAIN_AFTER * line.height).min(right);
    let part = line.stretched(line.left - from, to - right);
    Some(Line {
        ratio: part.ratio * AGAIN_WIDER,
        ..part
    })
}

/// A segunda leitura traz, na ordem, todos os algarismos da primeira? Pode trazer um a mais, que a
/// primeira perdeu.
fn confirms(first: &str, second: &str) -> bool {
    let mut left = second.chars();
    first.chars().all(|digit| left.any(|other| other == digit))
}

/// As duas caixas estão na mesma linha de texto? A carta pode ter saído um pouco torta.
fn is_level(one: &Line, other: &Line) -> bool {
    let gap = (one.left - other.left - other.width).max(other.left - one.left - one.width);
    (one.y - other.y).abs() < 0.5 * one.height.max(other.height) + 0.04 * gap.max(0.0)
}

/// Tudo o que a rede viu na linha de `main`, da esquerda para a direita, por menor que seja.
fn row_of(main: Line, seen: &[Line]) -> Vec<Line> {
    let end = |line: &Line| line.left + line.width;
    // A leitura miúda por cima dos ideogramas está dentro do nome: não é mais texto na linha.
    let is_inside = |line: &Line| {
        let is_small = line.height < SMALL * main.height || line.y + line.height / 2.0 < main.y;
        is_small && line.left >= main.left && end(line) <= end(&main)
    };
    let mut left: Vec<Line> = seen
        .iter()
        .copied()
        .filter(|l| *l != main && !is_inside(l))
        .collect();
    let mut row = vec![main];
    // A linha é a de `main`. O que se encosta numa caixa dela também conta, mesmo se ela entorta.
    let is_near = |own: &Line, line: &Line| {
        line.left - end(own) < NEAR_WORD_MM && own.left - end(line) < NEAR_WORD_MM
    };
    while let Some(at) = left.iter().position(|line| {
        is_level(&main, line)
            || row
                .iter()
                .any(|own| is_near(own, line) && is_level(own, line))
    }) {
        row.push(left.remove(at));
    }
    row.sort_by(|a, b| a.left.total_cmp(&b.left));
    row
}

/// A caixa pode começar um nome no alto da carta?
fn is_top(line: &Line) -> bool {
    line.width > 3.5 && line.height > 1.9 && line.left < 24.0
}

/// O que se leu na faixa do nome.
#[derive(Debug, Default)]
pub(crate) struct Names {
    pub(crate) whole: Vec<TextLine>,
    /// Um pedaço de nome, quando não há nenhum inteiro.
    pub(crate) hint: Option<String>,
}

/// Os nomes da faixa, no máximo dois: o de baixo é o segundo nome de algumas edições.
///
/// `seen` são todas as caixas, também as que não servem: uma caixa na linha do nome que não se
/// junta a ele, ou que não se lê, diz que o nome não está inteiro. Aí a linha não dá nome,
/// porque o pedaço de um nome costuma ser o nome de outra carta.
pub(crate) fn names(
    seen: &[Line],
    zone: Zone,
    found: bool,
    mut read: impl FnMut(&Line) -> Result<Option<TextLine>, Fault>,
) -> Result<Names, Fault> {
    let (mains, most): (Vec<Line>, _) = if zone == NAME {
        (seen.iter().copied().filter(is_top).collect(), 2)
    } else {
        // A maior. No empate fica a de cima.
        let tall = seen.iter().filter(|l| l.height > 2.6 && l.width > 5.0);
        let main = tall.reduce(|top, l| if l.height > top.height { l } else { top });
        (main.copied().into_iter().collect(), 1)
    };
    let mut rows: Vec<(Line, Vec<Line>, Vec<Line>)> = Vec::new();
    // A mais larga das que não deram nome: a de cima pode ser um enfeite da moldura.
    let mut partial: Option<Line> = None;
    let widest = |old: Option<Line>, line: Line| match old {
        Some(old) if old.width >= line.width => Some(old),
        _ => Some(line),
    };
    for main in mains {
        if rows.len() == most {
            break;
        }
        let mut row = row_of(main, seen);
        let is_symbol = |one: &Line, next: &Line| {
            let end = one.left + one.width;
            one.left >= LOW_START_MM
                && end < SYMBOL_MM
                && next.left > SYMBOL_MM.max(end + SYMBOL_GAP_MM)
        };
        let mut symbols = Vec::new();
        while zone == LOW_NAME && matches!(&row[..], [one, next, ..] if is_symbol(one, next)) {
            symbols.push(row.remove(0));
        }
        let is_edge = row
            .first()
            .zip(row.last())
            .is_none_or(|(first, last)| is_cut(first, last, zone, found));
        // O enfeite e o nome cortado na beira não gastam a vez de outra linha.
        // Na faixa de baixo a linha cortada costuma ser do texto de regras.
        if is_edge && zone == NAME {
            partial = widest(partial, main);
        }
        let is_used = |line: &Line| rows.iter().any(|(_, row, _)| row.contains(line));
        if !is_edge && !row.iter().any(is_used) {
            rows.push((main, row, symbols));
        }
    }
    let mut out = Names::default();
    for (main, row, symbols) in rows {
        // O que está no lugar do símbolo pode ser o começo do nome, lido ou não.
        let mut has_text = (symbols.iter()).any(|one| one.height > SYMBOL_TALL * main.height);
        for symbol in &symbols {
            if has_text {
                break;
            }
            let text = read(symbol)?.map_or_default(|text| text.text);
            has_text |= text.contains(char::is_alphabetic);
        }
        let name = if has_text {
            None
        } else {
            whole_name(&row, zone == NAME && found, &mut read)?
        };
        match name {
            Some(name) => out.whole.push(name),
            None => partial = widest(partial, main),
        }
    }
    if let (true, Some(main)) = (out.whole.is_empty(), partial) {
        out.hint = read(&main)?.map(|text| text.text);
    }
    Ok(out)
}

/// O nome de uma linha, ou nada se falta ou sobra alguma coisa nela.
fn whole_name(
    row: &[Line],
    has_cost: bool,
    read: &mut impl FnMut(&Line) -> Result<Option<TextLine>, Fault>,
) -> Result<Option<TextLine>, Fault> {
    let is_cost = |line: &&Line| {
        has_cost && line.left >= COST_LEFT_MM && line.left + line.width >= COST_RIGHT_MM
    };
    let costs = row.iter().rev().take_while(is_cost).count();
    let (words, costs) = row.split_at(row.len() - costs);
    if !words.is_sorted_by(follows) {
        return Ok(None);
    }
    let mut name: Option<TextLine> = None;
    let mut last_long = 0;
    for word in words {
        let Some(text) = read(word)?.filter(|text| is_read(&text.text, word)) else {
            return Ok(None);
        };
        last_long = text.text.chars().filter(|c| c.is_alphanumeric()).count();
        name = Some(match name {
            Some(start) => joined(&start, &text),
            None => text,
        });
    }
    // "War Hammer O": a letra solta é o que sobrou de uma palavra coberta.
    if words.len() > 1 && last_long == 1 {
        return Ok(None);
    }
    // A última palavra de um nome comprido chega ao lugar do custo.
    let mut last = words.last();
    for next in costs {
        let is_next = last.is_some_and(|last| follows(last, next));
        // Longe do nome e perto da beira só cabe o custo: não se gasta uma leitura com ele.
        let gap = last.map_or(0.0, |last| next.left - last.left - last.width);
        if next.left >= COST_ONLY_MM && gap >= NEAR_COST_MM {
            break;
        }
        let Some(text) = read(next)?.filter(|text| has_letters(&text.text)) else {
            break;
        };
        if !is_next || !is_word(&text.text) {
            return Ok(None);
        }
        name = name.map(|start| joined(&start, &text));
        last = Some(next);
    }
    Ok(name)
}

/// O texto dá conta da caixa inteira? "O" numa caixa de três letras é uma palavra que não se leu, e
/// um ponto não é palavra nenhuma. Os sinais que há em nome de carta ficam: as regras é que sabem se o
/// desta os tem.
fn is_read(text: &str, line: &Line) -> bool {
    let letters = text.chars().filter(|c| !c.is_whitespace()).count();
    (text.contains(char::is_alphanumeric) || matches!(text.trim(), "&" | "//"))
        && letters as f64 >= LETTERS_PER_HEIGHT * line.width / line.height
}

/// `next` é a palavra logo depois de `line`, na mesma linha?
fn follows(line: &Line, next: &Line) -> bool {
    let (low, high) = (line.height.min(next.height), line.height.max(next.height));
    let gap = next.left - line.left - line.width;
    next.left > line.left
        && (line.y - next.y).abs() < 0.3 * low
        && low > 0.7 * high
        && (-TOUCH_MM..=GAP_MM).contains(&gap)
}

/// O nome passa da beira da faixa: o que se vê é só um pedaço. "Llanowar" e "Gelo" são cartas, e
/// também o fim de "Visionário de Llanowar" e de "Pontífice do Flagelo". Melhor não ler nada.
///
/// Com o contorno achado, a direita não conta: ali fica o custo de mana, que às vezes vem junto.
pub(crate) fn is_cut(first: &Line, last: &Line, zone: Zone, found: bool) -> bool {
    let start = if found {
        START_FOUND_MM
    } else {
        START_GUIDE_MM
    };
    let is_away = if zone == NAME {
        first.left > START_MOST_MM
    } else {
        first.left < LOW_START_MM
    };
    first.left < start
        || is_away
        || (!found && last.left + last.width > zone.x + zone.width - EDGE_MM)
}

/// Há letras de palavra no lugar do custo? Uma sozinha, ou as redondas, são símbolo de mana.
fn has_letters(text: &str) -> bool {
    let letters = || text.chars().filter(|c| c.is_alphabetic());
    (letters().count() >= 2 && !letters().all(is_round)) || text.contains(['\'', '’', '‘', '`'])
}

/// Letra que a rede lê num símbolo de mana.
fn is_round(c: char) -> bool {
    matches!(c, 'O' | 'o' | 'C' | 'c' | 'G' | 'Q')
}

/// Três letras ou mais, e mais letras do que sinais. O custo de mana sai como "2", "OOO" ou "3●".
pub(crate) fn is_word(text: &str) -> bool {
    let letters = text.chars().filter(|c| c.is_alphabetic()).count();
    letters >= 3
        && letters * 2 > text.chars().count()
        && text.contains(|c: char| c.is_alphabetic() && !is_round(c))
}

/// Dois pedaços da mesma linha. A certeza é a do pior.
pub(crate) fn joined(start: &TextLine, end: &TextLine) -> TextLine {
    let ([left, top, right, bottom], [_, other_top, other_right, other_bottom]) =
        (start.area, end.area);
    TextLine {
        text: format!("{} {}", start.text, end.text),
        area: [
            left,
            top.min(other_top),
            right.max(other_right),
            bottom.max(other_bottom),
        ],
        confidence: start.confidence.zip(end.confidence).map(|(a, b)| a.min(b)),
    }
}

/// As duas redes e o que elas precisam. Serve a mais de uma thread ao mesmo tempo.
pub struct Reader {
    boxes: Net,
    signs: Net,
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
            boxes: Net::load(finder)?,
            signs: Net::load(reader)?,
            letters: table,
            patterns: Patterns::new()?,
        })
    }

    /// Tudo em sequência, numa fila só. `edge` é o mesmo de um quadro para o seguinte.
    pub fn read(&self, img: &Image, lane: &Lane, edge: &mut EdgeSearch) -> Result<Reading, Fault> {
        let get = |spot: &Spot| Ok((self.name(img, spot, lane)?, self.foot(img, spot, lane)?));
        read_at_edge(&img.gray(), edge, get)
    }

    /// Nome e rodapé ao mesmo tempo, cada um na sua fila. `on_name` recebe o nome assim que ele
    /// sai, sem esperar o rodapé.
    pub fn read_split(
        &self,
        img: &Image,
        lanes: [&Lane; 2],
        edge: &mut EdgeSearch,
        on_name: impl FnOnce(&Spot, &Part),
    ) -> Result<Reading, Fault> {
        let mut on_name = Some(on_name);
        read_at_edge(&img.gray(), edge, |spot| {
            std::thread::scope(|scope| {
                let foot = scope.spawn(|| self.foot(img, spot, lanes[1]));
                let name = self.name(img, spot, lanes[0]);
                if let Ok(name) = name.as_ref()
                    && is_kept(spot, name)
                    && let Some(on_name) = on_name.take()
                {
                    on_name(spot, name);
                }
                let foot = foot.join().map_err(|_| Fault::Thread)?;
                Ok((name?, foot?))
            })
        })
    }

    /// As linhas do nome: as duas primeiras do topo ou, sem nenhuma, a maior de baixo.
    pub fn name(&self, img: &Image, spot: &Spot, lane: &Lane) -> Result<Part, Fault> {
        let card = &spot.card;
        let start = Instant::now();
        let mut out = Part::default();
        let mut zone = NAME;
        let mut seen = lines(&self.boxes, lane, img, card, NAME)?;
        out.has_text = !seen.is_empty();
        // Sem o contorno, a faixa de baixo pode ser o texto de regras: "Vigilance" é carta.
        if spot.found && !seen.iter().any(is_top) {
            out.low = true;
            zone = LOW_NAME;
            seen = lines(&self.boxes, lane, img, card, LOW_NAME)?;
            out.has_text |= !seen.is_empty();
        }
        out.finding = start.elapsed();
        let start = Instant::now();
        let mut cuts = 0;
        let got = names(&seen, zone, spot.found, |line| {
            cuts += 1;
            Ok(self.text(img, lane, line)?.map(|(text, _)| text))
        })?;
        (out.lines, out.hint) = (got.whole, got.hint);
        out.cuts = cuts;
        out.reading = start.elapsed();
        Ok(out)
    }

    /// As linhas do rodapé, de baixo para cima, até ter o código e o número.
    pub fn foot(&self, img: &Image, spot: &Spot, lane: &Lane) -> Result<Part, Fault> {
        let start = Instant::now();
        let mut out = Part::default();
        let (mut found, mut right) = (Vec::new(), Vec::new());
        for line in lines(&self.boxes, lane, img, &spot.card, FOOT)? {
            out.has_text = true;
            if line.left > LEGAL_MM && line.width > MAKER_MM && line.height < 3.1 {
                right.push(line);
            }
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
        read_foot(&mut out, &found, spot, &self.patterns, |line| {
            let read = self.text(img, lane, line)?;
            Ok(read.map(|(line, signs)| {
                let text = parted(&signs, &self.patterns).trim().to_owned();
                (TextLine { text, ..line }, signs)
            }))
        })?;
        out.right = beside(&right, &found, &out.lines);
        out.reading = start.elapsed();
        Ok(out)
    }

    /// A linha da direita do rodapé que `foot` leu: "™ & © 2024 Wizards of the Coast", ou "Polite Frog
    /// Proxies". À parte, porque só se lê enquanto [`crate::Session::wants_maker`].
    pub fn maker(&self, img: &Image, foot: &Part, lane: &Lane) -> Result<Option<TextLine>, Fault> {
        let Some(line) = foot.right else {
            return Ok(None);
        };
        // A faixa acaba antes da beira da carta.
        let right = (62.0 - line.left - line.width).clamp(0.0, 4.0);
        let read = self.text(img, lane, &line.stretched(0.8, right))?;
        Ok(read.map(|(text, _)| text))
    }

    /// Lê uma linha, com o lugar de cada sinal. `None` se não saiu letra nenhuma.
    fn text(&self, img: &Image, lane: &Lane, line: &Line) -> Result<Option<Read>, Fault> {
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
        let (signs, confidence) = self.letters(&cut, lane)?;
        let text = joined_signs(&signs).trim().to_owned();
        let part = |x: f64, whole: f64| (x / whole) as f32;
        let is_empty = text.is_empty();
        let line = TextLine {
            text,
            area: [
                part(line.left, 63.0),
                part(line.y - line.height / 2.0, 88.0),
                part(line.left + line.width, 63.0),
                part(line.y + line.height / 2.0, 88.0),
            ],
            confidence: Some(confidence),
        };
        Ok((!is_empty).then_some((line, signs)))
    }

    /// Os sinais e a média das certezas.
    fn letters(&self, cut: &Image, lane: &Lane) -> Result<(Vec<Sign>, f32), Fault> {
        if cut.channels != 3 {
            return Err(Fault::Colors);
        }
        let wide = cut.width.max(NARROW);
        let mut input = vec![0f32; 3 * TALL * wide];
        for (y, line) in cut.data.chunks_exact(cut.width * 3).enumerate() {
            for (x, dot) in line.as_chunks::<3>().0.iter().enumerate() {
                for (c, &v) in dot.iter().enumerate() {
                    input[(c * TALL + y) * wide + x] = f32::from(v) / 127.5 - 1.0;
                }
            }
        }
        let out = self.signs.run([TALL, wide], input, lane)?;
        let classes = out.last;
        if classes != self.letters.len() {
            return Err(Fault::Shape);
        }
        let (mut signs, mut sum, mut count, mut before) = (Vec::new(), 0.0, 0u16, 0);
        let scale = wide as f64 / (out.data.len() / classes) as f64 / cut.width as f64;
        for (at, step) in out.data.chunks_exact(classes).enumerate() {
            let (best, sure) =
                step.iter().enumerate().fold(
                    (0, f32::MIN),
                    |top, (i, &p)| if p > top.1 { (i, p) } else { top },
                );
            if best != 0 && best != before {
                signs.push((self.letters[best].clone(), at as f64 * scale));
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
        Ok((signs, sure))
    }
}

/// A linha da direita que está à altura de uma das lidas, `own`. A de regras fica mais alta, e sem
/// rodapé lido não se sabe qual é.
pub(crate) fn beside(right: &[Line], found: &[Line], own: &[TextLine]) -> Option<Line> {
    let is_read = |line: &Line| {
        let middle = |text: &TextLine| f64::from(text.area[1] + text.area[3]) * 44.0;
        let is_left = line.left < LOW_START_MM;
        is_left && own.iter().any(|text| (middle(text) - line.y).abs() < 0.01)
    };
    let mut level = right.iter().filter(|line| {
        let mut own = found.iter().filter(|own| is_read(own));
        own.any(|own| is_level(own, line))
    });
    level.next_back().copied()
}

/// Que linhas do rodapé valem, da de baixo para a de cima, e se há duas cartas à vista. `read` lê uma.
#[expect(
    clippy::too_many_lines,
    reason = "a ordem em que se lê o rodapé, de cima a baixo"
)]
pub(crate) fn read_foot(
    out: &mut Part,
    found: &[Line],
    spot: &Spot,
    find: &Patterns,
    mut read_signs: impl FnMut(&Line) -> Result<Option<Read>, Fault>,
) -> Result<(), Fault> {
    let (mut code, mut number) = (false, false);
    // A altura da última linha que é mesmo do rodapé.
    let mut last: Option<f64> = None;
    let (mut count, mut tall) = (0, 0f64);
    let mut own: Vec<Line> = Vec::new();
    let mut legal: Vec<(Line, TextLine)> = Vec::new();
    let is_legal = |line: &Line, text: &str| line.left > LEGAL_MM && find.legal.is_match(text);
    for line in found.iter().take(5) {
        if last.is_some_and(|last| last - line.y > NEAR_MM) {
            break;
        }
        count += 1;
        let begin = line.stretched(1.0, 0.0);
        out.cuts += 1;
        let Some((mut first, first_signs)) = read_signs(&begin.start(START_MM + 1.0))? else {
            continue;
        };
        if line.width > START_MM && find.cut.is_match(&first.text) {
            out.cuts += 1;
            let again = read_signs(&begin.start(MORE_MM + 1.0))?;
            first = again
                .map(|(line, _)| line)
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
            let start = first.text.clone();
            if line.width > END_MM + 5.0 {
                out.cuts += 1;
                let part = line
                    .stretched(0.0, right.min(AFTER_MM))
                    .end(END_MM + right.min(AFTER_MM));
                let end = read_signs(&part)?;
                if let Some((end, signs)) = end.filter(|(l, _)| find.end.is_match(&l.text)) {
                    let text = format!("{start} {}", end.text);
                    whole = Some((TextLine { text, ..end }, part, signs));
                }
            }
            let (mut whole, part, signs) = if let Some(whole) = whole {
                whole
            } else {
                out.cuts += 1;
                let left = (line.left - 1.0).clamp(0.8, 8.0);
                let part = line.stretched(left, right);
                match read_signs(&part)? {
                    Some((whole, signs)) => (whole, part, signs),
                    None => (first, begin.start(START_MM + 1.0), first_signs),
                }
            };
            // Sem a fração, lê-se de novo só o pedaço dela, e ela só vale se as duas leituras
            // concordam. A linha legal das cartas de hoje fica mais à direita e não a tem.
            let is_old = !code && line.left < LEGAL_MM;
            let digits = last_digits(&whole.text);
            if is_old
                && digits.len() >= AGAIN_DIGITS
                && !find.total.is_match(&whole.text)
                && let Some(part) = around_number(&part, &signs)
            {
                out.cuts += 1;
                let again = read_signs(&part)?.map(|(line, signs)| {
                    let has_total = find.total.is_match(&line.text);
                    if has_total {
                        line.text
                    } else {
                        slashed(&signs)
                    }
                });
                let again = again.filter(|text| find.total.is_match(text));
                if let Some(text) = again.filter(|text| confirms(&digits, &last_digits(text))) {
                    whole.text = format!("{start} {text}");
                }
            }
            number |= find.total.is_match(&whole.text);
            own.push(*line);
            last = Some(line.y);
            tall = tall.max(line.height);
            out.lines.push(whole);
            continue;
        }
        // O ano da linha legal não é o número da carta, nem o de outra.
        if is_legal(line, text) {
            legal.push((*line, first));
            continue;
        }
        let has_code = find.code.is_match(text);
        let has_number = !has_code && find.number.is_match(text);
        // O segundo código, ou o segundo número, já é do rodapé de outra carta.
        let is_other = !out.other.is_empty()
            || (code && find.starts_with_code(text))
            || (number && has_number);
        code |= has_code;
        number |= has_number;
        if has_code || has_number {
            last = Some(line.y);
            tall = tall.max(line.height);
        }
        if (has_code || has_number) && !is_other {
            own.push(*line);
        }
        if is_other {
            out.other.push(first);
        } else {
            out.lines.push(first);
        }
        if code && number {
            break;
        }
    }
    // Duas cartas à vista: o rodapé da de trás pode ser o de baixo. O que sobrou só se lê se tem o
    // tamanho de um rodapé: o texto de regras é maior.
    // Sem o contorno, a ponta pode ser do rodapé da carta da frente.
    let is_tip = |line: &Line| {
        spot.found && line.height < TIP * tall && line.y - line.height / 2.0 < FOOT.y + EDGE_TOP_MM
    };
    let rest = found.iter().skip(count).filter(|line| !is_tip(line));
    for line in rest.filter(|line| line.height <= OTHER_FOOT * tall) {
        out.cuts += 1;
        let begin = line.stretched(1.0, 0.0).start(START_MM + 1.0);
        let Some((text, _)) = read_signs(&begin)? else {
            continue;
        };
        if is_legal(line, &text.text) {
            legal.push((*line, text));
            continue;
        }
        let is_foot = |one: &Regex| one.is_match(&text.text);
        if find.starts_with_code(&text.text) || is_foot(&find.number) || is_foot(&find.old) {
            out.other.push(text);
        }
    }
    // A linha legal é desta carta se está à altura do código ou do número dela. Noutra altura é a de
    // outra carta.
    for (line, text) in legal {
        if own.is_empty() {
            out.lines.push(text);
        } else if !own.iter().any(|one| is_level(one, &line)) {
            out.other.push(text);
        }
    }
    let [a, b, c, d] = spot.card;
    let is_long = a.distance(d) + b.distance(c) > LONGEST * (a.distance(b) + d.distance(c));
    out.has_two = is_long || !out.other.is_empty();
    Ok(())
}
