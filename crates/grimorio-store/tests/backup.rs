//! O backup do aplicativo antigo: cada versão dele, o arquivo estragado e o sorteio. Todos
//! os dados são inventados.
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "num teste, o erro inesperado deve parar tudo"
)]

#[expect(dead_code, reason = "serve também aos outros testes do banco")]
mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU32, Ordering};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use common::{File, arm, battery, card, dump, pending, printing};
use grimorio_core::backup::{ATTEMPT_TAKEN, BackupAnswer, BackupQuestion, MOST_BYTES, SameContent};
use grimorio_core::collection::{
    CardRef, CollectionCard, CollectionEdit, ImportId, NewCollectionCard, Place,
};
use grimorio_core::csv::{CardCondition, CardFinish};
use grimorio_core::import::{
    ImportChoice, ImportConfirmation, ImportDone, ImportOverlap, ImportPlace, ImportSummary,
    ImportTotals, LeftOut, LeftOutReason, LostEdition,
};
use grimorio_core::storage::StoreError;
use grimorio_core::tags::{GRAY, Tag, TagChange, TagKey, TagKind};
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
    an_empty_id_is_not_a_card
    a_zeroed_id_is_not_a_card
    an_edition_without_a_card_is_still_an_edition
    an_attempt_is_of_one_file_and_choice
    an_attempt_enters_once
    the_yes_covers_what_the_catalog_says
    another_program_is_refused
    the_old_place_text_is_a_leftover
    tags_keep_who_wrote_them
    tags_join_by_name
    tags_without_a_key_are_told
    loose_keys_find_their_owner
    a_loose_key_named_later
    a_tag_made_by_hand_is_not_a_loose_key
    a_loose_key_with_a_hidden_sign
    keys_that_cross
    shared_cards_find_their_names
    another_backup_asks_first
    what_came_another_way_asks_too
    cards_in_another_place_are_here_too
    #[ignore = "medida: roda à parte"]
    the_time_of_the_question
    old_records_do_not_stop_the_question
    a_file_that_entered_in_parts
    decks_and_collection_enter_apart
    what_was_deleted_comes_back
    the_file_can_be_let_go
    reading_first_writes_nothing
    no_file_is_left_behind
    a_full_disk_writes_nothing
    a_store_that_reopens_loses_the_file
    a_store_without_a_backup_folder
    lost_editions_are_listed
    sums_do_not_overflow
    huge_files_are_refused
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

/// Dois arquivos iguais pedem `added_at` nas cartas: sem ele, o gatilho do aplicativo antigo
/// põe a hora, e a soma muda.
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

/// O identificador número `at`.
fn attempt(at: u32) -> ImportId {
    ImportId(format!("a77e0000-0000-4000-8000-{at:012}"))
}

trait FinishOnce {
    /// `finish_backup` com uma tentativa que ninguém usou.
    fn finish_once(
        &mut self,
        choice: ImportChoice,
        confirmation: Option<&ImportConfirmation>,
    ) -> Result<BackupAnswer, StoreError>;
}

impl FinishOnce for Store {
    fn finish_once(
        &mut self,
        choice: ImportChoice,
        confirmation: Option<&ImportConfirmation>,
    ) -> Result<BackupAnswer, StoreError> {
        static NEXT: AtomicU32 = AtomicU32::new(1_000);
        let attempt = attempt(NEXT.fetch_add(1, Ordering::Relaxed));
        self.finish_backup(&attempt, choice, confirmation)
    }
}

fn upload(store: &mut Store, bytes: &[u8]) -> Result<(), StoreError> {
    store.begin_backup(bytes.len().try_into().unwrap())?;
    for (at, part) in (0..).step_by(100_000).zip(bytes.chunks(100_000)) {
        store.append_backup(at, &STANDARD.encode(part))?;
    }
    Ok(())
}

/// Manda o arquivo e importa tudo, com o sim do usuário se o banco perguntar.
fn send(store: &mut Store, bytes: &[u8]) -> Result<ImportDone, StoreError> {
    upload(store, bytes)?;
    let everything = ImportChoice::Everything;
    let question = match store.finish_once(everything, None)? {
        BackupAnswer::Done(done) => return Ok(done),
        BackupAnswer::Ask(question) => question,
        BackupAnswer::Already(entered) => panic!("já tinha entrado: {entered:?}"),
    };
    confirm(store, everything, &question.confirmation)
}

fn confirm(
    store: &mut Store,
    choice: ImportChoice,
    confirmation: &ImportConfirmation,
) -> Result<ImportDone, StoreError> {
    match store.finish_once(choice, Some(confirmation))? {
        BackupAnswer::Done(done) => Ok(done),
        answer => panic!("não entrou: {answer:?}"),
    }
}

/// A pergunta que este arquivo provoca. Ele fica à espera da resposta.
fn question(store: &mut Store, conn: Connection) -> BackupQuestion {
    upload(store, &bytes(conn)).unwrap();
    match store.finish_once(ImportChoice::Everything, None).unwrap() {
        BackupAnswer::Ask(question) => question,
        answer => panic!("não perguntou: {answer:?}"),
    }
}

