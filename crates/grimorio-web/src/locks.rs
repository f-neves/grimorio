//! Web Locks: travas com nome, comuns a todas as abas do site. O navegador solta
//! a trava quando quem a segura morre.
//!
//! O `web-sys` ainda trata esta API como instável, então ela é chamada pelo nome.

use js_sys::{Function, Object, Promise, Reflect};
use wasm_bindgen::prelude::{Closure, JsValue};
use wasm_bindgen::{JsCast, intern};
use web_sys::AbortSignal;

/// Trava segurada até chamar [`Held::release`] ou o dono morrer.
#[derive(Debug)]
pub(crate) struct Held(Function);

impl Held {
    pub(crate) fn release(self) {
        let _ = self.0.call0(&JsValue::NULL);
    }
}

/// O navegador tem Web Locks?
#[cfg(feature = "store")]
pub(crate) fn are_supported() -> bool {
    manager().is_some()
}

fn manager() -> Option<Object> {
    let navigator = Reflect::get(&js_sys::global(), &intern("navigator").into()).ok()?;
    let locks = Reflect::get(&navigator, &intern("locks").into()).ok()?;
    locks.dyn_into().ok()
}

/// Entra na fila da trava `name` e chama `granted` quando chegar a vez. `signal`
/// tira da fila.
pub(crate) fn queue(
    name: &str,
    signal: Option<&AbortSignal>,
    granted: impl FnOnce(Held) + 'static,
) -> Result<(), JsValue> {
    let locks = manager().ok_or("sem Web Locks")?;
    let request: Function = Reflect::get(&locks, &"request".into())?.dyn_into()?;
    let options = Object::new();
    if let Some(signal) = signal {
        Reflect::set(&options, &"signal".into(), signal)?;
    }
    let on_grant = Closure::once_into_js(move || {
        let mut release = None;
        let held = Promise::new(&mut |resolve, _| release = Some(resolve));
        if let Some(release) = release {
            granted(Held(release));
        }
        held
    });
    let request: Promise = request
        .call3(&locks, &name.into(), &options, &on_grant)?
        .dyn_into()?;
    // Sair da fila rejeita o pedido: não é erro.
    wasm_bindgen_futures::spawn_local(async move {
        let _ = wasm_bindgen_futures::JsFuture::from(request).await;
    });
    Ok(())
}
