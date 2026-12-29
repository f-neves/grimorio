//! O que as interfaces de banco têm em comum.

use std::borrow::Cow;
use std::error::Error;
use std::fmt;
use std::pin::Pin;

use serde::{Deserialize, Serialize};

use crate::batch::BatchId;

/// Resposta de uma chamada ao banco. Não empresta nada de quem chamou, então a
/// tela pode esperá-la numa tarefa à parte. Não é `Send`: a tela roda numa
/// thread só, no site e no aplicativo.
pub type Reply<T> = Pin<Box<dyn Future<Output = Result<T, StoreError>>>>;

/// O que pode dar errado numa chamada ao banco. Fora `Interrupted`, o banco fica
/// como estava antes dela.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum StoreError {
    /// Outra aba do navegador está com o banco aberto.
    InUse,
    /// O navegador não tem o que o banco precisa (OPFS e Web Locks), ou não os
    /// libera nesta janela.
    Unsupported,
    /// O banco caiu antes de responder. A gravação pode ter entrado ou não: é
    /// preciso reler.
    Interrupted,
    /// O banco foi gravado por uma versão mais nova do programa.
    NewerSchema { found: u32, supported: u32 },
    /// A página e o banco são de versões diferentes do programa, como na aba que ficou
    /// aberta durante uma publicação. Só recarregar a página resolve.
    OutdatedPage,
    /// O deck ou a carta não existe mais.
    NotFound,
    /// Já existe outro com este nome.
    NameTaken,
    /// O usuário já tem todas as etiquetas que cabem.
    TooManyTags,
    /// O banco já largou esta leitura por partes, por haver outras mais novas. A tela lê do
    /// começo.
    ReadDropped,
    /// Não há espaço livre no aparelho, ou o navegador não dá mais ao site. Vale para qualquer
    /// gravação, e nada dela entrou.
    NoSpace,
    /// O arquivo do backup ou as linhas da conta não estão mais aqui: o banco reabriu no meio,
    /// ou eles foram largados. A tela manda de novo, do começo.
    ArrivalLost,
    /// A coleção mudou depois, ou o banco já não lembra a gravação. Nada foi desfeito.
    CannotUndo,
    /// A leva da câmera existe, e o que está gravado dela não se lê. Repetir não muda nada: só
    /// fechá-la libera a câmera. Falha que pode passar nunca vem por aqui.
    UnreadableBatch(BatchId),
    /// O pedido não faz sentido, como uma carta sem nome.
    Invalid(Cow<'static, str>),
    /// Falha do banco ou do caminho até ele. O texto é para diagnóstico.
    Failed(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InUse => write!(f, "o banco está aberto em outra aba"),
            Self::Unsupported => write!(f, "este navegador não guarda dados no aparelho"),
            Self::Interrupted => write!(f, "o banco caiu antes de responder"),
            Self::NewerSchema { found, supported } => write!(
                f,
                "o banco é da versão {found}, e este programa conhece até a {supported}"
            ),
            Self::OutdatedPage => {
                write!(f, "a página e o banco são de versões diferentes")
            }
            Self::NotFound => write!(f, "não encontrado"),
            Self::NameTaken => write!(f, "já existe outro com este nome"),
            Self::TooManyTags => write!(
                f,
                "já são 5 mil etiquetas, contando as importadas, o máximo"
            ),
            Self::ReadDropped => write!(f, "a leitura foi largada antes do fim"),
            Self::NoSpace => write!(f, "não há espaço livre no aparelho"),
            Self::ArrivalLost => write!(f, "o que chegava se perdeu antes de entrar"),
            Self::CannotUndo => write!(f, "não dá mais para desfazer"),
            Self::UnreadableBatch(id) => write!(f, "a leva {} não se lê", id.0),
            Self::Invalid(reason) => write!(f, "pedido inválido: {reason}"),
            Self::Failed(detail) => write!(f, "falha no banco: {detail}"),
        }
    }
}

impl Error for StoreError {}

/// Se o banco está ao alcance da tela.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum StoreStatus {
    /// Abrindo. As chamadas feitas agora esperam.
    Opening,
    /// Aberto. A cada vez que chega aqui, a tela relê: outra aba pode ter gravado.
    Ready,
    /// Outra aba do navegador está com o banco. As chamadas voltam
    /// `StoreError::InUse`, e o banco abre sozinho quando a outra o soltar.
    InOtherTab(TakeOver),
    /// Não abriu. As chamadas voltam este erro.
    Failed(StoreError),
}

/// Em que pé está o pedido para a outra aba soltar o banco.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TakeOver {
    NotAsked,
    /// Enquanto a outra termina uma gravação, fica aqui.
    Asked,
    /// A outra não respondeu, nem para dizer que ainda grava: só resta fechá-la.
    NoAnswer,
}

/// Acompanha a abertura do banco.
pub trait StoreAccess {
    fn status(&self) -> StoreStatus;
    /// Chama `changed` a cada mudança, enquanto o banco existir.
    fn watch(&self, changed: Box<dyn Fn(StoreStatus)>);
    /// Pede à outra aba que termine a gravação e solte o banco. Só vale em
    /// `InOtherTab`.
    fn take_over(&self);
    /// Tenta abrir de novo, com outro worker no site. Só vale em `Failed` e, se a
    /// abertura demora, em `Opening`.
    fn retry(&self);
    /// O navegador prometeu não apagar o banco quando faltar espaço? `None` enquanto
    /// ele não respondeu, ou onde a pergunta não existe, como no aplicativo.
    fn is_persistent(&self) -> Option<bool> {
        None
    }
}