fn import(store: &mut Store, conn: Connection) -> ImportSummary {
    send(store, &bytes(conn)).unwrap().summary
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
    let place = |card: &CollectionCard| {
        let mut all = shelves.locations.iter();
        let found = all.find(|place| Some(&place.id) == card.location.as_ref());
        found.map_or(String::new(), |place| format!(" em {}", place.name))
    };
    let cards = store.collection_cards(&Place::Everywhere).unwrap();
    let line = |card: &CollectionCard| {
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
        let mut clean = file.with(before);
        let store = if version == LAST {
            &mut store
        } else {
            &mut clean
        };
        let summary = import(store, conn);
        assert!(summary.left_out.is_empty(), "versão {version}");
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
               (3, 'fichario', 1, 'content://nada'), (4, 'Caixa', 1600000000000, NULL),
               (5, 'CAIXA', 1, NULL), (6, ' ', 1, NULL);
             INSERT INTO custom_tags (key, label, color) VALUES ('', 'Nada', '#111');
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
    assert_eq!(
        (summary.new_locations, summary.left_out.is_empty()),
        (1, true)
    );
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
    assert_eq!(
        (
            notices.joined_places,
            notices.nameless_places,
            notices.keyless_tags
        ),
        (1, 1, 1)
    );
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
    let left = |place: &ImportPlace, name: &str, quantity, reason| LeftOut {
        place: place.clone(),
        name: name.to_owned(),
        quantity,
        reason,
    };
    let (deck, owned) = (ImportPlace::Deck("Um".to_owned()), ImportPlace::Collection);
    assert_eq!(
        summary.left_out.first,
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
                &ImportPlace::LostDeck,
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
                &ImportPlace::Shared,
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

/// Cartas diferentes com o id vazio no catálogo não são a mesma.
fn an_empty_id_is_not_a_card(file: &File) {
    let mut store = file.store();
    let summary = import(
        &mut store,
        latest(&format!(
            "INSERT INTO card_index (oracle_id, english_name, set_code, collector_number, scryfall_id, updated_at)
             VALUES ('um', 'Um', 'aaa', '1', '', 1), ('dois', 'Dois', 'aaa', '2', '', 1),
                    ('tres', 'Três', 'aaa', '3', 'nada', 1), ('', 'Quatro', 'aaa', '4', '{BOLT}', 1);
             INSERT INTO printings (set_code, number, oracle_id, english_name, scryfall_id)
             VALUES ('aaa', '3', 'tres', 'Três', '{OPT}');
             INSERT INTO decks (id, name, created_at) VALUES (1, 'Deck', 1);
             INSERT INTO deck_cards (deck_id, name, set_code, collector_number, quantity)
             VALUES (1, 'Um', 'aaa', '1', 2), (1, 'Dois', 'aaa', '2', 3), (1, 'Três', 'aaa', '3', 1),
                    (1, 'Quatro', 'aaa', '4', 1);
             INSERT INTO collection (name, match_key, set_code, collector_number, edition_status, quantity)
             VALUES ('Um', 'um', 'aaa', '1', 'defined', 2), ('Dois', 'dois', 'aaa', '2', 'defined', 3),
                    ('Três', 'tres', 'aaa', '3', 'defined', 1);"
        )),
    );
    let deck = store.read_deck(&summary.decks[0].deck).unwrap();
    let cards = deck.cards.iter();
    let cards = cards.map(|card| (&*card.name, card.quantity, card.printing_id.as_deref()));
    assert_eq!(
        cards.collect::<Vec<_>>(),
        [
            ("Um", 2, None),
            ("Dois", 3, None),
            // O id que serve estava na outra tabela.
            ("Três", 1, Some(OPT)),
            // Só não se sabe de que carta é.
            ("Quatro", 1, Some(BOLT)),
        ]
    );
    let owned = store.collection_cards(&Place::Everywhere).unwrap();
    let owned = owned.iter();
    let owned: BTreeSet<_> = owned
        .map(|card| (&*card.name, card.quantity, card.printing_id.as_deref()))
        .collect();
    let expected = [("Um", 2, None), ("Dois", 3, None), ("Três", 1, Some(OPT))];
    assert_eq!(owned, BTreeSet::from(expected));
    assert_eq!(summary.collection_copies, 6);
}

/// O zerado tem a forma de um id, no catálogo ou na própria linha.
fn a_zeroed_id_is_not_a_card(file: &File) {
    let zeroed = "00000000-0000-0000-0000-000000000000";
    let mut store = file.store();
    let summary = import(
        &mut store,
        latest(&format!(
            "INSERT INTO card_index (oracle_id, english_name, set_code, collector_number, scryfall_id, updated_at)
             VALUES ('um', 'Um', 'aaa', '1', '{zeroed}', 1), ('dois', 'Dois', 'aaa', '2', '{zeroed}', 1),
                    ('tres', 'Três', 'aaa', '3', '{OPT}', 1);
             INSERT INTO decks (id, name, created_at) VALUES (1, 'Deck', 1);
             INSERT INTO deck_cards (deck_id, name, set_code, collector_number, scryfall_id, quantity)
             VALUES (1, 'Um', 'aaa', '1', NULL, 2), (1, 'Dois', 'aaa', '2', NULL, 3),
                    (1, 'Três', 'aaa', '3', '{zeroed}', 1), (1, 'Quatro', NULL, NULL, '{zeroed}', 4);
             INSERT INTO collection (name, match_key, set_code, collector_number, scryfall_id, edition_status, quantity)
             VALUES ('Um', 'um', 'aaa', '1', NULL, 'defined', 2), ('Dois', 'dois', 'aaa', '2', NULL, 'defined', 3),
                    ('Três', 'tres', 'aaa', '3', '{zeroed}', 'defined', 1),
                    ('Quatro', 'quatro', 'bbb', '4', '{zeroed}', 'defined', 4);"
        )),
    );
    let expected = BTreeSet::from([
        ("Um".to_owned(), 2, None),
        ("Dois".to_owned(), 3, None),
        // O catálogo tem o id que serve.
        ("Três".to_owned(), 1, Some(OPT.to_owned())),
        ("Quatro".to_owned(), 4, None),
    ]);
    let deck = store.read_deck(&summary.decks[0].deck).unwrap().cards;
    let deck: BTreeSet<_> = deck
        .into_iter()
        .map(|card| (card.name, card.quantity, card.printing_id))
        .collect();
    assert_eq!(deck, expected);
    let owned = store.collection_cards(&Place::Everywhere).unwrap();
    let owned: BTreeSet<_> = owned
        .into_iter()
        .map(|card| (card.name, card.quantity, card.printing_id))
        .collect();
    assert_eq!(owned, expected);
}

/// O catálogo que não diz de que carta é a impressão ainda diz qual ela é.
fn an_edition_without_a_card_is_still_an_edition(file: &File) {
    let mut store = file.store();
    import(
        &mut store,
        latest(&format!(
            "INSERT INTO printings (set_code, number, oracle_id, english_name, scryfall_id)
             VALUES ('xln', '65', '', 'Opt', '{OPT}'), ('dom', '60', '', 'Opt', '{BOLT}');
             INSERT INTO collection (name, match_key, set_code, collector_number, edition_status, quantity)
             VALUES ('Opt', 'opt', 'xln', '65', 'defined', 2), ('Opt', 'opt', 'dom', '60', 'defined', 3);"
        )),
    );
    let mut owned = owned_lines(&store);
    owned.sort();
    assert_eq!(
        owned,
        ["2 Opt [09700000] nonfoil NM", "3 Opt [b0170000] nonfoil NM"]
    );
}

/// "Já entrou" só vale para o que entrou: outra escolha ou outro arquivo é recusado, e o arquivo
/// fica à espera de outra tentativa.
fn an_attempt_is_of_one_file_and_choice(file: &File) {
    let both = format!(
        "{ONE_DECK} INSERT INTO collection (name, match_key, quantity, added_at)
         VALUES ('Shock', 'shock', 3, 5);"
    );
    let other = both.replace("'Um'", "'Outro'");
    let mut store = file.store();
    let taken = Err(StoreError::Invalid(ATTEMPT_TAKEN.into()));
    upload(&mut store, &bytes(latest(&both))).unwrap();
    let decks = store.finish_backup(&attempt(1), ImportChoice::Decks, None);
    assert!(matches!(decks, Ok(BackupAnswer::Done(_))), "{decks:?}");
    let conn = store.into_connection();
    let before = dump(&conn);
    let mut store = file.with(conn);

    // Sem arquivo à espera, só se pergunta pela tentativa.
    let entered = store.entered_backup(&attempt(1)).unwrap().unwrap();
    let already = Ok(BackupAnswer::Already(entered));
    let lost = store.finish_backup(&attempt(1), ImportChoice::Decks, None);
    assert_eq!(lost, already);

    upload(&mut store, &bytes(latest(&other))).unwrap();
    let wrong = store.finish_backup(&attempt(1), ImportChoice::Decks, None);
    assert_eq!(wrong, taken, "outro arquivo");
    upload(&mut store, &bytes(latest(&both))).unwrap();
    for choice in [ImportChoice::Everything, ImportChoice::Collection] {
        let wrong = store.finish_backup(&attempt(1), choice, None);
        assert_eq!(wrong, taken, "{choice:?}");
    }
    let conn = store.into_connection();
    assert_eq!(dump(&conn), before);

    // O arquivo recusado continua à espera, e entra com outra tentativa.
    let mut store = file.with(conn);
    upload(&mut store, &bytes(latest(&both))).unwrap();
    let wrong = store.finish_backup(&attempt(1), ImportChoice::Collection, None);
    assert_eq!(wrong, taken);
    let owned = store.finish_backup(&attempt(2), ImportChoice::Collection, None);
    assert!(matches!(owned, Ok(BackupAnswer::Done(_))), "{owned:?}");
    assert_eq!(owned_lines(&store), ["3 Shock [] nonfoil NM"]);
}

const ONE_DECK: &str = "INSERT INTO decks (id, name, created_at) VALUES (1, 'Um', 1);
     INSERT INTO deck_cards (deck_id, name, added_at) VALUES (1, 'Opt', 5);";

/// Quem perdeu a resposta sabe se entrou, com o relógio que for, e repetir não grava de novo.
fn an_attempt_enters_once(file: &File) {
    let everything = ImportChoice::Everything;
    let mut store = file.store();
    let bytes = bytes(latest(ONE_DECK));
    upload(&mut store, &bytes).unwrap();
    let none = store.finish_backup(&ImportId("um".to_owned()), everything, None);
    assert!(matches!(none, Err(StoreError::Invalid(_))), "{none:?}");
    assert_eq!(store.entered_backup(&attempt(1)), Ok(None));
    let first = store.finish_backup(&attempt(1), everything, None).unwrap();
    let BackupAnswer::Done(first) = first else {
        panic!("{first:?}");
    };
    // O relógio andava adiantado, e voltou.
    let conn = store.into_connection();
    conn.execute("UPDATE imports SET done_at = done_at + 1000000000", [])
        .unwrap();
    let mut store = file.with(conn);
    let last = store.last_backup().unwrap();

    upload(&mut store, &bytes).unwrap();
    let asked = store.finish_backup(&attempt(2), everything, None).unwrap();
    let BackupAnswer::Ask(asked) = asked else {
        panic!("{asked:?}");
    };
    assert_eq!(store.entered_backup(&attempt(2)), Ok(None), "só perguntou");
    let yes = Some(&asked.confirmation);
    // A resposta desta chamada é a que se perde.
    store.finish_backup(&attempt(2), everything, yes).unwrap();
    assert_eq!(store.last_backup().unwrap(), last, "a data não diz");
    let entered = store.entered_backup(&attempt(2)).unwrap().unwrap();
    assert_eq!(entered.totals, Some(first.summary.totals()));
    let conn = store.into_connection();
    let before = dump(&conn);
    let mut store = file.with(conn);

    // De novo: sem o arquivo, com ele e com outra caixa nas letras.
    let already = Ok(BackupAnswer::Already(entered));
    assert_eq!(store.finish_backup(&attempt(2), everything, yes), already);
    upload(&mut store, &bytes).unwrap();
    let shouted = ImportId(attempt(2).0.to_uppercase());
    assert_eq!(store.finish_backup(&shouted, everything, None), already);
    let conn = store.into_connection();
    assert_eq!(dump(&conn), before);
}

/// Dois arquivos com as mesmas linhas, e um catálogo que dá outra carta a uma delas.
fn the_yes_covers_what_the_catalog_says(file: &File) {
    let with = |id: &str| {
        latest(&format!(
            "INSERT INTO decks (id, name, created_at) VALUES (1, 'Um', 1);
             INSERT INTO deck_cards (deck_id, name, set_code, collector_number, added_at)
             VALUES (1, 'Opt', 'xln', '65', 5);
             INSERT INTO printings (set_code, number, oracle_id, english_name, scryfall_id)
             VALUES ('xln', '65', 'opt', 'Opt', '{id}');"
        ))
    };
    let mut store = file.store();
    store.create_deck("Meu", None).unwrap();
    let first = question(&mut store, with(OPT));
    let other = question(&mut store, with(BOLT));
    let everything = ImportChoice::Everything;
    let answer = store.finish_once(everything, Some(&first.confirmation));
    assert_eq!(answer, Ok(BackupAnswer::Ask(other.clone())));
    confirm(&mut store, everything, &other.confirmation).unwrap();
    // O nome em inglês decide que cartas ficam marcadas como usadas em vários decks.
    let named = |english: &str| {
        latest(&format!(
            "INSERT INTO decks (id, name, created_at) VALUES (1, 'Raios', 1);
             INSERT INTO deck_cards (deck_id, name, english_name, scryfall_id, added_at)
             VALUES (1, 'Raio', {english}, '{BOLT}', 5);
             INSERT INTO multi_deck (match_key, real_qty) VALUES ('lightning bolt', 4);"
        ))
    };
    let without = question(&mut store, named("NULL"));
    let with_name = question(&mut store, named("'Lightning Bolt'"));
    let answer = store.finish_once(everything, Some(&without.confirmation));
    assert_eq!(answer, Ok(BackupAnswer::Ask(with_name)));
    // E continua a ser reconhecido como o mesmo arquivo.
    let again = question(&mut store, with(OPT));
    assert!(again.same_content.is_some());
}

/// Tabelas com os nomes das nossas, sem as colunas que toda versão tinha.
fn another_program_is_refused(file: &File) {
    let mut store = file.store();
    let ours =
        "CREATE TABLE decks (id INTEGER, name TEXT, format TEXT, notes TEXT, created_at INTEGER);
         CREATE TABLE deck_cards (id INTEGER, deck_id INTEGER, name TEXT, scryfall_id TEXT,
           quantity INTEGER, sideboard INTEGER);
         INSERT INTO decks (id, name) VALUES (1, 'Um');";
    let other = |sql: &str| {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(sql).unwrap();
        conn.pragma_update(None, "user_version", 3).unwrap();
        bytes(conn)
    };
    for sql in [
        "CREATE TABLE decks (id INTEGER, title TEXT); INSERT INTO decks VALUES (1, 'Um');
         CREATE TABLE deck_cards (deck_id INTEGER, front TEXT, back TEXT);",
        &format!("{ours} ALTER TABLE deck_cards DROP COLUMN quantity;"),
        &format!("{ours} CREATE TABLE collection (id INTEGER, name TEXT);"),
    ] {
        let reason = refusal(&mut store, &other(sql));
        assert_eq!(reason, "o arquivo não é um backup do Grimório", "{sql}");
    }
    assert_eq!(
        send(&mut store, &other(ours)).unwrap().summary.decks.len(),
        1
    );
}

/// O aplicativo antigo, ao apagar um local, só limpava o `location_id`.
fn the_old_place_text_is_a_leftover(file: &File) {
    let sql = "INSERT INTO collection (name, match_key, quantity, location) VALUES ('Opt', 'opt', 2, 'Caixa');";
    let mut store = file.store();
    let summary = import(&mut store, latest(sql));
    assert_eq!(summary.new_locations, 0);
    assert_eq!(owned_lines(&store), ["2 Opt [] nonfoil NM"]);
    // Antes da tabela de locais, ele é o local.
    let before = old(18, |conn, step| {
        if step == 18 {
            conn.execute_batch(sql).unwrap();
        }
    });
    let summary = import(&mut store, before);
    assert_eq!(summary.new_locations, 1);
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
    assert_eq!(summary.notices.automatic_tags, 1);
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

/// As etiquetas do usuário, e as da linha de cada carta, em ordem de nome.
fn shown_tags(store: &Store) -> (Vec<(String, String)>, Vec<Vec<String>>) {
    let mut tags = store.list_tags().unwrap();
    tags.retain(|tag| tag.kind != TagKind::Fixed);
    let tags = tags.into_iter().map(|tag| (tag.key.0, tag.label));
    let mut cards = store.collection_cards(&Place::Everywhere).unwrap();
    cards.sort_by(|one, other| one.name.cmp(&other.name));
    let keys = |card: CollectionCard| card.tags.into_iter().map(|key| key.0).collect();
    (tags.collect(), cards.into_iter().map(keys).collect())
}

/// A etiqueta do arquivo é a daqui que tem o mesmo nome, e as linhas vão atrás dela.
fn tags_join_by_name(file: &File) {
    let mut store = file.store();
    let create = |store: &mut Store, label: &str| store.create_tag(label, None).unwrap().tag.key;
    let last = create(&mut store, "Combo");
    let label = TagChange::Label("Final".to_owned());
    store.update_tag(&last, &label).unwrap();
    let mine = create(&mut store, "Minha");
    let label = TagChange::Label("Troca".to_owned());
    store.update_tag(&mine, &label).unwrap();

    let content = r#"INSERT INTO custom_tags (key, label, color) VALUES
           ('u:remocao', 'Remoção', '#111111'), ('u:combo', 'Combo', '#222222'),
           ('u:troca', ' TROCA ', '#333333'), ('u:dupla', 'Dupla', '#444444'),
           ('dupla-velha', 'dúpla', '#555555');
         INSERT INTO collection (name, match_key, quantity, edition_status, added_at, tags, tags_src)
         VALUES ('A', 'a', 1, 'pending', 1, '["u:remocao","removal","draw"]', 'manual'),
                ('B', 'b', 1, 'pending', 1, '["u:combo","u:troca"]', 'manual'),
                ('C', 'c', 1, 'pending', 1, '["dupla-velha","u:dupla","solta"]', 'manual');"#;
    let summary = import(&mut store, latest(content));
    assert_eq!(summary.new_tags, 2);
    let pair = |key: &str, label: &str| (key.to_owned(), label.to_owned());
    let tags = vec![
        pair("u:combo 2", "Combo"),
        pair("u:dupla", "Dupla"),
        pair("u:combo", "Final"),
        pair("solta", "solta"),
        pair("u:minha", "Troca"),
    ];
    let cards = [
        vec!["removal", "draw"],
        vec!["u:combo 2", "u:minha"],
        vec!["u:dupla", "solta"],
    ];
    let shown = shown_tags(&store);
    assert_eq!(shown.0, tags);
    assert_eq!(shown.1, cards);

    // Outra vez as mesmas etiquetas, num arquivo com mais uma carta: nada se cria.
    let more = "INSERT INTO collection (name, match_key, quantity, edition_status, added_at)
                VALUES ('D', 'd', 1, 'pending', 1);";
    let again = import(&mut store, latest(&format!("{content}{more}")));
    assert_eq!(again.new_tags, 0);
    let shown = shown_tags(&store);
    assert_eq!(shown.0, tags);
    assert_eq!(shown.1[..3], cards);
}

/// A chave que o arquivo não nomeia pode ser aqui de uma etiqueta que mudou de nome: a linha não
/// ganha essa.
fn loose_keys_find_their_owner(file: &File) {
    let mut store = file.store();
    let mut create = |label: &str| store.create_tag(label, None).unwrap().tag.key;
    let last = create("Combo");
    create("Meu Combo");
    let label = TagChange::Label("Final".to_owned());
    store.update_tag(&last, &label).unwrap();
    let content = r#"INSERT INTO custom_tags (key, label, color) VALUES
           ('ramp', 'Rampa', '#111111');
         INSERT INTO collection (name, match_key, quantity, edition_status, added_at, tags, tags_src)
         VALUES ('A', 'a', 1, 'pending', 1, '["u:combo","u:meu-combo"]', 'manual'),
                ('B', 'b', 1, 'pending', 1, '["u:remocao","ramp","u:solta"]', 'manual'),
                ('C', 'c', 1, 'pending', 1, '["u:final"]', 'manual');
         INSERT INTO decks (id, name, created_at) VALUES (1, 'Um', 1);
         INSERT INTO deck_cards (deck_id, name, tags, tags_src) VALUES
           (1, 'A', '["u:combo","u:solta","u:remocao","removal"]', 'manual');"#;
    let summary = import(&mut store, latest(content));
    assert_eq!((summary.new_tags, summary.loose_tags), (0, 2));
    let pair = |key: &str, label: &str| (key.to_owned(), label.to_owned());
    let tags = vec![
        pair("u:combo 2", "combo"),
        pair("u:combo", "Final"),
        pair("u:meu-combo", "Meu Combo"),
        pair("u:solta", "solta"),
    ];
    let cards = [
        vec!["u:combo 2", "u:meu-combo"],
        vec!["removal", "ramp", "u:solta"],
        vec!["u:combo"],
    ];
    let shown = shown_tags(&store);
    assert_eq!(shown.0, tags);
    assert_eq!(shown.1, cards);
    let in_deck = |store: &Store, at: usize| -> Vec<String> {
        let deck = store.list_decks().unwrap()[at].id.clone();
        let card = store.read_deck(&deck).unwrap().cards.remove(0);
        card.tags.into_iter().map(|key| key.0).collect()
    };
    let expected = ["u:combo 2", "u:solta", "removal"];
    assert_eq!(in_deck(&store, 0), expected);

    let more = "INSERT INTO collection (name, match_key, quantity, edition_status, added_at)
                VALUES ('D', 'd', 1, 'pending', 1);";
    let again = import(&mut store, latest(&format!("{content}{more}")));
    assert_eq!((again.new_tags, again.loose_tags), (0, 0));
    assert_eq!(shown_tags(&store).0, tags);
    assert_eq!(in_deck(&store, 1), expected);
}

/// Um arquivo traz a chave sem nome, e outro depois a nomeia: é a mesma etiqueta.
fn a_loose_key_named_later(file: &File) {
    let mut store = file.store();
    let key = store.create_tag("Meu Combo", None).unwrap().tag.key;
    let label = TagChange::Label("Final".to_owned());
    store.update_tag(&key, &label).unwrap();
    let card = |name: &str| {
        format!(
            r#"INSERT INTO collection
                 (name, match_key, quantity, edition_status, added_at, tags, tags_src) VALUES
                 ('{name}', '{name}', 1, 'pending', 1, '["u:meu-combo"]', 'manual');"#
        )
    };
    let first = import(&mut store, latest(&card("A")));
    assert_eq!((first.new_tags, first.loose_tags), (0, 1));
    let named = "INSERT INTO custom_tags (key, label, color) VALUES
                   ('u:meu-combo', 'Meu Combo', '#111111');";
    let second = import(&mut store, latest(&format!("{named}{}", card("B"))));
    assert_eq!((second.new_tags, second.loose_tags), (0, 0));
    let (tags, cards) = shown_tags(&store);
    let pair = |key: &str, label: &str| (key.to_owned(), label.to_owned());
    let expected = [
        pair("u:meu-combo", "Final"),
        pair("u:meu-combo 2", "meu-combo"),
    ];
    assert_eq!(tags, expected);
    assert_eq!(cards, [["u:meu-combo 2"], ["u:meu-combo 2"]]);
}

/// "meu-combo" criada à mão ganha a mesma chave com número, e não é a "Meu Combo" do arquivo. A
/// que nasceu de uma chave solta e mudou de cor também já é do usuário.
fn a_tag_made_by_hand_is_not_a_loose_key(file: &File) {
    let mut store = file.store();
    let key = store.create_tag("Meu Combo", None).unwrap().tag.key;
    let label = TagChange::Label("Final".to_owned());
    store.update_tag(&key, &label).unwrap();
    let content = r#"INSERT INTO custom_tags (key, label, color) VALUES
                       ('u:meu-combo', 'Meu Combo', '#111111');
                     INSERT INTO collection
                       (name, match_key, quantity, edition_status, added_at, tags, tags_src)
                       VALUES ('A', 'a', 1, 'pending', 1, '["u:meu-combo"]', 'manual');"#;
    let (_, loose) = content.split_once(';').unwrap();
    for (label, color) in [
        ("meu-combo", Some("#a3be8c")),
        ("Meu-Combo", Some(GRAY)),
        ("nasce da chave", None),
    ] {
        let own = if color.is_some() {
            store.create_tag(label, color).unwrap().tag.key
        } else {
            assert_eq!(import(&mut store, latest(loose)).loose_tags, 1);
            let tags = store.list_tags().unwrap();
            let born = tags.into_iter().find(|tag| tag.label == "meu-combo");
            let born = born.unwrap().key;
            let color = TagChange::Color("#a3be8c".to_owned());
            store.update_tag(&born, &color).unwrap().key
        };
        assert!(own.0.starts_with("u:meu-combo "), "{own:?}");
        let before = store.list_tags().unwrap();
        let summary = import(&mut store, latest(content));
        assert_eq!((summary.new_tags, summary.loose_tags), (1, 0), "{label}");
        let after = store.list_tags().unwrap();
        let find = |tags: &[Tag]| tags.iter().find(|tag| tag.key == own).cloned();
        assert_eq!(find(&after), find(&before), "{label}");
        // Fora as duas, para o caso seguinte.
        let new = after.iter().find(|tag| tag.label == "Meu Combo").unwrap();
        store.delete_tag(&new.key).unwrap();
        store.delete_tag(&own).unwrap();
    }
}

/// O sinal escondido na chave não faz nascer outra etiqueta a cada importação.
fn a_loose_key_with_a_hidden_sign(file: &File) {
    let mut store = file.store();
    let card = |name: &str| {
        format!(
            "INSERT INTO collection
               (name, match_key, quantity, edition_status, added_at, tags, tags_src) VALUES
               ('{name}', '{name}', 1, 'pending', 1, '[\"u:com\u{200b}bo\"]', 'manual');"
        )
    };
    let named = "INSERT INTO custom_tags (key, label, color) VALUES
                   ('u:com\u{200b}bo', 'Combo', '#111111');";
    let first = import(&mut store, latest(&format!("{named}{}", card("Z"))));
    assert_eq!((first.new_tags, first.loose_tags), (1, 0));
    let key = TagKey("u:com\u{200b}bo".to_owned());
    let label = TagChange::Label("Final".to_owned());
    store.update_tag(&key, &label).unwrap();
    for (name, loose) in [("A", 1), ("B", 0), ("C", 0)] {
        let summary = import(&mut store, latest(&card(name)));
        assert_eq!((summary.new_tags, summary.loose_tags), (0, loose), "{name}");
    }
    let (tags, cards) = shown_tags(&store);
    let labels: Vec<_> = tags.iter().map(|(_, label)| &**label).collect();
    assert_eq!(labels, ["combo", "Final"]);
    let (combo, last) = (&*tags[0].0, &*tags[1].0);
    assert_eq!(cards, [[combo], [combo], [combo], [last]]);
}

/// A chave de uma é aqui a da outra: cada linha troca uma vez só.
fn keys_that_cross(file: &File) {
    let mut store = file.store();
    let mut rename = |from: &str, to: &str| {
        let key = store.create_tag(from, None).unwrap().tag.key;
        let label = TagChange::Label(to.to_owned());
        store.update_tag(&key, &label).unwrap();
    };
    // Aqui `u:a` se chama "B", e `u:b`, "C".
    rename("A", "B");
    rename("b\u{301}b", "C");
    let conn = store.into_connection();
    conn.execute(
        "UPDATE custom_tags SET tag_key = 'u:b' WHERE label = 'C'",
        [],
    )
    .unwrap();
    drop(conn);
    let mut store = file.store();
    let content = r#"INSERT INTO custom_tags (key, label, color) VALUES
           ('u:a', 'A', '#111111'), ('u:b', 'B', '#222222'), ('u:c', 'C', '#333333');
         INSERT INTO collection (name, match_key, quantity, edition_status, added_at, tags, tags_src)
         VALUES ('A', 'a', 1, 'pending', 1, '["u:a"]', 'manual'),
                ('B', 'b', 1, 'pending', 1, '["u:b"]', 'manual'),
                ('C', 'c', 1, 'pending', 1, '["u:c","u:b","u:a"]', 'manual');
         INSERT INTO decks (id, name, created_at) VALUES (1, 'Um', 1);
         INSERT INTO deck_cards (deck_id, name, tags, tags_src) VALUES
           (1, 'A', '["u:b","u:c"]', 'manual');"#;
    let summary = import(&mut store, latest(content));
    assert_eq!((summary.new_tags, summary.loose_tags), (1, 0));
    let cards = [vec!["u:a 2"], vec!["u:a"], vec!["u:b", "u:a", "u:a 2"]];
    assert_eq!(shown_tags(&store).1, cards);
    let deck = store.list_decks().unwrap()[0].id.clone();
    let tags = store.read_deck(&deck).unwrap().cards.remove(0).tags;
    let tags: Vec<_> = tags.iter().map(|key| &*key.0).collect();
    assert_eq!(tags, ["u:a", "u:b"]);
}

/// A chave vazia não vira etiqueta sem nome: sai da linha, e o resumo conta.
fn tags_without_a_key_are_told(file: &File) {
    let mut store = file.store();
    let content = r#"INSERT INTO collection
           (name, match_key, quantity, edition_status, added_at, tags, tags_src) VALUES
           ('A', 'a', 1, 'pending', 1, '[""," ","ramp"]', 'manual'),
           ('B', 'b', 1, 'pending', 1, '[""]', 'manual');"#;
    let summary = import(&mut store, latest(content));
    assert_eq!(summary.notices.keyless_tags, 3);
    let (tags, cards) = shown_tags(&store);
    assert_eq!(tags, []);
    assert_eq!(cards, [vec!["ramp".to_owned()], vec![]]);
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
    assert_eq!(summary.left_out.first.len(), 1);
    assert_eq!(
        summary.left_out.first[0].reason,
        LeftOutReason::AlreadyShared
    );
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

/// O aplicativo antigo guarda um backup a cada seis horas e, nesse meio, completa sozinho
/// uns campos: importar dois do mesmo dia não pode dobrar tudo sem o usuário saber.
fn another_backup_asks_first(file: &File) {
    let sql = format!(
        "INSERT INTO decks (id, name, created_at) VALUES (1, 'Burn', 1);
         INSERT INTO deck_cards (deck_id, name, scryfall_id, quantity, added_at)
         VALUES (1, 'Raio', '{BOLT}', 4, 5);
         INSERT INTO locations (id, name, created_at) VALUES (1, 'Caixa', 1);
         INSERT INTO collection (name, match_key, scryfall_id, edition_status, quantity, location_id, added_at)
         VALUES ('Opt', 'opt', '{OPT}', 'defined', 2, 1, 5), ('Shock', 'shock', NULL, 'pending', 3, NULL, 5);"
    );
    let filled = format!(
        "{sql} UPDATE deck_cards SET english_name = 'Lightning Bolt', set_code = 'lea', collector_number = '161';
         UPDATE collection SET set_code = 'xln', collector_number = '65', english_name = 'Opt' WHERE name = 'Opt';
         INSERT INTO app_settings VALUES ('last_backup', '123');"
    );
    let more = format!(
        "{filled} INSERT INTO decks (id, name, created_at) VALUES (2, 'Novo', 1);
         INSERT INTO collection (name, match_key, quantity, added_at) VALUES ('Duress', 'duress', 1, 5);"
    );
    let mut store = file.store();
    assert_eq!(store.last_backup(), Ok(None));
    let first = send(&mut store, &bytes(latest(&sql))).unwrap();
    assert_eq!(store.last_backup(), Ok(Some(first.done_at)));
    // Uma linha igual a outra do arquivo, mas posta à mão: está aqui, e não veio de backup.
    let mine = NewCollectionCard {
        name: "Duress".to_owned(),
        location: None,
        quantity: 1,
        finish: CardFinish::Nonfoil,
        condition: CardCondition::NearMint,
        proxy: false,
        for_trade: false,
        printing: None,
    };
    store.add_to_collection(&mine).unwrap();
    // Um mês depois, com outra importação no meio, que limpa as vencidas.
    let conn = store.into_connection();
    conn.execute("UPDATE imports SET done_at = 1", []).unwrap();
    let mut store = file.with(conn);
    store
        .import_collection(&ImportId("outra".to_owned()), &[])
        .unwrap();
    let conn = store.into_connection();
    let before = dump(&conn);
    let mut store = file.with(conn);

    let same = question(&mut store, latest(&filled));
    let totals = ImportTotals {
        decks: 1,
        deck_copies: 4,
        collection_lines: 2,
        collection_copies: 5,
    };
    let all = ImportOverlap {
        decks: 1,
        collection_lines: 2,
        collection_copies: 5,
    };
    let entered = Some(ImportChoice::Everything);
    assert_eq!(same.same_content, Some(SameContent { at: 1, entered }));
    assert_eq!((same.last_at, same.last), (Some(1), Some(totals)));
    assert_eq!(same.new, totals);
    assert_eq!((same.came_before, same.is_here), (Some(all), all));

    let other = question(&mut store, latest(&more));
    assert_eq!(other.same_content, None);
    assert_eq!((other.new.decks, other.new.collection_copies), (2, 6));
    assert_eq!(other.came_before, Some(all));
    assert_eq!(
        (other.is_here.decks, other.is_here.collection_copies),
        (1, 6)
    );
    // O sim dado a um arquivo não serve para outro.
    let everything = ImportChoice::Everything;
    let wrong = store.finish_once(everything, Some(&same.confirmation));
    assert_eq!(wrong, Ok(BackupAnswer::Ask(other.clone())));
    let conn = store.into_connection();
    assert_eq!(dump(&conn), before);

    let mut store = file.with(conn);
    // O sim não passa de uma abertura do banco para a outra.
    let other = question(&mut store, latest(&more));
    confirm(&mut store, everything, &other.confirmation).unwrap();
    let mut owned = owned_lines(&store);
    owned.sort();
    assert_eq!(
        owned,
        [
            "2 Duress [] nonfoil NM",
            "4 Opt [09700000] nonfoil NM em Caixa",
            "6 Shock [] nonfoil NM",
        ]
    );
    assert_eq!(
        deck_lines(&store),
        [
            "Burn: 4 main Raio [b0170000]",
            "Burn (2): 4 main Raio [b0170000]"
        ]
    );
    // Nem serve para o mesmo arquivo depois que ele entrou.
    upload(&mut store, &bytes(latest(&more))).unwrap();
    let again = store.finish_once(everything, Some(&other.confirmation));
    let Ok(BackupAnswer::Ask(again)) = again else {
        panic!("{again:?}");
    };
    assert_eq!(again.same_content.map(|same| same.at), again.last_at);
    assert_eq!(again.last.unwrap().decks, 2);
    assert_eq!(again.came_before.unwrap().decks, 2);
}

/// Mudar as cartas de lugar aqui não faz delas outras: o mesmo backup ainda dobra a coleção.
fn cards_in_another_place_are_here_too(file: &File) {
    let sql = "INSERT INTO locations (id, name, created_at) VALUES (1, 'Caixa', 1);
        INSERT INTO collection (name, match_key, scryfall_id, edition_status, quantity,
          location_id, finish, condition, proxy) VALUES
          ('Opt', 'opt', '09700000-0000-4000-8000-000000000002', 'defined', 3, 1, 'nonfoil', 'NM', 0),
          ('Shock', 'shock', NULL, 'pending', 2, NULL, 'foil', 'SP', 1);";
    let mut store = file.store();
    import(&mut store, latest(sql));
    let count = |store: &mut Store| {
        let is_here = question(store, latest(sql)).is_here;
        (is_here.collection_lines, is_here.collection_copies)
    };
    assert_eq!(count(&mut store), (2, 5));
    let all = |store: &Store| -> Vec<_> {
        let cards = store.collection_cards(&Place::Everywhere).unwrap();
        cards.into_iter().map(|card| card.id).collect()
    };
    let ids = all(&store);
    let binder = store.create_location("Fichário").unwrap().id;
    store.move_collection(&ids, Some(&binder)).unwrap();
    assert_eq!(count(&mut store), (2, 5), "em outro local");
    store.set_for_trade(&ids, true).unwrap();
    assert_eq!(count(&mut store), (2, 5), "para troca");
    // O local do arquivo já não existe aqui.
    let case = store.shelves().unwrap().locations[0].id.clone();
    store.delete_location(&case).unwrap();
    assert_eq!(count(&mut store), (2, 5), "sem o local");
    store.delete_location(&binder).unwrap();
    assert_eq!(count(&mut store), (2, 5), "sem local nenhum");

    // Outro acabamento, outra condição ou proxy são outras cartas.
    let same = CollectionEdit {
        card: ids[0].clone(),
        printing: None,
        name: None,
        finish: None,
        condition: None,
    };
    let foil = CollectionEdit {
        finish: Some(CardFinish::Foil),
        ..same.clone()
    };
    let worn = CollectionEdit {
        condition: Some(CardCondition::Damaged),
        ..same.clone()
    };
    for edit in [foil, worn] {
        let undo = store.edit_collection(&[edit]).unwrap().undo.unwrap();
        assert_eq!(count(&mut store), (1, 2));
        store.restore_collection(&undo).unwrap();
    }
    store.set_collection_proxy(&ids[..1], true).unwrap();
    assert_eq!(count(&mut store), (1, 2));
    store.set_collection_proxy(&ids[..1], false).unwrap();
    // Onde a linha entra não muda: no local dela, e não na igual que está em outro.
    let asked = question(&mut store, latest(sql));
    confirm(&mut store, ImportChoice::Everything, &asked.confirmation).unwrap();
    assert_eq!(all(&store).len(), 4);
    // O que saiu da coleção não está aqui.
    store.remove_from_collection(&all(&store)).unwrap();
    store.create_deck("Um", None).unwrap();
    store
        .add_to_collection(&NewCollectionCard {
            name: "Karn".to_owned(),
            location: None,
            quantity: 1,
            finish: CardFinish::Nonfoil,
            condition: CardCondition::NearMint,
            proxy: false,
            for_trade: false,
            printing: None,
        })
        .unwrap();
    assert_eq!(count(&mut store), (0, 0));
}

/// 20 mil linhas do arquivo sobre as mesmas 20 mil daqui. Só mede.
fn the_time_of_the_question(file: &File) {
    let sql = "INSERT INTO locations (id, name, created_at) VALUES (1, 'Caixa', 1);
        WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 20000)
        INSERT INTO collection (name, match_key, scryfall_id, edition_status, quantity, location_id)
        SELECT 'Carta ' || i, i, printf('%08d-0000-4000-8000-000000000000', i), 'defined', 2, 1
        FROM n;";
    let mut store = file.store();
    import(&mut store, latest(sql));
    let measure = |store: &mut Store, name: &str| {
        upload(store, &bytes(latest(sql))).unwrap();
        store.read_backup().unwrap();
        let mut times = Vec::new();
        let mut here = 0;
        for _ in 0..5 {
            let start = common::now_ms();
            let answer = store.finish_once(ImportChoice::Everything, None).unwrap();
            times.push(common::now_ms() - start);
            let BackupAnswer::Ask(question) = answer else {
                panic!("entrou sem perguntar");
            };
            here = question.is_here.collection_lines;
        }
        times.sort_by(f64::total_cmp);
        common::say(&format!(
            "{name}: já aqui {here}, pergunta em {:.0} ms, pior {:.0} ms",
            times[2], times[4]
        ));
    };
    measure(&mut store, "no mesmo local");
    let cards = store.collection_cards(&Place::Everywhere).unwrap();
    let ids: Vec<_> = cards.into_iter().map(|card| card.id).collect();
    store.move_collection(&ids, None).unwrap();
    measure(&mut store, "em outro local");
}

/// O que veio de uma lista ou foi posto à mão dobraria do mesmo jeito.
fn what_came_another_way_asks_too(file: &File) {
    let sql = "INSERT INTO decks (id, name, created_at) VALUES (1, 'Um', 1);
        INSERT INTO collection (name, match_key, quantity) VALUES ('Opt', 'opt', 2);";
    let opt = NewCollectionCard {
        name: "Opt".to_owned(),
        location: None,
        quantity: 2,
        finish: CardFinish::Nonfoil,
        condition: CardCondition::NearMint,
        proxy: false,
        for_trade: false,
        printing: None,
    };
    let mut store = file.store();
    store
        .import_collection(&ImportId("lista".to_owned()), std::slice::from_ref(&opt))
        .unwrap();
    let asked = question(&mut store, latest(sql));
    assert_eq!((asked.last_at, asked.last), (None, None));
    assert_eq!(asked.same_content, None);
    assert_eq!(asked.came_before, Some(ImportOverlap::default()));
    let here = ImportOverlap {
        decks: 0,
        collection_lines: 1,
        collection_copies: 2,
    };
    assert_eq!(asked.is_here, here);

    // A coleção mudou depois da pergunta, primeiro com os mesmos totais: o que o usuário leu já
    // não vale.
    let line = store.collection_cards(&Place::Everywhere).unwrap()[0]
        .id
        .clone();
    store
        .set_for_trade(std::slice::from_ref(&line), true)
        .unwrap();
    let answer = store.finish_once(ImportChoice::Collection, Some(&asked.confirmation));
    let Ok(BackupAnswer::Ask(asked)) = answer else {
        panic!("entrou com a coleção diferente: {answer:?}");
    };
    assert_eq!(asked.is_here, here);
    store.set_for_trade(&[line], false).unwrap();
    store.add_to_collection(&opt).unwrap();
    let answer = store.finish_once(ImportChoice::Collection, Some(&asked.confirmation));
    assert!(matches!(answer, Ok(BackupAnswer::Ask(_))));
    assert_eq!(owned_lines(&store), ["4 Opt [] nonfoil NM"]);
    // Só os decks, que aqui não há, entram direto.
    let answer = store.finish_once(ImportChoice::Decks, None);
    assert!(matches!(answer, Ok(BackupAnswer::Done(_))));
    assert_eq!(owned_lines(&store), ["4 Opt [] nonfoil NM"]);

    // E um deck feito à mão faz perguntar pelos decks, mas não pela coleção.
    store.clear_collection(&Place::Everywhere).unwrap();
    upload(&mut store, &bytes(latest(sql))).unwrap();
    let answer = store.finish_once(ImportChoice::Decks, None);
    assert!(matches!(answer, Ok(BackupAnswer::Ask(_))));
    let answer = store.finish_once(ImportChoice::Collection, None);
    assert!(matches!(answer, Ok(BackupAnswer::Done(_))));
}

fn old_records_do_not_stop_the_question(file: &File) {
    let sql = "INSERT INTO decks (id, name, created_at) VALUES (1, 'Um', 1);
        INSERT INTO deck_cards (deck_id, name, added_at) VALUES (1, 'Opt', 5);";
    let mut store = file.store();
    import(&mut store, latest(sql));
    // Como era antes de o registro dizer o que entrou, e um que nada diz.
    let old = r#"[{"decks":[],"collection_lines":0,"collection_copies":0},["um"],[]]"#;
    for record in [old, "7"] {
        let conn = store.into_connection();
        conn.execute("UPDATE imports SET lines = ?1, done_at = 1", [record])
            .unwrap();
        store = file.with(conn);
        let asked = question(&mut store, latest(sql));
        assert_eq!((asked.last_at, asked.last), (Some(1), None));
        assert_eq!(asked.came_before, None);
        let entered = None;
        assert_eq!(asked.same_content, Some(SameContent { at: 1, entered }));
        assert_eq!((asked.new.decks, asked.is_here.decks), (1, 1));
    }
    let asked = question(&mut store, latest(sql));
    confirm(&mut store, ImportChoice::Everything, &asked.confirmation).unwrap();
    // O último se lê, e o de antes ainda não.
    let asked = question(&mut store, latest(sql));
    assert_eq!(asked.last.unwrap().decks, 1);
    assert_eq!(asked.came_before, None);
    assert_eq!(asked.same_content.unwrap().entered, None);
}

/// Dizer "este arquivo já entrou" seria mentira se dele só vieram os decks.
fn a_file_that_entered_in_parts(file: &File) {
    let sql = "INSERT INTO decks (id, name, created_at) VALUES (1, 'Um', 1);
        INSERT INTO collection (name, match_key, added_at) VALUES ('Opt', 'opt', 5);";
    let only_decks = "INSERT INTO decks (id, name, created_at) VALUES (1, 'Dois', 1);";
    let entered = |store: &mut Store, sql: &str| {
        let asked = question(store, latest(sql));
        asked.same_content.unwrap().entered
    };
    let mut store = file.store();
    upload(&mut store, &bytes(latest(sql))).unwrap();
    store.finish_once(ImportChoice::Decks, None).unwrap();
    assert_eq!(entered(&mut store, sql), Some(ImportChoice::Decks));
    // Ele ainda está à espera, e aqui não há coleção.
    store.finish_once(ImportChoice::Collection, None).unwrap();
    assert_eq!(entered(&mut store, sql), Some(ImportChoice::Everything));
    // Escolher tudo num arquivo que só tem decks traz só os decks.
    import(&mut store, latest(only_decks));
    assert_eq!(entered(&mut store, only_decks), Some(ImportChoice::Decks));
}

fn decks_and_collection_enter_apart(file: &File) {
    let both = "INSERT INTO decks (id, name, created_at) VALUES (1, 'Um', 1);
        INSERT INTO deck_cards (deck_id, name) VALUES (1, 'Opt'), (1, ' ');
        INSERT INTO locations (id, name, created_at) VALUES (1, 'Caixa', 1);
        INSERT INTO collection (name, match_key, location_id, finish)
        VALUES ('Shock', 'shock', 1, 'foil'), ('Shock', 'shock', 1, 'glossy');
        INSERT INTO custom_tags (key, label, color) VALUES ('u:a', 'A', '#111');
        INSERT INTO multi_deck VALUES ('shock', 2);";
    let mut store = file.store();
    upload(&mut store, &bytes(latest(both))).unwrap();
    let Ok(BackupAnswer::Done(decks)) = store.finish_once(ImportChoice::Decks, None) else {
        panic!("a primeira importação não pergunta");
    };
    let decks = decks.summary;
    assert_eq!(deck_lines(&store), ["Um: 1 main Opt []"]);
    assert!(owned_lines(&store).is_empty() && store.shelves().unwrap().locations.is_empty());
    // O nome da carta vem da coleção, mesmo sem ela entrar.
    assert_eq!((decks.shared, decks.new_tags), (1, 1));
    assert_eq!(decks.left_out.first.len(), 1);
    assert_eq!(decks.left_out.first[0].reason, LeftOutReason::NoName);
    assert_eq!(decks.notices.without_edition, 1);

    let asked = question(&mut store, latest(both));
    let last = asked.last.unwrap();
    assert_eq!((last.decks, last.collection_lines), (1, 0));
    assert_eq!((asked.new.decks, asked.new.collection_lines), (1, 1));
    let before = asked.came_before.unwrap();
    assert_eq!((before.decks, before.collection_lines), (1, 0));
    let owned = confirm(&mut store, ImportChoice::Collection, &asked.confirmation);
    let owned = owned.unwrap().summary;
    assert_eq!(deck_lines(&store), ["Um: 1 main Opt []"]);
    assert_eq!(owned_lines(&store), ["1 Shock [] foil NM em Caixa"]);
    assert_eq!((owned.shared, owned.new_tags, owned.decks.len()), (0, 0, 0));
    assert_eq!(
        owned.left_out.first[0].reason,
        LeftOutReason::UnknownFinish("glossy".to_owned())
    );

    // A escolha que o arquivo não tem é recusada, e ele continua à espera.
    let only_decks = "INSERT INTO decks (id, name, created_at) VALUES (1, 'Dois', 1);";
    upload(&mut store, &bytes(latest(only_decks))).unwrap();
    assert_eq!(
        store.finish_once(ImportChoice::Collection, None),
        Err(StoreError::Invalid("o arquivo não tem coleção".into()))
    );
    let answer = store.finish_once(ImportChoice::Decks, None).unwrap();
    assert!(matches!(answer, BackupAnswer::Ask(_)));
}

/// Quem apaga por engano recupera do mesmo arquivo.
fn what_was_deleted_comes_back(file: &File) {
    let sql = "INSERT INTO decks (id, name, created_at) VALUES (1, 'Um', 1);
        INSERT INTO deck_cards (deck_id, name, added_at) VALUES (1, 'Opt', 5);
        INSERT INTO locations (id, name, created_at) VALUES (1, 'Caixa', 1);
        INSERT INTO collection (name, match_key, location_id, added_at) VALUES ('Opt', 'opt', 1, 5);";
    let mut store = file.store();
    store.create_deck("Meu", None).unwrap();
    let summary = import(&mut store, latest(sql));
    store.delete_deck(&summary.decks[0].deck).unwrap();
    store.clear_collection(&Place::Everywhere).unwrap();
    let place = store.shelves().unwrap().locations[0].id.clone();
    store.delete_location(&place).unwrap();

    let asked = question(&mut store, latest(sql));
    assert!(asked.same_content.is_some());
    let before = asked.came_before.unwrap();
    assert_eq!((before.decks, before.collection_lines), (1, 1));
    assert_eq!(asked.is_here, ImportOverlap::default());
    confirm(&mut store, ImportChoice::Everything, &asked.confirmation).unwrap();
    assert_eq!(deck_lines(&store), ["Um: 1 main Opt []"]);
    assert_eq!(owned_lines(&store), ["1 Opt [] nonfoil NM em Caixa"]);
}

fn the_file_can_be_let_go(file: &File) {
    let sql = "INSERT INTO decks (id, name, created_at) VALUES (1, 'Um', 1);";
    let mut store = file.store();
    let not_started = Err(StoreError::ArrivalLost);
    let everything = ImportChoice::Everything;
    store.cancel_backup();
    upload(&mut store, &bytes(latest(sql))).unwrap();
    store.cancel_backup();
    assert_eq!(store.finish_once(everything, None), not_started);
    import(&mut store, latest(sql));
    let asked = question(&mut store, latest(sql));
    // Depois da pergunta, não chega mais pedaço.
    assert!(store.append_backup(0, "").is_err());
    let answer = store.finish_once(everything, Some(&asked.confirmation));
    assert_eq!(answer, not_started);
    let asked = question(&mut store, latest(sql));
    store.cancel_backup();
    let answer = store.finish_once(everything, Some(&asked.confirmation));
    assert_eq!(answer, not_started);
    assert_eq!(store.list_decks().unwrap().len(), 1);
}

/// Ler antes diz o que vai entrar e não muda nada: nem o banco, nem o que o `finish` responde.
fn reading_first_writes_nothing(file: &File) {
    let sql = "INSERT INTO decks (id, name, created_at) VALUES (1, 'Um', 1), (2, 'Dois', 1);
        INSERT INTO deck_cards (deck_id, name, scryfall_id, quantity, added_at)
        VALUES (1, 'Opt', NULL, 4, 5), (2, 'Opt', NULL, 0, 5);
        INSERT INTO collection (name, match_key, scryfall_id, quantity, added_at)
        VALUES ('Opt', 'opt', NULL, 3, 5), ('Karn', 'karn', NULL, 2, 5);";
    let everything = ImportChoice::Everything;
    let mut store = file.store();
    let not_started = StoreError::ArrivalLost;
    assert_eq!(store.read_backup(), Err(not_started.clone()));

    let old = bytes(latest(sql));
    // Com o banco vazio e, depois, com o que entrou.
    for is_first in [true, false] {
        let before = dump(&file.connect());
        upload(&mut store, &old).unwrap();
        let totals = store.read_backup().unwrap();
        assert_eq!(store.read_backup().unwrap(), totals);
        assert_eq!((totals.decks, totals.deck_copies), (2, 4));
        assert_eq!((totals.collection_lines, totals.collection_copies), (2, 5));
        assert_eq!(dump(&file.connect()), before);
        let done = match store.finish_once(everything, None).unwrap() {
            BackupAnswer::Done(done) => {
                assert!(is_first);
                done
            }
            BackupAnswer::Ask(question) => {
                assert!(!is_first);
                assert_eq!(question.new, totals);
                assert_eq!(store.read_backup().unwrap(), totals);
                confirm(&mut store, everything, &question.confirmation).unwrap()
            }
            BackupAnswer::Already(entered) => panic!("já tinha entrado: {entered:?}"),
        };
        assert_eq!(done.summary.totals(), totals);
        assert_eq!(store.read_backup(), Err(not_started.clone()));
    }

    upload(&mut store, &old).unwrap();
    store.read_backup().unwrap();
    store.cancel_backup();
    assert_eq!(store.read_backup(), Err(not_started.clone()));
    let size = u32::try_from(old.len()).unwrap();
    store.begin_backup(size).unwrap();
    store
        .append_backup(0, &STANDARD.encode(&old[..old.len() / 2]))
        .unwrap();
    let cut = StoreError::Invalid("o arquivo chegou cortado".into());
    assert_eq!(store.read_backup(), Err(cut));
    assert_eq!(store.read_backup(), Err(not_started));
}

/// Falta espaço só na gravação final, com o arquivo já lido.
fn a_full_disk_writes_nothing(file: &File) {
    let sql = "WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 3000)
        INSERT INTO collection (name, match_key, scryfall_id, quantity, added_at)
        SELECT 'Carta ' || i, 'carta ' || i, NULL, 1, 5 FROM n;";
    let old = bytes(latest(sql));
    let mut store = file.store();
    store.create_deck("Antes", None).unwrap();
    let conn = store.into_connection();
    let pages: u32 = conn
        .query_row("PRAGMA page_count", [], |row| row.get(0))
        .unwrap();
    // O SQLite responde como no disco cheio.
    conn.query_row(&format!("PRAGMA max_page_count = {pages}"), [], |_| Ok(()))
        .unwrap();
    let mut store = file.with(conn);
    let before = dump(&file.connect());
    assert_eq!(send(&mut store, &old).err(), Some(StoreError::NoSpace));
    assert_eq!(dump(&file.connect()), before);
    assert_eq!(file.backup_files(), 0);
    drop(store);

    let done = send(&mut file.store(), &old).unwrap();
    assert_eq!(done.summary.totals().collection_lines, 3000);
}

fn a_store_that_reopens_loses_the_file(file: &File) {
    let old = bytes(latest(
        "INSERT INTO decks (id, name, created_at) VALUES (1, 'Um', 1);",
    ));
    let lost = Some(StoreError::ArrivalLost);
    let mut store = file.store();
    store.begin_backup(old.len().try_into().unwrap()).unwrap();
    store
        .append_backup(0, &STANDARD.encode(&old[..1000]))
        .unwrap();
    drop(store);
    let mut store = file.store();
    let part = STANDARD.encode(&old[1000..]);
    assert_eq!(store.append_backup(1000, &part).err(), lost);
    assert_eq!(store.read_backup().err(), lost);
    assert_eq!(
        store.finish_once(ImportChoice::Everything, None).err(),
        lost
    );
    send(&mut store, &old).unwrap();
}

/// O arquivo é dado do usuário: não fica esquecido no aparelho por nenhuma saída.
fn no_file_is_left_behind(file: &File) {
    let whole = bytes(latest(
        "INSERT INTO decks (id, name, created_at) VALUES (1, 'Um', 1);",
    ));
    let everything = ImportChoice::Everything;
    let size = whole.len().try_into().unwrap();
    let half = STANDARD.encode(&whole[..whole.len() / 2]);
    // O que uma queda deixou some ao abrir.
    file.leave_backup(&whole);
    assert_eq!(file.backup_files(), 1);
    let mut store = file.store();
    assert_eq!(file.backup_files(), 0);

    // Desistência no meio.
    store.begin_backup(size).unwrap();
    store.append_backup(0, &half).unwrap();
    store.cancel_backup();
    assert_eq!(file.backup_files(), 0);
    // Pedaço errado, e pedaço a mais.
    store.begin_backup(size).unwrap();
    store.append_backup(0, "%").unwrap_err();
    assert_eq!(file.backup_files(), 0);
    store.begin_backup(size).unwrap();
    store.append_backup(0, &half).unwrap();
    let end = u32::try_from(whole.len() / 2).unwrap();
    store
        .append_backup(end, &STANDARD.encode(&whole))
        .unwrap_err();
    assert_eq!(file.backup_files(), 0);
    // Repetido, ou depois de um que faltou.
    for at in [0, end + 1] {
        store.begin_backup(size).unwrap();
        store.append_backup(0, &half).unwrap();
        let refused = StoreError::Invalid("pedaço de backup fora do lugar".into());
        assert_eq!(store.append_backup(at, &half), Err(refused));
        assert_eq!(file.backup_files(), 0);
    }
    // Cortado, de outro programa e estragado.
    store.begin_backup(size).unwrap();
    store.append_backup(0, &half).unwrap();
    store.finish_once(everything, None).unwrap_err();
    assert_eq!(file.backup_files(), 0);
    upload(&mut store, &[b'a'; 5000]).unwrap();
    store.finish_once(everything, None).unwrap_err();
    assert_eq!(file.backup_files(), 0);
    upload(&mut store, &whole[..whole.len() / 2]).unwrap();
    store.finish_once(everything, None).unwrap_err();
    assert_eq!(file.backup_files(), 0);
    // Outro começo no lugar do que chegava, e o banco fechado no meio.
    store.begin_backup(size).unwrap();
    store.append_backup(0, &half).unwrap();
    upload(&mut store, &whole).unwrap();
    drop(store);
    assert_eq!(file.backup_files(), 0);
    // Assim que foi lido, sem `finish`.
    let mut store = file.store();
    upload(&mut store, &whole).unwrap();
    store.read_backup().unwrap();
    assert_eq!(file.backup_files(), 0);
    // Depois de entrar, e já na hora da pergunta.
    upload(&mut store, &whole).unwrap();
    let done = store.finish_once(everything, None).unwrap();
    assert!(matches!(done, BackupAnswer::Done(_)));
    assert_eq!(file.backup_files(), 0);
    upload(&mut store, &whole).unwrap();
    let asked = store.finish_once(everything, None).unwrap();
    assert!(matches!(asked, BackupAnswer::Ask(_)));
    assert_eq!(file.backup_files(), 0);
}

/// Sem a pasta, só não se importa backup.
fn a_store_without_a_backup_folder(file: &File) {
    let why = StoreError::Failed("pasta do backup: sem lugar".to_owned());
    let mut store = Store::new(file.connect()).unwrap();
    store.set_backups(Err(why.clone()));
    assert!(!store.has_backups());
    assert_eq!(store.begin_backup(1000), Err(why));
    store.create_deck("Deck", None).unwrap();
    assert_eq!(store.list_decks().unwrap().len(), 1);
    // A pasta que abre depois do banco começa limpa.
    file.leave_backup(b"sobra");
    store.set_backups(Ok(file.backups()));
    assert!(store.has_backups());
    assert_eq!(file.backup_files(), 0);
    store.begin_backup(1000).unwrap();
}

/// O que é só do navegador: a queda no meio do envio e a pasta que não é a do backup.
#[cfg(target_arch = "wasm32")]
mod folder {
    use grimorio_store::BackupFolder;
    use js_sys::{Array, Function, Promise};
    use sqlite_wasm_rs::WasmOsCallback;
    use wasm_bindgen_futures::JsFuture;
    use wasm_bindgen_test::wasm_bindgen_test;

    use super::{File, FinishOnce as _, ImportChoice, STANDARD, bytes, latest};
    use base64::Engine as _;

    /// Escreve um megabyte em cada arquivo solto da pasta, se pedido, e devolve os tamanhos.
    const SLOTS: &str = "return (async () => {
        const sizes = [];
        const walk = async (dir) => {
            for await (const entry of dir.values()) {
                if (entry.kind === 'directory') { await walk(entry); continue; }
                if (entry.name.includes('lock')) continue;
                const file = await entry.createSyncAccessHandle();
                if (fill) file.write(new Uint8Array(1 << 20).fill(7), { at: 4096 });
                file.flush();
                sizes.push(file.getSize());
                file.close();
            }
        };
        const root = await navigator.storage.getDirectory();
        await walk(await root.getDirectoryHandle(folder));
        return sizes;
    })()";

    async fn sizes(fill: bool) -> Vec<f64> {
        let look = Function::new_with_args("folder, fill", SLOTS);
        let sizes = look.call2(&look, &File::BACKUPS.into(), &fill.into());
        let sizes = JsFuture::from(Promise::from(sizes.unwrap())).await;
        let sizes = Array::from(&sizes.unwrap());
        sizes.iter().filter_map(|size| size.as_f64()).collect()
    }

    /// O worker que cai deixa os pedaços num arquivo que ainda não tem nome.
    #[wasm_bindgen_test]
    async fn a_fall_in_the_middle() {
        let file = File::new("queda").await;
        let pool = file.backup_pool();
        pool.pause().unwrap();
        assert_eq!(sizes(true).await, [1_052_672.0]);
        pool.resume().await.unwrap();
        pool.pause().unwrap();
        assert_eq!(sizes(false).await, [4096.0]);
        pool.resume().await.unwrap();
    }

    /// O envio no meio não segura as outras pastas nem o banco.
    #[wasm_bindgen_test]
    async fn the_store_works_while_it_arrives() {
        let file = File::new("envio").await;
        let whole = bytes(latest(
            "INSERT INTO decks (id, name, created_at) VALUES (1, 'Um', 1);",
        ));
        let mut store = file.store().with_cards(file.folder());
        store.begin_backup(whole.len().try_into().unwrap()).unwrap();
        let (first, last) = whole.split_at(5000);
        store.append_backup(0, &STANDARD.encode(first)).unwrap();
        store.create_deck("Meu", None).unwrap();
        store.append_backup(5000, &STANDARD.encode(last)).unwrap();
        store.finish_once(ImportChoice::Everything, None).unwrap();
        // Outra aba pede o banco no meio de um envio.
        store.begin_backup(5000).unwrap();
        store.append_backup(0, &STANDARD.encode(first)).unwrap();
        drop(store);
        file.reopen().await;
        assert_eq!(file.store().list_decks().unwrap().len(), 1);
    }

    #[wasm_bindgen_test]
    async fn another_folder_is_refused() {
        for name in ["grimorio-teste", "grimorio-teste-cartas"] {
            let refused = BackupFolder::install::<WasmOsCallback>(name).await;
            assert!(refused.is_err(), "{name}");
        }
    }
}

fn lost_editions_are_listed(file: &File) {
    let mut store = file.store();
    let summary = import(
        &mut store,
        latest(&format!(
            "INSERT INTO decks (id, name, created_at) VALUES (1, 'Um', 1);
             INSERT INTO deck_cards (deck_id, name, scryfall_id, set_code, collector_number, quantity)
             VALUES (1, 'Opt', NULL, 'XLN', '65', 2), (1, 'Shock', NULL, 'm19', NULL, 1),
                    (1, 'Raio', '{BOLT}', 'lea', '161', 1), (1, 'Duress', NULL, NULL, '7', 1);
             INSERT INTO collection (name, match_key, scryfall_id, set_code, collector_number, edition_status, quantity)
             VALUES ('Opt', 'opt', '{OPT}', 'xln', '65', 'pending', 3);"
        )),
    );
    let deck = ImportPlace::Deck("Um".to_owned());
    let lost =
        |place: &ImportPlace, name: &str, set: &str, number: Option<&str>, quantity| LostEdition {
            place: place.clone(),
            name: name.to_owned(),
            set_code: set.to_owned(),
            number: number.map(str::to_owned),
            quantity,
        };
    assert_eq!(
        summary.lost_editions.first,
        [
            lost(&deck, "Opt", "xln", Some("65"), 2),
            lost(&deck, "Shock", "m19", None, 1),
            lost(&ImportPlace::Collection, "Opt", "xln", Some("65"), 3),
        ]
    );
    assert_eq!(summary.notices.without_edition, 4);

    // A lista tem fim, e o resto é contado.
    let many = "INSERT INTO decks (id, name, created_at) VALUES (1, 'Dois', 1);
        WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 230)
        INSERT INTO deck_cards (deck_id, name, set_code, collector_number, quantity)
        SELECT 1, 'Carta ' || i, 'xln', i, i % 2 FROM n;
        WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 230)
        INSERT INTO collection (name, match_key, set_code, collector_number, quantity)
        SELECT 'Carta ' || i, i, 'xln', i, i % 2 FROM n;";
    let summary = import(&mut store, latest(many));
    let lost = &summary.lost_editions;
    assert_eq!((lost.first.len(), lost.more), (200, 30));
    let left = &summary.left_out;
    assert_eq!((left.first.len(), left.more), (200, 30));
}

