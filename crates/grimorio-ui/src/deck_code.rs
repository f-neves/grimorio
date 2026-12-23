//! O pedaço do programa com a tela do deck e a busca de cartas. Na montagem de
//! publicação ele é outro arquivo, que o `tools/split` separa do principal e a página
//! pede logo depois da lista de decks.

use std::{pin::Pin, rc::Rc, time::Duration};

use grimorio_core::search::CardSearch;
#[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
use leptos::wasm_split::wasm_split;
use leptos::{
    prelude::*, task::spawn_local, wasm_bindgen::JsCast, wasm_split::SplitLoaderError, web_sys,
};
use wasm_bindgen_futures::JsFuture;

use crate::{deck_screen::deck_view, open_deck::OpenDeck};

/// Traz a busca de cartas, uma só por página. `None` quando o pedaço não chega: vale
/// pedir de novo.
pub type LoadCards = Rc<dyn Fn() -> Pin<Box<dyn Future<Output = Option<Rc<dyn CardSearch>>>>>>;

/// Prazo do `index.html`, que é pequeno. O do pedaço está em `tools/split`.
const PAGE_WAIT: Duration = Duration::from_secs(10);

/// Desenha um deck aberto.
pub(crate) type DeckView = fn(&OpenDeck, Rc<dyn CardSearch>) -> AnyView;

/// Separada: chamar esta função baixa o pedaço antes. Só o que passa por ela, ou por
/// outra com o mesmo nome de pedaço, sai do arquivo principal.
#[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
#[wasm_split(deck, wasm_split_path = leptos::wasm_split, fallible)]
fn view_code() -> Result<DeckView, SplitLoaderError> {
    Ok(deck_view)
}

#[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
#[expect(clippy::unused_async, reason = "a separada espera o arquivo")]
async fn view_code() -> Result<DeckView, SplitLoaderError> {
    Ok(deck_view)
}

/// Por que o pedaço não veio.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum CodeError {
    Unreached,
    /// O site já é de outra montagem, e o pedaço desta saiu de lá.
    Outdated,
}

#[derive(Clone)]
pub(crate) enum Code {
    Loading,
    Ready(DeckView, Rc<dyn CardSearch>),
    Missing(CodeError),
}

#[derive(Clone, Copy)]
pub(crate) struct DeckCode {
    cards: StoredValue<LoadCards, LocalStorage>,
    code: RwSignal<Code, LocalStorage>,
    is_asked: StoredValue<bool>,
}

impl DeckCode {
    pub(crate) fn new(cards: LoadCards) -> Self {
        Self {
            cards: StoredValue::new_local(cards),
            code: RwSignal::new_local(Code::Loading),
            is_asked: StoredValue::new(false),
        }
    }

    pub(crate) fn get(self) -> Code {
        self.code.get()
    }

    /// Pede o pedaço, se ele não veio nem está a caminho. O que falhou é pedido de novo:
    /// com ele vêm também as atualizações do índice de nomes.
    pub(crate) fn load(self) {
        if self.is_asked.get_value() {
            return;
        }
        self.is_asked.set_value(true);
        if !matches!(*self.code.read_untracked(), Code::Loading) {
            self.code.set(Code::Loading);
        }
        let cards = self.cards.get_value();
        spawn_local(async move {
            // Um depois do outro: a busca que começa e não é usada continuaria baixando o
            // índice, junto com a da nova tentativa.
            let code = match view_code().await {
                Ok(view) => cards().await.map(|cards| Code::Ready(view, cards)),
                Err(_) => None,
            };
            let code = match code {
                Some(code) => code,
                None if is_outdated().await => Code::Missing(CodeError::Outdated),
                None => Code::Missing(CodeError::Unreached),
            };
            self.is_asked.set_value(matches!(code, Code::Ready(..)));
            self.code.set(code);
        });
    }
}

/// O site publicado já aponta para outra montagem? Os nomes dos arquivos levam o resumo
/// dela, então basta procurar no `index.html` de agora o nome do programa desta página.
async fn is_outdated() -> bool {
    let program = document().query_selector("link[rel=modulepreload]");
    let program = program.ok().flatten();
    let program = program.and_then(|link| link.get_attribute("href"));
    let page = current_page().await;
    program.is_some_and(|program| page.is_some_and(|page| is_other_build(&page, &program)))
}

async fn current_page() -> Option<String> {
    let abort = web_sys::AbortController::new().ok()?;
    let init = web_sys::RequestInit::new();
    init.set_signal(Some(&abort.signal()));
    let timer = set_timeout_with_handle(move || abort.abort(), PAGE_WAIT).ok()?;
    let page = fetch_page(&init).await;
    timer.clear();
    page
}

async fn fetch_page(init: &web_sys::RequestInit) -> Option<String> {
    // O endereço nunca pedido passa por fora do que o navegador guardou.
    let address = format!("/?{}", js_sys::Date::now());
    let reply = JsFuture::from(window().fetch_with_str_and_init(&address, init)).await;
    let reply: web_sys::Response = reply.ok()?.dyn_into().ok()?;
    let text = JsFuture::from(reply.text().ok()?).await.ok()?;
    text.as_string().filter(|_| reply.ok())
}

/// Sem o programa nenhum, a página não é a do Grimório: uma rede com tela de entrada
/// responde qualquer endereço com a dela.
fn is_other_build(page: &str, program: &str) -> bool {
    page.contains("modulepreload") && !page.contains(program)
}

#[cfg(test)]
mod tests {
    use super::is_other_build;

    #[test]
    fn only_another_build_asks_for_a_reload() {
        let page = r#"<link rel="modulepreload" href="/grimorio-web-1.js">"#;
        assert!(!is_other_build(page, "/grimorio-web-1.js"));
        assert!(is_other_build(page, "/grimorio-web-2.js"));
        assert!(!is_other_build(
            "<title>Entre na rede</title>",
            "/grimorio-web-1.js"
        ));
    }
}
