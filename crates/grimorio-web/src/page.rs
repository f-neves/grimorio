//! O lado da página: abre o worker, manda os pedidos e acompanha o estado do
//! banco.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::pin::Pin;
use std::rc::Rc;

use grimorio_calls::{Remote, Transport};
use grimorio_core::storage::{StoreAccess, StoreError, StoreStatus, TakeOver};
use js_sys::Array;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::{Closure, JsValue};
use web_sys::{ErrorEvent, MessageEvent, Worker, WorkerOptions};

use crate::desk::{Desk, Falls, Numbered};
use crate::locks::{self, Held};
use crate::{Notice, PROTOCOL, TAKE_OVER};

/// O arquivo que carrega o worker, na raiz do site.
const SCRIPT: &str = "/store-worker-loader.js";
/// Quanto esperar a outra aba, que pode estar congelada em segundo plano.
const TAKE_OVER_WAIT: i32 = 5_000;
/// Quanto a abertura pode ficar sem dar notícia. Desfazer uma gravação grande com o
/// disco ocupado já levou 87 s: cortar antes só faria começar de novo.
const OPENING_WAIT: i32 = 120_000;

/// Abre o banco. As duas metades são da mesma ligação: as interfaces do núcleo e
/// o estado do banco.
pub fn open() -> (Remote<Link>, Link) {
    let link = Link(Rc::new(Inner::default()));
    link.start();
    (Remote(link.clone()), link)
}

/// A ligação da página com o worker.
#[derive(Clone)]
pub struct Link(Rc<Inner>);

#[derive(Default)]
struct Inner {
    desk: RefCell<Desk>,
    running: RefCell<Option<Running>>,
    /// Quantos workers já houve. Aviso de um anterior não vale.
    born: Cell<u32>,
    /// O worker de agora já disse de que montagem é.
    has_greeted: Cell<bool>,
    /// Quantas notícias da abertura já houve.
    news: Cell<u32>,
    falls: RefCell<Falls>,
    watchers: RefCell<Vec<Watcher>>,
}

type Watcher = Rc<dyn Fn(StoreStatus)>;

/// O worker de agora, com quem o escuta.
struct Running {
    worker: Worker,
    name: String,
    _on_message: Closure<dyn FnMut(MessageEvent)>,
    _on_error: Closure<dyn FnMut(JsValue)>,
}

impl fmt::Debug for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Link").field(&self.0.desk).finish()
    }
}

impl Link {
    fn start(&self) {
        let born = self.0.born.get() + 1;
        self.0.born.set(born);
        self.0.has_greeted.set(false);
        if let Err(error) = self.run(born) {
            self.fail(format!("o worker não abriu: {error:?}"));
        }
        self.expect_the_opening();
    }

    fn run(&self, born: u32) -> Result<(), JsValue> {
        // O nome é da trava que diz se este worker vive, e não pode se repetir
        // em outra aba.
        let name = format!(
            "grimorio-worker-{}-{}",
            js_sys::Date::now(),
            js_sys::Math::random()
        );
        let options = WorkerOptions::new();
        options.set_name(&name);
        let worker = Worker::new_with_options(SCRIPT, &options)?;
        let link = self.clone();
        let on_message = Closure::new(move |event: MessageEvent| {
            if link.0.born.get() == born {
                link.receive(&event.data());
            }
        });
        let link = self.clone();
        let on_error = Closure::new(move |event: JsValue| {
            // Quando o arquivo nem baixa, o evento vem sem mensagem.
            let detail = event.dyn_ref().map(ErrorEvent::message);
            link.died(
                born,
                &detail.unwrap_or_else(|| "o arquivo não carregou".into()),
            );
        });
        worker.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
        worker.set_onerror(Some(on_error.as_ref().unchecked_ref()));
        *self.0.running.borrow_mut() = Some(Running {
            worker,
            name,
            _on_message: on_message,
            _on_error: on_error,
        });
        Ok(())
    }

    /// Mensagem do worker: a resposta de um pedido ou um [`Notice`].
    fn receive(&self, data: &JsValue) {
        if let Some(answer) = data.dyn_ref::<Array>() {
            if let (Some(id), Some(text)) = (number(&answer.get(0)), answer.get(1).as_string()) {
                self.0.desk.borrow_mut().answer(id, text);
            }
            return;
        }
        let notice = data.as_string().unwrap_or_default();
        let notice = serde_json::from_str(&notice);
        let is_ours = match &notice {
            Ok(Notice::Hello(protocol)) => protocol == PROTOCOL,
            // O carregador só avisa que não deu.
            Ok(Notice::Broken(_)) => true,
            _ => self.0.has_greeted.get(),
        };
        if !is_ours {
            self.fail("a página e o banco são de versões diferentes: recarregue a página".into());
            return;
        }
        match notice {
            Ok(Notice::Hello(_)) => self.0.has_greeted.set(true),
            Ok(Notice::Alive) => self.watch_life(),
            Ok(Notice::Status(status)) => self.set_status(&status),
            Ok(Notice::Broken(detail)) => self.died(self.0.born.get(), &detail),
            Err(error) => self.died(self.0.born.get(), &error.to_string()),
        }
        self.expect_the_opening();
    }

