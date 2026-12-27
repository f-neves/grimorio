//! O leitor e a leva de mentira, para a tela da câmera, que no site só existe aqui. Quem conta o
//! que a câmera viu é o evento `leitor` da janela, com um texto em JSON no `detail`:
//!
//! - `{"leu":1,"nome":"Raposa"}`: a carta 1 tem nome;
//! - `{"leu":1,"decisao":{...}}`: a `Decision` dela;
//! - `{"saiu":1}`: ela saiu da câmera;
//! - `{"parou":"Por quê."}`: o leitor parou sozinho.
//!
//! Lê do `sessionStorage`:
//!
//! - `leitor-estado`: `pergunta`, `negada`, `sem-camera`, `ocupada` ou, sem nada, pronto;
//! - `leitor-edicoes`, uma lista de `Print`: o índice em que se procuram todas as edições, com a
//!   espera de `leitor-espera`, em ms;
//! - `banco-*`, como as outras telas: as chamadas são `open_batch`, `keep`, `close_batch` e, do
//!   índice, `printings`;
//! - `banco-linha`: `mexida` ou `sumiu`, o que o banco acha da linha da coleção ao tirar cópias.
//!
//! E escreve nele `leitor-pedidos`, os nomes do que a tela pediu ao leitor, e `leva-gravada`, a
//! leva inteira, que se relê ao recarregar. Nada disto toca na coleção.

use std::{
    cell::{Cell, RefCell},
    future::{pending, ready},
    rc::Rc,
};

use grimorio_core::{
    scan::{Limits, Print},
    storage::{Reply, StoreError},
};
use grimorio_ui::{
    Area, BatchKeeper, CardReader, Keep, Kept, KeptBatch, KeptCard, ReaderEvent, ReaderStatus,
    ScanStores, StatusReply,
};
use leptos::{ev::Custom, prelude::window_event_listener, web_sys::CustomEvent};
use serde_json::{Value, from_str, from_value, to_string};

use super::{MemoryAccess, Reflect, planned_failure, read, storage, take, wait};

const ASKED: &str = "leitor-pedidos";
const KEPT: &str = "leva-gravada";

pub(super) fn stores(access: Rc<MemoryAccess>) -> ScanStores {
    let reader = MemoryReader::default();
    let hearer = reader.clone();
    // Vale até a página fechar.
    let _ = window_event_listener(Custom::<CustomEvent>::new("leitor"), move |event| {
        let text = event.detail().as_string().unwrap_or_default();
        match parse(&text) {
            Some(event) => hearer.tell(event),
            None => leptos::logging::error!("o leitor de mentira não entendeu: {text}"),
        }
    });
    ScanStores {
        reader: Rc::new(reader),
        keeper: Rc::new(MemoryKeeper(access)),
    }
}

fn parse(text: &str) -> Option<ReaderEvent> {
    let event: Value = from_str(text).ok()?;
    if let Some(why) = event.get("parou") {
        return Some(ReaderEvent::Stopped(why.as_str()?.to_owned()));
    }
    if let Some(reading) = event.get("saiu") {
        let reading = reading.as_u64()?;
        return Some(ReaderEvent::Gone { reading });
    }
    let reading = event.get("leu")?.as_u64()?;
    if let Some(name) = event.get("nome") {
        let name = name.as_str()?.to_owned();
        return Some(ReaderEvent::Name { reading, name });
    }
    let decision = from_value(event.get("decisao")?.clone()).ok()?;
    let decision = Box::new(decision);
    Some(ReaderEvent::Decision { reading, decision })
}

type Hearer = Rc<dyn Fn(ReaderEvent)>;

#[derive(Clone, Default)]
struct MemoryReader {
    hearer: Rc<RefCell<Option<Hearer>>>,
    is_open: Rc<Cell<bool>>,
}

impl MemoryReader {
    /// Conta à tela, se a câmera está aberta.
    fn tell(&self, event: ReaderEvent) {
        let hearer = self.hearer.borrow().clone();
        if let Some(hearer) = hearer.filter(|_| self.is_open.get()) {
            hearer(event);
        }
    }
}

fn note(what: &str) {
    let mut asked = read(ASKED).unwrap_or_default();
    asked.push_str(what);
    asked.push(' ');
    write(ASKED, &asked);
}

fn write(key: &str, text: &str) {
    if let Some(storage) = storage() {
        let _ = Reflect::set(&storage, &key.into(), &text.into());
    }
}

fn status() -> ReaderStatus {
    match read("leitor-estado").as_deref() {
        Some("pergunta") => ReaderStatus::NeedsPermission,
        Some("negada") => ReaderStatus::Denied,
        Some("sem-camera") => ReaderStatus::NoCamera,
        Some("ocupada") => ReaderStatus::Busy,
        _ => ReaderStatus::Ready,
    }
}

