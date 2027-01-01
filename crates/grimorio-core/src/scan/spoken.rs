//! Em que idioma está a carta lida. O rodapé o diz desde julho de 2014. Antes disso só há o nome, e
//! ele só responde quando é de um idioma só.

use std::collections::{BTreeMap, BTreeSet};

use super::{CardNo, CardReading, LANGS, NameBook, Print, ReadLang, ScanCard, ScanIndex};
use crate::storage::StoreError;
use crate::text::name_key;

/// Os idiomas de que o índice tem os nomes.
const NAMED: [&str; 2] = ["en", "pt"];

impl CardReading {
    /// O idioma da carta ou, se não dá para saber, os que ela pode ter. `footers` são os idiomas
    /// lidos no rodapé e quantas vezes cada um; `prints`, as impressões da resposta, e `is_all` diz
    /// que a carta é uma delas. `is_shared`: a portuguesa de alguma traz o nome em inglês.
    pub(super) fn spoken(
        &self,
        card_read: Option<(CardNo, bool)>,
        (prints, is_all, is_shared): (&[Print], bool, bool),
        footers: &BTreeMap<&'static str, usize>,
        names: &NameBook,
    ) -> (Option<ReadLang>, Vec<String>) {
        let has = |lang: &str| {
            let mut langs = prints.iter().flat_map(|print| &print.langs);
            langs.any(|own| own.lang == lang)
        };
        let card = card_read.map(|(card, _)| card);
        let keys = card.map_or_default(|card| self.exact_keys(card));
        let usual = card_read.filter(|(_, is_title)| !is_title);
        let by_name = usual.and_then(|(card, _)| self.lang_of_name(card, names));
        let most = footers.iter().max_by_key(|(_, times)| **times);
        let mut found: BTreeSet<&str> = BTreeSet::new();
        if let Some((most, _)) = most {
            found.insert(most);
            found.extend(footers.keys().filter(|lang| has(lang)));
            let is_denied = |card| {
                let mut keys = keys.iter();
                !keys.any(|key| names.is_spoken_in(card, key, most))
            };
            // O idioma que o índice não dá à impressão pode ser o de uma que falta nele: fica como se leu.
            if has(most) && !keys.is_empty() && card.is_some_and(is_denied) {
                found.extend(by_name);
            }
        } else if let Some(lang) = by_name.filter(|lang| *lang != "en" || !is_shared) {
            found.insert(lang);
        } else if card.is_some() || !prints.is_empty() {
            found.extend(NAMED);
        }
        if most.is_none() && is_all {
            found.retain(|lang| has(lang));
        }
        if found.len() > 1 {
            let all = LANGS.iter().filter(|lang| found.contains(*lang));
            return (None, all.map(|lang| (*lang).to_owned()).collect());
        }
        let lang = found.pop_first().map(|lang| ReadLang {
            lang: lang.to_owned(),
            is_known: has(lang),
        });
        (lang, Vec::new())
    }

    /// O nome alternativo da carta, se foi lido por inteiro e é o único que se leu dela.
    pub(super) fn title_of(
        &self,
        card: &ScanCard,
        index: &dyn ScanIndex,
    ) -> Result<Option<String>, StoreError> {
        let read = self
            .names
            .values()
            .filter_map(|cards| cards.get(&card.card));
        let read: BTreeSet<_> = read.flatten().collect();
        let exact = self.exact_keys(card.card);
        let (Some(key), 1) = (exact.first(), read.len()) else {
            return Ok(None);
        };
        let mut usual = std::iter::once(&*card.name).chain(card.name.split(" // "));
        if usual.any(|name| name_key(name) == **key) {
            return Ok(None);
        }
        let prints = index.printings(card.card)?;
        let mut titles = prints.into_iter().flat_map(|print| print.titles);
        Ok(titles.find(|title| name_key(title) == **key))
    }

    /// Os nomes desta carta lidos por inteiro, em qualquer quadro.
    fn exact_keys(&self, card: CardNo) -> BTreeSet<&String> {
        let read = self.names.iter().filter_map(|(seq, cards)| {
            let exact = self.exact_in.get(seq)?;
            Some(cards.get(&card)?.iter().filter(|key| exact.contains(*key)))
        });
        read.flatten().collect()
    }

    /// O idioma que o nome lido diz. Precisa de um nome inteiro, e que os de todos os quadros, também
    /// os só parecidos, sejam do mesmo idioma: "Justica" fica a uma letra de "Justice".
    fn lang_of_name(&self, card: CardNo, names: &NameBook) -> Option<&'static str> {
        if self.exact_keys(card).is_empty() {
            return None;
        }
        let read = self.names.values().filter_map(|cards| cards.get(&card));
        let mut langs = read.flatten().map(|key| names.only_lang(card, key));
        let first = langs.next()??;
        langs.all(|lang| lang == Some(first)).then_some(first)
    }
}
