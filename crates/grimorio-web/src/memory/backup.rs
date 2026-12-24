//! O backup de mentira: recebe os pedaços, confere o lugar e o tamanho, e responde como
//! mandar o `sessionStorage`:
//!
//! - `backup-tem`: `decks`, `colecao` ou `vazio`. Sem ela, os dois;
//! - `backup-aqui`: `igual`, `parte`, `apagado`, `renomeado` ou `sem-registro`: o banco pergunta antes de
//!   gravar. Sem ela, grava direto;
//! - `backup-recusa`: `read` responde com esta frase;
//! - `backup-nao-responde`: não se sabe se a tentativa entrou;
//! - `backup-pedidos`: ela conta aqui as chamadas, na ordem.
//!
//! As falhas, a demora e a chamada presa são as do banco: `banco-falha` com `append`, por
//! exemplo. Com `banco-entrou`, `finish` grava e perde a resposta.

use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

use grimorio_core::{
    backup::{
        ATTEMPT_TAKEN, BackupAnswer, BackupEntered, BackupQuestion, BackupStore, SameContent,
    },
    collection::ImportId,
    decks::DeckId,
    import::{
        ImportChoice, ImportConfirmation, ImportDone, ImportNotices, ImportOverlap, ImportPlace,
        ImportSummary, ImportTotals, ImportedDeck, LeftOut, LeftOutReason, LostEdition, Sample,
    },
    storage::{Reply, StoreError},
};
use leptos::web_sys::js_sys::Reflect;

use super::{MemoryStore, read, sample, storage};

/// 20 de dezembro de 2026, ao meio-dia.
const BEFORE: i64 = 1_797_768_000_000;
const NOW: i64 = BEFORE + 86_400_000;

#[derive(Default)]
struct Arriving {
    size: u32,
    got: u32,
    last: Option<i64>,
    /// As tentativas que entraram, com o tamanho do arquivo e a escolha.
    entered: BTreeMap<String, (BackupEntered, u32, ImportChoice)>,
}

pub(super) struct MemoryBackup {
    store: MemoryStore,
    arriving: Rc<RefCell<Arriving>>,
}

impl MemoryBackup {
    pub(super) fn new(store: MemoryStore) -> Self {
        let last = read("backup-aqui").map(|_| BEFORE);
        Self {
            store,
            arriving: Rc::new(RefCell::new(Arriving {
                last,
                ..Arriving::default()
            })),
        }
    }
}

fn note(call: &str) {
    let calls = read("backup-pedidos").unwrap_or_default();
    if let Some(storage) = storage() {
        let calls = format!("{calls} {call}");
        let _ = Reflect::set(&storage, &"backup-pedidos".into(), &calls.trim().into());
    }
}

fn refused(reason: &'static str) -> StoreError {
    StoreError::Invalid(reason.into())
}

fn totals() -> ImportTotals {
    let has = read("backup-tem");
    let has = has.as_deref();
    let mut totals = ImportTotals::default();
    if !matches!(has, Some("colecao" | "vazio")) {
        totals.decks = 12;
        totals.deck_copies = 1_140;
    }
    if !matches!(has, Some("decks" | "vazio")) {
        totals.collection_lines = 2_150;
        totals.collection_copies = 3_400;
    }
    totals
}

fn question() -> Option<BackupQuestion> {
    let all = ImportOverlap {
        decks: 12,
        collection_lines: 2_150,
        collection_copies: 3_400,
    };
    let part = ImportOverlap {
        decks: 1,
        collection_lines: 40,
        collection_copies: 62,
    };
    let none = ImportOverlap::default();
    let same = |entered| {
        Some(SameContent {
            at: BEFORE,
            entered,
        })
    };
    let (same_content, came_before, is_here, last) = match &*read("backup-aqui")? {
        "igual" => (
            same(Some(ImportChoice::Everything)),
            Some(all),
            all,
            Some(totals()),
        ),
        "apagado" => (None, Some(all), none, Some(totals())),
        "renomeado" => (
            same(Some(ImportChoice::Decks)),
            Some(all),
            none,
            Some(totals()),
        ),
        "sem-registro" => (same(None), None, all, None),
        _ => (None, Some(none), part, Some(totals())),
    };
    Some(BackupQuestion {
        last_at: Some(BEFORE),
        last,
        new: totals(),
        same_content,
        came_before,
        is_here,
        confirmation: ImportConfirmation::new("arquivo", "banco"),
    })
}

fn summary(choice: ImportChoice, decks: Vec<ImportedDeck>) -> ImportSummary {
    let mut lost_editions = Sample::default();
    for number in 1..=230 {
        lost_editions.push(LostEdition {
            place: ImportPlace::Collection,
            name: format!("Carta sem edição {number}"),
            set_code: "cmb1".to_owned(),
            number: (number % 3 > 0).then(|| number.to_string()),
            quantity: 1,
        });
    }
    let mut left_out = Sample::default();
    left_out.push(LeftOut {
        place: ImportPlace::Deck("Burn".to_owned()),
        name: "Lightning Bolt".to_owned(),
        quantity: Some(0),
        reason: LeftOutReason::BadQuantity,
    });
    left_out.push(LeftOut {
        place: ImportPlace::LostDeck,
        name: String::new(),
        quantity: None,
        reason: LeftOutReason::NoName,
    });
    let has_collection = choice.has_collection();
    ImportSummary {
        decks,
        collection_lines: if has_collection { 2_150 } else { 0 },
        collection_copies: if has_collection { 3_400 } else { 0 },
        new_locations: 3,
        new_tags: 5,
        loose_tags: 2,
        shared: 2,
        left_out,
        lost_editions,
        notices: ImportNotices {
            finish_unknown: 1_140,
            automatic_tags: 87,
            without_edition: 230,
            notes: 1,
            wishlist: 14,
            value_days: 90,
            ..ImportNotices::default()
        },
    }
}

