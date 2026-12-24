//! A rede, o relógio e o banco de mentira. As respostas são do Scryfall de verdade,
//! gravadas em `tests/respostas` só com os campos que se usam.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, VecDeque};
use std::path::Path;
use std::pin::pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use grimorio_core::decks::Printing;
use grimorio_core::search::{
    CardIndex, IndexFile, IndexState, KnownCards, LearnedPrinting, Listed, MissingPrinting, Search,
    UnknownPrinting,
};
use grimorio_core::storage::{Reply, StoreError};
use grimorio_core::text::{name_key, normalize_name};
use grimorio_scryfall::{Answer, Request, Scryfall, Unreachable, Web};
use serde_json::Value;

/// Quanto cada resposta demora.
pub(crate) const DELAY: Duration = Duration::from_millis(100);

#[derive(Clone)]
pub(crate) enum Fault {
    /// Nenhuma: vale a resposta gravada.
    None,
    Drop,
    Status(u16, Option<u64>),
    /// Uma resposta inventada.
    Says(Value),
    /// A de `Net::asked`, que o teste escolhe depois de ver o pedido.
    Asked,
    /// Uma resposta que não chegou inteira.
    Cut,
}

/// Rede e relógio. O tempo só anda quando todos esperam.
#[derive(Default)]
pub(crate) struct Net {
    now: Cell<Duration>,
    alarms: RefCell<BTreeSet<Duration>>,
    pub(crate) faults: RefCell<VecDeque<Fault>>,
    pub(crate) asked: RefCell<Option<Fault>>,
    pub(crate) is_down: Cell<bool>,
    pub(crate) sent: RefCell<Vec<(Duration, Request)>>,
}

#[derive(Clone, Default)]
pub(crate) struct World(pub(crate) Rc<Net>);

impl World {
    fn sleep(&self, time: Duration) -> Search<()> {
        let world = self.clone();
        let until = self.0.now.get() + time;
        Box::pin(std::future::poll_fn(move |_| {
            if world.0.now.get() >= until {
                return Poll::Ready(());
            }
            world.0.alarms.borrow_mut().insert(until);
            Poll::Pending
        }))
    }

    pub(crate) fn run<T>(&self, search: Search<T>) -> T {
        let mut search = pin!(search);
        loop {
            if let Poll::Ready(found) = poll(&mut search) {
                return found;
            }
            assert!(self.tick(), "ninguém espera nada, e a busca não acabou");
        }
    }

    /// Anda até o próximo despertador.
    pub(crate) fn tick(&self) -> bool {
        let next = self.0.alarms.borrow_mut().pop_first();
        if let Some(next) = next {
            self.0.now.set(self.0.now.get().max(next));
        }
        next.is_some()
    }

    pub(crate) fn now_at(&self) -> Duration {
        self.0.now.get()
    }

    /// Fica pronto depois de `time`.
    pub(crate) fn alarm(&self, time: Duration) -> Search<()> {
        self.sleep(time)
    }

    pub(crate) fn times(&self) -> Vec<Duration> {
        self.0.sent.borrow().iter().map(|(at, _)| *at).collect()
    }

    pub(crate) fn fail(&self, faults: impl IntoIterator<Item = Fault>) {
        self.0.faults.borrow_mut().extend(faults);
    }
}

pub(crate) fn poll<F: Future + Unpin>(search: &mut F) -> Poll<F::Output> {
    std::pin::Pin::new(search).poll(&mut Context::from_waker(Waker::noop()))
}

impl Web for World {
    fn send(&self, request: Request) -> Search<Result<Answer, Unreachable>> {
        let world = self.clone();
        Box::pin(async move {
            let sent = (world.0.now.get(), request.clone());
            world.0.sent.borrow_mut().push(sent);
            let fault = world.0.faults.borrow_mut().pop_front();
            world.sleep(DELAY).await;
            if world.0.is_down.get() {
                return Err(Unreachable);
            }
            let says = |status, text: &Value| {
                Ok(Answer {
                    status,
                    retry_after: None,
                    text: text.to_string(),
                })
            };
            let fault = match fault {
                Some(Fault::Asked) => world.0.asked.take(),
                fault => fault,
            };
            match fault.unwrap_or(Fault::None) {
                Fault::Asked => panic!("o teste não escolheu a resposta"),
                Fault::None => {
                    let record = recorded(&request);
                    let status = record["status"].as_u64().unwrap();
                    says(status.try_into().unwrap(), &record["body"])
                }
                Fault::Drop => Err(Unreachable),
                Fault::Status(status, seconds) => Ok(Answer {
                    status,
                    retry_after: seconds.map(Duration::from_secs),
                    text: String::new(),
                }),
                Fault::Says(body) => says(200, &body),
                Fault::Cut => Ok(Answer {
                    status: 200,
                    retry_after: None,
                    text: r#"{"not_found":[{"id":"0"}],"data":[{"id""#.to_owned(),
                }),
            }
        })
    }

