//! A rede, o relógio e o `localStorage` da página, no navegador e no `WebView` do aplicativo.

use std::time::Duration;

use js_sys::{Date, Promise, Reflect, Uint8Array};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    AbortController, Headers, ReadableStreamDefaultReader, ReferrerPolicy, RequestCache,
    RequestCredentials, RequestInit, RequestRedirect, Window,
};

use crate::{Method, Pending, Request, Response, SessionStorage, Transport, Unanswered};

/// Entre um pedaço da resposta e o seguinte: a rede lenta chega ao fim, e a que parou é
/// abandonada.
const STALL: Duration = Duration::from_secs(20);
/// Bytes de uma resposta. Mil linhas de coleção têm menos de 1 MB; as anotações de um deck
/// não têm limite.
const MOST_BYTES: usize = 16 * 1024 * 1024;

/// O `fetch` da página.
#[derive(Debug, Clone, Copy, Default)]
pub struct Fetch;

impl Transport for Fetch {
    fn send(&self, request: Request) -> Pending<Result<Response, Unanswered>> {
        Box::pin(send(request, MOST_BYTES, STALL))
    }

    fn wait(&self, time: Duration) -> Pending<()> {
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
        Duration::try_from_secs_f64(Date::now() / 1000.0).unwrap_or_default()
    }
}

fn millis(time: Duration) -> i32 {
    i32::try_from(time.as_millis()).unwrap_or(i32::MAX)
}

/// Abandona o pedido quando sai de cena: a resposta foi largada ou o prazo passou.
struct Abort {
    controller: AbortController,
    window: Window,
    stall: Duration,
    timer: i32,
    on_time: Closure<dyn FnMut()>,
}

impl Abort {
    fn new(window: &Window, stall: Duration) -> Option<Self> {
        let controller = AbortController::new().ok()?;
        let late = controller.clone();
        let on_time = Closure::<dyn FnMut()>::new(move || late.abort());
        let timer = start(window, stall, &on_time)?;
        Some(Self {
            controller,
            window: window.clone(),
            stall,
            timer,
            on_time,
        })
    }

    /// O prazo recomeça.
    fn restart(&mut self) -> Option<()> {
        self.window.clear_timeout_with_handle(self.timer);
        self.timer = start(&self.window, self.stall, &self.on_time)?;
        Some(())
    }
}

fn start(window: &Window, stall: Duration, on_time: &Closure<dyn FnMut()>) -> Option<i32> {
    let work = on_time.as_ref().unchecked_ref();
    let timer = window.set_timeout_with_callback_and_timeout_and_arguments_0(work, millis(stall));
    timer.ok()
}

impl Drop for Abort {
    fn drop(&mut self) {
        self.window.clear_timeout_with_handle(self.timer);
        self.controller.abort();
    }
}

async fn send(request: Request, most: usize, stall: Duration) -> Result<Response, Unanswered> {
    let answer = receive(request, most, stall).await;
    answer.ok_or(Unanswered::Offline)?.ok_or(Unanswered::TooBig)
}

/// `None` por fora, sem resposta; por dentro, grande demais.
async fn receive(request: Request, most: usize, stall: Duration) -> Option<Option<Response>> {
    let window = web_sys::window()?;
    let mut abort = Abort::new(&window, stall)?;
    let headers = Headers::new().ok()?;
    for (name, value) in &request.headers {
        headers.set(name, value).ok()?;
    }
    let init = RequestInit::new();
    init.set_method(match request.method {
        Method::Get => "GET",
        Method::Post => "POST",
    });
    init.set_headers(&headers);
    if let Some(body) = &request.body {
        init.set_body(&JsValue::from_str(body));
    }
    init.set_signal(Some(&abort.controller.signal()));
    // Nada fica no cache, e um desvio não leva a senha nem a chave a outro endereço.
    init.set_cache(RequestCache::NoStore);
    init.set_credentials(RequestCredentials::Omit);
    init.set_redirect(RequestRedirect::Error);
    init.set_referrer_policy(ReferrerPolicy::NoReferrer);
    let response = JsFuture::from(window.fetch_with_str_and_init(&request.url, &init));
    let response: web_sys::Response = response.await.ok()?.dyn_into().ok()?;
    let mut body = Vec::new();
    // O 204 não tem corpo.
    if let Some(stream) = response.body() {
        let reader: ReadableStreamDefaultReader = stream.get_reader().dyn_into().ok()?;
        loop {
            abort.restart()?;
            let part = JsFuture::from(reader.read()).await.ok()?;
            if Reflect::get(&part, &"done".into()).ok()?.is_truthy() {
                break;
            }
            let part: Uint8Array = Reflect::get(&part, &"value".into()).ok()?.dyn_into().ok()?;
            let part = part.to_vec();
            if body.len() + part.len() > most {
                return Some(None);
            }
            body.extend(part);
        }
    }
    Some(Some(Response {
        status: response.status(),
        content_range: response.headers().get("Content-Range").ok().flatten(),
        body,
    }))
}