impl BackupStore for MemoryBackup {
    fn begin(&self, bytes: u32) -> Reply<()> {
        note("begin");
        let arriving = self.arriving.clone();
        self.store.reply("begin", move |_| {
            let mut arriving = arriving.borrow_mut();
            (arriving.size, arriving.got) = (bytes, 0);
            Ok(())
        })
    }

    fn append(&self, at: u32, part: String) -> Reply<()> {
        note("append");
        let arriving = self.arriving.clone();
        self.store.reply("append", move |_| {
            let mut arriving = arriving.borrow_mut();
            if arriving.size == 0 {
                return Err(StoreError::ArrivalLost);
            }
            if at != arriving.got {
                return Err(refused("pedaço de backup fora do lugar"));
            }
            let padding = part.bytes().rev().take_while(|byte| *byte == b'=').count();
            let bytes = u32::try_from(part.len() / 4 * 3 - padding).unwrap_or(u32::MAX);
            arriving.got = arriving.got.saturating_add(bytes);
            Ok(())
        })
    }

    fn read(&self) -> Reply<ImportTotals> {
        note("read");
        let arriving = self.arriving.clone();
        self.store.reply("read_backup", move |_| {
            if let Some(reason) = read("backup-recusa") {
                return Err(StoreError::Invalid(reason.into()));
            }
            let arriving = arriving.borrow();
            if arriving.size == 0 {
                return Err(StoreError::ArrivalLost);
            }
            if arriving.got != arriving.size {
                return Err(refused("o arquivo chegou cortado"));
            }
            Ok(totals())
        })
    }

    fn finish(
        &self,
        attempt: ImportId,
        choice: ImportChoice,
        confirmation: Option<ImportConfirmation>,
    ) -> Reply<BackupAnswer> {
        note(if confirmation.is_some() {
            "finish-sim"
        } else {
            "finish"
        });
        let arriving = self.arriving.clone();
        self.store.reply("finish", move |decks| {
            let mut arriving = arriving.borrow_mut();
            if let Some(&(entered, size, before)) = arriving.entered.get(&attempt.0) {
                if arriving.size != 0 && (arriving.size, choice) != (size, before) {
                    return Err(refused(ATTEMPT_TAKEN));
                }
                arriving.size = 0;
                return Ok(BackupAnswer::Already(entered));
            }
            if arriving.size == 0 {
                return Err(StoreError::ArrivalLost);
            }
            if confirmation.is_none()
                && let Some(question) = question()
            {
                return Ok(BackupAnswer::Ask(question));
            }
            let mut entered = Vec::new();
            for at in 0..if choice.has_decks() {
                totals().decks
            } else {
                0
            } {
                let mut deck = sample(usize::try_from(at).unwrap_or_default());
                let before = deck.summary.name.clone();
                deck.summary.id = DeckId(format!("trazido-{}-{at}", decks.len()));
                let is_taken = decks.iter().any(|other| other.summary.name == before);
                if is_taken {
                    deck.summary.name = format!("{before} (2)");
                }
                entered.push(ImportedDeck {
                    deck: deck.summary.id.clone(),
                    name: deck.summary.name.clone(),
                    renamed_from: is_taken.then_some(before),
                    lines: 60,
                    copies: 95,
                });
                decks.push(deck);
            }
            let size = std::mem::take(&mut arriving.size);
            arriving.last = Some(NOW);
            let summary = summary(choice, entered);
            let entered = BackupEntered {
                at: NOW,
                totals: Some(summary.totals()),
            };
            arriving.entered.insert(attempt.0, (entered, size, choice));
            Ok(BackupAnswer::Done(ImportDone {
                summary,
                done_at: NOW,
            }))
        })
    }

    fn cancel(&self) -> Reply<()> {
        note("cancel");
        let arriving = self.arriving.clone();
        self.store.reply("cancel", move |_| {
            arriving.borrow_mut().size = 0;
            Ok(())
        })
    }

    fn entered(&self, attempt: ImportId) -> Reply<Option<BackupEntered>> {
        note("entered");
        let arriving = self.arriving.clone();
        self.store.reply("entered", move |_| {
            if read("backup-nao-responde").is_some() {
                return Err(StoreError::Failed("falha pedida".to_owned()));
            }
            Ok(arriving
                .borrow()
                .entered
                .get(&attempt.0)
                .map(|found| found.0))
        })
    }

    fn last(&self) -> Reply<Option<i64>> {
        let arriving = self.arriving.clone();
        self.store
            .reply("last", move |_| Ok(arriving.borrow().last))
    }
}
