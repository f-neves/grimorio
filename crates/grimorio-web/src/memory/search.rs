//! Busca de mentira, com as cartas de exemplo. Lê o que simular do `sessionStorage`:
//!
//! - `busca-fonte`: `indice`, `indice-velho` ou `internet`. Sem ela, o que o aparelho viu;
//! - `busca-erro`: a rede falha com `Offline`, `Busy` ou `Failed`;
//! - `busca-espera`: demora de cada resposta, em milissegundos;
//! - `busca-pedidos` e `busca-largadas`: ela conta aqui os pedidos e os cancelados.
//!
//! Na lista colada, "Carta gêmea" serve a duas cartas e "Só digital" não tem edição.
//! Só a internet tem a "Goblin Lackey", a "Relentless Rats" e a "Seven Dwarves", as duas com limite
//! próprio de cópias; a lista colada também acha as duas. A "Shock" tem três edições, uma só em foil.

use std::rc::Rc;

use grimorio_core::{
    csv::CardFinish,
    deck_import::ParsedEntry,
    decks::{NewDeckCard, NewPrinting, Printing},
    search::{
        CardSearch, Edition, Editions, FoundCard, FoundCards, IndexState, MissingCards, Progress,
        Resolution, ResolvedEntry, Search, SearchError, Source,
    },
    text::search_name,
};
use leptos::web_sys::js_sys::Reflect;

use super::{MemoryAccess, cards, read, storage, wait};

pub(super) struct MemorySearch(Rc<MemoryAccess>);

/// Conta o pedido e, se ele for largado antes de responder, o cancelamento.
struct Ticket {
    is_answered: bool,
}

impl Ticket {
    fn new() -> Self {
        add_one("busca-pedidos");
        Self { is_answered: false }
    }

    fn answer(mut self) {
        self.is_answered = true;
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        if !self.is_answered {
            add_one("busca-largadas");
        }
    }
}

pub(super) fn add_one(key: &str) {
    let count = read(key).and_then(|count| count.parse::<u32>().ok());
    let count = count.unwrap_or(0) + 1;
    if let Some(storage) = storage() {
        let _ = Reflect::set(&storage, &key.into(), &count.to_string().into());
    }
}

fn error() -> Option<SearchError> {
    match &*read("busca-erro")? {
        "Offline" => Some(SearchError::Offline),
        "Busy" => Some(SearchError::Busy),
        _ => Some(SearchError::Failed("falha pedida".to_owned())),
    }
}

fn found(printing: Printing) -> FoundCard {
    FoundCard {
        name: printing.name.clone(),
        printing,
    }
}

/// As que dizem no texto quantas cópias o deck aceita.
fn with_own_limit() -> Vec<Printing> {
    let texts = [
        (
            "Relentless Rats",
            "A deck can have any number of cards named Relentless Rats.",
        ),
        (
            "Seven Dwarves",
            "A deck can have up to seven cards named Seven Dwarves.",
        ),
    ];
    let model = cards::printings().into_iter().next();
    let cards = texts.into_iter().zip(1..).filter_map(|((name, text), at)| {
        Some(Printing {
            id: format!("3c0f5411-1940-410f-96ce-6f92513f750{at}"),
            oracle_id: search_name(name),
            name: name.to_owned(),
            oracle_text: text.to_owned(),
            ..model.clone()?
        })
    });
    cards.collect()
}

fn containing(text: &str, asks_web: bool) -> FoundCards {
    let error = error();
    let source = read("busca-fonte");
    let index = |is_old| {
        Source::Index(IndexState {
            updated_at: "2026-11-02T10:00:00.000+00:00".to_owned(),
            is_old,
        })
    };
    let is_web = error.is_none() && (asks_web || source.as_deref() == Some("internet"));
    let source = match source.as_deref() {
        _ if is_web => Source::Web,
        Some("indice") => index(false),
        Some("indice-velho") => index(true),
        _ => Source::Device,
    };
    let is_index = matches!(source, Source::Index(_));
    let mut printings = cards::printings();
    if is_web && let Some(goblin) = printings.first().cloned() {
        printings.push(Printing {
            id: "3c0f5411-1940-410f-96ce-6f92513f753a".to_owned(),
            oracle_id: "goblin-lackey".to_owned(),
            name: "Goblin Lackey".to_owned(),
            ..goblin
        });
        printings.extend(with_own_limit());
    }
    let text = search_name(text);
    let matches = |printing: &Printing| {
        let name = search_name(&printing.name);
        text.split(' ').all(|word| name.contains(word))
    };
    printings.retain(matches);
    FoundCards {
        cards: printings.into_iter().map(found).collect(),
        source,
        error: error.filter(|_| asks_web || !is_index),
        has_more: text.chars().count() == 1,
    }
}

