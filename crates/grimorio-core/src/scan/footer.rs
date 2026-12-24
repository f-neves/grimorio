//! O rodapé da carta, como o leitor de texto o entrega.
//!
//! De 2023 em diante: "U 0071" e "SOA • JP". De 2014 a 2022: "0123/280 R" e "NEO • EN". Antes,
//! só o número, "123/350". A estrela no lugar do ponto é foil.

use std::collections::BTreeSet;

/// O que se leu de um campo. Só `literal` serve para uma carta entrar sem perguntar.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Field {
    /// Os sinais lidos já são os certos.
    pub literal: Option<String>,
    /// O que poderia ser, trocando sinais parecidos ou separando o que veio colado. Só sugere.
    pub guesses: Vec<String>,
}

impl Field {
    fn is_empty(&self) -> bool {
        self.literal.is_none() && self.guesses.is_empty()
    }
}

/// Um recorte do rodapé.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FooterReading {
    /// O código impresso da edição, em minúsculas.
    pub set: Field,
    /// O número impresso, sem os zeros à esquerda.
    pub number: Field,
    /// O total depois da barra.
    pub total: Option<u32>,
    /// O idioma, como o Scryfall o escreve.
    pub lang: Option<&'static str>,
    pub rarity: Option<char>,
    /// Leu-se a estrela do foil. É sugestão: ela sai instável.
    pub has_star: bool,
    /// Rodapé de promo ("PRM", "Promo", "P 0001"): nem o código nem o número são os da edição.
    pub is_promo: bool,
}

/// O código impresso e o do Scryfall.
const LANGS: [(&str, &str); 16] = [
    ("EN", "en"),
    ("PT", "pt"),
    ("ES", "es"),
    ("FR", "fr"),
    ("DE", "de"),
    ("IT", "it"),
    ("RU", "ru"),
    ("JP", "ja"),
    ("JA", "ja"),
    ("KR", "ko"),
    ("KO", "ko"),
    ("CS", "zhs"),
    ("CT", "zht"),
    ("ZHS", "zhs"),
    ("ZHT", "zht"),
    ("PH", "ph"),
];

/// Letra que o leitor troca por dígito, e o contrário.
const ALIKE: [(char, char); 5] = [('O', '0'), ('I', '1'), ('S', '5'), ('B', '8'), ('Z', '2')];

fn lang(text: &str) -> Option<&'static str> {
    let known = LANGS.iter().find(|(printed, _)| *printed == text);
    known.map(|(_, lang)| *lang)
}

fn is_rarity(text: &str) -> bool {
    matches!(text, "C" | "U" | "R" | "M" | "S" | "L" | "T")
}

fn is_star(c: char) -> bool {
    matches!(c, '★' | '☆' | '✱' | '✶' | '✦' | '⋆' | '*')
}

fn is_dot(c: char) -> bool {
    matches!(c, '•' | '·' | '∙' | '‧' | '●' | '◦' | '.' | ',' | ':' | '-')
}

/// Um pedaço só de letras e números, e o que vem entre ele e o seguinte.
struct Word<'a> {
    text: &'a str,
    /// Sem os espaços.
    after: String,
    has_space: bool,
}

fn words(line: &str) -> Vec<Word<'_>> {
    let mut all: Vec<Word<'_>> = Vec::new();
    let mut rest = line;
    while let Some(start) = rest.find(char::is_alphanumeric) {
        let (before, from) = rest.split_at(start);
        if let Some(last) = all.last_mut() {
            last.after = before.chars().filter(|c| !c.is_whitespace()).collect();
            last.has_space = before.contains(char::is_whitespace);
        }
        let end = from.find(|c: char| !c.is_alphanumeric());
        let (text, left) = from.split_at(end.unwrap_or(from.len()));
        all.push(Word {
            text,
            after: String::new(),
            has_space: false,
        });
        rest = left;
    }
    if let Some(last) = all.last_mut() {
        last.after = rest.chars().filter(|c| !c.is_whitespace()).collect();
        last.has_space = true;
    }
    all
}

fn is_digits(text: &str, lengths: std::ops::RangeInclusive<usize>) -> bool {
    lengths.contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit())
}

fn without_zeros(number: &str) -> String {
    let bare = number.trim_start_matches('0');
    if bare.is_empty() { "0" } else { bare }.to_owned()
}

