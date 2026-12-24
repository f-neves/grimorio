//! O índice de nomes: receber, trocar, sobreviver ao que dá errado e procurar.
#![expect(
    clippy::unwrap_used,
    reason = "num teste, o erro inesperado deve parar tudo"
)]

#[expect(dead_code, reason = "serve também aos outros testes do banco")]
mod common;

use std::fmt::Write as _;
use std::io::Write as _;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use common::{File, battery};
use flate2::Compression;
use flate2::write::GzEncoder;
use grimorio_core::decks::Printing;
use grimorio_core::search::{IndexFile, Listed};
use grimorio_core::storage::StoreError;
use grimorio_store::Store;
use rusqlite::Connection;
use sha2::{Digest, Sha256};

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_dedicated_worker);

battery! {
    a_new_index_takes_the_place_of_the_old
    a_wrong_file_leaves_the_old
    leftovers_are_swept
    a_store_without_a_folder
    by_part_of_the_name
    by_whole_name
    by_the_typed_name
    an_index_without_the_playtest_mark
    the_first_programs_read_the_new_file
    a_question_does_not_cost_the_index
    a_file_that_spoils_is_dropped
    a_folder_that_did_not_open
    an_old_index_does_not_bring_the_back_colors
}

const OLD: &str = "2020-01-01T00:00:00+00:00";
/// No futuro, para o teste não envelhecer.
const NEW: &str = "2999-01-01T00:00:00+00:00";

/// Um índice pequeno, com o esquema de verdade.
fn index(updated_at: &str, format: u32) -> Vec<u8> {
    index_with(updated_at, format, "")
}

/// O mesmo, com o que `more` acrescenta.
fn index_with(updated_at: &str, format: u32, more: &str) -> Vec<u8> {
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(include_str!("../../grimorio-index/src/schema.sql"))
        .unwrap();
    conn.pragma_update(None, "user_version", format).unwrap();
    conn.execute("INSERT INTO about VALUES (?1)", [updated_at])
        .unwrap();
    let cards = [
        ("Opt", None, "opt"),
        ("Opt", Some("Optar"), "optar"),
        ("Fire // Ice", None, "fire // ice"),
        ("Ice Storm", None, "ice storm"),
        ("Drop of Honey", None, "drop of honey"),
        ("Adopt", None, "adopt"),
        (
            "Aether Sting",
            Some("Ferroada do Æther"),
            "ferroada do aether",
        ),
        // Sinais que o teclado não tem.
        ("Non\u{2011}Human Ice®", None, "non\u{2011}human ice®"),
    ];
    for (at, (name, printed, key)) in (1_u8..).zip(cards) {
        // As duas primeiras são a mesma carta.
        let card = at.max(2);
        conn.execute(
            "INSERT OR IGNORE INTO cards
             VALUES (?1, ?2, ?3, 'Instant', 'Scry 1.', '{U}', 1.5, 'U', 'WU')",
            (card, vec![card; 16], name),
        )
        .unwrap();
        conn.execute(
            "INSERT INTO printings VALUES (?1, ?2, ?3, 'abc', '7', ?4, ?5, 'normal', 0)",
            (
                at,
                card,
                vec![at + 0xa0; 16],
                if printed.is_some() { "pt" } else { "en" },
                printed,
            ),
        )
        .unwrap();
        conn.execute("INSERT INTO names VALUES (?1, 0, ?2)", (key, at))
            .unwrap();
    }
    // "Drop of Honey" faz de carta de teste de jogo.
    conn.execute("INSERT INTO playtest VALUES (5)", []).unwrap();
    conn.execute("INSERT INTO names VALUES ('ice', 1, 3)", [])
        .unwrap();
    conn.execute_batch(more).unwrap();
    conn.serialize("main").unwrap().to_vec()
}

fn announced(bytes: &[u8]) -> IndexFile {
    let mut sha256 = String::new();
    for byte in Sha256::digest(bytes) {
        write!(sha256, "{byte:02x}").unwrap();
    }
    IndexFile {
        sha256,
        opened_bytes: bytes.len().try_into().unwrap(),
    }
}

fn zipped(bytes: &[u8]) -> Vec<u8> {
    let mut zip = GzEncoder::new(Vec::new(), Compression::fast());
    zip.write_all(bytes).unwrap();
    zip.finish().unwrap()
}

