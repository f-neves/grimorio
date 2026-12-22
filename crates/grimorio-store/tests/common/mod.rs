//! O que muda entre o aparelho e o navegador, e as cartas inventadas da bateria.

use grimorio_core::card_meta::Color;
use grimorio_core::csv::CardFinish;
use grimorio_core::deck_import::CardZone;
use grimorio_core::decks::{NewDeckCard, Printing};
use grimorio_store::Store;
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

/// Um arquivo de banco vazio, só do teste.
#[derive(Debug)]
pub(crate) struct File {
    path: String,
}

impl File {
    pub(crate) fn store(&self) -> Store {
        Store::new(self.connect()).unwrap()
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

    pub(crate) fn connect(&self) -> Connection {
        Connection::open(&self.path).unwrap()
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for File {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

#[cfg(target_arch = "wasm32")]
impl File {
    const VFS: &str = "grimorio-teste";

    pub(crate) async fn new(name: &str) -> Self {
        use sqlite_wasm_vfs::sahpool::{OpfsSAHPoolCfgBuilder, install};
        let config = OpfsSAHPoolCfgBuilder::new()
            .vfs_name(Self::VFS)
            .directory(Self::VFS)
            .clear_on_init(true)
            .build();
        let pool = install::<sqlite_wasm_rs::WasmOsCallback>(&config, false)
            .await
            .unwrap();
        // Dois arquivos por teste: o banco e o diário dele.
        pool.ensure_capacity(64).await.unwrap();
        Self {
            path: format!("{name}.db"),
        }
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

pub(crate) fn creature(name: &str, value: f64, colors: &[Color], identity: &[Color]) -> Printing {
    Printing {
        type_line: "Legendary Creature".to_owned(),
        mana_value: value,
        colors: colors.to_vec(),
        color_identity: identity.to_vec(),
        ..printing(name, "one")
    }
}

/// Uma cópia comum no deck principal.
pub(crate) fn card(printing: Printing) -> NewDeckCard {
    NewDeckCard {
        name: printing.name.clone(),
        printing: Some(printing),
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
