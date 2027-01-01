//! O que a tela de conferência sabe de cada linha da lista colada: se entra no deck, com
//! que carta, e o que dizer dela.

use std::collections::HashMap;

use grimorio_core::{
    csv::CardFinish,
    deck_import::{CardZone, ParsedEntry, has_quantity, parse_deck_list},
    deck_limit::{CopyRule, fit_list},
    decks::{
        DeckCard, DeckCardId, DeckId, NewDeckCard, NewLine, NewPrinting, Printing, group_cards,
    },
    search::{FoundCard, Resolution, ResolvedEntry, SearchError},
    text::search_name,
};

use crate::langs::lang_name;

/// Uma linha lida.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Line {
    pub(crate) entry: ParsedEntry,
    pub(crate) resolution: Resolution,
    /// Entre as cartas de mesmo nome, a que a pessoa escolheu.
    pub(crate) picked: Option<usize>,
}

/// O que falta para a linha entrar no deck.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Need {
    Nothing,
    /// Escolher entre cartas de mesmo nome.
    Pick,
    /// Corrigir o que está escrito.
    Fix,
    /// Perguntar de novo.
    Again,
}

impl From<ResolvedEntry> for Line {
    fn from(ResolvedEntry { entry, resolution }: ResolvedEntry) -> Self {
        Self {
            entry,
            resolution,
            picked: None,
        }
    }
}

impl Line {
    pub(crate) fn need(&self) -> Need {
        match &self.resolution {
            Resolution::Found(_) | Resolution::OtherEdition(_) => Need::Nothing,
            Resolution::Ambiguous(_) if self.card().is_some() => Need::Nothing,
            Resolution::Ambiguous(_) => Need::Pick,
            Resolution::Unreached(SearchError::Offline | SearchError::Busy) => Need::Again,
            Resolution::NotFound | Resolution::Unreached(SearchError::Failed(_)) => Need::Fix,
        }
    }

    /// A carta que entra. `None` deixa a linha de fora.
    pub(crate) fn card(&self) -> Option<NewDeckCard> {
        match &self.resolution {
            Resolution::Found(card) | Resolution::OtherEdition(card) => Some((**card).clone()),
            Resolution::Ambiguous(cards) => {
                let FoundCard { name, printing } = cards.get(self.picked?)?.clone();
                // Escolheu-se a carta. A edição só é pedida se a linha a diz: aí as opções
                // já vêm nela.
                let printing = if self.entry.set_code.is_some() {
                    NewPrinting::Asked(printing)
                } else {
                    NewPrinting::Suggested(printing)
                };
                Some(NewDeckCard {
                    name,
                    zone: self.entry.zone,
                    quantity: self.entry.quantity,
                    finish: self.entry.finish,
                    proxy: false,
                    printing: Some(printing),
                })
            }
            Resolution::NotFound | Resolution::Unreached(_) => None,
        }
    }

    /// O que a pessoa precisa saber desta linha. Vazio quando a carta já diz tudo.
    pub(crate) fn notice(&self) -> String {
        match &self.resolution {
            Resolution::Found(card) if card.printing.is_none() => {
                "Esta carta só existe nos jogos digitais. Entra sem edição.".to_owned()
            }
            Resolution::Found(_) => String::new(),
            Resolution::OtherEdition(card) => {
                let asked = self.asked_edition();
                match &card.printing {
                    Some(printing) => format!(
                        "A lista pede a edição {asked}, que não existe em papel para esta carta. Entra a {}.",
                        edition(printing.printing())
                    ),
                    None => format!(
                        "A lista pede a edição {asked}, mas esta carta só existe nos jogos digitais. Entra sem edição."
                    ),
                }
            }
            Resolution::Ambiguous(cards) if self.card().is_some() => {
                format!(
                    "Há {} cartas com este nome. Entra a escolhida.",
                    cards.len()
                )
            }
            Resolution::Ambiguous(cards) => format!(
                "Há {} cartas com este nome. Sem escolher uma, a linha fica de fora.",
                cards.len()
            ),
            Resolution::NotFound => {
                "Não existe carta com este nome. Corrija e procure de novo.".to_owned()
            }
            Resolution::Unreached(SearchError::Offline) => {
                "Sem internet: ainda não sei se esta carta existe.".to_owned()
            }
            Resolution::Unreached(SearchError::Busy) => {
                "O Scryfall pediu para esperar: ainda não sei se esta carta existe.".to_owned()
            }
            Resolution::Unreached(SearchError::Failed(_)) => {
                "A procura não deu certo com o que está escrito. Corrija e procure de novo."
                    .to_owned()
            }
        }
    }

