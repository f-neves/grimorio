//! A câmera à vista. A imagem dela fica atrás da página: aqui se diz ao leitor em que lugar da
//! tela, e se abre a página ali enquanto ele lê.

use std::time::Duration;

use leptos::{
    ev,
    prelude::*,
    wasm_bindgen::{JsCast, prelude::Closure},
    web_sys,
};

use super::{ReaderHint, ReaderStatus, Zoom, alerts::alerts, view::Desk};

/// Na raiz da página, enquanto se vê através dela. O resto é do `style.css`.
const OPEN: &str = "data-camera";

/// Curto: cabe numa linha por baixo da moldura, com a letra dobrada.
pub(super) const fn advice(hint: ReaderHint) -> &'static str {
    match hint {
        ReaderHint::TooFar => "Aproxime a carta.",
        ReaderHint::TwoCards => "Deixe só uma carta.",
        ReaderHint::TooDark => "Está escuro. Acenda a lanterna.",
        ReaderHint::Unsteady => "Segure firme.",
    }
}

fn set_open(is_open: bool) {
    if let Some(root) = document().document_element() {
        // Só falha com nome de atributo inválido.
        let _ = root.toggle_attribute_with_force(OPEN, is_open);
    }
}

/// Abre a página enquanto a câmera lê, ou procura o código do computador. Vale enquanto existir quem chamou, que é quem a mostra:
/// com qualquer outra coisa no lugar dela, a página é opaca.
pub(super) fn show_camera(desk: Desk) {
    let is_seen =
        Memo::new(move |_| desk.is_seeing() && desk.status.get() == Some(ReaderStatus::Ready));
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

/// Por quanto tempo se mostra onde se tocou.
const TAP_SHOWN: Duration = Duration::from_millis(900);

/// Um toque na imagem: a distância do canto dela, em px, e a hora, que separa dois no mesmo ponto.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Tap {
    at: [f64; 2],
    time: f64,
}

/// Foca onde se tocou, e mostra o ponto.
fn focus_at(desk: Desk, event: &ev::MouseEvent) {
    let Some(camera) = desk.camera().and_then(|camera| camera.get_untracked()) else {
        return;
    };
    if !untrack(|| desk.is_seeing()) {
        return;
    }
    let at = [f64::from(event.client_x()), f64::from(event.client_y())];
    let place = camera.get_bounding_client_rect();
    // O leitor conta do canto do que se vê, que com o teclado aberto não é o da página.
    let seen = window().visual_viewport();
    let seen = seen.map_or([0.0; 2], |seen| [seen.offset_left(), seen.offset_top()]);
    desk.reader().focus([at[0] - seen[0], at[1] - seen[1]]);
    let tap = Tap {
        at: [at[0] - place.left(), at[1] - place.top()],
        time: event.time_stamp(),
    };
    desk.tapped.set(Some(tap));
    set_timeout(
        move || {
            let is_last = desk.tapped.try_get_untracked().flatten() == Some(tap);
            if is_last {
                desk.tapped.set(None);
            }
        },
        TAP_SHOWN,
    );
}

/// "1,5", sem o ",0".
fn zoom_text(zoom: f64) -> String {
    let tenths = (zoom * 10.0).round() / 10.0;
    format!("{tenths}").replace('.', ",")
}

/// É este que vale? A câmera pode não dar bem o que se pediu.
fn is_zoom(zoom: &Zoom, choice: f64) -> bool {
    (zoom.now - choice).abs() <= 0.05
}

/// Os botões do zoom, ao lado da moldura. Só há o que escolher com mais de um.
fn zooms(desk: Desk) -> impl IntoView {
    let choices = Memo::new(move |_| {
        let zoom = desk.zoom.read();
        let zoom = zoom.as_ref().filter(|_| desk.is_running.get());
        let choices = zoom.map_or_default(|zoom| zoom.choices.clone());
        if choices.len() > 1 {
            choices
        } else {
            Vec::new()
        }
    });
    let button = move |choice: f64| {
        let is_on = Memo::new(move |_| {
            let zoom = desk.zoom.read();
            zoom.as_ref().is_some_and(|zoom| is_zoom(zoom, choice))
        });
        let text = zoom_text(choice);
        view! {
            <button
                type="button"
                class="scan-zoom"
                aria-label=format!("Zoom de {text} vez{}", if choice >= 2.0 { "es" } else { "" })
                aria-pressed=move || is_on.get().to_string()
                on:click=move |event| {
                    // Não é um toque na imagem.
                    event.stop_propagation();
                    desk.reader().set_zoom(choice);
                }
            >
                <span>{format!("{text}×")}</span>
            </button>
        }
    };
    move || {
        let choices = choices.get();
        (!choices.is_empty()).then(|| {
            view! {
                <div class="scan-zooms" role="group" aria-label="Zoom da câmera">
                    {choices.into_iter().map(button).collect_view()}
                </div>
            }
        })
    }
}

/// O lugar da imagem, com a moldura, os botões do zoom e o ponto em que se tocou. A câmera foca
/// sozinha: o toque só diz onde, e por isso não tem par no teclado.
pub(super) fn sight(desk: Desk, has_card: Signal<bool>) -> AnyView {
    let camera = desk.camera().unwrap_or_default();
    let tap = move || {
        let Tap { at: [x, y], .. } = desk.tapped.get()?;
        let place = format!("left: {x}px; top: {y}px");
        Some(view! { <div class="scan-tap" style=place></div> })
    };
    view! {
        <div class="scan-view" node_ref=camera on:click=move |event| focus_at(desk, &event)>
            // Os botões se medem a partir da moldura.
            <div class="scan-frame" class:seen=has_card>
                {zooms(desk)} {alerts(desk)}
            </div>
            {tap}
        </div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use super::{Zoom, is_zoom, zoom_text};

    #[test]
    fn the_zoom_is_written_short() {
        let texts = [1.0, 1.5, 2.0, 1.849].map(zoom_text);
        assert_eq!(texts, ["1", "1,5", "2", "1,8"]);
    }

    #[test]
    fn the_camera_may_miss_the_choice_by_a_little() {
        let zoom = Zoom {
            now: 1.53,
            start: 1.5,
            choices: vec![1.0, 1.5],
        };
        assert!(is_zoom(&zoom, 1.5) && !is_zoom(&zoom, 1.0));
    }
}
