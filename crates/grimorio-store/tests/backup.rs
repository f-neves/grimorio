//! O backup do aplicativo antigo: cada versão dele, o arquivo estragado e o sorteio. Todos
//! os dados são inventados.
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "num teste, o erro inesperado deve parar tudo"
)]

#[expect(dead_code, reason = "serve também aos outros testes do banco")]
mod common;

use std::collections::BTreeMap;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use common::{File, arm, battery, card, dump, pending, printing};
use grimorio_core::backup::{
    BackupImported, BackupPlace, BackupSummary, LeftOut, LeftOutReason, MOST_BYTES,
};
use grimorio_core::collection::{CardRef, ImportId, NewCollectionCard, Place};
use grimorio_core::csv::{CardCondition, CardFinish};
use grimorio_core::decks::DeckChange;
use grimorio_core::storage::StoreError;
use grimorio_core::text::normalize_name;
use grimorio_store::Store;
use rusqlite::{Connection, params};

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_dedicated_worker);

battery! {
    every_version_is_read
    what_is_there_stays
    lines_that_do_not_enter
    the_catalog_says_which_card
    tags_keep_who_wrote_them
    shared_cards_find_their_names
    the_same_content_enters_once
    broken_files_change_nothing
    foreign_schemas_are_refused
    flipped_bytes_change_nothing
    a_failure_writes_nothing
    random_backups_come_back_whole
}

const SCHEMA: &str = include_str!("backup-antigo/esquema.sql");
const LAST: u32 = 31;
/// Quando as migrações do esquema de teste rodaram.
const MIGRATED: i64 = 1_700_000_000_000;

const BOLT: &str = "b0170000-0000-4000-8000-000000000001";
const OPT: &str = "09700000-0000-4000-8000-000000000002";
const SWAMP: &str = "5a3a0000-0000-4000-8000-000000000003";

/// Um banco do aplicativo antigo que nasceu na primeira versão e foi migrado até `version`.
/// `fill` roda depois de cada passo.
fn old(version: u32, fill: impl Fn(&Connection, u32)) -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    // Para caber a linha de um deck que não existe.
    conn.pragma_update(None, "foreign_keys", false).unwrap();
    let steps = SCHEMA.split("-- versão ").skip(1);
    for (step, sql) in (0..=version).zip(steps) {
        let (number, sql) = sql.split_once('\n').unwrap();
        assert_eq!(number.trim(), step.to_string());
        conn.execute_batch(sql).unwrap();
        fill(&conn, step);
    }
    conn.pragma_update(None, "user_version", version).unwrap();
    conn
}

fn latest(sql: &str) -> Connection {
    let conn = old(LAST, |_, _| {});
    conn.execute_batch(sql).unwrap();
    conn
}

/// Os bytes do arquivo, com a marca de diário que o aplicativo antigo deixa.
fn bytes(mut conn: Connection) -> Vec<u8> {
    let mut bytes = conn.serialize("main").unwrap().to_vec();
    bytes[18..20].fill(2);
    bytes
}

fn send(store: &mut Store, bytes: &[u8]) -> Result<BackupImported, StoreError> {
    store.begin_backup(bytes.len().try_into().unwrap())?;
    for part in bytes.chunks(100_000) {
        store.append_backup(&STANDARD.encode(part))?;
    }
    store.finish_backup()
}

fn import(store: &mut Store, conn: Connection) -> BackupSummary {
    let done = send(store, &bytes(conn)).unwrap();
    assert!(!done.is_repeated);
    done.summary
}

/// "Burn: 4 main Lightning Bolt [b0170000]", uma por linha de deck.
fn deck_lines(store: &Store) -> Vec<String> {
    let mut lines = Vec::new();
    for deck in store.list_decks().unwrap() {
        let deck = store.read_deck(&deck.id).unwrap();
        for card in &deck.cards {
            assert_eq!(card.finish, CardFinish::Nonfoil);
            lines.push(format!(
                "{}: {} {} {} [{}]{}",
                deck.summary.name,
                card.quantity,
                card.zone.code(),
                card.name,
                short(card.printing_id.as_deref()),
                if card.proxy { " proxy" } else { "" }
            ));
        }
    }
    lines
}

