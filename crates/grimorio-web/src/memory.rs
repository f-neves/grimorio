//! Banco de mentira, na memória da página. Só existe na montagem de
//! desenvolvimento, até o banco de verdade entrar.
//!
//! Lê o que simular do `sessionStorage`, a cada chamada:
//!
//! - `banco-falha`: nome da próxima chamada que falha, uma vez só (`list`, `update`);
//! - `banco-erro`: com qual erro, `NotFound`, `InUse`, `Interrupted`, `Unsupported`,
//!   `NoSpace` ou `ArrivalLost`. Sem ele, `Failed`;
//! - `banco-entrou`: com `Interrupted`, a chamada que falha grava antes;
//! - `banco-espera`: demora de cada resposta, em milissegundos;
//! - `banco-preso`: nome da próxima chamada que nunca responde, uma vez só;
//! - `banco-decks`: quantos decks existem ao abrir a página;
//! - `banco-estado`: `abrindo`, `outra-aba`, `mais-novo`, `pagina-velha`, `falhou` ou, sem nada, aberto.
//!   Lido ao abrir a página, a cada `retry` e a cada evento `banco` da janela;
//! - `banco-outra`: com `solta`, a outra aba entrega o banco quando se pede;
//! - `banco-cartas`: quantas linhas tem o primeiro deck;
//! - `busca-*`: o que simular na busca de cartas, em `memory/search.rs`;
//! - `leitor-*`: o leitor de cartas, em `memory/scan.rs`;
//! - `backup-*`: o que simular na importação do backup, em `memory/backup.rs`;
//! - `banco-antes`: `nome:cópias`, que outra janela soma ao principal antes do próximo pedido de mudar
//!   ou somar cartas, uma vez só;
//! - `banco-verso`: quantas cópias o primeiro deck tem de uma carta com terreno só no verso;
//! - `banco-gemeas`: o primeiro deck tem 2 Shock no principal, 2 no side e 2 proxies no side.

mod backup;
mod cards;
mod collection;
mod scan;
mod search;

use std::{
    cell::{Cell, RefCell},
    future::{pending, poll_fn},
    rc::Rc,
    task::Poll,
    time::Duration,
};

use grimorio_core::{
    backup::BackupStore,
    card_meta::Color,
    csv::CardFinish,
    deck_import::CardZone,
    deck_limit::{CopyRule, fit_list, places_of_left_out},
    decks::{
        CardsWritten, Deck, DeckCard, DeckCardId, DeckChange, DeckId, DeckStore, DeckSummary,
        DeckWritten, NewDeckCard, NewLine, Printing, PrintingChange, add_lines, edit_lines,
        group_cards, over_limit,
    },
    search::CardSearch,
    storage::{Reply, StoreAccess, StoreError, StoreStatus, TakeOver},
    tags::TagEdit,
};
use grimorio_ui::{Advice, CollectionStores, LoadCards, Stores};
use leptos::{
    ev::Custom,
    prelude::{set_timeout, window, window_event_listener},
    wasm_bindgen::JsCast,
    web_sys::{
        Event,
        js_sys::{Object, Reflect},
    },
};

const KRENKO: &str = "824b2d73-2151-4e5e-9f05-8f63e2bdcaa9";
const ATRAXA: &str = "d0d33d52-3d28-4635-b985-51e126289259";
const BOLT: &str = "7673784e-db4b-43a1-8d55-1bb9fc1e284f";
const TALRAND: &str = "1be3ed47-072e-481a-b3d9-dc232ac4b24f";
const MEREN: &str = "508b1442-bf2c-4ad6-9bcf-bd894e081ab6";
const OMNATH: &str = "4e4fb50c-a81f-44d3-93c5-fa9a0b37f617";

/// Nome, formato, virtual, capa, comandante, cartas e cores.
type Sample = (
    &'static str,
    &'static str,
    bool,
    &'static str,
    &'static str,
    u64,
    &'static str,
);

