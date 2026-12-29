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
    AbortController, Headers, ReadableStreamDefaultReader, ReferrerPolicy, RequestCredentials,
    RequestInit, Response, Window,
};

use crate::client::{Answer, Request, Unreachable, Web};
use crate::index::{IndexSite, RefreshError, refresh_index};
use crate::prints::{Missed, PrintSite};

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

/// Os índices publicados numa pasta do site.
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
        Box::pin(async move {
            let file = download(&url, &RequestInit::new(), &|_| ()).await;
            file.map_err(|_| Unreachable)
        })
    }
}

/// O aplicativo pede a outra origem: vai o endereço, e nada de quem pede.
impl PrintSite for FetchIndex {
    fn download(&self, name: &str, got: Box<dyn Fn(u32)>) -> Search<Result<Vec<u8>, Missed>> {
        let url = format!("{}{name}", self.0);
        Box::pin(async move {
            let init = RequestInit::new();
            init.set_credentials(RequestCredentials::Omit);
            init.set_referrer_policy(ReferrerPolicy::NoReferrer);
            download(&url, &init, &*got).await
        })
    }
}

async fn download(url: &str, init: &RequestInit, got: &dyn Fn(u32)) -> Result<Vec<u8>, Missed> {
    let bytes = try_download(url, init, got).await;
    bytes.unwrap_or(Err(Missed::Unreachable))
}

/// `None` se a rede falhou.
async fn try_download(
    url: &str,
    init: &RequestInit,
    got: &dyn Fn(u32),
) -> Option<Result<Vec<u8>, Missed>> {
    let window = web_sys::window()?;
    let mut abort = Abort::new(&window, STALL)?;
    init.set_signal(Some(&abort.controller.signal()));
    let response = JsFuture::from(window.fetch_with_str_and_init(url, init));
    let response: Response = response.await.ok()?.dyn_into().ok()?;
    if response.status() == 404 {
        return Some(Err(Missed::NotThere));
    }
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
            return Some(Ok(bytes));
        }
        let part: Uint8Array = Reflect::get(&part, &"value".into()).ok()?.dyn_into().ok()?;
        bytes.extend(part.to_vec());
        got(u32::try_from(bytes.len()).unwrap_or(u32::MAX));
    }
}

