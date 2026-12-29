//! A pasta do índice de impressões: receber um arquivo, trocar o velho por ele e abrir o que há.
//! Só no aparelho. Quem o lê, a câmera, abre o seu e continua com ele se outro chegar.

use grimorio_core::print_index::PrintsHere;
use grimorio_core::search::IndexFile;
use grimorio_core::storage::StoreError;

use crate::{Outcome, Store};

#[cfg(not(target_arch = "wasm32"))]
pub use device::PrintFolder;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use device::Prints;

/// O site não lê cartas pela câmera.
#[cfg(target_arch = "wasm32")]
#[derive(Debug)]
pub(crate) enum Prints {}

#[cfg(target_arch = "wasm32")]
impl Prints {
    fn state(&self) -> Outcome<Option<PrintsHere>> {
        match *self {}
    }

    fn checking(&self) -> Outcome<()> {
        match *self {}
    }

    fn begin(&mut self, _: &IndexFile) -> Outcome<()> {
        match *self {}
    }

    fn append(&mut self, _: &str) -> Outcome<()> {
        match *self {}
    }

    fn finish(&mut self) -> Outcome<()> {
        match *self {}
    }
}

impl Store {
    fn prints(&mut self) -> Outcome<&mut Prints> {
        self.prints.as_mut().ok_or(StoreError::Unsupported)
    }

    /// `None` se não há índice de impressões que este programa leia.
    pub fn prints_here(&mut self) -> Outcome<Option<PrintsHere>> {
        self.prints()?.state()
    }

    /// Vai-se procurar outro índice de impressões.
    pub fn checking_prints(&mut self) -> Outcome<()> {
        self.prints()?.checking()
    }

    /// Começa a receber um índice de impressões. O que chegava antes é largado.
    pub fn begin_prints(&mut self, file: &IndexFile) -> Outcome<()> {
        self.prints()?.begin(file)
    }

    /// O pedaço seguinte, em base64.
    pub fn append_prints(&mut self, part: &str) -> Outcome<()> {
        self.prints()?.append(part)
    }