/// "3 Lightning Bolt [] nonfoil NM em Caixa", uma por linha da coleção.
fn owned_lines(store: &Store) -> Vec<String> {
    let shelves = store.shelves().unwrap();
    let place = |card: &grimorio_core::collection::CollectionCard| {
        let mut all = shelves.locations.iter();
        let found = all.find(|place| Some(&place.id) == card.location.as_ref());
        found.map_or(String::new(), |place| format!(" em {}", place.name))
    };
    let cards = store.collection_cards(&Place::Everywhere).unwrap();
    let line = |card: &grimorio_core::collection::CollectionCard| {
        format!(
            "{} {} [{}] {} {}{}{}{}",
            card.quantity,
            card.name,
            short(card.printing_id.as_deref()),
            card.finish.code(),
            card.condition.code(),
            if card.proxy { " proxy" } else { "" },
            if card.for_trade { " troca" } else { "" },
            place(card)
        )
    };
    cards.iter().map(line).collect()
}

fn short(id: Option<&str>) -> &str {
    id.map_or("", |id| id.get(..8).unwrap_or(id))
}

fn every_version_is_read(file: &File) {
    let mut store = file.store();
    for version in 1..=LAST {
        let conn = old(version, |conn, step| {
            match step {
            1 => conn
                .execute_batch(&format!(
                    "INSERT INTO decks VALUES (1, 'Burn', 'Modern', NULL, 1600000000000),
                                              (2, 'Vazio', '', NULL, 1500000000000);
                     INSERT INTO deck_cards (deck_id, name, scryfall_id, quantity, sideboard, set_code)
                     VALUES (1, 'Lightning Bolt', '{BOLT}', 4, 0, 'lea'), (1, 'Opt', NULL, 2, 1, NULL);"
                ))
                .unwrap(),
            9 => conn
                .execute_batch(&format!(
                    "INSERT INTO collection (name, match_key, scryfall_id, set_code, quantity)
                     VALUES ('Lightning Bolt', 'lightning bolt', '{BOLT}', 'lea', 3);"
                ))
                .unwrap(),
            16 => conn
                .execute_batch(&format!(
                    "INSERT INTO collection (name, match_key, scryfall_id, set_code,
                       collector_number, finish, condition, quantity, location)
                     VALUES ('Opt', 'opt', '{OPT}', 'xln', '65', 'foil', 'SP', 2, ' Caixa ');"
                ))
                .unwrap(),
            _ => {}
        }
        });
        let before = Connection::open_in_memory().unwrap();
        let mut clean = Store::new(before).unwrap();
        let store = if version == LAST {
            &mut store
        } else {
            &mut clean
        };
        let summary = import(store, conn);
        assert_eq!(summary.left_out, [], "versão {version}");
        assert_eq!(
            deck_lines(store),
            [
                "Burn: 4 main Lightning Bolt [b0170000]",
                "Burn: 2 side Opt []"
            ],
            "versão {version}"
        );
        let names: Vec<_> = store.list_decks().unwrap();
        let names: Vec<_> = names
            .iter()
            .map(|d| (&*d.name, d.format.as_deref()))
            .collect();
        assert_eq!(names, [("Burn", Some("Modern")), ("Vazio", None)]);
        // Antes de haver edição na coleção, o id era só o da carta que a busca mostrou.
        let mut expected = Vec::new();
        if version >= 9 {
            expected.push("3 Lightning Bolt [] nonfoil NM");
        }
        if version >= 16 {
            expected.push("2 Opt [09700000] foil SP em Caixa");
        }
        assert_eq!(owned_lines(store), expected, "versão {version}");
        assert_eq!(summary.new_locations, u32::from(version >= 16));
        let dated = store.collection_cards(&Place::Everywhere).unwrap();
        assert!(version < 25 || dated.iter().all(|card| card.added_at == MIGRATED));
    }
}

