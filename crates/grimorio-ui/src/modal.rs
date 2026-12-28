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

use std::{cell::RefCell, rc::Rc, time::Duration};

use leptos::{
    ev,
    prelude::*,
    wasm_bindgen::{JsCast, JsValue},
    web_sys,
    web_sys::js_sys::Reflect,
};
use leptos_router::{NavigateOptions, hooks::use_navigate};

/// Marca das entradas de janela no estado do histórico, seguida da profundidade.
const MARK: &str = "janela:";

/// Uma janela aberta.
struct Layer {
    open: RwSignal<bool>,
    /// O elemento na página, depois de mostrado.
    dialog: Option<web_sys::HtmlDialogElement>,
    /// Não é janela: é um modo da tela, que o voltar também desfaz.
    is_mode: bool,
    /// Nada a fecha por ora: ver [`Modal::hold`].
    is_held: bool,
}

#[derive(Default)]
struct Stack {
    /// As janelas abertas, da primeira para a do topo.
    open: Vec<Layer>,
    /// Endereço da tela em que a primeira abriu.
    href: String,
    /// Já pediu para o histórico andar e espera a resposta.
    moving: bool,
    /// O que fazer quando o histórico responder.
    then: Vec<Box<dyn FnOnce()>>,
    /// Avisos que esperam não haver janela aberta.
    queue: Vec<Modal>,
}

impl Stack {
    fn has_window(&self) -> bool {
        self.open.iter().any(|layer| !layer.is_mode)
    }

    /// Quantas entradas o histórico tem de manter: até a última janela presa.
    fn held_depth(&self) -> usize {
        let held = self.open.iter().rposition(|layer| layer.is_held);
        held.map_or(0, |at| at + 1)
    }

    fn go(&mut self, delta: i32) {
        self.moving = true;
        if let Some(history) = history() {
            let _ = history.go_with_delta(delta);
        }
    }

    /// Volta as entradas que sobraram de janelas que já não existem.
    fn drop_dead_entries(&mut self) {
        let dead = entry_depth().saturating_sub(self.open.len());
        if let Some(dead) = i32::try_from(dead).ok().filter(|dead| *dead > 0) {
            self.go(-dead);
        }
    }
}

type Navigate = Rc<dyn Fn(&str, NavigateOptions)>;

thread_local! {
    static STACK: RefCell<Stack> = RefCell::default();
    static NAVIGATE: RefCell<Option<Navigate>> = const { RefCell::new(None) };
}

fn with_stack<T>(f: impl FnOnce(&mut Stack) -> T) -> T {
    STACK.with_borrow_mut(f)
}

/// Esquece as janelas do teste anterior, que rodou na mesma página. As de um teste sem o
/// aplicativo montado não têm quem ouça o histórico, e o que sobra prende as seguintes.
#[cfg(all(test, target_arch = "wasm32"))]
pub(crate) fn start_over() {
    STACK.set(Stack::default());
}

