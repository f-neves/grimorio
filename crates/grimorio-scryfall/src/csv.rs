//! O CSV da coleção: de cada linha para a impressão que ela diz.
//!
//! A edição é a carta física que a pessoa tem. Ao contrário da lista de um deck, aqui nada se
//! sugere: ou a impressão é a que o arquivo diz, ou a linha fica pendente. Os pedidos vão atrás
//! das buscas da tela.

use std::collections::{BTreeMap, BTreeSet};

use grimorio_core::csv::{CsvFound, CsvLanguage, CsvRow, is_set_code};
use grimorio_core::decks::Printing;
use grimorio_core::search::{FoundCard, Progress, SearchError};
use grimorio_core::text::search_name;
use serde_json::{Value, json};

use crate::Inner;
use crate::card::{Card, Match, Page, Wanted, found, matches};
use crate::client::Failure;
use crate::list::{BATCH, Batches, QUERY_CHARS, QUERY_NAMES, quoted};

/// A edição que se procura. Iguais, perguntam-se uma vez.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Edition {
    set: String,
    by: By,
    lang: &'static str,
    /// O arquivo diz o idioma. Senão, o inglês é suposto, e serve a carta que só saiu em outro.
    is_said: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum By {
    /// O número, como está no arquivo: o pedido de lista distingue maiúsculas ("DD1-33").
    Number(String),
    /// O nome, dobrado para a busca.
    Name(String),
}

impl Edition {
    fn has(&self, card: &Card, printing: &Printing) -> bool {
        let is_it = match &self.by {
            By::Number(number) => printing.collector_number.to_lowercase() == number.to_lowercase(),
            By::Name(_) => true,
        };
        let speaks = printing.lang == self.lang || (!self.is_said && self.is_by_number());
        is_it && speaks && printing.set_code == self.set && !card.is_digital()
    }

    fn is_by_number(&self) -> bool {
        matches!(self.by, By::Number(_))
    }

    /// O pedido de lista não diz idioma: vem a carta em inglês.
    fn is_listed(&self) -> bool {
        self.is_by_number() && self.lang == "en"
    }
}

/// As cartas de um nome, pelo que o índice sabe.
#[derive(Default)]
struct Cards {
    oracles: BTreeSet<String>,
    /// Os nomes delas em inglês.
    english: BTreeSet<String>,
    /// O nome só é de carta em português.
    is_portuguese: bool,
}

/// O que o nome da linha diz da impressão do id.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Named {
    /// É desta carta, ou nada o desmente.
    Same,
    Other,
    /// Sem o índice, o nome em outro idioma não se confere.
    Unsure,
}

struct File {
    rows: Vec<CsvRow>,
    answers: Vec<Option<CsvFound>>,
    /// Pelo nome dobrado.
    names: BTreeMap<String, Cards>,
    /// Das linhas em que a impressão do id não é a que o arquivo escreve.
    by_id: BTreeMap<usize, Printing>,
    /// O aparelho tem o índice de nomes, e ele respondeu.
    has_index: bool,
    fresh: Vec<Printing>,
}

pub(crate) async fn resolve(
    inner: &Inner,
    rows: &[CsvRow],
    progress: &dyn Fn(Progress),
) -> Vec<CsvFound> {
    let mut file = File {
        answers: rows.iter().map(at_once).collect(),
        names: BTreeMap::new(),
        by_id: BTreeMap::new(),
        has_index: false,
        fresh: Vec::new(),
        rows: rows.to_vec(),
    };
    file.look_in_the_device(inner).await;
    file.report(progress);
    let error = file.look_in_the_web(inner, progress).await.err();
    let error = error.unwrap_or_else(|| SearchError::Failed("linha sem resposta".to_owned()));
    let answers = file.answers.into_iter();
    answers
        .map(|answer| answer.unwrap_or_else(|| CsvFound::Unreached(error.clone())))
        .collect()
}