fn sums_do_not_overflow(file: &File) {
    let mut store = file.store();
    let half =
        "INSERT INTO collection (name, match_key, quantity) VALUES ('Opt', 'opt', 3000000000);";
    import(&mut store, latest(half));
    let conn = store.into_connection();
    let before = dump(&conn);
    let mut store = file.with(conn);
    let reason = "a soma das cópias de Opt passa de 4.294.967.295";
    assert_eq!(refusal_to_enter(&mut store, &bytes(latest(half))), reason);
    let deck = "INSERT INTO decks (id, name, created_at) VALUES (1, 'Um', 1);
        INSERT INTO deck_cards (deck_id, name, quantity)
        VALUES (1, 'Opt', 3000000000), (1, 'OPT', 3000000000);";
    let reason = "a soma das cópias de OPT passa de 4.294.967.295";
    assert_eq!(refusal_to_enter(&mut store, &bytes(latest(deck))), reason);
    assert_eq!(dump(&store.into_connection()), before);
}

fn huge_files_are_refused(file: &File) {
    let mut store = file.store();
    let many = |limit: u32, insert: &str| {
        format!(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {limit})
             INSERT INTO {insert} FROM n;"
        )
    };
    let decks = "decks (id, name, created_at) SELECT i, 'Deck', 1";
    let long = "o arquivo tem um texto com mais de 10 mil letras";
    for (sql, reason) in [
        (
            many(500_001, "multi_deck SELECT i, 1"),
            "o arquivo tem mais de 500 mil linhas",
        ),
        (many(5_001, decks), "o arquivo tem mais de 5 mil decks"),
        (
            many(
                5_001,
                "locations (id, name, created_at) SELECT i, 'L' || i, 1",
            ),
            "o arquivo tem mais de 5 mil locais",
        ),
        // Antes de haver a tabela de locais, eles vinham escritos em cada linha.
        (
            many(5_001, "custom_tags (key, label, color) SELECT i, i, ''")
                + "INSERT INTO decks (id, name, created_at) VALUES (1, 'Um', 1);",
            "o arquivo tem mais de 5 mil etiquetas",
        ),
        (
            "INSERT INTO decks (id, name, created_at) VALUES (1, printf('%.10001c', 'a'), 1);"
                .to_owned(),
            long,
        ),
        (
            "INSERT INTO decks (id, name, created_at) VALUES (1, 'Um', 1);
             INSERT INTO card_index (oracle_id, english_name, updated_at)
             VALUES ('a', printf('%.10001c', 'a'), 1);"
                .to_owned(),
            long,
        ),
        // Um campo só, que entraria inteiro na memória. Também o que não se importa.
        (
            "INSERT INTO decks (id, name, notes, created_at)
             VALUES (1, 'Um', printf('%.9000000c', 'a'), 1);"
                .to_owned(),
            "as anotações de um deck passam de 1 MB",
        ),
        (
            "INSERT INTO decks (id, name, created_at)
             VALUES (1, printf('%.9000000c', 'a'), 1);"
                .to_owned(),
            "o arquivo tem um texto grande demais",
        ),
    ] {
        assert_eq!(refusal(&mut store, &bytes(latest(&sql))), reason);
    }
    // Antes da tabela de locais, eles vinham escritos nas linhas.
    let places = "collection (name, match_key, location) SELECT 'A', i, 'L' || i";
    let places = old(18, |conn, step| {
        if step == 18 {
            conn.execute_batch(&many(5_001, places)).unwrap();
        }
    });
    let reason = "o arquivo tem mais de 5 mil locais";
    assert_eq!(refusal(&mut store, &bytes(places)), reason);
    assert_eq!(store.list_decks(), Ok(Vec::new()));
    // São letras, e não bytes: em português, o acento ocupa dois.
    let accents = |letters| {
        format!(
            "INSERT INTO collection (name, match_key)
             VALUES (replace(printf('%.{letters}c', 'a'), 'a', 'á'), 'a');"
        )
    };
    assert_eq!(refusal(&mut store, &bytes(latest(&accents(10_001)))), long);
    import(&mut store, latest(&accents(10_000)));
    // No limite entra, também quando todos os nomes já existem. As anotações podem ser
    // maiores.
    let most = format!(
        "{} UPDATE decks SET notes = printf('%.20000c', 'a') WHERE id = 1;",
        many(5_000, decks)
    );
    assert_eq!(import(&mut store, latest(&most)).notices.notes, 1);
    let again = import(&mut store, latest(&most));
    assert_eq!(again.decks[4_999].name, "Deck (5001)");
    assert_eq!(store.list_decks().unwrap().len(), 10_000);
}

