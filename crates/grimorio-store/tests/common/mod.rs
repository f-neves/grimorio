//! O que muda entre o aparelho e o navegador, e as cartas inventadas da bateria.

use std::fmt::Write;

use grimorio_core::csv::CardFinish;
use grimorio_core::deck_import::CardZone;
use grimorio_core::decks::{NewDeckCard, NewPrinting, Printing};
use grimorio_store::{BackupFolder, CardFolder, Store};
use rusqlite::Connection;

/// Roda cada função da lista como teste nos dois lados. No navegador, num worker
/// e com o arquivo em OPFS.
macro_rules! battery {
    ($($(#[$($note:tt)*])* $name:ident)*) => {
        #[cfg(not(target_arch = "wasm32"))]
        mod native {
            $(#[test]
            $(#[$($note)*])*
            fn $name() {
                super::$name(&crate::common::File::new(stringify!($name)));
            })*
        }

        #[cfg(target_arch = "wasm32")]
        mod browser {
            use wasm_bindgen_test::wasm_bindgen_test;
            $(#[wasm_bindgen_test]
            $(#[$($note)*])*
            async fn $name() {
                super::$name(&crate::common::File::new(stringify!($name)).await);
            })*
        }
    };
}
pub(crate) use battery;

#[cfg(target_arch = "wasm32")]
struct Pool(sqlite_wasm_vfs::sahpool::OpfsSAHPoolUtil);

#[cfg(target_arch = "wasm32")]
impl std::fmt::Debug for Pool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Pool")
    }
}

/// Um arquivo de banco vazio, só do teste.
#[derive(Debug)]
pub(crate) struct File {
    path: String,
    #[cfg(target_arch = "wasm32")]
    pool: Pool,
    #[cfg(target_arch = "wasm32")]
    cards: Pool,
    #[cfg(target_arch = "wasm32")]
    backups: Pool,
}

impl File {
    pub(crate) fn store(&self) -> Store {
        self.with(self.connect())
    }

    /// Este banco com a pasta do backup.
    pub(crate) fn with(&self, conn: Connection) -> Store {
        Store::new(conn).unwrap().with_backups(self.backups())
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl File {
    pub(crate) fn new(name: &str) -> Self {
        let file = format!("grimorio-store-{}-{name}.db", std::process::id());
        let path = std::env::temp_dir().join(file);
        Self {
            path: path.to_str().unwrap().to_owned(),
        }
    }

    /// A pasta do índice de nomes, ao lado do banco.
    fn cards(&self) -> String {
        format!("{}-cartas", self.path)
    }

    pub(crate) fn folder(&self) -> CardFolder {
        CardFolder::new(self.cards())
    }

    fn backup_path(&self) -> std::path::PathBuf {
        format!("{}-backup", self.path).into()
    }

    pub(crate) fn backups(&self) -> BackupFolder {
        BackupFolder::new(self.backup_path())
    }

    /// Quantos arquivos há na pasta do backup.
    pub(crate) fn backup_files(&self) -> usize {
        std::fs::read_dir(self.backup_path()).map_or(0, Iterator::count)
    }

    /// Deixa um arquivo na pasta do backup, como uma queda deixaria.
    pub(crate) fn leave_backup(&self, bytes: &[u8]) {
        std::fs::create_dir_all(self.backup_path()).unwrap();
        std::fs::write(self.backup_path().join("backup.db"), bytes).unwrap();
    }

    /// Deixa um arquivo na pasta do índice, como sobra de outra vez.
    pub(crate) fn leave(&self, name: &str, bytes: &[u8]) {
        std::fs::create_dir_all(self.cards()).unwrap();
        std::fs::write(std::path::Path::new(&self.cards()).join(name), bytes).unwrap();
    }

    pub(crate) fn index_files(&self) -> Vec<String> {
        let files = std::fs::read_dir(self.cards()).unwrap();
        let names = files.map(|file| file.unwrap().file_name().into_string().unwrap());
        names.collect()
    }

    pub(crate) fn connect(&self) -> Connection {
        Connection::open(&self.path).unwrap()
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for File {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
        let _ = std::fs::remove_dir_all(self.cards());
        let _ = std::fs::remove_dir_all(self.backup_path());
    }
}

#[cfg(target_arch = "wasm32")]
impl File {
    const VFS: &str = "grimorio-teste";
    const CARDS: &str = "grimorio-teste-cartas";
    pub(crate) const BACKUPS: &str = "grimorio-teste-backup";

    pub(crate) async fn new(name: &str) -> Self {
        use rsqlite_vfs::VfsFilesManager;
        use sqlite_wasm_vfs::sahpool::{OpfsSAHPoolCfgBuilder, install};
        // Dois arquivos por teste: o banco e o diário dele.
        let config = OpfsSAHPoolCfgBuilder::new()
            .vfs_name(Self::VFS)
            .directory(Self::VFS)
            .clear_on_init(true)
            .build();
        let pool = install::<sqlite_wasm_rs::WasmOsCallback>(&config, false);
        let pool = pool.await.unwrap();
        pool.ensure_capacity(64).await.unwrap();
        // A pasta é a mesma para todos, e o índice não leva o nome do teste.
        let cards = CardFolder::install::<sqlite_wasm_rs::WasmOsCallback>(Self::CARDS);
        let cards = cards.await.unwrap();
        // Como no site: o velho e o novo, e nada mais.
        assert_eq!(cards.capacity(), 2);
        for name in cards.names().unwrap() {
            cards.remove(&name).unwrap();
        }
        let backups = BackupFolder::install::<sqlite_wasm_rs::WasmOsCallback>(Self::BACKUPS);
        let backups = backups.await.unwrap();
        assert_eq!(backups.capacity(), 1);
        Self {
            path: format!("{name}.db"),
            pool: Pool(pool),
            cards: Pool(cards),
            backups: Pool(backups),
        }
    }

    pub(crate) fn backups(&self) -> BackupFolder {
        BackupFolder::new(self.backups.0.clone(), Self::BACKUPS)
    }

    /// Quantos arquivos há na pasta do backup.
    pub(crate) fn backup_files(&self) -> usize {
        use rsqlite_vfs::VfsFilesManager;
        self.backups.0.len().unwrap()
    }

    /// Deixa um arquivo na pasta do backup, como uma queda deixaria.
    pub(crate) fn leave_backup(&self, bytes: &[u8]) {
        use rsqlite_vfs::transfer::DbTransfer;
        let left = self.backups.0.import_db_unchecked("backup.db", bytes);
        left.unwrap();
    }

    /// A pasta do backup, para soltar e retomar.
    pub(crate) fn backup_pool(&self) -> &sqlite_wasm_vfs::sahpool::OpfsSAHPoolUtil {
        &self.backups.0
    }

    pub(crate) fn folder(&self) -> CardFolder {
        CardFolder::new(self.cards.0.clone(), Self::CARDS)
    }

    /// A pasta do banco, onde o índice não deve ficar.
    pub(crate) fn wrong_folder(&self) -> CardFolder {
        CardFolder::new(self.pool.0.clone(), Self::VFS)
    }

    /// Solta e retoma as pastas, como quando o banco vai para outra aba e volta.
    pub(crate) async fn reopen(&self) {
        for pool in [&self.backups, &self.cards, &self.pool] {
            pool.0.pause().unwrap();
        }
        for pool in [&self.pool, &self.cards, &self.backups] {
            pool.0.resume().await.unwrap();
        }
    }

    pub(crate) fn leave(&self, name: &str, bytes: &[u8]) {
        use rsqlite_vfs::transfer::DbTransfer;
        self.cards.0.import_db_unchecked(name, bytes).unwrap();
    }

    pub(crate) fn index_files(&self) -> Vec<String> {
        use rsqlite_vfs::VfsFilesManager;
        self.cards.0.names().unwrap()
    }

    pub(crate) fn connect(&self) -> Connection {
        let flags = rusqlite::OpenFlags::default();
        Connection::open_with_flags_and_vfs(&self.path, flags, Self::VFS).unwrap()
    }
}

/// Milissegundos, pelo relógio do SQLite: o do Rust não existe no navegador.
pub(crate) fn now_ms() -> f64 {
    let clock = Connection::open_in_memory().unwrap();
    let sql = "SELECT unixepoch('subsec') * 1000.0";
    clock.query_row(sql, [], |row| row.get(0)).unwrap()
}

/// Escreve no terminal ou no console do navegador.
pub(crate) fn say(text: &str) {
    #[cfg(not(target_arch = "wasm32"))]
    println!("{text}");
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_test::console_log!("{text}");
}

/// Uma impressão inventada: a carta é `name`, e `edition` separa as edições.
pub(crate) fn printing(name: &str, edition: &str) -> Printing {
    Printing {
        id: format!("{name}-{edition}"),
        oracle_id: format!("oracle-{name}"),
        set_code: edition.to_owned(),
        collector_number: "1".to_owned(),
        lang: "en".to_owned(),
        name: name.to_owned(),
        printed_name: None,
        type_line: "Artifact".to_owned(),
        oracle_text: "Flying".to_owned(),
        mana_cost: "{1}".to_owned(),
        mana_value: 1.0,
        colors: vec![],
        color_identity: vec![],
        layout: "normal".to_owned(),
        has_back: false,
    }
}

/// Uma cópia comum no deck principal.
pub(crate) fn card(printing: Printing) -> NewDeckCard {
    NewDeckCard {
        name: printing.name.clone(),
        printing: Some(NewPrinting::Asked(printing)),
        ..pending("")
    }
}

/// Uma carta que só tem nome.
pub(crate) fn pending(name: &str) -> NewDeckCard {
    NewDeckCard {
        name: name.to_owned(),
        zone: CardZone::Main,
        quantity: 1,
        finish: CardFinish::Nonfoil,
        proxy: false,
        printing: None,
    }
}

const TABLES: [&str; 13] = [
    "decks",
    "deck_cards",
    "printings",
    "printing_names",
    "locations",
    "collection",
    "shared_cards",
    "imports",
    "custom_tags",
    "account_rows",
    "unknown_printings",
    "scan_batches",
    "scan_cards",
];

/// Todo o conteúdo do banco, em texto.
pub(crate) fn dump(conn: &Connection) -> String {
    let mut text = String::new();
    for table in TABLES {
        let order = match table {
            "unknown_printings" => "1",
            _ => "1, 2, 3",
        };
        let sql = format!("SELECT * FROM {table} ORDER BY {order}");
        let mut select = conn.prepare(&sql).unwrap();
        let columns = select.column_count();
        let mut rows = select.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            for column in 0..columns {
                write!(text, "{:?} ", row.get_ref(column).unwrap()).unwrap();
            }
            text.push('\n');
        }
    }
    text
}

/// Faz falhar a gravação de número `at` das próximas.
pub(crate) fn arm(conn: &Connection, at: u32) {
    let mut sql = "DROP TABLE IF EXISTS temp.fault;
                   CREATE TEMP TABLE fault (left_count INTEGER);"
        .to_owned();
    for table in TABLES {
        for action in ["INSERT", "UPDATE"] {
            write!(
                sql,
                "DROP TRIGGER IF EXISTS temp.fault_{table}_{action};
                 CREATE TEMP TRIGGER fault_{table}_{action} BEFORE {action} ON main.{table}
                 BEGIN
                   UPDATE fault SET left_count = left_count - 1;
                   SELECT RAISE(ABORT, 'falha provocada') FROM fault WHERE left_count = 0;
                 END;"
            )
            .unwrap();
        }
    }
    write!(sql, "INSERT INTO fault VALUES ({at});").unwrap();
    conn.execute_batch(&sql).unwrap();
}
