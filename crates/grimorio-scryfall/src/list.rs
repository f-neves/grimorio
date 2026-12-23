//! A lista importada: de cada linha para a carta dela.

use std::collections::{BTreeMap, BTreeSet};

use grimorio_core::deck_import::ParsedEntry;
use grimorio_core::decks::{NewDeckCard, NewPrinting, Printing};
use grimorio_core::search::{FoundCard, Progress, Resolution, ResolvedEntry, SearchError};
use grimorio_core::text::normalize_name;
use serde_json::{Value, json};

use crate::card::{Match, Page, best, is_shown, key};
use crate::{Inner, unquoted};

/// Quantos nomes cabem num pedido de lista.
const BATCH: usize = 75;
/// Quantos numa pergunta de busca, e o tamanho dela.
const QUERY_NAMES: usize = 20;
const QUERY_CHARS: usize = 800;

/// Uma linha e o nome por que ela é procurada.
struct Asked {
    entry: ParsedEntry,
    key: String,
    /// O nome com o parêntese que o leitor da lista tomou por edição, como em
    /// "Hazmat Suit (Used)".
    whole: Option<String>,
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
    /// O que o aparelho sabe. Só vale sem rede.
    known: Vec<FoundCard>,
    /// `None` enquanto não se sabe; vazio quando não existe.
    cards: Option<Vec<FoundCard>>,
}

type Names = BTreeMap<String, Name>;
/// Pela edição e pela carta. `None` quando ela não existe.
type Editions = BTreeMap<(Set, String), Option<Printing>>;

#[derive(Default)]
struct List {
    asked: Vec<Asked>,
    names: Names,
    /// Os nomes com parêntese.
    wholes: Names,
    editions: Editions,
    /// Todas as impressões vistas, do aparelho e da rede.
    seen: Vec<Printing>,
    /// As que vieram da rede.
    fresh: Vec<Printing>,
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
    report(&list);
    let error = list.look_in_the_web(inner, &report).await.err();
    inner.remember(&list.fresh).await;
    let error = error.unwrap_or_else(|| SearchError::Failed("linha sem resposta".to_owned()));
    let asked = std::mem::take(&mut list.asked);
    asked
        .into_iter()
        .map(|asked| {
            let known = || list.settle_offline(&asked);
            let resolution = list.settle(&asked).or_else(known);
            ResolvedEntry {
                resolution: resolution.unwrap_or_else(|| Resolution::Unreached(error.clone())),
                entry: asked.entry,
            }
        })
        .collect()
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

    /// O nome em inglês que o aparelho conhece já basta. Os outros podem ser também
    /// de uma carta que ele nunca viu: perguntam à rede.
    async fn look_in_the_device(&mut self, inner: &Inner) {
        let names = || self.names.values().chain(self.wholes.values());
        let texts: Vec<String> = names().map(|name| name.text.clone()).collect();
        let Ok(found) = inner.known.by_names(texts).await else {
            return;
        };
        let names = self.names.iter_mut().chain(&mut self.wholes);
        for ((key, name), printings) in names.zip(found) {
            let cards = best(&printings, key);
            let is_sure = |(how, card): &(Match, FoundCard)| {
                matches!(how, Match::English { is_face: false }) && is_shown(&card.printing)
            };
            let is_sure = cards.first().is_some_and(is_sure);
            let cards: Vec<_> = cards.into_iter().map(|(_, card)| card).collect();
            if is_sure {
                name.cards = Some(cards);
            } else {
                name.known = cards;
            }
            self.seen.extend(printings);
        }
        self.prefer_wholes();
    }

    async fn look_in_the_web(
        &mut self,
        inner: &Inner,
        report: &dyn Fn(&Self),
    ) -> Result<(), SearchError> {
        // Os nomes em inglês, inclusive de uma face.
        for keys in batches(&unanswered(&self.names)) {
            let page = collection(inner, &by_name(&self.names, &keys)).await?;
            let printings = self.keep(&page);
            answer(&mut self.names, &keys, &printings, false);
            report(self);
        }
        let missing = |asked: &&Asked| self.names[&asked.key].cards.is_none();
        let wholes = self.asked.iter().filter(missing);
        let mut wholes: Vec<_> = wholes.filter_map(|asked| asked.whole.clone()).collect();
        wholes.sort();
        wholes.dedup();
        for keys in batches(&wholes) {
            let page = collection(inner, &by_name(&self.wholes, &keys)).await?;
            let printings = self.keep(&page);
            answer(&mut self.wholes, &keys, &printings, false);
            self.prefer_wholes();
            report(self);
        }
        // Os impressos: primeiro em português, depois em qualquer idioma.
        for (filter, is_last) in [("game:paper lang:pt", false), ("game:paper", true)] {
            for keys in queries(&self.names) {
                let names = keys.iter().map(|key| &self.names[key].text);
                let names: Vec<_> = names.map(|name| quoted(name)).collect();
                let query = format!("{filter} ({})", names.join(" or "));
                let page = inner.page(&query, "unique=cards").await?;
                let printings = self.keep(&page);
                answer(&mut self.names, &keys, &printings, is_last);
                report(self);
            }
        }
        for wanted in batches(&self.missing_editions()) {
            let ids: Vec<Value> = wanted.iter().map(|(_, id)| id.clone()).collect();
            let page = collection(inner, &ids).await?;
            let printings = self.keep(&page);
            for ((set, oracle), _) in wanted {
                let is_it = |p: &&Printing| set.has(p) && p.oracle_id == oracle;
                let found = printings.iter().find(is_it).cloned();
                self.editions.insert((set, oracle), found);
            }
            report(self);
        }
        Ok(())
    }