/// Nada do banco novo é apagado nem trocado.
fn what_is_there_stays(file: &File) {
    let mut store = file.store();
    let mine = store.create_deck("Burn", None).unwrap().id;
    store
        .add_card(&mine, &card(printing("Shock", "a")))
        .unwrap();
    store.create_deck("Burn (2)", None).unwrap();
    let place = store.create_location("Fichário").unwrap().id;
    let owned = NewCollectionCard {
        name: "Opt".to_owned(),
        location: Some(place),
        quantity: 5,
        finish: CardFinish::Nonfoil,
        condition: CardCondition::NearMint,
        proxy: false,
        for_trade: false,
        printing: None,
    };
    store.add_to_collection(&owned).unwrap();
    let summary = import(
        &mut store,
        latest(&format!(
            "INSERT INTO decks (id, name, created_at, sort_order, cover_uri, virtual, notes) VALUES
               (7, 'BURN', 1600000000000, 1, 'https://cards.scryfall.io/small/front/b/0/{BOLT}.jpg?1', 1, NULL),
               (8, 'Outro', 1600000000001, 0, 'file:///data/card-images/{OPT}.png', 0, 'nota');
             INSERT INTO deck_cards (deck_id, name, quantity, zone, proxy, added_at)
             VALUES (7, 'Opt', 1, 'commander', 1, 1650000000000), (7, 'Opt', 2, 'commander', 1, 1640000000000);
             INSERT INTO locations (id, name, created_at, cover_uri) VALUES
               (3, 'fichario', 1, 'content://nada'), (4, 'Caixa', 1600000000000, NULL);
             INSERT INTO collection (name, match_key, quantity, edition_status, location_id, for_trade, added_at)
             VALUES ('opt', 'opt', 2, 'pending', 3, 0, 1600000000000),
                    ('Opt', 'opt', 1, 'pending', 4, 1, 1600000000000),
                    ('Opt', 'opt', 1, 'pending', 99, 0, 0);
             INSERT INTO watchlist (name, match_key, created_at) VALUES ('Mox', 'mox', 1), ('Lotus', 'lotus', 1);
             INSERT INTO missing_manual (name) VALUES ('Mox');
             INSERT INTO value_history VALUES ('2026-01-01', 1, 1, 1);"
        )),
    );
    assert_eq!(
        deck_lines(&store),
        [
            "Burn: 1 main Shock [Shock-a]",
            "BURN (3): 3 commander Opt [] proxy"
        ]
    );
    let decks = store.list_decks().unwrap();
    let names: Vec<_> = decks.iter().map(|deck| &*deck.name).collect();
    // Depois dos que havia, na ordem que tinham.
    assert_eq!(names, ["Burn (2)", "Burn", "Outro", "BURN (3)"]);
    assert_eq!(decks[3].cover.as_deref(), Some(BOLT));
    assert_eq!(decks[2].cover.as_deref(), Some(OPT));
    assert!(decks[3].is_virtual && !decks[2].is_virtual);
    let burn = store.read_deck(&decks[3].id).unwrap();
    assert_eq!(burn.cards[0].added_at, 1_640_000_000_000);
    let mut owned = owned_lines(&store);
    owned.sort();
    assert_eq!(
        owned,
        [
            "1 Opt [] nonfoil NM",
            "1 Opt [] nonfoil NM troca em Caixa",
            "7 Opt [] nonfoil NM em Fichário",
        ]
    );
    let renamed: Vec<_> = summary
        .decks
        .iter()
        .map(|deck| deck.renamed_from.as_deref())
        .collect();
    assert_eq!(renamed, [None, Some("BURN")]);
    assert_eq!((summary.decks[1].lines, summary.decks[1].copies), (2, 3));
    assert_eq!(
        (summary.collection_lines, summary.collection_copies),
        (3, 4)
    );
    assert_eq!((summary.new_locations, summary.left_out.len()), (1, 0));
    let notices = summary.notices;
    assert_eq!(
        (notices.wishlist, notices.missing, notices.value_days),
        (2, 1, 1)
    );
    assert_eq!(
        (notices.covers, notices.notes, notices.lost_places),
        (1, 1, 1)
    );
    assert_eq!((notices.finish_unknown, notices.without_edition), (2, 5));
}