/// O texto da recusa, que a tela mostra.
fn refusal(store: &mut Store, bytes: &[u8]) -> String {
    // Ler antes recusa com a mesma frase.
    let read = upload(store, bytes).and_then(|()| store.read_backup().map(|_| ()));
    let reason = refusal_to_enter(store, bytes);
    assert_eq!(read, Err(StoreError::Invalid(reason.clone().into())));
    reason
}

/// Por que o arquivo não entra, mesmo que se leia.
fn refusal_to_enter(store: &mut Store, bytes: &[u8]) -> String {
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
    let mut store = file.with(conn);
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
        Err(StoreError::Invalid("o arquivo passa de 500 MB".into()))
    );
    assert!(store.append_backup(0, "").is_err());
    store.begin_backup(3).unwrap();
    store.append_backup(0, &STANDARD.encode("ab")).unwrap();
    assert!(store.finish_once(ImportChoice::Everything, None).is_err());
    store.begin_backup(3).unwrap();
    assert!(store.append_backup(0, &STANDARD.encode("abcd")).is_err());
    assert!(store.finish_once(ImportChoice::Everything, None).is_err());
    store.begin_backup(3).unwrap();
    assert!(store.append_backup(0, "não é base64").is_err());

    let conn = store.into_connection();
    assert_eq!(dump(&conn), before);
    let mut store = file.with(conn);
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
    // Com o tipo trocado, ou o SQLite recusa o esquema, ou a conferência daqui.
    let not_ours = "o arquivo não é um backup do Grimório";
    let spoiled = "o arquivo está estragado";
    let foreign = "CREATE VIRTUAL TABLE x USING fts5(a)";
    for (kind, sql, expected) in [
        ("table", foreign, not_ours),
        ("TABLE", foreign, not_ours),
        ("VIEW", "CREATE VIEW x AS SELECT 1", not_ours),
        ("index", foreign, spoiled),
        // Num arquivo em disco, este o SQLite aceita.
        ("trigger", foreign, not_ours),
        ("table", "CREATE VIEW x AS SELECT 1", spoiled),
    ] {
        let conn = latest(deck);
        conn.pragma_update(None, "writable_schema", true).unwrap();
        conn.execute(
            "INSERT INTO sqlite_schema (type, name, tbl_name, rootpage, sql)
             VALUES (?1, 'x', 'x', 0, ?2)",
            [kind, sql],
        )
        .unwrap();
        conn.pragma_update(None, "writable_schema", false).unwrap();
        let reason = refusal(&mut store, &bytes(conn));
        assert_eq!(reason, expected, "{kind} {sql}");
    }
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
        store = file.with(conn);
        if send(&mut store, &broken).is_err() {
            refused += 1;
            let conn = store.into_connection();
            assert_eq!(dump(&conn), before);
            store = file.with(conn);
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
        let mut store = file.with(conn);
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
type Model = BTreeMap<String, Sum>;

/// O que uma linha do banco novo juntou.
#[derive(Debug, Clone, Default, PartialEq)]
struct Sum {
    copies: u64,
    /// Da mais antiga.
    added_at: i64,
    tags: BTreeSet<String>,
}

fn join(model: &mut Model, line: String, new: Sum) {
    let sum = model.entry(line).or_insert_with(|| Sum {
        added_at: new.added_at,
        ..Sum::default()
    });
    sum.copies += new.copies;
    sum.added_at = sum.added_at.min(new.added_at);
    sum.tags.extend(new.tags);
}

/// Os decks, os locais e o catálogo do arquivo sorteado.
fn before_the_dice() -> Connection {
    latest(&format!(
        "INSERT INTO decks (id, name, created_at) VALUES (1, 'Zero', 3), (2, 'Um', 2), (3, 'Dois', 1);
         INSERT INTO locations (id, name, created_at) VALUES (1, 'Caixa', 1), (2, 'Pasta', 1);
         INSERT INTO printings (set_code, number, oracle_id, english_name, scryfall_id)
         VALUES ('xln', '65', 'opt', 'Opt', '{OPT}');
         DROP INDEX collection_print_uniq;"
    ))
}

/// Um arquivo sorteado e as linhas que o banco novo deve ter.
fn random_backup(dice: &mut Dice) -> (Connection, Model) {
    let conn = before_the_dice();
    let mut model = Model::new();
    let names = ["Opt", "ópt", "Raio", "Swamp", "Fire // Ice"];
    for _ in 0..80 {
        let name = dice.pick(&names);
        let english = dice.pick(&[None, Some("Opt"), Some("Lightning Bolt")]);
        let mut id = dice.pick(&[None, Some(BOLT), Some(OPT), Some(SWAMP)]);
        let number = dice.pick(&[None, Some("65"), Some("999")]);
        let quantity = u32::try_from(dice.roll(6)).unwrap();
        let proxy = dice.roll(2) == 1;
        let added_at = 1 + i64::try_from(dice.roll(1000)).unwrap();
        let tag = dice.pick(&[None, Some("ramp"), Some("u:minha")]);
        let tags = tag.map(|tag| format!("[\"{tag}\"]"));
        let writer = dice.pick(&["manual", "scryfall"]);
        let known = normalize_name(english.unwrap_or(name));
        let find = |id: Option<&'static str>| {
            // Sem id, o catálogo do arquivo acha a impressão, se o nome é o dela.
            id.or((number == Some("65") && known == "opt").then_some(OPT))
        };
        let sum = Sum {
            copies: quantity.into(),
            added_at,
            tags: tag
                .filter(|_| writer == "manual")
                .map(str::to_owned)
                .into_iter()
                .collect(),
        };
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
                "INSERT INTO deck_cards (deck_id, name, english_name, scryfall_id, set_code,
                   collector_number, quantity, zone, proxy, added_at, tags, tags_src)
                 VALUES (?1, ?2, ?3, ?4, 'xln', ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    id_of_deck, name, english, id, number, quantity, zone, proxy, added_at, tags,
                    writer
                ],
            )
            .unwrap();
            if quantity > 0 && deck != "Nenhum" && zone != "limbo" {
                let key = find(id).unwrap_or(&known);
                let line = format!("{deck} {zone} {key} {}", u8::from(proxy));
                join(&mut model, line, sum);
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
                "INSERT INTO collection (name, match_key, english_name, scryfall_id, set_code,
                   collector_number, quantity, edition_status, finish, condition, location_id,
                   for_trade, proxy, added_at, tags, tags_src)
                 VALUES (?1, ?1, ?2, ?3, 'xln', ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                params![
                    name,
                    english,
                    id,
                    number,
                    quantity,
                    status,
                    finish,
                    condition,
                    id_of_place,
                    trade,
                    proxy,
                    added_at,
                    tags,
                    writer
                ],
            )
            .unwrap();
            if quantity > 0 {
                id = if status == "defined" { find(id) } else { None };
                let line = format!(
                    "{place} {} {finish} {condition} {} {}",
                    id.unwrap_or(&known),
                    u8::from(proxy),
                    u8::from(trade)
                );
                join(&mut model, line, sum);
            }
        }
    }
    (conn, model)
}

