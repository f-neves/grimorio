//! Lê a carta de um quadro da câmera: acha, recorta e tira o nome e o rodapé em texto.
//!
//! Quem decide que carta é são as regras do núcleo (`grimorio_core::scan`). A imagem não sai daqui.

#![expect(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "contas de ponto da imagem: os lados cabem com folga, e o arredondamento é o que se mediu"
)]
#![expect(
    clippy::many_single_char_names,
    clippy::similar_names,
    reason = "os nomes da geometria: x, y, os quatro cantos, e a linha e a fila"
)]

mod engine;
mod find;
mod frame;
mod image;
mod lines;
mod read;
mod session;
mod shape;
mod sharp;
mod tell;
#[cfg(test)]
mod tests;
mod watch;

use std::fmt;

pub use engine::Lane;
pub use find::{find_card, guide};
pub use frame::{Frame, Plane, Turn};
pub use image::{Homography, Image, Point, Quad, Smooth};
pub use read::{EdgeSearch, Part, Reader, Reading, Spot};
pub use session::{Proxy, Session, Shot, Step, height_of};
pub use sharp::{Lack, light, sharpness};
pub use tell::{Hint, News, Teller};
pub use watch::{Change, Look, View, Watcher, alike, name_in};

#[derive(Debug)]
pub enum Fault {
    /// O arquivo da rede não abriu.
    Load(String),
    /// A rede não rodou.
    Run(String),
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

impl From<regex::Error> for Fault {
    fn from(error: regex::Error) -> Self {
        Self::Pattern(error)
    }
}