    fn wait(&self, time: Duration) -> Search<()> {
        self.sleep(time)
    }

    fn now(&self) -> Duration {
        self.0.now.get()
    }
}

/// A resposta gravada para este pedido. O que falta fica anotado, para gravar.
fn recorded(request: &Request) -> Value {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let body = request.body.as_ref();
    let body: Value = body.map_or(Value::Null, |body| serde_json::from_str(body).unwrap());
    let asked = serde_json::json!({ "url": request.url, "body": body });
    for file in std::fs::read_dir(root.join("tests/respostas")).unwrap() {
        let text = std::fs::read_to_string(file.unwrap().path()).unwrap();
        let record: Value = serde_json::from_str(&text).unwrap();
        if record["request"] == asked {
            return record;
        }
    }
    let missing = std::env::temp_dir().join("grimorio-scryfall-falta.txt");
    let mut all = std::fs::read_to_string(&missing).unwrap_or_default();
    all.push_str(&asked.to_string());
    all.push('\n');
    std::fs::write(missing, all).unwrap();
    panic!("sem resposta gravada para {asked}");
}

/// O que o aparelho já viu.
#[derive(Clone, Default)]
pub(crate) struct Device {
    pub(crate) seen: Rc<RefCell<Vec<Printing>>>,
    pub(crate) is_broken: Rc<Cell<bool>>,
    /// O índice de nomes, na ordem em que ele responde.
    pub(crate) listed: Rc<RefCell<Vec<Printing>>>,
    /// As coleções de teste de jogo, para o índice.
    pub(crate) playtest: &'static [&'static str],
    /// As impressões usadas nos decks e na coleção.
    pub(crate) used: Rc<RefCell<Vec<MissingPrinting>>>,
    /// As que ficaram sem ficha.
    pub(crate) unknown: Rc<RefCell<Vec<UnknownPrinting>>>,
    /// Os ids das que só existem nos jogos digitais.
    pub(crate) digital: Rc<RefCell<BTreeSet<String>>>,
}

impl Device {
    fn reply<T: 'static>(&self, work: impl FnOnce(&mut Vec<Printing>) -> T) -> Reply<T> {
        let found = if self.is_broken.get() {
            Err(StoreError::Interrupted)
        } else {
            Ok(work(&mut self.seen.borrow_mut()))
        };
        Box::pin(async move { found })
    }
}

impl Device {
    /// O que serve de resposta a uma busca.
    fn paper<T: 'static>(&self, work: impl FnOnce(&[Printing]) -> T) -> Reply<T> {
        self.reply(|seen| {
            let mut paper = seen.clone();
            paper.retain(|printing| !self.digital.borrow().contains(&printing.id));
            work(&paper)
        })
    }
}

fn names(printing: &Printing) -> impl Iterator<Item = String> {
    let names = [Some(&printing.name), printing.printed_name.as_ref()];
    names.into_iter().flatten().map(|name| normalize_name(name))
}

impl KnownCards for Device {
    fn by_names(&self, wanted: Vec<String>) -> Reply<Vec<Vec<Printing>>> {
        self.paper(|seen| {
            let find = |name: &String| {
                let name = normalize_name(name);
                let whole = |p: &&Printing| names(p).any(|other| other == name);
                let face =
                    |p: &&Printing| names(p).any(|other| other.split(" // ").any(|f| f == name));
                let found: Vec<_> = seen.iter().filter(whole).cloned().collect();
                if found.is_empty() {
                    seen.iter().filter(face).cloned().collect()
                } else {
                    found
                }
            };
            wanted.iter().map(find).collect()
        })
    }

