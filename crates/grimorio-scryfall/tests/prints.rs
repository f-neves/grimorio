//! Quando o índice de impressões é baixado, e o que a tela sabe disso.
#![cfg(not(target_arch = "wasm32"))]
#![expect(
    clippy::unwrap_used,
    reason = "num teste, o erro inesperado deve parar tudo"
)]

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use grimorio_core::print_index::{
    PrintIndex, PrintIndexError, PrintIndexState, PrintIndexStep, PrintIndexStore, PrintsHere,
};
use grimorio_core::search::{IndexFile, Search};
use grimorio_core::storage::{Reply, StoreError};
use grimorio_scryfall::{Missed, PrintKeeper, PrintSite};
use serde_json::{Value, json};

const OLD: &str = "2026-12-01T22:20:33+00:00";
const NEW: &str = "2026-12-22T22:20:33+00:00";
const MANIFEST: &str = "impressoes-3.json";
const FILE: &str = "impressoes-0123456789abcdef.db.gz";

/// O que o banco tem, o que recebeu e o que responde.
#[derive(Default)]
struct Device {
    here: RefCell<Option<PrintsHere>>,
    calls: RefCell<Vec<&'static str>>,
    sent: Cell<usize>,
    begins: RefCell<Option<StoreError>>,
    finishes: RefCell<Option<StoreError>>,
}

#[derive(Clone, Default)]
struct Bank(Rc<Device>);

impl Bank {
    fn answer<T: 'static>(&self, call: &'static str, answer: Result<T, StoreError>) -> Reply<T> {
        self.0.calls.borrow_mut().push(call);
        Box::pin(async move { answer })
    }
}

fn refusal(error: &RefCell<Option<StoreError>>) -> Result<(), StoreError> {
    error.borrow().clone().map_or(Ok(()), Err)
}

impl PrintIndexStore for Bank {
    fn state(&self) -> Reply<Option<PrintsHere>> {
        self.answer("state", Ok(self.0.here.borrow().clone()))
    }

    fn checking(&self) -> Reply<()> {
        self.answer("checking", Ok(()))
    }

    fn begin(&self, file: IndexFile) -> Reply<()> {
        assert_eq!((&*file.sha256, file.opened_bytes), ("0123", 900_000));
        self.answer("begin", refusal(&self.0.begins))
    }

    fn append(&self, part: String) -> Reply<()> {
        self.0.sent.set(self.0.sent.get() + part.len());
        self.answer("append", Ok(()))
    }

    fn finish(&self) -> Reply<()> {
        self.answer("finish", refusal(&self.0.finishes))
    }
}

/// O site, que só responde quando o teste deixa.
struct Web {
    manifest: Result<Value, Missed>,
    file: Result<usize, Missed>,
    asked: RefCell<Vec<String>>,
    is_open: Cell<bool>,
}

#[derive(Clone)]
struct Site(Rc<Web>);

impl PrintSite for Site {
    fn download(&self, name: &str, got: Box<dyn Fn(u32)>) -> Search<Result<Vec<u8>, Missed>> {
        self.0.asked.borrow_mut().push(name.to_owned());
        let web = self.0.clone();
        let is_manifest = name == MANIFEST;
        Box::pin(async move {
            std::future::poll_fn(|_| {
                if web.is_open.get() {
                    Poll::Ready(())
                } else {
                    Poll::Pending
                }
            })
            .await;
            if is_manifest {
                return web.manifest.clone().map(|all| all.to_string().into());
            }
            let size = web.file?;
            for part in 1..=1000 {
                got(u32::try_from(size * part / 1000).unwrap());
            }
            Ok(vec![7; size])
        })
    }
}

fn manifest() -> Value {
    json!({"format": 3, "updated_at": NEW, "file": FILE, "bytes": 700_000,
           "opened_bytes": 900_000, "sha256": "0123"})
}

thread_local! {
    static WORK: RefCell<Vec<Search<()>>> = const { RefCell::new(Vec::new()) };
}

/// Anda até onde der, também com o que começou no caminho.
fn go() {
    let mut waiting = Vec::new();
    loop {
        let work = WORK.take();
        if work.is_empty() {
            break;
        }
        for mut one in work {
            let poll = one.as_mut().poll(&mut Context::from_waker(Waker::noop()));
            if poll.is_pending() {
                waiting.push(one);
            }
        }
    }
    WORK.set(waiting);
}

struct Test {
    bank: Bank,
    site: Site,
    keeper: PrintKeeper,
    seen: Rc<RefCell<Vec<PrintIndexState>>>,
}

fn test_with(manifest: Result<Value, Missed>, file: Result<usize, Missed>) -> Test {
    let bank = Bank::default();
    let site = Site(Rc::new(Web {
        manifest,
        file,
        asked: RefCell::default(),
        is_open: Cell::new(true),
    }));
    let spawn = |work| WORK.with_borrow_mut(|all| all.push(work));
    Test {
        keeper: PrintKeeper::new(site.clone(), bank.clone(), spawn),
        bank,
        site,
        seen: Rc::default(),
    }
}

fn test() -> Test {
    test_with(Ok(manifest()), Ok(700_000))
}

impl Test {
    fn has(self, updated_at: &str, is_due: bool) -> Self {
        *self.bank.0.here.borrow_mut() = Some(PrintsHere {
            updated_at: updated_at.to_owned(),
            is_due,
        });
        self
    }

    /// A câmera abriu.
    fn watch(&self) {
        let seen = self.seen.clone();
        let changed = move |state| seen.borrow_mut().push(state);
        self.keeper.watch(Box::new(changed));
        go();
    }

    fn check(&self) {
        self.keeper.check();
        go();
    }