fn lines_that_do_not_enter(file: &File) {
    let mut store = file.store();
    let summary = import(
        &mut store,
        latest(
            "INSERT INTO decks (id, name, created_at) VALUES (1, 'Um', 1);
             INSERT INTO deck_cards (deck_id, name, quantity, zone) VALUES
               (1, 'Boa', 1, 'main'), (1, ' ', 1, 'main'), (1, 'Zero', 0, 'main'),
               (1, 'Menos', -3, 'main'), (1, 'Texto', 'quatro', 'main'),
               (1, 'Longe', 1, 'exile'), (9, 'Solta', 2, 'main');
             INSERT INTO collection (name, match_key, quantity, finish, condition) VALUES
               ('Brilha', 'brilha', 1, 'glossy', 'NM'), ('Velha', 'velha', 1, 'foil', 'LP'),
               ('Demais', 'demais', 5000000000, 'foil', 'NM');
             INSERT INTO multi_deck VALUES ('ninguem', 2);",
        ),
    );
    assert_eq!(deck_lines(&store), ["Um: 1 main Boa []"]);
    assert_eq!(owned_lines(&store), Vec::<String>::new());
    let left = |place: &BackupPlace, name: &str, quantity, reason| LeftOut {
        place: place.clone(),
        name: name.to_owned(),
        quantity,
        reason,
    };
    let (deck, owned) = (BackupPlace::Deck("Um".to_owned()), BackupPlace::Collection);
    assert_eq!(
        summary.left_out,
        [
            left(&deck, "", Some(1), LeftOutReason::NoName),
            left(&deck, "Zero", Some(0), LeftOutReason::BadQuantity),
            left(&deck, "Menos", Some(-3), LeftOutReason::BadQuantity),
            left(&deck, "Texto", None, LeftOutReason::BadQuantity),
            left(
                &deck,
                "Longe",
                Some(1),
                LeftOutReason::UnknownZone("exile".to_owned())
            ),
            left(
                &BackupPlace::LostDeck,
                "Solta",
                Some(2),
                LeftOutReason::NoDeck
            ),
            left(
                &owned,
                "Brilha",
                Some(1),
                LeftOutReason::UnknownFinish("glossy".to_owned())
            ),
            left(
                &owned,
                "Velha",
                Some(1),
                LeftOutReason::UnknownCondition("LP".to_owned())
            ),
            left(
                &owned,
                "Demais",
                Some(5_000_000_000),
                LeftOutReason::BadQuantity
            ),
            left(
                &BackupPlace::Shared,
                "ninguem",
                Some(2),
                LeftOutReason::UnknownCard
            ),
        ]
    );
}

/// O catálogo que vai no arquivo diz de que carta é cada impressão, e o aparelho, quando a
/// conhece, vale mais.
fn the_catalog_says_which_card(file: &File) {
    let mut store = file.store();
    let known = grimorio_core::decks::Printing {
        id: SWAMP.to_owned(),
        oracle_id: "do aparelho".to_owned(),
        ..printing("Swamp", "a")
    };
    store.remember(&[known]).unwrap();
    let other = "0fff0000-0000-4000-8000-000000000009";
    let summary = import(
        &mut store,
        latest(&format!(
            "INSERT INTO card_index (oracle_id, english_name, scryfall_id, updated_at) VALUES
               ('bolt', 'Lightning Bolt', '{BOLT}', 1), ('swamp', 'Swamp', '{SWAMP}', 1),
               ('dois-a', 'Dois', NULL, 1), ('dois-b', 'Dois', NULL, 1);
             INSERT INTO printings (set_code, number, oracle_id, english_name, scryfall_id) VALUES
               ('xln', '65', 'opt', 'Opt', '{OPT}'), ('xln', '66', 'outra', 'Outra', '{other}');
             INSERT INTO decks (id, name, created_at) VALUES (1, 'Um', 1);
             INSERT INTO deck_cards (deck_id, name, english_name, scryfall_id, set_code, collector_number)
             VALUES
               (1, 'Raio', 'Lightning Bolt', '{upper}', NULL, NULL),
               (1, 'Optar', 'Opt', NULL, 'XLN', '65'),
               (1, 'Opt', NULL, NULL, 'xln', '66'),
               (1, 'Opt', NULL, '{other}', NULL, NULL),
               (1, 'Pântano', 'Swamp', '{SWAMP}', NULL, NULL),
               (1, 'Dois', NULL, 'aaaa0000-0000-4000-8000-000000000009', NULL, NULL),
               (1, 'Torta', NULL, 'nada', NULL, NULL);",
            upper = BOLT.to_uppercase()
        )),
    );
    let deck = store.read_deck(&summary.decks[0].deck).unwrap();
    let found = deck.cards.iter().map(|card| {
        let ids = (
            short(card.printing_id.as_deref()),
            card.oracle_id.as_deref(),
        );
        (&*card.name, ids.0, ids.1.unwrap_or("?"))
    });
    assert_eq!(
        found.collect::<Vec<_>>(),
        [
            ("Raio", "b0170000", "bolt"),
            ("Optar", "09700000", "opt"),
            // O número é de outra carta: não se adivinha.
            ("Opt", "", "?"),
            ("Opt", "0fff0000", "outra"),
            ("Pântano", "5a3a0000", "do aparelho"),
            ("Dois", "aaaa0000", "?"),
            ("Torta", "", "?"),
        ]
    );
    assert_eq!(
        (
            summary.notices.without_edition,
            summary.notices.without_card
        ),
        (2, 1)
    );
    // Quando a ficha chega, a linha sabe de que carta é.
    let late = grimorio_core::decks::Printing {
        id: "aaaa0000-0000-4000-8000-000000000009".to_owned(),
        ..printing("Dois", "a")
    };
    store.remember(&[late]).unwrap();
    let deck = store.read_deck(&summary.decks[0].deck).unwrap();
    assert_eq!(deck.cards[5].oracle_id.as_deref(), Some("oracle-Dois"));
}

