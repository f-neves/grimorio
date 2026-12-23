//! Cliente do Supabase: entra na conta com e-mail e senha, mantém a sessão e lê tabelas.
//!
//! Não grava nada em tabela nenhuma. Não conhece o Grimório: quem usa diz as tabelas, as
//! colunas e onde a sessão fica.
//!
//! Senha, sessão, e-mail e corpo de resposta não aparecem em `Debug` nem em mensagem de erro.

mod client;
mod config;
mod error;
#[cfg(target_arch = "wasm32")]
mod fetch;
mod http;
mod public;
mod query;
mod secret;
mod session;

pub use client::{Page, Supabase};
pub use config::Config;
pub use error::Error;
#[cfg(target_arch = "wasm32")]
pub use fetch::{Fetch, LocalStorage};
pub use http::{Method, Pending, Request, Response, Transport, Unanswered};
pub use query::Select;
pub use secret::Secret;
pub use session::{SessionStorage, User};
