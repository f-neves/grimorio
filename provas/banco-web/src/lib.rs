//! Prova 4: o mesmo código de consulta no aplicativo e no site.

pub mod db;
pub mod sample;

#[cfg(target_arch = "wasm32")]
mod worker;