fn send(store: &mut Store, file: &IndexFile, body: &[u8]) -> Result<(), StoreError> {
    store.begin_index(file)?;
    for part in body.chunks(1000) {
        store.append_index(&STANDARD.encode(part))?;
    }
    store.finish_index()
}

fn open(file: &File) -> Store {
    file.store().with_cards(file.folder())
}

/// A data do índice em uso, e se está velho.
fn state(store: &Store) -> Option<(String, bool)> {
    let state = store.index_state().unwrap();
    state.map(|state| (state.updated_at, state.is_old))
}

fn a_new_index_takes_the_place_of_the_old(file: &File) {
    let mut store = open(file);
    assert_eq!(state(&store), None);
    assert_eq!(store.index_containing("opt", 9), Ok(vec![]));

    let old = index(OLD, 1);
    send(&mut store, &announced(&old), &zipped(&old)).unwrap();
    assert_eq!(state(&store), Some((OLD.to_owned(), true)));
    // O servidor que faz o navegador descomprimir.
    let new = index(NEW, 1);
    send(&mut store, &announced(&new), &new).unwrap();
    assert_eq!(state(&store), Some((NEW.to_owned(), false)));
    assert_eq!(file.index_files().len(), 1);
    // O mesmo outra vez não muda nada.
    send(&mut store, &announced(&new), &zipped(&new)).unwrap();
    drop(store);

    let mut store = open(file);
    assert_eq!(state(&store), Some((NEW.to_owned(), false)));
    assert_eq!(store.index_containing("opt", 1).unwrap()[0].name, "Opt");
}

fn a_wrong_file_leaves_the_old(file: &File) {
    let mut store = open(file);
    let old = index(OLD, 1);
    send(&mut store, &announced(&old), &zipped(&old)).unwrap();

    let new = index(NEW, 1);
    let (right, zip) = (announced(&new), zipped(&new));
    let short = IndexFile {
        opened_bytes: 100,
        ..right.clone()
    };
    let other_format = index(NEW, 2);
    let outside = IndexFile {
        sha256: "../../grimorio".to_owned(),
        ..right.clone()
    };
    for (what, file, body) in [
        ("cortado", &right, &zip[..zip.len() / 2]),
        ("vazio", &right, &[][..]),
        ("outro conteúdo", &right, &zipped(&old)[..]),
        ("maior que o anunciado", &short, &zip[..]),
        ("nome de fora", &outside, &zip[..]),
        (
            "outro formato",
            &announced(&other_format),
            &zipped(&other_format)[..],
        ),
        ("nem banco é", &announced(b"nada"), b"nada"),
    ] {
        send(&mut store, file, body).unwrap_err();
        assert_eq!(state(&store), Some((OLD.to_owned(), true)), "{what}");
    }
    assert_eq!(file.index_files().len(), 1);
    // Pedaço sem começo, como depois de o banco trocar de aba.
    store.append_index("AAAA").unwrap_err();
    store.finish_index().unwrap_err();
    // E o certo ainda entra.
    send(&mut store, &right, &zip).unwrap();
    assert_eq!(state(&store), Some((NEW.to_owned(), false)));
}

/// O que fica quando o programa morre entre gravar o novo e apagar o velho.
fn leftovers_are_swept(file: &File) {
    file.leave("cartas-aaaa.db", &index(OLD, 1));
    file.leave("cartas-bbbb.db", &index(NEW, 1));
    let newest_stays = || {
        let store = open(file);
        assert_eq!(state(&store), Some((NEW.to_owned(), false)));
        assert_eq!(file.index_files(), ["cartas-bbbb.db"]);
    };
    newest_stays();
    // Um de cada vez: no navegador só cabem dois.
    let mut broken = index(NEW, 1);
    broken[100..].fill(7);
    file.leave("cartas-cccc.db", &broken);
    newest_stays();
    // Inteiro, mas sem ter ganhado o nome.
    file.leave("cartas-dddd.db.parte", &index("3000-01-01", 1));
    newest_stays();
}

fn a_store_without_a_folder(file: &File) {
    let mut store = file.store();
    assert_eq!(state(&store), None);
    assert_eq!(store.index_containing("opt", 9), Ok(vec![]));
    let begun = store.begin_index(&announced(b"nada"));
    assert_eq!(begun, Err(StoreError::Unsupported));
}

