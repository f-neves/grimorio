//! A lista importada: de cada linha para a carta dela.

use std::collections::{BTreeMap, BTreeSet};

use grimorio_core::deck_import::ParsedEntry;
use grimorio_core::decks::{NewDeckCard, NewPrinting, Printing};
use grimorio_core::search::{FoundCard, Progress, Resolution, ResolvedEntry, SearchError};
use grimorio_core::text::normalize_name;
use serde_json::{Value, json};

use crate::card::{
    Candidate, Match, Page, Wanted, best, can_be_asked, goes_in_a_deck, is_shown, matches,
};
use crate::client::Failure;
use crate::{Inner, unquoted};

/// Quantos nomes cabem num pedido de lista.
pub(crate) const BATCH: usize = 75;
/// Quantos numa pergunta de busca, e o tamanho dela.
pub(crate) const QUERY_NAMES: usize = 20;
pub(crate) const QUERY_CHARS: usize = 800;

/// Uma linha e o nome por que ela é procurada.
struct Asked {
    entry: ParsedEntry,
    key: Wanted,
    /// O nome com o parêntese que o leitor da lista tomou por edição, como em
    /// "Hazmat Suit (Used)".
    whole: Option<Wanted>,
    set: Option<Set>,
}

/// A edição que a linha pede.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Set {
    code: String,
    number: Option<String>,
}

impl Set {
    fn has(&self, printing: &Printing) -> bool {
        let same = |number: &String| number.eq_ignore_ascii_case(&printing.collector_number);
        self.code == printing.set_code && self.number.as_ref().is_none_or(same)
    }
}

/// O que se sabe de uma carta na edição pedida.
enum Sought<'a> {
    Unknown,
    Missing,
    Is(&'a Printing),
}

#[derive(Default)]
struct Name {
    text: String,
    /// O que o aparelho sabe.
    known: Vec<FoundCard>,
    /// O aparelho conhece este nome em inglês, e não vai à rede por ele. Sem isto, `known` só
    /// vale sem rede.
    is_seen: bool,
    /// `None` enquanto não se sabe; vazio quando não existe em papel.
    cards: Option<Vec<FoundCard>>,
    /// As cartas do nome que o Scryfall mostrou numa edição só digital.
    digital: Vec<FoundCard>,
    /// As que perderam: a de teste de jogo para uma comum, e as que o índice trouxe para a que
    /// o aparelho já viu. Ainda valem para quem pede a edição delas.
    others: Vec<FoundCard>,
    /// O pedido deste nome não teve resposta, e os outros seguiram.
    error: Option<SearchError>,
}

impl Name {
    /// Ainda falta perguntar?
    fn is_open(&self) -> bool {
        self.cards.is_none() && self.error.is_none()
    }

    /// Fica com as comuns ou, sem nenhuma, com as de teste de jogo.
    fn answer(&mut self, found: Vec<Candidate>) {
        let (playtest, common): (Vec<_>, Vec<_>) =
            found.into_iter().partition(|found| found.is_playtest);
        let cards = |all: Vec<Candidate>| all.into_iter().map(|found| found.card).collect();
        if common.is_empty() {
            self.cards = Some(cards(playtest));
        } else {
            self.cards = Some(cards(common));
            if !playtest.is_empty() {
                self.others = cards(playtest);
            }
        }
    }

    /// Entre a resposta do índice e o que o aparelho já viu. A carta vista vale mais, a não
    /// ser que seja de teste de jogo e haja uma comum. Entre várias vistas, o índice separa.
    fn prefer_seen(&mut self) {
        let lost = |card: &FoundCard| {
            let mut others = self.others.iter();
            others.any(|other| other.printing.oracle_id == card.printing.oracle_id)
        };
        let is_kept = matches!(&*self.known, [card] if !lost(card));
        if self.is_seen && (is_kept || self.is_open()) {
            let listed = self.cards.replace(self.known.clone());
            let is_new = |card: &FoundCard| {
                let mut known = self.known.iter();
                known.all(|seen| seen.printing.oracle_id != card.printing.oracle_id)
            };
            self.others
                .extend(listed.into_iter().flatten().filter(is_new));
        }
    }

