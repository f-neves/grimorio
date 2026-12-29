//! O índice de impressões no aparelho: o que a tela da câmera sabe dele e o que o banco faz com o
//! arquivo que chega. Quem lê as impressões é o [`ScanIndex`](crate::scan::ScanIndex).

use serde::{Deserialize, Serialize};

use crate::search::IndexFile;
use crate::storage::Reply;

/// O formato que o aplicativo lê. Está também no nome do manifesto publicado.
pub const PRINTS_FORMAT: u32 = 3;

/// O índice, visto da tela. Só no aplicativo.
pub trait PrintIndex {
    fn state(&self) -> PrintIndexState;
    /// Quem ouve. Um por vez: o novo toma o lugar do anterior. É também como se sabe que a câmera
    /// abriu: sem índice, o site diz o tamanho; com um velho, procura-se outro.
    fn watch(&self, changed: Box<dyn Fn(PrintIndexState)>);
    /// O toque da pessoa: baixar, ou tentar de novo.
    fn download(&self);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrintIndexState {
    /// De quando são os dados do índice em uso, começando por `AAAA-MM-DD`. Continua servindo
    /// enquanto outro baixa ou falha. Com `None`, a câmera não lê.
    pub ready: Option<String>,
    pub step: PrintIndexStep,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrintIndexStep {
    Idle,
    /// Não há índice, e a pessoa ainda não pediu. O tamanho em bytes, se o site já o disse.
    Offered {
        bytes: Option<u32>,
    },
    /// `bytes` é zero até o site dizer o tamanho.
    Loading {
        got: u32,
        bytes: u32,
    },
    Failed(PrintIndexError),
}

/// Por que não se baixou. O índice que havia continua valendo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrintIndexError {
    Offline,
    /// O site ainda não tem um que este aplicativo leia.
    NotPublished,
    /// O que chegou não confere.
    Broken,
    NoSpace,
    /// O detalhe é para o diagnóstico.
    Other(String),
}

/// O índice que está no aparelho.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrintsHere {
    pub updated_at: String,
    /// Já é hora de procurar outro: os dados têm mais de 7 dias, e a última procura, mais de um.
    pub is_due: bool,
}

/// Quem guarda o arquivo.
pub trait PrintIndexStore {
    /// `None` se não há índice que este programa leia.
    fn state(&self) -> Reply<Option<PrintsHere>>;
    /// Vai-se procurar outro. A procura seguinte, sem ninguém pedir, só daqui a um dia.
    fn checking(&self) -> Reply<()>;
    /// Começa a receber um arquivo.
    fn begin(&self, file: IndexFile) -> Reply<()>;
    /// O pedaço seguinte, como foi baixado, em base64.
    fn append(&self, part: String) -> Reply<()>;
    /// Confere o que chegou e troca o arquivo velho por ele. Com qualquer erro, o velho continua
    /// valendo.
    fn finish(&self) -> Reply<()>;
}
