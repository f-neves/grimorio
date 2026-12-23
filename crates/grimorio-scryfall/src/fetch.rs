//! A rede e o relógio da página, no navegador e no `WebView` do aplicativo.

use std::time::Duration;

use grimorio_core::search::Search;
use js_sys::Promise;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{AbortController, Headers, RequestInit, Response, Window};

use crate::client::{Answer, Request, Unreachable, Web};

/// Tempo para a resposta inteira chegar.
const TIMEOUT: Duration = Duration::from_secs(12);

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
    timer: i32,
    _on_time: Closure<dyn FnMut()>,
}

impl Abort {
    fn new(window: &Window) -> Option<Self> {
        let controller = AbortController::new().ok()?;
        let late = controller.clone();
        let on_time = Closure::<dyn FnMut()>::new(move || late.abort());
        let timer = window
            .set_timeout_with_callback_and_timeout_and_arguments_0(
                on_time.as_ref().unchecked_ref(),
                millis(TIMEOUT),
            )
            .ok()?;
        Some(Self {
            controller,
            window: window.clone(),
            timer,
            _on_time: on_time,
        })
    }
}

impl Drop for Abort {
    fn drop(&mut self) {
        self.window.clear_timeout_with_handle(self.timer);
        self.controller.abort();
    }
}

async fn send(request: Request) -> Option<Answer> {
    let window = web_sys::window()?;
    let abort = Abort::new(&window)?;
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

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

    use super::Fetch;
    use crate::client::{Request, Unreachable, Web};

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
