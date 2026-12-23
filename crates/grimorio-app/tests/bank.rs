//! A thread do banco e o arquivo, fora do Android.

#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::unwrap_used, reason = "teste")]

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};
use std::{env, fs, process, thread};

use grimorio_app::bank::{Bank, open_file};
use grimorio_calls::answer;
use grimorio_core::csv::CardFinish;
use grimorio_core::deck_import::CardZone;
use grimorio_core::decks::NewDeckCard;
use grimorio_core::storage::{StoreError, StoreStatus};
use grimorio_store::Store;
use rusqlite::Connection;

/// Uma pasta por teste, apagada no fim.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = env::temp_dir().join(format!("grimorio-{name}-{}", process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn file(&self) -> PathBuf {
        self.0.join("grimorio.db")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn bank(file: PathBuf) -> Bank {
    Bank::start(move || open_file(&file), answer)
}

fn status(bank: &Bank) -> StoreStatus {
    let (sender, receiver) = channel();
    bank.open(move |status| sender.send(status).unwrap());
    receiver.recv_timeout(Duration::from_secs(30)).unwrap()
}

fn call(bank: &Bank, call: &str) -> Result<String, StoreError> {
    let (sender, receiver) = channel();
    bank.call(call.to_owned(), move |answer| sender.send(answer).unwrap());
    receiver.recv_timeout(Duration::from_secs(30)).unwrap()
}