/// O mesmo, lido do banco novo.
fn stored(conn: &Connection) -> Model {
    let mut model = Model::new();
    let mut select = conn
        .prepare(
            "SELECT d.name || ' ' || c.zone || ' ' || COALESCE(printing_id, name_norm) || ' ' ||
                    proxy, quantity, added_at, tags
             FROM deck_cards c JOIN decks d ON d.id = deck_id
             WHERE c.deleted_at IS NULL AND d.deleted_at IS NULL
             UNION ALL
             SELECT COALESCE(l.name, '') || ' ' || COALESCE(printing_id, c.name_norm) || ' ' ||
                    finish || ' ' || condition || ' ' || proxy || ' ' || for_trade,
                    quantity, added_at, tags
             FROM collection c LEFT JOIN locations l ON l.id = location_id
             WHERE c.deleted_at IS NULL",
        )
        .unwrap();
    let mut rows = select.query([]).unwrap();
    while let Some(row) = rows.next().unwrap() {
        let tags: Option<String> = row.get(3).unwrap();
        let tags = tags.map(|tags| serde_json::from_str(&tags).unwrap());
        let sum = Sum {
            copies: u64::from(row.get::<_, u32>(1).unwrap()),
            added_at: row.get(2).unwrap(),
            tags: tags.unwrap_or_default(),
        };
        assert_eq!(model.insert(row.get(0).unwrap(), sum), None);
    }
    model
}