const SAMPLES: [Sample; 8] = [
    (
        "Goblins do Krenko",
        "Commander",
        false,
        "",
        KRENKO,
        100,
        "R",
    ),
    (
        "Atraxa Superamigos",
        "Commander",
        false,
        "",
        ATRAXA,
        100,
        "WUBG",
    ),
    ("Burn", "Modern", false, BOLT, "", 75, "RW"),
    ("Talrand", "Commander", true, "", TALRAND, 98, "U"),
    (
        "Cemitério da Meren, com um nome comprido que não cabe",
        "Oathbreaker",
        false,
        "",
        MEREN,
        60,
        "BG",
    ),
    ("Omnath", "Commander", false, "", OMNATH, 1, "WURG"),
    ("Sem capa", "", false, "", "", 0, ""),
    (
        "Capa que não existe",
        "Pauper",
        false,
        "00000000-0000-0000-0000-000000000000",
        "",
        60,
        "UB",
    ),
];

type Decks = Rc<RefCell<Vec<Deck>>>;

#[derive(Clone)]
struct MemoryStore {
    access: Rc<MemoryAccess>,
    decks: Decks,
    created: Rc<Cell<usize>>,
}

type Watcher = Box<dyn Fn(StoreStatus)>;

/// O estado de mentira do banco.
struct MemoryAccess {
    status: RefCell<StoreStatus>,
    watcher: RefCell<Option<Watcher>>,
}

impl MemoryAccess {
    fn planned() -> StoreStatus {
        match read("banco-estado").as_deref() {
            Some("abrindo") => StoreStatus::Opening,
            Some("outra-aba") => StoreStatus::InOtherTab(TakeOver::NotAsked),
            Some("mais-novo") => StoreStatus::Failed(StoreError::NewerSchema {
                found: 2,
                supported: 1,
            }),
            Some("pagina-velha") => StoreStatus::Failed(StoreError::OutdatedPage),
            Some("falhou") => StoreStatus::Failed(StoreError::Failed("pedido".to_owned())),
            _ => StoreStatus::Ready,
        }
    }

    fn set(&self, status: StoreStatus) {
        if *self.status.borrow() == status {
            return;
        }
        self.status.replace(status.clone());
        if let Some(watcher) = &*self.watcher.borrow() {
            watcher(status);
        }
    }

    /// Espera o banco abrir. Sem ele aberto, dá o erro que a chamada recebe.
    async fn opened(&self) -> Result<(), StoreError> {
        loop {
            let status = self.status.borrow().clone();
            match status {
                StoreStatus::Opening => wait(20).await,
                StoreStatus::Ready => return Ok(()),
                StoreStatus::InOtherTab(_) => return Err(StoreError::InUse),
                StoreStatus::Failed(error) => return Err(error),
            }
        }
    }
}

/// A metade que a tela acompanha.
struct Access(Rc<MemoryAccess>);

impl StoreAccess for Access {
    fn status(&self) -> StoreStatus {
        self.0.status.borrow().clone()
    }

    fn watch(&self, changed: Box<dyn Fn(StoreStatus)>) {
        self.0.watcher.replace(Some(changed));
    }

    fn take_over(&self) {
        self.0.set(StoreStatus::InOtherTab(TakeOver::Asked));
        let access = self.0.clone();
        let answer = move || {
            access.set(if read("banco-outra").as_deref() == Some("solta") {
                StoreStatus::Ready
            } else {
                StoreStatus::InOtherTab(TakeOver::NoAnswer)
            });
        };
        set_timeout(answer, Duration::from_secs(1));
    }

    fn retry(&self) {
        self.0.set(StoreStatus::Opening);
        let access = self.0.clone();
        set_timeout(
            move || access.set(MemoryAccess::planned()),
            Duration::from_millis(300),
        );
    }
}