/// Uma chave do `localStorage`.
#[derive(Debug, Clone, Copy)]
pub struct LocalStorage(pub &'static str);

impl LocalStorage {
    fn open() -> Option<web_sys::Storage> {
        web_sys::window()?.local_storage().ok()?
    }
}

impl SessionStorage for LocalStorage {
    fn get(&self) -> Option<String> {
        Self::open()?.get_item(self.0).ok()?
    }

    fn set(&self, text: &str) -> bool {
        Self::open().is_some_and(|storage| storage.set_item(self.0, text).is_ok())
    }

    fn remove(&self) {
        if let Some(storage) = Self::open() {
            let _ = storage.remove_item(self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;
    use std::time::Duration;

    use serde_json::Value;
    use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

    use super::{Fetch, LocalStorage, MOST_BYTES, STALL, send};
    use crate::{
        Config, Error, Method, Request, Response, Secret, Select, SessionStorage, Supabase,
        Transport, Unanswered,
    };

    wasm_bindgen_test_configure!(run_in_browser);

    fn get(url: &str) -> Request {
        Request {
            method: Method::Get,
            url: url.to_owned(),
            headers: vec![("Prefer", "count=exact".to_owned())],
            body: None,
        }
    }

    #[wasm_bindgen_test]
    async fn an_answer_arrives_up_to_the_limit() {
        let request = get("data:application/json,[1,2]");
        let answer = send(request.clone(), 5, STALL).await;
        let answer = answer.map(|answer| (answer.status, answer.body, answer.content_range));
        assert_eq!(answer, Ok((200, b"[1,2]".to_vec(), None)));
        assert_eq!(send(request, 4, STALL).await, Err(Unanswered::TooBig));
    }

    #[wasm_bindgen_test]
    async fn nobody_answers() {
        let answer = Fetch.send(get("http://127.0.0.1:1/")).await;
        assert_eq!(answer, Err(Unanswered::Offline));
        // Largada no meio.
        drop(Fetch.send(get("http://127.0.0.1:1/")));
    }

    #[wasm_bindgen_test]
    fn the_session_is_kept_under_its_own_key() {
        let (storage, other) = (LocalStorage("prova-um"), LocalStorage("prova-dois"));
        assert!(storage.set("texto"));
        assert_eq!(storage.get().as_deref(), Some("texto"));
        assert_eq!(other.get(), None);
        storage.remove();
        assert_eq!(storage.get(), None);
    }

    #[wasm_bindgen_test]
    fn the_clock_counts_from_1970() {
        // 2026 em diante.
        assert!(Fetch.now().as_secs() > 1_767_225_600);
    }

    // Daqui em diante, contra o `tools/ci/account.mjs`, que diz os endereços na montagem.
    fn server() -> &'static str {
        option_env!("GRIMORIO_FAKE_ACCOUNT").unwrap()
    }

    fn other() -> &'static str {
        option_env!("GRIMORIO_FAKE_OTHER").unwrap()
    }

    fn at(path: &str) -> Request {
        get(&format!("{}{path}", server()))
    }

    async fn ask(request: Request) -> Response {
        Fetch.send(request).await.unwrap()
    }

    /// Os pedidos que chegaram ao outro endereço desde a última vez.
    async fn strays() -> Vec<String> {
        serde_json::from_slice(&ask(at("/desviados")).await.body).unwrap()
    }

    #[wasm_bindgen_test]
    #[ignore = "precisa do servidor de mentira"]
    async fn a_detour_is_not_followed() {
        strays().await;
        let mut request = at("/desvio");
        request.method = Method::Post;
        request.body = Some("senha-inventada".to_owned());
        for request in [request, at("/desvio")] {
            assert_eq!(Fetch.send(request).await, Err(Unanswered::Offline));
        }
        assert_eq!(strays().await, Vec::<String>::new());
        // O outro endereço está de pé e anota o que chega.
        let mut request = get(&format!("{}/direto", other()));
        request.headers.clear();
        ask(request).await;
        assert_eq!(strays().await, ["GET /direto "]);
    }

    #[wasm_bindgen_test]
    #[ignore = "precisa do servidor de mentira"]
    async fn an_answer_that_stops_is_dropped() {
        let stall = Duration::from_millis(400);
        for path in ["/calado", "/para-no-meio"] {
            let start = Fetch.now();
            let answer = send(at(path), MOST_BYTES, stall).await;
            assert_eq!(answer, Err(Unanswered::Offline), "{path}");
            let spent = Fetch.now().saturating_sub(start);
            assert!(spent + Duration::from_millis(50) >= stall, "{path}");
            assert!(spent < STALL / 2, "{path}");
        }
        // A que demora mais que isso, mas não para, chega.
        let answer = send(at("/devagar"), MOST_BYTES, stall).await;
        assert_eq!(answer.map(|answer| answer.body), Ok(b"11111111".to_vec()));
    }

    /// Entra, lê e sai pela rede de verdade: o navegador deixa passar os cabeçalhos que vão, e
    /// a contagem que volta, se o servidor a expõe.
    #[wasm_bindgen_test]
    #[ignore = "precisa do servidor de mentira"]
    async fn the_browser_lets_the_account_through() {
        let config = Config::new(Some(server()), Some("sb_publishable_inventada")).unwrap();
        let storage = LocalStorage("prova-conta");
        storage.remove();
        let supabase = Supabase::new(config, Rc::new(Fetch), Rc::new(storage));
        let password = Secret::new("senha-inventada");
        let user = supabase.sign_in("ana", &password).await.unwrap();
        let select = Select::new("coisas", vec!["id"], "id", 1000);
        let page = supabase.read::<Value>(&user, &select).await.unwrap();
        assert_eq!((page.rows.len(), page.total), (1, 7));
        let again = supabase.sign_in("ana", &password).await;
        assert_eq!(again, Err(Error::AlreadySignedIn));
        assert_eq!(supabase.sign_out().await, Ok(()));
        assert_eq!(storage.get(), None);

        let hidden = ask(at("/sem-expor")).await;
        assert_eq!((hidden.status, hidden.content_range), (206, None));
    }
}
