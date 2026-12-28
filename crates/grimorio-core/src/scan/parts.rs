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
/// Quantos textos uma leitura guarda. Cada um se procura em todos os nomes. O que passa disto não
/// se guarda, e a leitura só pergunta: ele podia ser o pedaço de um nome maior.
const TEXTS: usize = 256;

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
        if !self.wholes.contains_key(key) {
            if self.wholes.len() >= TEXTS {
                self.has_lost_text = true;
                return;
            }
            self.wholes.insert(key.to_owned(), names.wholes(key));
        }
        self.texts.entry(card).or_default().insert(key.to_owned());
    }

    /// O nome lido decide que a carta é esta? Não, se pode ser um pedaço do de outra e o rodapé não
    /// prova que é o dela, nem depois de se perder um texto.
    pub(super) fn is_settled(
        &self,
        card: CardNo,
        index: &dyn ScanIndex,
    ) -> Result<bool, StoreError> {
        let wholes = self.wholes(card);
        Ok(!self.has_lost_text && (wholes.is_empty() || self.is_proven(card, &wholes, index)?))
    }

    /// As de nome maior de cada carta que o rodapé não prova, uma de cada por vez, e de quantas
    /// destas elas são.
    pub(super) fn open_wholes(
        &self,
        cards: &[CardNo],
        index: &dyn ScanIndex,
    ) -> Result<(Vec<CardNo>, usize), StoreError> {
        let mut all = Vec::new();
        let mut pieces = 0;
        for card in cards.iter().take(MOST) {
            let wholes = self.wholes(*card);
            if !wholes.is_empty() && !self.is_proven(*card, &wholes, index)? {
                pieces += 1;
                all.extend(wholes.into_iter().enumerate());
            }
        }
        all.sort_by_key(|(place, _)| *place);
        let mut seen = BTreeSet::new();
        let all = all.into_iter().map(|(_, card)| card);
        Ok((all.filter(|card| seen.insert(*card)).collect(), pieces))
    }

    /// Mais quadros leram, sem trocar sinal, o código e o número de uma impressão desta carta do que
    /// outro rodapé, um deles com o nome dela, e nenhum leu o de uma de nome maior?
    fn is_proven(
        &self,
        card: CardNo,
        wholes: &[CardNo],
        index: &dyn ScanIndex,
    ) -> Result<bool, StoreError> {
        let (mut own, mut other) = (BTreeSet::new(), BTreeSet::new());
        let mut denied: Option<BTreeSet<u64>> = None;
        for ((set, number), frames) in &self.literal {
            let prints = index.at(set, number)?;
            // Uma vez basta: o reflexo que erra o número da carta certa erra igual em todos.
            if prints.iter().any(|print| wholes.contains(&print.card)) {
                return Ok(false);
            }
            match prints.iter().find(|print| print.card == card) {
                Some(print) if self.is_total(print) => {}
                Some(print) => {
                    own.extend(frames);
                    let denials = self.denials(print);
                    denied = Some(match denied {
                        Some(before) => before.intersection(&denials).copied().collect(),
                        None => denials,
                    });
                }
                None => other.extend(frames),
            }
        }
        other.extend(denied.unwrap_or_default());
        let votes: BTreeSet<_> = own.difference(&other).collect();
        let has_name = |seq: &u64| {
            let names = self.names.get(seq);
            names.is_some_and(|cards| cards.contains_key(&card))
        };
        Ok(votes.len() > other.len() && votes.into_iter().any(has_name))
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

    /// Das cartas lidas, as de nome maior que o de outra lida, e que não se leram pior que ela. Vêm
    /// antes: a outra pode ser o que sobrou delas.
    pub(super) fn read_whole(&self, cards: &[CardNo]) -> BTreeSet<CardNo> {
        if cards.len() < 2 {
            return BTreeSet::new();
        }
        let whole = cards.iter().flat_map(|card| {
            let far = self.distance(*card);
            let whole = self.wholes(*card).into_iter();
            whole.filter(move |whole| self.distance(*whole) <= far)
        });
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
    let card = match entered.first() {
        Some(print) if reading.is_settled(print.card, index)? => return Ok(answer),
        Some(print) => Some(print.card),
        None => None,
    };
    let (wholes, pieces) = match card {
        Some(card) => reading.open_wholes(&[card], index)?,
        None => reading.open_wholes(&named, index)?,
    };
    if card.is_none() && wholes.is_empty() {
        return Ok(answer);
    }
    let whole = reading.read_whole(&named);
    // A mais nova das que os limites deixam. Se não deixam nenhuma, a mais nova: eles também não
    // provam que a carta é a lida.
    let newest = |card: &CardNo| -> Result<Option<Print>, StoreError> {
        let mut prints = index.printings(*card)?;
        prints.sort_by_cached_key(|print| (fits(print, limits), print.released_at.clone()));
        Ok(prints.pop())
    };
    let mut suggested = reading.with_footer(&wholes, index)?;
    suggested.truncate(WHOLE);
    let answer = if let Some(card) = card {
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
    } else {
        answer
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
    // Na lista que já estava cheia só uma por nome lido toma lugar de impressão da carta lida.
    let kept = card.map_or(pieces, |_| WHOLE).min(WHOLE);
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