    fn has(&self, oracle: &str) -> bool {
        let mut cards = self.cards.iter().flatten().chain(&self.others);
        cards.any(|card| card.printing.oracle_id == oracle)
    }
}

/// Os passos da busca pelo nome impresso.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    /// A edição de papel, em inglês, das cartas que vieram numa digital, e a carta comum das
    /// que vieram numa de teste de jogo.
    Paper,
    Portuguese,
    Any,
}

impl Step {
    fn filter(self) -> &'static str {
        match self {
            Self::Paper => "game:paper lang:en",
            Self::Portuguese => "game:paper lang:pt",
            Self::Any => "game:paper",
        }
    }
}

/// Os lotes por perguntar, com o próximo no fim.
pub(crate) struct Batches<T>(Vec<Vec<T>>);

impl<T> Batches<T> {
    pub(crate) fn new(mut all: Vec<Vec<T>>) -> Self {
        all.reverse();
        Self(all)
    }

    pub(crate) fn next(&mut self) -> Option<Vec<T>> {
        self.0.pop()
    }

    /// O próximo passa a ser o do outro lado da lista.
    pub(crate) fn turn(&mut self) {
        self.0.reverse();
    }

    /// Em duas metades, para perguntar de novo.
    pub(crate) fn split(&mut self, mut batch: Vec<T>) {
        let second = batch.split_off(batch.len() / 2);
        self.0.push(second);
        self.0.push(batch);
    }

    /// O lote recusado se divide até sobrar só quem o Scryfall não aceita, que é
    /// devolvido. Falha que não é recusa encerra a lista.
    pub(crate) fn refused(
        &mut self,
        mut batch: Vec<T>,
        failure: Failure,
    ) -> Result<Option<(T, SearchError)>, SearchError> {
        match failure {
            Failure::Down(error) => Err(error),
            Failure::Refused(_) if batch.len() > 1 => {
                self.split(batch);
                Ok(None)
            }
            Failure::Refused(error) => Ok(batch.pop().map(|one| (one, error))),
        }
    }
}

type Names = BTreeMap<Wanted, Name>;
/// Pela edição e pela carta. `None` quando ela não existe.
type Editions = BTreeMap<(Set, String), Option<Printing>>;

#[derive(Default)]
struct List {
    asked: Vec<Asked>,
    names: Names,
    /// Os nomes com parêntese.
    wholes: Names,
    editions: Editions,
    /// Todas as impressões vistas, do aparelho, do índice e da rede.
    seen: Vec<Printing>,
    /// As que vieram da rede.
    fresh: Vec<Printing>,
    /// O `oracle_id` das cartas de teste de jogo, pelo que o índice e a rede disseram.
    playtest: BTreeSet<String>,
}

pub(crate) async fn resolve(
    inner: &Inner,
    entries: Vec<ParsedEntry>,
    progress: &dyn Fn(Progress),
) -> Vec<ResolvedEntry> {
    let total = entries.len();
    let report = |list: &List| {
        let done = list
            .asked
            .iter()
            .filter(|asked| list.settle(asked).is_some());
        let done = done.count();
        progress(Progress { done, total });
    };
    progress(Progress { done: 0, total });
    let mut list = List::new(entries);
    list.look_in_the_device(inner).await;
    list.look_in_the_index(inner).await;
    report(&list);
    let error = list.look_in_the_web(inner, &report).await.err();
    let error_of_all =
        error.unwrap_or_else(|| SearchError::Failed("linha sem resposta".to_owned()));
    let asked = std::mem::take(&mut list.asked);
    let resolved: Vec<_> = asked
        .into_iter()
        .map(|asked| {
            let known = || list.settle_offline(&asked);
            let resolution = list.settle(&asked).or_else(known);
            let error = || list.names[&asked.key].error.clone();
            let error = || Resolution::Unreached(error().unwrap_or_else(|| error_of_all.clone()));
            ResolvedEntry {
                resolution: resolution.unwrap_or_else(error),
                entry: asked.entry,
            }
        })
        .collect();
    list.forget_playtest(&resolved);
    inner.remember(&list.fresh).await;
    resolved
}

