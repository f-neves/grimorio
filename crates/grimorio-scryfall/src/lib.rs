//! Busca de cartas no Scryfall, com o que o aparelho já viu.
//!
//! O mesmo código serve ao site e ao aplicativo: roda na página, com o `fetch`
//! do navegador ou do `WebView`. O cabeçalho `User-Agent`, que o Scryfall exige, é o
//! do próprio navegador, que não deixa a página trocá-lo.

mod card;
mod client;
mod csv;
#[cfg(target_arch = "wasm32")]
mod fetch;
mod index;
mod list;
mod missing;
mod prints;

use std::cell::Cell;
use std::collections::BTreeSet;
use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use grimorio_core::csv::{CsvFound, CsvRow, CsvSearch};
use grimorio_core::deck_import::ParsedEntry;
use grimorio_core::decks::Printing;
use grimorio_core::search::{
    CardIndex, CardSearch, Edition, Editions, FoundCard, FoundCards, KnownCards, MissingCards,
    Progress, ResolvedEntry, Search, SearchError, Source,
};
use grimorio_core::text::{name_key as key, search_name};

pub use card::{BulkCard, BulkToken};
use card::{Page, Wanted, best, can_be_asked, found, goes_in_a_deck, matches};
pub use client::{Answer, INTERVAL, Request, Unreachable, Web};
use client::{Client, Failure, encode};
#[cfg(target_arch = "wasm32")]
pub use fetch::{Fetch, FetchIndex, keep_index_fresh};
pub use index::{IndexSite, RefreshError, refresh_index};
pub use prints::{Missed, PrintKeeper, PrintSite};

/// Espera depois de cada tecla, antes de ir à rede.
const TYPING: Duration = Duration::from_millis(250);

/// Quantas impressões do aparelho entram numa busca.
const KNOWN_LIMIT: u32 = 200;
/// E quantas do índice de nomes.
const INDEX_LIMIT: u32 = 200;

/// Só cartas de papel, nos idiomas que se mostram.
const SHOWN: &str = "game:paper (lang:en or lang:pt)";

/// A busca de cartas. Uma só por página: é ela que conta os pedidos.
#[derive(Clone)]
pub struct Scryfall(Rc<Inner>);

struct Inner {
    client: Client,
    known: Rc<dyn KnownCards>,
    index: Rc<dyn CardIndex>,
    /// Quantas vezes já se pediram as fichas que faltam. Só a última continua.
    fetches: Cell<u32>,
}

impl fmt::Debug for Scryfall {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Scryfall").field(&self.0.client).finish()
    }
}

impl Scryfall {
    pub fn new(web: Rc<dyn Web>, known: Rc<dyn KnownCards>, index: Rc<dyn CardIndex>) -> Self {
        let client = Client::new(web);
        Self(Rc::new(Inner {
            client,
            known,
            index,
            fetches: Cell::default(),
        }))
    }
}

impl CardSearch for Scryfall {
    fn search(&self, text: String) -> Search<FoundCards> {
        let inner = self.0.clone();
        Box::pin(async move {
            let _ahead = inner.client.ahead();
            inner.search(&text, false).await
        })
    }

    fn search_web(&self, text: String) -> Search<FoundCards> {
        let inner = self.0.clone();
        Box::pin(async move {
            let _ahead = inner.client.ahead();
            inner.search(&text, true).await
        })
    }

    fn resolve_list(
        &self,
        entries: Vec<ParsedEntry>,
        progress: Box<dyn Fn(Progress)>,
    ) -> Search<Vec<ResolvedEntry>> {
        let inner = self.0.clone();
        Box::pin(async move {
            let _ahead = inner.client.ahead();
            list::resolve(&inner, entries, &*progress).await
        })
    }

    fn editions(&self, oracle_id: String) -> Search<Editions> {
        let inner = self.0.clone();
        Box::pin(async move {
            let _ahead = inner.client.ahead();
            inner.editions(oracle_id).await
        })
    }

    fn fetch_missing(&self, progress: Box<dyn Fn(Progress)>) -> Search<MissingCards> {
        let inner = self.0.clone();
        Box::pin(async move { missing::fetch(&inner, &*progress).await })
    }
}

impl CsvSearch for Scryfall {
    fn resolve_csv(
        &self,
        rows: Vec<CsvRow>,
        progress: Box<dyn Fn(Progress)>,
    ) -> Search<Vec<CsvFound>> {
        let inner = self.0.clone();
        Box::pin(async move { csv::resolve(&inner, &rows, &*progress).await })
    }
}

/// `None` é a busca que não achou nada.
fn read_page(text: Option<String>) -> Result<Page, Failure> {
    match text {
        Some(text) => Ok(Page::read(&text)?),
        None => Ok(Page {
            data: Vec::new(),
            has_more: false,
            not_found: Vec::new(),
        }),
    }
}