    fn asked_edition(&self) -> String {
        let code = self.entry.set_code.as_deref().unwrap_or_default();
        let number = self.entry.collector_number.as_deref().unwrap_or_default();
        format!("{} {number}", code.to_uppercase())
            .trim_end()
            .to_owned()
    }

    /// O que está escrito na lista, quando a carta achada se mostra com outro nome.
    pub(crate) fn written(&self) -> Option<String> {
        let shown = self.card()?.name;
        let is_same = search_name(&shown) == search_name(&self.entry.name);
        (!is_same).then(|| self.entry.raw.trim().to_owned())
    }
}

/// Sigla, número e idioma: a inglesa e a portuguesa são versões diferentes.
pub(crate) fn edition(printing: &Printing) -> String {
    format!("{} · {}", code(printing), lang_name(&printing.lang))
}

/// Sigla e número, como a lista os escreve.
pub(crate) fn code(printing: &Printing) -> String {
    let code = printing.set_code.to_uppercase();
    format!("{code} {}", printing.collector_number)
}

/// A linha corrigida à mão. `None` se o que se escreveu não é uma carta só. Fica na zona
/// de antes, a não ser que se escreva outra. O acabamento é o escrito: o campo já traz a
/// marca que a linha tinha, e tirá-la é uma correção.
pub(crate) fn corrected(text: &str, before: &ParsedEntry) -> Option<ParsedEntry> {
    let mut entries = parse_deck_list(text).entries.into_iter();
    let (Some(mut entry), None) = (entries.next(), entries.next()) else {
        return None;
    };
    if entry.zone == CardZone::Main {
        entry.zone = before.zone;
    }
    // Quem só reescreve o nome não quer perder as cópias.
    if !has_quantity(&entry.raw) {
        entry.quantity = before.quantity;
    }
    Some(entry)
}

/// As contas da lista, em linhas e em cópias.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(crate) struct Totals {
    pub(crate) lines: usize,
    pub(crate) ready: usize,
    pub(crate) copies: u64,
    /// As que ficaram sem resposta por falta de rede.
    pub(crate) unreached: usize,
}

impl Totals {
    pub(crate) fn new(lines: &[Line]) -> Self {
        let mut totals = Self {
            lines: lines.len(),
            ..Self::default()
        };
        for line in lines {
            if line.need() == Need::Nothing {
                totals.ready += 1;
                totals.copies += u64::from(line.entry.quantity);
            } else if line.need() == Need::Again {
                totals.unreached += 1;
            }
        }
        totals
    }

    pub(crate) fn out(self) -> usize {
        self.lines - self.ready
    }

    pub(crate) fn text(self) -> String {
        let read = plural(self.lines, "linha lida", "linhas lidas");
        let copies = plural(self.copies, "carta", "cartas");
        let enter = if self.ready == 1 { "entra" } else { "entram" };
        let text = format!("{read}: {} {enter} no deck, com {copies}.", self.ready);
        match self.out() {
            0 => text,
            1 => format!("{text} 1 fica de fora."),
            out => format!("{text} {out} ficam de fora."),
        }
    }
}

pub(crate) fn plural(count: impl Into<Count>, one: &str, many: &str) -> String {
    let Count(count) = count.into();
    format!("{count} {}", if count == 1 { one } else { many })
}

/// Uma contagem, de linhas ou de cópias.
pub(crate) struct Count(u64);

impl From<u64> for Count {
    fn from(count: u64) -> Self {
        Self(count)
    }
}

impl From<usize> for Count {
    fn from(count: usize) -> Self {
        Self(u64::try_from(count).unwrap_or(u64::MAX))
    }
}

/// O que muda no deck se cada carta da lista ficar com a quantidade da lista, em cópias.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(crate) struct Exchange {
    pub(crate) out: u64,
    pub(crate) into: u64,
    /// As que ficam no deck em outra edição ou em outro acabamento.
    pub(crate) swapped: u64,
    /// As que o limite de cópias não deixa entrar.
    pub(crate) left_out: u64,
}

