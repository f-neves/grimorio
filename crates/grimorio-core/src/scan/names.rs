//! O nome lido contra os nomes de todas as cartas.

use std::collections::{BTreeMap, BTreeSet};

use super::CardNo;
use crate::text::name_key;

/// Os nomes das cartas, inteiros e de cada face, nos idiomas do índice. Fica na memória: o nome
/// lido com erro se compara com todos.
#[derive(Debug, Default)]
pub struct NameBook {
    /// As cartas de cada nome, e o idioma em que ele é delas: o inglês, se for também em inglês.
    by_key: BTreeMap<String, BTreeMap<CardNo, &'static str>>,
    /// As chaves pelo número de letras, e que letras cada uma tem.
    by_length: BTreeMap<usize, Vec<(u64, Vec<char>)>>,
    /// As chaves em fila, uma por linha, para achar um nome dentro de outro.
    all: String,
    /// As chaves dos nomes que trazem algum de [`SIGNS`], e quais.
    signed: BTreeSet<(String, &'static str)>,
    /// As cartas que têm nome próprio num idioma que não é o inglês.
    translated: BTreeSet<(CardNo, &'static str)>,
}

/// O que um texto pode ser.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NameMatch {
    /// As cartas com este nome, sem contar caixa, acento nem sinais, fora "&" e "//".
    pub exact: BTreeSet<CardNo>,
    /// As outras de nome parecido, e quantas letras mudam. O nome cortado no fim conta como 2.
    pub near: BTreeMap<CardNo, u8>,
    /// As de nome curto, a uma letra. Só o rodapé lido por inteiro confirma uma destas.
    pub short: BTreeSet<CardNo>,
    /// As que ficam a uma letra da única parecida, e não do texto: "Alarme" parece "Alarma", e a
    /// carta pode ser "Alarmar".
    pub beside: BTreeSet<CardNo>,
    /// Os nomes que serviram a cada carta, pela [`name_key`]: só os mais perto do texto. Quem lê
    /// "Ponderar" não leu "Ponder".
    pub keys: BTreeMap<CardNo, BTreeSet<String>>,
}

/// Menos que isto, o texto é símbolo de mana ou sujeira. "Ow" e "X" ficam para a busca.
const SHORTEST: usize = 3;
/// O nome mais comprido que, sozinho, só vale exato: em quatro letras, uma errada já é outro.
const EXACT: usize = 4;
/// Quantas letras erradas um nome aguenta. Não foi medido.
const FARTHEST: usize = 2;

impl NameBook {
    /// O nome, a carta e o idioma, como em [`super::LANGS`].
    pub fn new<'a>(names: impl IntoIterator<Item = (&'a str, CardNo, &'static str)>) -> Self {
        let mut book = Self::default();
        for (name, card, lang) in names {
            let key = name_key(name);
            let signs = signs_of(name).map(|sign| (key.clone(), sign));
            book.signed.extend(signs);
            let cards = book.by_key.entry(key).or_default();
            let known = cards.entry(card).or_insert(lang);
            if lang == "en" {
                *known = lang;
            } else {
                book.translated.insert((card, lang));
            }
        }
        for key in book.by_key.keys() {
            book.all.push_str(key);
            book.all.push('\n');
            let letters: Vec<_> = key.chars().collect();
            let same = book.by_length.entry(letters.len()).or_default();
            same.push((letters_of(&letters), letters));
        }
        book
    }

