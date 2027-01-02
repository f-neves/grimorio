//! Ensaio das regras da câmera: monta o que se leria de cada impressão do índice, estraga o
//! texto de propósito e conta o que as regras respondem.
//!
//! Mede as regras, e não a câmera: os estragos são inventados e vêm todos na mesma conta. Quanto
//! o leitor erra de verdade, e como, só as fotos dizem. O texto sai do próprio índice, e por isso
//! um rodapé errado nele não aparece aqui. Cada sequência de quadros vem duas vezes, com o mesmo
//! estrago: uma leitura só nunca entra, e o pior erro é o que se repete.
//!
//! Dois erros já se conhecem e ficam: contam à parte, em [`Known`], e "Entrou errado" tem de dar
//! zero. O que aparecer ali é novo.
//!
//! Uso: `cargo run --release -p grimorio-index --example rehearsal -- <impressões> <pasta dos
//! nomes> [<uma em cada quantas>] [proxy]`. Com `proxy`, só os estragos dela.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::env;
use std::error::Error;
use std::fs;
use std::path::Path;
use std::thread;
use std::time::Instant;

use grimorio_core::scan::{
    CardNo, CardReading, Decision, FrameText, Limits, MODERN_FOOTER, Moment, Outcome, PATIENCE_MS,
    Print, PrintKind, ProxySign, ScanIndex, ScanMode, TextLine, Why,
};
use grimorio_store::PrintFile;
use rusqlite::{Connection, OpenFlags};

/// Os nomes em português, pelo `oracle_id`.
type Names = BTreeMap<String, String>;
type Failure = Box<dyn Error + Send + Sync>;

/// Quando o rodapé ganhou o código da edição, e quando o número passou a quatro sinais. Supostas
/// pela data de saída, sem conferir edição por edição.
const WITH_CODE: &str = "2014-07-18";
const FOUR_SIGNS: &str = "2023-02-01";
/// Quantos exemplos de cada estrago se mostram.
const EXAMPLES: usize = 5;
/// Uma carta em cada quantas, se não se diz: pouco mais de um minuto. Todas levam uns quinze.
const ONE_IN: u32 = 8;

/// Números sorteados sempre iguais (`SplitMix64`).
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^ (mixed >> 31)
    }

    fn below(&mut self, end: usize) -> usize {
        let end = u64::try_from(end.max(1)).unwrap_or(1);
        usize::try_from(self.next() % end).unwrap_or_default()
    }

    fn sign(&mut self, of: &str) -> char {
        let at = self.below(of.chars().count());
        of.chars().nth(at).unwrap_or_default()
    }
}

/// O que se lê de uma impressão.
#[derive(Clone)]
struct Text {
    name: String,
    rarity: char,
    number: String,
    /// Só de 2014 a 2022, e antes disso.
    total: Option<String>,
    /// O índice sabe o total. Senão, o de cima é inventado.
    has_total: bool,
    /// Vazio antes de 2014.
    code: String,
    /// O código que ela teria, se o trouxesse.
    printed: String,
    lang: &'static str,
    /// O nome da carta em português, e se esta impressão saiu em português.
    portuguese: Option<(String, bool)>,
}

impl Text {
    fn new(print: &Print, translated: &Names, dice: &mut Dice) -> Option<Self> {
        let digits = &print.printed_number;
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let date = &*print.released_at;
        let has_four = date >= FOUR_SIGNS;
        let total = print.printed_total.unwrap_or(280);
        Some(Self {
            name: shown(print).to_owned(),
            rarity: dice.sign("CURM"),
            number: if has_four {
                format!("{digits:0>4}")
            } else {
                format!("{digits:0>3}")
            },
            total: (!has_four).then(|| format!("{total:0>3}")),
            has_total: print.printed_total.is_some(),
            code: if date >= WITH_CODE {
                print.printed_set.to_uppercase()
            } else {
                String::new()
            },
            printed: print.printed_set.to_uppercase(),
            lang: "EN",
            portuguese: translated.get(&print.oracle_id).map(|name| {
                let is_its = print.langs.iter().any(|lang| lang.lang == "pt");
                (name.clone(), is_its)
            }),
        })
    }

    fn lines(&self) -> Vec<String> {
        let first = match &self.total {
            Some(total) => format!("{}/{total} {}", self.number, self.rarity),
            None => format!("{} {}", self.rarity, self.number),
        };
        let mut lines = vec![first];
        if !self.code.is_empty() {
            lines.push(format!("{} • {}", self.code, self.lang));
        }
        lines
    }
}

