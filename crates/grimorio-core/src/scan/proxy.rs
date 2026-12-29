//! O que denuncia uma proxy: o rodapé moderno, com o código e o idioma, numa impressão de antes de
//! ele existir. Não prova nome nem edição, e só vale para a impressão que a resposta já traz.
//!
//! Acusar uma original é o pior erro daqui. Por isso basta um quadro para perguntar, e a certeza
//! pede dois limpos e nada lido em contrário.

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use super::proof::FRAMES;
use super::{CardReading, FooterReading, Print, ScanIndex, is_token, literal, printed};
use crate::storage::StoreError;

/// O primeiro dia de que há carta com o rodapé moderno, `AAAA-MM-DD`: quatro coleções de promos
/// saíram com ele antes da Magic 2015.
pub const MODERN_FOOTER: &str = "2014-07-01";

/// Uma original desta impressão pode trazer o rodapé moderno, com o código e o idioma?
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ModernFooter {
    Yes,
    /// O índice não basta para dizer: a edição tem carta dos dois tempos, ou há cópia posterior com
    /// o mesmo rodapé, como a da The List.
    Maybe,
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ProxySign {
    /// A pessoa responde.
    Doubt,
    /// Entra marcada, e a pessoa pode tirar a marca.
    Certain,
}

/// O que se viu na carta.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProxyClue {
    /// O rodapé moderno numa carta antiga.
    ModernFooter,
    /// "Proxy" escrito na carta. O leitor o vê depois da resposta: nenhuma [`super::Decision`] o
    /// traz.
    Printed,
}

/// A impressão que tem sinal de proxy. A que não tem não aparece em lugar nenhum.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxyMark {
    /// Edição e número no Scryfall.
    pub set: String,
    pub number: String,
    pub sign: ProxySign,
    pub clue: ProxyClue,
}

const SIGNS: [(ProxySign, &str); 2] =
    [(ProxySign::Doubt, "Doubt"), (ProxySign::Certain, "Certain")];
const CLUES: [(ProxyClue, &str); 2] = [
    (ProxyClue::ModernFooter, "ModernFooter"),
    (ProxyClue::Printed, "Printed"),
];

/// As marcas em texto, como a leva as guarda: `Certain ModernFooter por 195`, uma por linha.
/// `None` sem nenhuma.
pub fn marks_text(marks: &[ProxyMark]) -> Option<String> {
    let mut text = String::new();
    for mark in marks {
        let sign = SIGNS.iter().find(|(sign, _)| *sign == mark.sign)?.1;
        let clue = CLUES.iter().find(|(clue, _)| *clue == mark.clue)?.1;
        let line = if text.is_empty() { "" } else { "\n" };
        write!(text, "{line}{sign} {clue} {} {}", mark.set, mark.number).ok()?;
    }
    (!text.is_empty()).then_some(text)
}

/// As de [`marks_text`]. A que este programa não conhece fica de fora: a leva pode ser de outra
/// versão.
pub fn marks_from(text: &str) -> Vec<ProxyMark> {
    let mark = |line: &str| {
        let mut words = line.splitn(4, ' ');
        let (sign, clue) = (words.next()?, words.next()?);
        Some(ProxyMark {
            sign: SIGNS.iter().find(|(_, name)| *name == sign)?.0,
            clue: CLUES.iter().find(|(_, name)| *name == clue)?.0,
            set: words.next()?.to_owned(),
            number: words.next()?.to_owned(),
        })
    };
    text.lines().filter_map(mark).collect()
}

/// O que a leitura diz de uma impressão.
pub(super) struct Found {
    pub(super) mark: ProxyMark,
    /// Outro quadro ainda pode dar a certeza.
    pub(super) is_waiting: bool,
}

impl CardReading {
    /// O sinal nesta impressão. `whole` é esta leitura com os quadros que só desmentem: eles
    /// levantam a dúvida e tiram a certeza, e nunca a dão.
    pub(super) fn proxy_sign(
        &self,
        whole: &Self,
        print: &Print,
        index: &dyn ScanIndex,
    ) -> Result<Option<Found>, StoreError> {
        let is_modern = |footer: &FooterReading| {
            footer.lang.is_some()
                && !footer.is_promo
                && !is_token(footer)
                && literal(footer) == Some(printed(print))
        };
        let mut footers = whole.footers.iter();
        if print.modern_footer == ModernFooter::Yes || !footers.any(|(footer, _)| is_modern(footer))
        {
            return Ok(None);
        }
        let can_settle = print.modern_footer == ModernFooter::Never && !whole.has_other(print);
        let is_certain = can_settle && {
            let all = index.printings(print.card)?;
            // O total que esta impressão não tem pode ser o de outra edição, com o código de uma
            // carta ao lado.
            let is_its = |footer: &FooterReading| {
                let has_its_total = footer.total.is_none() || footer.total == print.printed_total;
                is_modern(footer) && has_its_total
            };
            self.proofs_by_code(print, &all, index.names(), is_its) >= FRAMES
        };
        let sign = if is_certain {
            ProxySign::Certain
        } else {
            ProxySign::Doubt
        };
        Ok(Some(Found {
            is_waiting: can_settle && !is_certain,
            mark: ProxyMark {
                set: print.set.clone(),
                number: print.number.clone(),
                sign,
                clue: ProxyClue::ModernFooter,
            },
        }))
    }

    /// Leu-se, em algum quadro, código, número ou nome que não são desta impressão? O rodapé
    /// moderno pode então ser o de outra carta à vista.
    fn has_other(&self, print: &Print) -> bool {
        let is_number = |footer: &FooterReading| {
            let read = footer.number.literal.as_ref();
            read.is_some_and(|read| *read != print.printed_number)
        };
        self.has_strange_code
            || !self.crowded.is_empty()
            || !self.denials(print).is_empty()
            || self.loose.iter().any(|(footer, _)| is_number(footer))
            || self.exact.iter().any(|cards| !cards.contains(&print.card))
    }
}