/// O índice antigo soma as cores das duas faces, e a carta posta a partir dele não pode desfazer
/// a ficha certa. O de 2027 em diante vale como veio.
fn an_old_index_does_not_bring_the_back_colors(file: &File) {
    // Esika, e uma inventada com cor na frente e sem custo.
    let more = "INSERT INTO cards VALUES
          (50, x'50505050505050505050505050505050', 'Esika // Bridge',
           'Legendary Creature // Legendary Enchantment', '',
           '{1}{G}{G} // {W}{U}{B}{R}{G}', 3, 'WUBRG', 'WUBRG'),
          (51, x'51515151515151515151515151515151', 'Pact // Beast', 'Sorcery // Creature', '',
           '', 0, 'G', 'G');
        INSERT INTO printings VALUES
          (50, 50, x'e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0', 'khm', '168', 'en', NULL, 'modal_dfc', 1),
          (51, 51, x'e1e1e1e1e1e1e1e1e1e1e1e1e1e1e1e1', 'fut', '1', 'en', NULL, 'transform', 1);
        INSERT INTO names VALUES
          ('esika // bridge', 0, 50), ('esika', 1, 50), ('pact // beast', 0, 51);";
    let mut store = open(file);
    let mut bring = |updated_at: &str| {
        let bytes = index_with(updated_at, 1, more);
        send(&mut store, &announced(&bytes), &zipped(&bytes)).unwrap();
        let letters = |card: &Printing| card.colors.iter().map(|c| c.letter()).collect::<String>();
        // Os três caminhos do índice, e o que fica na ficha depois de gravada.
        let part = store.index_containing("esika", 9).unwrap().remove(0);
        let typed = store.index_named("esika").unwrap().remove(0);
        let names = ["Esika".to_owned(), "Pact // Beast".to_owned()];
        let mut listed = store.index_by_names(&names).unwrap();
        let beast = listed.remove(1).remove(0).printing;
        let whole = listed.remove(0).remove(0).printing;
        assert_eq!((&part, &part), (&typed, &whole));
        assert_eq!(part.color_identity.len(), 5);
        store.remember(&[part.clone(), beast.clone()]).unwrap();
        let saved = store.known_of_card(&part.oracle_id).unwrap();
        assert_eq!(saved, std::slice::from_ref(&part));
        (letters(&part), letters(&beast))
    };
    let pair = |one: &str, other: &str| (one.to_owned(), other.to_owned());
    assert_eq!(bring("2026-12-22T22:20:33+00:00"), pair("G", ""));
    assert_eq!(bring("2026-12-31T23:59:59+00:00"), pair("G", ""));
    assert_eq!(bring("2027-01-01T00:00:00+00:00"), pair("WUBRG", "G"));
}

fn by_part_of_the_name(file: &File) {
    let mut store = open(file);
    let bytes = index(NEW, 1);
    send(&mut store, &announced(&bytes), &zipped(&bytes)).unwrap();
    let mut find = |text: &str, limit| {
        let found = store.index_containing(text, limit).unwrap();
        let shown = found
            .into_iter()
            .map(|card| card.printed_name.unwrap_or(card.name));
        shown.collect::<Vec<_>>()
    };
    // As que começam com o texto primeiro, e as mais curtas antes.
    assert_eq!(find("OPT", 9), ["Opt", "Optar", "Adopt"]);
    assert_eq!(find("opt", 2), ["Opt", "Optar"]);
    let ice = ["Ice Storm", "Fire // Ice", "Non\u{2011}Human Ice®"];
    assert_eq!(find("ice", 9), ice);
    assert_eq!(find("honey dr", 9), ["Drop of Honey"]);
    assert_eq!(find("%", 9), Vec::<String>::new());

    let card = &store.index_containing("optar", 9).unwrap()[0];
    assert_eq!(card.id, "a2a2a2a2-a2a2-a2a2-a2a2-a2a2a2a2a2a2");
    assert_eq!(card.oracle_id, "02020202-0202-0202-0202-020202020202");
    assert_eq!((&*card.name, &*card.lang), ("Opt", "pt"));
    assert_eq!((card.colors.len(), card.color_identity.len()), (1, 2));
}

