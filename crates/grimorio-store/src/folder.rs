//! Onde ficam os arquivos do índice de nomes. Cada lado grava do seu jeito, e nos dois o
//! arquivo só ganha o nome quando está inteiro.

#[cfg(target_arch = "wasm32")]
pub use browser::CardFolder;
#[cfg(not(target_arch = "wasm32"))]
pub use device::CardFolder;

use rusqlite::OpenFlags;

/// O começo do nome de todo arquivo do índice.
pub(crate) const PREFIX: &str = "cartas-";
/// O fim do nome do que está inteiro.
pub(crate) const SUFFIX: &str = ".db";

pub(crate) fn read_only() -> OpenFlags {
    OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX
}

#[cfg(not(target_arch = "wasm32"))]
mod device {
    use std::fs::{self, File};
    use std::io::{self, ErrorKind, Write};
    use std::path::PathBuf;

    use grimorio_core::storage::StoreError;
    use rusqlite::Connection;

    use super::{PREFIX, read_only};
    use crate::{Outcome, failed};

    /// Uma pasta do aparelho, só para o índice. É criada na primeira gravação.
    #[derive(Debug, Clone)]
    pub struct CardFolder(PathBuf);

    impl CardFolder {
        pub fn new(path: impl Into<PathBuf>) -> Self {
            Self(path.into())
        }

        pub(crate) fn names(&self) -> Outcome<Vec<String>> {
            let files = match fs::read_dir(&self.0) {
                Ok(files) => files,
                Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
                Err(error) => return Err(broken(&error)),
            };
            let names = files.filter_map(|file| file.ok()?.file_name().into_string().ok());
            Ok(names.filter(|name| name.starts_with(PREFIX)).collect())
        }

        pub(crate) fn write(&self, name: &str, bytes: &[u8]) -> Outcome<()> {
            let part = self.0.join(format!("{name}.parte"));
            let write = || {
                fs::create_dir_all(&self.0)?;
                let mut file = File::create(&part)?;
                file.write_all(bytes)?;
                // Sem isto, o nome novo poderia chegar ao disco antes do conteúdo.
                file.sync_all()?;
                drop(file);
                fs::rename(&part, self.0.join(name))
            };
            write().map_err(|error| {
                let _ = fs::remove_file(&part);
                broken(&error)
            })
        }

        pub(crate) fn open(&self, name: &str) -> Outcome<Connection> {
            Connection::open_with_flags(self.0.join(name), read_only()).map_err(failed)
        }

        pub(crate) fn remove(&self, name: &str) -> Outcome<()> {
            fs::remove_file(self.0.join(name)).map_err(|error| broken(&error))
        }
    }

    fn broken(error: &io::Error) -> StoreError {
        StoreError::Failed(format!("pasta do índice: {error}"))
    }
}

#[cfg(target_arch = "wasm32")]
mod browser {
    use std::fmt;

    use grimorio_core::storage::StoreError;
    use rsqlite_vfs::transfer::DbTransfer;
    use rsqlite_vfs::{OsCallback, VfsFilesManager};
    use rusqlite::Connection;
    use sqlite_wasm_vfs::sahpool::{OpfsSAHError, OpfsSAHPoolCfgBuilder, OpfsSAHPoolUtil, install};

    use super::{PREFIX, read_only};
    use crate::{Outcome, failed};

    /// Lugar para o índice velho e, durante a troca, o novo.
    const CAPACITY: usize = 2;
    /// O fim do nome de toda pasta do índice.
    const ENDING: &str = "-cartas";

    /// Uma pasta em OPFS só para o índice.
    /// Não pode ser a do banco: a falha ao gravar o nome de um arquivo fecha a pasta
    /// inteira.
    #[derive(Clone)]
    pub struct CardFolder {
        pool: OpfsSAHPoolUtil,
        vfs: String,
    }

    impl fmt::Debug for CardFolder {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.debug_tuple("CardFolder").field(&self.vfs).finish()
        }
    }

    impl CardFolder {
        /// Instala a pasta e o VFS dela, os dois com este nome. Se o que está gravado nela
        /// não se entende, como depois de uma queda de energia, ela é esvaziada: o índice
        /// se baixa de novo.
        ///
        /// O nome tem de acabar em `-cartas`: outra pasta, como a do banco, é recusada antes
        /// de ser tocada.
        pub async fn install<C: OsCallback + Default + 'static>(
            name: &str,
        ) -> Result<OpfsSAHPoolUtil, OpfsSAHError> {
            if !name.ends_with(ENDING) {
                return Err(OpfsSAHError::InvalidDirectory);
            }
            let folder = |is_new| {
                OpfsSAHPoolCfgBuilder::new()
                    .vfs_name(name)
                    .directory(name)
                    .initial_capacity(CAPACITY)
                    .clear_on_init(is_new)
                    .build()
            };
            match install::<C>(&folder(false), false).await {
                Err(OpfsSAHError::InvalidHeader { .. } | OpfsSAHError::DuplicateFilename(_)) => {
                    install::<C>(&folder(true), false).await
                }
                installed => installed,
            }
        }

        /// `vfs` é o nome com que a pasta foi instalada.
        pub fn new(pool: OpfsSAHPoolUtil, vfs: &str) -> Self {
            Self {
                pool,
                vfs: vfs.to_owned(),
            }
        }

        pub(crate) fn names(&self) -> Outcome<Vec<String>> {
            let names = self.pool.names().map_err(|error| broken(&error))?;
            let ours = names.into_iter().filter(|name| name.starts_with(PREFIX));
            Ok(ours.collect())
        }

        /// O nome só é dado depois dos bytes, com o arquivo já no disco.
        pub(crate) fn write(&self, name: &str, bytes: &[u8]) -> Outcome<()> {
            let written = self.pool.import_db(name, bytes);
            written.map_err(|error| broken(&error))
        }

        pub(crate) fn open(&self, name: &str) -> Outcome<Connection> {
            Connection::open_with_flags_and_vfs(name, read_only(), &*self.vfs).map_err(failed)
        }

        pub(crate) fn remove(&self, name: &str) -> Outcome<()> {
            let removed = self.pool.remove(name);
            removed.map(|_| ()).map_err(|error| broken(&error))
        }
    }

    fn broken(error: &OpfsSAHError) -> StoreError {
        StoreError::Failed(format!("pasta do índice: {error}"))
    }
}