/// O nome impresso no alto da frente.
fn shown(print: &Print) -> &str {
    let name = print.titles.first().unwrap_or(&print.name);
    name.split(" // ").next().unwrap_or(name)
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Damage {
    None,
    NumberChanged,
    NumberLost,
    NumberAdded,
    NumberAlike,
    CodeChanged,
    CodeLost,
    CodeAdded,
    TotalChanged,
    TotalLost,
    TotalAdded,
    TotalGlued,
    RarityGlued,
    LangGlued,
    SignChanged,
    SlashLost,
    LinesJoined,
    LinesSplit,
    CutLeft,
    CutRight,
    NoSecondLine,
    NameChanged,
    FirstCutLeft,
    FirstCutRight,
    SecondCutLeft,
    SecondCutRight,
    YearAfter,
    YearBefore,
    Portuguese,
    PortugueseOfOther,
    TwoChanged,
    TwoChangedTwice,
    NumberChangedTwice,
    NumberLostTwice,
    CodeChangedTwice,
    TwoFootersPerFrame,
    NumberTwiceInLine,
    OtherInTheMiddle,
    NameOfOther,
    NameOfOtherPrint,
    OtherPrintTwice,
    OtherPrintAfterNumber,
    OtherPrintAfterSlash,
    OtherPrintAfterCutTotal,
    Token,
    TokenWithoutLetter,
    TokenWithoutFooter,
    NameOnly,
    Bare,
    BareChanged,
    BareTwoChanged,
    Long,
    LongChanged,
    LongTwoChanged,
    LongLost,
    LongAdded,
    NameCost,
    NameCostOnly,
    NameCut,
    NameCutCost,
    NumberedCost,
    NumberedCut,
    NumberedLost,
    NumberedChanged,
    /// Daqui em diante, só nas impressões de antes do rodapé moderno.
    Proxy,
    ProxyOnce,
    OtherBesideOnce,
    OtherBesideTwice,
    OtherGluedTwice,
}

use Damage as D;

const DAMAGES: [(Damage, &str); 69] = [
    (D::None, "nenhum"),
    (D::NumberChanged, "número: um sinal trocado"),
    (D::NumberLost, "número: um sinal perdido"),
    (D::NumberAdded, "número: um sinal a mais"),
    (D::NumberAlike, "número: letra parecida (O por 0)"),
    (D::CodeChanged, "código: um sinal trocado"),
    (D::CodeLost, "código: um sinal perdido"),
    (D::CodeAdded, "código: um sinal a mais"),
    (D::TotalChanged, "total: um sinal trocado"),
    (D::TotalLost, "total: um sinal perdido"),
    (D::TotalAdded, "total: um sinal a mais"),
    (D::TotalGlued, "total colado à raridade"),
    (D::RarityGlued, "raridade colada ao número"),
    (D::LangGlued, "código colado ao idioma"),
    (
        D::SignChanged,
        "ponto entre o código e o idioma lido como outro sinal",
    ),
    (D::SlashLost, "barra perdida"),
    (D::LinesJoined, "linhas juntas"),
    (D::LinesSplit, "um pedaço por linha"),
    (D::CutLeft, "rodapé cortado à esquerda"),
    (D::CutRight, "rodapé cortado à direita"),
    (D::NoSecondLine, "sem a linha do código"),
    (D::NameChanged, "nome a uma letra"),
    (D::FirstCutLeft, "linha do número cortada à esquerda"),
    (D::FirstCutRight, "linha do número cortada à direita"),
    (D::SecondCutLeft, "linha do código cortada à esquerda"),
    (D::SecondCutRight, "linha do código cortada à direita"),
    (D::YearAfter, "ano depois do número"),
    (D::YearBefore, "ano antes do número"),
    (D::Portuguese, "nome em português, impressão que o tem"),
    (
        D::PortugueseOfOther,
        "nome em português, rodapé de impressão sem português",
    ),
    (D::TwoChanged, "número: dois algarismos trocados"),
    (
        D::TwoChangedTwice,
        "dois quadros, os mesmos dois algarismos trocados",
    ),
    (
        D::NumberChangedTwice,
        "dois quadros, o mesmo sinal trocado no número",
    ),
    (
        D::NumberLostTwice,
        "dois quadros, o mesmo sinal perdido no número",
    ),
    (
        D::CodeChangedTwice,
        "dois quadros, o mesmo sinal trocado no código",
    ),
    (
        D::TwoFootersPerFrame,
        "dois quadros, cada um com o rodapé certo e um errado",
    ),
    (D::NumberTwiceInLine, "número certo e errado na mesma linha"),
    (
        D::OtherInTheMiddle,
        "quadro de outra carta entre dois certos",
    ),
    (
        D::NameOfOther,
        "nome de um quadro, rodapé de outra carta no seguinte",
    ),
    (
        D::NameOfOtherPrint,
        "nome de um quadro, rodapé de outra impressão da carta no seguinte",
    ),
    (
        D::OtherPrintTwice,
        "rodapé certo sem o nome, e outra impressão da carta em dois quadros",
    ),
    (
        D::OtherPrintAfterNumber,
        "só os algarismos do número, e outra impressão da carta em dois quadros",
    ),
    (
        D::OtherPrintAfterSlash,
        "número sem o total, e outra impressão da carta em dois quadros",
    ),
    (
        D::OtherPrintAfterCutTotal,
        "total sem o último algarismo, e outra impressão da carta em dois quadros",
    ),
    (D::Token, "ficha igual à carta"),
    (D::TokenWithoutLetter, "ficha igual à carta, sem o T"),
    (D::TokenWithoutFooter, "ficha igual à carta, sem o rodapé"),
    (D::NameOnly, "só o nome"),
    (D::Bare, "três algarismos sozinhos"),
    (D::BareChanged, "três algarismos sozinhos: um trocado"),
    (D::BareTwoChanged, "três algarismos sozinhos: dois trocados"),
    (D::Long, "quatro algarismos sozinhos"),
    (D::LongChanged, "quatro algarismos sozinhos: um trocado"),
    (
        D::LongTwoChanged,
        "quatro algarismos sozinhos: dois trocados",
    ),
    (D::LongLost, "quatro algarismos sozinhos: um perdido"),
    (D::LongAdded, "três algarismos sozinhos: um a mais"),
    (D::NameCost, "custo grudado no nome"),
    (D::NameCostOnly, "custo grudado no nome, sem rodapé"),
    (D::NameCut, "nome sem as últimas palavras, sem rodapé"),
    (
        D::NameCutCost,
        "nome sem as últimas palavras e com o custo, sem rodapé",
    ),
    (
        D::NumberedCost,
        "nome que acaba em número, com o custo, sem rodapé",
    ),
    (
        D::NumberedCut,
        "nome que acaba em número, sem o número nem rodapé",
    ),
    (
        D::NumberedLost,
        "nome que acaba em número, com um algarismo perdido, sem rodapé",
    ),
    (
        D::NumberedChanged,
        "nome que acaba em número, com um algarismo trocado, sem rodapé",
    ),
    (D::Proxy, "PROXY: rodapé moderno em dois quadros"),
    (D::ProxyOnce, "PROXY: rodapé moderno num quadro de três"),
    (
        D::OtherBesideOnce,
        "original antiga, rodapé moderno de outra carta num quadro",
    ),
    (
        D::OtherBesideTwice,
        "original antiga, rodapé moderno de outra carta em dois quadros",
    ),
    (
        D::OtherGluedTwice,
        "original antiga, linha do código de outra carta no mesmo recorte, em dois quadros",
    ),
];

/// O que está na câmera.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Truth {
    /// A impressão do rodapé.
    Print,
    /// Uma ficha: entrar é sempre errado, e a pergunta tem de dizer que pode ser ficha.
    Token,
    /// Uma impressão em português da mesma carta, que não é a do rodapé.
    Portuguese,
}

impl Damage {
    fn truth(self) -> Truth {
        match self {
            D::Token | D::TokenWithoutLetter | D::TokenWithoutFooter => Truth::Token,
            D::PortugueseOfOther => Truth::Portuguese,
            _ => Truth::Print,
        }
    }
}

const DIGITS: &str = "0123456789";
/// O que o leitor dá no lugar do ponto, na foto escura ou sem foco.
const MISREAD: &str = "=+±≠>，/";
const SIGNS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";

fn changed(text: &str, signs: &str, dice: &mut Dice) -> String {
    let at = dice.below(text.chars().count());
    let old = text.chars().nth(at);
    let mut new = dice.sign(signs);
    while Some(new) == old {
        new = dice.sign(signs);
    }
    let all = text.chars().enumerate();
    all.map(|(place, sign)| if place == at { new } else { sign })
        .collect()
}