    /// O idioma em que este nome, pela [`name_key`], é o desta carta.
    pub(super) fn lang(&self, card: CardNo, key: &str) -> Option<&'static str> {
        self.by_key.get(key)?.get(&card).copied()
    }

    /// O idioma deste nome, se é de um só. O inglês não diz nada na carta sem nome próprio em
    /// português: ou é o mesmo nos dois, ou o índice não sabe.
    pub(super) fn only_lang(&self, card: CardNo, key: &str) -> Option<&'static str> {
        let lang = self.lang(card, key)?;
        (lang != "en" || self.translated.contains(&(card, "pt"))).then_some(lang)
    }

    /// Este nome da carta pode estar numa impressão deste idioma? O inglês pode, se a carta não tem
    /// nome próprio nele: ou é o mesmo, ou o índice não sabe.
    pub(super) fn is_spoken_in(&self, card: CardNo, key: &str, lang: &'static str) -> bool {
        match self.lang(card, key) {
            Some("en") => !self.translated.contains(&(card, lang)),
            Some(own) => own == lang,
            None => true,
        }
    }

    /// As cartas com este nome exato, ainda que curto demais para se procurar pelo que a câmera leu.
    pub fn named(&self, name: &str) -> impl Iterator<Item = CardNo> {
        self.cards(&name_key(name))
    }

    fn cards(&self, key: &str) -> impl Iterator<Item = CardNo> + use<'_> {
        let cards = self.by_key.get(key).into_iter();
        cards.flat_map(|cards| cards.keys().copied())
    }

    /// As cartas de cujo nome este pode ser o que sobrou, em qualquer letra: o começo, o fim, o meio,
    /// ou as duas pontas sem o meio. E de quantas letras é o nome mais curto de cada uma.
    pub(super) fn wholes(&self, key: &str) -> BTreeMap<CardNo, usize> {
        let mut found = BTreeMap::new();
        let Some(first) = key.chars().next() else {
            return found;
        };
        if key.chars().count() < SHORTEST {
            return found;
        }
        let mut add = |whole: &str| {
            let length = whole.chars().count();
            for card in self.cards(whole).filter(|_| whole != key) {
                let shortest = found.entry(card).or_insert(length);
                *shortest = length.min(*shortest);
            }
        };
        let mut from = 0;
        while let Some(at) = self.all[from..].find(key).map(|at| from + at) {
            let end = at + key.len();
            let start = self.all[..at].rfind('\n').map_or(0, |at| at + 1);
            let stop = self.all[end..].find('\n');
            let stop = stop.map_or(self.all.len(), |at| end + at);
            add(&self.all[start..stop]);
            from = stop;
        }
        // "War Great Hammer" sem o meio é "War Hammer".
        let same = |one: (u8, u8)| one.0 == one.1;
        let after = self.by_key.range(key[..first.len_utf8()].to_owned()..);
        let after = after.map(|(name, _)| name);
        for name in after.take_while(|name| name.starts_with(first)) {
            let ahead = name.bytes().zip(key.bytes()).take_while(|one| same(*one));
            let behind = name.bytes().rev().zip(key.bytes().rev());
            let behind = behind.take_while(|one| same(*one));
            if name.len() > key.len() && ahead.count() + behind.count() >= key.len() {
                add(name);
            }
        }
        found
    }

    /// Este nome da carta, com uma letra trocada, a mais ou a menos, pode ser um pedaço do de outra?
    /// "Tempest Hart" é o "Tempest Harvester" cortado, com o "v" lido "t".
    pub(super) fn is_near_piece(&self, key: &str, card: CardNo) -> bool {
        // Um erro só deixa inteira uma das metades.
        let read: Vec<char> = key.chars().collect();
        let (first, second) = read.split_at(read.len() / 2);
        let is_whole = |name: &str| name != key && self.cards(name).any(|other| other != card);
        let reversed = |part: &[char]| -> Vec<char> { part.iter().rev().copied().collect() };
        let back = reversed(first);
        for (half, is_first) in [(first, true), (second, false)] {
            let half: String = half.iter().collect();
            let mut from = 0;
            while let Some(at) = self.all[from..].find(&half).map(|at| from + at) {
                let end = at + half.len();
                let start = self.all[..at].rfind('\n').map_or(0, |at| at + 1);
                let stop = self.all[end..].find('\n');
                let stop = stop.map_or(self.all.len(), |at| end + at);
                let is_near = if is_first {
                    matched(second, &self.all[end..stop].chars()).1 >= second.len()
                } else {
                    matched(&back, &self.all[start..at].chars().rev()).1 >= back.len()
                };
                if is_near && is_whole(&self.all[start..stop]) {
                    return true;
                }
                from = at + half.chars().next().map_or(1, char::len_utf8);
            }
        }
        // Sem o meio, com o erro de um lado ou do outro.
        let back = reversed(&read);
        let mut names = self.by_key.keys().filter(|name| name.len() > key.len());
        names.any(|name| {
            let (start, near_start) = matched(&read, &name.chars());
            let (end, near_end) = matched(&back, &name.chars().rev());
            (near_start + end).max(start + near_end) >= read.len() && is_whole(name)
        })
    }

    /// O texto sem o custo que veio grudado no fim: "Quiet Harbor 3". Só se ele inteiro não é nome
    /// nem pedaço do nome de carta nenhuma, e sem o custo é nome: "Pain 10" pode ser "Pain 101".
    pub(super) fn without_cost<'a>(&self, text: &'a str) -> &'a str {
        let Some((name, cost)) = text.trim_end().rsplit_once(char::is_whitespace) else {
            return text;
        };
        let is_cost = cost.len() <= 2 && cost.bytes().all(|b| b.is_ascii_digit());
        if !is_cost || !self.by_key.contains_key(&name_key(name)) {
            return text;
        }
        let whole = name_key(text);
        if self.by_key.contains_key(&whole) || !self.wholes(&whole).is_empty() {
            text
        } else {
            name
        }
    }

    pub fn find(&self, text: &str) -> NameMatch {
        let key = name_key(text);
        let letters: Vec<_> = key.chars().collect();
        let mut found = NameMatch::default();
        if letters.len() < SHORTEST {
            return found;
        }
        // "War & Hammer" não é o "War Hammer": o sinal pode ser o que se leu de uma palavra.
        if signs_of(text).all(|sign| self.signed.contains(&(key.clone(), sign))) {
            found.exact = self.cards(&key).collect();
        }
        self.add_keys(&mut found, &key);
        let most = if letters.len() <= 6 { 1 } else { FARTHEST };
        // Do nome exato, as vizinhas entram com qualquer tamanho: é o que faz perguntar.
        let is_exact = !found.exact.is_empty();
        let lengths = letters.len() - most..=letters.len() + most;
        let mut close = Vec::new();
        let mask = letters_of(&letters);
        for (other, name) in self.by_length.range(lengths).flat_map(|(_, names)| names) {
            // Cada letra errada muda no máximo duas da conta. Quase todos param aqui.
            if (mask ^ other).count_ones() as usize > 2 * most {
                continue;
            }
            let Some(changed) = distance(&letters, name, most) else {
                continue;
            };
            let key: String = name.iter().collect();
            let changed = changed.max(1);
            if is_exact || letters.len().min(name.len()) > EXACT {
                self.add_near(&mut found, &key, changed);
                if changed == 1 {
                    close.push(key);
                }
            } else if changed == 1 {
                found.short.extend(self.cards(&key));
                self.add_keys(&mut found, &key);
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
            // "Atowg" está a uma letra de "A-Town" e também de "Atog", que é curto.
            let short = found.short.iter().copied();
            let short = short.filter(|card| !found.near.contains_key(card));
            found.beside.extend(short);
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

    fn add_keys(&self, found: &mut NameMatch, name: &str) {
        for card in self.cards(name) {
            found.keys.entry(card).or_default().insert(name.to_owned());
        }
    }

    fn add_near(&self, found: &mut NameMatch, name: &str, changed: usize) {
        let changed = u8::try_from(changed).unwrap_or(u8::MAX);
        for card in self.cards(name) {
            let least = found.near.get(&card).copied().unwrap_or(u8::MAX);
            if found.exact.contains(&card) || changed > least {
                continue;
            }
            let keys = found.keys.entry(card).or_default();
            if changed < least {
                keys.clear();
                found.near.insert(card, changed);
            }
            keys.insert(name.to_owned());
        }
    }
}

/// Quantas destas letras o texto traz desde o começo: sem erro, e com uma trocada, a mais ou a
/// menos.
fn matched(read: &[char], text: &(impl Iterator<Item = char> + Clone)) -> (usize, usize) {
    let from = |start: usize, skip: usize| {
        let rest = read.get(start..).unwrap_or_default().iter();
        let same = rest.zip(text.clone().skip(skip));
        start + same.take_while(|(one, other)| **one == *other).count()
    };
    let same = from(0, 0);
    let more = [(same + 1, same + 1), (same + 1, same), (same, same + 1)];
    let more = more.map(|(start, skip)| from(start, skip));
    (same, more.into_iter().max().unwrap_or(same))
}

/// Os sinais que valem entre as palavras de um nome. Os outros o leitor perde ou inventa.
const SIGNS: [&str; 2] = ["&", "//"];

fn signs_of(name: &str) -> impl Iterator<Item = &'static str> {
    SIGNS.into_iter().filter(|sign| name.contains(sign))
}

/// Um bit para cada letra que o nome tem. Letras diferentes podem cair no mesmo.
fn letters_of(name: &[char]) -> u64 {
    let bits = name.iter().map(|letter| 1 << (u32::from(*letter) % 64));
    bits.fold(0, |all, bit: u64| all | bit)
}

/// Quantas letras trocar, tirar ou pôr para um virar o outro. `None` se passa de `most`.
pub(super) fn distance(one: &[char], other: &[char], most: usize) -> Option<usize> {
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
            ("Alarma", CardNo(1), "en"),
            ("Alarmar", CardNo(2), "en"),
            ("Rampant Growth", CardNo(3), "en"),
            ("Crescimento Desenfreado", CardNo(3), "en"),
            ("Fogo // Gelo", CardNo(4), "en"),
            ("Fogo", CardNo(4), "en"),
            ("Opt", CardNo(5), "en"),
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
            let found = book.find(text);
            assert_eq!(found.short, short, "{text}");
            assert!(found.exact.is_empty() && found.near.is_empty(), "{text}");
        }
    }

    #[test]
    fn the_cost_is_not_the_name() {
        let book = NameBook::new([
            ("Forest", CardNo(1), "en"),
            ("Forest 2", CardNo(2), "en"),
            ("Harm 101", CardNo(3), "en"),
            ("Harm", CardNo(4), "en"),
            ("Vault 13: The Way Out", CardNo(5), "en"),
            ("Vault", CardNo(6), "en"),
            ("Harbor", CardNo(7), "en"),
            ("Porto Calmo", CardNo(7), "pt"),
            ("Setor 7", CardNo(8), "pt"),
            ("Setor", CardNo(9), "pt"),
        ]);
        for (text, name) in [
            ("Harbor 3", "Harbor"),
            ("PORTO CALMO 12 ", "PORTO CALMO"),
            ("Harm 101 3", "Harm 101"),
            ("Setor 7 4", "Setor 7"),
            // Os dois ainda se parecem com o nome maior, e perguntam por ele.
            ("Forest 3", "Forest"),
            ("Setor 5", "Setor"),
        ] {
            assert_eq!(book.without_cost(text), name, "{text}");
        }
        for text in [
            "Forest 2",
            "Harm 101",
            "Setor 7",
            // O começo de "Harm 101" e o de "Vault 13: The Way Out".
            "Harm 1",
            "Harm 10",
            "Vault 1",
            "Vault 13",
            "Harbor 123",
            "Harbor3",
            "Harbor X",
            "Harbor ",
            "Harbar 3",
            "3",
            "",
        ] {
            assert_eq!(book.without_cost(text), text);
        }
    }

    #[test]
    fn short_names_are_exact_or_nothing() {
        let book = NameBook::new([("Raio", CardNo(1), "en"), ("Rato", CardNo(2), "en")]);
        let found = book.find("Raia");
        assert!(found.exact.is_empty() && found.near.is_empty());
        assert_eq!(found.short, BTreeSet::from([CardNo(1)]));
        let found = book.find("Raio");
        assert_eq!(found.exact, BTreeSet::from([CardNo(1)]));
        // A vizinha continua fazendo o modo do nome perguntar.
        assert_eq!(found.near, BTreeMap::from([(CardNo(2), 1)]));
        // E o curto, quando a parecida é outra.
        let book = NameBook::new([("Atog", CardNo(1), "en"), ("A-Town", CardNo(2), "en")]);
        let found = book.find("Atowg");
        assert_eq!(found.near, BTreeMap::from([(CardNo(2), 1)]));
        assert_eq!(found.beside, BTreeSet::from([CardNo(1)]));
    }

    #[test]
    fn only_the_nearest_name_of_a_card_was_read() {
        let book = NameBook::new([("Ponder", CardNo(1), "en"), ("Ponderar", CardNo(1), "pt")]);
        for (text, read) in [
            ("Ponderar", "ponderar"),
            ("Ponderal", "ponderar"),
            ("Ponder", "ponder"),
            ("Pondar", "ponder"),
        ] {
            let keys = &book.find(text).keys[&CardNo(1)];
            assert_eq!(keys, &BTreeSet::from([read.to_owned()]), "{text}");
        }
    }
}
