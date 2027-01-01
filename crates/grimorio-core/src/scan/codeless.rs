//! A carta que não traz o código da edição. Até julho de 2014 o rodapé só tem "149/350", e até
//! 1998 nem isso.
//!
//! Duas regras a deixam entrar sem perguntar, medidas contra o índice inteiro em 27/12/2026. O
//! símbolo da coleção, quando houver quem o leia, entra em [`by_number`]: tira candidatas.

use std::collections::{BTreeMap, BTreeSet};

use super::proof::FRAMES;
use super::{
    Answer, CardNo, CardReading, FooterReading, Limits, List, Outcome, Print, PrintKind, ScanIndex,
    Why, disagreement, fits, footer::is_date, is_foreign, is_near_number, is_token,
};
use crate::csv::CardFinish;
use crate::storage::StoreError;

/// O primeiro dia em que o rodapé trouxe o código: o da Magic 2015.
const FIRST_CODE: &str = "2014-07-18";
/// Com índice mais velho, a carta de uma impressão só já pode ter outra. Das impressões lançadas
/// em 90 dias, 9% são de cartas que só tinham uma.
const OLDEST_DAYS: i64 = 14;
/// O índice pode ser de amanhã, pelo fuso de cada um. Mais que isso, o relógio está errado.
const EARLIEST_DAYS: i64 = -1;

/// Se o relógio está antes da data do índice. Enquanto está, a impressão única sempre pergunta.
pub fn is_clock_behind(updated_at: &str, today: &str) -> bool {
    age_in_days(updated_at, today).is_some_and(|days| days < EARLIEST_DAYS)
}

/// `None` se o que se leu não basta: as outras regras respondem.
pub(super) fn answer(
    reading: &CardReading,
    index: &dyn ScanIndex,
    limits: &Limits,
    today: &str,
) -> Result<Option<Answer>, StoreError> {
    let is_other = |footer: &FooterReading| footer.is_promo || is_token(footer);
    let has_other = reading.footers.iter().any(|(footer, _)| is_other(footer));
    let named = reading.named();
    let [card] = named[..] else {
        return Ok(None);
    };
    if has_other || !reading.literal.is_empty() {
        return Ok(None);
    }
    let all = index.printings(card)?;
    let rivals = reading.rivals(index, limits)?;
    if !rivals.is_empty() {
        let is_read = |print: &&Print| {
            let mut footers = reading.footers.iter();
            footers.any(|(footer, _)| footer.number.literal.as_ref() == Some(&print.printed_number))
        };
        let print = all.iter().find(is_read).or(all.first());
        return Ok(print.map(|print| ask(reading, limits, Why::SeveralCards, print, &rivals, &all)));
    }
    let by_number = by_number(reading, index, limits, &all);
    let is_waiting = |answer: &Answer| answer.why == Why::NeedsAnotherFrame;
    if by_number.as_ref().is_some_and(|answer| !is_waiting(answer)) {
        return Ok(by_number);
    }
    let is_fresh = age_in_days(index.updated_at(), today)
        .is_some_and(|days| (EARLIEST_DAYS..=OLDEST_DAYS).contains(&days));
    // O rodapé certo num quadro só não tira da impressão única o que o nome já lhe dava.
    let only = only_printing(reading, index, limits, card, &all).filter(|_| is_fresh);
    Ok(only.or(by_number))
}

