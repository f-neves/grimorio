//! A pasta do índice de impressões vista de fora: se o que há nela mudou desde a última vez.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::time::SystemTime;

/// O nome, o tamanho e a hora de cada índice.
type Files = BTreeSet<(OsString, u64, Option<SystemTime>)>;

/// Os índices da última vez em que se olhou.
#[derive(Debug, Default)]
pub struct Shelf(RefCell<Files>);

impl Shelf {
    /// Se os índices desta pasta são outros. A primeira vez com algum também conta.
    pub fn has_changed(&self, folder: &Path) -> bool {
        let files = fs::read_dir(folder).into_iter().flatten();
        let files = files.filter_map(|file| {
            let file = file.ok()?;
            // O que ainda está chegando tem outro fim de nome.
            file.path().extension().filter(|end| *end == "db")?;
            let about = file.metadata().ok()?;
            Some((file.file_name(), about.len(), about.modified().ok()))
        });
        let files: Files = files.collect();
        self.0.replace(files.clone()) != files
    }
}

#[cfg(test)]
mod tests {
    use std::{env, process};

    use super::*;

    #[test]
    fn only_another_index_counts() {
        let folder = env::temp_dir().join(format!("grimorio-prateleira-{}", process::id()));
        let shelf = Shelf::default();
        assert!(!shelf.has_changed(&folder), "nem a pasta existe");
        fs::create_dir_all(&folder).unwrap();
        let write = |name: &str| fs::write(folder.join(name), name).unwrap();

        write("impressoes-1.db");
        assert!(shelf.has_changed(&folder), "o primeiro");
        assert!(!shelf.has_changed(&folder), "o mesmo");
        // O seguinte ainda está chegando, e só vale inteiro, com o nome dele.
        write("impressoes-22.db.parte");
        assert!(!shelf.has_changed(&folder), "pela metade");
        let whole = folder.join("impressoes-22.db");
        fs::rename(folder.join("impressoes-22.db.parte"), whole).unwrap();
        fs::remove_file(folder.join("impressoes-1.db")).unwrap();
        assert!(shelf.has_changed(&folder), "trocado");
        assert!(!shelf.has_changed(&folder), "o mesmo, de novo");
        fs::write(folder.join("impressoes-22.db"), "outro conteúdo").unwrap();
        assert!(shelf.has_changed(&folder), "outro com o mesmo nome");

        fs::remove_dir_all(&folder).unwrap();
        assert!(shelf.has_changed(&folder), "sumiu");
    }
}