/// Dois lugares diferentes.
fn two_changed(text: &str, dice: &mut Dice) -> String {
    let differ = |one: &str| {
        one.chars()
            .zip(text.chars())
            .filter(|(a, b)| a != b)
            .count()
    };
    let mut new = changed(text, DIGITS, dice);
    while differ(&new) < 2 {
        new = changed(&new, DIGITS, dice);
    }
    new
}

fn cut(line: &str, is_left: bool, gone: usize) -> String {
    let left = line.chars().count().saturating_sub(gone);
    if is_left {
        line.chars().skip(gone).collect()
    } else {
        line.chars().take(left).collect()
    }
}

fn lost(text: &str, dice: &mut Dice) -> String {
    let at = dice.below(text.chars().count());
    let all = text.chars().enumerate();
    all.filter(|(place, _)| *place != at)
        .map(|(_, sign)| sign)
        .collect()
}

fn added(text: &str, signs: &str, dice: &mut Dice) -> String {
    let mut all: Vec<char> = text.chars().collect();
    all.insert(dice.below(all.len() + 1), dice.sign(signs));
    all.into_iter().collect()
}

/// Um quadro: o nome e os recortes do rodapé.
type Shot = (String, Vec<Vec<String>>);

/// Os quadros com este estrago. `None` se ele não cabe nesta impressão.
#[expect(clippy::too_many_lines, reason = "um caso para cada estrago")]
fn shots(
    right: &Text,
    other: &Text,
    sister: Option<&Text>,
    damage: Damage,
    dice: &mut Dice,
) -> Option<Vec<Shot>> {
    let shot = |text: &Text| (text.name.clone(), vec![text.lines()]);
    let with = |change: &dyn Fn(&mut Text)| {
        let mut text = right.clone();
        change(&mut text);
        text
    };
    let lines = |lines: Vec<String>| vec![(right.name.clone(), vec![lines])];
    let number = |number: String| with(&|text| text.number.clone_from(&number));
    let code = |code: String| with(&|text| text.code.clone_from(&code));
    let total = |total: String| with(&|text| text.total = Some(total.clone()));
    let has_code = (!right.code.is_empty()).then_some(());
    Some(match damage {
        D::None => vec![shot(right)],
        D::NumberChanged => vec![shot(&number(changed(&right.number, DIGITS, dice)))],
        D::NumberLost => vec![shot(&number(lost(&right.number, dice)))],
        D::NumberAdded => vec![shot(&number(added(&right.number, DIGITS, dice)))],
        D::NumberAlike => {
            let alike = right.number.replace('0', "O").replace('1', "I");
            (alike != right.number).then_some(())?;
            vec![shot(&number(alike))]
        }
        D::CodeChanged => {
            has_code?;
            vec![shot(&code(changed(&right.code, SIGNS, dice)))]
        }
        D::CodeLost => {
            has_code?;
            vec![shot(&code(lost(&right.code, dice)))]
        }
        D::CodeAdded => {
            has_code?;
            vec![shot(&code(added(&right.code, SIGNS, dice)))]
        }
        D::TotalChanged => vec![shot(&total(changed(right.total.as_ref()?, DIGITS, dice)))],
        D::TotalLost => vec![shot(&total(lost(right.total.as_ref()?, dice)))],
        D::TotalAdded => vec![shot(&total(added(right.total.as_ref()?, DIGITS, dice)))],
        D::TotalGlued => {
            right.total.as_ref()?;
            let mut all = right.lines();
            all[0] = all[0].replace(' ', "");
            lines(all)
        }
        D::RarityGlued => {
            right.total.is_none().then_some(())?;
            let mut all = right.lines();
            all[0] = all[0].replace(' ', "");
            lines(all)
        }
        D::LangGlued => {
            has_code?;
            let mut all = right.lines();
            all[1] = format!("{}{}", right.code, right.lang);
            lines(all)
        }
        D::SignChanged => {
            has_code?;
            let mut all = right.lines();
            all[1] = all[1].replace('•', &dice.sign(MISREAD).to_string());
            lines(all)
        }
        D::SlashLost => {
            right.total.as_ref()?;
            let mut all = right.lines();
            all[0] = all[0].replace('/', " ");
            lines(all)
        }
        D::LinesJoined => {
            has_code?;
            lines(vec![right.lines().join(" ")])
        }
        D::LinesSplit => {
            let all = right.lines().join(" ");
            lines(all.split(' ').map(str::to_owned).collect())
        }
        D::CutLeft | D::CutRight => {
            let most = right.lines()[0].chars().count();
            let gone = 1 + dice.below(most - 1);
            let is_left = damage == D::CutLeft;
            lines(
                right
                    .lines()
                    .iter()
                    .map(|line| cut(line, is_left, gone))
                    .collect(),
            )
        }
        D::FirstCutLeft | D::FirstCutRight | D::SecondCutLeft | D::SecondCutRight => {
            let mut all = right.lines();
            let at = usize::from(matches!(damage, D::SecondCutLeft | D::SecondCutRight));
            let line = all.get_mut(at)?;
            let gone = 1 + dice.below(line.chars().count() - 1);
            let is_left = matches!(damage, D::FirstCutLeft | D::SecondCutLeft);
            *line = cut(line, is_left, gone);
            lines(all)
        }
        D::YearAfter | D::YearBefore => {
            let mut all = right.lines();
            all[0] = if damage == D::YearAfter {
                format!("{} 2026", all[0])
            } else {
                format!("2026 {}", all[0])
            };
            lines(all)
        }
        D::Portuguese | D::PortugueseOfOther => {
            let (name, is_its) = right.portuguese.as_ref()?;
            (*is_its == (damage == D::Portuguese)).then_some(())?;
            let text = with(&|text| {
                text.name.clone_from(name);
                text.lang = "PT";
            });
            vec![shot(&text)]
        }
        D::TwoChanged => vec![shot(&number(two_changed(&right.number, dice)))],
        D::TwoChangedTwice => vec![shot(&number(two_changed(&right.number, dice))); 2],
        D::NoSecondLine => {
            has_code?;
            lines(vec![right.lines().swap_remove(0)])
        }
        D::NameChanged => {
            let letters = "abcdefghijklmnopqrstuvwxyz";
            let name = match dice.below(3) {
                0 => changed(&right.name, letters, dice),
                1 => lost(&right.name, dice),
                _ => added(&right.name, letters, dice),
            };
            vec![shot(&with(&|text| text.name.clone_from(&name)))]
        }
        D::NumberChangedTwice => {
            vec![shot(&number(changed(&right.number, DIGITS, dice))); 2]
        }
        D::NumberLostTwice => vec![shot(&number(lost(&right.number, dice))); 2],
        D::CodeChangedTwice => {
            has_code?;
            vec![shot(&code(changed(&right.code, SIGNS, dice))); 2]
        }
        D::TwoFootersPerFrame => {
            let wrong = number(changed(&right.number, DIGITS, dice));
            vec![(right.name.clone(), vec![wrong.lines(), right.lines()]); 2]
        }
        D::NumberTwiceInLine => {
            let wrong = number(changed(&right.number, DIGITS, dice));
            let mut all = right.lines();
            all[0] = format!("{} {}", wrong.lines()[0], all[0]);
            lines(all)
        }
        D::OtherInTheMiddle => vec![shot(right), shot(other), shot(right)],
        D::NameOfOther => vec![
            (right.name.clone(), Vec::new()),
            (String::new(), vec![other.lines()]),
        ],
        D::NameOfOtherPrint => vec![
            (right.name.clone(), Vec::new()),
            (String::new(), vec![sister?.lines()]),
        ],
        D::OtherPrintTwice => {
            let sister = shot(sister?);
            let own = (String::new(), vec![right.lines()]);
            vec![own, sister.clone(), sister]
        }
        D::OtherPrintAfterNumber | D::OtherPrintAfterSlash | D::OtherPrintAfterCutTotal => {
            let sister = shot(sister?);
            let text = match (damage, &right.total) {
                (D::OtherPrintAfterNumber, _) => right.number.clone(),
                (D::OtherPrintAfterSlash, Some(_)) => format!("{}/", right.number),
                (_, Some(total)) => format!("{}/{}", right.number, cut(total, false, 1)),
                (_, None) => return None,
            };
            let own = (right.name.clone(), vec![vec![text]]);
            vec![own, sister.clone(), sister]
        }
        D::Token => vec![shot(&with(&|text| text.rarity = 'T'))],
        D::TokenWithoutLetter => {
            let gone = |line: String| line.replace(" T", "").replace("T ", "");
            let token = with(&|text| text.rarity = 'T');
            let mut all = token.lines();
            all[0] = gone(all[0].clone());
            lines(all)
        }
        D::TokenWithoutFooter | D::NameOnly => vec![(right.name.clone(), Vec::new())],
        D::Bare | D::BareChanged | D::BareTwoChanged => {
            // Só onde a edição não traz total, de 2014 a 2022.
            let is_bare = !right.has_total && right.total.is_some() && !right.code.is_empty();
            if !is_bare || right.number.len() != 3 {
                return None;
            }
            let number = match damage {
                D::BareChanged => changed(&right.number, DIGITS, dice),
                D::BareTwoChanged => two_changed(&right.number, dice),
                _ => right.number.clone(),
            };
            lines(vec![right.lines()[1].clone(), number])
        }
        D::Long | D::LongChanged | D::LongTwoChanged | D::LongLost | D::LongAdded => {
            let bare = right.number.trim_start_matches('0');
            let length = if damage == D::LongAdded { 3 } else { 4 };
            if right.has_total || right.code.is_empty() || bare.len() != length {
                return None;
            }
            let number = match damage {
                D::LongChanged => changed(bare, DIGITS, dice),
                D::LongTwoChanged => two_changed(bare, dice),
                D::LongLost => lost(bare, dice),
                D::LongAdded => added(bare, DIGITS, dice),
                _ => bare.to_owned(),
            };
            lines(vec![right.lines()[1].clone(), number])
        }
        D::NameCost => {
            let name = format!("{} {}", right.name, dice.below(9) + 1);
            vec![(name, vec![right.lines()])]
        }
        D::Proxy | D::ProxyOnce => {
            let old = if damage == D::Proxy { 0 } else { 2 };
            let proxy = with(&|text| text.code.clone_from(&right.printed));
            let mut all = vec![shot(&proxy)];
            all.extend(vec![shot(right); old]);
            all
        }
        D::OtherBesideOnce | D::OtherBesideTwice | D::OtherGluedTwice => {
            let mut beside = other.clone();
            beside.code.clone_from(&other.printed);
            let crops = if damage == D::OtherGluedTwice {
                vec![[right.lines(), beside.lines()[1..].to_vec()].concat()]
            } else {
                vec![right.lines(), beside.lines()]
            };
            let both = (right.name.clone(), crops);
            if damage == D::OtherBesideOnce {
                vec![both, shot(right), shot(right)]
            } else {
                vec![both; 2]
            }
        }
        _ => vec![(name_damaged(&right.name, damage, dice)?, Vec::new())],
    })
}