impl List {
    fn new(entries: Vec<ParsedEntry>) -> Self {
        let mut list = Self::default();
        for entry in entries {
            let whole = whole_name(&entry);
            let asked = Asked {
                key: enter(&mut list.names, &entry.name),
                whole: whole.map(|whole| enter(&mut list.wholes, &whole)),
                set: entry.set_code.as_ref().map(|code| Set {
                    code: code.to_lowercase(),
                    number: entry.collector_number.clone(),
                }),
                entry,
            };
            list.asked.push(asked);
        }
        list
    }

    /// O nome em inglês que o aparelho conhece não vai à rede. Só o índice ainda pode dizer
    /// que a carta vista é de teste de jogo, porque o banco não guarda isso. Os outros nomes
    /// podem ser também de uma carta que ele nunca viu: perguntam ao índice e à rede.
    async fn look_in_the_device(&mut self, inner: &Inner) {
        let names = || self.names.values().chain(self.wholes.values());
        let texts: Vec<String> = names().map(|name| name.text.clone()).collect();
        let Ok(found) = inner.known.by_names(texts).await else {
            return;
        };
        let names = self.names.iter_mut().chain(&mut self.wholes);
        for ((key, name), mut printings) in names.zip(found) {
            printings.retain(goes_in_a_deck);
            let cards = best(&printings, key, &self.playtest);
            let is_sure = |found: &Candidate| {
                let is_english = matches!(found.how, Match::English { is_face: false });
                is_english && is_shown(&found.card.printing)
            };
            name.is_seen = cards.first().is_some_and(is_sure);
            name.known = cards.into_iter().map(|found| found.card).collect();
            self.seen.extend(printings);
        }
    }

    /// O índice tem todas as cartas de papel: o nome que ele acha, de qualquer tipo, já tem
    /// resposta. O que ele não tem pode ser de carta nova, de outro idioma ou só digital.
    async fn look_in_the_index(&mut self, inner: &Inner) {
        self.ask_the_index(inner).await;
        for name in self.names.values_mut().chain(self.wholes.values_mut()) {
            name.prefer_seen();
        }
        self.prefer_wholes();
    }

    async fn ask_the_index(&mut self, inner: &Inner) {
        let names = || self.names.iter().chain(&self.wholes);
        let open = names().filter(|(_, name)| name.is_open());
        let (keys, texts): (Vec<_>, Vec<_>) = open
            .map(|(key, name)| (key.clone(), name.text.clone()))
            .unzip();
        if keys.is_empty() {
            return;
        }
        let Ok(found) = inner.index.by_names(texts).await else {
            return;
        };
        for (key, found) in keys.into_iter().zip(found) {
            let playtest = found.iter().filter(|found| found.is_playtest);
            let playtest = playtest.map(|found| found.printing.oracle_id.clone());
            self.playtest.extend(playtest);
            let printings: Vec<_> = found.into_iter().map(|found| found.printing).collect();
            let key = [key];
            answer(&mut self.names, &key, &printings, &self.playtest);
            answer(&mut self.wholes, &key, &printings, &self.playtest);
            // Não entram nas que se guardam: o aparelho não viu estas cartas.
            self.seen.extend(printings);
        }
    }