fn editions(oracle_id: &str) -> Editions {
    let error = error();
    let mut printings = cards::printings();
    printings.retain(|printing| printing.oracle_id == oracle_id);
    let edition = |printing: &Printing, set: &str, year: &str, finish| {
        let mut printing = printing.clone();
        if set != "Original" {
            printing.id = format!("{}{}", &printing.id[..35], &year[3..]);
            printing.set_code = format!("s{}", &year[2..]);
        }
        Edition {
            card: found(printing),
            set_name: error.is_none().then(|| set.to_owned()),
            released_at: error.is_none().then(|| format!("{year}-05-01")),
            finishes: if error.is_none() { finish } else { Vec::new() },
        }
    };
    let (common, foil) = (CardFinish::Nonfoil, CardFinish::Foil);
    let editions = printings.iter().flat_map(|printing| {
        let original = edition(printing, "Original", "2018", vec![common, foil]);
        if printing.name != "Shock" {
            return vec![original];
        }
        vec![
            edition(printing, "Edição só em foil", "2025", vec![foil]),
            edition(printing, "Edição do meio", "2021", vec![common]),
            original,
        ]
    });
    Editions {
        editions: editions.collect(),
        error: error.clone(),
    }
}

/// O nome tem de ser inteiro. O erro pedido só vale para o que o aparelho não conhece.
fn resolve(entry: &ParsedEntry) -> Resolution {
    let ready = |name: &str, printing| {
        Box::new(NewDeckCard {
            name: name.to_owned(),
            zone: entry.zone,
            quantity: entry.quantity,
            finish: entry.finish,
            proxy: false,
            printing,
        })
    };
    let name = search_name(&entry.name);
    let printings = cards::printings();
    if name == "so digital" {
        return Resolution::Found(ready(&entry.name, None));
    }
    if name == "carta gemea" {
        let twins = printings.into_iter().take(2).map(found);
        return Resolution::Ambiguous(twins.collect());
    }
    let mut known = printings.into_iter().chain(with_own_limit());
    let Some(printing) = known.find(|printing| search_name(&printing.name) == name) else {
        return error().map_or(Resolution::NotFound, Resolution::Unreached);
    };
    let name = printing.name.clone();
    match &entry.set_code {
        Some(set) if !set.eq_ignore_ascii_case(&printing.set_code) => {
            Resolution::OtherEdition(ready(&name, Some(NewPrinting::Suggested(printing))))
        }
        Some(_) => Resolution::Found(ready(&name, Some(NewPrinting::Asked(printing)))),
        None => Resolution::Found(ready(&name, Some(NewPrinting::Suggested(printing)))),
    }
}

impl MemorySearch {
    pub(super) fn new(access: Rc<MemoryAccess>) -> Self {
        Self(access)
    }

    fn reply<T: 'static>(&self, run: impl FnOnce() -> T + 'static) -> Search<T> {
        let access = self.0.clone();
        let ticket = Ticket::new();
        Box::pin(async move {
            // A de verdade lê primeiro o aparelho: espera o banco abrir.
            let _ = access.opened().await;
            let ms = read("busca-espera").and_then(|ms| ms.parse().ok());
            wait(ms.unwrap_or(0)).await;
            ticket.answer();
            run()
        })
    }
}

impl CardSearch for MemorySearch {
    fn search(&self, text: String) -> Search<FoundCards> {
        self.reply(move || containing(&text, false))
    }

    fn search_web(&self, text: String) -> Search<FoundCards> {
        self.reply(move || containing(&text, true))
    }

    /// Uma linha por vez, cada uma com a demora pedida.
    fn resolve_list(
        &self,
        entries: Vec<ParsedEntry>,
        progress: Box<dyn Fn(Progress)>,
    ) -> Search<Vec<ResolvedEntry>> {
        let access = self.0.clone();
        let ticket = Ticket::new();
        Box::pin(async move {
            let _ = access.opened().await;
            let ms = read("busca-espera").and_then(|ms| ms.parse().ok());
            let total = entries.len();
            let mut resolved = Vec::new();
            for entry in entries {
                wait(ms.unwrap_or(0)).await;
                let resolution = resolve(&entry);
                resolved.push(ResolvedEntry { entry, resolution });
                let done = resolved.len();
                progress(Progress { done, total });
            }
            ticket.answer();
            resolved
        })
    }

    fn editions(&self, oracle_id: String) -> Search<Editions> {
        self.reply(move || editions(&oracle_id))
    }

    /// Só conta o pedido, em `busca-fichas`.
    fn fetch_missing(&self, _: Box<dyn Fn(Progress)>) -> Search<MissingCards> {
        add_one("busca-fichas");
        self.reply(MissingCards::default)
    }
}
