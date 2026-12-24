//! O nome lido contra os nomes de todas as cartas.

use std::collections::{BTreeMap, BTreeSet};

use super::CardNo;
use crate::text::name_key;

/// Os nomes das cartas, inteiros e de cada face, nos idiomas do índice. Fica na memória: o nome
/// lido com erro se compara com todos.
#[derive(Debug, Default)]
pub struct NameBook {
    by_key: BTreeMap<String, BTreeSet<CardNo>>,
    /// As chaves pelo número de letras.
    by_length: BTreeMap<usize, Vec<Vec<char>>>,
}

/// O que um texto pode ser.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NameMatch {
    /// As cartas com este nome, sem contar caixa, acento nem sinais.
    pub exact: BTreeSet<CardNo>,
    /// As outras de nome parecido, e quantas letras mudam. O nome cortado no fim conta como 2.
    pub near: BTreeMap<CardNo, u8>,
    /// As de nome curto, a uma letra. Só o rodapé lido por inteiro confirma uma destas.
    pub short: BTreeSet<CardNo>,
    /// As que ficam a uma letra da única parecida, e não do texto: "Alarme" parece "Alarma", e a
    /// carta pode ser "Alarmar".
    pub beside: BTreeSet<CardNo>,
}

/// Menos que isto, o texto é símbolo de mana ou sujeira. "Ow" e "X" ficam para a busca.
const SHORTEST: usize = 3;
/// O nome mais comprido que, sozinho, só vale exato: em quatro letras, uma errada já é outro.
const EXACT: usize = 4;
/// Quantas letras erradas um nome aguenta. Não foi medido.
const FARTHEST: usize = 2;

impl NameBook {
    pub fn new<'a>(names: impl IntoIterator<Item = (&'a str, CardNo)>) -> Self {
        let mut book = Self::default();
        for (name, card) in names {
            book.by_key.entry(name_key(name)).or_default().insert(card);
        }
        for key in book.by_key.keys() {
            let letters: Vec<_> = key.chars().collect();
            let same = book.by_length.entry(letters.len()).or_default();
            same.push(letters);
        }
        book
    }

    pub fn find(&self, text: &str) -> NameMatch {
        let key = name_key(text);
        let letters: Vec<_> = key.chars().collect();
        let mut found = NameMatch::default();
        if letters.len() < SHORTEST {
            return found;
        }
        if let Some(cards) = self.by_key.get(&key) {
            found.exact.clone_from(cards);
        }
        let most = if letters.len() <= 6 { 1 } else { FARTHEST };
        // Do nome exato, as vizinhas entram com qualquer tamanho: é o que faz perguntar.
        let is_exact = !found.exact.is_empty();
        let lengths = letters.len() - most..=letters.len() + most;
        let mut close = Vec::new();
        for name in self.by_length.range(lengths).flat_map(|(_, names)| names) {
            let Some(changed) = distance(&letters, name, most) else {
                continue;
            };
            let key: String = name.iter().collect();
            if is_exact || letters.len().min(name.len()) > EXACT {
                self.add_near(&mut found, &key, changed);
                if changed == 1 {
                    close.push(key);
                }
            } else if changed == 1 {
                found
                    .short
                    .extend(self.by_key.get(&key).into_iter().flatten());
            }
        }
        if !is_exact && letters.len() <= EXACT {
            return found;
        }
        // Três quintos do nome bastam para dizer qual é: o resto o reflexo levou.
        let is_start =
            |name: &String| name.starts_with(&key) && name.chars().count() * 3 <= letters.len() * 5;
        let after = self.by_key.range(key.clone()..);
        let starts = after.map(|(name, _)| name);
        for name in starts.take_while(|name| name.starts_with(&key)) {
            if is_start(name) {
                self.add_near(&mut found, name, FARTHEST);
            }
        }
        // Com mais de uma parecida já se pergunta.
        if !is_exact && found.near.len() == 1 {
            for name in close {
                // O nome existe: esta busca não chega aqui de novo.
                let around = self.find(&name);
                let near = around.near.into_iter().filter(|(_, changed)| *changed <= 1);
                let all = around.exact.into_iter().chain(near.map(|(card, _)| card));
                found
                    .beside
                    .extend(all.filter(|card| !found.near.contains_key(card)));
            }
        }
        found
    }

    fn add_near(&self, found: &mut NameMatch, name: &str, changed: usize) {
        let changed = u8::try_from(changed).unwrap_or(u8::MAX);
        for card in self.by_key.get(name).into_iter().flatten() {
            if !found.exact.contains(card) {
                let least = found.near.entry(*card).or_insert(changed);
                *least = changed.min(*least);
            }
        }
    }
}

