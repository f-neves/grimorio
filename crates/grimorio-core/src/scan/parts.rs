//! O nome que é pedaço do de outra carta. "Carrion Feeder" com o fim coberto pelo reflexo se lê
//! "Carrion", que também é carta, e nada na leitura mostra o corte. Por isso esse nome sozinho não
//! decide, por mais quadros que o repitam: é o mesmo reflexo em todos.

use std::collections::{BTreeMap, BTreeSet};

use super::codeless::ask;
use super::{
    Answer, CardNo, CardReading, Limits, List, MOST, NameBook, Outcome, Print, ScanIndex, Why,
    fits, literal,
};
use crate::storage::StoreError;

/// Quantas cartas de nome maior entram na pergunta da edição, se couberem.
const WHOLE: usize = 3;

impl CardReading {
    /// As outras cartas de que o nome lido pode ser um pedaço, da de nome mais curto à de mais
    /// comprido. Valem o texto, e o nome desta que ele parece ser.
    pub(super) fn wholes(&self, card: CardNo) -> Vec<CardNo> {
        let keys = self.texts.get(&card).into_iter().flatten();
        let mut found = BTreeMap::new();
        for (whole, length) in keys.filter_map(|key| self.wholes.get(key)).flatten() {
            let shortest = found.entry(*whole).or_insert(*length);
            *shortest = (*length).min(*shortest);
        }
        // O nome desta carta pode conter o texto lido, e não é outra.
        found.remove(&card);
        let mut found: Vec<_> = found
            .into_iter()
            .map(|(card, length)| (length, card))
            .collect();
        found.sort_unstable();
        found.into_iter().map(|(_, card)| card).collect()
    }

    /// Guarda um texto em que a carta foi achada, ou o nome dela com que ele se parece. Procurar nos
    /// nomes custa mais que tudo no quadro, e o mesmo texto vem em quase todos.
    pub(super) fn keep_text(&mut self, card: CardNo, key: &str, names: &NameBook) {
        self.texts.entry(card).or_default().insert(key.to_owned());
        if !self.wholes.contains_key(key) {
            self.wholes.insert(key.to_owned(), names.wholes(key));
        }
    }

    /// Mais quadros leram, sem trocar sinal, o código e o número de uma impressão desta carta, e de
    /// nenhuma de nome maior, do que outro rodapé?
    pub(super) fn is_proven(
        &self,
        card: CardNo,
        wholes: &[CardNo],
        index: &dyn ScanIndex,
    ) -> Result<bool, StoreError> {
        let (mut own, mut other) = (BTreeSet::new(), BTreeSet::new());
        let mut denied: Option<BTreeSet<u64>> = None;
        for ((set, number), frames) in &self.literal {
            let prints = index.at(set, number)?;
            let is_whole = prints.iter().any(|print| wholes.contains(&print.card));
            match prints.iter().find(|print| print.card == card) {
                Some(print) if !is_whole => {
                    own.extend(frames);
                    let denials = self.denials(print);
                    denied = Some(match denied {
                        Some(before) => before.intersection(&denials).copied().collect(),
                        None => denials,
                    });
                }
                _ => other.extend(frames),
            }
        }
        other.extend(denied.unwrap_or_default());
        Ok(own.difference(&other).count() > other.len())
    }

    /// Destas cartas, as que estão num rodapé lido por inteiro.
    pub(super) fn with_footer(
        &self,
        cards: &[CardNo],
        index: &dyn ScanIndex,
    ) -> Result<Vec<Print>, StoreError> {
        let mut found = Vec::new();
        for (set, number) in self
            .footers
            .iter()
            .filter_map(|(footer, _)| literal(footer))
        {
            let prints = index.at(set, number)?;
            found.extend(
                prints
                    .into_iter()
                    .filter(|print| cards.contains(&print.card)),
            );
        }
        Ok(found)
    }

    /// Das cartas lidas, as de nome maior que o de outra lida. Vêm antes: a outra pode ser o que
    /// sobrou delas.
    pub(super) fn read_whole(&self, cards: &[CardNo]) -> BTreeSet<CardNo> {
        if cards.len() < 2 {
            return BTreeSet::new();
        }
        let whole = cards.iter().flat_map(|card| self.wholes(*card));
        whole.filter(|card| cards.contains(card)).collect()
    }
}

/// A resposta do modo da edição, com as cartas de nome maior entre as opções. A que ia entrar sem o
/// código e o número lidos vira pergunta.
pub(super) fn check(
    answer: Answer,
    reading: &CardReading,
    index: &dyn ScanIndex,
    limits: &Limits,
) -> Result<Answer, StoreError> {
    let entered = match &answer.outcome {
        Outcome::Enter(print) => vec![(**print).clone()],
        Outcome::AskFinish { prints } => prints.to_vec(),
        Outcome::AskPrint { .. } => Vec::new(),
        _ => return Ok(answer),
    };
    let named = reading.named();
    let whole = reading.read_whole(&named);
    let is_one = named.len() == 1 || !whole.is_empty();
    let piece = named.iter().find(|card| is_one && !whole.contains(card));
    let Some(card) = entered.first().map(|print| print.card).or(piece.copied()) else {
        return Ok(answer);
    };
    let wholes = reading.wholes(card);
    if wholes.is_empty() || reading.is_proven(card, &wholes, index)? {
        return Ok(answer);
    }
    // A mais nova das que os limites deixam. Se não deixam nenhuma, a mais nova: eles também não
    // provam que a carta é a lida.
    let newest = |card: &CardNo| -> Result<Option<Print>, StoreError> {
        let mut prints = index.printings(*card)?;
        prints.sort_by_cached_key(|print| (fits(print, limits), print.released_at.clone()));
        Ok(prints.pop())
    };
    let mut suggested = reading.with_footer(&wholes, index)?;
    let answer = if entered.is_empty() {
        answer
    } else {
        let why = if suggested.is_empty() {
            Why::NearNames
        } else {
            Why::FooterOfAnotherCard
        };
        let all = index.printings(card)?;
        Answer {
            is_final: false,
            ..ask(limits, why, &entered[0], &entered[1..], &all)
        }
    };
    let Outcome::AskPrint { prints, has_more } = answer.outcome else {
        return Ok(answer);
    };
    for card in &whole {
        suggested.extend(newest(card)?);
    }
    let mut others = Vec::new();
    for whole in wholes.iter().take(MOST) {
        others.extend(newest(whole)?);
    }
    let has_more = has_more || prints.len() + wholes.len() > MOST;
    let mut list = List {
        limits,
        read: Vec::new(),
        pinned: Vec::new(),
        prints: Vec::new(),
    };
    // Na lista que já estava cheia só uma toma lugar de impressão da carta lida.
    let kept = if entered.is_empty() { 1 } else { WHOLE };
    // A do rodapé lido, ou de nome lido inteiro noutro quadro, é a sugestão. As outras vêm
    // depois das impressões da carta lida.
    list.add(suggested);
    list.add(prints.iter().take(MOST - kept).cloned());
    list.add(others.iter().take(WHOLE).cloned());
    list.add(prints);
    list.add(others);
    list.prints.truncate(MOST);
    Ok(Answer {
        outcome: Outcome::AskPrint {
            prints: list.prints,
            has_more,
        },
        ..answer
    })
}