/// Só a etiqueta posta à mão entra. A automática o banco novo calcula.
fn tags_keep_who_wrote_them(file: &File) {
    let mut store = file.store();
    let summary = import(
        &mut store,
        latest(
            r#"INSERT INTO decks (id, name, created_at) VALUES (1, 'Um', 1);
             INSERT INTO deck_cards (deck_id, name, tags, tags_src) VALUES
               (1, 'A', '["ramp","u:minha","ramp"]', 'manual'), (1, 'B', '["ramp"]', 'scryfall'),
               (1, 'C', '[]', 'manual'), (1, 'D', '{"a":1}', 'manual'), (1, 'E', NULL, NULL),
               (1, 'F', '["um"]', 'manual'), (1, 'f', '["dois"]', 'manual');
             INSERT INTO custom_tags (key, label, color) VALUES ('u:minha', 'Minha', '#123456');"#,
        ),
    );
    assert_eq!((summary.new_tags, summary.notices.tags), (1, 1));
    let conn = store.into_connection();
    let read = |sql: &str| -> Vec<String> {
        let mut select = conn.prepare(sql).unwrap();
        let rows = select.query_map([], |row| row.get(0)).unwrap();
        rows.map(Result::unwrap).collect()
    };
    let tags = read("SELECT name || ' ' || COALESCE(tags, '-') FROM deck_cards ORDER BY name");
    let expected = [
        r#"A ["ramp","u:minha"]"#,
        "B -",
        "C []",
        "D -",
        "E -",
        r#"F ["um","dois"]"#,
    ];
    assert_eq!(tags, expected);
    let custom = read("SELECT tag_key || ' ' || label || ' ' || color FROM custom_tags");
    assert_eq!(custom, ["u:minha Minha #123456"]);
}

fn shared_cards_find_their_names(file: &File) {
    let mut store = file.store();
    let mine = CardRef {
        name: "Sol Ring".to_owned(),
        oracle_id: None,
    };
    let deck = store.create_deck("Meu", None).unwrap().id;
    store.add_card(&deck, &pending("Sol Ring")).unwrap();
    store.set_shared(&mine, Some(1)).unwrap();
    let summary = import(
        &mut store,
        latest(
            "INSERT INTO decks (id, name, created_at) VALUES (1, 'Um', 1);
             INSERT INTO deck_cards (deck_id, name, english_name) VALUES
               (1, 'Anel Solar', 'Sol Ring'), (1, 'Torre de Comando', 'Command Tower');
             INSERT INTO multi_deck VALUES ('sol ring', 4), ('command tower', 2);",
        ),
    );
    assert_eq!(summary.shared, 1);
    assert_eq!(summary.left_out.len(), 1);
    assert_eq!(summary.left_out[0].reason, LeftOutReason::AlreadyShared);
    let tower = CardRef {
        name: "Command Tower".to_owned(),
        oracle_id: None,
    };
    let found = store.find_cards(&[mine, tower]).unwrap();
    assert_eq!((found[0].shared, found[1].shared), (Some(1), Some(2)));
    // As cartas sem edição entram pelo nome em inglês, e por ele se encontram.
    assert_eq!((found[0].used(), found[1].used()), (2, 1));
    assert_eq!(
        deck_lines(&store),
        [
            "Meu: 1 main Sol Ring []",
            "Um: 1 main Sol Ring []",
            "Um: 1 main Command Tower []"
        ]
    );
}