    async fn look_in_the_web(
        &mut self,
        inner: &Inner,
        report: &dyn Fn(&Self),
    ) -> Result<(), SearchError> {
        // Os nomes em inglês, inclusive de uma face.
        let names = unanswered(&self.names);
        self.ask_english(inner, names, false, report).await?;
        let missing = |asked: &&Asked| self.names[&asked.key].is_open();
        let wholes = self.asked.iter().filter(missing);
        let mut wholes: Vec<_> = wholes.filter_map(|asked| asked.whole.clone()).collect();
        wholes.sort();
        wholes.dedup();
        self.ask_english(inner, wholes, true, report).await?;
        for step in [Step::Paper, Step::Portuguese, Step::Any] {
            self.ask_printed(inner, step, report).await?;
        }
        self.ask_variants(inner, report).await?;
        self.ask_editions(inner, report).await
    }

    /// Pergunta pelos nomes em inglês, ou por aqueles com o parêntese.
    async fn ask_english(
        &mut self,
        inner: &Inner,
        keys: Vec<Wanted>,
        is_whole: bool,
        report: &dyn Fn(&Self),
    ) -> Result<(), SearchError> {
        let mut left = Batches::new(batches(&keys));
        while let Some(keys) = left.next() {
            let names = if is_whole { &self.wholes } else { &self.names };
            let answered = collection(inner, &by_name(names, &keys)).await;
            let printings = match &answered {
                Ok(page) => self.keep(page, &keys),
                Err(_) => Vec::new(),
            };
            let names = if is_whole {
                &mut self.wholes
            } else {
                &mut self.names
            };
            match answered {
                Ok(page) => {
                    answer(names, &keys, &printings, &self.playtest);
                    note_digital(names, &keys, &page.digital());
                    if !is_whole {
                        doubt_playtest(names, &keys, &self.playtest);
                    }
                }
                Err(failure) => {
                    if let Some((key, error)) = left.refused(keys, failure)? {
                        fail(names, &key, error);
                    }
                }
            }
            if is_whole {
                self.prefer_wholes();
            }
            report(self);
        }
        Ok(())
    }

    /// Pergunta pelos nomes impressos, em papel. No último passo, o nome que ninguém tem
    /// não existe.
    async fn ask_printed(
        &mut self,
        inner: &Inner,
        step: Step,
        report: &dyn Fn(&Self),
    ) -> Result<(), SearchError> {
        let mut keys = unanswered(&self.names);
        if step == Step::Paper {
            keys.retain(|key| {
                let name = &self.names[key];
                !(name.digital.is_empty() && name.others.is_empty())
            });
        }
        let mut left = Batches::new(queries(&self.names, keys));
        while let Some(keys) = left.next() {
            let names = keys.iter().map(|key| &self.names[key].text);
            let names: Vec<_> = names.map(|name| quoted(name)).collect();
            let query = format!("{} ({})", step.filter(), names.join(" or "));
            match inner.page(&query, "unique=cards").await {
                // A resposta não coube numa página: pode faltar carta de qualquer um.
                Ok(page) if page.has_more && keys.len() > 1 => left.split(keys),
                Ok(page) => {
                    let printings = self.keep(&page, &keys);
                    answer(&mut self.names, &keys, &printings, &self.playtest);
                    if step == Step::Any {
                        self.conclude(&keys, &page, &mut left);
                    }
                }
                Err(failure) => {
                    if let Some((key, error)) = left.refused(keys, failure)? {
                        fail(&mut self.names, &key, error);
                    }
                }
            }
            report(self);
        }
        if step == Step::Paper {
            // Não há carta comum com o nome.
            for name in self.names.values_mut().filter(|name| name.is_open()) {
                if !name.others.is_empty() {
                    name.cards = Some(std::mem::take(&mut name.others));
                }
            }
        }
        Ok(())
    }

    /// Os nomes sem carta não existem, se a resposta dá essa certeza. Cada carta vem numa
    /// impressão só: a que veio por um nome pode ter escondido a de outro, que é
    /// perguntado de novo sozinho.
    fn conclude(&mut self, keys: &[Wanted], page: &Page, left: &mut Batches<Wanted>) {
        for key in keys.iter().rev() {
            let Some(name) = self.names.get_mut(key).filter(|name| name.is_open()) else {
                continue;
            };
            if page.has_more {
                let error = SearchError::Failed(format!("cartas demais para {}", name.text));
                name.error = Some(error);
            } else if keys.len() == 1 || page.data.is_empty() {
                name.cards = Some(Vec::new());
            } else {
                left.0.push(vec![key.clone()]);
            }
        }
    }

