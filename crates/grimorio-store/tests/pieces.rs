//! Um arquivo de banco gravado em pedaços numa pasta em OPFS, sem ficar inteiro na memória.
#![cfg(target_arch = "wasm32")]
#![expect(
    clippy::unwrap_used,
    reason = "num teste, o erro inesperado deve parar tudo"
)]

use core::arch::wasm32::memory_size;

use rsqlite_vfs::VfsFilesManager;
use rsqlite_vfs::transfer::{DbImport, DbTransfer};
use rusqlite::{Connection, OpenFlags};
use sqlite_wasm_rs::WasmOsCallback;
use sqlite_wasm_vfs::sahpool::{OpfsSAHPoolCfgBuilder, OpfsSAHPoolUtil, install};
use wasm_bindgen_test::{console_log, wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_dedicated_worker);

type Import = DbImport<<OpfsSAHPoolUtil as DbTransfer>::Target<'static>>;

/// O que o banco guardaria entre um pedido da página e outro.
struct Holder {
    pool: &'static OpfsSAHPoolUtil,
    arriving: Option<Import>,
}

async fn pool(name: &str) -> OpfsSAHPoolUtil {
    let config = OpfsSAHPoolCfgBuilder::new()
        .vfs_name(name)
        .directory(name)
        .initial_capacity(2)
        .clear_on_init(true)
        .build();
    install::<WasmOsCallback>(&config, false).await.unwrap()
}

fn megabytes() -> usize {
    memory_size(0) / 16
}

#[wasm_bindgen_test]
async fn a_big_file_in_pieces() {
    let source = pool("prova-origem").await;
    let flags = OpenFlags::default();
    let conn = Connection::open_with_flags_and_vfs("a.db", flags, "prova-origem").unwrap();
    conn.execute_batch(
        "PRAGMA journal_mode = DELETE; PRAGMA cache_size = -2000; CREATE TABLE t (b BLOB);",
    )
    .unwrap();
    for _ in 0..150 {
        conn.execute("INSERT INTO t VALUES (randomblob(1000000))", [])
            .unwrap();
    }
    conn.close().unwrap();
    let mut file = source.begin_export("a.db").unwrap();
    let size = file.size();
    let before = megabytes();

    let target = pool("prova-destino").await;
    let mut holder = Holder {
        pool: Box::leak(Box::new(target.clone())),
        arriving: None,
    };
    let mut part = vec![0; 1024 * 1024];
    // Largado no meio, o lugar volta vazio e a pasta se solta.
    holder.arriving = Some(holder.pool.begin_import("b.db", size).unwrap());
    let read = file.read(&mut part).unwrap();
    holder
        .arriving
        .as_mut()
        .unwrap()
        .write(&part[..read])
        .unwrap();
    assert!(target.pause().is_err());
    holder.arriving = None;
    target.pause().unwrap();
    target.resume().await.unwrap();
    assert_eq!(target.names().unwrap(), Vec::<String>::new());
    drop(file);

    let clock = js_sys::Date::now();
    let mut file = source.begin_export("a.db").unwrap();
    holder.arriving = Some(holder.pool.begin_import("b.db", size).unwrap());
    loop {
        let read = file.read(&mut part).unwrap();
        if read == 0 {
            break;
        }
        holder
            .arriving
            .as_mut()
            .unwrap()
            .write(&part[..read])
            .unwrap();
    }
    holder.arriving.take().unwrap().finish().unwrap();
    let written = js_sys::Date::now();
    let conn = Connection::open_with_flags_and_vfs(
        "b.db",
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        "prova-destino",
    )
    .unwrap();
    let check: String = conn
        .query_row("PRAGMA quick_check(1)", [], |row| row.get(0))
        .unwrap();
    assert_eq!(check, "ok");
    let rows: u32 = conn
        .query_row("SELECT count(*) FROM t", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 150);
    conn.close().unwrap();
    target.remove("b.db").unwrap();
    let after = megabytes();
    console_log!(
        "PROVA {} MB: gravar {:.0} ms, conferir {:.0} ms, memória {before} -> {after} MB",
        size / 1_000_000,
        written - clock,
        js_sys::Date::now() - written
    );
    assert!(after < before + 30, "{before} -> {after}");
    drop(file);
    source.clear().unwrap();
}