    fn download(&self) {
        self.keeper.download();
        go();
    }

    fn asked(&self) -> Vec<String> {
        self.site.0.asked.take()
    }

    fn calls(&self) -> Vec<&'static str> {
        self.bank.0.calls.take()
    }

    fn state(&self) -> (Option<String>, PrintIndexStep) {
        let state = self.keeper.state();
        (state.ready, state.step)
    }
}

#[test]
fn the_first_time_waits_for_the_person() {
    let test = test();
    // O aplicativo abriu: nada vai à rede.
    test.check();
    let unknown = PrintIndexStep::Offered { bytes: None };
    assert_eq!(test.state(), (None, unknown));
    assert_eq!(test.asked(), <[String; 0]>::default());

    // A câmera abriu: só o tamanho. A segunda vez não pergunta de novo.
    test.watch();
    test.watch();
    let offered = PrintIndexStep::Offered {
        bytes: Some(700_000),
    };
    assert_eq!(test.state(), (None, offered));
    assert_eq!(test.asked(), [MANIFEST]);
    assert_eq!(test.calls(), ["state", "state"]);

    test.seen.take();
    test.download();
    assert_eq!(test.state(), (Some(NEW.to_owned()), PrintIndexStep::Idle));
    assert_eq!(test.asked(), [MANIFEST, FILE]);
    let calls = ["state", "begin", "append", "append", "append", "finish"];
    assert_eq!(test.calls(), calls);
    assert_eq!(test.bank.0.sent.get(), 933_340);

    let seen = test.seen.take();
    let loading = |state: &PrintIndexState| match state.step {
        PrintIndexStep::Loading { got, bytes } => Some((got, bytes)),
        _ => None,
    };
    let steps: Vec<_> = seen.iter().filter_map(loading).collect();
    // O toque, o tamanho e os cem centésimos.
    assert_eq!(steps.len(), 102);
    assert_eq!(steps[..3], [(0, 0), (0, 700_000), (7_000, 700_000)]);
    assert_eq!(steps.last(), Some(&(700_000, 700_000)));
    assert_eq!(seen.last(), Some(&test.keeper.state()));
}

#[test]
fn a_tap_while_the_size_is_on_its_way_is_not_lost() {
    let test = test();
    test.site.0.is_open.set(false);
    test.watch();
    test.download();
    // Outro toque no meio não baixa duas vezes.
    test.download();
    test.site.0.is_open.set(true);
    go();
    assert_eq!(test.state(), (Some(NEW.to_owned()), PrintIndexStep::Idle));
    assert_eq!(test.asked(), [MANIFEST, FILE]);
}

#[test]
fn an_old_index_is_replaced_without_a_tap() {
    let fresh = test().has(OLD, false);
    fresh.check();
    fresh.watch();
    assert_eq!(fresh.state(), (Some(OLD.to_owned()), PrintIndexStep::Idle));
    assert_eq!(fresh.asked(), <[String; 0]>::default());

    let due = test().has(OLD, true);
    due.check();
    assert_eq!(due.state(), (Some(NEW.to_owned()), PrintIndexStep::Idle));
    assert_eq!(due.calls()[..3], ["state", "checking", "begin"]);

    // O site não tem outro: procurou, e só.
    let same = test().has(NEW, true);
    same.check();
    assert_eq!(same.state(), (Some(NEW.to_owned()), PrintIndexStep::Idle));
    assert_eq!(same.asked(), [MANIFEST]);
    assert_eq!(same.calls(), ["state", "checking"]);
    // O toque procura sempre.
    let asked = test().has(OLD, false);
    asked.download();
    assert_eq!(asked.state(), (Some(NEW.to_owned()), PrintIndexStep::Idle));
}

#[test]
fn what_goes_wrong_is_told_and_the_old_stays() {
    let changed = |field: &str, value: Value| {
        let mut all = manifest();
        all[field] = value;
        test_with(Ok(all), Ok(700_000))
    };
    let refusing = |begins: Option<StoreError>, finishes: Option<StoreError>| {
        let test = test();
        test.bank.0.begins.replace(begins);
        test.bank.0.finishes.replace(finishes);
        test
    };
    let failed = StoreError::Failed("x".to_owned());
    let invalid = StoreError::Invalid("x".into());
    for (test, error) in [
        (
            test_with(Err(Missed::NotThere), Ok(1)),
            PrintIndexError::NotPublished,
        ),
        (
            test_with(Err(Missed::Unreachable), Ok(1)),
            PrintIndexError::Offline,
        ),
        // O manifesto veio, e o arquivo já é outro.
        (
            test_with(Ok(manifest()), Err(Missed::NotThere)),
            PrintIndexError::Offline,
        ),
        (changed("format", 4.into()), PrintIndexError::Broken),
        (
            changed("file", "impressoes-/../a".into()),
            PrintIndexError::Broken,
        ),
        (
            changed("file", "cartas-01.db.gz".into()),
            PrintIndexError::Broken,
        ),
        (
            refusing(Some(StoreError::NoSpace), None),
            PrintIndexError::NoSpace,
        ),
        (refusing(None, Some(invalid)), PrintIndexError::Broken),
        (
            refusing(None, Some(failed.clone())),
            PrintIndexError::Other(failed.to_string()),
        ),
    ] {
        test.download();
        let step = PrintIndexStep::Failed(error);
        assert_eq!(test.state(), (None, step.clone()));
        let test = test.has(OLD, true);
        test.check();
        assert_eq!(test.state(), (Some(OLD.to_owned()), step));
        test.download();
        assert_eq!(test.state().0, Some(OLD.to_owned()));
    }
}