    /// Pergunta quais das cartas do nome saíram na coleção.
    async fn ask_variants(
        &mut self,
        inner: &Inner,
        report: &dyn Fn(&Self),
    ) -> Result<(), SearchError> {
        for (set, key) in self.missing_variants() {
            let name = &self.names[&key];
            let cards = name.cards.iter().flatten().chain(&name.others);
            let (oracles, names): (Vec<_>, BTreeSet<_>) = cards
                .map(|card| &card.printing)
                .map(|p| (p.oracle_id.clone(), quoted(&p.name)))
                .unzip();
            let names: Vec<_> = names.into_iter().collect();
            let query = format!(
                "{} set:\"{}\" ({})",
                Step::Any.filter(),
                unquoted(&set.code),
                names.join(" or ")
            );
            match inner.page(&query, "unique=cards").await {
                Ok(page) => {
                    let printings = page.printings();
                    for oracle in oracles {
                        let is_it = |p: &&Printing| set.has(p) && p.oracle_id == oracle;
                        let found = printings.iter().find(is_it).cloned();
                        self.fresh.extend(found.clone());
                        self.editions.insert((set.clone(), oracle), found);
                    }
                }
                Err(Failure::Refused(error)) => fail(&mut self.names, &key, error),
                Err(Failure::Down(error)) => return Err(error),
            }
            report(self);
        }
        Ok(())
    }

    async fn ask_editions(
        &mut self,
        inner: &Inner,
        report: &dyn Fn(&Self),
    ) -> Result<(), SearchError> {
        let mut left = Batches::new(batches(&self.missing_editions()));
        while let Some(wanted) = left.next() {
            let ids: Vec<Value> = wanted.iter().map(|(_, id)| id.clone()).collect();
            match collection(inner, &ids).await {
                Ok(page) => {
                    let printings = page.printings();
                    for ((set, oracle), _) in wanted {
                        let is_it = |p: &&Printing| set.has(p) && p.oracle_id == oracle;
                        let found = printings.iter().find(is_it).cloned();
                        self.fresh.extend(found.clone());
                        self.editions.insert((set, oracle), found);
                    }
                }
                Err(failure) => {
                    if let Some((((_, oracle), _), error)) = left.refused(wanted, failure)? {
                        for name in self.names.values_mut().filter(|name| name.has(&oracle)) {
                            name.error = Some(error.clone());
                        }
                    }
                }
            }
            report(self);
        }
        Ok(())
    }

    /// Guarda as impressões que servem a um dos nomes pedidos. As outras ninguém pediu.
    fn keep(&mut self, page: &Page, keys: &[Wanted]) -> Vec<Printing> {
        self.playtest.extend(page.playtest());
        let mut printings = page.printings();
        printings.retain(|printing| keys.iter().any(|key| matches(printing, key).is_some()));
        self.seen.extend(printings.iter().cloned());
        self.fresh.extend(printings.iter().cloned());
        printings
    }

    /// A carta de teste de jogo que não foi resposta de nenhuma linha não fica guardada. Na
    /// lista seguinte, sem índice, ela empataria com a comum.
    fn forget_playtest(&mut self, resolved: &[ResolvedEntry]) {
        let mut answers = BTreeSet::new();
        for line in resolved {
            match &line.resolution {
                Resolution::Found(card) | Resolution::OtherEdition(card) => {
                    let printing = card.printing.as_ref().map(NewPrinting::printing);
                    answers.extend(printing.map(|printing| &printing.oracle_id));
                }
                Resolution::Ambiguous(cards) => {
                    answers.extend(cards.iter().map(|card| &card.printing.oracle_id));
                }
                Resolution::NotFound | Resolution::Unreached(_) => {}
            }
        }
        let playtest = &self.playtest;
        self.fresh.retain(|printing| {
            let oracle = &printing.oracle_id;
            !playtest.contains(oracle) || answers.contains(oracle)
        });
    }