/// Nome, número e total, quando só uma impressão da carta tem aquele número.
fn by_number(
    reading: &CardReading,
    index: &dyn ScanIndex,
    limits: &Limits,
    all: &[Print],
) -> Option<Answer> {
    let has_place = |footer: &FooterReading| !footer.set.is_empty() || footer.lang.is_some();
    if reading.has_code_line || reading.footers.iter().any(|(footer, _)| has_place(footer)) {
        return None;
    }
    let mut read: BTreeMap<(&String, u32), BTreeSet<u64>> = BTreeMap::new();
    for (footer, frames) in &reading.footers {
        if let Some(key) = footer.number.literal.as_ref().zip(footer.total) {
            read.entry(key).or_default().extend(frames);
        }
    }
    let ((number, total), frames) = read.into_iter().max_by_key(|(_, frames)| frames.len())?;

    let is_possible = |print: &&Print| {
        has_unknown_footer(print) || (print.printed_number == *number && fits(print, limits))
    };
    let mut left: Vec<_> = all.iter().filter(is_possible).collect();
    let is_read = |print: &&Print| {
        !has_unknown_footer(print)
            && print.printed_total == Some(total)
            && *print.released_at < *FIRST_CODE
    };
    // Outra que pode trazer o mesmo rodapé empata com ela, ainda que falte um quadro.
    let is_alone = left.len() == 1;
    let named = |print: &Print| reading.named_frames(print, all, index.names());
    let mut own = left.iter().filter(|print| is_read(print));
    let print = *own.find(|print| !named(print).is_empty())?;
    let (others, seqs) = reading.read_others(print, all);
    if !others.is_empty() {
        let why = disagreement(&seqs, &frames);
        return Some(ask(reading, limits, why, print, &others, all));
    }
    let proofs = reading.proofs(print, all, index.names());
    if proofs == 0 || reading.denies_total(print) {
        return None;
    }

    let near = all.iter().filter(|other| {
        has_near_total(print, other) && other.printed_number != print.printed_number
    });
    let mut near: Vec<_> = near.cloned().collect();
    if !near.is_empty() {
        // As do número lido, da mais nova à mais velha, vão na frente das vizinhas: um terreno tem uma
        // dúzia de vizinhas, e a foil "188★", que traz o mesmo 188 impresso, sumiria da lista.
        let is_same = |other: &&Print| {
            other.printed_number == *number
                && other.key() != print.key()
                && other.printed_total.is_none_or(|other| other == total)
        };
        let mut same: Vec<_> = all.iter().filter(is_same).cloned().collect();
        same.sort_by(|one, other| other.released_at.cmp(&one.released_at));
        near.splice(0..0, same);
        return Some(ask(reading, limits, Why::NearPrinting, print, &near, all));
    }
    // Também a pergunta do acabamento, que já dá a edição como certa.
    if proofs < FRAMES {
        let answer = ask(reading, limits, Why::NeedsAnotherFrame, print, &[], all);
        return Some(Answer {
            is_final: false,
            is_first_likely: answer.is_first_likely && is_alone,
            ..answer
        });
    }
    if let Some([common, foil]) = finishes(&left) {
        // Em português a foil não tem número à parte: a comum vale pelos dois acabamentos.
        let own = match limits.finish {
            _ if named(foil).is_empty() => Some(common),
            Some(CardFinish::Nonfoil) => Some(common),
            Some(CardFinish::Foil) => Some(foil),
            _ => None,
        };
        if let Some(print) = own {
            return Some(enter(print, Why::NumberAndName, true, false));
        }
        let prints = Box::new([common.clone(), foil.clone()]);
        return Some(Answer::new(
            Outcome::AskFinish { prints },
            Why::TwinFinishes,
            true,
        ));
    }
    if left.len() > 1 {
        left.retain(|other| other.key() != print.key());
        let twins: Vec<_> = left.into_iter().cloned().collect();
        return Some(ask(reading, limits, Why::TwinPrintings, print, &twins, all));
    }
    let is_twin = |other: &&Print| has_unknown_footer(other) || other.printed_number == *number;
    let by_choice = all.iter().filter(is_twin).count() > 1;
    Some(enter(print, Why::NumberAndName, true, by_choice))
}

/// Pelo número e pelo total a outra se confunde com esta? O total igual não separa a vizinha: há
/// nove edições de 350.
pub(super) fn has_near_total(print: &Print, other: &Print) -> bool {
    let is_same = print.printed_number == other.printed_number;
    let totals = other.printed_total.zip(print.printed_total);
    (is_near_number(print, other) || (is_same && print.printed_set != other.printed_set))
        && totals.is_none_or(|(other, own)| other == own)
}

/// O rodapé dela é de outra, e o índice não sabe de qual: a reimpressão sem número de origem e a
/// promo de antes do código, que às vezes repete o da comum e às vezes tem número dela.
fn has_unknown_footer(print: &Print) -> bool {
    let is_own = print.printed_set == print.set;
    match print.kind {
        PrintKind::Regular => false,
        PrintKind::Reprint => is_own,
        PrintKind::Promo => *print.released_at < *FIRST_CODE,
    }
}

/// A comum e a foil, se as duas são o que sobrou e só o acabamento as separa. É assim da 7ª à
/// 10ª edição e na Unhinged. A comum também pode constar como foil, por causa dos idiomas em que
/// a foil não tem número à parte.
fn finishes<'a>(left: &[&'a Print]) -> Option<[&'a Print; 2]> {
    let [one, other] = *left else {
        return None;
    };
    let is_foil = |print: &Print| print.finishes == [CardFinish::Foil];
    let pair = if is_foil(other) {
        [one, other]
    } else {
        [other, one]
    };
    let [common, foil] = pair;
    let is_pair = is_foil(foil)
        && common.finishes.contains(&CardFinish::Nonfoil)
        && common.set == foil.set
        && common.kind == PrintKind::Regular
        && foil.kind == PrintKind::Regular;
    is_pair.then_some(pair)
}