fn the_same_content_enters_once(file: &File) {
    let sql = "INSERT INTO collection (name, match_key, quantity) VALUES ('Opt', 'opt', 2);";
    let mut store = file.store();
    assert_eq!(store.last_backup(), Ok(None));
    let first = send(&mut store, &bytes(latest(sql))).unwrap();
    assert_eq!(store.last_backup(), Ok(Some(first.done_at)));
    let before = store.into_connection();
    let content = dump(&before);
    // Um mês depois, com outra importação no meio, que limpa as vencidas.
    before
        .execute("UPDATE imports SET done_at = 1", [])
        .unwrap();
    let mut store = Store::new(before).unwrap();
    store
        .import_collection(&ImportId("outra".to_owned()), &[])
        .unwrap();
    // O aplicativo antigo anota no banco a hora de cada backup: o arquivo muda.
    let noted = latest(&format!(
        "{sql} INSERT INTO app_settings VALUES ('last_backup', '123');"
    ));
    let again = send(&mut store, &bytes(noted)).unwrap();
    assert!(again.is_repeated);
    assert_eq!((again.done_at, &again.summary), (1, &first.summary));
    let conn = store.into_connection();
    conn.execute("DELETE FROM imports WHERE id = 'outra'", [])
        .unwrap();
    conn.execute("UPDATE imports SET done_at = ?1", [first.done_at])
        .unwrap();
    assert_eq!(dump(&conn), content);
    // Com uma carta a mais, é outro.
    let mut store = Store::new(conn).unwrap();
    let more = format!("{sql} INSERT INTO collection (name, match_key) VALUES ('Shock', 'shock');");
    assert!(!send(&mut store, &bytes(latest(&more))).unwrap().is_repeated);
    assert_eq!(owned_lines(&store)[0], "4 Opt [] nonfoil NM");
}

/// O texto da recusa, que a tela mostra.
fn refusal(store: &mut Store, bytes: &[u8]) -> String {
    match send(store, bytes) {
        Err(StoreError::Invalid(reason)) => reason.into_owned(),
        other => panic!("{other:?}"),
    }
}

fn broken_files_change_nothing(file: &File) {
    let mut store = file.store();
    store.create_deck("Meu", None).unwrap();
    let conn = store.into_connection();
    let before = dump(&conn);
    let mut store = Store::new(conn).unwrap();
    let sql = "INSERT INTO decks (id, name, created_at) VALUES (1, 'Um', 1);
               INSERT INTO deck_cards (deck_id, name) VALUES (1, 'Opt');";
    let whole = bytes(latest(sql));
    let not_ours = "o arquivo não é um backup do Grimório";
    let spoiled = "o arquivo está estragado";
    assert_eq!(refusal(&mut store, b""), "o arquivo está vazio");
    assert_eq!(refusal(&mut store, b"Name,Set code\nOpt,XLN"), not_ours);
    assert_eq!(refusal(&mut store, &whole[..100]), not_ours);
    assert_eq!(refusal(&mut store, &whole[..whole.len() / 2]), spoiled);
    assert_eq!(refusal(&mut store, &whole[..whole.len() - 5000]), spoiled);
    let newer = latest(sql);
    newer.pragma_update(None, "user_version", 32).unwrap();
    assert_eq!(
        refusal(&mut store, &bytes(newer)),
        "o backup é da versão 32, e este programa conhece até a 31"
    );
    let empty = refusal(&mut store, &bytes(latest("")));
    assert!(
        empty.starts_with("o arquivo não tem decks nem coleção"),
        "{empty}"
    );

    // O tamanho se confere antes de o arquivo chegar.
    let huge = store.begin_backup(MOST_BYTES + 1);
    assert_eq!(
        huge,
        Err(StoreError::Invalid("o arquivo passa de 200 MB".into()))
    );
    assert!(store.append_backup("").is_err());
    store.begin_backup(3).unwrap();
    store.append_backup(&STANDARD.encode("ab")).unwrap();
    assert!(store.finish_backup().is_err());
    store.begin_backup(3).unwrap();
    assert!(store.append_backup(&STANDARD.encode("abcd")).is_err());
    assert!(store.finish_backup().is_err());
    store.begin_backup(3).unwrap();
    assert!(store.append_backup("não é base64").is_err());

    let conn = store.into_connection();
    assert_eq!(dump(&conn), before);
    let mut store = Store::new(conn).unwrap();
    assert_eq!(send(&mut store, &whole).unwrap().summary.decks.len(), 1);
}

/// Nada que venha escrito no arquivo roda.
fn foreign_schemas_are_refused(file: &File) {
    let mut store = file.store();
    let deck = "INSERT INTO decks (id, name, created_at) VALUES (1, 'Um', 1);";
    for sql in [
        "CREATE VIEW nada AS SELECT 1",
        "DROP TABLE decks; CREATE VIEW decks AS SELECT 1 AS id, 'Um' AS name",
        "DROP TABLE decks",
        "ALTER TABLE collection ADD COLUMN proxy2 AS (quantity * 2)",
    ] {
        let conn = latest(&format!("{deck} {sql};"));
        let reason = refusal(&mut store, &bytes(conn));
        assert_eq!(reason, "o arquivo não é um backup do Grimório", "{sql}");
    }
    let other = Connection::open_in_memory().unwrap();
    other
        .execute_batch("CREATE TABLE decks (id); PRAGMA user_version = 3;")
        .unwrap();
    let reason = refusal(&mut store, &bytes(other));
    assert_eq!(reason, "o arquivo não é um backup do Grimório");
    // Condição que falharia ou chamaria uma função desconhecida: não é avaliada.
    let checked = latest(deck);
    checked
        .execute_batch(
            "PRAGMA writable_schema = ON;
             UPDATE sqlite_schema SET sql = replace(sql, 'format TEXT', 'format TEXT CHECK (0)')
             WHERE name = 'decks';
             PRAGMA writable_schema = OFF;",
        )
        .unwrap();
    assert_eq!(
        send(&mut store, &bytes(checked))
            .unwrap()
            .summary
            .decks
            .len(),
        1
    );
}