    /// A linha cujo parêntese é do nome, e não uma edição, passa a pedir só o nome.
    fn prefer_wholes(&mut self) {
        for asked in &mut self.asked {
            let name = asked.whole.as_ref().and_then(|key| self.wholes.get(key));
            let Some(cards) = name.and_then(|name| name.cards.clone()) else {
                continue;
            };
            let Some(key) = asked.whole.take() else {
                continue;
            };
            let name = self.names.entry(key.clone()).or_default();
            name.cards = Some(cards);
            asked.key = key;
            asked.set = None;
        }
        // O nome sem o parêntese, se ninguém mais o usa, não precisa de resposta.
        let used: BTreeSet<_> = self.asked.iter().map(|asked| &asked.key).collect();
        self.names.retain(|key, _| used.contains(key));
    }

    /// As edições pedidas que ainda não se viram, com o que pedir ao Scryfall.
    fn missing_editions(&self) -> Vec<((Set, String), Value)> {
        let mut missing = BTreeMap::new();
        // Com o número, basta que uma das de mesmo nome o tenha.
        // O nome cuja pergunta foi recusada já tem resposta: o erro.
        let unsettled =
            |asked: &&Asked| self.names[&asked.key].error.is_none() && self.settle(asked).is_none();
        for asked in self.asked.iter().filter(unsettled) {
            let (Some(set), Some(cards)) = (&asked.set, &self.names[&asked.key].cards) else {
                continue;
            };
            for card in cards.iter().chain(&self.names[&asked.key].others) {
                if !matches!(self.edition(set, card), Sought::Unknown) {
                    continue;
                }
                let id = match &set.number {
                    Some(number) => json!({"set": set.code, "collector_number": number}),
                    None => json!({"set": set.code, "name": first_face(&card.printing.name)}),
                };
                missing.insert((set.clone(), card.printing.oracle_id.clone()), id);
            }
        }
        missing.into_iter().collect()
    }

    /// As coleções pedidas sem número, para um nome que é de mais de uma carta. O pedido de
    /// lista traria uma só delas.
    fn missing_variants(&self) -> BTreeSet<(Set, Wanted)> {
        let open = self.asked.iter().filter(|asked| {
            let set = asked.set.as_ref().filter(|set| set.number.is_none());
            let name = &self.names[&asked.key];
            let cards = name.cards.iter().flatten().chain(&name.others);
            set.is_some() && cards.count() > 1 && self.settle(asked).is_none()
        });
        open.filter_map(|asked| Some((asked.set.clone()?, asked.key.clone())))
            .collect()
    }

