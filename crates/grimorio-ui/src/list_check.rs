//! O que a tela de conferência sabe de cada linha da lista colada: se entra no deck, com
//! que carta, e o que dizer dela.

use std::collections::HashMap;

use grimorio_core::{
    csv::CardFinish,
    deck_import::{CardZone, ParsedEntry, parse_deck_list},
    decks::{CardKey, DeckCard, NewDeckCard, NewPrinting, Printing, group_cards},
    search::{FoundCard, Resolution, ResolvedEntry, SearchError},
    text::search_name,
};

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

/// Sigla e número, como a lista os escreve.
pub(crate) fn edition(printing: &Printing) -> String {
    let code = printing.set_code.to_uppercase();
    format!("{code} {}", printing.collector_number)
}

/// A linha corrigida à mão. `None` se o que se escreveu não é uma carta só. Fica na zona
/// de antes, a não ser que se escreva outra.
pub(crate) fn corrected(text: &str, before: &ParsedEntry) -> Option<ParsedEntry> {
    let mut entries = parse_deck_list(text).entries.into_iter();
    let (Some(mut entry), None) = (entries.next(), entries.next()) else {
        return None;
    };
    if entry.zone == CardZone::Main {
        entry.zone = before.zone;
    }
    // Quem só reescreve o nome não quer perder as cópias.
    let has_quantity = entry
        .raw
        .trim_start()
        .starts_with(|c: char| c.is_ascii_digit());
    if !has_quantity {
        entry.quantity = before.quantity;
    }
    if entry.finish == CardFinish::Nonfoil {
        entry.finish = before.finish;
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

/// Quantas cópias saem e quantas entram se cada carta da lista ficar com a quantidade da
/// lista, zona por zona. As cartas que ela não cita não contam.
pub(crate) fn exchange(deck: &[DeckCard], list: &[NewDeckCard]) -> (u64, u64) {
    let mut keys: Vec<CardKey> = deck.iter().map(DeckCard::key).collect();
    keys.extend(list.iter().map(|card| {
        let printing = card.printing.as_ref().map(NewPrinting::printing);
        CardKey::new(
            &card.name,
            printing.map(|printing| &*printing.id),
            printing.map(|printing| &*printing.oracle_id),
            printing,
        )
    }));
    let groups = group_cards(&keys);
    let (old, new) = groups.split_at(deck.len());
    let mut copies: HashMap<_, (u64, u64)> = HashMap::new();
    for (card, group) in list.iter().zip(new) {
        copies.entry((group, card.zone)).or_default().1 += u64::from(card.quantity);
    }
    for (card, group) in deck.iter().zip(old) {
        if let Some((had, _)) = copies.get_mut(&(group, card.zone)) {
            *had += u64::from(card.quantity);
        }
    }
    copies.values().fold((0, 0), |(out, into), (had, wants)| {
        (
            out + had.saturating_sub(*wants),
            into + wants.saturating_sub(*had),
        )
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
        assert_eq!((now.zone, now.finish), (CardZone::Side, CardFinish::Foil));
        assert_eq!(corrected("2 Raio", &before).unwrap().quantity, 2);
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
        assert_eq!(
            exchange(&deck, &[wants("raio", 1), wants("choque", 2)]),
            (3, 2)
        );
        assert_eq!(
            exchange(&deck, &[wants("raio", 2), wants("raio", 2)]),
            (0, 0)
        );
        assert_eq!(exchange(&deck, &[]), (0, 0));
    }
}