    fn keep(&mut self, page: &Page) -> Vec<Printing> {
        let printings = page.printings();
        self.seen.extend(printings.iter().cloned());
        self.fresh.extend(printings.iter().cloned());
        printings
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
        for asked in &self.asked {
            let (Some(set), Some(cards)) = (&asked.set, &self.names[&asked.key].cards) else {
                continue;
            };
            for card in cards {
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
            return Some(choose(asked, cards).unwrap_or(Resolution::NotFound));
        };
        let mut is_known = true;
        for card in cards {
            match self.edition(set, card) {
                Sought::Is(printing) => return Some(listed(asked, card, printing)),
                Sought::Missing => {}
                Sought::Unknown => is_known = false,
            }
        }
        if !is_known {
            return None;
        }
        Some(match choose(asked, cards) {
            Some(Resolution::Found(card)) => Resolution::OtherEdition(card),
            Some(other) => other,
            None => Resolution::NotFound,
        })
    }

    /// Sem rede, o nome já visto serve. A edição pedida que não se viu, não: a linha
    /// fica para depois, em vez de trocar de edição calada.
    fn settle_offline(&self, asked: &Asked) -> Option<Resolution> {
        let cards = &self.names[&asked.key].known;
        let Some(set) = &asked.set else {
            return choose(asked, cards);
        };
        cards.iter().find_map(|card| match self.edition(set, card) {
            Sought::Is(printing) => Some(listed(asked, card, printing)),
            Sought::Missing | Sought::Unknown => None,
        })
    }
}

/// A única carta do nome, ou as que o usuário tem de separar.
fn choose(asked: &Asked, cards: &[FoundCard]) -> Option<Resolution> {
    match cards {
        [] => None,
        [card] => {
            let printing = NewPrinting::Suggested(card.printing.clone());
            Some(Resolution::Found(ready(asked, card, printing)))
        }
        cards => Some(Resolution::Ambiguous(cards.to_vec())),
    }
}

fn listed(asked: &Asked, card: &FoundCard, printing: &Printing) -> Resolution {
    let printing = NewPrinting::Asked(printing.clone());
    Resolution::Found(ready(asked, card, printing))
}

fn ready(asked: &Asked, card: &FoundCard, printing: NewPrinting) -> Box<NewDeckCard> {
    Box::new(NewDeckCard {
        name: card.name.clone(),
        zone: asked.entry.zone,
        quantity: asked.entry.quantity,
        finish: asked.entry.finish,
        proxy: false,
        printing: Some(printing),
    })
}

fn enter(names: &mut Names, text: &str) -> String {
    let key = key(text);
    let name = names.entry(key.clone()).or_default();
    if name.text.is_empty() {
        text.clone_into(&mut name.text);
    }
    key
}

fn whole_name(entry: &ParsedEntry) -> Option<String> {
    let code = entry.set_code.as_ref()?;
    let whole = format!("{} ({code})", entry.name);
    let is_there = normalize_name(&entry.raw).contains(&normalize_name(&whole));
    (is_there && entry.collector_number.is_none()).then_some(whole)
}

fn unanswered(names: &Names) -> Vec<String> {
    let missing = names.iter().filter(|(_, name)| name.cards.is_none());
    missing.map(|(key, _)| key.clone()).collect()
}

/// Anota as cartas achadas. Na última pergunta, o nome sem carta não existe.
fn answer(names: &mut Names, keys: &[String], printings: &[Printing], is_last: bool) {
    for key in keys {
        let cards = best(printings, key);
        if let Some(name) = names.get_mut(key)
            && (is_last || !cards.is_empty())
        {
            name.cards = Some(cards.into_iter().map(|(_, card)| card).collect());
        }
    }
}

fn batches<T: Clone>(all: &[T]) -> Vec<Vec<T>> {
    all.chunks(BATCH).map(<[T]>::to_vec).collect()
}

/// Os nomes sem resposta, em perguntas que cabem no limite de tamanho.
fn queries(names: &Names) -> Vec<Vec<String>> {
    let mut all: Vec<Vec<String>> = Vec::new();
    let mut size = 0;
    for key in unanswered(names) {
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

fn quoted(name: &str) -> String {
    format!("!\"{}\"", unquoted(name))
}

/// O pedido de lista só acha a carta de duas faces pela primeira.
fn first_face(name: &str) -> &str {
    let first = name.split('/').next().unwrap_or(name).trim();
    if first.is_empty() { name } else { first }
}

fn by_name(names: &Names, keys: &[String]) -> Vec<Value> {
    let texts = keys.iter().map(|key| &*names[key].text);
    texts
        .map(|text| json!({"name": first_face(text)}))
        .collect()
}

async fn collection(inner: &Inner, ids: &[Value]) -> Result<Page, SearchError> {
    let body = json!({ "identifiers": ids }).to_string();
    Page::read(&inner.client.post("/cards/collection", body).await?)
}
