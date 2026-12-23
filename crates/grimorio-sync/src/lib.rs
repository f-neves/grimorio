//! Os dados do usuário na conta do site antigo (ADR 0009). Só lê: não há aqui código que grave
//! na conta.

mod account;
mod tables;

pub use account::{Account, DownloadError, download};
pub use tables::Row;

/// Onde a sessão fica no `localStorage`. É outra chave, e não a do site antigo: sair de um não
/// tira do outro.
pub const SESSION_KEY: &str = "grimorio-conta";
