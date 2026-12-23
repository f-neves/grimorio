//! O arquivo de backup enquanto chega e é lido: fica no disco, numa pasta só dele, porque
//! pode ter centenas de megabytes. É dado do usuário, e some em toda saída.

use grimorio_core::storage::StoreError;

#[cfg(target_arch = "wasm32")]
pub use browser::BackupFolder;
#[cfg(target_arch = "wasm32")]
pub(crate) use browser::{Arrived, Arriving};
#[cfg(not(target_arch = "wasm32"))]
pub use device::BackupFolder;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use device::{Arrived, Arriving};

const FILE: &str = "backup.db";

fn no_space() -> StoreError {
    StoreError::Invalid("não há espaço livre no aparelho para ler o backup".into())
}

#[cfg(not(target_arch = "wasm32"))]
mod device {
    use std::fs::{self, File};
    use std::io::{self, ErrorKind, Write};
    use std::path::PathBuf;

    use grimorio_core::storage::StoreError;
    use rusqlite::Connection;

    use super::{FILE, no_space};
    use crate::folder::read_only;
    use crate::{Outcome, failed};

    /// Uma pasta do aparelho, só para o backup que chega.
    #[derive(Debug, Clone)]
    pub struct BackupFolder(PathBuf);

    impl BackupFolder {
        pub fn new(path: impl Into<PathBuf>) -> Self {
            Self(path.into())
        }

        /// Apaga o que uma queda deixou.
        pub(crate) fn sweep(&self) -> Outcome<()> {
            match fs::remove_file(self.0.join(FILE)) {
                Err(error) if error.kind() != ErrorKind::NotFound => Err(broken(&error)),
                _ => Ok(()),
            }
        }

        /// Abre lugar para um arquivo deste tamanho. Falha já, se não couber.
        pub(crate) fn begin(&self, size: u32) -> Outcome<Arriving> {
            self.sweep()?;
            let start = || {
                fs::create_dir_all(&self.0)?;
                let path = self.0.join(FILE);
                let file = File::create_new(&path)?;
                let arriving = Arriving {
                    file,
                    arrived: Arrived(path),
                };
                reserve(&arriving.file, size.into())?;
                Ok(arriving)
            };
            start().map_err(|error| broken(&error))
        }
    }

    /// O arquivo que chega. Largado no meio, some.
    #[derive(Debug)]
    pub(crate) struct Arriving {
        // Fecha antes de `arrived` o apagar.
        file: File,
        arrived: Arrived,
    }

    impl Arriving {
        /// Os pedaços vão na ordem: `_at` é onde o anterior acabou.
        pub(crate) fn write(&mut self, _at: u32, bytes: &[u8]) -> Outcome<()> {
            self.file.write_all(bytes).map_err(|error| broken(&error))
        }

        pub(crate) fn finish(mut self) -> Outcome<Arrived> {
            self.file.flush().map_err(|error| broken(&error))?;
            Ok(self.arrived)
        }
    }

    /// O arquivo inteiro. Some quando isto é largado, depois das conexões abertas nele.
    #[derive(Debug)]
    pub(crate) struct Arrived(PathBuf);

    impl Arrived {
        pub(crate) fn open(&self) -> Outcome<Connection> {
            Connection::open_with_flags(&self.0, read_only()).map_err(failed)
        }
    }

    impl Drop for Arrived {
        fn drop(&mut self) {
            // Se falhar, a próxima abertura do banco apaga.
            let _ = fs::remove_file(&self.0);
        }
    }

    #[cfg(any(target_os = "android", target_os = "linux"))]
    fn reserve(file: &File, size: u64) -> io::Result<()> {
        use rustix::fs::{FallocateFlags, fallocate};
        use rustix::io::Errno;
        match fallocate(file, FallocateFlags::empty(), 0, size) {
            // Este sistema de arquivos não sabe reservar: a falta aparece ao gravar.
            Err(Errno::OPNOTSUPP | Errno::NOSYS) => Ok(()),
            reserved => Ok(reserved?),
        }
    }

    #[cfg(not(any(target_os = "android", target_os = "linux")))]
    fn reserve(file: &File, size: u64) -> io::Result<()> {
        file.set_len(size)
    }