struct Dice(u64);

impl Dice {
    /// De 0 até antes de `sides`.
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % u64::try_from(sides).unwrap()).unwrap()
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.roll(from.len())]
    }
}

/// Bytes trocados ao acaso: ou o arquivo entra, ou é recusado sem deixar rastro.
fn flipped_bytes_change_nothing(file: &File) {
    let whole = bytes(random_backup(&mut Dice(77)).0);
    let mut dice = Dice(4321);
    let mut store = file.store();
    let mut refused = 0;
    for _ in 0..150 {
        let mut broken = whole.clone();
        for _ in 0..=dice.roll(4) {
            // Metade no cabeçalho e no esquema, onde o estrago é maior.
            let end = if dice.roll(2) == 0 {
                8192
            } else {
                broken.len()
            };
            let at = dice.roll(end);
            broken[at] ^= u8::try_from(1 + dice.roll(255)).unwrap();
        }
        let conn = store.into_connection();
        let before = dump(&conn);
        store = Store::new(conn).unwrap();
        if send(&mut store, &broken).is_err() {
            refused += 1;
            let conn = store.into_connection();
            assert_eq!(dump(&conn), before);
            store = Store::new(conn).unwrap();
        }
    }
    // Boa parte cai em espaço vago ou num texto, e o arquivo entra.
    assert!((10..140).contains(&refused), "{refused}");
}

fn a_failure_writes_nothing(file: &File) {
    let sql = "INSERT INTO decks (id, name, created_at) VALUES (1, 'Um', 1);
        INSERT INTO deck_cards (deck_id, name, tags, tags_src) VALUES (1, 'Opt', '[]', 'manual'), (1, 'Opt', NULL, NULL);
        INSERT INTO locations (id, name, created_at) VALUES (1, 'Caixa', 1);
        INSERT INTO collection (name, match_key, location_id) VALUES ('Opt', 'opt', 1);
        INSERT INTO custom_tags (key, label, color) VALUES ('u:a', 'A', '#111');
        INSERT INTO multi_deck VALUES ('opt', 2);";
    let whole = bytes(latest(sql));
    let mut conn = file.store().into_connection();
    let before = dump(&conn);
    let mut failures = 0;
    for at in 1.. {
        arm(&conn, at);
        let mut store = Store::new(conn).unwrap();
        let result = send(&mut store, &whole);
        conn = store.into_connection();
        if result.is_ok() {
            break;
        }
        failures += 1;
        assert_eq!(dump(&conn), before, "falha na gravação {at}");
    }
    assert!(failures >= 8, "{failures}");
    assert_ne!(dump(&conn), before);
}

/// Deck, zona, impressão ou nome, e proxy; e na coleção local, impressão ou nome,
/// acabamento, condição, proxy e troca.
type Model = BTreeMap<String, u64>;