/// O banco com os decks de exemplo.
pub(crate) fn stores(advice: Advice) -> Stores {
    let access = Rc::new(MemoryAccess {
        status: RefCell::new(MemoryAccess::planned()),
        watcher: RefCell::default(),
    });
    let changed = access.clone();
    // Vale até a página fechar.
    let _ = window_event_listener(Custom::<Event>::new("banco"), move |_| {
        changed.set(MemoryAccess::planned());
    });
    let count = read("banco-decks").and_then(|count| count.parse().ok());
    let decks = (0..count.unwrap_or(SAMPLES.len())).map(sample).collect();
    let decks = MemoryStore {
        access: access.clone(),
        decks: Rc::new(RefCell::new(decks)),
        created: Rc::default(),
    };
    let backups: Rc<dyn BackupStore> = Rc::new(backup::MemoryBackup::new(decks.clone()));
    let cards = access.clone();
    let searches: LoadCards = Rc::new(move || {
        let cards: Rc<dyn CardSearch> = Rc::new(search::MemorySearch::new(cards.clone()));
        Box::pin(async move { Some(cards) })
    });
    Stores {
        decks: Rc::new(decks),
        collection: {
            let store = CollectionStores {
                cards: Rc::new(collection::MemoryCollection::new(access.clone())),
                tags: Rc::new(collection::tags),
            };
            Rc::new(move || {
                let store = store.clone();
                Box::pin(async move { Some(store) })
            })
        },
        backups: Rc::new(move || {
            let backups = backups.clone();
            Box::pin(async move { Some(backups) })
        }),
        scan: {
            let stores = scan::stores(access.clone(), Rc::clone(&searches));
            Some(Rc::new(move || {
                let stores = stores.clone();
                Box::pin(async move { Some(stores) })
            }))
        },
        cards: searches,
        access: Rc::new(Access(access)),
        // Nem há arquivo a importar: a coleção daqui já vem pronta.
        imports: Rc::new(|| Box::pin(async { None })),
        // Aqui nada se baixa.
        save: Rc::new(|_, _, _| Box::pin(async { Ok(true) })),
        advice,
    }
}

fn sample(index: usize) -> Deck {
    let (name, format, is_virtual, cover, commander, card_count, colors) =
        SAMPLES[index % SAMPLES.len()];
    let some = |text: &str| Some(text.to_owned()).filter(|text| !text.is_empty());
    let id = DeckId(format!("exemplo-{index}"));
    let mut cards = if card_count == 0 {
        Vec::new()
    } else {
        sample_cards(&id, commander, index)
    };
    if card_count == 1 {
        cards.retain(|card| card.name == "Sol Ring");
    }
    // As cartas que faltam para a contagem são terrenos básicos.
    let copies: u64 = cards.iter().map(|card| u64::from(card.quantity)).sum();
    if let Some(card) = cards.iter_mut().find(|card| card.name == "Mountain") {
        let missing = card_count.saturating_sub(copies);
        card.quantity += u32::try_from(missing).unwrap_or_default();
    }
    let round = index / SAMPLES.len();
    Deck {
        summary: DeckSummary {
            id,
            name: if round == 0 {
                name.to_owned()
            } else {
                format!("{name} {}", round + 1)
            },
            format: some(format),
            is_virtual,
            cover: some(cover),
            commander: some(commander),
            card_count: count(&cards),
            colors: colors.chars().filter_map(Color::from_letter).collect(),
        },
        cards,
    }
}

fn count(cards: &[DeckCard]) -> u64 {
    cards.iter().map(|card| u64::from(card.quantity)).sum()
}

/// O que `banco-verso` pede.
fn hide_a_land(cards: &mut [DeckCard]) {
    let count = read("banco-verso").and_then(|count| count.parse().ok());
    let mut cards = cards.iter_mut();
    let card = cards.find(|card| card.name == "Solemn Simulacrum");
    if let (Some(count), Some(card)) = (count, card)
        && let Some(printing) = &mut card.printing
    {
        "Sorcery // Land".clone_into(&mut printing.type_line);
        "modal_dfc".clone_into(&mut printing.layout);
        card.quantity = count;
    }
}