/// As cópias de uma carta numa zona: as do deck e as que a lista pede.
#[derive(Default)]
struct Copies<'a> {
    /// Edição, acabamento e quantas, sem as proxies.
    real: Vec<(Option<&'a str>, CardFinish, u64)>,
    proxies: u64,
    /// A edição só está aqui quando a lista a pede.
    wants: Vec<(Option<&'a str>, CardFinish, u64)>,
}

impl Copies<'_> {
    /// Segue o que o contrato diz de `replace_cards`: a edição pedida troca a do deck; sem
    /// ela, valem primeiro as cópias que o deck tem, e o acabamento marcado só fica com as
    /// do mesmo. Proxy que ainda cabe continua.
    fn exchange(mut self) -> Exchange {
        let sum = |copies: &[(_, _, u64)]| copies.iter().map(|(.., count)| count).sum::<u64>();
        let (real, wanted) = (sum(&self.real), sum(&self.wants));
        let had = real + self.proxies;
        // As que pedem mais escolhem antes: edição, depois acabamento, depois qualquer uma.
        self.wants.sort_by_key(|(printing, finish, _)| {
            (printing.is_none(), *finish == CardFinish::Nonfoil)
        });
        let mut kept = self.proxies.min(wanted.saturating_sub(real));
        for (printing, finish, mut missing) in self.wants {
            for (old, old_finish, left) in &mut self.real {
                let is_same = match printing {
                    Some(_) => printing == *old && finish == *old_finish,
                    None => finish == CardFinish::Nonfoil || finish == *old_finish,
                };
                if is_same {
                    let taken = missing.min(*left);
                    missing -= taken;
                    *left -= taken;
                    kept += taken;
                }
            }
        }
        Exchange {
            out: had.saturating_sub(wanted),
            into: wanted.saturating_sub(had),
            swapped: had.min(wanted).saturating_sub(kept),
            left_out: 0,
        }
    }
}

/// Carta por carta e zona por zona, com o corte do limite de cópias. As cartas que a lista não cita
/// não contam.
pub(crate) fn exchange(format: Option<&str>, deck: &[DeckCard], list: &[NewDeckCard]) -> Exchange {
    let asked = list.iter().map(|card| {
        card.line(NewLine {
            id: DeckCardId(String::new()),
            deck_id: DeckId(String::new()),
            added_at: 0,
        })
    });
    let asked: Vec<_> = asked.collect();
    let keys: Vec<_> = asked.iter().chain(deck).map(DeckCard::key).collect();
    let groups = group_cards(&keys);
    let (quantities, left_out) = fit_list(CopyRule::Format(format), &asked, deck, &groups);
    let (new, old) = groups.split_at(list.len());
    let mut all: HashMap<_, Copies<'_>> = HashMap::new();
    for ((card, group), quantity) in list.iter().zip(new).zip(quantities) {
        // Onde nada coube, o que o deck tem fica.
        if quantity == 0 {
            continue;
        }
        let printing = match &card.printing {
            Some(NewPrinting::Asked(printing)) => Some(&*printing.id),
            _ => None,
        };
        let copies = all.entry((group, card.zone)).or_default();
        let wants = (printing, card.finish, u64::from(quantity));
        copies.wants.push(wants);
    }
    for (card, group) in deck.iter().zip(old) {
        if let Some(copies) = all.get_mut(&(group, card.zone)) {
            let quantity = u64::from(card.quantity);
            if card.proxy {
                copies.proxies += quantity;
            } else {
                let printing = card.printing_id.as_deref();
                copies.real.push((printing, card.finish, quantity));
            }
        }
    }
    let left_out = left_out.iter().map(|card| u64::from(card.left_out));
    let start = Exchange {
        left_out: left_out.sum(),
        ..Exchange::default()
    };
    all.into_values()
        .map(Copies::exchange)
        .fold(start, |all, one| Exchange {
            out: all.out + one.out,
            into: all.into + one.into,
            swapped: all.swapped + one.swapped,
            ..all
        })
}

#[cfg(test)]
mod tests {
    use grimorio_core::{
        csv::CardFinish,
        deck_import::{CardZone, ParsedEntry, parse_deck_list},
        decks::{DeckCard, DeckCardId, DeckId, NewDeckCard, NewPrinting, Printing},
        search::{FoundCard, Resolution, SearchError},
    };

    use super::{Line, Need, Totals, corrected, exchange};

