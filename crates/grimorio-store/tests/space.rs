//! Sem espaço no aparelho, em qualquer ponto da gravação.
#![expect(
    clippy::unwrap_used,
    reason = "num teste, o erro inesperado deve parar tudo"
)]

#[expect(dead_code, reason = "serve também aos outros testes do banco")]
mod common;

use common::{File, battery, dump, printing};
use grimorio_core::collection::{ImportId, NewCollectionCard};
use grimorio_core::csv::{CardCondition, CardFinish};
use grimorio_core::storage::StoreError;
use grimorio_store::Store;

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_dedicated_worker);

battery! {
    a_full_bank_changes_nothing
}

fn cards(count: u32) -> Vec<NewCollectionCard> {
    let new = |name: String| NewCollectionCard {
        printing: Some(printing(&name, "a")),
        name,
        location: None,
        quantity: 1,
        finish: CardFinish::Nonfoil,
        condition: CardCondition::NearMint,
        proxy: false,
        for_trade: false,
    };
    (0..count).map(|n| new(format!("Carta {n}"))).collect()
}

/// De página em página, até caber: a falta aparece em cada ponto da gravação.
fn a_full_bank_changes_nothing(file: &File) {
    let mut store = file.store();
    store.create_deck("Antes", None).unwrap();
    let cards = cards(150);
    let id = ImportId("lista".to_owned());
    let mut conn = store.into_connection();
    let before = dump(&conn);
    let mut pages: u32 = conn
        .query_row("PRAGMA page_count", [], |row| row.get(0))
        .unwrap();
    let mut failures = 0;
    loop {
        conn.query_row(&format!("PRAGMA max_page_count = {pages}"), [], |_| Ok(()))
            .unwrap();
        let mut store = Store::new(conn).unwrap();
        let written = store.import_collection(&id, &cards);
        conn = store.into_connection();
        if written.is_ok() {
            break;
        }
        assert_eq!(written.err(), Some(StoreError::NoSpace), "{pages} páginas");
        assert_eq!(dump(&conn), before, "{pages} páginas");
        failures += 1;
        pages += 1;
    }
    assert!(failures > 5, "{failures}");
    assert_ne!(dump(&conn), before);
}

/// A cota do navegador, na gravação de verdade.
#[cfg(target_arch = "wasm32")]
mod quota {
    use wasm_bindgen_test::wasm_bindgen_test;

    use super::*;

    /// Deixa os arquivos crescerem `room` vezes. Gravar por cima do que já existe sempre dá.
    const LIMIT: &str = "(() => {
        const files = FileSystemSyncAccessHandle.prototype;
        const write = files.write;
        files.write = function (bytes, options) {
            const end = (options?.at ?? 0) + bytes.byteLength;
            if (end > this.getSize() && globalThis.room-- <= 0) {
                throw new DOMException('cota provocada', 'QuotaExceededError');
            }
            return write.call(this, bytes, options);
        };
        globalThis.mend = () => { files.write = write; };
    })()";

    fn run(script: &str) {
        js_sys::eval(script).unwrap();
    }

    #[wasm_bindgen_test]
    async fn the_quota_of_the_browser_changes_nothing() {
        let file = File::new("cota").await;
        let mut store = file.store();
        store.create_deck("Antes", None).unwrap();
        let before = dump(&file.connect());
        let cards = cards(150);
        let id = ImportId("lista".to_owned());
        let mut room = 0;
        loop {
            run(&format!("globalThis.room = {room}"));
            run(LIMIT);
            let written = store.import_collection(&id, &cards);
            run("mend()");
            if written.is_ok() {
                break;
            }
            assert_eq!(written.err(), Some(StoreError::NoSpace), "{room}");
            assert_eq!(dump(&file.connect()), before, "{room}");
            room += 1;
        }
        assert!(room > 5, "{room}");
        assert_ne!(dump(&file.connect()), before);
    }
}