/// Uma janela que abre e fecha. É de quem a criou: some junto com ele.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
        let open = RwSignal::new(false);
        on_cleanup(move || forget(open));
        Self(open)
    }

    /// Diz se está aberta.
    pub fn is_open(self) -> bool {
        self.0.get()
    }

    /// Abre por cima do que estiver na tela. Se quem a criou já saiu, não faz nada.
    pub fn open(self) {
        self.add(false, false);
    }

    /// Abre como o [`Modal::open`], e fechar não devolve a rolagem de antes: quem a abre
    /// escolhe onde a página fica.
    pub(crate) fn open_in_place(self) {
        self.add(false, true);
    }

    /// Entra num modo da tela, que o voltar desfaz como fecha uma janela. A página
    /// continua em uso: rola, e os avisos abrem por cima.
    pub(crate) fn enter(self) {
        self.add(true, true);
    }

    fn add(self, is_mode: bool, keeps_scroll: bool) {
        let opened = with_stack(|stack| {
            if stack.moving {
                let add = move || self.add(is_mode, keeps_scroll);
                stack.then.push(Box::new(add));
                return false;
            }
            if self.0.is_disposed() || stack.open.iter().any(|layer| layer.open == self.0) {
                return false;
            }
            if stack.open.is_empty() {
                stack.href = href();
            }
            stack.open.push(Layer {
                open: self.0,
                dialog: None,
                is_mode,
                is_held: false,
            });
            if keeps_scroll {
                restore_scroll(false);
            }
            push_entry(stack.open.len());
            true
        });
        if opened {
            self.0.set(true);
        }
    }

    /// Abre assim que não houver outra janela. É o jeito de um aviso que ninguém pediu:
    /// por cima, ele tomaria o foco de quem está digitando e sairia sem ser lido.
    pub(crate) fn open_when_free(self) {
        with_stack(|stack| {
            let is_open = stack.open.iter().any(|layer| layer.open == self.0);
            if (!is_open || stack.moving) && !stack.queue.contains(&self) {
                stack.queue.push(self);
            }
        });
        open_queued();
    }

    /// Nenhuma outra está por cima dela?
    pub(crate) fn is_top(self) -> bool {
        with_stack(|stack| stack.open.last().is_some_and(|layer| layer.open == self.0))
    }

    /// Fecha, se for a janela do topo.
    pub fn close(self) {
        self.close_then(|| {});
    }

    /// Fecha e depois roda `action`. Pedido repetido enquanto fecha não conta. É por
    /// aqui que uma janela navega: navegar com ela aberta deixa uma entrada a mais.
    pub fn close_then(self, action: impl FnOnce() + 'static) {
        with_stack(|stack| {
            let top = stack.open.last();
            let is_free = top.is_some_and(|layer| layer.open == self.0 && !layer.is_held);
            if is_free && !stack.moving {
                stack.then.push(Box::new(action));
                stack.go(-1);
            }
        });
    }

    /// Prende a janela aberta, ou a solta. Presa, ela não fecha com o botão, com o Esc, com o
    /// voltar nem com o toque fora: o que ela pediu já não se cancela.
    pub(crate) fn hold(self, is_held: bool) {
        with_stack(|stack| {
            if let Some(layer) = stack.open.iter_mut().find(|layer| layer.open == self.0) {
                layer.is_held = is_held;
            }
        });
    }

    pub(crate) fn is_held(self) -> bool {
        with_stack(|stack| {
            let mut layers = stack.open.iter();
            layers.any(|layer| layer.open == self.0 && layer.is_held)
        })
    }

    /// Roda `action` cada vez que a janela fecha, por qualquer caminho.
    pub(crate) fn on_closed(self, action: impl Fn() + 'static) {
        Effect::new(move |was_open: Option<bool>| {
            let is_open = self.is_open();
            if was_open == Some(true) && !is_open {
                action();
            }
            is_open
        });
    }

    /// Fecha a do topo, janela ou modo da tela. Diz se havia uma.
    pub(crate) fn close_top() -> bool {
        with_stack(|stack| {
            let is_any = !stack.open.is_empty();
            if is_any && !stack.moving && stack.held_depth() < stack.open.len() {
                stack.go(-1);
            }
            is_any
        })
    }

    /// Há alguma janela aberta?
    pub(crate) fn any_open() -> bool {
        with_stack(|stack| stack.has_window())
    }

    /// Mostra o elemento da janela e o guarda, para fechá-lo antes de ele sair da
    /// página: é o fechar que devolve o foco a quem abriu.
    pub(crate) fn show(self, dialog: web_sys::HtmlDialogElement) {
        with_stack(|stack| {
            if let Some(layer) = stack.open.iter_mut().find(|layer| layer.open == self.0) {
                // Só falha se o elemento estiver fora da página.
                let _ = dialog.show_modal();
                layer.dialog = Some(dialog);
            }
        });
    }

    /// O conteúdo trocou com a janela aberta, e o foco pode ter saído com o de antes: ele vai
    /// para onde iria se a janela abrisse agora. O que já está nela, ou noutra por cima, fica.
    pub(crate) fn keep_focus(self) {
        let dialog = with_stack(|stack| {
            let top = stack.open.last().filter(|layer| layer.open == self.0);
            top.and_then(|layer| layer.dialog.clone())
        });
        let Some(dialog) = dialog else {
            return;
        };
        let is_inside = || dialog.contains(document().active_element().as_deref());
        for wanted in ["[autofocus]", "button, input, select, textarea, a[href]"] {
            let Ok(found) = dialog.query_selector_all(wanted) else {
                continue;
            };
            for at in 0..found.length() {
                if is_inside() {
                    return;
                }
                // O que está escondido ou desligado recusa, e a vez é do seguinte.
                if let Some(one) = found.item(at) {
                    let _ = one.unchecked_into::<web_sys::HtmlElement>().focus();
                }
            }
        }
    }
}

