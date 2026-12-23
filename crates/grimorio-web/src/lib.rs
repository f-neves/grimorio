//! Ligação da tela com o banco: as chamadas da página viram mensagens para um
//! worker, o único que abre o SQLite, em OPFS (ADR 0003).

pub mod desk;
#[cfg(target_arch = "wasm32")]
mod envelope;
#[cfg(target_arch = "wasm32")]
mod locks;
#[cfg(target_arch = "wasm32")]
pub mod page;
#[cfg(any(test, all(target_arch = "wasm32", feature = "store")))]
mod patience;
#[cfg(all(target_arch = "wasm32", feature = "store"))]
pub mod worker;

use grimorio_core::storage::StoreStatus;
use serde::{Deserialize, Serialize};

/// Pedido da página para ficar com o banco que está em outra aba.
#[cfg(target_arch = "wasm32")]
pub(crate) const TAKE_OVER: &str = "take-over";

/// A marca da montagem, feita pelo `build.rs`.
#[cfg(target_arch = "wasm32")]
pub(crate) const PROTOCOL: &str = env!("GRIMORIO_PROTOCOL");

/// O que o worker conta à página sem ela pedir.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Notice {
    /// Sempre a primeira: de que montagem é o worker. Página de outra montagem não
    /// fala com ele, porque um campo que só um dos dois conhece sumiria calado.
    Hello(String),
    /// O worker está de pé e segura a trava com o nome dele. Quando ela se solta,
    /// ele morreu.
    Alive,
    Status(StoreStatus),
    /// O worker está lendo ou gravando, mandado pelo carregador a cada 10 s. É o que
    /// chega durante uma abertura longa, em que o SQLite não devolve a vez.
    Busy,
    /// Um pânico. O worker não serve mais.
    Broken(String),
    /// O `.js` e o `.wasm` do worker são de montagens diferentes. Quem conta é o
    /// carregador.
    Mismatched,
}