    fn containing(&self, text: String, limit: u32) -> Reply<Vec<Printing>> {
        self.paper(|seen| {
            let has = |p: &&Printing| names(p).any(|n| text.split(' ').all(|w| n.contains(w)));
            let found = seen.iter().filter(has).take(limit as usize);
            found.cloned().collect()
        })
    }

    fn of_card(&self, oracle_id: String) -> Reply<Vec<Printing>> {
        self.paper(|seen| {
            let same = seen.iter().filter(|p| p.oracle_id == oracle_id);
            same.cloned().collect()
        })
    }

    fn remember(&self, printings: Vec<Printing>) -> Reply<()> {
        self.reply(|seen| {
            seen.retain(|old| printings.iter().all(|new| new.id != old.id));
            seen.extend(printings);
        })
    }

    fn missing(&self) -> Reply<Vec<MissingPrinting>> {
        self.reply(|seen| {
            let (used, unknown) = (self.used.borrow(), self.unknown.borrow());
            let is_missing = |used: &&MissingPrinting| {
                let is_seen = seen.iter().any(|seen| seen.id == used.id);
                !is_seen && !unknown.iter().any(|unknown| unknown.id == used.id)
            };
            used.iter().filter(is_missing).cloned().collect()
        })
    }

    fn with_data(&self, limit: u32) -> Reply<Vec<String>> {
        self.reply(|seen| {
            let ids = seen.iter().map(|printing| printing.id.clone());
            ids.take(limit as usize).collect()
        })
    }

    fn learn(&self, printings: Vec<LearnedPrinting>, unknown: Vec<UnknownPrinting>) -> Reply<()> {
        if !self.is_broken.get() {
            self.unknown.borrow_mut().extend(unknown);
        }
        let digital = printings.iter().filter(|new| new.is_digital);
        let digital = digital.map(|new| new.printing.id.clone());
        self.digital.borrow_mut().extend(digital);
        self.remember(printings.into_iter().map(|new| new.printing).collect())
    }
}

pub(crate) fn index_state() -> IndexState {
    IndexState {
        updated_at: "2026-12-22T22:20:33+00:00".to_owned(),
        is_old: false,
    }
}

impl CardIndex for Device {
    fn state(&self) -> Reply<Option<IndexState>> {
        let is_empty = self.listed.borrow().is_empty();
        self.reply(move |_| (!is_empty).then(index_state))
    }

    fn containing(&self, text: String, limit: u32) -> Reply<Vec<Printing>> {
        let listed = self.listed.borrow();
        let has = |p: &&Printing| names(p).any(|n| text.split(' ').all(|w| n.contains(w)));
        let found = listed.iter().filter(has).take(limit as usize);
        let found: Vec<_> = found.cloned().collect();
        self.reply(|_| found)
    }

    fn named(&self, text: String) -> Reply<Vec<Printing>> {
        let listed = self.listed.borrow();
        let is_it = |name: String| name == text || name.split(" // ").any(|face| face == text);
        let found = listed.iter().filter(|p| names(p).any(is_it));
        let found: Vec<_> = found.cloned().collect();
        self.reply(|_| found)
    }

    fn by_names(&self, wanted: Vec<String>) -> Reply<Vec<Vec<Listed>>> {
        let listed = self.listed.borrow();
        let find = |wanted: &String| {
            let wanted = name_key(wanted);
            let is_it = |name: &String| {
                name_key(name) == wanted || name.split(" // ").any(|face| name_key(face) == wanted)
            };
            let has = |p: &&Printing| names(p).any(|name| is_it(&name));
            let found = listed.iter().filter(has).map(|printing| Listed {
                printing: printing.clone(),
                is_playtest: self.playtest.contains(&&*printing.set_code),
            });
            found.collect()
        };
        let found: Vec<_> = wanted.iter().map(find).collect();
        self.reply(|_| found)
    }

    fn begin(&self, _: IndexFile) -> Reply<()> {
        self.reply(|_| ())
    }

    fn append(&self, _: String) -> Reply<()> {
        self.reply(|_| ())
    }

    fn finish(&self) -> Reply<()> {
        self.reply(|_| ())
    }
}

pub(crate) fn scene() -> (World, Device, Scryfall) {
    let device = Device {
        playtest: &["cmb", "unk"],
        ..Device::default()
    };
    let world = World::default();
    let known = Rc::new(device.clone());
    let search = Scryfall::new(Rc::new(world.clone()), known.clone(), known);
    (world, device, search)
}
