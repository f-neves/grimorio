//! A rede e o relógio da página, no navegador e no `WebView` do aplicativo.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use grimorio_core::search::{CardIndex, Search};
use grimorio_core::storage::{StoreAccess, StoreStatus};
use js_sys::{Promise, Reflect, Uint8Array};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{
    AbortController, Headers, ReadableStreamDefaultReader, RequestInit, Response, Window,
};

use crate::client::{Answer, Request, Unreachable, Web};
use crate::index::{IndexSite, RefreshError, refresh_index};

/// Tempo para a resposta inteira chegar.
const TIMEOUT: Duration = Duration::from_secs(12);
/// No índice de nomes, que é grande, o prazo é entre um pedaço e o seguinte: a rede lenta
/// chega ao fim, e a que parou é abandonada.
const STALL: Duration = Duration::from_secs(30);

/// O `fetch` da página.
#[derive(Debug, Clone, Copy, Default)]
pub struct Fetch;

impl Web for Fetch {
    fn send(&self, request: Request) -> Search<Result<Answer, Unreachable>> {
        Box::pin(async move { send(request).await.ok_or(Unreachable) })
    }

    fn wait(&self, time: Duration) -> Search<()> {
        Box::pin(async move {
            if let Some(window) = web_sys::window() {
                let timer = Promise::new(&mut |done, _| {
                    let _ = window
                        .set_timeout_with_callback_and_timeout_and_arguments_0(&done, millis(time));
                });
                let _ = JsFuture::from(timer).await;
            }
        })
    }

    fn now(&self) -> Duration {
        let clock = web_sys::window().and_then(|window| window.performance());
        let now = clock.map_or(0.0, |clock| clock.now());
        Duration::try_from_secs_f64(now / 1000.0).unwrap_or_default()
    }
}

/// Para cima: acordar antes da hora só faria esperar de novo.
fn millis(time: Duration) -> i32 {
    i32::try_from(time.as_micros().div_ceil(1000)).unwrap_or(i32::MAX)
}

/// Abandona o pedido quando sai de cena: a resposta foi largada ou o prazo passou.
struct Abort {
    controller: AbortController,
    window: Window,
    limit: Duration,
    timer: i32,
    on_time: Closure<dyn FnMut()>,
}

impl Abort {
    fn new(window: &Window, limit: Duration) -> Option<Self> {
        let controller = AbortController::new().ok()?;
        let late = controller.clone();
        let on_time = Closure::<dyn FnMut()>::new(move || late.abort());
        let timer = start(window, &on_time, limit)?;
        Some(Self {
            controller,
            window: window.clone(),
            limit,
            timer,
            on_time,
        })
    }

    /// O prazo recomeça.
    fn restart(&mut self) -> Option<()> {
        self.window.clear_timeout_with_handle(self.timer);
        self.timer = start(&self.window, &self.on_time, self.limit)?;
        Some(())
    }
}

fn start(window: &Window, on_time: &Closure<dyn FnMut()>, limit: Duration) -> Option<i32> {
    let work = on_time.as_ref().unchecked_ref();
    let timer = window.set_timeout_with_callback_and_timeout_and_arguments_0(work, millis(limit));
    timer.ok()
}

impl Drop for Abort {
    fn drop(&mut self) {
        self.window.clear_timeout_with_handle(self.timer);
        self.controller.abort();
    }
}

async fn send(request: Request) -> Option<Answer> {
    let window = web_sys::window()?;
    let abort = Abort::new(&window, TIMEOUT)?;
    let headers = Headers::new().ok()?;
    headers.set("Accept", "application/json").ok()?;
    let init = RequestInit::new();
    init.set_signal(Some(&abort.controller.signal()));
    if let Some(body) = &request.body {
        init.set_method("POST");
        headers.set("Content-Type", "application/json").ok()?;
        init.set_body(&JsValue::from_str(body));
    }
    init.set_headers(&headers);
    let response = JsFuture::from(window.fetch_with_str_and_init(&request.url, &init));
    let response: Response = response.await.ok()?.dyn_into().ok()?;
    let retry_after = response.headers().get("Retry-After").ok().flatten();
    let retry_after = retry_after.and_then(|seconds| seconds.trim().parse().ok());
    let text = JsFuture::from(response.text().ok()?).await.ok()?;
    Some(Answer {
        status: response.status(),
        retry_after: retry_after.map(Duration::from_secs),
        text: text.as_string()?,
    })
}