/// Confere o índice de nomes cada vez que o banco abre, sem ninguém esperar por isso. Se o
/// banco foi para outra aba e voltou durante um download, o que tinha chegado se perdeu:
/// quando esse download falha, começa outro.
/// `failed` recebe o motivo de não ter trocado, para o console.
pub fn keep_index_fresh(
    access: &dyn StoreAccess,
    site: Rc<dyn IndexSite>,
    index: Rc<dyn CardIndex>,
    failed: impl Fn(RefreshError) + 'static,
) {
    let failed = Rc::new(failed);
    let is_running = Rc::new(Cell::new(false));
    let has_reopened = Rc::new(Cell::new(false));
    let check = move |status: StoreStatus| {
        if status != StoreStatus::Ready {
            return;
        }
        if is_running.replace(true) {
            has_reopened.set(true);
            return;
        }
        let (site, index) = (site.clone(), index.clone());
        let (failed, is_running) = (failed.clone(), is_running.clone());
        let has_reopened = has_reopened.clone();
        spawn_local(async move {
            loop {
                has_reopened.set(false);
                let Err(error) = refresh_index(&*site, &*index).await else {
                    break;
                };
                failed(error);
                if !has_reopened.get() {
                    break;
                }
            }
            is_running.set(false);
        });
    };
    check(access.status());
    access.watch(Box::new(check));
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::time::Duration;

    use grimorio_core::decks::Printing;
    use grimorio_core::search::{CardIndex, IndexFile, IndexState, Listed, Search};
    use grimorio_core::storage::{Reply, StoreAccess, StoreError, StoreStatus};
    use js_sys::Reflect;
    use wasm_bindgen::prelude::JsValue;
    use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

    use super::{Fetch, FetchIndex, keep_index_fresh};
    use crate::client::{Request, Unreachable, Web};
    use crate::index::IndexSite;
    use crate::prints::{Missed, PrintSite};

    wasm_bindgen_test_configure!(run_in_browser);

    /// O servidor de mentira.
    const SERVER: Option<&str> = option_env!("GRIMORIO_FAKE_ACCOUNT");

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
        assert_eq!(
            IndexSite::download(&site, "AP8Q").await,
            Ok(vec![0, 255, 16])
        );
        let nowhere = FetchIndex::new("http://127.0.0.1:1/");
        assert_eq!(
            IndexSite::download(&nowhere, "cartas-1.json").await,
            Err(Unreachable)
        );
        let missed = PrintSite::download(&nowhere, "impressoes-3.json", Box::new(|_| ())).await;
        assert_eq!(missed, Err(Missed::Unreachable));
    }

    /// Contra o `tools/ci/account.mjs`, que diz o endereço na montagem. Ele devolve o que chegou
    /// além do que o navegador manda em todo pedido.
    #[wasm_bindgen_test]
    #[ignore = "precisa do servidor de mentira"]
    async fn the_prints_are_asked_for_without_saying_who_asks() {
        let window = web_sys::window().unwrap();
        // O biscoito não olha a porta: iria ao servidor, se o pedido deixasse.
        let page = window.document().unwrap();
        let cookie = JsValue::from_str("quem=ana");
        Reflect::set(&page, &"cookie".into(), &cookie).unwrap();
        let site = FetchIndex::new(&format!("{}/", SERVER.unwrap()));
        let got = Rc::new(Cell::new(0));
        let count = got.clone();
        let count = Box::new(move |bytes| count.set(bytes));
        let answer = PrintSite::download(&site, "impressoes-3.json", count).await;
        let answer = String::from_utf8(answer.unwrap()).unwrap();
        assert_eq!(answer, "GET /impressoes-3.json sem mais nada");
        assert_eq!(got.get(), 36);
        let nothing = PrintSite::download(&site, "impressoes-9.json", Box::new(|_| ())).await;
        assert_eq!(nothing, Err(Missed::NotThere));
    }

    #[wasm_bindgen_test]
    async fn nobody_answers() {
        let answer = Fetch.send(get("http://127.0.0.1:1/")).await;
        assert_eq!(answer, Err(Unreachable));
        // Largada no meio.
        drop(Fetch.send(get("http://127.0.0.1:1/")));
    }

    type Watcher = Box<dyn Fn(StoreStatus)>;

    /// O banco, visto da página: abre, vai para outra aba e volta.
    #[derive(Default)]
    struct Device {
        watchers: RefCell<Vec<Watcher>>,
        /// Quantos pedaços ainda se perdem, com o banco indo e voltando.
        to_lose: Cell<u32>,
        begun: Cell<u32>,
        is_finished: Cell<bool>,
    }

    impl StoreAccess for Device {
        fn status(&self) -> StoreStatus {
            StoreStatus::Opening
        }

        fn watch(&self, changed: Watcher) {
            self.watchers.borrow_mut().push(changed);
        }

        fn take_over(&self) {}

        fn retry(&self) {}
    }

    impl Device {
        fn opens(&self) {
            for changed in &*self.watchers.borrow() {
                changed(StoreStatus::Ready);
            }
        }
    }

    impl CardIndex for Device {
        fn state(&self) -> Reply<Option<IndexState>> {
            Box::pin(async { Ok(None) })
        }

        fn containing(&self, _: String, _: u32) -> Reply<Vec<Printing>> {
            Box::pin(async { Ok(Vec::new()) })
        }

        fn named(&self, _: String) -> Reply<Vec<Printing>> {
            Box::pin(async { Ok(Vec::new()) })
        }

        fn by_names(&self, _: Vec<String>) -> Reply<Vec<Vec<Listed>>> {
            Box::pin(async { Ok(Vec::new()) })
        }

        fn begin(&self, _: IndexFile) -> Reply<()> {
            self.begun.set(self.begun.get() + 1);
            Box::pin(async { Ok(()) })
        }

        fn append(&self, _: String) -> Reply<()> {
            let left = self.to_lose.get();
            if left == 0 {
                return Box::pin(async { Ok(()) });
            }
            self.to_lose.set(left - 1);
            self.opens();
            Box::pin(async { Err(StoreError::InUse) })
        }

        fn finish(&self) -> Reply<()> {
            self.is_finished.set(true);
            Box::pin(async { Ok(()) })
        }
    }

    struct Site;

    impl IndexSite for Site {
        fn download(&self, _: &str) -> Search<Result<Vec<u8>, Unreachable>> {
            let manifest = br#"{"format": 1, "updated_at": "2026-12-22", "sha256": "01",
                "file": "cartas-01.db.gz", "opened_bytes": 9}"#;
            Box::pin(async move { Ok(manifest.to_vec()) })
        }
    }

    #[wasm_bindgen_test]
    async fn a_store_that_comes_back_gets_the_index() {
        let device = Rc::new(Device::default());
        device.to_lose.set(2);
        let failures = Rc::new(Cell::new(0));
        let count = failures.clone();
        keep_index_fresh(&*device, Rc::new(Site), device.clone(), move |_| {
            count.set(count.get() + 1);
        });
        Fetch.wait(Duration::from_millis(20)).await;
        assert_eq!(device.begun.get(), 0);

        device.opens();
        Fetch.wait(Duration::from_millis(100)).await;
        assert!(device.is_finished.get());
        assert_eq!((device.begun.get(), failures.get()), (3, 2));

        // O que falha com o banco parado no lugar espera a próxima abertura.
        let nowhere = Rc::new(FetchIndex::new("http://127.0.0.1:1/"));
        let count = Rc::new(Cell::new(0));
        let failures = count.clone();
        let device = Rc::new(Device::default());
        keep_index_fresh(&*device, nowhere, device.clone(), move |_| {
            count.set(count.get() + 1);
        });
        device.opens();
        Fetch.wait(Duration::from_millis(500)).await;
        assert_eq!(failures.get(), 1);
    }

    #[wasm_bindgen_test]
    async fn the_clock_walks() {
        let before = Fetch.now();
        Fetch.wait(Duration::from_millis(50)).await;
        let slept = Fetch.now().saturating_sub(before);
        assert!((49..1000).contains(&slept.as_millis()), "{slept:?}");
    }
}
