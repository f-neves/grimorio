//! Quando o índice de nomes é baixado, e o que chega ao banco.
#![cfg(not(target_arch = "wasm32"))]
#![expect(
    clippy::unwrap_used,
    reason = "num teste, o erro inesperado deve parar tudo"
)]

use std::cell::RefCell;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use grimorio_core::decks::Printing;
use grimorio_core::search::{CardIndex, IndexFile, IndexState, Listed, Search};
use grimorio_core::storage::{Reply, StoreError};
use grimorio_scryfall::{IndexSite, RefreshError, Unreachable, refresh_index};
use serde_json::{Value, json};

/// O banco: o que tem e o que recebeu.
#[derive(Default)]
struct Device {
    state: Option<IndexState>,
    refuses: bool,
    begun: RefCell<Option<IndexFile>>,
    parts: RefCell<Vec<Vec<u8>>>,
    is_finished: RefCell<bool>,
}

fn ready<T: 'static>(value: T) -> Reply<T> {
    Box::pin(async move { Ok(value) })
}

impl CardIndex for Device {
    fn state(&self) -> Reply<Option<IndexState>> {
        ready(self.state.clone())
    }

    fn containing(&self, _: String, _: u32) -> Reply<Vec<Printing>> {
        ready(Vec::new())
    }

    fn named(&self, _: String) -> Reply<Vec<Printing>> {
        ready(Vec::new())
    }

    fn by_names(&self, _: Vec<String>) -> Reply<Vec<Vec<Listed>>> {
        ready(Vec::new())
    }

    fn begin(&self, file: IndexFile) -> Reply<()> {
        if self.refuses {
            return Box::pin(async { Err(StoreError::Unsupported) });
        }
        *self.begun.borrow_mut() = Some(file);
        ready(())
    }

    fn append(&self, part: String) -> Reply<()> {
        self.parts.borrow_mut().push(STANDARD.decode(part).unwrap());
        ready(())
    }

    fn finish(&self) -> Reply<()> {
        *self.is_finished.borrow_mut() = true;
        ready(())
    }
}

/// O site: o manifesto, o arquivo e o que se pediu.
struct Site {
    manifest: Option<Value>,
    file: Option<Vec<u8>>,
    asked: RefCell<Vec<String>>,
}

impl IndexSite for Site {
    fn download(&self, name: &str) -> Search<Result<Vec<u8>, Unreachable>> {
        self.asked.borrow_mut().push(name.to_owned());
        let bytes = if name == "cartas-1.json" {
            self.manifest.as_ref().map(|all| all.to_string().into())
        } else {
            self.file.clone()
        };
        Box::pin(async move { bytes.ok_or(Unreachable) })
    }
}

fn manifest() -> Value {
    json!({"format": 1, "updated_at": "2026-12-22T22:20:33+00:00",
           "file": "cartas-0123456789abcdef.db.gz", "bytes": 700_000,
           "opened_bytes": 900_000, "sha256": "0123"})
}

fn site(manifest: Value) -> Site {
    Site {
        manifest: Some(manifest),
        file: Some((0..=250).cycle().take(700_000).collect()),
        asked: RefCell::default(),
    }
}

fn device(updated_at: &str, is_old: bool) -> Device {
    Device {
        state: Some(IndexState {
            updated_at: updated_at.to_owned(),
            is_old,
        }),
        ..Device::default()
    }
}

fn refresh(site: &Site, device: &Device) -> Result<bool, RefreshError> {
    let mut work = pin!(refresh_index(site, device));
    let poll = work.as_mut().poll(&mut Context::from_waker(Waker::noop()));
    let Poll::Ready(done) = poll else {
        return Err(RefreshError::Offline);
    };
    done
}

#[test]
fn the_first_time_brings_the_whole_file() {
    let (site, device) = (site(manifest()), Device::default());
    assert_eq!(refresh(&site, &device), Ok(true));
    let file = IndexFile {
        sha256: "0123".to_owned(),
        opened_bytes: 900_000,
    };
    assert_eq!(*device.begun.borrow(), Some(file));
    assert_eq!(device.parts.borrow().len(), 3);
    assert_eq!(Some(device.parts.borrow().concat()), site.file);
    assert!(*device.is_finished.borrow());
    let asked = ["cartas-1.json", "cartas-0123456789abcdef.db.gz"];
    assert_eq!(*site.asked.borrow(), asked);
}

#[test]
fn only_an_old_index_is_replaced() {
    let old = "2026-11-01T00:00:00+00:00";
    for (device, asked, replaced) in [
        // Ainda vale: nem pergunta ao site.
        (device(old, false), 0, false),
        (device(old, true), 2, true),
        // Velho, mas o site não tem outro.
        (device("2026-12-22T22:20:33+00:00", true), 1, false),
    ] {
        let site = site(manifest());
        assert_eq!(refresh(&site, &device), Ok(replaced));
        assert_eq!(site.asked.borrow().len(), asked);
    }
}

#[test]
fn what_goes_wrong_does_not_reach_the_end() {
    let changed = |field: &str, value: Value| {
        let mut all = manifest();
        all[field] = value;
        site(all)
    };
    let nothing = || Site {
        manifest: None,
        file: None,
        asked: RefCell::default(),
    };
    let without_file = Site {
        manifest: Some(manifest()),
        ..nothing()
    };
    for site in [nothing(), without_file] {
        let device = Device::default();
        assert_eq!(refresh(&site, &device), Err(RefreshError::Offline));
        assert!(!*device.is_finished.borrow());
    }
    for site in [
        changed("format", 2.into()),
        changed("file", "https://outro.example/cartas-1.db.gz".into()),
        changed("file", "cartas-/../outro".into()),
        changed("sha256", Value::Null),
    ] {
        let device = Device::default();
        let error = refresh(&site, &device).unwrap_err();
        assert!(matches!(error, RefreshError::Manifest(_)), "{error}");
        assert_eq!(site.asked.borrow().len(), 1);
    }
    let (site, device) = (
        site(manifest()),
        Device {
            refuses: true,
            ..Device::default()
        },
    );
    let refused = Err(RefreshError::Store(StoreError::Unsupported));
    assert_eq!(refresh(&site, &device), refused);
    assert_eq!(site.asked.borrow().len(), 1);
}
