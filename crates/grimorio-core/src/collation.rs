//! Ordem alfabética de nomes de carta.
//!
//! Segue a ordem padrão do Unicode, a mesma do navegador, para as letras de A a
//! Z com qualquer acento e para Æ, Œ, Ø, Ł, Đ, Ð, ß, Þ, Ŋ e ı: primeiro as
//! letras, depois os acentos, depois a caixa. Assim "Âncora" fica ao lado de
//! "Ancora", e não depois do Z. As outras letras, latinas como Ħ e Ə ou de
//! outros alfabetos, vêm depois do Z, pela ordem dos códigos.

use std::cmp::Ordering;

use crate::unicode::{Form, decompose};

/// Espaços e sinais, na ordem em que vêm antes dos números e das letras.
const SYMBOLS: &str = "\u{9}\u{a}\u{b}\u{c}\u{d}\u{85}\u{2028}\u{2029} _-\u{2010}\u{2012}\u{2013}\u{2014}\u{2015},;:!¡?¿\u{203d}.·'\u{2039}\u{203a}\"«»()[]{}\u{2016}§¶@*/\\&#%\u{2030}\u{2031}†‡•\u{2023}\u{2027}\u{2043}\u{2032}\u{2035}\u{2038}※\u{203f}\u{2040}\u{2041}\u{2042}`´^¯¨¸°©®+±÷×<=>¬|¦~\u{2044}∞★☆♭♮♯¤¢$£¥€";

/// Acentos, na ordem de desempate.
const MARKS: [char; 18] = [
    '\u{301}', '\u{300}', '\u{306}', '\u{302}', '\u{30c}', '\u{30a}', '\u{308}', '\u{30b}',
    '\u{303}', '\u{307}', '\u{338}', '\u{327}', '\u{328}', '\u{304}', '\u{315}', '\u{309}',
    '\u{31b}', '\u{323}',
];

const PLAIN: u8 = 1;
const STROKE: u8 = 12;
const OTHER_MARK: u8 = 40;
/// Variantes que perdem para qualquer acento: ligaduras e aspas curvas.
const VARIANT: u8 = 50;

const UPPER: u8 = 2;
/// Forma de compatibilidade, como "²" ou "™".
const COMPATIBILITY: u8 = 3;

const FIRST_UNKNOWN_SYMBOL: u32 = 0x1000;
const FIRST_DIGIT: u32 = 0x20_0000;
const FIRST_LETTER: u32 = 0x20_0100;
const FIRST_OTHER: u32 = 0x30_0000;

/// Chave de ordenação de um nome. Comparar chaves dá a ordem alfabética.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct CollationKey {
    letters: Vec<u32>,
    accents: Vec<u8>,
    case: Vec<u8>,
}

impl CollationKey {
    pub fn new(text: &str) -> Self {
        let mut key = Self::default();
        for c in decompose(text, Form::Canonical).chars() {
            key.push(c, PLAIN);
        }
        key
    }

    fn weigh(&mut self, letter: u32, case: u8) {
        self.letters.push(letter);
        self.accents.push(PLAIN);
        self.case.push(case);
    }

    fn mark(&mut self, rank: u8) {
        self.accents.push(rank);
        self.case.push(PLAIN);
    }

    fn push(&mut self, c: char, case: u8) {
        if let Some(at) = SYMBOLS.chars().position(|s| s == c) {
            return self.weigh(small(at), case);
        }
        let letter_case = if c.is_uppercase() {
            case.max(UPPER)
        } else {
            case
        };
        match c {
            'a'..='z' | 'A'..='Z' => self.weigh(letter(c), letter_case),
            '0'..='9' => self.weigh(FIRST_DIGIT + u32::from(c) - u32::from('0'), case),
            // Letras que são outra com um traço, ou duas juntas.
            'ø' | 'Ø' => self.with_mark('o', letter_case, STROKE),
            'ł' | 'Ł' => self.with_mark('l', letter_case, STROKE),
            'đ' | 'Đ' => self.with_mark('d', letter_case, STROKE),
            'ð' | 'Ð' => self.with_mark('d', letter_case, VARIANT),
            'æ' | 'Æ' => self.ligature('a', 'e', letter_case),
            'œ' | 'Œ' => self.ligature('o', 'e', letter_case),
            'ß' => self.ligature('s', 's', letter_case),
            // Letras próprias, logo depois da vizinha.
            'ı' => self.weigh(letter('i') + 1, letter_case),
            'ŋ' | 'Ŋ' => self.weigh(letter('n') + 1, letter_case),
            'þ' | 'Þ' => self.weigh(letter('z') + 1, letter_case),
            '\u{2018}'..='\u{201b}' => {
                self.push('\'', case);
                self.mark(VARIANT + small_u8(u32::from(c) - 0x2018));
            }
            '\u{201c}'..='\u{201f}' => {
                self.push('"', case);
                self.mark(VARIANT + small_u8(u32::from(c) - 0x201c));
            }
            '\u{300}'..='\u{36f}' => {
                let rank = MARKS.iter().position(|m| *m == c);
                self.mark(rank.map_or(OTHER_MARK, |at| small_u8(small(at)) + PLAIN + 1));
            }
            '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{feff}' => {}
            _ if c.is_control() => {}
            _ => self.push_other(c, case),
        }
    }

    fn push_other(&mut self, c: char, case: u8) {
        let mut buffer = [0; 4];
        let parts = decompose(c.encode_utf8(&mut buffer), Form::Compatibility);
        if !parts.starts_with(c) {
            for part in parts.chars() {
                self.push(part, COMPATIBILITY);
            }
        } else if c.is_alphanumeric() {
            self.weigh(FIRST_OTHER + u32::from(c), case);
        } else {
            self.weigh(FIRST_UNKNOWN_SYMBOL + u32::from(c), case);
        }
    }

    fn with_mark(&mut self, base: char, case: u8, rank: u8) {
        self.weigh(letter(base), case);
        self.mark(rank);
    }

    fn ligature(&mut self, first: char, second: char, case: u8) {
        self.with_mark(first, case, VARIANT);
        self.weigh(letter(second), case);
    }
}

/// Compara dois nomes na ordem alfabética. Para ordenar uma lista, guarde a
/// [`CollationKey`] de cada nome em vez de chamar esta função a cada par.
pub fn compare_names(a: &str, b: &str) -> Ordering {
    CollationKey::new(a).cmp(&CollationKey::new(b))
}

/// Peso de uma letra de A a Z, com folga para as vizinhas próprias.
fn letter(c: char) -> u32 {
    FIRST_LETTER + (u32::from(c.to_ascii_lowercase()) - u32::from('a')) * 2
}

fn small(at: usize) -> u32 {
    u32::try_from(at).unwrap_or(u32::MAX)
}

fn small_u8(at: u32) -> u8 {
    u8::try_from(at).unwrap_or(u8::MAX)
}
