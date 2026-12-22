//! Janelas abertas e o histórico do navegador.
//!
//! Abrir uma janela acrescenta uma entrada ao histórico, no mesmo endereço. Assim
//! o voltar do navegador (ou do Android) fecha a janela antes de sair da tela. Todo
//! fechamento passa por essa entrada, também o do botão e o do Esc: a janela só
//! fecha quando o histórico volta, e só então roda a ação escolhida. Uma ação que
//! navega ou abre outra janela encontra o histórico no lugar.
//!
//! As voltas que trocam de tela também passam por aqui, para contornar um defeito do
//! `leptos_router` 0.8.17: ele guarda uma pilha própria de endereços que o avançar do
//! navegador não atualiza. Depois de voltar e avançar, um link para a tela anterior
//! trocava a tela e deixava o endereço velho. Entregue como navegação que substitui a
//! entrada, a volta deixa a pilha sempre terminando no endereço atual.

use std::{cell::RefCell, rc::Rc};

use leptos::{ev, prelude::*, wasm_bindgen::JsValue, web_sys};
use leptos_router::{NavigateOptions, hooks::use_navigate};

/// Marca das entradas de janela no estado do histórico, seguida da profundidade.
const MARK: &str = "janela:";

#[derive(Default)]
struct Stack {
    /// As janelas abertas, da primeira para a do topo.
    open: Vec<RwSignal<bool>>,
    /// Endereço da tela em que a primeira abriu.
    href: String,
    /// Já pediu para o histórico voltar e espera a resposta.
    closing: bool,
    /// O que fazer quando a do topo fechar.
    then: Vec<Box<dyn FnOnce()>>,
}

type Navigate = Rc<dyn Fn(&str, NavigateOptions)>;

thread_local! {
    static STACK: RefCell<Stack> = RefCell::default();
    static NAVIGATE: RefCell<Option<Navigate>> = const { RefCell::new(None) };
}

fn with_stack<T>(f: impl FnOnce(&mut Stack) -> T) -> T {
    STACK.with_borrow_mut(f)
}

/// Uma janela que abre e fecha.
#[derive(Clone, Copy, Debug)]
pub struct Modal(RwSignal<bool>);

impl Default for Modal {
    fn default() -> Self {
        Self::new()
    }
}

impl Modal {
    /// Uma janela fechada.
    #[must_use]
    pub fn new() -> Self {
        Self(RwSignal::new(false))
    }

    /// Diz se está aberta.
    pub fn is_open(self) -> bool {
        self.0.get()
    }

    /// Abre por cima do que estiver na tela.
    pub fn open(self) {
        let opened = with_stack(|stack| {
            if stack.closing {
                stack.then.push(Box::new(move || self.open()));
                return false;
            }
            if stack.open.contains(&self.0) {
                return false;
            }
            if stack.open.is_empty() {
                stack.href = href();
            }
            stack.open.push(self.0);
            push_entry(stack.open.len());
            true
        });
        if opened {
            self.0.set(true);
        }
    }

    /// Fecha, se for a janela do topo.
    pub fn close(self) {
        self.close_then(|| {});
    }

    /// Fecha e depois roda `action`. Pedido repetido enquanto fecha não conta.
    pub fn close_then(self, action: impl FnOnce() + 'static) {
        with_stack(|stack| {
            if !stack.closing && stack.open.last() == Some(&self.0) {
                stack.closing = true;
                stack.then.push(Box::new(action));
                go(-1);
            }
        });
    }
}

/// Liga as janelas ao histórico. Tem de rodar antes de o roteador existir: os
/// ouvintes rodam na ordem em que entram, e este precisa ver as voltas primeiro.
pub(crate) fn listen() {
    let listener = window_event_listener(ev::popstate, |event| on_popstate(&event));
    on_cleanup(move || listener.remove());

    // Página recarregada com janela aberta: a janela sumiu, a entrada não.
    if let Some(depth) = i32::try_from(entry_depth()).ok().filter(|depth| *depth > 0) {
        go(-depth);
    }
}

/// Guarda como trocar de tela. Tem de rodar dentro do roteador.
pub(crate) fn connect_router() {
    let navigate = use_navigate();
    NAVIGATE.set(Some(Rc::new(move |path, options| navigate(path, options))));
}

/// Leva o roteador ao endereço em que o navegador já está.
fn follow_browser(event: &web_sys::PopStateEvent) {
    let Some(navigate) = NAVIGATE.with_borrow(Clone::clone) else {
        return;
    };
    let location = window().location();
    let parts = [location.pathname(), location.search(), location.hash()];
    let path: String = parts.into_iter().flatten().collect();
    event.stop_immediate_propagation();
    let options = NavigateOptions {
        replace: true,
        scroll: false,
        ..NavigateOptions::default()
    };
    navigate(&path, options);
}

fn on_popstate(event: &web_sys::PopStateEvent) {
    let depth = entry_depth();
    let (closed, then, same_page, left) = with_stack(|stack| {
        let closed = stack.open.split_off(depth.min(stack.open.len()));
        let then = if closed.is_empty() {
            Vec::new()
        } else {
            stack.closing = false;
            std::mem::take(&mut stack.then)
        };
        (closed, then, stack.href == href(), stack.open.len())
    });
    if closed.is_empty() {
        // Entrada de uma janela que já fechou: o avançar do navegador leva até ela.
        if depth > left {
            event.stop_immediate_propagation();
            go(-1);
        } else {
            follow_browser(event);
        }
        return;
    }
    if same_page {
        event.stop_immediate_propagation();
    } else {
        follow_browser(event);
    }
    for open in closed.into_iter().rev() {
        // A tela dona da janela pode já ter saído.
        let _ = open.try_set(false);
    }
    for action in then {
        action();
    }
}

fn history() -> Option<web_sys::History> {
    window().history().ok()
}

fn href() -> String {
    window().location().href().unwrap_or_default()
}

/// Quantas janelas a entrada atual do histórico tem abertas.
fn entry_depth() -> usize {
    let state = history().and_then(|history| history.state().ok());
    let state = state.and_then(|state| state.as_string());
    let depth = state.and_then(|state| state.strip_prefix(MARK)?.parse().ok());
    depth.unwrap_or(0)
}

fn push_entry(depth: usize) {
    if let Some(history) = history() {
        let state = JsValue::from_str(&format!("{MARK}{depth}"));
        // Falha só se o navegador limitar entradas demais em pouco tempo.
        let _ = history.push_state_with_url(&state, "", None);
    }
}

fn go(delta: i32) {
    if let Some(history) = history() {
        let _ = history.go_with_delta(delta);
    }
}
