//! O lado do worker: espera a vez entre as abas, abre o SQLite em OPFS e atende
//! os pedidos da página, um por vez e na ordem.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use grimorio_calls::{answer, refuse};
use grimorio_core::storage::{StoreError, StoreStatus, TakeOver};
use grimorio_store::{CardFolder, Store};
use js_sys::{Function, Promise};
use rsqlite_vfs::VfsFilesManager;
use rusqlite::{Connection, OpenFlags};
use sqlite_wasm_rs::WasmOsCallback;
use sqlite_wasm_vfs::sahpool::{OpfsSAHError, OpfsSAHPoolCfgBuilder, OpfsSAHPoolUtil, install};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::{Closure, JsValue};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{AbortController, BroadcastChannel, DedicatedWorkerGlobalScope, MessageEvent};

use crate::locks::{self, Held};
use crate::{Notice, PROTOCOL, TAKE_OVER, envelope};

/// A trava, o canal entre as abas, a pasta em OPFS e o VFS têm o mesmo nome.
const NAME: &str = "grimorio";
const FILE: &str = "grimorio.db";
/// Antes disto, a demora é da página anterior ainda fechando, e não de outra aba: o
/// Chrome dá 2 s ao worker que está no meio de uma gravação.
const PATIENCE: i32 = 3_000;
/// O arquivo pode demorar a ficar livre depois da trava, se o dono caiu.
const OPEN_ATTEMPTS: u32 = 30;
const OPEN_PAUSE: i32 = 100;
/// Quantos arquivos cabem na pasta: o banco com os auxiliares dele.
const CAPACITY: usize = 6;
/// A pasta e o VFS do índice de nomes. É outra porque a falha ao gravar num lugar fecha a
/// pasta inteira, e o índice, que se baixa de novo, não pode parar o banco.
const CARDS: &str = "grimorio-cartas";
/// O índice velho e, durante a troca, o novo.
const CARDS_CAPACITY: usize = 2;
/// O banco espera por estas tentativas: são poucas.
const CARDS_ATTEMPTS: u32 = 5;
/// O começo do nome dos arquivos do índice.
const CARDS_PREFIX: &str = "cartas-";

/// Põe o worker de pé. Quem chama é o binário `store-worker`.
pub fn start() {
    let scope: DedicatedWorkerGlobalScope = js_sys::global().unchecked_into();
    let panicked = scope.clone();
    std::panic::set_hook(Box::new(move |info| {
        post(&panicked, &Notice::Broken(info.to_string()));
    }));
    post(&scope, &Notice::Hello(PROTOCOL.to_owned()));
    let tabs = match BroadcastChannel::new(NAME) {
        Ok(tabs) => tabs,
        Err(error) => return post(&scope, &Notice::Status(StoreStatus::Failed(broken(&error)))),
    };
    let worker = Rc::new(Worker {
        scope,
        tabs,
        turn: RefCell::default(),
        pool: RefCell::default(),
        cards: RefCell::default(),
        must_yield: Cell::new(false),
    });
    if let Err(error) = worker.run() {
        worker.tell(StoreStatus::Failed(error));
    }
}

struct Worker {
    scope: DedicatedWorkerGlobalScope,
    /// Por onde as abas pedem o banco umas às outras.
    tabs: BroadcastChannel,
    turn: RefCell<Turn>,
    /// Fica depois de soltar o banco, para abrir de novo sem reinstalar.
    pool: RefCell<Option<OpfsSAHPoolUtil>>,
    /// A pasta do índice, sob a mesma trava.
    cards: RefCell<Option<OpfsSAHPoolUtil>>,
    /// Outra aba pediu o banco enquanto ele abria.
    must_yield: Cell<bool>,
}

/// De quem é a vez entre as abas.
#[derive(Default)]
enum Turn {
    #[default]
    None,
    Waiting(AbortController),
    Opening(Held),
    Mine(Held, Box<Store>),
}

impl Worker {
    fn run(self: &Rc<Self>) -> Result<(), StoreError> {
        let worker = Rc::clone(self);
        let on_message = Closure::<dyn FnMut(MessageEvent)>::new(move |event: MessageEvent| {
            worker.receive(&event.data());
        });
        let on_message = on_message.into_js_value();
        self.scope.set_onmessage(Some(on_message.unchecked_ref()));
        if !locks::are_supported() || !has_sync_files() {
            return Err(StoreError::Unsupported);
        }
        let worker = Rc::clone(self);
        // Nunca solta: é a prova de vida para a página.
        let denied = self.on_denied();
        let alive = move |_| post(&worker.scope, &Notice::Alive);
        locks::queue(&self.scope.name(), None, alive, denied).map_err(|error| broken(&error))?;
        let worker = Rc::clone(self);
        let on_ask = Closure::<dyn FnMut(MessageEvent)>::new(move |_| worker.asked_to_yield());
        self.tabs
            .set_onmessage(Some(on_ask.into_js_value().unchecked_ref()));
        self.wait_turn()
    }