/// Abre o próximo aviso da fila, se não houver janela aberta nem abrindo.
fn open_queued() {
    let next = || {
        with_stack(|stack| {
            let is_free = !stack.has_window() && !stack.moving && !stack.queue.is_empty();
            is_free.then(|| stack.queue.remove(0))
        })
    };
    // O que já saiu da página não abre, e dá a vez.
    while let Some(modal) = next() {
        modal.open();
    }
}

/// Quem criou a janela saiu da página.
fn forget(open: RwSignal<bool>) {
    let was_open = with_stack(|stack| {
        let before = stack.open.len();
        stack.open.retain(|layer| layer.open != open);
        stack.open.len() < before
    });
    if was_open {
        // Se saiu porque a tela trocou, o endereço muda logo depois, e a entrada fica
        // para trás: quem voltar até ela é levado adiante pelo `on_popstate`.
        set_timeout(
            || {
                with_stack(|stack| {
                    if !stack.moving && stack.href == href() {
                        stack.drop_dead_entries();
                    }
                    // Saiu por um link com um modo ligado: a tela nova herdou a rolagem
                    // desligada.
                    if stack.open.is_empty() {
                        restore_scroll(true);
                    }
                });
                open_queued();
            },
            Duration::ZERO,
        );
    }
}

/// Liga as janelas ao histórico. Tem de rodar antes de o roteador existir: os
/// ouvintes rodam na ordem em que entram, e este precisa ver as voltas primeiro.
pub(crate) fn listen() {
    let listener = window_event_listener(ev::popstate, |event| on_popstate(&event));
    on_cleanup(move || listener.remove());

    // Página recarregada com janela aberta: a janela sumiu, a entrada não.
    with_stack(Stack::drop_dead_entries);
}

/// Guarda como trocar de tela. Tem de rodar dentro do roteador.
pub(crate) fn connect_router() {
    let navigate = use_navigate();
    NAVIGATE.set(Some(Rc::new(move |path, options| {
        navigate(path, options);
    })));
}

/// Troca de tela pelo roteador, de fora dele.
pub(crate) fn navigate(path: &str, options: NavigateOptions) {
    if let Some(navigate) = NAVIGATE.with_borrow(Clone::clone) {
        navigate(path, options);
    }
}

/// Leva o roteador ao endereço em que o navegador já está.
fn follow_browser() {
    let location = window().location();
    let parts = [location.pathname(), location.search(), location.hash()];
    let path: String = parts.into_iter().flatten().collect();
    let options = NavigateOptions {
        replace: true,
        scroll: false,
        ..NavigateOptions::default()
    };
    navigate(&path, options);
}

fn on_popstate(event: &web_sys::PopStateEvent) {
    event.stop_immediate_propagation();
    let depth = entry_depth();
    let (closed, then, stays) = with_stack(|stack| {
        // As janelas são da tela em que abriram: em outro endereço, fecham todas.
        let same_page = stack.href == href();
        let had_windows = !stack.open.is_empty();
        let held = if same_page { stack.held_depth() } else { 0 };
        let keep = if same_page { depth.max(held) } else { 0 };
        // A janela presa continua, e com ela as entradas de que se voltou.
        for depth in depth + 1..=held {
            push_entry(depth);
        }
        let closed = stack.open.split_off(keep.min(stack.open.len()));
        stack.moving = false;
        let then = std::mem::take(&mut stack.then);
        // Entrada de janela que já fechou: o avançar do navegador leva até ela.
        stack.drop_dead_entries();
        (closed, then, stack.moving || (same_page && had_windows))
    });
    for layer in closed.into_iter().rev() {
        if let Some(dialog) = layer.dialog {
            dialog.close();
        }
        // Quem a criou pode já ter saído.
        let _ = layer.open.try_set(false);
    }
    if entry_depth() == 0 {
        restore_scroll(true);
    }
    if !stays {
        follow_browser();
    }
    for action in then {
        action();
    }
    open_queued();
}

fn history() -> Option<web_sys::History> {
    window().history().ok()
}

/// Se o navegador, ao voltar a esta entrada, volta também a rolagem. Vale para a atual
/// e para as que vierem dela. Sair de um modo da tela não pode mexer na rolagem.
fn restore_scroll(does: bool) {
    if let Some(history) = history() {
        let value = if does { "auto" } else { "manual" };
        let _ = Reflect::set(&history, &"scrollRestoration".into(), &value.into());
    }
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
