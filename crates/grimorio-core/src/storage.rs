//! O que as interfaces de banco têm em comum.

use std::error::Error;
use std::fmt;
use std::pin::Pin;

/// Resposta de uma chamada ao banco. Não empresta nada de quem chamou, então a
/// tela pode esperá-la numa tarefa à parte. Não é `Send`: a tela roda numa
/// thread só, no site e no aplicativo.
pub type Reply<T> = Pin<Box<dyn Future<Output = Result<T, StoreError>>>>;

/// O que pode dar errado numa chamada ao banco. Em todos os casos, o banco fica
/// como estava antes dela.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    /// Outra aba do navegador está com o banco aberto.
    InUse,
    /// O banco foi gravado por uma versão mais nova do programa.
    NewerSchema { found: u32, supported: u32 },
    /// O deck ou a carta não existe mais.
    NotFound,
    /// O pedido não faz sentido, como uma carta sem nome.
    Invalid(&'static str),
    /// Falha do banco ou do caminho até ele. O texto é para diagnóstico.
    Failed(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InUse => write!(f, "o banco está aberto em outra aba"),
            Self::NewerSchema { found, supported } => write!(
                f,
                "o banco é da versão {found}, e este programa conhece até a {supported}"
            ),
            Self::NotFound => write!(f, "não encontrado"),
            Self::Invalid(reason) => write!(f, "pedido inválido: {reason}"),
            Self::Failed(detail) => write!(f, "falha no banco: {detail}"),
        }
    }
}

impl Error for StoreError {}