/// As cartas do primeiro deck passam por todos os casos. Os outros têm poucas.
fn sample_cards(deck: &DeckId, commander: &str, index: usize) -> Vec<DeckCard> {
    let card = |at: usize, printing: Printing| DeckCard {
        id: DeckCardId(format!("{}-carta-{at}", deck.0)),
        deck_id: deck.clone(),
        zone: if printing.id == commander {
            CardZone::Commander
        } else {
            CardZone::Main
        },
        name: printing.name.clone(),
        quantity: 1,
        finish: CardFinish::Nonfoil,
        proxy: false,
        oracle_id: Some(printing.oracle_id.clone()),
        printing_id: Some(printing.id.clone()),
        printing: Some(printing),
        added_at: i64::try_from(at).unwrap_or_default(),
        tags: Vec::new(),
    };
    let lines = read("banco-cartas").and_then(|lines| lines.parse().ok());
    let mut cards: Vec<DeckCard> = match lines {
        Some(lines) if index == 0 => {
            let printings = cards::printings();
            let printings = printings.iter().cycle().take(lines).enumerate();
            let numbered = printings.map(|(at, printing)| {
                let mut printing = printing.clone();
                let round = at / 25;
                if round > 0 {
                    printing.oracle_id = format!("{}-{round}", printing.oracle_id);
                    printing.name = format!("{} {round}", printing.name);
                }
                card(at, printing)
            });
            return numbered.collect();
        }
        _ => {
            let printings = cards::printings().into_iter().enumerate();
            let wanted = |printing: &Printing| {
                index == 0
                    || printing.id == commander
                    || matches!(&*printing.name, "Lightning Bolt" | "Mountain" | "Sol Ring")
            };
            let printings = printings.filter(|(_, printing)| {
                wanted(printing) && (printing.id != KRENKO || commander == KRENKO)
            });
            printings.map(|(at, printing)| card(at, printing)).collect()
        }
    };
    for card in &mut cards {
        match &*card.name {
            "Lightning Bolt" => card.quantity = 4,
            _ if index > 0 => {}
            "Dragon's Approach" => card.quantity = 9,
            "Sol Ring" => card.finish = CardFinish::Foil,
            "Lightning Greaves" => card.finish = CardFinish::Etched,
            "Emrakul, the Aeons Torn" => card.proxy = true,
            "Lurrus of the Dream-Den" => card.zone = CardZone::Companion,
            "Shock" | "Boros Charm" => card.zone = CardZone::Side,
            "Rite of Passage" => card.zone = CardZone::Maybe,
            // Chegou por sincronização antes dos dados da impressão.
            "Mind Stone" => card.printing = None,
            _ => {}
        }
    }
    if index == 0 {
        hide_a_land(&mut cards);
    }
    if index == 0 && read("banco-gemeas").is_some() {
        let twin = |zone, proxy, card: &DeckCard| DeckCard {
            id: DeckCardId(format!("{}-gemea-{proxy}", deck.0)),
            zone,
            proxy,
            quantity: 2,
            ..card.clone()
        };
        if let Some(shock) = cards.iter_mut().find(|card| card.name == "Shock") {
            shock.quantity = 2;
            let twins = [(CardZone::Main, false), (CardZone::Side, true)];
            let twins = twins.map(|(zone, proxy)| twin(zone, proxy, shock));
            cards.extend(twins);
        }
    }
    if index == 0 {
        cards.push(DeckCard {
            id: DeckCardId(format!("{}-pendente", deck.0)),
            deck_id: deck.clone(),
            zone: CardZone::Main,
            name: "Goblin que ninguém achou".to_owned(),
            quantity: 2,
            finish: CardFinish::Nonfoil,
            proxy: false,
            oracle_id: None,
            printing_id: None,
            printing: None,
            added_at: 99,
            tags: Vec::new(),
        });
    }
    cards
}

