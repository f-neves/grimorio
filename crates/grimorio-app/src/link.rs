//! O lado da página: manda os pedidos à casca e acompanha o estado do banco.

use std::cell::RefCell;
use std::fmt;
use std::pin::Pin;
use std::rc::Rc;

use grimorio_app::opening::{Attempt, Opening};
use grimorio_calls::{Remote, Transport};
use grimorio_core::storage::{StoreAccess, StoreError, StoreStatus};
use js_sys::{Function, JSON, Object, Promise, Reflect};
use serde::de::DeserializeOwned;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::JsValue;
use wasm_bindgen_futures::{JsFuture, spawn_local};

/// Abre o banco. As duas metades são da mesma ligação: as interfaces do núcleo e
/// o estado do banco.
pub(crate) fn open() -> (Remote<Link>, Link) {
    let (opening, first) = Opening::start();
    let link = Link(Rc::new(Inner {
        opening: RefCell::new(opening),
        watchers: RefCell::default(),
    }));
    link.start(first);
    (Remote(link.clone()), link)
}

/// A ligação da página com a thread do banco.
#[derive(Clone)]
pub(crate) struct Link(Rc<Inner>);

struct Inner {
    opening: RefCell<Opening>,
    watchers: RefCell<Vec<Watcher>>,
}

type Watcher = Rc<dyn Fn(StoreStatus)>;

impl fmt::Debug for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Link").field(&self.0.opening).finish()
    }
}

impl Link {
    fn start(&self, attempt: Attempt) {
        let opened = invoke("store_open", &JsValue::UNDEFINED);
        let link = self.clone();
        spawn_local(async move {
            let status = match opened.await {
                Ok(status) => read(&status).unwrap_or_else(StoreStatus::Failed),
                Err(error) => StoreStatus::Failed(error),
            };
            link.change(|opening| opening.answered(attempt, status));
        });
    }

    fn reopen(&self) {
        if let Some(attempt) = self.change(Opening::reopen) {
            self.start(attempt);
        }
    }

    /// Mexe no estado e avisa a tela, se ele mudou.
    fn change<T>(&self, step: impl FnOnce(&mut Opening) -> T) -> T {
        let before = self.status();
        let done = step(&mut self.0.opening.borrow_mut());
        let status = self.status();
        if status != before {
            let watchers = self.0.watchers.borrow().clone();
            for changed in watchers {
                changed(status.clone());
            }
        }
        done
    }
}

impl Transport for Link {
    fn send(&self, call: String) -> Pin<Box<dyn Future<Output = Result<String, StoreError>>>> {
        // Quem pede de novo depois de uma falha quer outra tentativa de abrir.
        if let StoreStatus::Failed(_) = self.status() {
            self.reopen();
        }
        // Sai agora, e não quando a tela esperar: a ordem é a dos pedidos.
        let answer = ask_bank("store_call", call);
        let link = self.clone();
        Box::pin(async move {
            let answer = answer.await;
            if answer == Err(StoreError::Interrupted) {
                // A casca abre de novo sozinha. O estado passa por `Opening`, e a tela relê.
                link.reopen();
            }
            answer
        })
    }
}

/// Manda já um pedido a um dos bancos, e devolve a espera pela resposta, os dois em texto.
pub(crate) fn ask_bank(
    command: &str,
    call: String,
) -> impl Future<Output = Result<String, StoreError>> + use<> {
    let args = Object::new();
    let _ = Reflect::set(&args, &"call".into(), &call.into());
    let answer = invoke(command, &args);
    async move { answer.await?.as_string().ok_or_else(|| broken("sem texto")) }
}

impl StoreAccess for Link {
    fn status(&self) -> StoreStatus {
        self.0.opening.borrow().status().clone()
    }

    fn watch(&self, changed: Box<dyn Fn(StoreStatus)>) {
        self.0.watchers.borrow_mut().push(changed.into());
    }

    /// No aplicativo não há outra aba.
    fn take_over(&self) {}

    fn retry(&self) {
        if let Some(attempt) = self.change(Opening::retry) {
            self.start(attempt);
        }
    }
}

/// Manda o comando já, e devolve a espera pela resposta.
pub(crate) fn invoke(
    command: &str,
    args: &JsValue,
) -> impl Future<Output = Result<JsValue, StoreError>> + use<> {
    let sent = send(command, args);
    async move {
        let answer = match sent {
            Ok(answer) => JsFuture::from(answer).await,
            Err(error) => Err(error),
        };
        answer.map_err(|error| read(&error).unwrap_or_else(|_| broken(&format!("{error:?}"))))
    }
}

pub(crate) fn send(command: &str, args: &JsValue) -> Result<Promise, JsValue> {
    let (tauri, invoke) = shell("invoke")?;
    invoke.call2(&tauri, &command.into(), args)?.dyn_into()
}

/// Uma função do que o Tauri põe na página, e o objeto dela.
pub(crate) fn shell(name: &str) -> Result<(JsValue, Function), JsValue> {
    let tauri = Reflect::get(&js_sys::global(), &"__TAURI_INTERNALS__".into())?;
    let function = Reflect::get(&tauri, &name.into())?.dyn_into()?;
    Ok((tauri, function))
}

/// O que a casca mandou com os tipos do núcleo.
pub(crate) fn read<T: DeserializeOwned>(value: &JsValue) -> Result<T, StoreError> {
    let text = JSON::stringify(value)
        .ok()
        .and_then(|text| text.as_string());
    serde_json::from_str(&text.unwrap_or_default()).map_err(|error| broken(&error.to_string()))
}

fn broken(detail: &str) -> StoreError {
    StoreError::Failed(format!("mensagem da casca: {detail}"))
}
