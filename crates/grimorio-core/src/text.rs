//! Texto: normalização de nomes e as definições de espaço e de palavra que as
//! regras usam.

use crate::unicode::{Form, decompose};

/// Tira acentos, caixa e espaços repetidos, para comparar nomes de carta.
///
/// O índice de cartas é gravado com esta mesma regra. Por isso só saem os
/// acentos de U+0300 a U+036F: o sinal sonoro do japonês, por exemplo, fica.
pub fn normalize_name(name: &str) -> String {
    let lower = fold_accents(name);
    let mut out = String::with_capacity(lower.len());
    for word in lower.split(is_space).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

/// O nome como o índice o grava e a busca o procura: o de [`normalize_name`], com "ae" no
/// lugar de "æ", que não se separa como um acento.
pub fn search_name(name: &str) -> String {
    normalize_name(name).replace('æ', "ae")
}

/// O nome para comparar: só letras, números e sublinhados, sem acento nem caixa. Assim
/// valem iguais o apóstrofo reto e o curvo, e "Fire/Ice" e "Fire // Ice". O sublinhado
/// conta: "_____ Goblin" não é "Goblin".
pub fn name_key(name: &str) -> String {
    without_signs(&search_name(name))
}

/// O mesmo de [`name_key`], para o nome que já passou por [`search_name`].
pub fn without_signs(name: &str) -> String {
    let is_kept = |c: &char| c.is_alphanumeric() || *c == '_';
    let bare: String = name.chars().filter(is_kept).collect();
    if bare.is_empty() {
        name.to_owned()
    } else {
        bare
    }
}

/// Texto colado por engano não é nome de carta, e não vale uma pergunta. O nome mais
/// comprido tem 141 letras.
pub fn fits_a_name(text: &str) -> bool {
    text.chars().count() <= 300
}

/// Tira acentos e caixa, sem mexer nos espaços.
pub(crate) fn fold_accents(text: &str) -> String {
    let bare: String = decompose(text, Form::Canonical)
        .chars()
        .filter(|c| !matches!(c, '\u{300}'..='\u{36f}'))
        .collect();
    bare.to_lowercase()
}

/// Espaço como nas listas coladas de outros programas: inclui a marca de ordem
/// de bytes (U+FEFF) no começo de um arquivo e exclui U+0085.
pub(crate) fn is_space(c: char) -> bool {
    c == '\u{feff}' || (c != '\u{85}' && c.is_whitespace())
}

pub(crate) fn trim(text: &str) -> &str {
    text.trim_matches(is_space)
}

pub(crate) fn trim_end(text: &str) -> &str {
    text.trim_end_matches(is_space)
}

/// Linhas separadas por `\n` ou `\r\n`. Um `\r` sozinho não separa.
pub(crate) fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.split('\n').scan(text.len(), |left, line| {
        *left -= line.len();
        let last = *left == 0;
        *left = left.saturating_sub(1);
        Some(if last {
            line
        } else {
            line.strip_suffix('\r').unwrap_or(line)
        })
    })
}

/// Alguma das palavras aparece inteira em `text`? Letra ASCII sem diferença de
/// caixa; letra acentuada conta como separador.
pub(crate) fn has_word(text: &str, words: &[&str]) -> bool {
    let text = text.to_ascii_lowercase();
    let is_word = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
    words.iter().any(|word| {
        text.match_indices(word).any(|(at, _)| {
            let before = text.get(..at).and_then(|t| t.chars().next_back());
            let after = text.get(at + word.len()..).and_then(|t| t.chars().next());
            !is_word(before) && !is_word(after)
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_split_like_a_text_file() {
        let all = |t| lines(t).collect::<Vec<_>>();
        assert_eq!(all("a\r\nb\nc\r"), ["a", "b", "c\r"]);
        assert_eq!(all("a\r\n"), ["a", ""]);
        assert_eq!(all(""), [""]);
        assert_eq!(all("\r\n\r\n"), ["", "", ""]);
    }

    #[test]
    fn words_need_both_borders() {
        assert!(has_word("Duel Commander", &["commander"]));
        assert!(!has_word("commanders", &["commander"]));
        assert!(!has_word("pre_commander", &["commander"]));
        assert!(has_word("commanders commander", &["commander"]));
    }
}