    /// Entra na fila da trava do worker: só chega a vez quando ele morre, mesmo
    /// sem avisar.
    fn watch_life(&self) {
        let born = self.0.born.get();
        let name = self.0.running.borrow().as_ref().map(|r| r.name.clone());
        let Some(name) = name else { return };
        let link = self.clone();
        let ended = move |held: Held| {
            held.release();
            link.died(born, "o navegador encerrou o worker");
        };
        let link = self.clone();
        let denied = move |error: &JsValue| link.died(born, &format!("{error:?}"));
        let queued = locks::queue(&name, None, ended, denied);
        if let Err(error) = queued {
            self.fail(format!("travas do navegador: {error:?}"));
        }
    }

    /// O worker que já tinha se entendido com o banco é trocado por outro. O que
    /// cai enquanto abre não, nem o que cai várias vezes seguidas: cairia de novo.
    fn died(&self, born: u32, detail: &str) {
        if self.0.born.get() != born || self.0.running.borrow().is_none() {
            return;
        }
        self.stop();
        self.0.desk.borrow_mut().interrupt();
        let was_opening = *self.0.desk.borrow().status() == StoreStatus::Opening;
        if was_opening || !self.0.falls.borrow_mut().may_restart(js_sys::Date::now()) {
            self.fail(format!("o worker caiu: {detail}"));
        } else {
            self.restart();
        }
    }

    fn restart(&self) {
        self.set_status(&StoreStatus::Opening);
        self.start();
    }

    fn fail(&self, detail: String) {
        self.stop();
        self.set_status(&StoreStatus::Failed(StoreError::Failed(detail)));
    }

    fn stop(&self) {
        if let Some(running) = self.0.running.borrow_mut().take() {
            running.worker.terminate();
        }
    }

    fn set_status(&self, status: &StoreStatus) {
        let (has_changed, calls) = {
            let mut desk = self.0.desk.borrow_mut();
            let has_changed = desk.status() != status;
            (has_changed, desk.set_status(status.clone()))
        };
        for call in calls {
            self.post(call);
        }
        if has_changed {
            let watchers = self.0.watchers.borrow().clone();
            for changed in watchers {
                changed(status.clone());
            }
        }
    }

    fn post(&self, (id, call): Numbered) {
        let message = Array::of2(&id.into(), &call.into());
        self.tell(&message);
    }

    fn tell(&self, message: &JsValue) {
        let running = self.0.running.borrow();
        if let Some(Err(error)) = running.as_ref().map(|r| r.worker.post_message(message)) {
            leptos::logging::error!("mensagem para o banco: {error:?}");
        }
    }

    /// Passado o tempo, se a outra aba ainda não soltou o banco, é porque não vai.
    fn expect_the_other_tab(&self) {
        let link = self.clone();
        after(TAKE_OVER_WAIT, move || {
            if link.status() == StoreStatus::InOtherTab(TakeOver::Asked) {
                link.set_status(&StoreStatus::InOtherTab(TakeOver::NoAnswer));
            }
        });
    }

    /// Abertura que para de dar notícia não vai terminar, e há pedidos esperando por
    /// ela.
    fn expect_the_opening(&self) {
        let news = self.0.news.get().wrapping_add(1);
        self.0.news.set(news);
        if self.status() != StoreStatus::Opening {
            return;
        }
        let link = self.clone();
        after(OPENING_WAIT, move || {
            if link.0.news.get() == news && link.status() == StoreStatus::Opening {
                link.fail("o banco não terminou de abrir".into());
            }
        });
    }
}

fn after(wait: i32, work: impl FnOnce() + 'static) {
    let work = Closure::once_into_js(work);
    if let Some(window) = web_sys::window() {
        let _ = window
            .set_timeout_with_callback_and_timeout_and_arguments_0(work.unchecked_ref(), wait);
    }
}

impl Transport for Link {
    fn send(&self, call: String) -> Pin<Box<dyn Future<Output = Result<String, StoreError>>>> {
        let (answer, sent) = self.0.desk.borrow_mut().ask(call);
        if let Some(sent) = sent {
            self.post(sent);
        }
        Box::pin(async move { answer.await.unwrap_or(Err(StoreError::Interrupted)) })
    }
}

impl StoreAccess for Link {
    fn status(&self) -> StoreStatus {
        self.0.desk.borrow().status().clone()
    }

    fn watch(&self, changed: Box<dyn Fn(StoreStatus)>) {
        self.0.watchers.borrow_mut().push(changed.into());
    }

    fn take_over(&self) {
        let status = self.status();
        if let StoreStatus::InOtherTab(TakeOver::NotAsked | TakeOver::NoAnswer) = status {
            self.set_status(&StoreStatus::InOtherTab(TakeOver::Asked));
            self.tell(&TAKE_OVER.into());
            self.expect_the_other_tab();
        }
    }

    fn retry(&self) {
        if let StoreStatus::Failed(_) | StoreStatus::Opening = self.status() {
            self.stop();
            self.0.falls.take();
            self.restart();
        }
    }
}

fn number(value: &JsValue) -> Option<u32> {
    // O número saiu daqui mesmo, de um `u32`.
    value
        .as_f64()
        .and_then(|value| format!("{value}").parse().ok())
}