    fn tell(&self, status: StoreStatus) {
        post(&self.scope, &Notice::Status(status));
    }

    /// Um pedido numerado, ou [`TAKE_OVER`].
    fn receive(&self, data: &JsValue) {
        let Some((id, text)) = envelope::open(data) else {
            if data.as_string().as_deref() == Some(TAKE_OVER)
                && let Turn::Waiting(_) = &*self.turn.borrow()
            {
                // O canal não entrega a quem mandou: este worker guarda o lugar dele.
                if let Err(error) = self.tabs.post_message(&TAKE_OVER.into()) {
                    self.tell(StoreStatus::Failed(broken(&error)));
                }
            }
            return;
        };
        let answer = match &mut *self.turn.borrow_mut() {
            Turn::Mine(_, store) => answer(store, &text),
            // A página ainda não sabia que o banco saiu daqui.
            _ => refuse(StoreError::InUse),
        };
        // A página que não recebe a resposta está fechando.
        let _ = self.scope.post_message(&envelope::wrap(id, &answer));
    }

    /// Com os dados do site bloqueados, o navegador nega as travas. Não há outra aba.
    fn on_denied(self: &Rc<Self>) -> impl FnOnce(&JsValue) + 'static {
        let worker = Rc::clone(self);
        move |error| {
            *worker.turn.borrow_mut() = Turn::None;
            worker.tell(StoreStatus::Failed(broken(error)));
        }
    }

    /// Entra na fila das abas. O banco abre quando chegar a vez.
    fn wait_turn(self: &Rc<Self>) -> Result<(), StoreError> {
        let abort = AbortController::new().map_err(|error| broken(&error))?;
        let signal = abort.signal();
        *self.turn.borrow_mut() = Turn::Waiting(abort);
        let worker = Rc::clone(self);
        let granted = move |held| {
            *worker.turn.borrow_mut() = Turn::Opening(held);
            worker.tell(StoreStatus::Opening);
            spawn_local(async move { worker.open().await });
        };
        locks::queue(NAME, Some(&signal), granted, self.on_denied())
            .map_err(|error| broken(&error))?;
        let worker = Rc::clone(self);
        self.after(PATIENCE, move || {
            if let (Turn::Waiting(_), false) = (&*worker.turn.borrow(), signal.aborted()) {
                worker.tell(StoreStatus::InOtherTab(TakeOver::NotAsked));
            }
        });
        Ok(())
    }

    async fn open(self: Rc<Self>) {
        let store = self.open_store().await;
        let Turn::Opening(held) = self.turn.take() else {
            return;
        };
        match store {
            Ok(store) => {
                *self.turn.borrow_mut() = Turn::Mine(held, Box::new(store));
                self.tell(StoreStatus::Ready);
                if self.must_yield.take() {
                    self.yield_store();
                }
            }
            Err(error) => {
                // Outra aba, com outra versão do site, pode conseguir.
                self.close_pool();
                held.release();
                self.tell(StoreStatus::Failed(error));
            }
        }
    }

    async fn open_store(&self) -> Result<Store, StoreError> {
        let opened = self.open_folder(&self.pool, NAME, CAPACITY, OPEN_ATTEMPTS);
        let pool = opened.await.map_err(|error| match error {
            OpfsSAHError::NotSupported => StoreError::Unsupported,
            error if browser_error(&error).is_some_and(|name| is_refusal(&name)) => {
                StoreError::Unsupported
            }
            error => StoreError::Failed(error.to_string()),
        })?;
        sweep_cards(&pool);
        let conn = Connection::open_with_flags_and_vfs(FILE, OpenFlags::default(), NAME)
            .map_err(|error| StoreError::Failed(error.to_string()))?;
        let store = Store::new(conn)?;
        // Antes de avisar que o banco abriu: sem o índice à vista, a página baixaria outro.
        let opened = self.open_folder(&self.cards, CARDS, CARDS_CAPACITY, CARDS_ATTEMPTS);
        Ok(match opened.await {
            Ok(pool) => store.with_cards(CardFolder::new(pool, CARDS)),
            Err(error) => {
                store.without_cards(StoreError::Failed(format!("pasta do índice: {error}")))
            }
        })
    }

    /// Abre a pasta, ou a retoma se este worker já a abriu. Insiste enquanto outro worker
    /// ainda a solta.
    async fn open_folder(
        &self,
        place: &RefCell<Option<OpfsSAHPoolUtil>>,
        name: &str,
        capacity: usize,
        attempts: u32,
    ) -> Result<OpfsSAHPoolUtil, OpfsSAHError> {
        let mut attempt = 0;
        loop {
            let ready = place.borrow().clone();
            let opened = if let Some(pool) = ready {
                pool.resume().await.map(|()| pool)
            } else {
                let config = OpfsSAHPoolCfgBuilder::new()
                    .vfs_name(name)
                    .directory(name)
                    .initial_capacity(capacity)
                    .build();
                install::<WasmOsCallback>(&config, false).await
            };
            attempt += 1;
            match opened {
                Ok(pool) => {
                    *place.borrow_mut() = Some(pool.clone());
                    return Ok(pool);
                }
                Err(error) if attempt == attempts || !is_locked(&error) => return Err(error),
                Err(_) => {}
            }
            let pause = Promise::new(&mut |resolve, _| self.set_timeout(OPEN_PAUSE, &resolve));
            let _ = JsFuture::from(pause).await;
        }
    }

    /// Outra aba pediu o banco. O pedido chega entre dois da página, nunca no meio
    /// de uma gravação.
    fn asked_to_yield(self: &Rc<Self>) {
        let is_waiting = match &*self.turn.borrow() {
            Turn::Mine(..) => false,
            // Sai da frente de quem pediu e volta para o fim da fila.
            Turn::Waiting(abort) => {
                abort.abort();
                true
            }
            Turn::Opening(_) => {
                self.must_yield.set(true);
                return;
            }
            Turn::None => return,
        };
        if is_waiting {
            if let Err(error) = self.wait_turn() {
                self.tell(StoreStatus::Failed(error));
            }
        } else {
            self.yield_store();
        }
    }

    fn yield_store(self: &Rc<Self>) {
        let Turn::Mine(held, store) = self.turn.take() else {
            return;
        };
        drop(store);
        self.close_pool();
        self.tell(StoreStatus::InOtherTab(TakeOver::NotAsked));
        held.release();
        if let Err(error) = self.wait_turn() {
            self.tell(StoreStatus::Failed(error));
        }
    }

    /// Solta os arquivos das duas pastas. Se não der, encerra o worker, que os solta de todo jeito,
    /// e a página abre outro.
    fn close_pool(&self) {
        let mut is_stuck = false;
        for place in [&self.cards, &self.pool] {
            let paused = place.borrow().as_ref().map(OpfsSAHPoolUtil::pause);
            is_stuck |= matches!(paused, Some(Err(_)));
        }
        if is_stuck {
            self.scope.close();
        }
    }

    fn after(&self, wait: i32, work: impl FnOnce() + 'static) {
        let work = Closure::once_into_js(work);
        self.set_timeout(wait, work.unchecked_ref());
    }

    fn set_timeout(&self, wait: i32, work: &Function) {
        let _ = self
            .scope
            .set_timeout_with_callback_and_timeout_and_arguments_0(work, wait);
    }
}