    /// As cartas que saíram na edição pedida, e se ainda falta saber de alguma. Com número, a
    /// primeira que o tem basta. Sem ele, as comuns ganham das de teste de jogo.
    fn in_edition<'a>(
        &'a self,
        set: &Set,
        cards: impl Iterator<Item = &'a FoundCard>,
    ) -> (Vec<(&'a FoundCard, &'a Printing)>, bool) {
        let (mut found, mut unknown) = (Vec::new(), Vec::new());
        for card in cards {
            match self.edition(set, card) {
                Sought::Is(printing) => {
                    found.push((card, printing));
                    if set.number.is_some() {
                        return (found, false);
                    }
                }
                Sought::Unknown => unknown.push(card),
                Sought::Missing => {}
            }
        }
        let is_playtest = |card: &FoundCard| self.playtest.contains(&card.printing.oracle_id);
        if let Some(kind) = found.iter().map(|(card, _)| is_playtest(card)).min() {
            found.retain(|(card, _)| is_playtest(card) == kind);
            unknown.retain(|card| is_playtest(card) == kind);
        }
        (found, !unknown.is_empty())
    }

    fn edition(&self, set: &Set, card: &FoundCard) -> Sought<'_> {
        let oracle = &card.printing.oracle_id;
        let is_it = |p: &&Printing| set.has(p) && p.oracle_id == *oracle && is_shown(p);
        if let Some(seen) = self.seen.iter().find(is_it) {
            return Sought::Is(seen);
        }
        match self.editions.get(&(set.clone(), oracle.clone())) {
            Some(Some(printing)) => Sought::Is(printing),
            Some(None) => Sought::Missing,
            None => Sought::Unknown,
        }
    }

    /// A resposta da linha, se já se sabe.
    fn settle(&self, asked: &Asked) -> Option<Resolution> {
        let cards = self.names[&asked.key].cards.as_ref()?;
        let Some(set) = &asked.set else {
            let found = choose(asked, cards).or_else(|| self.without_paper(asked));
            return Some(found.unwrap_or(Resolution::NotFound));
        };
        let cards_of_the_name = cards.iter().chain(&self.names[&asked.key].others);
        let (found, is_open) = self.in_edition(set, cards_of_the_name);
        if is_open {
            return None;
        }
        if let Some(found) = choose_listed(asked, &found) {
            return Some(found);
        }
        Some(
            match choose(asked, cards).or_else(|| self.without_paper(asked)) {
                Some(Resolution::Found(card)) => Resolution::OtherEdition(card),
                Some(other) => other,
                None => Resolution::NotFound,
            },
        )
    }

    /// A carta que só existe nos jogos digitais entra só com o nome, como pendente.
    fn without_paper(&self, asked: &Asked) -> Option<Resolution> {
        let card = self.names[&asked.key].digital.first()?;
        Some(Resolution::Found(ready(asked, card, None)))
    }

    /// Sem rede, o nome já visto serve. A edição pedida que não se viu, não: a linha
    /// fica para depois, em vez de trocar de edição calada.
    fn settle_offline(&self, asked: &Asked) -> Option<Resolution> {
        let name = &self.names[&asked.key];
        let Some(set) = &asked.set else {
            return choose(asked, &name.known);
        };
        let (found, is_open) = self.in_edition(set, name.known.iter());
        // Sem número, a carta vista não basta se há outra do nome que pode ter saído ali.
        if set.number.is_none() && (is_open || name.cards.is_some()) {
            return None;
        }
        choose_listed(asked, &found)
    }
}

/// A única carta do nome, ou as que o usuário tem de separar.
fn choose(asked: &Asked, cards: &[FoundCard]) -> Option<Resolution> {
    match cards {
        [] => None,
        [card] => {
            let printing = NewPrinting::Suggested(card.printing.clone());
            Some(Resolution::Found(ready(asked, card, Some(printing))))
        }
        cards => Some(Resolution::Ambiguous(cards.to_vec())),
    }
}

/// O mesmo, entre as que saíram na edição pedida.
fn choose_listed(asked: &Asked, found: &[(&FoundCard, &Printing)]) -> Option<Resolution> {
    match found {
        [] => None,
        [(card, printing)] => Some(listed(asked, card, printing)),
        found => {
            let in_the_set = |(card, printing): &(&FoundCard, &Printing)| FoundCard {
                printing: (*printing).clone(),
                ..(*card).clone()
            };
            Some(Resolution::Ambiguous(
                found.iter().map(in_the_set).collect(),
            ))
        }
    }
}

fn listed(asked: &Asked, card: &FoundCard, printing: &Printing) -> Resolution {
    let printing = NewPrinting::Asked(printing.clone());
    Resolution::Found(ready(asked, card, Some(printing)))
}

fn ready(asked: &Asked, card: &FoundCard, printing: Option<NewPrinting>) -> Box<NewDeckCard> {
    Box::new(NewDeckCard {
        name: card.name.clone(),
        zone: asked.entry.zone,
        quantity: asked.entry.quantity,
        finish: asked.entry.finish,
        proxy: false,
        printing,
    })
}

