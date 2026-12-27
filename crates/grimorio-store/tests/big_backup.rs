//! Um backup do tamanho dos de verdade, do disco ao banco: quanto demora e quanta memória
//! ocupa. O arquivo é inventado, e feito na hora.
#![cfg(target_arch = "wasm32")]
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "num teste, o erro inesperado deve parar tudo"
)]

#[expect(
    dead_code,
    unused_macros,
    unused_imports,
    reason = "serve também aos outros testes do banco"
)]
mod common;

use core::arch::wasm32::memory_size;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use common::{File, now_ms, say};
use grimorio_core::backup::BackupAnswer;
use grimorio_core::collection::ImportId;
use grimorio_core::import::ImportChoice;
use rsqlite_vfs::VfsFilesManager;
use rsqlite_vfs::transfer::DbTransfer;
use rusqlite::{Connection, OpenFlags};
use sqlite_wasm_rs::WasmOsCallback;
use sqlite_wasm_vfs::sahpool::{OpfsSAHPoolCfgBuilder, install};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_dedicated_worker);

const SOURCE: &str = "grimorio-teste-origem";
/// O catálogo ocupa quase tudo, como no aplicativo antigo com dois decks.
const FILL: &str = "
    PRAGMA user_version = 31;
    INSERT INTO decks (id, name, created_at) VALUES (1, 'Um', 1), (2, 'Dois', 1);
    WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 100)
    INSERT INTO deck_cards (deck_id, name, scryfall_id, quantity, added_at)
    SELECT 1 + i % 2, 'Carta ' || i, printf('%08d-0000-4000-8000-000000000000', i), 1, 5 FROM n;
    WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 5000)
    INSERT INTO collection (name, match_key, scryfall_id, quantity, added_at)
    SELECT 'Carta ' || i, i, printf('%08d-0000-4000-8000-000000000000', i), 2, 5 FROM n;
    WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 100000)
    INSERT INTO card_index (oracle_id, english_name, scryfall_id, oracle_text, updated_at)
    SELECT printf('%08d-0000-4000-9000-000000000000', i), 'Carta ' || i,
           printf('%08d-0000-4000-8000-000000000000', i), printf('%.1400c', 'a'), 1 FROM n;";

fn megabytes() -> usize {
    memory_size(0) / 16
}

#[wasm_bindgen_test]
async fn a_backup_of_the_real_size() {
    let config = OpfsSAHPoolCfgBuilder::new()
        .vfs_name(SOURCE)
        .directory(SOURCE)
        .clear_on_init(true)
        .build();
    let source = install::<WasmOsCallback>(&config, false).await.unwrap();
    let conn = Connection::open_with_flags_and_vfs("a.db", OpenFlags::default(), SOURCE).unwrap();
    for step in include_str!("backup-antigo/esquema.sql")
        .split("-- versão ")
        .skip(1)
    {
        conn.execute_batch(step.split_once('\n').unwrap().1)
            .unwrap();
    }
    conn.execute_batch(FILL).unwrap();
    conn.close().unwrap();

    let file = File::new("grande").await;
    let mut store = file.store();
    let mut whole = source.begin_export("a.db").unwrap();
    let size = u32::try_from(whole.size()).unwrap();
    assert!(size > 140_000_000, "{size}");
    let mut part = vec![0; 1024 * 1024];
    let before = megabytes();
    let start = now_ms();
    store.begin_backup(size).unwrap();
    let mut at = 0;
    loop {
        let read = whole.read(&mut part).unwrap();
        if read == 0 {
            break;
        }
        store
            .append_backup(at, &STANDARD.encode(&part[..read]))
            .unwrap();
        at += u32::try_from(read).unwrap();
    }
    let arrived = now_ms();
    let totals = store.read_backup().unwrap();
    let (read, held) = (now_ms(), megabytes());
    let attempt = ImportId("a77e0000-0000-4000-8000-000000000001".to_owned());
    let answer = store.finish_backup(&attempt, ImportChoice::Everything, None);
    let done = match answer.unwrap() {
        BackupAnswer::Done(done) => done,
        answer => panic!("o banco está vazio: {answer:?}"),
    };
    let after = megabytes();
    say(&format!(
        "backup de {} MB: enviar {:.0} ms, ler {:.0} ms, gravar {:.0} ms, memória de {before} a {held} MB lido e {after} MB no fim",
        size / 1_000_000,
        arrived - start,
        read - arrived,
        now_ms() - read
    ));
    assert_eq!(done.summary.totals(), totals);
    assert_eq!(done.summary.decks.len(), 2);
    assert_eq!(done.summary.collection_lines, 5000);
    assert_eq!(done.summary.notices.without_card, 0);
    // Uma cópia do arquivo não caberia nisto.
    assert!(after < before + 60, "{before} -> {after}");
    drop(whole);
    source.clear().unwrap();
}