fn random_backups_come_back_whole(file: &File) {
    let mut store = file.store();
    let mut dice = Dice(20_261_223);
    let mut owned = Model::new();
    for turn in 0..12 {
        for deck in store.list_decks().unwrap() {
            store.delete_deck(&deck.id).unwrap();
        }
        let (conn, model) = random_backup(&mut dice);
        let old = bytes(conn);
        upload(&mut store, &old).unwrap();
        let totals = store.read_backup().unwrap();
        let summary = send(&mut store, &old).unwrap().summary;
        assert_eq!(summary.totals(), totals, "rodada {turn}");
        // A coleção soma à das rodadas de antes; os decks, apagados, são só os desta.
        let is_deck = |line: &str| {
            ["Zero ", "Um ", "Dois "]
                .iter()
                .any(|d| line.starts_with(d))
        };
        let mut expected = owned.clone();
        for (line, sum) in &model {
            join(&mut expected, line.clone(), sum.clone());
        }
        let conn = store.into_connection();
        assert_eq!(stored(&conn), expected, "rodada {turn}");
        store = file.with(conn);
        expected.retain(|line, _| !is_deck(line));
        owned = expected;
        let entered = summary.decks.iter().map(|deck| deck.copies).sum::<u64>();
        assert_eq!(
            entered + summary.collection_copies,
            model.values().map(|sum| sum.copies).sum::<u64>(),
            "rodada {turn}"
        );
    }
}