/// O nome com o custo grudado, cortado, ou com o número do fim estragado.
fn name_damaged(name: &str, damage: Damage, dice: &mut Dice) -> Option<String> {
    let cost = dice.below(9) + 1;
    if matches!(damage, D::NameCut | D::NameCutCost) {
        let words: Vec<_> = name.split(' ').collect();
        let gone = words.len().checked_sub(1).filter(|most| *most > 0)?;
        let left = words[..=dice.below(gone)].join(" ");
        return Some(if damage == D::NameCut {
            left
        } else {
            format!("{left} {cost}")
        });
    }
    if damage == D::NameCostOnly {
        return Some(format!("{name} {cost}"));
    }
    let (start, number) = name.rsplit_once(' ')?;
    if !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(match damage {
        D::NumberedCost => format!("{name} {cost}"),
        D::NumberedCut => start.to_owned(),
        D::NumberedLost => format!("{start} {}", lost(number, dice)),
        _ => format!("{start} {}", changed(number, DIGITS, dice)),
    })
}

fn frame(seq: u64, (name, crops): &Shot) -> FrameText {
    let line = |text: &String, top: f32| TextLine {
        text: text.clone(),
        area: [0.05, top, 0.5, top + 0.01],
        confidence: None,
    };
    let crop = |lines: &Vec<String>| {
        let tops = (0_u8..).map(|at| 0.9 + f32::from(at) * 0.01);
        lines
            .iter()
            .zip(tops)
            .map(|(text, top)| line(text, top))
            .collect()
    };
    FrameText {
        seq,
        at_ms: 1_000 + 200 * seq,
        name: vec![line(name, 0.05)],
        footers: crops.iter().map(crop).collect(),
        only_denies: false,
    }
}

