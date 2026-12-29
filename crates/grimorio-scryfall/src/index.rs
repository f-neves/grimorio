//! O índice de nomes: quando baixar outro, e a entrega dele ao banco.

use std::error::Error;
use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use grimorio_core::search::{CardIndex, IndexFile, Search};
use grimorio_core::storage::StoreError;
use serde::Deserialize;

use crate::client::Unreachable;

/// O formato que este programa lê. Está também no nome do manifesto.
const FORMAT: u32 = 1;
/// O manifesto, na mesma pasta do arquivo.
pub(crate) const MANIFEST: &str = "cartas-1.json";
/// Quanto do arquivo vai em cada mensagem ao banco. Entre uma e outra, ele atende a tela.
pub(crate) const PART: usize = 256 * 1024;

/// De onde vem o índice.
pub trait IndexSite {
    /// O arquivo com este nome, como está publicado.
    fn download(&self, name: &str) -> Search<Result<Vec<u8>, Unreachable>>;
}

#[derive(Debug, Deserialize)]
pub(crate) struct Manifest {
    format: u32,
    pub(crate) updated_at: String,
    pub(crate) file: String,
    /// O tamanho do arquivo como se baixa.
    #[serde(default)]
    pub(crate) bytes: u32,
    pub(crate) opened_bytes: u32,
    pub(crate) sha256: String,
}

/// Por que o índice não foi trocado. O que estava no aparelho continua valendo, e a
/// próxima abertura tenta de novo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefreshError {
    Offline,
    /// O manifesto não é o que se espera, como quando ainda não há índice publicado.
    Manifest(String),
    Store(StoreError),
}

impl fmt::Display for RefreshError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Offline => write!(f, "o índice de nomes não baixou"),
            Self::Manifest(detail) => write!(f, "manifesto do índice de nomes: {detail}"),
            Self::Store(error) => write!(f, "índice de nomes: {error}"),
        }
    }
}

impl Error for RefreshError {}

impl From<Unreachable> for RefreshError {
    fn from(_: Unreachable) -> Self {
        Self::Offline
    }
}

impl From<StoreError> for RefreshError {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

/// Baixa o índice se o aparelho não tem um, ou se o que tem está velho e há outro mais
/// novo. Diz se trocou.
pub async fn refresh_index(
    site: &dyn IndexSite,
    index: &dyn CardIndex,
) -> Result<bool, RefreshError> {
    let current = index.state().await?;
    if current.as_ref().is_some_and(|current| !current.is_old) {
        return Ok(false);
    }
    let manifest = read_manifest(&site.download(MANIFEST).await?, FORMAT, "cartas-")?;
    // As datas são sempre do mesmo relógio e do mesmo feitio: a ordem é a do texto.
    if current.is_some_and(|current| current.updated_at >= manifest.updated_at) {
        return Ok(false);
    }
    let file = IndexFile {
        sha256: manifest.sha256,
        opened_bytes: manifest.opened_bytes,
    };
    // Antes de baixar: o banco que não pode receber já diz.
    index.begin(file).await?;
    let bytes = site.download(&manifest.file).await?;
    for part in bytes.chunks(PART) {
        index.append(STANDARD.encode(part)).await?;
    }
    index.finish().await?;
    Ok(true)
}

pub(crate) fn read_manifest(
    bytes: &[u8],
    format: u32,
    prefix: &str,
) -> Result<Manifest, RefreshError> {
    let manifest: Manifest =
        serde_json::from_slice(bytes).map_err(|error| RefreshError::Manifest(error.to_string()))?;
    let is_plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '.');
    if manifest.format != format {
        let detail = format!("formato {}", manifest.format);
        return Err(RefreshError::Manifest(detail));
    }
    // O nome entra num endereço: só vale um arquivo da mesma pasta.
    if !manifest.file.starts_with(prefix) || !manifest.file.chars().all(is_plain) {
        let detail = format!("arquivo {}", manifest.file);
        return Err(RefreshError::Manifest(detail));
    }
    Ok(manifest)
}
