//! O que prova uma carta, para ela entrar sem perguntar: a mesma leitura limpa em dois quadros.
//! Quantos quadros leram outra coisa não importa. O que desmente faz perguntar, lido uma vez que
//! seja, e o resto é ruído: o quadro em que veio não conta.

use std::collections::{BTreeMap, BTreeSet};

use super::{
    CardNo, CardReading, FooterReading, NameBook, Print, ScanIndex, is_one_sign_away, is_token,
    literal, printed,
};
use crate::storage::StoreError;

/// Em quantos quadros a mesma leitura tem de vir.
pub(super) const FRAMES: usize = 2;

impl CardReading {
    /// Quantos quadros limpos trazem juntos o mesmo nome desta impressão e o rodapé dela. O nome
    /// parecido precisa do código e do número. Ao exato basta o número com o total.
    pub(super) fn proofs(&self, print: &Print, all: &[Print], names: &NameBook) -> usize {
        let exact = self.names_of(print, all, names, true);
        self.proofs_by_code(print, all, names)
            .max(self.clean_frames(&exact, print, |footer| {
                footer.number.literal.as_ref() == Some(&print.printed_number)
                    && footer.total.is_some()
                    && footer.total == print.printed_total
            }))
    }

    fn proofs_by_code(&self, print: &Print, all: &[Print], names: &NameBook) -> usize {
        // "302 R" pode ser o que sobrou de "012/302 R".
        let is_total = print.printed_total.map(|total| total.to_string()).as_ref()
            == Some(&print.printed_number);
        self.clean_frames(&self.names_of(print, all, names, false), print, |footer| {
            literal(footer) == Some(printed(print)) && !(is_total && footer.total.is_none())
        })
    }

    fn clean_frames(
        &self,
        names: &BTreeMap<&String, BTreeSet<u64>>,
        print: &Print,
        is_its: impl Fn(&FooterReading) -> bool,
    ) -> usize {
        let mut noise = self.denials(print);
        noise.extend(self.frames(|footer| {
            let totals = footer.total.zip(print.printed_total);
            totals.is_some_and(|(read, printed)| read != printed)
        }));
        let read = self.frames(|footer| !is_token(footer) && is_its(footer));
        let is_clean = |seq: &&u64| read.contains(seq) && !noise.contains(seq);
        let times = names.values();
        let times = times.map(|frames| frames.iter().filter(is_clean).count());
        times.max().unwrap_or(0)
    }

    /// O nome exato, o mesmo, é desta impressão em dois quadros?
    pub(super) fn has_exact_name(&self, print: &Print, all: &[Print], names: &NameBook) -> bool {
        let names = self.names_of(print, all, names, true);
        names.values().any(|frames| frames.len() >= FRAMES)
    }

    /// O nome exato da carta, o mesmo, em dois quadros sem rodapé de outra?
    pub(super) fn is_named_twice(
        &self,
        card: CardNo,
        index: &dyn ScanIndex,
    ) -> Result<bool, StoreError> {
        let mut noise: BTreeSet<u64> = BTreeSet::new();
        for ((set, number), frames) in &self.literal {
            let prints = index.at(set, number)?;
            if !prints.iter().any(|print| print.card == card) {
                noise.extend(frames);
            }
        }
        let mut times: BTreeMap<&String, usize> = BTreeMap::new();
        for (seq, read) in self.exact_in.iter().filter(|(seq, _)| !noise.contains(seq)) {
            let own = self.names.get(seq).and_then(|cards| cards.get(&card));
            for key in own.into_iter().flatten().filter(|key| read.contains(*key)) {
                *times.entry(key).or_default() += 1;
            }
        }
        Ok(times.into_values().any(|times| times >= FRAMES))
    }

    /// O código e o número provam que a carta é esta, e não uma destas, de nome maior? O rodapé de
    /// uma delas basta para não provar, e também o que está a um sinal de uma: o reflexo que erra um
    /// algarismo erra igual em todos os quadros. O rodapé de carta nenhuma destas, repetido, também:
    /// pode ser o de uma impressão que o índice não tem.
    pub(super) fn is_card_proven(
        &self,
        card: CardNo,
        wholes: &[CardNo],
        index: &dyn ScanIndex,
    ) -> Result<bool, StoreError> {
        let mut own = Vec::new();
        for ((set, number), frames) in &self.literal {
            let prints = index.at(set, number)?;
            let is_of = |cards: &[CardNo]| prints.iter().any(|print| cards.contains(&print.card));
            if is_of(wholes) || (frames.len() >= FRAMES && !is_of(&[card])) {
                return Ok(false);
            }
            own.extend(prints.into_iter().filter(|print| print.card == card));
        }
        if own.is_empty() {
            return Ok(false);
        }
        let all = index.printings(card)?;
        own.retain(|print| self.proofs_by_code(print, &all, index.names()) >= FRAMES);
        for whole in wholes {
            if own.is_empty() {
                break;
            }
            let others = index.printings(*whole)?;
            own.retain(|print| {
                let mut others = others.iter();
                !others
                    .any(|other| is_one_sign_away(print, other) || self.has_total_of(other, print))
            });
        }
        Ok(!own.is_empty())
    }

    /// Leu-se o número e o total da outra, que não são os desta?
    fn has_total_of(&self, other: &Print, print: &Print) -> bool {
        let is_of = |footer: &FooterReading, print: &Print| {
            footer.number.literal.as_ref() == Some(&print.printed_number)
                && footer.total.is_some()
                && footer.total == print.printed_total
        };
        let mut footers = self.footers.iter();
        footers.any(|(footer, _)| is_of(footer, other) && !is_of(footer, print))
    }
}