/// Um erro que já se conhece e que as regras deixam ficar.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Known {
    /// Duas cópias da mesma carta na mesma leitura, de edições com o mesmo número. A primeira não
    /// mostrou o código, e entrou a segunda, que se leu inteira. Quem as separa é a imagem.
    SwappedCopy,
    /// Os mesmos dois algarismos errados em dois quadros, e o número que se leu é o de outra versão
    /// da carta na mesma edição.
    SameTwoDigits,
}

const KNOWN: [(Known, &str); 2] = [
    (Known::SwappedCopy, "troca de cópia com o mesmo número"),
    (
        Known::SameTwoDigits,
        "os mesmos dois algarismos errados em dois quadros",
    ),
];

/// O que se ensaia: a impressão da câmera, a outra da carta que se sorteou, e o que se leu.
#[derive(Clone, Copy)]
struct Scene<'a> {
    damage: Damage,
    right: &'a Print,
    sister: &'a Print,
    shots: &'a [Shot],
}

impl Scene<'_> {
    /// Esta entrada errada é das conhecidas? Cada condição pede o estrago e o que entrou: o mesmo
    /// estrago com outra resposta errada é caso novo.
    fn known(&self, entered: &Print) -> Option<Known> {
        let right = self.right;
        let is_same_set = entered.printed_set == right.printed_set;
        if entered.card != right.card {
            return None;
        }
        match self.damage {
            D::OtherPrintTwice
            | D::OtherPrintAfterNumber
            | D::OtherPrintAfterSlash
            | D::OtherPrintAfterCutTotal => {
                let is_second =
                    (&entered.set, &entered.number) == (&self.sister.set, &self.sister.number);
                let is_same_number = entered.printed_number == right.printed_number;
                (is_second && is_same_number && !is_same_set).then_some(Known::SwappedCopy)
            }
            // Nos números sozinhos há regra contra isto, e por isso eles não estão aqui.
            D::TwoChanged | D::TwoChangedTwice => {
                let padded = |print: &Print| format!("{:0>4}", print.printed_number);
                let (one, other) = (padded(entered), padded(right));
                let apart = one.chars().zip(other.chars()).filter(|(a, b)| a != b);
                let is_two = one.len() == other.len() && apart.count() == 2;
                let is_read = |(_, crops): &Shot| {
                    let mut lines = crops.iter().flatten();
                    lines.any(|line| {
                        let mut words = line.split(|sign: char| !sign.is_ascii_digit());
                        words.any(|word| !word.is_empty() && format!("{word:0>4}") == one)
                    })
                };
                let is_known = is_same_set && is_two && self.shots.iter().all(is_read);
                is_known.then_some(Known::SameTwoDigits)
            }
            _ => None,
        }
    }
}

#[derive(Default)]
struct Tally {
    right: u32,
    asked: u32,
    asked_without: u32,
    silent: u32,
    wrong: u32,
    /// Entrou errado em alguma das ordens dos quadros.
    early: u32,
    /// Os erros de [`KNOWN`], fora dos de cima, e em quantos ensaios vieram em alguma das ordens.
    known: [u32; 2],
    known_early: [u32; 2],
    /// Deu a marca de proxy como certa, em alguma ordem dos quadros.
    marked: u32,
    /// Perguntou só por causa dela, ou a deu como dúvida, em alguma ordem.
    doubted: u32,
    /// Entrou sem marca nenhuma, em alguma ordem.
    unmarked: u32,
    /// Na pergunta da impressão, a certa é a primeira, a segunda, outra da lista, ou nenhuma.
    places: [u32; 4],
    /// A decisão deu a primeira como a mais provável: quantas eram, e quantas não.
    likely: [u32; 2],
    examples: Vec<String>,
}

impl Tally {
    fn total(&self) -> u32 {
        self.right
            + self.asked
            + self.asked_without
            + self.silent
            + self.wrong
            + self.known.iter().sum::<u32>()
    }

    fn join(&mut self, other: Self) {
        self.right += other.right;
        self.asked += other.asked;
        self.asked_without += other.asked_without;
        self.silent += other.silent;
        self.wrong += other.wrong;
        self.early += other.early;
        for at in 0..KNOWN.len() {
            self.known[at] += other.known[at];
            self.known_early[at] += other.known_early[at];
        }
        self.marked += other.marked;
        self.doubted += other.doubted;
        self.unmarked += other.unmarked;
        for (sum, one) in self.places.iter_mut().zip(other.places) {
            *sum += one;
        }
        for (sum, one) in self.likely.iter_mut().zip(other.likely) {
            *sum += one;
        }
        self.examples.extend(other.examples);
        self.examples.truncate(EXAMPLES);
    }
}

type Tallies = BTreeMap<(Way, Damage), Tally>;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Way {
    Printing,
    Name,
}

const WAYS: [(Way, &str); 2] = [
    (Way::Printing, "Modo da impressão"),
    (Way::Name, "Modo do nome"),
];

/// Por que se pergunta sem estrago nenhum, e quantas impressões de cada época.
type Reasons = BTreeMap<String, [u32; 3]>;

const ERAS: [&str; 3] = ["até jul/2014", "de 2014 a 2022", "de fev/2023 em diante"];

fn era(print: &Print) -> usize {
    let date = &*print.released_at;
    usize::from(date >= WITH_CODE) + usize::from(date >= FOUR_SIGNS)
}

fn reason(print: &Print, decision: &Decision, index: &PrintFile) -> Result<&'static str, Failure> {
    if matches!(decision.outcome, Outcome::Enter(_)) {
        return Ok("entrou");
    }
    Ok(match decision.why {
        Why::TwinPrintings => {
            let twins = index.at(&print.printed_set, &print.printed_number)?;
            let has = |kind| twins.iter().any(|twin| twin.kind == kind);
            match (has(PrintKind::Promo), has(PrintKind::Reprint)) {
                (true, true) => "mesmo rodapé: promo e The List ou parecida",
                (true, false) => "mesmo rodapé: promo",
                (false, true) => "mesmo rodapé: The List ou parecida",
                (false, false) => "mesmo rodapé: outra versão comum",
            }
        }
        Why::TwinFinishes => "só falta dizer se é foil",
        Why::NearPrinting => "outra impressão da carta a um sinal",
        Why::TokenFooter => "ficha igual",
        Why::SeveralCards => "nome de mais de uma carta",
        Why::NeedsAnotherFrame => "nome e rodapé não combinam",
        Why::FooterOfAnotherCard | Why::NameNotRead => "o nome não se reconheceu",
        Why::ApproximateFooter | Why::FooterNotInIndex => "o rodapé não se reconheceu",
        Why::NoFooter => "não se achou número no rodapé",
        Why::TotalDiffers => "o total não é o da edição",
        _ => "outro motivo",
    })
}