/// O nome exato de uma carta de uma impressão só. Qualquer coisa do rodapé que não seja a dela
/// faz perguntar: o índice pode não ter a nova.
fn only_printing(
    reading: &CardReading,
    index: &dyn ScanIndex,
    limits: &Limits,
    card: CardNo,
    all: &[Print],
) -> Option<Answer> {
    let has_neighbour = reading
        .near
        .iter()
        .any(|(other, far)| *other != card && *far <= 1);
    if reading.distance(card) != Some(0) || has_neighbour {
        return None;
    }
    let [print] = all else {
        return None;
    };
    if !fits(print, limits) || print.has_token || print.has_named_token {
        return None;
    }
    let is_its = |field: &super::Field, own: &String| {
        field.is_empty()
            || field
                .literal
                .iter()
                .chain(&field.guesses)
                .any(|read| read == own)
    };
    let agrees = |footer: &FooterReading| {
        is_its(&footer.set, &print.printed_set)
            && is_its(&footer.number, &print.printed_number)
            && (footer.total.is_none() || footer.total == print.printed_total)
            && !is_foreign(footer, print)
    };
    let has_set = reading
        .footers
        .iter()
        .any(|(footer, _)| !footer.set.is_empty());
    let is_own = |(footer, _): &(FooterReading, Vec<u64>)| {
        let total = print.printed_total.map(|total| total.to_string());
        let number = footer.number.literal.as_ref();
        // O ano impresso não é o número de outra.
        number == Some(&print.printed_number)
            || number == total.as_ref()
            || number.is_some_and(|number| is_date(number))
    };
    let is_denied = (reading.has_code_line && !has_set)
        || reading.has_strange_code
        || !reading.loose.iter().all(is_own);
    let is_named = reading.has_exact_name(print, all, index.names());
    if is_denied || !is_named || !reading.footers.iter().all(|(footer, _)| agrees(footer)) {
        return None;
    }
    // Sem rodapé que o confirme, o nome não pode ser o que sobrou de outro nem com um erro.
    let read = reading.names_of(print, all, index.names(), true);
    let mut read = read.into_keys();
    if !reading.wholes(card).is_empty() || read.any(|key| index.names().is_near_piece(key, card)) {
        return None;
    }
    // Outro quadro ainda pode ler um rodapé que a desminta.
    Some(enter(print, Why::OnlyPrinting, false, false))
}

fn enter(print: &Print, why: Why, is_final: bool, by_choice: bool) -> Answer {
    Answer {
        by_choice,
        ..Answer::new(Outcome::Enter(Box::new(print.clone())), why, is_final)
    }
}

/// A lida, as que fazem perguntar e o resto da carta, da mais nova à mais velha. Com texto de promo à
/// vista, as promos que fazem perguntar vêm antes da lida.
pub(super) fn ask(
    reading: &CardReading,
    limits: &Limits,
    why: Why,
    print: &Print,
    doubts: &[Print],
    all: &[Print],
) -> Answer {
    let mut list = List {
        limits,
        read: doubts.to_vec(),
        pinned: Vec::new(),
        prints: Vec::new(),
    };
    let mut doubts = doubts.to_vec();
    doubts.sort_by_key(|print| reading.rank(print));
    let is_event = |other: &&Print| reading.rank(other) == 0;
    let events: Vec<_> = doubts.iter().filter(is_event).cloned().collect();
    let is_first_likely = match events.len() {
        0 => {
            let is_sure = why == Why::NeedsAnotherFrame && !reading.points_elsewhere(print, all);
            is_sure && !reading.has_event
        }
        promos => promos == 1 && why == Why::TwinPrintings,
    };
    list.add(events);
    list.add([print.clone()]);
    list.add(doubts);
    list.add(reading.by_clue_and_kind(all.to_vec()));
    list.ask(why, is_first_likely, true)
}

/// Quantos dias de uma data à outra. `None` se uma delas não se entende.
fn age_in_days(from: &str, to: &str) -> Option<i64> {
    Some(day_number(to)? - day_number(from)?)
}

/// Os dias desde 1/3 do ano zero, pelo calendário de hoje.
fn day_number(date: &str) -> Option<i64> {
    let mut parts = date.get(..10)?.split('-').map(str::parse::<i64>);
    let mut next = || parts.next()?.ok();
    let (year, month, day) = (next()?, next()?, next()?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || year < 1 {
        return None;
    }
    let year = if month > 2 { year } else { year - 1 };
    let days = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    Some(365 * year + year / 4 - year / 100 + year / 400 + days)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_between_dates() {
        for (from, to, days) in [
            ("2026-12-28T10:00:00+00:00", "2027-01-27", Some(30)),
            ("2028-02-28", "2028-03-01", Some(2)),
            ("2026-02-28", "2026-03-01", Some(1)),
            ("2026-12-28", "2026-12-27", Some(-1)),
            ("2026-13-01", "2026-12-27", None),
            ("", "2026-12-27", None),
        ] {
            assert_eq!(age_in_days(from, to), days, "{from} {to}");
        }
    }

    #[test]
    fn a_clock_before_the_index() {
        for (today, is_behind) in [
            ("2026-12-29", false),
            ("2026-12-27", false),
            ("2026-12-26", true),
            ("1970-01-01", true),
            ("2030-01-01", false),
            ("", false),
        ] {
            let index = "2026-12-28T10:00:00+00:00";
            assert_eq!(is_clock_behind(index, today), is_behind, "{today}");
        }
    }
}