fn enter(names: &mut Names, text: &str) -> Wanted {
    let key = Wanted::new(text);
    let name = names.entry(key.clone()).or_default();
    if name.text.is_empty() {
        text.clone_into(&mut name.text);
        // Uma linha de separação não é carta, e não vale um pedido.
        if !can_be_asked(text) {
            name.cards = Some(Vec::new());
        }
    }
    key
}

fn whole_name(entry: &ParsedEntry) -> Option<String> {
    let code = entry.set_code.as_ref()?;
    let whole = format!("{} ({code})", entry.name);
    let is_there = normalize_name(&entry.raw).contains(&normalize_name(&whole));
    (is_there && entry.collector_number.is_none()).then_some(whole)
}

fn unanswered(names: &Names) -> Vec<Wanted> {
    let missing = names.iter().filter(|(_, name)| name.is_open());
    missing.map(|(key, _)| key.clone()).collect()
}

/// Anota as cartas achadas.
fn answer(names: &mut Names, keys: &[Wanted], printings: &[Printing], playtest: &BTreeSet<String>) {
    for key in keys {
        let cards = best(printings, key, playtest);
        if let Some(name) = names.get_mut(key)
            && !cards.is_empty()
        {
            name.answer(cards);
        }
    }
}

/// O pedido de lista traz uma carta por nome, e às vezes a de teste de jogo no lugar da comum.
/// Antes de ficar com ela, pergunta-se pela outra.
fn doubt_playtest(names: &mut Names, keys: &[Wanted], playtest: &BTreeSet<String>) {
    for key in keys {
        let Some(name) = names.get_mut(key) else {
            continue;
        };
        let is_playtest = |card: &FoundCard| playtest.contains(&card.printing.oracle_id);
        if let Some(cards) = name.cards.take_if(|cards| cards.iter().any(is_playtest)) {
            name.others = cards;
        }
    }
}

fn note_digital(names: &mut Names, keys: &[Wanted], printings: &[Printing]) {
    for key in keys {
        if let Some(name) = names.get_mut(key) {
            let cards = best(printings, key, &BTreeSet::new()).into_iter();
            name.digital = cards.map(|found| found.card).collect();
        }
    }
}

fn fail(names: &mut Names, key: &Wanted, error: SearchError) {
    if let Some(name) = names.get_mut(key) {
        name.error = Some(error);
    }
}

fn batches<T: Clone>(all: &[T]) -> Vec<Vec<T>> {
    all.chunks(BATCH).map(<[T]>::to_vec).collect()
}

/// Os nomes em perguntas que cabem no limite de tamanho.
fn queries(names: &Names, keys: Vec<Wanted>) -> Vec<Vec<Wanted>> {
    let mut all: Vec<Vec<Wanted>> = Vec::new();
    let mut size = 0;
    for key in keys {
        let more = quoted(&names[&key].text).chars().count() + " or ".len();
        size += more;
        match all.last_mut() {
            Some(last) if last.len() < QUERY_NAMES && size <= QUERY_CHARS => last.push(key),
            _ => {
                all.push(vec![key]);
                size = more;
            }
        }
    }
    all
}

pub(crate) fn quoted(name: &str) -> String {
    format!("!\"{}\"", unquoted(name))
}

/// O pedido de lista só acha a carta de duas faces pela primeira.
fn first_face(name: &str) -> &str {
    let first = name.split('/').next().unwrap_or(name).trim();
    if first.is_empty() { name } else { first }
}

fn by_name(names: &Names, keys: &[Wanted]) -> Vec<Value> {
    let texts = keys.iter().map(|key| &*names[key].text);
    texts
        .map(|text| json!({"name": first_face(text)}))
        .collect()
}

pub(crate) async fn collection(inner: &Inner, ids: &[Value]) -> Result<Page, Failure> {
    let body = json!({ "identifiers": ids }).to_string();
    let text = inner.client.post("/cards/collection", body).await?;
    Ok(Page::read(&text)?)
}