fn by_whole_name(file: &File) {
    let names = [
        "OPT",
        "optár",
        "Ice",
        "Fire/Ice",
        "Ferroada do Æther",
        "Non-Human Ice",
        "Nada",
        "Opt",
        "%",
        "drop-of-honey",
    ];
    let names = names.map(str::to_owned);
    let mut store = open(file);
    assert_eq!(store.index_by_names(&names), Ok(vec![vec![]; names.len()]));
    let bytes = index(NEW, 1);
    send(&mut store, &announced(&bytes), &zipped(&bytes)).unwrap();
    let found = store.index_by_names(&names).unwrap();
    let shown = |found: &Listed| {
        let card = &found.printing;
        let name = card.printed_name.as_ref().unwrap_or(&card.name);
        let mark = if found.is_playtest { " (teste)" } else { "" };
        format!("{name}{mark}")
    };
    let found: Vec<Vec<_>> = found
        .iter()
        .map(|all| all.iter().map(shown).collect())
        .collect();
    assert_eq!(
        found,
        [
            vec!["Opt"],
            vec!["Optar"],
            vec!["Fire // Ice"],
            vec!["Fire // Ice"],
            vec!["Ferroada do Æther"],
            vec!["Non\u{2011}Human Ice®"],
            vec![],
            vec!["Opt"],
            vec![],
            vec!["Drop of Honey (teste)"],
        ]
    );
}

/// O nome igual ao digitado, contando os sinais.
fn by_the_typed_name(file: &File) {
    let mut store = open(file);
    assert_eq!(store.index_named("Ice"), Ok(vec![]));
    let bytes = index(NEW, 1);
    send(&mut store, &announced(&bytes), &zipped(&bytes)).unwrap();
    for (text, expected) in [
        ("ICE", "Fire // Ice"),
        ("optár", "Opt"),
        ("Ferroada do Æther", "Aether Sting"),
        ("Fire // Ice", "Fire // Ice"),
        ("fire/ice", ""),
        ("Ice St", ""),
    ] {
        let found = store.index_named(text).unwrap();
        let names: Vec<_> = found.iter().map(|card| &*card.name).collect();
        assert_eq!(names.join(", "), expected, "{text}");
    }
}

/// O arquivo gerado antes de haver a marca das cartas de teste continua servindo.
fn an_index_without_the_playtest_mark(file: &File) {
    let mut conn = Connection::open_in_memory().unwrap();
    conn.deserialize_read_exact("main", &*index(NEW, 1), index(NEW, 1).len(), false)
        .unwrap();
    conn.execute_batch("DROP TABLE playtest").unwrap();
    let bytes = conn.serialize("main").unwrap().to_vec();
    let mut store = open(file);
    send(&mut store, &announced(&bytes), &zipped(&bytes)).unwrap();
    let found = store.index_by_names(&["Drop of Honey".to_owned()]).unwrap();
    assert_eq!((found[0].len(), found[0][0].is_playtest), (1, false));
    // Não é descartado, nem agora nem na próxima abertura.
    assert_eq!(state(&store), Some((NEW.to_owned(), false)));
    drop(store);
    assert_eq!(state(&open(file)), Some((NEW.to_owned(), false)));
}

/// O programa de antes da marca confere só o número do formato e faz as consultas abaixo,
/// copiadas dele. Elas não mudam enquanto o formato for 1.
fn the_first_programs_read_the_new_file(_: &File) {
    let bytes = index(NEW, 1);
    let mut conn = Connection::open_in_memory().unwrap();
    conn.deserialize_read_exact("main", &*bytes, bytes.len(), true)
        .unwrap();
    let text = |sql: &str| -> Vec<String> {
        let mut select = conn.prepare(sql).unwrap();
        let rows = select.query_map([], |row| row.get(0)).unwrap();
        rows.map(Result::unwrap).collect()
    };
    assert_eq!(
        text("SELECT name FROM sqlite_schema WHERE name = 'playtest'").len(),
        1
    );
    let format: u32 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(format, 1);
    assert_eq!(text("PRAGMA quick_check(1)"), ["ok"]);
    assert_eq!(text("SELECT updated_at FROM about"), [NEW]);
    // As colunas de uma impressão, pedidas por todas as consultas.
    let columns = "lower(substr(hex(p.scryfall_id), 1, 8)), lower(substr(hex(c.oracle_id), 1, 8)),
         p.set_code, p.collector_number, p.lang, c.name, p.printed_name, c.type_line,
         c.oracle_text, c.mana_cost, c.mana_value, c.colors, c.color_identity, p.layout,
         p.has_back";
    let containing = format!(
        "SELECT c.name, {columns} FROM (
           SELECT n.printing, n.name, length(n.name) AS size,
                  substr(n.name, 1, length('drop')) <> 'drop' AS is_later
           FROM names n WHERE n.is_face = 0 AND instr(n.name, 'drop') > 0
           ORDER BY is_later, size, n.name, n.printing LIMIT 200
         ) found
         JOIN printings p ON p.id = found.printing JOIN cards c ON c.id = p.card
         ORDER BY found.is_later, found.size, found.name, p.id"
    );
    assert_eq!(text(&containing), ["Drop of Honey"]);
    assert!(text("SELECT name FROM names").contains(&"drop of honey".to_owned()));
    let by_id = format!(
        "SELECT c.name, {columns} FROM printings p JOIN cards c ON c.id = p.card WHERE p.id IN
         (SELECT printing FROM names WHERE name = 'drop of honey')"
    );
    assert_eq!(text(&by_id), ["Drop of Honey"]);
}

