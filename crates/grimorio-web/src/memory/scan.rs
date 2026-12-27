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
//! - `banco-*`, como as outras telas: as chamadas são `open_batch`, `set_defaults`, `places`, `keep`, `close_batch` e, do
//!   índice, `printings`;
//! - `local-excluido`: `azul` ou `caixa`, o local que não existe mais;
//! - `banco-linha`: `mexida` ou `sumiu`, o que o banco acha da linha da coleção ao tirar cópias ou
//!   corrigir.
//!
//! E escreve nele, para o roteiro conferir:
//!
//! - `leitor-pedidos`: os nomes do que a tela pediu ao leitor;
//! - `leitor-limites`: o que se pediu a ele no último "Iniciar";
//! - `leva-gravada`: a leva inteira, que se relê ao recarregar;
//! - `levas-terminadas`: as que terminaram, inteiras, na ordem;
//! - `banco-a-caminho`: os números das cartas com um pedido sem resposta;
//! - `banco-terminando`: vazio, se nenhum fim de leva espera resposta;
//! - `banco-abrindo`: vazio, se nenhuma leva aberta espera resposta;
//! - `banco-permissoes`: de cada pedido com licença para mexer na linha mexida, o número da carta.
//!
//! Nada disto toca na coleção.

use std::{
    cell::{Cell, RefCell},
    future::{pending, ready},
    rc::Rc,
};

use grimorio_core::{
    collection::LocationId,
    scan::{Limits, Print},
    storage::{Reply, StoreError},
};
use grimorio_ui::{
    Area, BatchKeeper, CardReader, CardState, Defaults, Keep, Kept, KeptBatch, KeptCard, LoadCards,
    ReaderEvent, ReaderStatus, ScanStores, StatusReply,
};
use leptos::{ev::Custom, prelude::window_event_listener, web_sys::CustomEvent};
use serde_json::{Value, from_str, from_value, to_string};

use super::{MemoryAccess, Reflect, planned_failure, read, storage, take, wait};

const ASKED: &str = "leitor-pedidos";
const KEPT: &str = "leva-gravada";
const OVER: &str = "levas-terminadas";
const SENT: &str = "banco-a-caminho";
const OPENING: &str = "banco-abrindo";
const ENDING: &str = "banco-terminando";