/// O que não precisa de rede.
fn at_once(row: &CsvRow) -> Option<CsvFound> {
    if !row.has_edition() {
        return Some(CsvFound::NoEdition);
    }
    // O nome se compara com a impressão do id, ainda que a linha não diga mais nada.
    if row.printing_id().is_some() {
        return None;
    }
    // Só o número, só o idioma ou um id que não serve não dizem a impressão. E o Scryfall
    // recusaria o lote por uma sigla que não é uma.
    let is_number = |number: &String| {
        let is_bad = |c: char| c.is_whitespace() || c.is_control() || matches!(c, '"' | '\\');
        number.chars().count() <= 12 && !number.contains(is_bad)
    };
    let is_asked = row.set_code.as_deref().is_some_and(is_set_code)
        && row.collector_number.as_ref().is_none_or(is_number)
        && row.language() != CsvLanguage::Unknown;
    (!is_asked).then_some(CsvFound::Lost)
}

/// O que a linha escreve da edição é o que a impressão é?
fn agrees(row: &CsvRow, printing: &Printing) -> bool {
    has_same_set(row, printing)
        && has_same_number(row, printing)
        && match row.language() {
            CsvLanguage::Unsaid => true,
            CsvLanguage::Known(lang) => lang == printing.lang,
            CsvLanguage::Unknown => false,
        }
}

fn has_same_set(row: &CsvRow, printing: &Printing) -> bool {
    let set = row.set_code.as_ref();
    set.is_none_or(|set| set.to_lowercase() == printing.set_code)
}

fn has_same_number(row: &CsvRow, printing: &Printing) -> bool {
    let number = row.collector_number.as_ref();
    let its = printing.collector_number.to_lowercase();
    number.is_none_or(|number| number.to_lowercase() == its)
}

async fn collection(inner: &Inner, ids: &[Value]) -> Result<Page, Failure> {
    let body = json!({ "identifiers": ids }).to_string();
    let path = "/cards/collection";
    let text = inner.client.post_patiently(path, body).await?;
    Ok(Page::read(&text)?)
}

impl File {
    fn report(&self, progress: &dyn Fn(Progress)) {
        let done = self.answers.iter().flatten().count();
        let total = self.rows.len();
        progress(Progress { done, total });
    }

    /// As linhas sem resposta.
    fn open(&self) -> impl Iterator<Item = (usize, &CsvRow)> {
        let all = self.rows.iter().zip(&self.answers).enumerate();
        all.filter(|(_, (_, answer))| answer.is_none())
            .map(|(at, (row, _))| (at, row))
    }

    async fn look_in_the_device(&mut self, inner: &Inner) {
        let names: BTreeSet<String> = self.open().map(|(_, row)| search_name(&row.name)).collect();
        let names: Vec<String> = names.into_iter().collect();
        if names.is_empty() {
            return;
        }
        let listed = inner.index.by_names(names.clone()).await;
        let state = inner.index.state().await;
        self.has_index = listed.is_ok() && matches!(state, Ok(Some(_)));
        for (name, listed) in names.iter().zip(listed.unwrap_or_default()) {
            let wanted = Wanted::new(name);
            let mut cards = Cards {
                is_portuguese: !listed.is_empty(),
                ..Cards::default()
            };
            for printing in listed.into_iter().map(|listed| listed.printing) {
                let how = matches(&printing, &wanted);
                cards.is_portuguese &= matches!(how, Some((Match::Portuguese { .. }, _)));
                cards.oracles.insert(printing.oracle_id);
                cards.english.insert(printing.name);
            }
            self.names.insert(name.clone(), cards);
        }

        let known = inner.known.by_names(names).await.unwrap_or_default();
        let mut by_id = BTreeMap::new();
        let mut by_number = BTreeMap::new();
        for printing in known.into_iter().flatten() {
            let number = printing.collector_number.to_lowercase();
            let key = (printing.set_code.clone(), number, printing.lang.clone());
            by_number.insert(key, printing.clone());
            by_id.insert(printing.id.clone(), printing);
        }
        for at in 0..self.rows.len() {
            if self.answers[at].is_some() {
                continue;
            }
            let row = &self.rows[at];
            let id = row.printing_id();
            if let Some(printing) = id.as_ref().and_then(|id| by_id.get(id)) {
                if agrees(row, printing) && self.is_card(row, printing) {
                    self.answers[at] = Some(card(printing));
                    continue;
                }
                // O que parece sigla pode ser o nome da coleção ("Mirage"), que o aparelho não
                // guarda: pergunta-se pelo id.
                if has_same_set(row, printing) {
                    self.by_id.insert(at, printing.clone());
                }
            }
            // A edição escrita por inteiro vale mais que o id, e não precisa dele.
            let is_whole = row.set_code.is_some()
                && row.collector_number.is_some()
                && row.language() != CsvLanguage::Unsaid;
            if id.is_some() && !is_whole && !self.by_id.contains_key(&at) {
                continue;
            }
            let known = match self.edition(at) {
                Some(Edition {
                    set,
                    by: By::Number(number),
                    lang,
                    ..
                }) => by_number.get(&(set, number.to_lowercase(), lang.to_owned())),
                _ => None,
            };
            if let Some(printing) = known.filter(|printing| self.is_card(row, printing)) {
                self.answers[at] = Some(card(printing));
            }
        }
    }