/// Muda as cartas citadas, com a conta do banco de verdade. A que `change` deixa com zero sai do deck.
fn edit(
    decks: &mut [Deck],
    ids: &[DeckCardId],
    is_ruled: bool,
    change: impl Fn(&mut DeckCard),
) -> Result<CardsWritten, StoreError> {
    let Some(first) = ids.first() else {
        return Ok(CardsWritten::default());
    };
    let mut open = decks.iter_mut();
    let deck = open
        .find(|deck| deck.cards.iter().any(|card| card.id == *first))
        .ok_or(StoreError::NotFound)?;
    let is_there = |cards: &[DeckCard], id: &DeckCardId| cards.iter().any(|card| card.id == *id);
    if !ids.iter().all(|id| is_there(&deck.cards, id)) {
        return Err(StoreError::NotFound);
    }
    let before = deck.cards.clone();
    let format = deck.summary.format.as_deref();
    let rule = if is_ruled {
        CopyRule::Format(format)
    } else {
        CopyRule::Ignored
    };
    let mut parts = 0;
    let new_id = || {
        parts += 1;
        DeckCardId(format!("{}-{parts}-{}", first.0, count(&before)))
    };
    let asked = before.iter().filter(|card| ids.contains(&card.id));
    let asked = asked.map(|card| {
        let mut card = card.clone();
        change(&mut card);
        card
    });
    let asked: Vec<_> = asked.collect();
    let left_out = edit_lines(rule, &mut deck.cards, ids, change, new_id);
    let current = places_of_left_out(&deck.cards, &asked, &left_out);
    deck.summary.card_count = count(&deck.cards);
    let is_changed = |card: &DeckCard| !before.contains(card);
    let removed = before.iter().map(|card| &card.id);
    let removed = removed.filter(|id| !is_there(&deck.cards, id));
    Ok(CardsWritten {
        over_limit: over_limit(deck.summary.format.as_deref(), &deck.cards, is_changed),
        changed: with_current(&deck.cards, &current, is_changed),
        removed: removed.cloned().collect(),
        decks: vec![deck.summary.clone()],
        left_out,
    })
}

/// As linhas que mudaram e, depois delas, as atuais da carta que não coube, nestes lugares.
fn with_current(
    cards: &[DeckCard],
    current: &[usize],
    is_changed: impl Fn(&DeckCard) -> bool,
) -> Vec<DeckCard> {
    let changed = cards.iter().filter(|card| is_changed(card));
    let current = current.iter().map(|at| &cards[*at]);
    let current = current.filter(|card| !is_changed(card));
    changed.chain(current).cloned().collect()
}

fn storage() -> Option<Object> {
    let storage = Reflect::get(&window(), &"sessionStorage".into()).ok()?;
    storage.dyn_into().ok()
}

/// O número em `key` ainda não é zero? Se não, desce um.
fn count_down(key: &str) -> bool {
    let left = read(key).and_then(|left| left.parse::<u32>().ok());
    let Some(left) = left.and_then(|left| left.checked_sub(1)) else {
        return false;
    };
    if let Some(storage) = storage() {
        let _ = Reflect::set(&storage, &key.into(), &left.to_string().into());
    }
    true
}

fn read(key: &str) -> Option<String> {
    Reflect::get(&storage()?.into(), &key.into())
        .ok()?
        .as_string()
}

/// Passa `ms` milissegundos sem segurar a página.
async fn wait(ms: u64) {
    let done = Rc::new(Cell::new(false));
    let mut started = false;
    poll_fn(move |context| {
        if done.get() {
            return Poll::Ready(());
        }
        if !started {
            started = true;
            let (done, waker) = (done.clone(), context.waker().clone());
            let finish = move || {
                done.set(true);
                waker.wake();
            };
            set_timeout(finish, Duration::from_millis(ms));
        }
        Poll::Pending
    })
    .await;
}

/// O que está pedido em `key` é para esta chamada? Vale uma vez.
fn take(key: &str, call: &str) -> bool {
    let is_this = read(key).is_some_and(|planned| planned == call);
    if is_this && let Some(storage) = storage() {
        let _ = Reflect::delete_property(&storage, &key.into());
    }
    is_this
}

/// O erro pedido para esta chamada, se houver.
fn planned_failure(call: &str) -> Option<StoreError> {
    if !take("banco-falha", call) {
        return None;
    }
    Some(match read("banco-erro").as_deref() {
        Some("NotFound") => StoreError::NotFound,
        Some("InUse") => StoreError::InUse,
        Some("Interrupted") => StoreError::Interrupted,
        Some("Unsupported") => StoreError::Unsupported,
        Some("NoSpace") => StoreError::NoSpace,
        Some("ArrivalLost") => StoreError::ArrivalLost,
        _ => StoreError::Failed("falha pedida".to_owned()),
    })
}