/// Quantas letras trocar, tirar ou pôr para um virar o outro. `None` se passa de `most`.
fn distance(one: &[char], other: &[char], most: usize) -> Option<usize> {
    let mut row: Vec<usize> = (0..=other.len()).collect();
    for (at, a) in one.iter().enumerate() {
        let mut left = at + 1;
        let mut least = left;
        // `corner` é a casa da linha de cima, uma coluna antes.
        let mut corner = at;
        let mut next = Vec::with_capacity(row.len());
        next.push(left);
        for (above, b) in row.iter().skip(1).zip(other) {
            let here = (corner + usize::from(a != b)).min(above + 1).min(left + 1);
            corner = *above;
            left = here;
            least = least.min(here);
            next.push(here);
        }
        if least > most {
            return None;
        }
        row = next;
    }
    row.last().copied().filter(|changed| *changed <= most)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_that_change() {
        let count = |one: &str, other: &str| {
            let letters = |text: &str| text.chars().collect::<Vec<_>>();
            distance(&letters(one), &letters(other), 2)
        };
        assert_eq!(count("raio", "raio"), Some(0));
        assert_eq!(count("rai", "raio"), Some(1));
        assert_eq!(count("erspicaz", "perspicaz"), Some(1));
        assert_eq!(count("gatinho", "gatihno"), Some(2));
        assert_eq!(count("raio", "opt"), None);
        assert_eq!(count("", "ab"), Some(2));
        assert_eq!(count("abc", ""), None);
    }

    #[test]
    fn names_exact_near_and_cut() {
        let book = NameBook::new([
            ("Alarma", CardNo(1)),
            ("Alarmar", CardNo(2)),
            ("Rampant Growth", CardNo(3)),
            ("Crescimento Desenfreado", CardNo(3)),
            ("Fogo // Gelo", CardNo(4)),
            ("Fogo", CardNo(4)),
            ("Opt", CardNo(5)),
        ]);
        let near = |text: &str| book.find(text).near.into_iter().collect::<Vec<_>>();
        let exact = |text: &str| book.find(text).exact.into_iter().collect::<Vec<_>>();
        assert_eq!(exact("ALARMA"), [CardNo(1)]);
        assert_eq!(near("ALARMA"), [(CardNo(2), 1)]);
        assert_eq!(exact("fogo"), [CardNo(4)]);
        assert_eq!(near("fogo"), []);
        assert_eq!(near("Rampani Growlh"), [(CardNo(3), 2)]);
        assert_eq!(near("Crescimento Desen"), [(CardNo(3), 2)]);
        assert_eq!(near("Crescimento"), [], "é pouco nome");
        let found = book.find("Alarme");
        assert_eq!(found.near, BTreeMap::from([(CardNo(1), 1)]));
        assert_eq!(found.beside, BTreeSet::from([CardNo(2)]));
        assert!(book.find("Alarma").beside.is_empty(), "está em `near`");
        for nothing in ["", "2", "Op", "Optar", "Monster // Sorcerer"] {
            assert_eq!(book.find(nothing), NameMatch::default(), "{nothing}");
        }
        // Nome curto a uma letra não é parecido: só o rodapé o confirma.
        for (text, card) in [("Op1", 5), ("Fog0", 4)] {
            let short = BTreeSet::from([CardNo(card)]);
            let expected = NameMatch {
                short,
                ..NameMatch::default()
            };
            assert_eq!(book.find(text), expected, "{text}");
        }
    }

    #[test]
    fn short_names_are_exact_or_nothing() {
        let book = NameBook::new([("Raio", CardNo(1)), ("Rato", CardNo(2))]);
        let found = book.find("Raia");
        assert!(found.exact.is_empty() && found.near.is_empty());
        assert_eq!(found.short, BTreeSet::from([CardNo(1)]));
        let found = book.find("Raio");
        assert_eq!(found.exact, BTreeSet::from([CardNo(1)]));
        // A vizinha continua fazendo o modo do nome perguntar.
        assert_eq!(found.near, BTreeMap::from([(CardNo(2), 1)]));
    }
}