/// O índice de nomes publicado numa pasta do site.
#[derive(Debug, Clone)]
pub struct FetchIndex(String);

impl FetchIndex {
    /// O endereço da pasta, com a barra no fim.
    pub fn new(folder: &str) -> Self {
        Self(folder.to_owned())
    }
}

impl IndexSite for FetchIndex {
    fn download(&self, name: &str) -> Search<Result<Vec<u8>, Unreachable>> {
        let url = format!("{}{name}", self.0);
        Box::pin(async move { download(&url).await.ok_or(Unreachable) })
    }
}

async fn download(url: &str) -> Option<Vec<u8>> {
    let window = web_sys::window()?;
    let mut abort = Abort::new(&window, STALL)?;
    let init = RequestInit::new();
    init.set_signal(Some(&abort.controller.signal()));
    let response = JsFuture::from(window.fetch_with_str_and_init(url, &init));
    let response: Response = response.await.ok()?.dyn_into().ok()?;
    if !response.ok() {
        return None;
    }
    let reader = response.body()?.get_reader();
    let reader: ReadableStreamDefaultReader = reader.dyn_into().ok()?;
    let mut bytes = Vec::new();
    loop {
        abort.restart()?;
        let part = JsFuture::from(reader.read()).await.ok()?;
        if Reflect::get(&part, &"done".into()).ok()?.is_truthy() {
            return Some(bytes);
        }
        let part: Uint8Array = Reflect::get(&part, &"value".into()).ok()?.dyn_into().ok()?;
        bytes.extend(part.to_vec());
    }
}

/// Confere o índice de nomes cada vez que o banco abre, sem ninguém esperar por isso.
/// `failed` recebe o motivo de não ter trocado, para o console.
pub fn keep_index_fresh(
    access: &dyn StoreAccess,
    site: Rc<dyn IndexSite>,
    index: Rc<dyn CardIndex>,
    failed: impl Fn(RefreshError) + 'static,
) {
    let failed = Rc::new(failed);
    let is_running = Rc::new(Cell::new(false));
    let check = move |status: StoreStatus| {
        if status != StoreStatus::Ready || is_running.replace(true) {
            return;
        }
        let (site, index) = (site.clone(), index.clone());
        let (failed, is_running) = (failed.clone(), is_running.clone());
        spawn_local(async move {
            if let Err(error) = refresh_index(&*site, &*index).await {
                failed(error);
            }
            is_running.set(false);
        });
    };
    check(access.status());
    access.watch(Box::new(check));
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

    use super::{Fetch, FetchIndex};
    use crate::client::{Request, Unreachable, Web};
    use crate::index::IndexSite;

    wasm_bindgen_test_configure!(run_in_browser);

    fn get(url: &str) -> Request {
        Request {
            url: url.to_owned(),
            body: None,
        }
    }

    #[wasm_bindgen_test]
    async fn an_answer_arrives() {
        let answer = Fetch.send(get("data:application/json,{\"a\":1}")).await;
        let answer = answer.map(|answer| (answer.status, answer.text));
        assert_eq!(answer, Ok((200, "{\"a\":1}".to_owned())));
    }

    #[wasm_bindgen_test]
    async fn a_file_arrives_in_bytes() {
        let site = FetchIndex::new("data:application/octet-stream;base64,");
        assert_eq!(site.download("AP8Q").await, Ok(vec![0, 255, 16]));
        let nowhere = FetchIndex::new("http://127.0.0.1:1/");
        assert_eq!(nowhere.download("cartas-1.json").await, Err(Unreachable));
    }

    #[wasm_bindgen_test]
    async fn nobody_answers() {
        let answer = Fetch.send(get("http://127.0.0.1:1/")).await;
        assert_eq!(answer, Err(Unreachable));
        // Largada no meio.
        drop(Fetch.send(get("http://127.0.0.1:1/")));
    }

    #[wasm_bindgen_test]
    async fn the_clock_walks() {
        let before = Fetch.now();
        Fetch.wait(Duration::from_millis(50)).await;
        let slept = Fetch.now().saturating_sub(before);
        assert!((49..1000).contains(&slept.as_millis()), "{slept:?}");
    }
}