fn find<'a>(decks: &'a mut [Deck], id: &DeckId) -> Result<&'a mut Deck, StoreError> {
    let mut decks = decks.iter_mut();
    decks
        .find(|deck| deck.summary.id == *id)
        .ok_or(StoreError::NotFound)
}

/// Os pedidos que mexem nas cartas de um deck.
const CARDS_CALLS: [&str; 5] = [
    "add_card",
    "add_cards",
    "replace_cards",
    "set_quantity",
    "move_cards",
];

/// O que `banco-antes` pede.
fn add_elsewhere(decks: &mut [Deck]) {
    let Some(asked) = read("banco-antes") else {
        return;
    };
    if let Some(storage) = storage() {
        let _ = Reflect::delete_property(&storage, &"banco-antes".into());
    }
    let (name, more) = asked.split_once(':').unwrap_or((&asked, "1"));
    let more: u32 = more.parse().unwrap_or(1);
    let cards = decks.iter_mut().flat_map(|deck| &mut deck.cards);
    for card in cards.filter(|card| card.name == name && card.zone == CardZone::Main) {
        card.quantity += more;
    }
}

impl MemoryStore {
    fn reply<T: 'static>(
        &self,
        call: &'static str,
        run: impl FnOnce(&mut Vec<Deck>) -> Result<T, StoreError> + 'static,
    ) -> Reply<T> {
        let (access, decks) = (self.access.clone(), self.decks.clone());
        Box::pin(async move {
            access.opened().await?;
            let ms = read("banco-espera").and_then(|ms| ms.parse().ok());
            wait(ms.unwrap_or(0)).await;
            if take("banco-preso", call) {
                pending::<()>().await;
            }
            if CARDS_CALLS.contains(&call) {
                add_elsewhere(&mut decks.borrow_mut());
            }
            match planned_failure(call) {
                // O banco cai depois de gravar.
                Some(StoreError::Interrupted) if take("banco-entrou", call) => {
                    let _ = run(&mut decks.borrow_mut());
                    Err(StoreError::Interrupted)
                }
                Some(error) => Err(error),
                None => run(&mut decks.borrow_mut()),
            }
        })
    }

    fn add(&self, call: &'static str, deck: DeckId, new: Vec<NewDeckCard>) -> Reply<CardsWritten> {
        let first = self.created.get();
        self.created.set(first + new.len());
        self.reply(call, move |decks| {
            let Deck { summary, cards } = find(decks, &deck)?;
            // Tudo ou nada, como no banco.
            let refused = |at: usize, reason: &str| {
                let (number, name) = (at + 1, &new[at].name);
                StoreError::Invalid(format!("carta {number} da lista ({name}): {reason}").into())
            };
            for (at, card) in new.iter().enumerate() {
                if card.name.trim().is_empty() {
                    return Err(refused(at, "carta sem nome"));
                }
                if card.quantity == 0 {
                    return Err(refused(at, "carta com quantidade zero"));
                }
            }
            let entries = (first..).zip(&new).map(|(number, new)| {
                let line = NewLine {
                    id: DeckCardId(format!("posta-{number}")),
                    deck_id: deck.clone(),
                    added_at: 100 + i64::try_from(number).unwrap_or_default(),
                };
                (new, line)
            });
            let rule = CopyRule::Format(summary.format.as_deref());
            let added = add_lines(rule, cards, entries);
            let added = added.map_err(|at| refused(at, "cópias demais"))?;
            let places = added.places.into_iter().flatten();
            let ids: Vec<_> = places.map(|at| cards[at].id.clone()).collect();
            summary.card_count = count(cards);
            let is_new = |card: &DeckCard| ids.contains(&card.id);
            let asked = new.iter().map(|new| {
                new.line(NewLine {
                    id: DeckCardId(String::new()),
                    deck_id: deck.clone(),
                    added_at: 0,
                })
            });
            let asked: Vec<_> = asked.collect();
            let current = places_of_left_out(cards, &asked, &added.left_out);
            Ok(CardsWritten {
                over_limit: over_limit(summary.format.as_deref(), cards, is_new),
                changed: with_current(cards, &current, is_new),
                decks: vec![summary.clone()],
                left_out: added.left_out,
                ..CardsWritten::default()
            })
        })
    }

    /// Dependem da busca de cartas.
    fn missing(&self, call: &'static str) -> Reply<CardsWritten> {
        self.reply(call, |_| {
            Err(StoreError::Failed("ainda não existe na memória".to_owned()))
        })
    }
}