    fn printing(oracle: &str, set: &str) -> Printing {
        Printing {
            id: format!("{oracle}-{set}"),
            oracle_id: oracle.to_owned(),
            set_code: set.to_owned(),
            collector_number: "7".to_owned(),
            lang: "en".to_owned(),
            name: oracle.to_owned(),
            printed_name: None,
            type_line: "Instant".to_owned(),
            oracle_text: String::new(),
            mana_cost: String::new(),
            mana_value: 1.0,
            colors: Vec::new(),
            color_identity: Vec::new(),
            layout: "normal".to_owned(),
            has_back: false,
        }
    }

    fn new(name: &str, quantity: u32, printing: Option<NewPrinting>) -> NewDeckCard {
        NewDeckCard {
            name: name.to_owned(),
            zone: CardZone::Main,
            quantity,
            finish: CardFinish::Nonfoil,
            proxy: false,
            printing,
        }
    }

    fn entry(text: &str) -> ParsedEntry {
        parse_deck_list(text).entries.remove(0)
    }

    fn line(text: &str, resolution: Resolution) -> Line {
        Line {
            entry: entry(text),
            resolution,
            picked: None,
        }
    }

    #[test]
    fn a_found_card_enters_and_says_nothing() {
        let card = new(
            "Raio",
            4,
            Some(NewPrinting::Suggested(printing("Raio", "clu"))),
        );
        let line = line("4 Raio", Resolution::Found(Box::new(card.clone())));
        assert_eq!(line.need(), Need::Nothing);
        assert_eq!(line.card(), Some(card));
        assert_eq!((line.notice(), line.written()), (String::new(), None));
    }

    #[test]
    fn a_digital_card_enters_and_says_it_has_no_edition() {
        let line = line("1 Raio", Resolution::Found(Box::new(new("Raio", 1, None))));
        assert_eq!(line.need(), Need::Nothing);
        assert!(line.notice().ends_with("Entra sem edição."));
    }

    #[test]
    fn another_edition_names_the_asked_and_the_suggested() {
        let suggested = Some(NewPrinting::Suggested(printing("Raio", "clu")));
        let other = |printing| Resolution::OtherEdition(Box::new(new("Raio", 1, printing)));
        let notice = line("1 Raio (abc) 12", other(suggested)).notice();
        assert!(
            notice.contains("ABC 12") && notice.contains("CLU 7"),
            "{notice}"
        );
        let notice = line("1 Raio (abc)", other(None)).notice();
        assert!(notice.contains("ABC,") && notice.ends_with("Entra sem edição."));
    }

    #[test]
    fn cards_with_the_same_name_stay_out_until_one_is_picked() {
        let found = |oracle: &str| FoundCard {
            name: oracle.to_owned(),
            printing: printing(oracle, "clu"),
        };
        let both = Resolution::Ambiguous(vec![found("um"), found("dois")]);
        let mut line = line("2 Nome", both);
        assert_eq!((line.need(), line.card()), (Need::Pick, None));
        assert!(line.notice().ends_with("a linha fica de fora."));
        line.picked = Some(1);
        assert_eq!(line.need(), Need::Nothing);
        assert!(line.notice().ends_with("Entra a escolhida."));
        let card = line.card().unwrap();
        assert_eq!((&*card.name, card.quantity), ("dois", 2));
        assert!(matches!(card.printing, Some(NewPrinting::Suggested(_))));
        assert_eq!(line.written(), Some("2 Nome".to_owned()));
        line.entry.set_code = Some("clu".to_owned());
        let card = line.card().unwrap();
        assert!(matches!(card.printing, Some(NewPrinting::Asked(_))));
    }

    #[test]
    fn what_does_not_exist_is_fixed_and_what_was_not_reached_is_asked_again() {
        let failed = SearchError::Failed("recusado".to_owned());
        let cases = [
            (Resolution::NotFound, Need::Fix),
            (Resolution::Unreached(failed), Need::Fix),
            (Resolution::Unreached(SearchError::Offline), Need::Again),
            (Resolution::Unreached(SearchError::Busy), Need::Again),
        ];
        for (resolution, need) in cases {
            let line = line("1 Raio", resolution);
            assert_eq!((line.need(), line.card()), (need, None));
            assert_ne!(line.notice(), "");
        }
    }

    #[test]
    fn every_line_is_counted_in_or_out() {
        let found = || Resolution::Found(Box::new(new("Raio", 4, None)));
        let offline = Resolution::Unreached(SearchError::Offline);
        let lines = [
            line("4 Raio", found()),
            line("1 Rao", Resolution::NotFound),
            line("1 Raio", offline),
        ];
        let totals = Totals::new(&lines);
        assert_eq!((totals.ready + totals.out(), totals.unreached), (3, 1));
        assert_eq!(
            totals.text(),
            "3 linhas lidas: 1 entra no deck, com 4 cartas. 2 ficam de fora."
        );
        assert_eq!(
            Totals::new(&lines[..1]).text(),
            "1 linha lida: 1 entra no deck, com 4 cartas."
        );
    }

