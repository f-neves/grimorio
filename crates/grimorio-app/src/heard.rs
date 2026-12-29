//! O que a casca conta à página enquanto a câmera lê. Vai em texto, e nunca leva imagem.

use grimorio_core::scan::Decision;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Heard {
    /// Já se sabe a carta, e a edição ainda não.
    Name { reading: u32, name: String },
    /// A primeira leitura desde que a câmera ficou vazia. Vem antes da decisão desta.
    Unbroken { reading: u32, from: u32 },
    /// A última palavra sobre a carta.
    Decision {
        reading: u32,
        decision: Box<Decision>,
    },
    /// A carta saiu da câmera. Nada mais vem dela.
    Gone { reading: u32 },
    /// Só quando muda, e de novo a cada leitura. `None` apaga o aviso. A carta que sai o apaga sem ele.
    Hint(Option<Hint>),
    /// A linha da direita diz "Proxy".
    Proxy { reading: u32, is_certain: bool },
    /// O leitor parou sozinho. A frase é para a tela.
    Stopped(String),
    /// Quantos milissegundos se passaram da chegada do primeiro quadro da carta à última palavra sobre
    /// ela, só na tela de medida.
    Took { reading: u32, time: f32 },
    /// Os números de um quadro, só na tela de medida.
    Measure(Measure),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Hint {
    TooFar,
    TwoCards,
}

/// Quanto custou cada parte de um quadro, em milissegundos, e como a carta estava nele. O nome e o
/// rodapé andam ao mesmo tempo: a soma das partes passa do total.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Measure {
    pub reading: u32,
    /// A cópia do quadro, na thread da câmera. Fica fora do total.
    pub copying: f32,
    /// Do quadro da câmera à imagem.
    pub color: f32,
    pub outline: f32,
    pub name: f32,
    pub foot: f32,
    /// A linha da direita, nos quadros em que se leu.
    pub maker: Option<f32>,
    /// O acompanhamento e as regras, com o índice.
    pub decide: f32,
    /// Do quadro na mão do leitor até ele ficar livre.
    pub whole: f32,
    pub has_outline: bool,
    /// Quanto da altura do quadro a carta ocupa, de 0 a 1.
    pub height: f32,
    pub sharpness: Option<f32>,
    /// O rodapé deu algum texto.
    pub has_foot: bool,
}
