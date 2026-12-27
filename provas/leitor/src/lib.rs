//! Lê a carta de um quadro da câmera: acha, recorta e tira o nome e o rodapé em texto.
//!
//! Quem decide que carta é são as regras do núcleo (`grimorio_core::scan`). A imagem não sai daqui.

mod find;
mod image;
mod lines;
mod read;
mod session;
mod shape;
#[cfg(test)]
mod tests;
mod watch;

use std::fmt;
use std::sync::Arc;

use rten::{RunOptions, ThreadPool};

pub use find::{find_card, guide};
pub use image::{Homography, Image, Point, Quad, Smooth};
pub use read::{Part, Reader, Reading, Spot};
pub use session::{Session, Shot, Step};
pub use watch::{Change, Look, View, Watcher, alike, name_in};

/// Uma fila de trabalho das redes. Nome e rodapé andam cada um na sua.
#[derive(Debug, Clone)]
pub struct Lane(Arc<ThreadPool>);

impl Lane {
    pub fn new(threads: usize) -> Self {
        Self(Arc::new(ThreadPool::with_num_threads(threads)))
    }
    fn options(&self) -> Option<RunOptions> {
        Some(RunOptions::default().with_thread_pool(Some(Arc::clone(&self.0))))
    }
}

#[derive(Debug)]
pub enum Fault {
    /// O arquivo da rede não abriu.
    Load(rten::LoadError),
    /// A rede não rodou.
    Run(rten::RunError),
    /// A rede devolveu outra coisa.
    Shape,
    /// Uma expressão de busca não compilou.
    Pattern(regex::Error),
    /// Uma das filas parou no meio.
    Thread,
    /// A imagem não tem três cores.
    Colors,
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Load(error) => write!(f, "a rede não abriu: {error}"),
            Self::Run(error) => write!(f, "a rede não rodou: {error}"),
            Self::Shape => f.write_str("a rede devolveu um formato que não se esperava"),
            Self::Pattern(error) => write!(f, "expressão de busca: {error}"),
            Self::Thread => f.write_str("a leitura parou no meio"),
            Self::Colors => f.write_str("a imagem precisa ter três cores"),
        }
    }
}

impl std::error::Error for Fault {}

impl From<rten::LoadError> for Fault {
    fn from(error: rten::LoadError) -> Self {
        Self::Load(error)
    }
}
impl From<rten::RunError> for Fault {
    fn from(error: rten::RunError) -> Self {
        Self::Run(error)
    }
}
impl From<regex::Error> for Fault {
    fn from(error: regex::Error) -> Self {
        Self::Pattern(error)
    }
}