fn post(scope: &DedicatedWorkerGlobalScope, notice: &Notice) {
    if let Ok(text) = serde_json::to_string(notice) {
        let _ = scope.post_message(&text.into());
    }
}

/// Apaga da pasta do banco o índice que versões antigas deixavam nela. O que não sair agora
/// sai na próxima abertura.
fn sweep_cards(pool: &OpfsSAHPoolUtil) {
    for name in pool.names().unwrap_or_default() {
        if name.starts_with(CARDS_PREFIX) {
            let _ = pool.remove(&name);
        }
    }
}

/// O navegador tem o acesso síncrono a arquivo que o SQLite usa?
fn has_sync_files() -> bool {
    let handle = js_sys::Reflect::get(&js_sys::global(), &"FileSystemFileHandle".into())
        .and_then(|class| js_sys::Reflect::get(&class, &"prototype".into()));
    handle.is_ok_and(|handle| {
        js_sys::Reflect::has(&handle, &"createSyncAccessHandle".into()).unwrap_or(false)
    })
}

fn broken(error: &JsValue) -> StoreError {
    match locks::error_name(error) {
        Some(name) if is_refusal(&name) => StoreError::Unsupported,
        _ => StoreError::Failed(format!("{error:?}")),
    }
}

/// O navegador recusa guardar dados do site, como em algumas janelas anônimas?
fn is_refusal(name: &str) -> bool {
    name == "SecurityError" || name == "NotAllowedError"
}

/// O arquivo está aberto por outro worker?
fn is_locked(error: &OpfsSAHError) -> bool {
    browser_error(error).is_some_and(|name| name == "NoModificationAllowedError")
}

fn browser_error(error: &OpfsSAHError) -> Option<String> {
    match error {
        OpfsSAHError::Opfs { value, .. } => locks::error_name(value),
        _ => None,
    }
}