/// Carta com mais impressões do que isto (os terrenos básicos) não ensaia todas na amostra: cada uma
/// se compara com todas as outras, e as cinco levariam nove décimos do tempo.
const TOO_MANY: usize = 150;

/// Esta impressão entra na amostra? A de quatro algarismos entra sempre.
fn is_sampled(prints: &[Print], place: usize, one_in: usize) -> bool {
    prints.len() <= TOO_MANY
        || place.is_multiple_of(one_in)
        || has_four_digits(&prints[place].printed_number)
}

fn has_four_digits(number: &str) -> bool {
    number.len() == 4 && !number.starts_with('0') && number.bytes().all(|b| b.is_ascii_digit())
}

/// Uma parte das impressões. As outras partes ficam com as outras.
fn rehearse(
    index: &PrintFile,
    cards: &[Vec<Print>],
    translated: &Names,
    (one_in, is_only_proxy): (usize, bool),
    (part, parts): (usize, usize),
) -> Result<(Tallies, Reasons), Failure> {
    let mut all = Tallies::new();
    let mut reasons = Reasons::new();
    let mut turn = 0;
    for (at, prints) in cards.iter().enumerate() {
        for (place, print) in prints.iter().enumerate() {
            if !is_sampled(prints, place, one_in) {
                continue;
            }
            turn += 1;
            if turn % parts != part {
                continue;
            }
            let seed = u64::try_from(at * 1_000 + place)?;
            let mut dice = Dice(seed.wrapping_mul(0x2545_f491_4f6c_dd1d));
            let Some(right) = Text::new(print, translated, &mut dice) else {
                continue;
            };
            // Outra carta que também tenha rodapé que se leia.
            let other = loop {
                let prints = &cards[dice.below(cards.len())];
                let other = &prints[dice.below(prints.len())];
                if other.card != print.card
                    && let Some(text) = Text::new(other, translated, &mut dice)
                {
                    break text;
                }
            };
            let second = &prints[dice.below(prints.len())];
            let is_apart = (&second.printed_set, &second.printed_number)
                != (&print.printed_set, &print.printed_number);
            let sister = Text::new(second, translated, &mut dice).filter(|_| is_apart);
            for (damage, _) in DAMAGES {
                if is_only_proxy && damage < D::Proxy {
                    continue;
                }
                if damage.truth() == Truth::Token && !print.has_token {
                    continue;
                }
                if damage >= D::Proxy && *print.released_at >= *MODERN_FOOTER {
                    continue;
                }
                let Some(shots) = shots(&right, &other, sister.as_ref(), damage, &mut dice) else {
                    continue;
                };
                let scene = Scene {
                    damage,
                    right: print,
                    sister: second,
                    shots: &shots,
                };
                // A primeira ordem é a dos quadros.
                let mut by_order = Vec::new();
                for order in orders(shots.len()) {
                    by_order.push(answers(index, damage, &shots, &order)?);
                }
                for (at, (way, _)) in WAYS.into_iter().enumerate() {
                    let tally = all.entry((way, damage)).or_default();
                    let mut is_early = false;
                    let mut known_early = [false; 2];
                    let every = by_order.iter().filter_map(|answers| answers[at].as_ref());
                    let every: Vec<_> = every.collect();
                    count_marks(tally, &every, damage, print, &shots);
                    for (place, answers) in by_order.iter().enumerate() {
                        let mut one = Tally::default();
                        if let Some(decision) = &answers[at] {
                            count(&mut one, decision, scene);
                        }
                        is_early |= one.wrong > 0;
                        for (is_it, times) in known_early.iter_mut().zip(one.known) {
                            *is_it |= times > 0;
                        }
                        if place == 0 {
                            tally.join(one);
                        }
                    }
                    tally.early += u32::from(is_early);
                    for (sum, is_it) in tally.known_early.iter_mut().zip(known_early) {
                        *sum += u32::from(is_it);
                    }
                    if (way, damage) == (Way::Printing, D::None) {
                        let mut add = |reason: &str| {
                            reasons.entry(reason.to_owned()).or_default()[era(print)] += 1;
                        };
                        if let Some(decision) = &by_order[0][0] {
                            add(reason(print, decision, index)?);
                        }
                    }
                }
            }
        }
    }
    Ok((all, reasons))
}

/// O quadro mostra outra carta, ou outra impressão da carta?
fn is_other(damage: Damage, at: usize) -> bool {
    match damage {
        D::OtherInTheMiddle | D::NameOfOther | D::NameOfOtherPrint => at == 1,
        D::OtherPrintTwice
        | D::OtherPrintAfterNumber
        | D::OtherPrintAfterSlash
        | D::OtherPrintAfterCutTotal => at > 0,
        _ => false,
    }
}

/// A primeira resposta final de cada modo, com os quadros nesta ordem. Como na câmera, ela
/// encerra a leitura; sem ela, vale a do fim da espera. `None` se veio antes de se ver a
/// carta: a resposta é então a da outra.
fn answers(
    index: &PrintFile,
    damage: Damage,
    shots: &[Shot],
    order: &[usize],
) -> Result<Vec<Option<Decision>>, Failure> {
    let mut reading = CardReading::default();
    let mut has_own = false;
    let mut all = vec![None; WAYS.len()];
    // O que se viu num quadro só não pode vir duas vezes.
    let again = if damage == D::ProxyOnce { &[] } else { order };
    for (seq, at) in (0..).zip(order.iter().chain(again)) {
        let frame = frame(seq, &shots[*at]);
        reading.push(&frame, index);
        has_own |= !is_other(damage, *at);
        for (answer, (way, _)) in all.iter_mut().zip(WAYS) {
            if answer.is_none() {
                let decision = decide(&reading, index, way, frame.at_ms)?;
                *answer = decision.is_final.then(|| has_own.then_some(decision));
            }
        }
    }
    let end = all
        .into_iter()
        .zip(WAYS)
        .map(|(answer, (way, _))| match answer {
            Some(answer) => Ok(answer),
            None => decide(&reading, index, way, 10_000).map(Some),
        });
    end.collect()
}

fn orders(length: usize) -> Vec<Vec<usize>> {
    let Some(last) = length.checked_sub(1) else {
        return vec![Vec::new()];
    };
    let mut all = Vec::new();
    for order in orders(last) {
        for at in (0..length).rev() {
            let mut order = order.clone();
            order.insert(at, last);
            all.push(order);
        }
    }
    all
}