pub(super) fn stores(access: Rc<MemoryAccess>, cards: LoadCards) -> ScanStores {
    // O que estava a caminho morreu com a página de antes.
    write(SENT, "[]");
    write(ENDING, "");
    write(OPENING, "");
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
        cards,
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

    fn start(&self, limits: Limits) {
        note("start");
        write("leitor-limites", &to_string(&limits).unwrap_or_default());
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
    fn open(&self, id: String, defaults: Defaults) -> Reply<KeptBatch> {
        let answer = self.reply("open_batch", move || {
            let kept = kept().map(|mut batch| {
                batch.is_place_lost = is_lost(batch.defaults.location.as_ref());
                batch
            });
            Ok(kept.unwrap_or_else(|| {
                let batch = KeptBatch {
                    id,
                    defaults,
                    is_place_lost: false,
                    cards: Vec::new(),
                };
                save(&batch);
                batch
            }))
        });
        Box::pin(async move {
            write(OPENING, "sim");
            let answer = answer.await;
            write(OPENING, "");
            answer
        })
    }

    fn set_defaults(&self, id: String, defaults: Defaults) -> Reply<()> {
        self.reply("set_defaults", move || {
            let batch = kept().filter(|batch| batch.id == id);
            let closed = || StoreError::Invalid("a leva está fechada".into());
            let mut batch = batch.ok_or_else(closed)?;
            if is_lost(defaults.location.as_ref()) {
                return Err(StoreError::NotFound);
            }
            batch.defaults = defaults;
            save(&batch);
            Ok(())
        })
    }

    fn places(&self) -> Reply<Vec<(LocationId, String)>> {
        self.reply("places", || Ok(places()))
    }

    fn keep(&self, ask: Keep) -> Reply<Kept> {
        let no = ask.no;
        if ask.take_anyway {
            let before = read("banco-permissoes").unwrap_or_default();
            write("banco-permissoes", &format!("{before}{no} "));
        }
        let answer = self.reply("keep", move || keep(ask));
        Box::pin(async move {
            on_the_way(no, true);
            let answer = answer.await;
            on_the_way(no, false);
            answer
        })
    }

    fn close(&self, id: String) -> Reply<()> {
        let answer = self.reply("close_batch", move || {
            if let Some(batch) = kept().filter(|batch| batch.id == id)
                && let Some(storage) = storage()
            {
                let mut over = over();
                over.push(batch);
                write(OVER, &to_string(&over).unwrap_or_default());
                let _ = Reflect::delete_property(&storage, &KEPT.into());
            }
            Ok(())
        });
        Box::pin(async move {
            write(ENDING, "sim");
            let answer = answer.await;
            write(ENDING, "");
            answer
        })
    }
}

/// As cartas com um pedido sem resposta, em `banco-a-caminho`.
fn on_the_way(no: u64, is_sent: bool) {
    let list = read(SENT).and_then(|list| from_str(&list).ok());
    let mut list: Vec<u64> = list.unwrap_or_default();
    list.retain(|one| *one != no);
    if is_sent {
        list.push(no);
    }
    write(SENT, &to_string(&list).unwrap_or_default());
}

/// Os locais que não foram excluídos.
fn places() -> Vec<(LocationId, String)> {
    let gone = read("local-excluido").unwrap_or_default();
    let places = [("azul", "Fichário azul"), ("caixa", "Caixa da estante")];
    let places = places.into_iter().filter(|(id, _)| *id != gone);
    let place = |(id, name): (&str, &str)| (LocationId(id.to_owned()), name.to_owned());
    places.map(place).collect()
}

fn is_lost(place: Option<&LocationId>) -> bool {
    place.is_some_and(|place| !places().iter().any(|(id, _)| id == place))
}

fn kept() -> Option<KeptBatch> {
    from_str(&read(KEPT)?).ok()
}

fn over() -> Vec<KeptBatch> {
    let over = read(OVER).and_then(|text| from_str(&text).ok());
    over.unwrap_or_default()
}

/// Onde ela estava: a aberta, ou uma das que terminaram.
fn save(batch: &KeptBatch) {
    let mut over = over();
    if let Some(old) = over.iter_mut().find(|old| old.id == batch.id) {
        old.clone_from(batch);
        write(OVER, &to_string(&over).unwrap_or_default());
    } else {
        write(KEPT, &to_string(batch).unwrap_or_default());
    }
}

/// As respostas do banco de verdade, na mesma ordem.
fn keep(ask: Keep) -> Result<Kept, StoreError> {
    let open = kept().filter(|batch| batch.id == ask.batch);
    let is_over = open.is_none();
    let known = open.or_else(|| over().into_iter().find(|batch| batch.id == ask.batch));
    let mut batch = known.ok_or(StoreError::NotFound)?;
    let at = batch.cards.binary_search_by_key(&ask.no, |card| card.no);
    if is_over && at.is_err() {
        return Ok(Kept::Closed);
    }
    let old = at.ok().map(|at| batch.cards[at].clone());
    let rev = old.as_ref().map_or(0, |old| old.rev);
    if old.as_ref().is_none_or(|old| old.card.copies == 0)
        && let CardState::In(entered) = &ask.card.state
        && ask.card.copies > 0
        && is_lost(entered.location.as_ref())
    {
        return Ok(Kept::PlaceLost);
    }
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
        // Tirar cópias, ou levá-las para outra linha.
        let is_moving = old.card.copies > 0 && ask.card.state != old.card.state;
        if (ask.card.copies < old.card.copies || is_moving) && !ask.take_anyway {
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