/// Um arquivo sorteado e as linhas que o banco novo deve ter.
fn random_backup(dice: &mut Dice) -> (Connection, Model) {
    let conn = latest(
        "INSERT INTO decks (id, name, created_at) VALUES (1, 'Zero', 3), (2, 'Um', 2), (3, 'Dois', 1);
         INSERT INTO locations (id, name, created_at) VALUES (1, 'Caixa', 1), (2, 'Pasta', 1);
         DROP INDEX collection_print_uniq;",
    );
    let mut model = Model::new();
    let names = ["Opt", "ópt", "Raio", "Swamp", "Fire // Ice"];
    let key = |name: &str, id: Option<&str>| id.map_or_else(|| normalize_name(name), str::to_owned);
    for _ in 0..80 {
        let name = dice.pick(&names);
        let id = dice.pick(&[None, Some(BOLT), Some(OPT), Some(SWAMP)]);
        let quantity = u32::try_from(dice.roll(6)).unwrap();
        let proxy = dice.roll(2) == 1;
        if dice.roll(2) == 0 {
            let deck = dice.pick(&["Zero", "Um", "Dois", "Nenhum"]);
            let id_of_deck = match deck {
                "Zero" => 1,
                "Um" => 2,
                "Dois" => 3,
                _ => 4,
            };
            let zone = dice.pick(&["main", "side", "maybe", "commander", "companion", "limbo"]);
            conn.execute(
                "INSERT INTO deck_cards (deck_id, name, scryfall_id, quantity, zone, proxy)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![id_of_deck, name, id, quantity, zone, proxy],
            )
            .unwrap();
            if quantity > 0 && deck != "Nenhum" && zone != "limbo" {
                let line = format!("{deck} {zone} {} {}", key(name, id), u8::from(proxy));
                *model.entry(line).or_default() += u64::from(quantity);
            }
        } else {
            let status = dice.pick(&["defined", "pending"]);
            let finish = dice.pick(&["nonfoil", "foil", "etched"]);
            let condition = dice.pick(&["NM", "SP", "MP", "HP", "DMG"]);
            let place = dice.pick(&["", "Caixa", "Pasta"]);
            let id_of_place = match place {
                "Caixa" => Some(1),
                "Pasta" => Some(2),
                _ => None,
            };
            let trade = dice.roll(2) == 1;
            conn.execute(
                "INSERT INTO collection (name, match_key, scryfall_id, quantity, edition_status,
                   finish, condition, location_id, for_trade, proxy)
                 VALUES (?1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    name,
                    id,
                    quantity,
                    status,
                    finish,
                    condition,
                    id_of_place,
                    trade,
                    proxy
                ],
            )
            .unwrap();
            if quantity > 0 {
                let id = id.filter(|_| status == "defined");
                let line = format!(
                    "{place} {} {finish} {condition} {} {}",
                    key(name, id),
                    u8::from(proxy),
                    u8::from(trade)
                );
                *model.entry(line).or_default() += u64::from(quantity);
            }
        }
    }
    (conn, model)
}

/// O mesmo, lido do banco novo.
fn stored(store: &Store) -> Model {
    let mut model = Model::new();
    let key = |name: &str, id: &Option<String>| id.clone().unwrap_or_else(|| normalize_name(name));
    for deck in store.list_decks().unwrap() {
        for card in store.read_deck(&deck.id).unwrap().cards {
            let line = format!(
                "{} {} {} {}",
                deck.name,
                card.zone.code(),
                key(&card.name, &card.printing_id),
                u8::from(card.proxy)
            );
            assert_eq!(model.insert(line, card.quantity.into()), None);
        }
    }
    let shelves = store.shelves().unwrap();
    for card in store.collection_cards(&Place::Everywhere).unwrap() {
        let mut places = shelves.locations.iter();
        let place = places.find(|place| Some(&place.id) == card.location.as_ref());
        let line = format!(
            "{} {} {} {} {} {}",
            place.map_or("", |place| &*place.name),
            key(&card.name, &card.printing_id),
            card.finish.code(),
            card.condition.code(),
            u8::from(card.proxy),
            u8::from(card.for_trade)
        );
        assert_eq!(model.insert(line, card.quantity.into()), None);
    }
    model
}

fn random_backups_come_back_whole(file: &File) {
    let mut store = file.store();
    let mut dice = Dice(20_261_223);
    let mut owned = Model::new();
    for turn in 0..12 {
        for deck in store.list_decks().unwrap() {
            store
                .update_deck(&deck.id, &DeckChange::Virtual(true))
                .unwrap();
            store.delete_deck(&deck.id).unwrap();
        }
        let (conn, model) = random_backup(&mut dice);
        let summary = import(&mut store, conn);
        // A coleção soma à das rodadas de antes; os decks, apagados, são só os desta.
        let is_deck = |line: &str| {
            ["Zero ", "Um ", "Dois "]
                .iter()
                .any(|d| line.starts_with(d))
        };
        let mut expected = owned.clone();
        for (line, quantity) in &model {
            *expected.entry(line.clone()).or_default() += quantity;
        }
        assert_eq!(stored(&store), expected, "rodada {turn}");
        expected.retain(|line, _| !is_deck(line));
        owned = expected;
        let entered = summary.decks.iter().map(|deck| deck.copies).sum::<u64>();
        assert_eq!(
            entered + summary.collection_copies,
            model.values().sum::<u64>(),
            "rodada {turn}"
        );
    }
}