impl DeckStore for MemoryStore {
    /// As cartas de exemplo têm ficha. As do backup, não. Conta a pergunta, em `pergunta-fichas`.
    fn lacks_card_data(&self) -> Reply<bool> {
        search::add_one("pergunta-fichas");
        self.reply("lacks_card_data", |decks| {
            Ok(decks
                .iter()
                .any(|deck| deck.summary.id.0.starts_with("trazido")))
        })
    }

    fn list(&self) -> Reply<Vec<DeckSummary>> {
        self.reply("list", |decks| {
            Ok(decks.iter().map(|deck| deck.summary.clone()).collect())
        })
    }

    fn read(&self, deck: DeckId) -> Reply<Deck> {
        self.reply("read", move |decks| find(decks, &deck).cloned())
    }

    fn create(&self, name: String, format: Option<String>) -> Reply<DeckSummary> {
        let number = self.created.get();
        self.created.set(number + 1);
        self.reply("create", move |decks| {
            let summary = DeckSummary {
                id: DeckId(format!("novo-{number}")),
                name,
                format,
                is_virtual: false,
                cover: None,
                commander: None,
                card_count: 0,
                colors: Vec::new(),
            };
            let deck = Deck {
                summary: summary.clone(),
                cards: Vec::new(),
            };
            decks.insert(0, deck);
            Ok(summary)
        })
    }

    fn update(&self, deck: DeckId, change: DeckChange) -> Reply<DeckWritten> {
        self.reply("update", move |decks| {
            let Deck { summary, cards } = find(decks, &deck)?;
            let mut over = Vec::new();
            match change {
                DeckChange::Name(name) => summary.name = name,
                DeckChange::Format(format) => {
                    over = over_limit(format.as_deref(), cards, |_| true);
                    summary.format = format;
                }
                DeckChange::Cover(cover) => summary.cover = cover,
                DeckChange::Virtual(is_virtual) => summary.is_virtual = is_virtual,
            }
            Ok(DeckWritten {
                deck: summary.clone(),
                over_limit: over,
            })
        })
    }

    fn reorder(&self, order: Vec<DeckId>) -> Reply<()> {
        self.reply("reorder", move |decks| {
            for id in &order {
                find(decks, id)?;
            }
            let place = |deck: &Deck| order.iter().position(|id| *id == deck.summary.id);
            decks.sort_by_key(|deck| place(deck).unwrap_or(usize::MAX));
            Ok(())
        })
    }

    fn delete(&self, deck: DeckId) -> Reply<()> {
        self.reply("delete", move |decks| {
            find(decks, &deck)?;
            decks.retain(|other| other.summary.id != deck);
            Ok(())
        })
    }

    fn add_card(&self, deck: DeckId, new: NewDeckCard) -> Reply<CardsWritten> {
        self.add("add_card", deck, vec![new])
    }

    fn add_cards(&self, deck: DeckId, cards: Vec<NewDeckCard>) -> Reply<CardsWritten> {
        self.add("add_cards", deck, cards)
    }

    fn set_quantity(&self, card: DeckCardId, quantity: u32) -> Reply<CardsWritten> {
        self.reply("set_quantity", move |decks| {
            edit(decks, &[card], true, |card| card.quantity = quantity)
        })
    }