impl CardReader for MemoryReader {
    fn status(&self) -> StatusReply {
        note("status");
        Box::pin(ready(status()))
    }

    fn ask_permission(&self) -> StatusReply {
        note("ask_permission");
        Box::pin(ready(status()))
    }

    fn open_settings(&self) {
        note("open_settings");
    }

    fn open(&self, _: Area) -> StatusReply {
        note("open");
        self.is_open.set(true);
        Box::pin(ready(status()))
    }

    fn set_area(&self, _: Area) {
        note("set_area");
    }

    fn start(&self, _: Limits) {
        note("start");
    }

    fn pause(&self) {
        note("pause");
    }

    fn close(&self) {
        note("close");
        self.is_open.set(false);
    }

    fn printings(&self, name: &str) -> Reply<Vec<Print>> {
        let name = name.to_owned();
        Box::pin(async move {
            pause("leitor-espera").await;
            if let Some(error) = planned_failure("printings") {
                return Err(error);
            }
            let prints = read("leitor-edicoes").and_then(|prints| from_str(&prints).ok());
            let mut prints: Vec<Print> = prints.unwrap_or_default();
            prints.retain(|print| print.name == name);
            Ok(prints)
        })
    }

    fn listen(&self, heard: Box<dyn Fn(ReaderEvent)>) {
        *self.hearer.borrow_mut() = Some(Rc::from(heard));
    }
}

struct MemoryKeeper(Rc<MemoryAccess>);

impl MemoryKeeper {
    fn reply<T: 'static>(
        &self,
        call: &'static str,
        run: impl FnOnce() -> Result<T, StoreError> + 'static,
    ) -> Reply<T> {
        let access = self.0.clone();
        Box::pin(async move {
            access.opened().await?;
            pause("banco-espera").await;
            if take("banco-preso", call) {
                pending::<()>().await;
            }
            match planned_failure(call) {
                // O banco cai depois de gravar.
                Some(StoreError::Interrupted) if take("banco-entrou", call) => {
                    run()?;
                    Err(StoreError::Interrupted)
                }
                Some(error) => Err(error),
                None => run(),
            }
        })
    }
}

async fn pause(key: &str) {
    let ms = read(key).and_then(|ms| ms.parse().ok());
    wait(ms.unwrap_or(0)).await;
}

impl BatchKeeper for MemoryKeeper {
    fn open(&self, id: String) -> Reply<KeptBatch> {
        self.reply("open_batch", move || {
            Ok(kept().unwrap_or_else(|| {
                let batch = KeptBatch {
                    id,
                    cards: Vec::new(),
                };
                save(&batch);
                batch
            }))
        })
    }

    fn keep(&self, ask: Keep) -> Reply<Kept> {
        self.reply("keep", move || keep(ask))
    }

    fn close(&self, id: String) -> Reply<()> {
        self.reply("close_batch", move || {
            if kept().is_some_and(|batch| batch.id == id)
                && let Some(storage) = storage()
            {
                let _ = Reflect::delete_property(&storage, &KEPT.into());
            }
            Ok(())
        })
    }
}

fn kept() -> Option<KeptBatch> {
    from_str(&read(KEPT)?).ok()
}

fn save(batch: &KeptBatch) {
    write(KEPT, &to_string(batch).unwrap_or_default());
}

/// As respostas do banco de verdade, na mesma ordem.
fn keep(ask: Keep) -> Result<Kept, StoreError> {
    let mut batch = kept().ok_or(StoreError::NotFound)?;
    if batch.id != ask.batch {
        return Err(StoreError::NotFound);
    }
    let at = batch.cards.binary_search_by_key(&ask.no, |card| card.no);
    let old = at.ok().map(|at| batch.cards[at].clone());
    let rev = old.as_ref().map_or(0, |old| old.rev);
    if let Some(old) = old {
        if old.card == ask.card {
            return Ok(Kept::Done { rev });
        }
        if old.rev != ask.rev {
            return Ok(Kept::Outdated(Box::new(old)));
        }
        if old.card.auto.is_some() && old.card.auto != ask.card.auto {
            leptos::logging::error!("a leva quis mudar o que entrou sozinho");
        }
        if ask.card.copies < old.card.copies && !ask.take_anyway {
            match read("banco-linha").as_deref() {
                Some("mexida") => return Ok(Kept::LineTouched { copies: 5 }),
                Some("sumiu") => return Ok(Kept::LineGone),
                _ => {}
            }
        }
    }
    let rev = rev + 1;
    let card = KeptCard {
        no: ask.no,
        rev,
        card: ask.card,
    };
    match at {
        Ok(at) => batch.cards[at] = card,
        Err(at) => batch.cards.insert(at, card),
    }
    save(&batch);
    Ok(Kept::Done { rev })
}