/// Texto colado por engano não acha nada, e o índice continua lá.
fn a_question_does_not_cost_the_index(file: &File) {
    let mut store = open(file);
    let bytes = index(NEW, 1);
    send(&mut store, &announced(&bytes), &zipped(&bytes)).unwrap();
    for text in [
        "opt ".repeat(1000),
        "a ".repeat(1000),
        "opt".repeat(100_000),
    ] {
        assert_eq!(store.index_containing(&text, 9), Ok(vec![]));
        assert_eq!(store.known_containing(&text, 9), Ok(vec![]));
    }
    assert_eq!(state(&store), Some((NEW.to_owned(), false)));
    for text in ["ferroada do Æther", "FERROADA DO AETHER", "æth"] {
        assert_eq!(store.index_containing(text, 9).unwrap().len(), 1, "{text}");
    }
}

/// O arquivo que se estraga depois de aberto sai, e a próxima abertura baixa outro.
fn a_file_that_spoils_is_dropped(file: &File) {
    let mut bytes = index(NEW, 1);
    // A última página é a dos nomes, que só a busca lê.
    let names = bytes.len() - 4096;
    bytes[names..].fill(7);
    file.leave("cartas-aaaa.db", &bytes);
    let mut store = open(file);
    assert_eq!(state(&store), Some((NEW.to_owned(), false)));
    store.index_containing("opt", 9).unwrap_err();
    assert_eq!(state(&store), None);
    assert_eq!(file.index_files(), Vec::<String>::new());
}

/// A pasta que não abriu diz por quê antes de alguém baixar o arquivo.
fn a_folder_that_did_not_open(file: &File) {
    let why = StoreError::Failed("pasta do índice: sem lugar".to_owned());
    let mut store = file.store().without_cards(why.clone());
    assert_eq!(store.index_state(), Err(why));
    assert_eq!(store.index_containing("opt", 9), Ok(vec![]));
    store.create_deck("Deck", None).unwrap();
}

/// A falha do navegador ao gravar o índice, com o banco aberto ao lado.
#[cfg(target_arch = "wasm32")]
mod planted {
    use grimorio_store::{CardFolder, Store};
    use js_sys::Promise;
    use sqlite_wasm_rs::WasmOsCallback;
    use sqlite_wasm_vfs::sahpool::{OpfsSAHError, OpfsSAHPoolCfgBuilder, install};
    use wasm_bindgen_futures::JsFuture;
    use wasm_bindgen_test::wasm_bindgen_test;

    use super::common::File;
    use super::{NEW, OLD, announced, index, send, state, zipped};