    fn remove_cards(&self, cards: Vec<DeckCardId>) -> Reply<CardsWritten> {
        self.reply("remove_cards", move |decks| {
            edit(decks, &cards, false, |card| card.quantity = 0)
        })
    }

    fn clear(&self, deck: DeckId) -> Reply<CardsWritten> {
        self.reply("clear", move |decks| {
            let cards = &find(decks, &deck)?.cards;
            let ids: Vec<_> = cards.iter().map(|card| card.id.clone()).collect();
            edit(decks, &ids, false, |card| card.quantity = 0)
        })
    }

    fn move_cards(&self, cards: Vec<DeckCardId>, zone: CardZone) -> Reply<CardsWritten> {
        self.reply("move_cards", move |decks| {
            edit(decks, &cards, true, |card| card.zone = zone)
        })
    }

    fn set_proxy(&self, cards: Vec<DeckCardId>, proxy: bool) -> Reply<CardsWritten> {
        self.reply("set_proxy", move |decks| {
            edit(decks, &cards, false, |card| card.proxy = proxy)
        })
    }

    fn tag_cards(&self, cards: Vec<DeckCardId>, wanted: TagEdit) -> Reply<CardsWritten> {
        self.reply("tag_cards", move |decks| {
            edit(decks, &cards, false, |card| {
                card.tags.retain(|tag| !wanted.take.contains(tag));
                for tag in &wanted.put {
                    if !card.tags.contains(tag) {
                        card.tags.push(tag.clone());
                    }
                }
            })
        })
    }

    fn set_printings(&self, _: Vec<PrintingChange>) -> Reply<CardsWritten> {
        self.missing("set_printings")
    }

    /// Fica tudo na primeira linha da carta naquela zona. O de verdade reparte pelas que
    /// já existem.
    fn replace_cards(&self, deck: DeckId, new: Vec<NewDeckCard>) -> Reply<CardsWritten> {
        let first = self.created.get();
        self.created.set(first + new.len());
        self.reply("replace_cards", move |decks| {
            let Deck { summary, cards } = find(decks, &deck)?;
            let before = cards.clone();
            let line = |number: usize| NewLine {
                id: DeckCardId(format!("posta-{number}")),
                deck_id: deck.clone(),
                added_at: 100 + i64::try_from(number).unwrap_or_default(),
            };
            let asked: Vec<_> = (first..)
                .zip(&new)
                .map(|(at, new)| new.line(line(at)))
                .collect();
            let keys: Vec<_> = asked.iter().chain(&before).map(DeckCard::key).collect();
            let rule = CopyRule::Format(summary.format.as_deref());
            let (quantities, left_out) = fit_list(rule, &asked, &before, &group_cards(&keys));
            let mut done = Vec::new();
            for ((number, mut new), quantity) in (first..).zip(new).zip(quantities) {
                if quantity == 0 {
                    continue;
                }
                new.quantity = quantity;
                let same = |card: &DeckCard| card.zone == new.zone && card.name == new.name;
                let key = (new.zone, new.name.clone());
                if !done.contains(&key) {
                    done.push(key);
                    cards
                        .iter_mut()
                        .filter(|card| same(card))
                        .for_each(|card| card.quantity = 0);
                }
                if let Some(card) = cards.iter_mut().find(|card| same(card)) {
                    card.quantity = card.quantity.saturating_add(new.quantity);
                    continue;
                }
                let _ = add_lines(CopyRule::Ignored, cards, [(&new, line(number))]);
            }
            cards.retain(|card| card.quantity > 0);
            summary.card_count = count(cards);
            let is_there = |card: &DeckCard| cards.iter().any(|other| other.id == card.id);
            let removed = before.iter().filter(|card| !is_there(card));
            let removed = removed.map(|card| card.id.clone()).collect();
            let is_changed = |card: &DeckCard| !before.contains(card);
            let current = places_of_left_out(cards, &asked, &left_out);
            Ok(CardsWritten {
                over_limit: over_limit(summary.format.as_deref(), cards, is_changed),
                changed: with_current(cards, &current, is_changed),
                removed,
                decks: vec![summary.clone()],
                left_out,
            })
        })
    }
}