impl Inner {
    /// `asks_web` é o pedido do usuário para procurar também na rede.
    async fn search(&self, text: &str, asks_web: bool) -> FoundCards {
        let text = search_name(text);
        if text.is_empty() {
            return FoundCards::default();
        }
        if !asks_web {
            self.client.wait(TYPING).await;
        }
        let known = self.known.containing(text.clone(), KNOWN_LIMIT).await;
        let mut known = known.unwrap_or_default();
        known.retain(goes_in_a_deck);
        // O índice tem todas as cartas, menos as que saíram depois dele: o que ele não
        // acha, a rede procura.
        let listed = self.index.containing(text.clone(), INDEX_LIMIT).await;
        let mut listed = listed.unwrap_or_default();
        let is_cut = listed.len() >= INDEX_LIMIT as usize;
        if is_cut {
            // A face que se chama assim, como "Pó", pode ter ficado de fora do limite.
            let same = self.index.named(text.clone()).await;
            listed.extend(same.unwrap_or_default());
        }
        let is_full = is_cut || known.len() >= KNOWN_LIMIT as usize;
        let mut source = Source::Device;
        if !listed.is_empty()
            && let Ok(Some(state)) = self.index.state().await
        {
            source = Source::Index(state);
            if !asks_web {
                return FoundCards {
                    cards: in_order(&text, listed, known),
                    source,
                    error: None,
                    has_more: is_full,
                };
            }
        }
        known.splice(0..0, listed);
        // Uma letra só traria metade das cartas que existem.
        if text.chars().nth(1).is_none() {
            return FoundCards {
                cards: in_order(&text, Vec::new(), known),
                source,
                error: None,
                has_more: true,
            };
        }
        if !can_be_asked(&text) {
            return FoundCards {
                cards: in_order(&text, Vec::new(), known),
                source,
                error: None,
                has_more: false,
            };
        }
        let mut seen = Vec::new();
        let (has_more, error) = match self.typed(&text, &mut seen).await {
            Ok(has_more) => {
                source = Source::Web;
                (has_more, None)
            }
            Err(error) => (is_full, Some(error)),
        };
        self.remember(&seen).await;
        FoundCards {
            cards: in_order(&text, seen, known),
            source,
            error,
            has_more,
        }
    }

    /// As cartas da rede com o texto no nome. Diz se há mais do que as devolvidas.
    async fn typed(&self, text: &str, seen: &mut Vec<Printing>) -> Result<bool, SearchError> {
        let exact = format!("{SHOWN} !\"{}\"", unquoted(text));
        // Entre aspas, o Scryfall só acha o acento certo. Sem elas, a palavra não pode
        // ter sinal, que ele leria como pergunta.
        let words = text.split(|c: char| !c.is_alphanumeric());
        let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
        let query = if words.is_empty() {
            exact.clone()
        } else {
            format!("{SHOWN} name:{}", words.join(" name:"))
        };
        let page = self.page(&query, "unique=cards&order=name").await?;
        seen.extend(page.printings());
        // Vem por ordem de nome: a de nome igual pode ter ficado para outra página.
        let wanted = Wanted::new(text);
        if page.has_more && !seen.iter().any(|card| matches(card, &wanted).is_some()) {
            seen.extend(self.page(&exact, "unique=cards").await?.printings());
        }
        Ok(page.has_more)
    }

    async fn page(&self, query: &str, rest: &str) -> Result<Page, Failure> {
        let query = encode(query);
        let path = format!("/cards/search?q={query}&include_multilingual=true&{rest}");
        read_page(self.client.get(&path).await?)
    }

    /// O mesmo, atrás das buscas da tela.
    async fn page_behind(&self, query: &str, rest: &str) -> Result<Page, Failure> {
        let query = encode(query);
        let path = format!("/cards/search?q={query}&include_multilingual=true&{rest}");
        read_page(self.client.get_patiently(&path).await?)
    }

    async fn editions(&self, oracle_id: String) -> Editions {
        let query = format!("{SHOWN} oracleid:{}", unquoted(&oracle_id));
        let mut editions: Vec<Edition> = Vec::new();
        let mut error = None;
        for page in 1.. {
            let rest = format!("unique=prints&order=released&dir=desc&page={page}");
            match self.page(&query, &rest).await {
                Ok(page) => {
                    editions.extend(page.data.iter().filter_map(card::Card::edition));
                    if !page.has_more {
                        break;
                    }
                }
                Err(failed) => {
                    error = Some(failed.into());
                    break;
                }
            }
        }
        let printings = editions.iter().map(|edition| &edition.card.printing);
        self.remember(&printings.cloned().collect::<Vec<_>>()).await;
        if error.is_some() {
            let known = self.known.of_card(oracle_id).await.unwrap_or_default();
            let has: BTreeSet<_> = editions
                .iter()
                .map(|e| e.card.printing.id.clone())
                .collect();
            let missing = known
                .into_iter()
                .filter(|printing| !has.contains(&printing.id));
            editions.extend(missing.map(|printing| Edition {
                card: found(printing),
                set_name: None,
                released_at: None,
                finishes: Vec::new(),
            }));
        }
        Editions { editions, error }
    }

    /// Guardar é só para a próxima vez: a falha não estraga a resposta desta.
    async fn remember(&self, printings: &[Printing]) {
        if !printings.is_empty() {
            let _ = self.known.remember(printings.to_vec()).await;
        }
    }
}

/// Uma vez cada carta: as de nome igual, as que começam com o texto e as outras.
fn in_order(text: &str, seen: Vec<Printing>, known: Vec<Printing>) -> Vec<FoundCard> {
    let wanted = Wanted::new(text);
    // Na tela aparecem todas, e a de teste de jogo é tão escolha quanto as outras.
    let exact = best(seen.iter().chain(&known), &wanted, &BTreeSet::new());
    let mut cards: Vec<FoundCard> = exact.into_iter().map(|found| found.card).collect();
    let mut has: BTreeSet<String> = cards.iter().map(|c| c.printing.oracle_id.clone()).collect();
    let exact = cards.len();
    for printing in seen.into_iter().chain(known) {
        if has.insert(printing.oracle_id.clone()) {
            cards.push(found(printing));
        }
    }
    let starts = |name: &str| key(name).starts_with(wanted.key());
    cards[exact..].sort_by_cached_key(|card| !(starts(&card.name) || starts(&card.printing.name)));
    cards
}

/// Sem as aspas, que fechariam o nome no meio da pergunta.
fn unquoted(text: &str) -> String {
    text.replace('"', "")
}