/// O número lido, ou o que ele seria com as letras parecidas trocadas.
fn number(text: &str, lengths: std::ops::RangeInclusive<usize>) -> Option<Field> {
    if is_digits(text, lengths.clone()) {
        return Some(Field {
            literal: Some(without_zeros(text)),
            guesses: Vec::new(),
        });
    }
    if !text.contains(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let swapped: String = text
        .chars()
        .map(|c| {
            let upper = if c == 'l' {
                'I'
            } else {
                c.to_ascii_uppercase()
            };
            let digit = ALIKE.iter().find(|(letter, _)| *letter == upper);
            digit.map_or(c, |(_, digit)| *digit)
        })
        .collect();
    is_digits(&swapped, lengths).then(|| Field {
        literal: None,
        guesses: vec![without_zeros(&swapped)],
    })
}

/// "TM & © 2024 Wizards", com o © lido como C, tem cara de "C 0010". Sozinho na linha é número:
/// há coleção com mais de duas mil cartas.
fn is_year(line: &str, words: &[Word<'_>], number: &Field) -> bool {
    let mut read = number.literal.iter().chain(&number.guesses);
    let is_date = |number: &String| {
        let year = number.parse().unwrap_or(0);
        (1993..2100).contains(&year)
    };
    (words.len() > 2 || line.contains(['&', '©'])) && read.any(is_date)
}

/// O número da ficha tem sempre três sinais: "2 T" e "1/2 T" são sujeira.
fn is_token_dirt(digits: &str, rarity: Option<char>) -> bool {
    rarity == Some('T') && digits.len() < 3
}

/// "0123/280 R", "U 0071", "210 R" ou "0071".
fn read_number(line: &str, words: &[Word<'_>], reading: &mut FooterReading) {
    let rarity = |at: usize| {
        let word = words.get(at).filter(|word| is_rarity(word.text));
        word.and_then(|word| word.text.chars().next())
    };
    for (at, word) in words.iter().enumerate() {
        let Some(total) = words.get(at + 1).filter(|_| word.after == "/") else {
            continue;
        };
        let letter = rarity(at + 2);
        if is_token_dirt(word.text, letter) {
            continue;
        }
        if let (Some(read), Some(total)) = (number(word.text, 1..=4), number(total.text, 2..=4)) {
            reading.number = read;
            reading.total = total.literal.and_then(|total| total.parse().ok());
            reading.rarity = letter;
            return;
        }
    }
    for (at, pair) in words.windows(2).enumerate() {
        let [letter, digits] = pair else { continue };
        let is_letter = is_rarity(letter.text) || letter.text == "P";
        if !is_letter || !letter.after.is_empty() {
            continue;
        }
        let read = number(digits.text, 3..=4);
        if let Some(read) = read.filter(|read| !is_year(line, words, read)) {
            reading.number = read;
            reading.rarity = rarity(at);
            reading.is_promo |= letter.text == "P";
            return;
        }
    }
    for (at, word) in words.iter().enumerate() {
        // "210 R" e também "210R".
        let glued = word.text.char_indices().next_back();
        let glued = glued.map(|(end, _)| word.text.split_at(end));
        let (digits, letter) = match glued {
            Some((digits, letter)) if is_rarity(letter) => (digits, letter.chars().next()),
            _ if word.after.is_empty() => (word.text, rarity(at + 1)),
            _ => continue,
        };
        if is_token_dirt(digits, letter) {
            continue;
        }
        let read = number(digits, 1..=4).filter(|read| read.literal.is_some());
        let read = read.filter(|read| !is_year(line, words, read));
        if let (Some(_), Some(read)) = (letter, read) {
            reading.number = read;
            reading.rarity = letter;
            return;
        }
    }
    let padded = |word: &&Word<'_>| word.text.starts_with('0') && is_digits(word.text, 3..=4);
    if let Some(word) = words.iter().find(padded) {
        reading.number.literal = Some(without_zeros(word.text));
    }
}

/// Os códigos que existem, a até duas trocas de sinais parecidos.
fn alike_sets(code: &str, has_set: &dyn Fn(&str) -> bool) -> Vec<String> {
    let swaps = |code: &str| -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for (at, c) in code.char_indices() {
            for (letter, digit) in ALIKE {
                let other = match c {
                    _ if c == letter => digit,
                    _ if c == digit => letter,
                    _ => continue,
                };
                let (before, after) = code.split_at(at);
                out.insert(format!("{before}{other}{}", &after[c.len_utf8()..]));
            }
        }
        out
    };
    let known = |codes: &BTreeSet<String>| -> Vec<String> {
        let codes = codes.iter().map(|code| code.to_ascii_lowercase());
        codes.filter(|code| has_set(code)).collect()
    };
    let one = swaps(code);
    let found = known(&one);
    if !found.is_empty() {
        return found;
    }
    known(&one.iter().flat_map(|code| swaps(code)).collect())
}

/// O código impresso é sempre em maiúsculas: "hopes" no texto da carta não é HOP.
fn is_code(text: &str) -> bool {
    (2..=5).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        && text.bytes().any(|b| b.is_ascii_uppercase())
        && lang(text).is_none()
}

/// O código e o idioma colados um no outro ou no nome do artista: "SOAENINKA", "AER PTERC".
fn glued(
    words: &[Word<'_>],
    has_set: &dyn Fn(&str) -> bool,
) -> Option<(Vec<String>, &'static str)> {
    let starts_with_lang = |text: &str| {
        let langs = LANGS.iter().filter(|(printed, _)| {
            let rest = text.strip_prefix(printed);
            rest.is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_alphabetic()))
        });
        langs
            .max_by_key(|(printed, _)| printed.len())
            .map(|found| found.1)
    };
    let sets = |code: &str| {
        let lower = code.to_ascii_lowercase();
        if has_set(&lower) {
            vec![lower]
        } else {
            alike_sets(code, has_set)
        }
    };
    for (at, word) in words.iter().enumerate() {
        if is_code(word.text)
            && let Some(lang) = words
                .get(at + 1)
                .and_then(|next| starts_with_lang(next.text))
        {
            let sets = sets(word.text);
            if !sets.is_empty() {
                return Some((sets, lang));
            }
        }
        for end in 2..=5 {
            let Some((code, rest)) = word.text.split_at_checked(end) else {
                break;
            };
            if !is_code(code) {
                continue;
            }
            // "SOAEN" inteiro também.
            let Some(lang) = lang(rest).or_else(|| starts_with_lang(rest)) else {
                continue;
            };
            let sets = sets(code);
            if !sets.is_empty() {
                return Some((sets, lang));
            }
        }
    }
    None
}

/// "SOA • JP", "NEO ★ EN", "SOA JP", "NEO •".
fn read_set(words: &[Word<'_>], has_set: &dyn Fn(&str) -> bool, reading: &mut FooterReading) {
    let separator = |word: &Word<'_>| {
        let mut signs = word.after.chars();
        match (signs.next(), signs.next()) {
            (None, _) => Some((false, false)),
            (Some(c), None) if is_star(c) => Some((true, true)),
            (Some(c), None) if is_dot(c) => Some((true, false)),
            _ => None,
        }
    };
    for (at, word) in words.iter().enumerate() {
        let Some((has_sign, has_star)) = separator(word) else {
            continue;
        };
        let lang = words.get(at + 1).and_then(|next| lang(next.text));
        if word.text == "PRM" && lang.is_some() {
            reading.is_promo = true;
            reading.lang = lang;
            reading.has_star = has_star;
            return;
        }
        if !is_code(word.text) {
            continue;
        }
        let code = word.text.to_ascii_lowercase();
        let is_known = has_set(&code);
        let field = if lang.is_some() {
            let alike = if is_known {
                Vec::new()
            } else {
                alike_sets(word.text, has_set)
            };
            // Sem o sinal no meio, "JOAO DE" seria a edição JOAO em alemão. Com ele, um código
            // que o índice não tem pode ser o de uma edição nova.
            Field {
                literal: (is_known || (has_sign && alike.is_empty())).then_some(code),
                guesses: alike,
            }
        } else if has_sign && word.has_space && word.text.len() > 2 && is_known {
            Field {
                literal: Some(code),
                guesses: Vec::new(),
            }
        } else {
            continue;
        };
        if !field.is_empty() {
            reading.set = field;
            reading.lang = lang;
            reading.has_star = has_star;
            return;
        }
    }
    if let Some((guesses, lang)) = glued(words, has_set) {
        reading.set.guesses = guesses;
        reading.lang = Some(lang);
    }
}

/// Os rodapés de um recorte, de uma ou mais linhas. Quase sempre é um. `has_set` recebe o código
/// em minúsculas.
///
/// Dois números seguidos antes de um código dão dois rodapés com ele: não se sabe qual é o certo,
/// e nenhum dos dois se perde.
pub fn read_footers(text: &str, has_set: &dyn Fn(&str) -> bool) -> Vec<FooterReading> {
    let mut all = Vec::new();
    let mut numbers: Vec<FooterReading> = Vec::new();
    // O código, o idioma e as marcas do rodapé que está sendo lido.
    let mut place = FooterReading::default();
    for text in text.lines() {
        let line = &words(text);
        let (mut number, mut set) = (FooterReading::default(), FooterReading::default());
        read_number(text, line, &mut number);
        read_set(line, has_set, &mut set);
        let is_placed = has_place(&place);
        let has_number = !number.number.is_empty();
        if is_placed && (has_place(&set) || (has_number && !numbers.is_empty())) {
            close(&mut all, &mut numbers, &mut place);
        }
        if has_place(&set) {
            set.is_promo |= place.is_promo;
            place = set;
        }
        if has_number {
            numbers.push(number);
        }
        let is_promo = |word: &Word<'_>| matches!(word.text, "PRM" | "PROMO" | "Promo");
        place.is_promo |= line.iter().any(is_promo);
    }
    close(&mut all, &mut numbers, &mut place);
    all
}

/// Já se leu a linha do código?
fn has_place(reading: &FooterReading) -> bool {
    !reading.set.is_empty() || reading.lang.is_some()
}

/// Fecha um rodapé: cada número dele com o mesmo código.
fn close(
    all: &mut Vec<FooterReading>,
    numbers: &mut Vec<FooterReading>,
    place: &mut FooterReading,
) {
    let place = std::mem::take(place);
    let mut numbers = std::mem::take(numbers);
    if numbers.is_empty() && (!place.set.is_empty() || place.is_promo) {
        numbers.push(FooterReading::default());
    }
    for number in numbers {
        let footer = FooterReading {
            number: number.number,
            total: number.total,
            rarity: number.rarity,
            is_promo: number.is_promo || place.is_promo,
            ..place.clone()
        };
        if !all.contains(&footer) {
            all.push(footer);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SETS: [&str; 14] = [
        "soa", "neo", "mom", "dmu", "m21", "2xm", "40k", "sos", "one", "woe", "ltr", "blc", "aer",
        "hop",
    ];

    fn read_all(text: &str) -> Vec<FooterReading> {
        read_footers(text, &|set| SETS.contains(&set))
    }

    fn read(text: &str) -> Option<FooterReading> {
        let mut all = read_all(text);
        assert!(all.len() < 2, "{text}: {all:?}");
        all.pop()
    }

    #[test]
    fn every_footer_of_the_crop() {
        for (text, expected) in [
            (
                "U 0072\nSOA • EN\n0123/302 R\nNEO • EN",
                vec!["soa 72 U", "neo 123 R"],
            ),
            ("0071\nT 0071\nSOA • EN", vec!["soa 71 -", "soa 71 T"]),
            ("SOA • EN\nU 0072\n001/025 T", vec!["soa 72 U", "- 1 T"]),
            ("U 0072\nSOA • EN\nNEO • EN", vec!["soa 72 U", "neo - -"]),
            ("U 0072\nU 0072\nSOA • EN", vec!["soa 72 U"]),
        ] {
            let or_none = |field: Option<String>| field.unwrap_or_else(|| "-".to_owned());
            let all = read_all(text).into_iter().map(|footer| {
                let (set, number) = (or_none(footer.set.literal), or_none(footer.number.literal));
                format!("{set} {number} {}", footer.rarity.unwrap_or('-'))
            });
            assert_eq!(all.collect::<Vec<_>>(), expected, "{text}");
        }
    }

    /// Código, número, idioma e raridade, os dois primeiros só se literais.
    fn literal(text: &str) -> [String; 4] {
        let reading = read(text).unwrap();
        [
            reading.set.literal.unwrap_or_default(),
            reading.number.literal.unwrap_or_default(),
            reading.lang.unwrap_or_default().to_owned(),
            reading.rarity.map_or_default(String::from),
        ]
    }

    fn guesses(text: &str) -> (Vec<String>, Vec<String>) {
        let reading = read(text).unwrap();
        (reading.set.guesses, reading.number.guesses)
    }

    /// Os casos dos testes do aplicativo antigo que continuam como eram.
    #[test]
    fn printed_formats() {
        for (text, expected) in [
            ("U 0071\nSOA • JP", ["soa", "71", "ja", "U"]),
            ("R 0057\nSOA EN", ["soa", "57", "en", "R"]),
            (
                "0123/302 R\nNEO • PT  Illus. Fulano",
                ["neo", "123", "pt", "R"],
            ),
            ("C 0010\nMOM • CS", ["mom", "10", "zhs", "C"]),
            ("C 0010\nMOM • KR", ["mom", "10", "ko", "C"]),
            ("74/95", ["", "74", "", ""]),
            // Como o leitor novo escreve.
            ("U 0806\nSOS·EN", ["sos", "806", "en", "U"]),
            ("210 R\nNEO •", ["neo", "210", "", "R"]),
            ("210R\n40K · EN", ["40k", "210", "en", "R"]),
            ("0071", ["", "71", "", ""]),
            ("001/025 T\nNEO • EN", ["neo", "1", "en", "T"]),
            // A sujeira de cima não tira a vez da linha certa.
            ("2 T\n0123/302 R\nNEO • EN", ["neo", "123", "en", "R"]),
            ("1/2 T\nU 0071\nSOA • EN", ["soa", "71", "en", "U"]),
            ("& C 2024\nU 0071", ["", "71", "", "U"]),
            ("C 2024\nSOA • EN", ["soa", "2024", "en", "C"]),
        ] {
            assert_eq!(literal(text), expected, "{text}");
            assert_eq!(guesses(text), (vec![], vec![]), "{text}");
        }
        assert_eq!(read("0123/302 R").unwrap().total, Some(302));
    }

    #[test]
    fn the_star_only_suggests() {
        for (text, has_star) in [
            ("0057 R\nNEO ★ EN", true),
            ("0057 R\nNEO * EN", true),
            ("0057 R\nNEO • EN", false),
        ] {
            assert_eq!(read(text).unwrap().has_star, has_star, "{text}");
        }
        // Um sinal que não é nem ponto nem estrela não separa nada.
        assert_eq!(literal("0057 R\nNEO ± EN")[0], "");
    }

    /// O que não é rodapé: ano, palavra comum, texto da carta.
    #[test]
    fn what_is_not_a_footer() {
        for text in [
            "TM & © 2026 Wizards of the Coast",
            "TM & C 2024 Wizards of the Coast",
            "C 2024 Wizards of the Coast",
            "TM & C 2O24 Wizards",
            "& C 2024",
            "2 T",
            "1/2 T",
            "12/25 T",
            "2024 M Wizards",
            "Alvo DE criatura",
            "Destrua a criatura alvo\nXYZENFOO",
            "JOAO DE SOUZA",
            "mS uaest hopes,",
            "",
        ] {
            assert_eq!(read(text), None, "{text}");
        }
    }

    /// No aplicativo antigo estes valiam como lidos. Aqui só sugerem.
    #[test]
    fn swapped_signs_are_guesses() {
        let one = |text: &str| vec![text.to_owned()];
        for (text, set, number) in [
            ("U OO7I\nSOA • EN", vec![], one("71")),
            ("C 0012\nNE0 • EN", one("neo"), vec![]),
            ("C 0012\nM2I • EN", one("m21"), vec![]),
            (
                "Tales of the Fae\nSOAENINKA SiMECKOVA\nU 0058",
                one("soa"),
                vec![],
            ),
            (
                "N& 2017Wizards of the Coast\nAER PTERc DESCHAMPS\n057/184 U",
                one("aer"),
                vec![],
            ),
            (
                "mtgstoy,com\n3036 Wards ot the C\nC O192 Story Spotight\nS05ENNADA",
                one("sos"),
                one("192"),
            ),
            (
                "\"Nature endures and adapts, and so shall\nZwe,\nSO5ENADEH PERÓ\nU 0222",
                one("sos"),
                vec![],
            ),
        ] {
            assert_eq!(guesses(text), (set.clone(), number.clone()), "{text}");
            let literal = literal(text);
            assert_eq!(literal[0].is_empty(), !set.is_empty(), "{text}");
            assert_eq!(literal[1].is_empty(), !number.is_empty(), "{text}");
        }
    }

    #[test]
    fn a_set_the_index_does_not_have() {
        assert_eq!(literal("U 0001\nXYZ • EN")[0], "xyz");
        assert_eq!(
            literal("U 0001\nXYZ EN")[0],
            "",
            "sem o sinal pode ser qualquer palavra"
        );
    }

    #[test]
    fn promos_say_so() {
        for text in [
            "P 0001 Promo\nPRM ★ EN",
            "PRM ★ EN 0001",
            "mS uaest hopes,\nP O001 Promo",
            "P 0001",
        ] {
            let reading = read(text).unwrap();
            assert!(reading.is_promo, "{text}");
            assert_eq!(reading.set, Field::default(), "{text}");
        }
        assert!(!read("U 0071\nSOA • JP").unwrap().is_promo);
    }
}