    /// A edição que a linha escreve. O que ela não escreve vem da impressão do id: "o id, em
    /// português" é a mesma coleção e o mesmo número, e "o id, número 61" é o mesmo idioma.
    /// `None` quando não dá para pedir, quando a coleção seria de um e o número do outro, ou quando
    /// a escrita é a do id, e só o nome não é.
    fn edition(&self, at: usize) -> Option<Edition> {
        let mut row = self.rows[at].clone();
        row.scryfall_id = None;
        if let Some(printing) = self.by_id.get(&at) {
            if agrees(&row, printing) {
                return None;
            }
            row.language.get_or_insert_with(|| printing.lang.clone());
            if row.set_code.is_none() && !has_same_number(&row, printing) {
                return None;
            }
            let set = row
                .set_code
                .get_or_insert_with(|| printing.set_code.clone());
            if set.to_lowercase() == printing.set_code {
                row.collector_number
                    .get_or_insert_with(|| printing.collector_number.clone());
            }
        }
        if at_once(&row).is_some() {
            return None;
        }
        let name = search_name(&row.name);
        let (lang, is_said) = match row.language() {
            CsvLanguage::Known(lang) => (lang, true),
            // Quem escreve o nome em português tem a carta em português.
            _ if self
                .names
                .get(&name)
                .is_some_and(|cards| cards.is_portuguese) =>
            {
                ("pt", true)
            }
            _ => ("en", false),
        };
        let number = row.collector_number.as_ref();
        Some(Edition {
            set: row.set_code.as_ref()?.to_lowercase(),
            by: number.map_or(By::Name(name), |number| By::Number(number.clone())),
            lang,
            is_said,
        })
    }

    /// A impressão escrita não se achou. Se o id é de outra, o usuário escolhe.
    fn lost(&self, at: usize) -> CsvFound {
        match self.by_id.get(&at) {
            Some(printing) => CsvFound::Versions(Some(Box::new(found(printing.clone())))),
            None => CsvFound::Lost,
        }
    }

    /// A impressão é da carta que a linha diz?
    fn is_card(&self, row: &CsvRow, printing: &Printing) -> bool {
        matches(printing, &Wanted::new(&row.name)).is_some()
            || self.oracles(row).contains(&printing.oracle_id)
    }

    /// O nome da linha diz que o id é desta carta?
    fn names(&self, row: &CsvRow, card: &Card, printing: &Printing) -> Named {
        let is_foreign = matches!(row.language(), CsvLanguage::Known(lang) if lang != "en");
        if self.is_card(row, printing) {
            Named::Same
        } else if self.has_index {
            // O nome que o índice não conhece não desmente o id.
            let is_known = !self.oracles(row).is_empty();
            if is_known { Named::Other } else { Named::Same }
        } else if card.is_named(&row.name) {
            Named::Same
        } else if is_foreign {
            Named::Unsure
        } else {
            Named::Other
        }
    }

