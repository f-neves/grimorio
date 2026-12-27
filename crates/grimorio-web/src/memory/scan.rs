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
//! - `banco-*`, como as outras telas: a gravação se chama `keep`.
//!
//! E escreve nele `leitor-pedidos`, os nomes do que a tela pediu ao leitor, e `leva-gravada`, as
//! cópias de cada carta. Nada disto toca na coleção.

use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    future::{pending, ready},
    rc::Rc,
};

use grimorio_core::{
    scan::Limits,
    storage::{Reply, StoreError},
};
use grimorio_ui::{
    Area, BatchCard, BatchKeeper, CardReader, ReaderEvent, ReaderStatus, ScanStores, StatusReply,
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

    fn listen(&self, heard: Box<dyn Fn(ReaderEvent)>) {
        *self.hearer.borrow_mut() = Some(Rc::from(heard));
    }
}

struct MemoryKeeper(Rc<MemoryAccess>);

impl BatchKeeper for MemoryKeeper {
    fn keep(&self, card: BatchCard) -> Reply<()> {
        let access = self.0.clone();
        Box::pin(async move {
            access.opened().await?;
            let ms = read("banco-espera").and_then(|ms| ms.parse().ok());
            wait(ms.unwrap_or(0)).await;
            if take("banco-preso", "keep") {
                pending::<()>().await;
            }
            match planned_failure("keep") {
                // O banco cai depois de gravar.
                Some(StoreError::Interrupted) if take("banco-entrou", "keep") => {
                    keep(&card);
                    Err(StoreError::Interrupted)
                }
                Some(error) => Err(error),
                None => {
                    keep(&card);
                    Ok(())
                }
            }
        })
    }
}

fn keep(card: &BatchCard) {
    let kept = read(KEPT).and_then(|kept| from_str(&kept).ok());
    let mut kept: BTreeMap<String, u32> = kept.unwrap_or_default();
    kept.insert(format!("{} {}", card.no, card.print.name), card.copies);
    write(KEPT, &to_string(&kept).unwrap_or_default());
}
