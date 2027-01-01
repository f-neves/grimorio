//! O rodapé da carta, como o leitor de texto o entrega.
//!
//! De 2023 em diante: "U 0071" e "SOA • JP". De 2014 a 2022: "0123/280 R" e "NEO • EN". Antes,
//! só o número, "123/350". Entre 2014 e 2022, a edição sem total traz só "294", em três
//! algarismos. A estrela no lugar do ponto é foil.

use std::collections::BTreeSet;
use std::ops::RangeInclusive;

/// O que se leu de um campo. Só `literal` serve para uma carta entrar sem perguntar.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Field {
    /// Os sinais lidos já são os certos.
    pub literal: Option<String>,
    /// O que poderia ser, trocando sinais parecidos ou separando o que veio colado. Só sugere.
    pub guesses: Vec<String>,
}

impl Field {
    pub(super) fn is_empty(&self) -> bool {
        self.literal.is_none() && self.guesses.is_empty()
    }
}

/// O sinal entre o código e o idioma.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sign {
    /// O da carta comum.
    Dot,
    /// O da foil.
    Star,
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
    /// O que se leu entre o código e o idioma. `None` se não se leu nem um nem outro.
    pub sign: Option<Sign>,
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

/// O que sai do ponto, ou da estrela, na foto escura ou sem foco: "MH2=EN", "THB≠PT". Não diz qual dos
/// dois era, e por isso vale como um espaço. A barra fica de fora: "WAR/DE" pode ser texto da carta.
fn is_misread(c: char) -> bool {
    matches!(c, '=' | '+' | '±' | '≠' | '>' | '，')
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

fn is_digits(text: &str, lengths: RangeInclusive<usize>) -> bool {
    lengths.contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit())
}

fn without_zeros(number: &str) -> String {
    let bare = number.trim_start_matches('0');
    if bare.is_empty() { "0" } else { bare }.to_owned()
}

/// O número lido, ou o que ele seria com as letras parecidas trocadas.
fn number(text: &str, lengths: RangeInclusive<usize>) -> Option<Field> {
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
    (words.len() > 2 || line.contains(['&', '©'])) && read.any(|number| is_date(number))
}

pub(super) fn is_date(number: &str) -> bool {
    let year = number.parse().unwrap_or(0);
    (1993..2100).contains(&year)
}

fn is_slash(sign: &str) -> bool {
    matches!(sign, "/" | "|" | "\\")
}

/// O número da ficha tem sempre três sinais: "2 T" e "1/2 T" são sujeira.
fn is_token_dirt(digits: &str, rarity: Option<char>) -> bool {
    rarity == Some('T') && digits.len() < 3
}

/// O total e a raridade que veio colada nele: "300R". O S também pode ser um 5: aí não se sabe.
fn read_total(text: &str) -> Option<(Option<u32>, Option<char>)> {
    if let Some(total) = number(text, 2..=4) {
        return Some((total.literal.and_then(|total| total.parse().ok()), None));
    }
    let (end, _) = text.char_indices().next_back()?;
    let (digits, letter) = text.split_at(end);
    let is_glued = is_rarity(letter) && is_digits(digits, 2..=4);
    is_glued.then(|| (digits.parse().ok(), letter.chars().next()))
}

fn has_digit(word: &Word<'_>) -> bool {
    word.text.contains(|c: char| c.is_ascii_digit())
}