    fn broken(error: &io::Error) -> StoreError {
        match error.kind() {
            ErrorKind::StorageFull | ErrorKind::QuotaExceeded => no_space(),
            _ => StoreError::Failed(format!("pasta do backup: {error}")),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::{ErrorKind, StoreError, broken, no_space};

        #[test]
        fn a_full_disk_has_its_own_words() {
            for kind in [ErrorKind::StorageFull, ErrorKind::QuotaExceeded] {
                assert_eq!(broken(&kind.into()), no_space());
            }
            let other = broken(&ErrorKind::PermissionDenied.into());
            assert!(matches!(other, StoreError::Failed(_)));
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod browser {
    use std::fmt;

    use grimorio_core::storage::StoreError;
    use js_sys::Reflect;
    use rsqlite_vfs::transfer::{DbTransfer, ImportTarget};
    use rsqlite_vfs::{OsCallback, VfsFilesManager};
    use rusqlite::Connection;
    use sqlite_wasm_vfs::sahpool::{OpfsSAHError, OpfsSAHPoolCfgBuilder, OpfsSAHPoolUtil, install};

    use super::{FILE, no_space};
    use crate::folder::read_only;
    use crate::{Outcome, failed};

    /// O fim do nome de toda pasta de backup.
    const ENDING: &str = "-backup";

    /// Uma pasta em OPFS só para o backup que chega.
    /// Não pode ser a do banco nem a do índice: enquanto o arquivo chega, a pasta inteira
    /// fica ocupada, e uma falha nela a fecha.
    #[derive(Clone)]
    pub struct BackupFolder {
        pool: &'static OpfsSAHPoolUtil,
        vfs: String,
    }

    impl fmt::Debug for BackupFolder {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.debug_tuple("BackupFolder").field(&self.vfs).finish()
        }
    }

    impl BackupFolder {
        /// Instala a pasta e o VFS dela, os dois com este nome, e a esvazia: nada nela
        /// serve depois de uma queda.
        ///
        /// O nome tem de acabar em `-backup`: outra pasta, como a do banco, é recusada
        /// antes de ser tocada.
        pub async fn install<C: OsCallback + Default + 'static>(
            name: &str,
        ) -> Result<OpfsSAHPoolUtil, OpfsSAHError> {
            if !name.ends_with(ENDING) {
                return Err(OpfsSAHError::InvalidDirectory);
            }
            let folder = OpfsSAHPoolCfgBuilder::new()
                .vfs_name(name)
                .directory(name)
                .initial_capacity(1)
                .clear_on_init(true)
                .build();
            install::<C>(&folder, false).await
        }

        /// `vfs` é o nome com que a pasta foi instalada.
        ///
        /// O arquivo que chega guarda uma referência à pasta entre um pedaço e outro. Por
        /// isso o ponteiro para ela dura até o worker acabar: são uns bytes por vez que o
        /// banco abre.
        pub fn new(pool: OpfsSAHPoolUtil, vfs: &str) -> Self {
            Self {
                pool: Box::leak(Box::new(pool)),
                vfs: vfs.to_owned(),
            }
        }

        /// Apaga o que uma queda deixou. O arquivo que não chegou inteiro não tem nome, e
        /// a pasta o esvazia sozinha ao abrir.
        pub(crate) fn sweep(&self) -> Outcome<()> {
            let removed = self.pool.remove(FILE);
            removed.map(|_| ()).map_err(|error| broken(&error))
        }

        /// Abre lugar para um arquivo deste tamanho. Falha já, se não couber.
        pub(crate) fn begin(&self, size: u32) -> Outcome<Arriving> {
            self.sweep()?;
            let start = || {
                let mut arriving = Arriving {
                    target: self.pool.create_import(FILE, size.into())?,
                    arrived: Arrived(self.clone()),
                };
                // Gravar o último byte faz o navegador conferir a cota do arquivo inteiro.
                if let Some(last) = size.checked_sub(1) {
                    arriving.target.write_at(last.into(), &[0])?;
                }
                Ok(arriving)
            };
            start().map_err(|error| broken(&error))
        }
    }

    /// O arquivo que chega. Largado no meio, some.
    pub(crate) struct Arriving {
        // Solta a pasta antes de `arrived` a usar.
        target: <OpfsSAHPoolUtil as DbTransfer>::Target<'static>,
        arrived: Arrived,
    }

    impl fmt::Debug for Arriving {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.debug_tuple("Arriving").field(&self.arrived).finish()
        }
    }

    impl Arriving {
        /// Os pedaços vão na ordem: `at` é onde o anterior acabou.
        pub(crate) fn write(&mut self, at: u32, bytes: &[u8]) -> Outcome<()> {
            let written = self.target.write_at(at.into(), bytes);
            written.map_err(|error| broken(&error))
        }

        pub(crate) fn finish(self) -> Outcome<Arrived> {
            self.target.commit().map_err(|error| broken(&error))?;
            Ok(self.arrived)
        }
    }

    /// O arquivo inteiro. Some quando isto é largado, depois das conexões abertas nele.
    #[derive(Debug)]
    pub(crate) struct Arrived(BackupFolder);

    impl Arrived {
        pub(crate) fn open(&self) -> Outcome<Connection> {
            Connection::open_with_flags_and_vfs(FILE, read_only(), &*self.0.vfs).map_err(failed)
        }
    }

    impl Drop for Arrived {
        fn drop(&mut self) {
            // Se falhar, a próxima abertura do banco apaga.
            let _ = self.0.sweep();
        }
    }

    fn broken(error: &OpfsSAHError) -> StoreError {
        let is_full = match error {
            OpfsSAHError::Opfs { value, .. } => {
                let name = Reflect::get(value, &"name".into()).ok();
                name.and_then(|name| name.as_string()).as_deref() == Some("QuotaExceededError")
            }
            // Gravou menos do que se pediu: foi o que coube.
            OpfsSAHError::ShortIo { operation, .. } => *operation == "write file",
            OpfsSAHError::Cleanup { error, .. } => return broken(error),
            _ => false,
        };
        if is_full {
            no_space()
        } else {
            StoreError::Failed(format!("pasta do backup: {error}"))
        }
    }
}