    fn oracles(&self, row: &CsvRow) -> &BTreeSet<String> {
        static NONE: BTreeSet<String> = BTreeSet::new();
        let cards = self.names.get(&search_name(&row.name));
        cards.map_or(&NONE, |cards| &cards.oracles)
    }

    async fn look_in_the_web(
        &mut self,
        inner: &Inner,
        progress: &dyn Fn(Progress),
    ) -> Result<(), SearchError> {
        self.ask_ids(inner, progress).await?;
        // A mesma edição em várias linhas pergunta-se uma vez.
        let mut asked = BTreeMap::<Edition, Vec<usize>>::new();
        let open: Vec<usize> = self.open().map(|(at, _)| at).collect();
        for at in open {
            match self.edition(at) {
                Some(edition) => asked.entry(edition).or_default().push(at),
                None => self.answers[at] = Some(self.lost(at)),
            }
        }
        let (listed, sought): (Vec<_>, Vec<_>) = asked
            .into_iter()
            .partition(|(edition, _)| edition.is_listed());
        let mut left = Batches::new(listed.chunks(BATCH).map(<[_]>::to_vec).collect());
        while let Some(batch) = left.next() {
            let ids = batch.iter().map(|(edition, _)| match &edition.by {
                By::Number(number) | By::Name(number) => {
                    json!({ "set": edition.set, "collector_number": number })
                }
            });
            let answer = collection(inner, &ids.collect::<Vec<_>>()).await;
            self.take(inner, batch, answer, &mut left).await?;
            self.report(progress);
        }
        let mut left = Batches::new(self.queries(sought));
        while let Some(batch) = left.next() {
            let terms = batch.iter().map(|(edition, rows)| self.term(edition, rows));
            let query = format!(
                "lang:{} ({})",
                batch[0].0.lang,
                terms.collect::<Vec<_>>().join(" or ")
            );
            let answer = inner
                .page_behind(&query, "unique=prints&include_extras=true")
                .await;
            self.take(inner, batch, answer, &mut left).await?;
            self.report(progress);
        }
        Ok(())
    }

    /// As linhas com id. O que não vem, ou não é o que a linha escreve, segue pela edição escrita.
    async fn ask_ids(
        &mut self,
        inner: &Inner,
        progress: &dyn Fn(Progress),
    ) -> Result<(), SearchError> {
        let mut asked = BTreeMap::<String, Vec<usize>>::new();
        for (at, row) in self.open() {
            let id = row.printing_id();
            if let Some(id) = id.filter(|_| !self.by_id.contains_key(&at)) {
                asked.entry(id).or_default().push(at);
            }
        }
        let asked: Vec<_> = asked.into_iter().collect();
        let mut left = Batches::new(asked.chunks(BATCH).map(<[_]>::to_vec).collect());
        while let Some(batch) = left.next() {
            let ids = batch.iter().map(|(id, _)| json!({ "id": id }));
            let page = match collection(inner, &ids.collect::<Vec<_>>()).await {
                Ok(page) => page,
                Err(failure) => {
                    left.refused(batch, failure)?;
                    continue;
                }
            };
            for (id, rows) in batch {
                let Some(found) = page.data.iter().find(|card| card.id == id) else {
                    continue;
                };
                // Sem saber o que ela é, não dá para conferir.
                let Some(printing) = found.printing() else {
                    continue;
                };
                if !found.is_digital() {
                    self.fresh.push(printing.clone());
                }
                let set_name = found.set_name.as_deref().map(search_name);
                for at in rows {
                    let set = &mut self.rows[at].set_code;
                    if set.is_some() && set.as_deref().map(search_name) == set_name {
                        *set = Some(printing.set_code.clone());
                    }
                    let row = &self.rows[at];
                    let named = self.names(row, found, &printing);
                    if named == Named::Other || !agrees(row, &printing) {
                        self.by_id.insert(at, printing.clone());
                        continue;
                    }
                    // A ficha da digital se lê à parte.
                    let is_paper = !found.is_digital();
                    self.answers[at] = Some(match named {
                        Named::Unsure => CsvFound::OtherName(is_paper.then(|| shown(&printing))),
                        _ if is_paper => card(&printing),
                        _ => CsvFound::Id,
                    });
                }
            }
            self.keep(inner).await;
            self.report(progress);
        }
        Ok(())
    }

