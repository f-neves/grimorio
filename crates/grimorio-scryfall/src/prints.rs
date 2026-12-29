//! O índice de impressões: quando se baixa, e o que a tela sabe disso. O site o publica ao lado do
//! de nomes.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use grimorio_core::print_index::{
    PRINTS_FORMAT, PrintIndex, PrintIndexError, PrintIndexState, PrintIndexStep, PrintIndexStore,
};
use grimorio_core::search::{IndexFile, Search};
use grimorio_core::storage::StoreError;

use crate::index::{PART, read_manifest};

/// De onde vem o índice de impressões.
pub trait PrintSite {
    /// O arquivo com este nome, como está publicado. `got` recebe quantos bytes já chegaram.
    fn download(&self, name: &str, got: Box<dyn Fn(u32)>) -> Search<Result<Vec<u8>, Missed>>;
}

/// Por que o arquivo não veio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missed {
    /// O site respondeu que não o tem.
    NotThere,
    Unreachable,
}

impl From<Missed> for PrintIndexError {
    fn from(_: Missed) -> Self {
        Self::Offline
    }
}

type Listener = Rc<dyn Fn(PrintIndexState)>;

/// Mantém em dia o índice de impressões. Um só por página, com um trabalho por vez.
#[derive(Clone)]
pub struct PrintKeeper(Rc<Inner>);

struct Inner {
    site: Box<dyn PrintSite>,
    store: Box<dyn PrintIndexStore>,
    spawn: fn(Search<()>),
    state: RefCell<PrintIndexState>,
    listener: RefCell<Option<Listener>>,
    is_busy: Cell<bool>,
    /// A câmera abriu.
    is_seen: Cell<bool>,
    /// A pessoa pediu.
    is_wanted: Cell<bool>,
}

impl fmt::Debug for PrintKeeper {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let state = &self.0.state;
        f.debug_struct("PrintKeeper").field("state", state).finish()
    }
}

impl PrintKeeper {
    /// `spawn` põe o trabalho a andar sem ninguém esperar por ele.
    pub fn new(
        site: impl PrintSite + 'static,
        store: impl PrintIndexStore + 'static,
        spawn: fn(Search<()>),
    ) -> Self {
        Self(Rc::new(Inner {
            site: Box::new(site),
            store: Box::new(store),
            spawn,
            state: RefCell::new(PrintIndexState {
                ready: None,
                step: PrintIndexStep::Idle,
            }),
            listener: RefCell::default(),
            is_busy: Cell::default(),
            is_seen: Cell::default(),
            is_wanted: Cell::default(),
        }))
    }

    /// O banco abriu. Com um índice velho, procura outro; sem índice, não vai à rede.
    pub fn check(&self) {
        if !self.0.is_busy.replace(true) {
            let keeper = self.clone();
            (self.0.spawn)(Box::pin(async move { keeper.work().await }));
        }
    }

    async fn work(self) {
        let step = self.refresh().await.unwrap_or_else(PrintIndexStep::Failed);
        // Antes do aviso: quem o ouve pode pedir de novo.
        self.0.is_busy.set(false);
        self.0.is_seen.set(false);
        self.0.is_wanted.set(false);
        self.show(step);
    }

    /// Os sinais se leem depois de cada espera: o toque pode vir no meio.
    async fn refresh(&self) -> Result<PrintIndexStep, PrintIndexError> {
        let Inner { site, store, .. } = &*self.0;
        let here = store.state().await.map_err(kept_out)?;
        let is_due = here.as_ref().is_some_and(|here| here.is_due);
        let ready = here.map(|here| here.updated_at);
        self.0.state.borrow_mut().ready.clone_from(&ready);
        if !self.0.is_wanted.get() {
            if ready.is_some() && !is_due {
                return Ok(PrintIndexStep::Idle);
            }
            if ready.is_none() && !self.0.is_seen.get() {
                return Ok(PrintIndexStep::Offered { bytes: None });
            }
        }
        if ready.is_some() {
            // Se não se grava, a próxima abertura procura outra vez.
            let _ = store.checking().await;
        }
        let manifest = format!("impressoes-{PRINTS_FORMAT}.json");
        let manifest = site.download(&manifest, Box::new(|_| ())).await;
        let manifest = manifest.map_err(|missed| match missed {
            Missed::NotThere => PrintIndexError::NotPublished,
            Missed::Unreachable => PrintIndexError::Offline,
        })?;
        let manifest = read_manifest(&manifest, PRINTS_FORMAT, "impressoes-")
            .map_err(|_| PrintIndexError::Broken)?;
        // As datas são sempre do mesmo relógio e do mesmo feitio: a ordem é a do texto.
        if ready
            .as_ref()
            .is_some_and(|ready| *ready >= manifest.updated_at)
        {
            return Ok(PrintIndexStep::Idle);
        }
        let bytes = manifest.bytes;
        if ready.is_none() && !self.0.is_wanted.get() {
            return Ok(PrintIndexStep::Offered { bytes: Some(bytes) });
        }
        self.show(PrintIndexStep::Loading { got: 0, bytes });
        let file = IndexFile {
            sha256: manifest.sha256,
            opened_bytes: manifest.opened_bytes,
        };
        // Antes de baixar: o banco que não pode receber já diz.
        store.begin(file).await.map_err(kept_out)?;
        let file = site.download(&manifest.file, self.progress(bytes)).await?;
        for part in file.chunks(PART) {
            let part = STANDARD.encode(part);
            store.append(part).await.map_err(kept_out)?;
        }
        store.finish().await.map_err(kept_out)?;
        self.0.state.borrow_mut().ready = Some(manifest.updated_at);
        Ok(PrintIndexStep::Idle)
    }

    /// Avisa a cada centésimo do arquivo, e não a cada pedaço da rede.
    fn progress(&self, bytes: u32) -> Box<dyn Fn(u32)> {
        let keeper = self.clone();
        let last = Cell::new(0);
        Box::new(move |got| {
            // O WebView pode entregar o arquivo já aberto, que é maior.
            let got = got.min(bytes);
            let part = u64::from(got) * 100 / u64::from(bytes.max(1));
            if last.replace(part) != part {
                keeper.show(PrintIndexStep::Loading { got, bytes });
            }
        })
    }

    fn show(&self, step: PrintIndexStep) {
        self.0.state.borrow_mut().step = step;
        let listener = self.0.listener.borrow().clone();
        if let Some(changed) = listener {
            changed(self.state());
        }
    }
}

impl PrintIndex for PrintKeeper {
    fn state(&self) -> PrintIndexState {
        self.0.state.borrow().clone()
    }

    fn watch(&self, changed: Box<dyn Fn(PrintIndexState)>) {
        *self.0.listener.borrow_mut() = Some(changed.into());
        let is_offered = matches!(
            self.state().step,
            PrintIndexStep::Offered { bytes: Some(_) }
        );
        if !is_offered {
            self.0.is_seen.set(true);
            self.check();
        }
    }

    fn download(&self) {
        // Já baixando, não há mais o que pedir.
        if matches!(self.state().step, PrintIndexStep::Loading { .. }) {
            return;
        }
        self.0.is_wanted.set(true);
        self.show(PrintIndexStep::Loading { got: 0, bytes: 0 });
        self.check();
    }
}

fn kept_out(error: StoreError) -> PrintIndexError {
    match error {
        StoreError::NoSpace => PrintIndexError::NoSpace,
        StoreError::Invalid(_) => PrintIndexError::Broken,
        other => PrintIndexError::Other(other.to_string()),
    }
}