    #[test]
    fn a_corrected_line_keeps_what_was_not_rewritten() {
        let mut before = entry("4 Rao *F*");
        before.zone = CardZone::Side;
        let now = corrected("Raio", &before).unwrap();
        assert_eq!((&*now.name, now.quantity), ("Raio", 4));
        assert_eq!(
            (now.zone, now.finish),
            (CardZone::Side, CardFinish::Nonfoil)
        );
        assert_eq!(
            corrected("4 Raio *F*", &before).unwrap().finish,
            CardFinish::Foil
        );
        for text in ["2 Raio", "SB: 2 Raio"] {
            assert_eq!(corrected(text, &before).unwrap().quantity, 2, "{text}");
        }
        assert_eq!(corrected("SB: Raio", &before).unwrap().quantity, 4);
        assert_eq!(corrected("", &before), None);
        assert_eq!(corrected("1 Raio\n1 Choque", &before), None);
    }

    #[test]
    fn only_the_cards_of_the_list_change_and_by_zone() {
        let has = |oracle: &str, set: &str, quantity, zone| {
            let printing = printing(oracle, set);
            DeckCard {
                id: DeckCardId(format!("{oracle}-{set}-{zone:?}")),
                deck_id: DeckId("deck".to_owned()),
                zone,
                name: oracle.to_owned(),
                quantity,
                finish: CardFinish::Nonfoil,
                proxy: false,
                oracle_id: Some(printing.oracle_id.clone()),
                printing_id: Some(printing.id.clone()),
                printing: Some(printing),
                added_at: 0,
                tags: Vec::new(),
            }
        };
        let deck = [
            has("raio", "a", 3, CardZone::Main),
            has("raio", "b", 1, CardZone::Main),
            has("raio", "a", 2, CardZone::Side),
            has("mata", "a", 9, CardZone::Main),
        ];
        let wants = |oracle: &str, quantity| {
            let printing = NewPrinting::Suggested(printing(oracle, "c"));
            new(oracle, quantity, Some(printing))
        };
        let count = |list: &[NewDeckCard]| {
            let all = exchange(None, &deck, list);
            (all.out, all.into, all.swapped)
        };
        assert_eq!(count(&[wants("raio", 1), wants("choque", 2)]), (3, 2, 0));
        assert_eq!(count(&[wants("raio", 2), wants("raio", 2)]), (0, 0, 0));
        assert_eq!(count(&[]), (0, 0, 0));
        // O deck tem 3 na edição "a" e 1 na "b".
        let asks = |set: &str, quantity| {
            let printing = NewPrinting::Asked(printing("raio", set));
            new("raio", quantity, Some(printing))
        };
        assert_eq!(count(&[asks("c", 4)]), (0, 0, 4));
        assert_eq!(count(&[asks("a", 4)]), (0, 0, 1));
        assert_eq!(count(&[asks("b", 2), wants("raio", 3)]), (0, 1, 0));
        let mut foil = wants("raio", 4);
        foil.finish = CardFinish::Foil;
        assert_eq!(count(&[foil]), (0, 0, 4));
        // As proxies que ainda cabem ficam.
        let mut proxy = deck.clone();
        proxy[0].proxy = true;
        let all = exchange(None, &proxy, &[wants("raio", 3)]);
        assert_eq!((all.out, all.into, all.swapped), (1, 0, 0));
        // O limite do formato: conta-se o que cabe, somando as zonas.
        let fits = |format, deck: &[DeckCard], list: &[NewDeckCard]| {
            let all = exchange(Some(format), deck, list);
            (all.out, all.into, all.left_out)
        };
        assert_eq!(fits("commander", &[], &[wants("raio", 4)]), (0, 1, 3));
        assert_eq!(fits("modern", &[], &[wants("raio", 4)]), (0, 4, 0));
        assert_eq!(fits("modern", &deck, &[wants("raio", 1)]), (3, 0, 0));
        // Onde nada coube, o que já estava não sai.
        let mut side = wants("raio", 2);
        side.zone = CardZone::Side;
        assert_eq!(fits("commander", &deck[..1], &[side]), (0, 0, 2));
    }
}