/// Todos os números da linha: "0123/280 R", "U 0071", "210 R" ou "0071".
///
/// O que vem depois da barra é o total, e nunca o número. Se a barra não se entende, a linha não
/// dá número nenhum.
fn read_numbers(line: &str, words: &[Word<'_>]) -> Vec<FooterReading> {
    let rarity = |at: usize| {
        let word = words.get(at).filter(|word| is_rarity(word.text));
        word.and_then(|word| word.text.chars().next())
    };
    let mut all = Vec::new();
    let mut used = vec![false; words.len()];
    // A barra na ponta: o número ficou fora do recorte.
    let start = line.find(char::is_alphanumeric).unwrap_or(line.len());
    if is_slash(line[..start].trim()) && words.first().is_some_and(has_digit) {
        return all;
    }
    // "1-49/350" é o 149 partido: o que está junto da barra não é o número inteiro.
    let is_split = |at: usize| {
        let before = at.checked_sub(1).and_then(|at| words.get(at));
        before.is_some_and(|before| is_digits(before.text, 1..=4) && !is_date(before.text))
    };
    for (at, pair) in words.windows(2).enumerate() {
        let [word, total] = pair else { continue };
        if !is_slash(&word.after) || !pair.iter().any(has_digit) {
            continue;
        }
        let read = number(word.text, 1..=4).zip(read_total(total.text));
        let letter = read.as_ref().and_then(|(_, (_, glued))| *glued);
        let letter = letter.or_else(|| rarity(at + 2));
        used[at] = true;
        used[at + 1] = true;
        if is_token_dirt(word.text, letter) {
            continue;
        }
        let Some((mut number, (total, _))) = read else {
            return Vec::new();
        };
        if is_split(at) && !used[at - 1] {
            number.guesses.extend(number.literal.take());
        }
        all.push(FooterReading {
            number,
            total,
            rarity: letter,
            ..FooterReading::default()
        });
    }
    for (at, word) in words.iter().enumerate().filter(|(at, _)| !used[*at]) {
        let before = at.checked_sub(1).and_then(|at| words.get(at));
        let is_number = |text: &str| is_digits(text, 1..=4) && !is_date(text);
        // Dois números seguidos são a fração sem a barra: o segundo é o total. O ano não conta.
        if let Some(before) = before.filter(|before| is_number(before.text))
            && !is_date(word.text)
            && word.text.starts_with(|c: char| c.is_ascii_digit())
        {
            all.retain(|footer: &FooterReading| {
                footer.number.literal != Some(without_zeros(before.text))
            });
            all.push(FooterReading {
                number: Field {
                    literal: None,
                    guesses: vec![without_zeros(before.text)],
                },
                ..FooterReading::default()
            });
            continue;
        }
        all.extend(read_word(line, words, at, &rarity));
    }
    all
}

/// O número que esta palavra é, com a letra de antes ou de depois. Com T dos dois lados de outra
/// letra, os dois valem.
fn read_word(
    line: &str,
    words: &[Word<'_>],
    at: usize,
    rarity: &dyn Fn(usize) -> Option<char>,
) -> Vec<FooterReading> {
    let word = &words[at];
    let is_number = |read: &Field| !is_year(line, words, read);
    let with = |number: Field, rarity: Option<char>| FooterReading {
        number,
        rarity,
        ..FooterReading::default()
    };
    let before = at.checked_sub(1).map(|at| &words[at]);
    let letter = before
        .filter(|before| (is_rarity(before.text) || before.text == "P") && before.after.is_empty());
    if let Some(letter) = letter
        && let Some(read) = number(word.text, 3..=4).filter(is_number)
    {
        let mut all = vec![FooterReading {
            is_promo: letter.text == "P",
            ..with(read.clone(), rarity(at - 1))
        }];
        if word.after.is_empty() && rarity(at + 1) == Some('T') {
            all.push(with(read, Some('T')));
        }
        return all;
    }
    // "210 R" e também "210R".
    let glued = word.text.char_indices().next_back();
    let glued = glued.map(|(end, _)| word.text.split_at(end));
    let after = match glued {
        Some((digits, letter)) if is_rarity(letter) => Some((digits, letter.chars().next())),
        _ if word.after.is_empty() => Some((word.text, rarity(at + 1))),
        _ => None,
    };
    if let Some((digits, Some(letter))) = after
        && !is_token_dirt(digits, Some(letter))
        && let Some(read) = number(digits, 1..=4).filter(is_number)
        && read.literal.is_some()
    {
        return vec![with(read, Some(letter))];
    }
    if word.text.starts_with('0') && is_digits(word.text, 3..=4) {
        let literal = Some(without_zeros(word.text));
        let read = Field {
            literal,
            guesses: Vec::new(),
        };
        return vec![with(read, None)];
    }
    Vec::new()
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
    let separator = |at: usize, word: &Word<'_>| {
        let mut signs = word.after.chars();
        match (signs.next(), signs.next()) {
            (None, _) => Some(None),
            (Some(c), None) if is_star(c) => Some(Some(Sign::Star)),
            (Some(c), None) if is_dot(c) => Some(Some(Sign::Dot)),
            // Só no lugar do código, que é o começo da linha.
            (Some(c), None) if is_misread(c) && at == 0 && word.text.len() > 2 => Some(None),
            _ => None,
        }
    };
    for (at, word) in words.iter().enumerate() {
        let Some(sign) = separator(at, word) else {
            continue;
        };
        let lang = words.get(at + 1).and_then(|next| lang(next.text));
        if word.text == "PRM" && lang.is_some() {
            reading.is_promo = true;
            reading.lang = lang;
            reading.sign = sign;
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
                literal: (is_known || (sign.is_some() && alike.is_empty())).then_some(code),
                guesses: alike,
            }
        } else if sign.is_some() && word.has_space && word.text.len() > 2 && is_known {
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
            reading.sign = sign;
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
        let found = read_numbers(text, line);
        let mut set = FooterReading::default();
        read_set(line, has_set, &mut set);
        let is_next = has_place(&set) || !(found.is_empty() || numbers.is_empty());
        if has_place(&place) && is_next {
            close(&mut all, &mut numbers, &mut place);
        }
        if has_place(&set) {
            set.is_promo |= place.is_promo;
            place = set;
        }
        numbers.extend(found);
        let is_promo = |word: &Word<'_>| matches!(word.text, "PRM" | "PROMO" | "Promo");
        place.is_promo |= line.iter().any(is_promo);
    }
    close(&mut all, &mut numbers, &mut place);
    // O leitor não diz em que ordem estão: basta a linha do código no mesmo recorte.
    if let [footer] = &mut all[..]
        && footer.number.is_empty()
        && !footer.set.is_empty()
        && footer.lang.is_some()
        && !footer.is_promo
        && let Some(number) = bare_number(text)
    {
        footer.number.literal = Some(without_zeros(number));
    }
    all
}

/// Os três ou quatro algarismos sozinhos numa linha, se só uma os tem. O ano nunca é número, e não
/// tira o lugar do que é.
fn bare_number(text: &str) -> Option<&str> {
    let mut lines = bare_lines(text, 3..=4).filter(|line| !is_date(line));
    let found = lines.next();
    found.filter(|_| lines.next().is_none())
}

fn bare_lines(text: &str, lengths: RangeInclusive<usize>) -> impl Iterator<Item = &str> {
    let lines = text.lines().map(str::trim);
    lines.filter(move |line| is_digits(line, lengths.clone()))
}

/// Os números que não provam a impressão, mas desmentem outra: três ou quatro algarismos sozinhos
/// na linha, haja código ou não, e a fração sem o total ("197/") ou sem a barra ("197 269 M"). O
/// ano também vem, se está sozinho ou antes da barra: há impressão de número 2005. De oito
/// algarismos é o número das cartas de teste da Unknown Event ("20240218").
pub(super) fn loose_numbers(text: &str) -> Vec<FooterReading> {
    let footer = |number: &str, total: Option<u32>| FooterReading {
        number: Field {
            literal: Some(without_zeros(number)),
            guesses: Vec::new(),
        },
        total,
        ..FooterReading::default()
    };
    let bare = bare_lines(text, 3..=4).chain(bare_lines(text, 8..=8));
    let mut all: Vec<_> = bare.map(|number| footer(number, None)).collect();
    for line in text.lines() {
        let words = words(line);
        let is_number = |word: &Word<'_>| is_digits(word.text, 1..=4) && !is_date(word.text);
        for (at, word) in words.iter().enumerate() {
            let before = at.checked_sub(1).map(|at| &words[at]);
            // De "149", o reflexo deixa "1 49". Um algarismo só é força, resistência ou sujeira.
            let is_long = is_digits(word.text, 2..=4);
            if !is_long || before.is_some_and(is_number) {
                continue;
            }
            let next = words.get(at + 1);
            let total = next.and_then(|next| read_total(next.text));
            let letter = words.get(at + 2).filter(|word| is_rarity(word.text));
            let letter = letter.and_then(|word| word.text.chars().next());
            let is_token = letter == Some('T') || matches!(total, Some((_, Some('T'))));
            let is_cut = is_slash(&word.after) && total.is_none();
            let is_apart = is_number(word)
                && word.after.is_empty()
                && next.is_some_and(|next| {
                    next.text.starts_with(|c: char| c.is_ascii_digit())
                        && !is_date(next.text)
                        && !is_slash(&next.after)
                });
            if (is_cut || is_apart) && !is_token {
                all.push(footer(word.text, total.and_then(|(total, _)| total)));
            }
        }
    }
    all
}

/// Esta linha traz texto que só carta de promo ou de evento tem? Só serve à ordem da lista.
pub(super) fn is_event(line: &str) -> bool {
    let line = line.to_lowercase();
    let mut words = line.split(|sign: char| !sign.is_alphanumeric());
    let letters: String = line.chars().filter(|sign| sign.is_alphanumeric()).collect();
    let is_in = |name: &&str| letters.contains(*name);
    words.any(|word| matches!(word, "prm" | "promo" | "fnm"))
        || ["gameday", "prerelease", "fridaynightmagic"]
            .iter()
            .any(is_in)
}

/// Os totais: os dois ou três algarismos logo depois de uma barra, ainda que o número não se leia.
pub(super) fn totals(text: &str) -> impl Iterator<Item = u32> {
    let after = text.split('/').skip(1);
    let digits = after.map(|rest| {
        let end = rest.find(|c: char| !c.is_ascii_digit());
        &rest[..end.unwrap_or(rest.len())]
    });
    let digits = digits.filter(|digits| (2..=3).contains(&digits.len()));
    digits.filter_map(|digits| digits.parse().ok())
}

/// O código sozinho numa linha: o que sobra de "NEC • EN" quando o resto não se lê. Pode ser uma
/// palavra da carta, e por isso só põe a lista em ordem.
pub(super) fn lone_code(line: &str) -> Option<String> {
    let [word] = &words(line)[..] else {
        return None;
    };
    (word.text.len() > 2 && is_code(word.text)).then(|| word.text.to_ascii_lowercase())
}

/// O ano da linha legal: o maior, de "1993-2010 Wizards of the Coast". Sem outra palavra nem o "&",
/// quatro algarismos podem ser o número da carta. O "1993" colado no ano não deixa essa dúvida.
pub(super) fn year(line: &str) -> Option<u32> {
    let digits = || line.split(|c: char| !c.is_ascii_digit());
    // "19932011" perdeu o traço, e "9932011", também o primeiro algarismo.
    let glued = digits().filter_map(|digits| {
        let year = digits.strip_prefix('1').unwrap_or(digits);
        let year = year.strip_prefix("993")?;
        (year.len() == 4 && is_date(year)).then_some(year)
    });
    if let Some(year) = glued.filter_map(|year| year.parse().ok()).max() {
        return Some(year);
    }
    let mut parts = line.split(|c: char| !c.is_alphabetic());
    if !line.contains(['&', '©']) && !parts.any(|part| part.chars().count() > 3) {
        return None;
    }
    let years = digits().flat_map(|digits| match digits.len() {
        4 => [Some(digits), None],
        8 => [digits.get(..4), digits.get(4..)],
        _ => [None, None],
    });
    let years = years.flatten().filter(|digits| is_date(digits));
    years.filter_map(|digits| digits.parse().ok()).max()
}

/// O código da linha de código e idioma, ainda que o índice não o conheça. "XYZ EN" sem o ponto
/// não dá edição, mas diz que a carta traz uma.
pub(super) fn code_line(text: &str) -> Option<String> {
    let is_place = |code: &str, rest: &str| code.len() > 2 && is_code(code) && lang(rest).is_some();
    text.lines().find_map(|line| {
        let words = words(line);
        let mut pairs = words.windows(2).map(|pair| (pair[0].text, pair[1].text));
        let pair = pairs.find(|(code, rest)| is_place(code, rest));
        let glued = || {
            let mut parts = words.iter().filter_map(|word| {
                let end = word.text.len().checked_sub(2)?;
                word.text.split_at_checked(end)
            });
            parts.find(|(code, rest)| is_place(code, rest))
        };
        let (code, _) = pair.or_else(glued)?;
        Some(code.to_ascii_lowercase())
    })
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
    fn totals_without_the_number() {
        for (text, expected) in [
            ("/244", vec![244]),
            ("x/113 C\n1993/2007", vec![113]),
            ("071/249F 12/025", vec![249, 25]),
            ("/", vec![]),
            ("1/1 / 244", vec![]),
            ("244/", vec![]),
        ] {
            assert_eq!(totals(text).collect::<Vec<_>>(), expected, "{text}");
        }
    }

    #[test]
    fn every_footer_of_the_crop() {
        for (text, expected) in [
            (
                "U 0072\nSOA • EN\n0123/302 R\nNEO • EN",
                vec!["soa 72 U", "neo 123 R"],
            ),
            ("0071\nT 0071\nSOA • EN", vec!["soa 71 -", "soa 71 T"]),
            ("U 0071 T 0071\nSOA • EN", vec!["soa 71 U", "soa 71 T"]),
            ("U 0071 T\nSOA • EN", vec!["soa 71 U", "soa 71 T"]),
            (
                "001/025 T 0123/302 R\nNEO • EN",
                vec!["neo 1 T", "neo 123 R"],
            ),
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

    /// O que vem depois da barra é o total, e nunca o número.
    #[test]
    fn the_total_is_never_the_number() {
        for text in ["123/300R\nNEO • EN", "123|300 R\nNEO • EN"] {
            assert_eq!(literal(text), ["neo", "123", "en", "R"], "{text}");
            assert_eq!(read(text).unwrap().total, Some(300), "{text}");
        }
        let token = read("001/025T\nNEO • EN").unwrap();
        assert_eq!((token.rarity, token.total), (Some('T'), Some(25)));
        // Um S colado também pode ser um 5.
        assert_eq!(read("123/30S\nNEO • EN").unwrap().total, None);
        for text in ["C123/300 R", "1Z3x/300R", "123/x300R", "12345/300 R"] {
            assert_eq!(read(text), None, "{text}");
        }
        // Sem a barra, o primeiro só se sugere.
        for text in ["123 300 R\nNEO • EN", "0123 300R\nNEO • EN"] {
            assert_eq!(literal(text)[1], "", "{text}");
            assert_eq!(guesses(text).1, ["123"], "{text}");
        }
    }

    /// "1-49 350" e "1-19/350" são o 149/350 lido em pedaços.
    #[test]
    fn a_number_in_pieces_is_a_guess() {
        for text in ["Coast, Inc, 1-19/350", "Coast 1 19/350"] {
            assert_eq!(literal(text)[1], "", "{text}");
            assert_eq!(guesses(text).1, ["19"], "{text}");
        }
        for text in [
            "& 1993-2001 Wizards of the Coast, Inc,149/350",
            "2001 149/350",
        ] {
            assert_eq!(literal(text)[1], "149", "{text}");
        }
    }

    #[test]
    fn digits_alone_need_a_code_line() {
        for text in ["ONE • EN\n294", "294\nONE • EN", "ONE·EN\nFULANA\n294"] {
            assert_eq!(literal(text), ["one", "294", "en", ""], "{text}");
        }
        assert_eq!(literal("ONE • EN\n015")[1], "15");
        for text in ["ONE • EN\n1101", "1101\nONE • EN", "ONE·EN\n1101\n2024"] {
            assert_eq!(literal(text), ["one", "1101", "en", ""], "{text}");
        }
        assert_eq!(literal("ONE • EN\n1992")[1], "1992");
        assert_eq!(literal("ONE • EN\n2100")[1], "2100");
        for text in [
            "294",
            "ONE •\n294",
            "ONE • EN\n29",
            "1101",
            "ONE •\n1101",
            "ONE • EN\n1993",
            "ONE • EN\n2024",
            "ONE • EN\n2099",
            "ONE • EN\n© 2024",
            "ONE • EN\n11012",
            "ONE • EN\n1101\n123",
            "ONE • EN\n1101\n1102",
            "ONE • EN\n294 a",
            "ONE • EN\n3/3",
            "ONE • EN\n294\n123",
        ] {
            let all = read_all(text);
            let has_number = all.iter().any(|footer| footer.number.literal.is_some());
            assert!(!has_number || text.contains("3/3"), "{text}: {all:?}");
        }
        // Havendo número escrito como os outros, é ele.
        let read = read("U 0071\nONE • EN\n294").unwrap();
        assert_eq!(read.number.literal.as_deref(), Some("71"));
    }

    #[test]
    fn a_number_without_its_fraction_is_loose() {
        for (text, expected) in [
            ("197", vec![("197", None)]),
            ("197/", vec![("197", None)]),
            ("Coast, Inc. 197/", vec![("197", None)]),
            ("197/2x9 M", vec![("197", None)]),
            ("045/ R", vec![("45", None)]),
            ("197 269 M", vec![("197", Some(269))]),
            ("197 269M\nELD EN", vec![("197", Some(269))]),
            ("197 2x9 M", vec![("197", None)]),
            ("197/269 M", vec![]),
            ("1-49/", vec![]),
            ("1 49 350", vec![]),
            ("14 9/350", vec![]),
            ("/269 M", vec![]),
            ("3/", vec![]),
            ("001 025 T", vec![]),
            ("2227", vec![("2227", None)]),
            ("2022\nSLD • EN", vec![("2022", None)]),
            ("2005/", vec![("2005", None)]),
            ("22271", vec![]),
            ("20240218", vec![("20240218", None)]),
            ("2019 Wizards", vec![]),
            ("197 2019 Wizards", vec![]),
            ("197 Fulana", vec![]),
        ] {
            let loose = loose_numbers(text);
            let loose = loose.iter().map(|footer| {
                let number = footer.number.literal.as_deref().unwrap();
                (number, footer.total)
            });
            assert_eq!(loose.collect::<Vec<_>>(), expected, "{text}");
        }
    }

    #[test]
    fn a_code_line_of_any_set() {
        for text in ["XYZ • EN", "XYZ EN", "XYZEN", "0123/280 R\nSOA • PT Fulano"] {
            assert!(code_line(text).is_some(), "{text}");
        }
        for text in [
            "& 1993-2001 Wizards of the Coast, Inc. 149/350",
            "Illus. Fulano de Tal",
            "",
        ] {
            assert!(code_line(text).is_none(), "{text}");
        }
    }

    #[test]
    fn the_sign_is_the_dot_or_the_star() {
        for (text, sign) in [
            ("0057 R\nNEO ★ EN", Some(Sign::Star)),
            ("0057 R\nNEO * EN", Some(Sign::Star)),
            ("0057 R\nNEO • EN", Some(Sign::Dot)),
            ("0057 R\nNEO EN", None),
        ] {
            assert_eq!(read(text).unwrap().sign, sign, "{text}");
        }
    }

    /// Na foto escura ou sem foco, o ponto e a estrela saem como outro sinal: o código vale, e o sinal não
    /// diz se a carta é foil.
    #[test]
    fn a_misread_sign_is_a_space() {
        for sign in ["=", "+", "±", "≠", ">", "，", " ± "] {
            let text = format!("0057 R\nNEO{sign}EN Fulano");
            let footer = read(&text).unwrap();
            assert_eq!(footer.set.literal.as_deref(), Some("neo"), "{text}");
            assert_eq!((footer.lang, footer.sign), (Some("en"), None), "{text}");
            // Como sem sinal nenhum, o código que o índice não tem não é edição.
            assert_eq!(literal(&format!("0057 R\nXYZ{sign}EN"))[0], "", "{text}");
        }
        for text in [
            "0057 R\nNEO/DE",
            "0057 R\nNEO≠≠EN",
            "0057 R\nNEO≠",
            "0057 R\nFulano NEO≠EN",
            "0057 R\nNEO≠Fulano",
        ] {
            assert_eq!(literal(text)[0], "", "{text}");
        }
    }

    #[test]
    fn a_code_alone_in_its_line() {
        for (line, code) in [
            ("NEC", Some("nec")),
            (" C18. ", Some("c18")),
            ("NEC LEN", None),
            ("Nec", None),
            ("EN", None),
            ("128", None),
            ("", None),
        ] {
            assert_eq!(lone_code(line).as_deref(), code, "{line}");
        }
    }

    #[test]
    fn the_year_of_the_legal_line() {
        for (line, expected) in [
            ("& 1993-2010 Wizards of the Coast LLC 171/249", Some(2010)),
            ("1996Wi ds of the Coast, Inc.", Some(1996)),
            ("© 2022", Some(2022)),
            ("19932010 Wizards of the Coast", Some(2010)),
            ("&1993-201 Wizards", Some(1993)),
            ("9932011C7", Some(2011)),
            ("19932011a", Some(2011)),
            ("9932011izand", Some(2011)),
            // O número da carta, e o que não é ano.
            ("R 2010", None),
            ("2010", None),
            ("Wizards 20101", None),
            ("Wizards 1492", None),
            ("9931492", None),
            ("9922011", None),
            ("99320111", None),
            ("59932011", None),
            ("993201", None),
        ] {
            assert_eq!(year(line), expected, "{line}");
        }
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