    /// Confere o que chegou e o põe no lugar do velho. Com qualquer erro, o velho continua valendo.
    pub fn finish_prints(&mut self) -> Outcome<()> {
        self.prints()?.finish()
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod device {
    use std::fs::{self, File};
    use std::io::{self, ErrorKind, Write};
    use std::path::{Path, PathBuf};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use grimorio_core::print_index::{PRINTS_FORMAT, PrintsHere};
    use grimorio_core::search::IndexFile;
    use grimorio_core::storage::StoreError;
    use rusqlite::Connection;

    use crate::cards::{Incoming, is_broken, not_started};
    use crate::folder::{file_error, read_only};
    use crate::prints::{PrintFile, date_of};
    use crate::{Outcome, Store, failed};

    const FOLDER: &str = "pasta do índice de impressões";
    /// O começo do nome de todo índice.
    const PREFIX: &str = "impressoes-";
    /// O fim do nome do que está inteiro e conferido.
    const SUFFIX: &str = ".db";
    /// Quando se procurou outro pela última vez, em segundos desde 1970.
    const CHECKED: &str = "conferido";
    /// Com quantos dias os dados pedem outro.
    const OLD: u32 = 7;
    /// Entre uma procura e a seguinte, se ninguém pede.
    const PAUSE: Duration = Duration::from_hours(24);

    /// Onde fica o índice de impressões. É criada na primeira gravação.
    #[derive(Debug, Clone)]
    pub struct PrintFolder(PathBuf);

    impl PrintFolder {
        pub fn new(path: impl Into<PathBuf>) -> Self {
            Self(path.into())
        }

        /// Abre o índice que há, para a câmera. Continua legível se outro tomar o lugar dele.
        /// `None` se não há, ou se o que havia se estragou: esse é apagado, para se baixar outro.
        pub fn open(&self) -> Outcome<Option<PrintFile>> {
            while let Some((name, _)) = self.current()? {
                let path = self.0.join(name);
                let error = match PrintFile::open(&path) {
                    Ok(file) => return Ok(Some(file)),
                    Err(error) => error,
                };
                // Se já não está lá, outro acaba de tomar o lugar dele.
                if path.exists() {
                    let conn = connect(&path)?;
                    if !is_broken(&conn) {
                        return Err(error);
                    }
                    drop(conn);
                    fs::remove_file(&path).map_err(|error| broken(&error))?;
                }
            }
            Ok(None)
        }

        /// O mais novo dos que este programa lê, com a data. Os outros são sobra.
        fn current(&self) -> Outcome<Option<(String, String)>> {
            let whole = self.names()?.into_iter();
            let whole = whole.filter(|name| name.ends_with(SUFFIX));
            let dated = whole.filter_map(|name| {
                let date = date_of(&connect(&self.0.join(&name)).ok()?, PRINTS_FORMAT);
                Some((name, date.ok()?))
            });
            Ok(dated.max_by(|a, b| (&a.1, &a.0).cmp(&(&b.1, &b.0))))
        }

        fn names(&self) -> Outcome<Vec<String>> {
            let files = match fs::read_dir(&self.0) {
                Ok(files) => files,
                Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
                Err(error) => return Err(broken(&error)),
            };
            let names = files.filter_map(|file| file.ok()?.file_name().into_string().ok());
            Ok(names.filter(|name| name.starts_with(PREFIX)).collect())
        }

        /// Apaga tudo menos este. Sem nenhum em uso, só o que não chegou inteiro: um que não abriu
        /// pode abrir da próxima vez. O que não sair agora sai na próxima abertura do banco.
        fn sweep(&self, kept: Option<&str>) {
            for name in self.names().unwrap_or_default() {
                let is_left = kept.is_some() || !name.ends_with(SUFFIX);
                if is_left && Some(&*name) != kept {
                    let _ = fs::remove_file(self.0.join(name));
                }
            }
        }

        /// Já se procurou outro há menos de um dia? Uma hora no futuro, de relógio acertado depois,
        /// não conta.
        fn has_checked(&self) -> bool {
            let text = fs::read_to_string(self.0.join(CHECKED)).unwrap_or_default();
            let Ok(at) = text.trim().parse() else {
                return false;
            };
            let since = now().checked_sub(Duration::from_secs(at));
            since.is_some_and(|since| since < PAUSE)
        }
    }

    fn now() -> Duration {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        now.unwrap_or_default()
    }

    fn connect(path: &Path) -> Outcome<Connection> {
        Connection::open_with_flags(path, read_only()).map_err(failed)
    }

    fn broken(error: &io::Error) -> StoreError {
        file_error(FOLDER, error)
    }

    /// A pasta e o que está chegando.
    #[derive(Debug)]
    pub(crate) struct Prints {
        folder: PrintFolder,
        incoming: Option<Incoming>,
    }

    impl Prints {
        pub(super) fn state(&self) -> Outcome<Option<PrintsHere>> {
            let Some((name, updated_at)) = self.folder.current()? else {
                return Ok(None);
            };
            // Data que o SQLite não entende conta como velha.
            let sql = "SELECT COALESCE(julianday('now') - julianday(?1) > ?2, 1)";
            let conn = connect(&self.folder.0.join(name))?;
            let is_old: bool = conn
                .query_row(sql, (&updated_at, OLD), |row| row.get(0))
                .map_err(failed)?;
            Ok(Some(PrintsHere {
                updated_at,
                is_due: is_old && !self.folder.has_checked(),
            }))
        }

        pub(super) fn checking(&self) -> Outcome<()> {
            let folder = &self.folder.0;
            let write = || {
                fs::create_dir_all(folder)?;
                fs::write(folder.join(CHECKED), now().as_secs().to_string())
            };
            write().map_err(|error| broken(&error))
        }

        pub(super) fn begin(&mut self, file: &IndexFile) -> Outcome<()> {
            self.incoming = None;
            self.incoming = Some(Incoming::new(file)?);
            Ok(())
        }

        pub(super) fn append(&mut self, part: &str) -> Outcome<()> {
            let incoming = self.incoming.take().ok_or_else(not_started)?;
            self.incoming = Some(incoming.append(part)?);
            Ok(())
        }

        pub(super) fn finish(&mut self) -> Outcome<()> {
            let incoming = self.incoming.take().ok_or_else(not_started)?;
            let name = format!("{PREFIX}{}{SUFFIX}", incoming.short_hash());
            let bytes = incoming.finish()?;
            let folder = &self.folder;
            if folder.current()?.is_some_and(|(old, _)| old == name) {
                return Ok(());
            }
            let part = folder.0.join(format!("{name}.parte"));
            let write = || {
                fs::create_dir_all(&folder.0)?;
                let mut file = File::create(&part)?;
                file.write_all(&bytes)?;
                // Sem isto, o nome novo poderia chegar ao disco antes do conteúdo.
                file.sync_all()
            };
            let written = write().map_err(|error| broken(&error));
            drop(bytes);
            // Tem de abrir como a câmera o abre, antes de o velho sair.
            let checked = written.and_then(|()| {
                let opened = PrintFile::open(&part).map(drop);
                opened.map_err(|error| StoreError::Invalid(error.to_string().into()))?;
                fs::rename(&part, folder.0.join(&name)).map_err(|error| broken(&error))
            });
            if let Err(error) = checked {
                let _ = fs::remove_file(&part);
                return Err(error);
            }
            folder.sweep(Some(&name));
            Ok(())
        }
    }

    impl Store {
        /// Liga o índice de impressões desta pasta, e apaga dela o que sobrou de outra vez.
        #[must_use]
        pub fn with_prints(self, folder: PrintFolder) -> Self {
            if let Ok(current) = folder.current() {
                folder.sweep(current.as_ref().map(|(name, _)| &**name));
            }
            Self {
                prints: Some(Prints {
                    folder,
                    incoming: None,
                }),
                ..self
            }
        }
    }
}
