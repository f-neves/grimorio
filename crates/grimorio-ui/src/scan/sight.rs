//! A câmera à vista. A imagem dela fica atrás da página: aqui se diz ao leitor em que lugar da
//! tela, e se abre a página ali enquanto ele lê.

use leptos::{
    ev,
    prelude::*,
    wasm_bindgen::{JsCast, prelude::Closure},
    web_sys,
};

use super::{ReaderHint, ReaderStatus, view::Desk};

/// Na raiz da página, enquanto se vê através dela. O resto é do `style.css`.
const OPEN: &str = "data-camera";

/// Curto: cabe numa linha por baixo da moldura, com a letra dobrada.
pub(super) const fn advice(hint: ReaderHint) -> &'static str {
    match hint {
        ReaderHint::TooFar => "Aproxime a carta.",
        ReaderHint::TwoCards => "Deixe só uma carta.",
    }
}

fn set_open(is_open: bool) {
    if let Some(root) = document().document_element() {
        // Só falha com nome de atributo inválido.
        let _ = root.toggle_attribute_with_force(OPEN, is_open);
    }
}

/// Abre a página enquanto a câmera lê. Vale enquanto existir quem chamou, que é quem a mostra:
/// com qualquer outra coisa no lugar dela, a página é opaca.
pub(super) fn show_camera(desk: Desk) {
    let is_seen =
        Memo::new(move |_| desk.is_running.get() && desk.status.get() == Some(ReaderStatus::Ready));
    Effect::new(move |_| set_open(is_seen.get()));
    on_cleanup(|| set_open(false));
}

/// Segue o lugar da câmera na tela.
pub(super) fn follow_area(desk: Desk) {
    let Some(camera) = desk.camera() else {
        return;
    };
    let moved = Closure::<dyn Fn()>::new(move || desk.place());
    let on_moved = moved.as_ref().unchecked_ref::<js_sys::Function>();
    let observer = web_sys::ResizeObserver::new(on_moved).ok();
    // O teclado pode empurrar a página sem mudar o tamanho de nada.
    let viewport = window().visual_viewport();
    if let Some(viewport) = &viewport {
        viewport.set_onresize(Some(on_moved));
        viewport.set_onscroll(Some(on_moved));
    }
    let kept = StoredValue::new_local((observer, viewport, moved));
    Effect::new(move || {
        let Some(camera) = camera.get() else {
            return;
        };
        kept.with_value(|(observer, ..)| {
            let Some(observer) = observer else {
                return;
            };
            // As de antes já saíram da tela.
            observer.disconnect();
            observer.observe(&camera);
            // Um cabeçalho que cresce desce a câmera sem mudar o tamanho dela, e muda o da caixa.
            if let Ok(Some(around)) = camera.closest(".scan") {
                observer.observe(&around);
            }
        });
    });
    let resized = window_event_listener(ev::resize, move |_| desk.place());
    let scrolled = window_event_listener(ev::scroll, move |_| desk.place());
    // De um lado deitado para o outro o lugar é o mesmo, e o leitor precisa saber do giro.
    let turned = window_event_listener(ev::orientationchange, move |_| desk.place_again());
    on_cleanup(move || {
        turned.remove();
        resized.remove();
        scrolled.remove();
        let _ = kept.try_with_value(|(observer, viewport, _)| {
            if let Some(observer) = observer {
                observer.disconnect();
            }
            if let Some(viewport) = viewport {
                viewport.set_onresize(None);
                viewport.set_onscroll(None);
            }
        });
    });
}