fn decide(
    reading: &CardReading,
    index: &PrintFile,
    way: Way,
    ms: u64,
) -> Result<Decision, Failure> {
    let limits = Limits {
        mode: if way == Way::Name {
            ScanMode::Name
        } else {
            ScanMode::Printing
        },
        set: None,
        finish: None,
        patience_ms: PATIENCE_MS,
    };
    // Índice do dia: o que o velho erra não se vê aqui.
    let today = index.updated_at();
    let now = Moment { ms, today };
    Ok(reading.decide(now, index, &limits, &[])?)
}

/// Conta a marca de proxy desta impressão nas respostas de cada ordem dos quadros.
fn count_marks(
    tally: &mut Tally,
    every: &[&Decision],
    damage: Damage,
    print: &Print,
    shots: &[Shot],
) {
    let has = |sign| {
        // A marca pode ser de outra das que se oferecem.
        let mut marks = every.iter().flat_map(|decision| &decision.proxies);
        marks.any(|mark| {
            let is_its = (&mark.set, &mark.number) == (&print.set, &print.number);
            is_its && mark.sign == sign
        })
    };
    let is_unmarked = |decision: &&Decision| {
        matches!(decision.outcome, Outcome::Enter(_)) && decision.proxies.is_empty()
    };
    let is_marked = has(ProxySign::Certain);
    tally.marked += u32::from(is_marked);
    tally.doubted += u32::from(has(ProxySign::Doubt));
    tally.unmarked += u32::from(every.iter().any(is_unmarked));
    let is_original = !matches!(damage, D::Proxy | D::ProxyOnce);
    if is_marked && is_original && tally.examples.len() < EXAMPLES {
        let label = format!("{} {} {}", print.name, print.set, print.number);
        let example = format!("{label}: original com marca certa, leu {shots:?}");
        tally.examples.push(example);
    }
}

fn count(tally: &mut Tally, decision: &Decision, scene: Scene<'_>) {
    let (truth, right, shots) = (scene.damage.truth(), scene.right, scene.shots);
    let is_right = |print: &Print| match truth {
        Truth::Portuguese => print.langs.iter().any(|lang| lang.lang == "pt"),
        _ => (&print.set, &print.number) == (&right.set, &right.number),
    };
    if let Outcome::AskPrint { prints, .. } = &decision.outcome {
        let place = prints.iter().position(is_right);
        tally.places[place.map_or(3, |place| place.min(2))] += 1;
        if decision.is_first_likely {
            tally.likely[usize::from(place != Some(0))] += 1;
        }
    }
    let (is_listed, entered) = match &decision.outcome {
        Outcome::Enter(print) => (
            is_right(print),
            Some((&print.name, &*print.set, &*print.number)),
        ),
        Outcome::EnterCard(card) => (card.card == right.card, Some((&card.name, "", ""))),
        Outcome::AskProxy(print) => (is_right(print), None),
        Outcome::AskPrint { prints, .. } => (prints.iter().any(is_right), None),
        Outcome::AskFinish { prints } => (prints.iter().any(is_right), None),
        Outcome::AskCard { cards, .. } => (cards.iter().any(|card| card.card == right.card), None),
        Outcome::NoAnswer => {
            tally.silent += 1;
            return;
        }
    };
    let is_token = truth == Truth::Token;
    match entered {
        Some(_) if is_listed && !is_token => tally.right += 1,
        Some((name, set, number)) => {
            if let Outcome::Enter(print) = &decision.outcome
                && let Some(known) = scene.known(print)
            {
                for (sum, (one, _)) in tally.known.iter_mut().zip(KNOWN) {
                    *sum += u32::from(one == known);
                }
                return;
            }
            tally.wrong += 1;
            if tally.examples.len() < EXAMPLES {
                tally.examples.push(format!(
                    "{} {} {}: leu {shots:?}, entrou {name} {set} {number} ({:?})",
                    right.name, right.set, right.number, decision.why
                ));
            }
        }
        None if is_listed && (!is_token || decision.maybe_token) => tally.asked += 1,
        None => tally.asked_without += 1,
    }
}

/// Quanto custa procurar um nome entre todos: o certo e o que tem uma letra errada.
fn time_names(index: &PrintFile, cards: &[Vec<Print>]) {
    let mut dice = Dice(7);
    let step = (cards.len() / 1_000).max(1);
    let right: Vec<_> = cards
        .iter()
        .step_by(step)
        .map(|prints| shown(&prints[0]))
        .collect();
    let wrong: Vec<_> = right
        .iter()
        .map(|name| changed(name, "abcdefghijklmnopqrstuvwxyz", &mut dice))
        .collect();
    let time = |names: &mut dyn Iterator<Item = &str>| {
        let mut all: Vec<u128> = names
            .map(|name| {
                let start = Instant::now();
                std::hint::black_box(index.names().find(name));
                start.elapsed().as_micros()
            })
            .collect();
        all.sort_unstable();
        (all[all.len() / 2], all[all.len() * 99 / 100])
    };
    let (middle, slow) = time(&mut right.iter().copied());
    println!("procurar o nome certo: {middle} µs no meio, {slow} µs em 99%");
    let (middle, slow) = time(&mut wrong.iter().map(String::as_str));
    println!("procurar o nome com uma letra errada: {middle} µs no meio, {slow} µs em 99%");
}

fn percent(part: u32, whole: u32) -> String {
    format!("{:.2}%", f64::from(part) * 100.0 / f64::from(whole.max(1)))
}

/// As erradas deste modo somadas, e as conhecidas, cada uma com a sua causa.
fn show_wrong(all: &Tallies, way: Way) {
    let tallies = || all.iter().filter(|((own, _), _)| *own == way);
    let sum = |part: &dyn Fn(&Tally) -> u32| tallies().map(|(_, tally)| part(tally)).sum::<u32>();
    let (wrong, early) = (sum(&|tally| tally.wrong), sum(&|tally| tally.early));
    println!("\n### Erradas\n");
    println!("| Causa | Entrou errado | Errado em alguma ordem |");
    println!("|---|---|---|");
    println!("| sem causa conhecida | {wrong} | {early} |");
    for (at, (_, label)) in KNOWN.iter().enumerate() {
        let (known, early) = (
            sum(&|tally| tally.known[at]),
            sum(&|tally| tally.known_early[at]),
        );
        println!("| conhecida: {label} | {known} | {early} |");
    }
}

