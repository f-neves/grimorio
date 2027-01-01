//! Quando a estrela do rodapé basta para dizer que a carta é foil, sem perguntar.

use super::proof::FRAMES;
use super::{CardReading, Decision, FooterReading, Limits, Outcome, ScanIndex, Sign};
use crate::csv::CardFinish;
use crate::storage::StoreError;

impl CardReading {
    /// A resposta é foil? `whole` é a leitura com os quadros que só desmentem.
    ///
    /// A estrela tem de vir em dois quadros limpos, no rodapé com o código, o número e o idioma da
    /// resposta. Um ponto em qualquer quadro basta para não ser, e também outro idioma. A cópia
    /// impressa traz a estrela da original, e por isso qualquer sinal de proxy também basta.
    pub(super) fn is_foil(
        &self,
        whole: &Self,
        decision: &Decision,
        index: &dyn ScanIndex,
        limits: &Limits,
    ) -> Result<bool, StoreError> {
        let (Outcome::Enter(print), Some(lang)) = (&decision.outcome, &decision.lang) else {
            return Ok(false);
        };
        let is_lang = |read: &str| read == lang.lang;
        let is_against = |footer: &FooterReading| {
            footer.sign == Some(Sign::Dot) || footer.lang.is_some_and(|read| !is_lang(read))
        };
        if limits.finish == Some(CardFinish::Nonfoil)
            || !decision.proxies.is_empty()
            || !decision.maybe_langs.is_empty()
            || whole.footers.iter().any(|(footer, _)| is_against(footer))
        {
            return Ok(false);
        }
        let shiny = print.finishes.iter();
        let mut shiny = shiny.filter(|one| **one != CardFinish::Nonfoil);
        let (Some(only), None) = (shiny.next(), shiny.next()) else {
            return Ok(false);
        };
        let mut own = print.langs.iter().filter(|own| is_lang(&own.lang));
        if !own.any(|own| own.finishes.contains(only)) {
            return Ok(false);
        }
        let all = index.printings(print.card)?;
        let times = self.proofs_by_code(print, &all, index.names(), |footer| {
            footer.sign == Some(Sign::Star) && footer.lang.is_some_and(is_lang)
        });
        Ok(times >= FRAMES)
    }
}