fn create(name: &str) -> String {
    format!(r#"{{"Decks":{{"create":{{"name":"{name}","format":null}}}}}}"#)
}

/// Sem erro no arquivo e nas chaves?
fn is_whole(conn: &Connection) -> bool {
    let check: String = conn
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .unwrap();
    let mut keys = conn.prepare("PRAGMA foreign_key_check").unwrap();
    check == "ok" && !keys.exists([]).unwrap()
}

#[test]
fn calls_are_served_in_order_and_stay_in_the_file() {
    let folder = Folder::new("ordem");
    let bank = bank(folder.file());
    let (sender, receiver) = channel();
    for number in 0..200 {
        let sender = sender.clone();
        bank.call(create(&format!("Deck {number}")), move |answer| {
            answer.unwrap();
            sender.send(number).unwrap();
        });
    }
    drop(sender);
    assert!(receiver.iter().eq(0..200));
    drop(bank);

    let conn = Connection::open(folder.file()).unwrap();
    let mut names = conn
        .prepare("SELECT name FROM decks ORDER BY rowid")
        .unwrap();
    let names: Vec<String> = names
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let sent: Vec<String> = (0..200).map(|number| format!("Deck {number}")).collect();
    assert_eq!(names, sent);
}

#[test]
fn a_file_that_does_not_open_is_told_and_can_be_retried() {
    let folder = Folder::new("abertura");
    fs::write(folder.file(), "isto não é um banco".repeat(100)).unwrap();
    let bank = bank(folder.file());
    let failed = status(&bank);
    assert!(
        matches!(&failed, StoreStatus::Failed(StoreError::Failed(_))),
        "{failed:?}"
    );
    call(&bank, &create("Perdido")).unwrap_err();

    fs::remove_file(folder.file()).unwrap();
    // O pedido sozinho não tenta de novo: quem pede é a pessoa.
    call(&bank, &create("Perdido")).unwrap_err();
    assert_eq!(status(&bank), StoreStatus::Ready);
    call(&bank, &create("Gravado")).unwrap();
}

#[test]
fn a_newer_file_is_refused_and_left_alone() {
    let folder = Folder::new("versao");
    drop(open_file(&folder.file()).unwrap());
    let conn = Connection::open(folder.file()).unwrap();
    conn.pragma_update(None, "user_version", 99).unwrap();
    drop(conn);
    let before = fs::read(folder.file()).unwrap();
    let status = status(&bank(folder.file()));
    let refused = matches!(
        status,
        StoreStatus::Failed(StoreError::NewerSchema { found: 99, .. })
    );
    assert!(refused, "{status:?}");
    assert_eq!(fs::read(folder.file()).unwrap(), before);
}

#[test]
fn settling_waits_for_the_queue_up_to_the_limit() {
    let folder = Folder::new("fila");
    let bank = bank(folder.file());
    for number in 0..300 {
        bank.call(create(&format!("Deck {number}")), |answer| {
            answer.unwrap();
        });
    }
    assert!(bank.settle(Duration::from_secs(30)));
    let conn = Connection::open(folder.file()).unwrap();
    let decks: u32 = conn
        .query_row("SELECT COUNT(*) FROM decks", [], |row| row.get(0))
        .unwrap();
    assert_eq!(decks, 300);

    let slow = Bank::start(
        || Ok(()),
        |(): &mut (), _: &str| {
            thread::sleep(Duration::from_secs(2));
            String::new()
        },
    );
    slow.call(String::new(), |_| {});
    assert!(!slow.settle(Duration::from_millis(100)));
}

#[test]
fn an_older_file_is_brought_up_to_date() {
    let folder = Folder::new("antigo");
    // O esquema só tem a primeira versão: o arquivo mais velho que existe é o vazio.
    Connection::open(folder.file())
        .unwrap()
        .execute_batch("CREATE TABLE antiga (id); DROP TABLE antiga;")
        .unwrap();
    assert!(fs::metadata(folder.file()).unwrap().len() > 0);
    let bank = bank(folder.file());
    assert_eq!(status(&bank), StoreStatus::Ready);
    call(&bank, &create("Gravado")).unwrap();
    drop(bank);

    let conn = Connection::open(folder.file()).unwrap();
    let version: u32 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert!(version >= 1 && is_whole(&conn));
}

#[test]
fn a_panic_in_the_middle_of_a_write_leaves_nothing_half_done() {
    let folder = Folder::new("panico");
    let file = folder.file();
    drop(open_file(&file).unwrap());
    let conn = Connection::open(&file).unwrap();
    conn.execute(
        "INSERT INTO decks (id, name, sort_order, created_at) VALUES ('d', 'Deck', 0, 0)",
        [],
    )
    .unwrap();
    drop(conn);

    let opened = Arc::new(AtomicU32::new(0));
    let count = Arc::clone(&opened);
    let bank = Bank::start(
        move || {
            // Antes de o banco reabrir, o arquivo já está inteiro e com o deck.
            let before = file.with_extension("db-journal").exists();
            let conn = Connection::open(&file).unwrap();
            assert!(!before && is_whole(&conn));
            let decks: u32 = conn
                .query_row(
                    "SELECT COUNT(*) FROM decks WHERE name = 'Deck'",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(decks, 1);
            count.fetch_add(1, Ordering::SeqCst);
            Ok(conn)
        },
        |conn: &mut Connection, call: &str| {
            if call == "ler" {
                return "lido".into();
            }
            let tx = conn.transaction().unwrap();
            tx.execute("UPDATE decks SET name = 'Metade'", []).unwrap();
            tx.execute(
                "INSERT INTO decks (id, name, sort_order, created_at) VALUES ('m', 'Metade', 1, 0)",
                [],
            )
            .unwrap();
            panic!("no meio da gravação");
        },
    );
    assert_eq!(status(&bank), StoreStatus::Ready);
    assert_eq!(call(&bank, "gravar"), Err(StoreError::Interrupted));
    assert_eq!(call(&bank, "ler"), Ok("lido".into()));
    assert_eq!(status(&bank), StoreStatus::Ready);
    assert_eq!(opened.load(Ordering::SeqCst), 2);
}

const CHILD: &str = "GRIMORIO_TEST_FILE";
/// Em que carta da lista o processo para.
const STOP_AT: &str = "GRIMORIO_TEST_STOP_AT";
/// Quanto ele grava a mais antes de parar, em bytes.
const FILLER: &str = "GRIMORIO_TEST_FILLER";
const LINES: u32 = 2_000;

/// Troca a quantidade de todas as cartas do deck, numa gravação só.
fn replace_all(bank: &Bank, quantity: u32) {
    let cards: Vec<NewDeckCard> = (0..LINES)
        .map(|line| NewDeckCard {
            name: format!("Carta {line}"),
            zone: CardZone::Main,
            quantity,
            finish: CardFinish::Nonfoil,
            proxy: false,
            printing: None,
        })
        .collect();
    let cards = serde_json::to_string(&cards).unwrap();
    call(
        bank,
        &format!(r#"{{"Decks":{{"replace_cards":{{"deck":"d","cards":{cards}}}}}}}"#),
    )
    .unwrap();
}

/// O processo que morre: para no meio da gravação, até ser encerrado. Sozinho não faz nada.
#[test]
fn writer() {
    let Ok(file) = env::var(CHILD) else { return };
    let (line, filler) = (env::var(STOP_AT).unwrap(), env::var(FILLER).unwrap());
    let bank = Bank::start(
        move || {
            let conn = Connection::open(&file).unwrap();
            // Os dois só existem nesta conexão. A contagem acaba sozinha, para o processo
            // não ficar para sempre se ninguém o encerrar.
            conn.execute_batch(&format!(
                "CREATE TEMP VIEW long_wait AS
                   WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n LIMIT 100000000)
                   SELECT i FROM n;
                 CREATE TEMP TRIGGER stop AFTER UPDATE ON deck_cards
                 WHEN NEW.name = 'Carta {line}' BEGIN
                   INSERT INTO filler SELECT zeroblob({filler}) WHERE {filler} > 0;
                   SELECT COUNT(*) FROM long_wait;
                 END;"
            ))
            .unwrap();
            Store::new(conn)
        },
        answer,
    );
    replace_all(&bank, 2);
}

/// O Android encerra o processo sem avisar, em qualquer ponto de uma gravação.
#[test]
fn a_process_killed_in_the_middle_of_a_write_leaves_the_file_whole() {
    let folder = Folder::new("encerrado");
    let file = folder.file();
    drop(open_file(&file).unwrap());
    let conn = Connection::open(&file).unwrap();
    conn.execute_batch(
        "INSERT INTO decks (id, name, sort_order, created_at) VALUES ('d', 'Deck', 0, 0);
         CREATE TABLE filler (data);",
    )
    .unwrap();
    drop(conn);
    let bank = bank(file.clone());
    replace_all(&bank, 1);
    drop(bank);

    let journal = file.with_extension("db-journal");
    let stops = [
        (Stage::Prepared, LINES - 1),
        (Stage::Writing, LINES / 4),
        (Stage::Writing, LINES / 2),
        (Stage::Writing, LINES - 1),
    ];
    for (stage, line) in stops {
        let before = fs::read(&file).unwrap();
        kill_the_writer(&file, &before, stage, line);
        assert!(stage.is_reached(&file, &before), "{stage:?}, carta {line}");

        // Abre como o aplicativo, o que desfaz a gravação interrompida.
        let conn = open_file(&file).unwrap().into_connection();
        assert!(is_whole(&conn));
        let found: (u32, u32, u32, u32) = conn
            .query_row(
                "SELECT COUNT(*), MIN(quantity), MAX(quantity), (SELECT COUNT(*) FROM filler)
                 FROM deck_cards",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .unwrap();
        assert_eq!(found, (LINES, 1, 1, 0), "{stage:?}, carta {line}");
        // O diário que não chegou a valer fica no disco até a próxima gravação.
        assert_eq!(journal.exists(), stage == Stage::Prepared);
        conn.execute("UPDATE decks SET sort_order = sort_order + 1", [])
            .unwrap();
        assert!(!journal.exists());
    }
}

/// Em que pé está a gravação.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// O diário ainda não vale: o cabeçalho está zerado, e o banco não foi tocado.
    Prepared,
    /// O diário vale, e o que já estava no banco começou a ser trocado.
    Writing,
}

impl Stage {
    /// `before` é o arquivo do banco antes da gravação.
    fn is_reached(self, file: &Path, before: &[u8]) -> bool {
        let start = |path: &Path, size: usize| -> Option<Vec<u8>> {
            let mut bytes = vec![0; size];
            File::open(path).ok()?.read_exact(&mut bytes).ok()?;
            Some(bytes)
        };
        let Some(header) = start(&file.with_extension("db-journal"), 1) else {
            return false;
        };
        let is_untouched = start(file, before.len()).as_deref() == Some(before);
        match self {
            Self::Prepared => header == [0] && is_untouched,
            Self::Writing => header != [0] && !is_untouched,
        }
    }

    /// Quanto gravar para chegar aqui, em bytes. Só o que passa da memória que o `Store`
    /// dá às páginas (16 MiB) vai para o arquivo antes de confirmar.
    fn filler(self) -> u32 {
        match self {
            Self::Prepared => 0,
            Self::Writing => 20_000_000,
        }
    }
}

/// Encerra o processo quando a gravação chega a este ponto. Ele para na carta `line`.
fn kill_the_writer(file: &Path, before: &[u8], stage: Stage, line: u32) {
    let mut child = Command::new(env::current_exe().unwrap())
        .args(["writer", "--exact"])
        .env(CHILD, file)
        .env(STOP_AT, line.to_string())
        .env(FILLER, stage.filler().to_string())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let start = Instant::now();
    let mut is_there = false;
    while !is_there && start.elapsed() < Duration::from_secs(20) {
        thread::sleep(Duration::from_millis(5));
        is_there = stage.is_reached(file, before);
    }
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(is_there, "a gravação não chegou a {stage:?}");
}