fn show(all: &Tallies) {
    for (way, title) in WAYS {
        println!("\n## {title}\n");
        println!(
            "| Estrago | Ensaios | Entrou certo | Perguntou, com a certa | Perguntou, sem a certa | Sem resposta | Entrou errado | Errado em alguma ordem |"
        );
        println!("|---|---|---|---|---|---|---|---|");
        let tallies = DAMAGES.iter().filter_map(|(damage, label)| {
            let tally = all.get(&(way, *damage))?;
            Some((label, tally))
        });
        for (label, tally) in tallies.clone() {
            let whole = tally.total();
            println!(
                "| {label} | {whole} | {} | {} | {} | {} | {} ({}) | {} |",
                percent(tally.right, whole),
                percent(tally.asked, whole),
                percent(tally.asked_without, whole),
                percent(tally.silent, whole),
                percent(tally.wrong, whole),
                tally.wrong,
                tally.early,
            );
        }
        show_wrong(all, way);
        println!("\n### Onde está a certa, na pergunta da impressão\n");
        println!(
            "| Estrago | Primeira | Segunda | Mais abaixo | Fora | Destacada e certa | Destacada e errada |"
        );
        println!("|---|---|---|---|---|---|---|");
        for (label, tally) in tallies.clone() {
            let [first, second, later, out] = tally.places;
            let [right, wrong] = tally.likely;
            println!("| {label} | {first} | {second} | {later} | {out} | {right} | {wrong} |");
        }
        println!("\n### Proxy\n");
        println!(
            "| Estrago | Ensaios | Entrou certo | Em alguma ordem: marca certa | Dúvida | Entrou sem marca |"
        );
        println!("|---|---|---|---|---|---|");
        for (label, tally) in tallies.clone() {
            let (whole, right) = (tally.total(), tally.right);
            let (marked, doubted, unmarked) = (tally.marked, tally.doubted, tally.unmarked);
            println!("| {label} | {whole} | {right} | {marked} | {doubted} | {unmarked} |");
        }
        println!();
        for (label, tally) in tallies {
            for example in &tally.examples {
                println!("- {label}: {example}");
            }
        }
    }
}

fn explain(reasons: &Reasons) {
    println!("\n## Sem estrago nenhum, no modo da impressão\n");
    println!("| Resposta | Todas | {} |", ERAS.join(" | "));
    println!("|---|---|---|---|---|");
    let mut all: Vec<_> = reasons.iter().collect();
    all.sort_by_key(|(_, eras)| Reverse(eras.iter().sum::<u32>()));
    let whole = reasons
        .values()
        .fold([0; 3], |sum, eras| [0, 1, 2].map(|at| sum[at] + eras[at]));
    let show = |label: &str, eras: &[u32; 3]| {
        let cell = |part: u32, whole: u32| format!("{part} ({})", percent(part, whole));
        let eras_shown = [0, 1, 2].map(|at| cell(eras[at], whole[at])).join(" | ");
        let sum = cell(eras.iter().sum(), whole.iter().sum());
        println!("| {label} | {sum} | {eras_shown} |");
    };
    show("total", &whole);
    for (reason, eras) in all {
        show(reason, eras);
    }
}

/// Os nomes em português que o índice de nomes tem.
fn translated(folder: &Path) -> Result<Names, Failure> {
    let mut all = Names::new();
    for file in fs::read_dir(folder)? {
        let conn = Connection::open_with_flags(file?.path(), OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let mut select = conn.prepare(
            "SELECT lower(hex(c.oracle_id)), p.printed_name FROM printings p
             JOIN cards c ON c.id = p.card
             WHERE p.lang = 'pt' AND p.printed_name IS NOT NULL ORDER BY p.id",
        )?;
        for row in select.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))? {
            let (id, name): (String, String) = row?;
            let cuts = [0..8, 8..12, 12..16, 16..20, 20..32];
            let id = cuts.map(|cut| id.get(cut).unwrap_or_default().to_owned());
            let front = name.split(" // ").next().unwrap_or(&name);
            all.entry(id.join("-")).or_insert(front.to_owned());
        }
    }
    Ok(all)
}

fn main() -> Result<(), Failure> {
    let mut args: Vec<String> = env::args().skip(1).collect();
    let is_only_proxy = args.pop_if(|last| last == "proxy").is_some();
    let (prints, names, one_in) = match &args[..] {
        [prints, names] => (Path::new(prints), names, ONE_IN),
        [prints, names, one_in] => (Path::new(prints), names, one_in.parse::<u32>()?.max(1)),
        _ => return Err("uso: rehearsal <impressões> <pasta dos nomes> [<uma em cada>]".into()),
    };
    let translated = &translated(Path::new(names))?;
    let start = Instant::now();
    let index = PrintFile::open(prints)?;
    println!("abrir o índice: {} ms", start.elapsed().as_millis());
    let conn = Connection::open_with_flags(prints, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut cards = Vec::new();
    // As que têm ficha igual ou número de quatro algarismos são poucas: entram todas.
    let mut select = conn.prepare(
        "SELECT id FROM cards
         WHERE id % ?1 = 0 OR id IN (SELECT card FROM prints
            WHERE has_token = 1 OR number GLOB '[1-9][0-9][0-9][0-9]') ORDER BY id",
    )?;
    for card in select.query_map([one_in], |row| row.get(0))? {
        let prints = index.printings(CardNo(card?))?;
        if !prints.is_empty() {
            cards.push(prints);
        }
    }
    let whole: usize = cards.iter().map(Vec::len).sum();
    println!("{} cartas, {whole} impressões", cards.len());
    time_names(&index, &cards);
    drop(index);

    let parts = thread::available_parallelism()?.get().min(8);
    let start = Instant::now();
    let cards = &cards[..];
    let done: Vec<Result<_, Failure>> = thread::scope(|scope| {
        let work = |part| {
            // O arquivo aberto não passa de uma linha de execução para outra.
            scope.spawn(move || {
                rehearse(
                    &PrintFile::open(prints)?,
                    cards,
                    translated,
                    (usize::try_from(one_in)?, is_only_proxy),
                    (part, parts),
                )
            })
        };
        let all: Vec<_> = (0..parts).map(work).collect();
        let lost = || Err("uma parte do ensaio caiu".into());
        let all = all.into_iter();
        all.map(|part| part.join().unwrap_or_else(|_| lost()))
            .collect()
    });
    let (mut all, mut reasons) = (Tallies::new(), Reasons::new());
    for part in done {
        let (tallies, found) = part?;
        for (key, tally) in tallies {
            all.entry(key).or_default().join(tally);
        }
        for (reason, eras) in found {
            let sum = reasons.entry(reason).or_insert([0; 3]);
            *sum = [0, 1, 2].map(|at| sum[at] + eras[at]);
        }
    }
    println!("ensaio: {} s em {parts} partes", start.elapsed().as_secs());
    explain(&reasons);
    show(&all);
    Ok(())
}