    /// Daqui em diante, nenhum arquivo ganha nome: é o começo dele, na posição 0.
    const BREAK: &str = "(() => {
        const files = FileSystemSyncAccessHandle.prototype;
        const write = files.write;
        files.write = function (bytes, options) {
            if (options?.at === 0) throw new DOMException('falha provocada', 'QuotaExceededError');
            return write.call(this, bytes, options);
        };
        globalThis.mend = () => { files.write = write; };
    })()";

    fn run(script: &str) {
        js_sys::eval(script).unwrap();
    }

    /// O banco com um índice velho, depois de falhar a gravação do novo.
    fn after_the_failure(file: &File, folder: CardFolder) -> Store {
        let mut store = file.store().with_cards(folder);
        store.create_deck("Antes", None).unwrap();
        let old = index(OLD, 1);
        send(&mut store, &announced(&old), &zipped(&old)).unwrap();
        let new = index(NEW, 1);
        run(BREAK);
        let sent = send(&mut store, &announced(&new), &zipped(&new));
        run("mend()");
        sent.unwrap_err();
        store
    }

    #[wasm_bindgen_test]
    async fn a_failure_in_the_index_does_not_stop_the_store() {
        let file = File::new("falha-no-indice").await;
        let mut store = after_the_failure(&file, file.folder());
        store.create_deck("Depois", None).unwrap();
        // A pasta do índice se fechou inteira: até a próxima abertura, a busca fica sem ele.
        store.index_containing("adopt", 9).unwrap_err();
        store.create_deck("Mais um", None).unwrap();
        drop(store);

        // O velho não foi apagado, e o novo entra.
        file.reopen().await;
        let mut store = file.store().with_cards(file.folder());
        assert_eq!(state(&store), Some((OLD.to_owned(), true)));
        assert_eq!(store.index_containing("adopt", 9).unwrap().len(), 1);
        assert_eq!(store.list_decks().unwrap().len(), 3);
        let new = index(NEW, 1);
        send(&mut store, &announced(&new), &zipped(&new)).unwrap();
        assert_eq!(state(&store), Some((NEW.to_owned(), false)));
    }

    /// Uma pasta com um arquivo de começo impossível, como depois de uma queda de energia.
    const SPOIL: &str = "(async (folderName) => {
        const make = { create: true };
        const root = await navigator.storage.getDirectory();
        const folder = await root.getDirectoryHandle(folderName, make);
        const inside = await folder.getDirectoryHandle('.opaque', make);
        const file = await inside.getFileHandle('lixo', make);
        const access = await file.createSyncAccessHandle();
        access.write(new Uint8Array(5000).fill(7), { at: 0 });
        access.flush();
        access.close();
    })";

    /// Estraga a pasta e confere que a biblioteca a recusa.
    async fn spoil(name: &str) {
        let spoiled = js_sys::eval(&format!("{SPOIL}('{name}')")).unwrap();
        JsFuture::from(Promise::resolve(&spoiled)).await.unwrap();
        is_refused(name).await;
    }

    async fn is_refused(name: &str) {
        let config = OpfsSAHPoolCfgBuilder::new()
            .vfs_name(name)
            .directory(name)
            .build();
        let refused = install::<WasmOsCallback>(&config, false).await;
        assert!(matches!(refused, Err(OpfsSAHError::InvalidHeader { .. })));
    }

    #[wasm_bindgen_test]
    async fn a_spoiled_folder_is_made_again() {
        let name = "estragada-cartas";
        spoil(name).await;
        let file = File::new("pasta-estragada").await;
        let pool = CardFolder::install::<WasmOsCallback>(name).await;
        let folder = CardFolder::new(pool.unwrap(), name);
        let mut store = file.store().with_cards(folder);
        for date in [OLD, NEW] {
            let bytes = index(date, 1);
            send(&mut store, &announced(&bytes), &zipped(&bytes)).unwrap();
            assert_eq!(state(&store).unwrap().0, date);
        }
    }

    /// A pasta do banco nunca se esvazia, nem estragada.
    #[wasm_bindgen_test]
    async fn only_the_folder_of_the_index_is_made_again() {
        spoil("banco").await;
        let refused = CardFolder::install::<WasmOsCallback>("banco").await;
        assert!(matches!(refused, Err(OpfsSAHError::InvalidDirectory)));
        // O que havia nela continua lá.
        is_refused("banco").await;
    }

    /// Por que a pasta é outra: na do banco, a mesma falha para as gravações.
    #[wasm_bindgen_test]
    async fn in_the_folder_of_the_store_it_would() {
        let file = File::new("pasta-dividida").await;
        let mut store = after_the_failure(&file, file.wrong_folder());
        store.create_deck("Depois", None).unwrap_err();
        drop(store);
        // Devolve a pasta aos outros testes.
        file.reopen().await;
        let store = file.store().with_cards(file.wrong_folder());
        assert_eq!(store.list_decks().unwrap().len(), 1);
    }
}
