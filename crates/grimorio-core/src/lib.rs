//! Regras do Grimório: decks, coleção e cartas, sem entrada nem saída.
//!
//! Este crate não acessa rede, disco, relógio nem banco, e não depende de
//! nenhum outro crate do workspace. Compila igual para o aparelho e para o
//! navegador (`wasm32-unknown-unknown`).

pub mod account;
pub mod backup;
pub mod batch;
pub mod card_filter;
pub mod card_meta;
pub mod card_sort;
pub mod collation;
pub mod collection;
pub mod csv;
pub mod deck_import;
pub mod deck_limit;
pub mod deck_stats;
pub mod decks;
pub mod format_rules;
pub mod import;
pub mod print_index;
pub mod scan;
pub mod search;
pub mod storage;
pub mod tags;
pub mod text;
pub mod undo;
pub mod unicode;
