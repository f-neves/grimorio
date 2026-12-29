//! Banco local do Grimório, em SQLite. O mesmo código roda no aparelho e no
//! navegador (ADR 0003).
//!
//! Aqui tudo é síncrono. Quem abre o arquivo e liga estas chamadas às interfaces
//! assíncronas do `grimorio-core` é a casca do aplicativo ou o worker do site.

mod account;
mod arrival;
mod backup;
mod cards;
mod collection;
mod decks;
mod enter;
mod folder;
mod guard;
mod known;
mod lines;
mod names;
mod owners;
mod print_folder;
#[cfg(not(target_arch = "wasm32"))]
mod prints;
mod reads;
mod rows;
mod schema;
mod tags;
mod undo;
mod usage;

use std::fmt::{self, Write as _};

pub use arrival::BackupFolder;
pub use folder::CardFolder;
use grimorio_core::storage::StoreError;
#[cfg(not(target_arch = "wasm32"))]
pub use print_folder::PrintFolder;
#[cfg(not(target_arch = "wasm32"))]
pub use prints::PrintFile;
use rusqlite::{Connection, ErrorCode, Transaction};
use sha2::{Digest, Sha256};

/// O banco aberto, com o esquema em dia.
pub struct Store {
    conn: Connection,
    /// O índice de nomes, se quem abriu o banco disse onde ele fica.
    cards: Option<cards::Cards>,
    /// Por que a pasta do índice não abriu.
    cards_error: Option<StoreError>,
    /// O índice de impressões, se há câmera.
    prints: Option<print_folder::Prints>,
    /// Onde o backup fica enquanto chega, ou por que não há onde.
    backups: Result<BackupFolder, StoreError>,
    /// O backup do aplicativo antigo que está chegando.
    backup: Option<backup::Incoming>,
    /// As linhas da conta que estão chegando ou esperam a resposta.
    account: Option<account::Incoming>,
    /// As leituras da coleção que a página ainda não acabou de receber, da que está parada há
    /// mais tempo à que respondeu por último.
    reads: Vec<reads::Rest>,
    /// O que ainda se pode desfazer na coleção.
    undo: undo::Ledger,
}

impl fmt::Debug for Store {
    /// Sem o que está chegando, que é do usuário.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Store").finish_non_exhaustive()
    }
}

type Outcome<T> = Result<T, StoreError>;

impl Store {
    /// Recebe a conexão já aberta, porque cada lado abre o arquivo do seu jeito,
    /// e aplica as migrações que faltam.
    pub fn new(mut conn: Connection) -> Outcome<Self> {
        schema::prepare(&mut conn)?;
        reads::count_changes(&conn)?;
        Ok(Self {
            conn,
            cards: None,
            cards_error: None,
            prints: None,
            backups: Err(StoreError::Failed("sem pasta para o backup".to_owned())),
            backup: None,
            account: None,
            reads: Vec::new(),
            undo: undo::Ledger::default(),
        })
    }

    /// Devolve a conexão, para fechar ou copiar o arquivo.
    pub fn into_connection(self) -> Connection {
        reads::stop_counting(&self.conn);
        self.conn
    }

    /// Roda `work` numa transação. Qualquer erro desfaz tudo.
    fn write<T>(&mut self, work: impl FnOnce(&Transaction<'_>) -> Outcome<T>) -> Outcome<T> {
        let tx = self.conn.transaction().map_err(failed)?;
        let value = work(&tx)?;
        tx.commit().map_err(failed)?;
        Ok(value)
    }
}

/// A soma, em hexadecimal.
fn sha256(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        // Escrever num texto não falha.
        let _ = write!(text, "{byte:02x}");
    }
    text
}

fn failed(error: rusqlite::Error) -> StoreError {
    match error {
        rusqlite::Error::QueryReturnedNoRows => StoreError::NotFound,
        // No navegador, é também a cota do site: a pasta dá este código.
        other if other.sqlite_error_code() == Some(ErrorCode::DiskFull) => StoreError::NoSpace,
        other => StoreError::Failed(other.to_string()),
    }
}