    /// Dá a cada linha do lote a resposta dela.
    async fn take(
        &mut self,
        inner: &Inner,
        batch: Vec<(Edition, Vec<usize>)>,
        answer: Result<Page, Failure>,
        left: &mut Batches<(Edition, Vec<usize>)>,
    ) -> Result<(), SearchError> {
        let page = match answer {
            // Pode faltar impressão de qualquer uma.
            Ok(page) if page.has_more && batch.len() > 1 => {
                left.split(batch);
                return Ok(());
            }
            Ok(page) => page,
            Err(failure) => {
                if let Some(((_, rows), error)) = left.refused(batch, failure)? {
                    for at in rows {
                        self.answers[at] = Some(CsvFound::Unreached(error.clone()));
                    }
                }
                return Ok(());
            }
        };
        let cards = page.data.iter();
        let cards: Vec<_> = cards
            .filter_map(|card| Some((card, card.printing()?)))
            .collect();
        for (edition, rows) in batch {
            let found = cards.iter().filter(|(card, p)| edition.has(card, p));
            let found: Vec<_> = found.map(|(_, printing)| printing).collect();
            for at in rows {
                let row = &self.rows[at];
                let mine = found.iter().filter(|printing| self.is_card(row, printing));
                self.answers[at] = Some(match mine.collect::<Vec<_>>()[..] {
                    [] => self.lost(at),
                    [printing] if edition.is_by_number() || !page.has_more => {
                        self.fresh.push((*printing).clone());
                        card(printing)
                    }
                    _ => match self.lost(at) {
                        CsvFound::Lost => CsvFound::Versions(None),
                        by_id => by_id,
                    },
                });
            }
        }
        self.keep(inner).await;
        Ok(())
    }

    /// Guarda as impressões que chegaram: tentar de novo não as pede outra vez.
    async fn keep(&mut self, inner: &Inner) {
        let mut fresh = std::mem::take(&mut self.fresh);
        // Uma vez cada, ainda que muitas linhas sejam dela.
        fresh.sort_by(|a, b| a.id.cmp(&b.id));
        fresh.dedup_by(|a, b| a.id == b.id);
        inner.remember(&fresh).await;
    }

    /// O pedaço da pergunta que acha uma edição.
    fn term(&self, edition: &Edition, rows: &[usize]) -> String {
        let name = match &edition.by {
            By::Number(number) => format!("cn:\"{number}\""),
            By::Name(name) => {
                let english = self.names.get(name).map(|cards| &cards.english);
                match english.filter(|english| !english.is_empty()) {
                    Some(english) => {
                        let names: Vec<_> = english.iter().map(|name| quoted(name)).collect();
                        format!("({})", names.join(" or "))
                    }
                    None => quoted(&self.rows[rows[0]].name),
                }
            }
        };
        format!("(set:\"{}\" {name})", edition.set)
    }

    /// Em perguntas de um idioma só, que cabem no limite de tamanho.
    fn queries(&self, asked: Vec<(Edition, Vec<usize>)>) -> Vec<Vec<(Edition, Vec<usize>)>> {
        let mut all: Vec<Vec<(Edition, Vec<usize>)>> = Vec::new();
        let mut size = 0;
        let mut asked = asked;
        asked.sort_by_key(|(edition, _)| edition.lang);
        for one in asked {
            let more = self.term(&one.0, &one.1).chars().count() + " or ".len();
            size += more;
            match all.last_mut() {
                Some(last)
                    if last.len() < QUERY_NAMES
                        && size <= QUERY_CHARS
                        && last[0].0.lang == one.0.lang =>
                {
                    last.push(one);
                }
                _ => {
                    all.push(vec![one]);
                    size = more;
                }
            }
        }
        all
    }
}

fn card(printing: &Printing) -> CsvFound {
    CsvFound::Card(shown(printing))
}

fn shown(printing: &Printing) -> Box<FoundCard> {
    Box::new(found(printing.clone()))
}
