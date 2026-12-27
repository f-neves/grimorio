//! A entrada da conta do site antigo, com contas inventadas, nos dois lados.
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "teste"
)]

#[expect(dead_code, reason = "nem todo arquivo de teste usa tudo")]
mod common;

use std::collections::BTreeMap;

use common::{File, arm, battery, card, dump, printing, say};
use grimorio_core::account::{
    AccountAnswer, AccountContent, AccountPart, AccountQuestion, RowChanges,
};
use grimorio_core::collection::{NewCollectionCard, Place};
use grimorio_core::csv::{CardCondition, CardFinish};
use grimorio_core::decks::DeckChange;
use grimorio_core::import::{
    ImportChoice, ImportDone, ImportTable, RawCard, RawDeck, RawImport, RawLine, RawLocation,
    RawOwned, RawShared, RawTag, Sample,
};
use grimorio_core::storage::StoreError;
use grimorio_core::tags::{TagChange, TagKey};
use grimorio_store::Store;
use rusqlite::Connection;

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_dedicated_worker);

battery! {
    every_row_says_where_it_came_from
    a_zeroed_id_is_not_a_card
    again_without_changes_changes_nothing
    only_new_decks_enter_later
    changes_there_are_only_told
    tags_renamed_here_are_the_same
    a_key_the_account_does_not_name
    a_key_the_account_named_before
    two_tags_of_the_account_with_one_key
    what_changed_here_stays
    decks_and_collection_have_their_own_first_time
    what_was_here_makes_it_ask
    another_account_is_a_first_time
    cards_in_another_place_are_here_too
    reading_first_writes_nothing
    an_empty_account_and_an_emptied_table
    an_old_yes_is_refused
    a_table_that_does_not_close_is_refused
    a_failure_writes_nothing
    random_accounts_add_up
    downloading_again_never_doubles
    locations_alone_are_not_the_collection
    a_place_keeps_the_name_it_has_here
    places_are_followed_by_their_id
    a_new_place_joins_its_namesake
    decks_without_cards_wait_for_them
    each_deck_waits_for_its_own_cards
    what_is_kept_has_the_names_of_the_account
    a_deck_that_is_not_here_counts_as_deleted
    nothing_of_the_user_shows_in_debug
    denied_tables_and_failures_lose_nothing
    #[ignore = "medida: roda à parte"]
    the_size_of_what_is_kept
}

const BOLT: &str = "b0170000-0000-4000-8000-000000000001";
const OPT: &str = "09700000-0000-4000-8000-000000000002";
const ALL: ImportChoice = ImportChoice::Everything;

#[expect(clippy::unnecessary_wraps, reason = "toda coluna pode faltar")]
fn text(text: &str) -> Option<String> {
    Some(text.to_owned())
}

fn deck(id: i64, name: &str) -> RawDeck {
    RawDeck {
        id: Some(id),
        name: text(name),
        order: Some(id),
        created_at: Some(1_600_000_000_000),
        is_virtual: Some(0),
        ..RawDeck::default()
    }
}

fn line(name: &str, printing: &str, quantity: i64) -> RawLine {
    RawLine {
        name: text(name),
        quantity: Some(quantity),
        printing: text(printing),
        added_at: Some(1_600_000_000_000),
        ..RawLine::default()
    }
}

fn in_deck(id: i64, deck: i64, line: RawLine) -> RawCard {
    RawCard {
        id: Some(id),
        deck: Some(deck),
        line,
        zone: text("main"),
        sideboard: None,
    }
}

fn owned(id: i64, location: Option<i64>, line: RawLine) -> RawOwned {
    RawOwned {
        id: Some(id),
        line,
        finish: text("nonfoil"),
        condition: text("NM"),
        edition: text("defined"),
        location,
        ..RawOwned::default()
    }
}

fn tag(id: i64, key: &str) -> RawTag {
    RawTag {
        id: Some(id),
        key: text(key),
        label: Some(format!("Nome {key}")),
        color: text("#111111"),
    }
}

fn tagged(line: RawLine, key: &str) -> RawLine {
    RawLine {
        tags: Some(format!("[\"{key}\"]")),
        tags_from: text("manual"),
        ..line
    }
}

/// Dois decks, três linhas da coleção em que duas são a mesma, dois locais que se juntam, uma
/// etiqueta, uma carta usada em vários decks e uma linha que não serve em cada parte.
fn account() -> RawImport {
    RawImport {
        decks: vec![deck(1, "Burn"), deck(2, "Azul")],
        cards: vec![
            in_deck(10, 1, line("Lightning Bolt", BOLT, 4)),
            in_deck(11, 2, tagged(line("Opt", OPT, 2), "u:compra")),
            in_deck(12, 2, line("Opt", OPT, 0)),
        ],
        collection: vec![
            owned(20, Some(5), line("Lightning Bolt", BOLT, 3)),
            owned(21, Some(6), line("Lightning Bolt", BOLT, 2)),
            owned(22, None, line("Opt", OPT, 1)),
            owned(23, None, line("", OPT, 1)),
        ],
        locations: vec![place(5, "Caixa"), place(6, "caixa")],
        tags: vec![tag(30, "u:compra"), tag(31, "u:outra")],
        shared: vec![RawShared {
            key: text("opt"),
            quantity: Some(2),
        }],
        ..RawImport::default()
    }
}

fn place(id: i64, name: &str) -> RawLocation {
    RawLocation {
        id: Some(id),
        name: text(name),
        ..RawLocation::default()
    }
}

fn upload(store: &mut Store, user: &str, rows: &RawImport) -> Result<(), StoreError> {
    let count = rows.decks.len()
        + rows.cards.len()
        + rows.collection.len()
        + rows.locations.len()
        + rows.tags.len()
        + rows.shared.len();
    store.begin_account(user.to_owned(), count.try_into().unwrap())?;
    let rows = rows.clone();
    // Os filhos antes dos pais: a ordem das partes não importa.
    for part in rows.cards.chunks(2) {
        store.append_account(AccountPart::Cards(part.to_vec()))?;
    }
    store.append_account(AccountPart::Decks(rows.decks))?;
    store.append_account(AccountPart::Collection(rows.collection))?;
    store.append_account(AccountPart::Locations(rows.locations))?;
    store.append_account(AccountPart::Tags(rows.tags))?;
    store.append_account(AccountPart::Shared(rows.shared))
}

/// O que `finish` responde sem confirmação. As linhas ficam à espera.
fn answer(store: &mut Store, rows: &RawImport, choice: ImportChoice) -> AccountAnswer {
    upload(store, "ana", rows).unwrap();
    store.finish_account(choice, None).unwrap()
}

fn enters(store: &mut Store, rows: &RawImport, choice: ImportChoice) -> ImportDone {
    match answer(store, rows, choice) {
        AccountAnswer::Done(done) => done,
        other => panic!("não entrou: {other:?}"),
    }
}

fn asks(store: &mut Store, rows: &RawImport, choice: ImportChoice) -> AccountQuestion {
    match answer(store, rows, choice) {
        AccountAnswer::Ask(question) => question,
        other => panic!("não perguntou: {other:?}"),
    }
}

fn confirm(store: &mut Store, question: &AccountQuestion, choice: ImportChoice) -> ImportDone {
    let yes = question.confirmation.as_ref().unwrap();
    match store.finish_account(choice, Some(yes)).unwrap() {
        AccountAnswer::Done(done) => done,
        other => panic!("perguntou de novo: {other:?}"),
    }
}

/// Uma linha de texto por carta de deck.
fn deck_lines(store: &Store) -> Vec<String> {
    let mut lines = Vec::new();
    for deck in store.list_decks().unwrap() {
        for card in store.read_deck(&deck.id).unwrap().cards {
            lines.push(format!("{}: {} {}", deck.name, card.quantity, card.name));
        }
    }
    lines
}

fn copies(store: &Store) -> u64 {
    let cards = store.collection_cards(&Place::Everywhere).unwrap();
    cards.iter().map(|card| u64::from(card.quantity)).sum()
}

/// O banco, pelo mesmo arquivo.
fn content(file: &File) -> String {
    dump(&file.connect())
}

fn sample(names: &[&str]) -> Sample<String> {
    let mut sample = Sample::default();
    for name in names {
        sample.push((*name).to_owned());
    }
    sample
}

fn every_row_says_where_it_came_from(file: &File) {
    let mut store = file.store();
    let done = enters(&mut store, &account(), ALL);
    assert_eq!(
        deck_lines(&store),
        ["Burn: 4 Lightning Bolt", "Azul: 2 Opt"]
    );
    assert_eq!(copies(&store), 6);
    assert_eq!((done.summary.new_locations, done.summary.new_tags), (1, 2));
    assert_eq!(
        (done.summary.shared, done.summary.left_out.first.len()),
        (1, 2)
    );
    assert_eq!(store.last_account("ana").unwrap(), Some(done.done_at));
    assert_eq!(store.last_account("an").unwrap(), None);

    // Cada linha da conta, a tabela daqui e o que está nela.
    let conn = store.into_connection();
    let mut select = conn
        .prepare(
            "SELECT kind || ' ' || remote_id || ': ' || COALESCE(
               (SELECT name FROM decks WHERE id = local_id AND kind = 'decks'),
               (SELECT name || ' ' || quantity FROM deck_cards
                WHERE id = local_id AND kind = 'deck_cards'),
               (SELECT name || ' ' || quantity FROM collection
                WHERE id = local_id AND kind = 'collection'),
               (SELECT name FROM locations WHERE id = local_id AND kind = 'locations'),
               (SELECT tag_key FROM custom_tags WHERE id = local_id AND kind = 'custom_tags'),
               (SELECT name FROM shared_cards WHERE id = local_id AND kind = 'multi_deck'),
               iif(local_id IS NULL, 'não entrou', 'perdida'))
             FROM account_rows WHERE account = 'ana' ORDER BY kind, remote_id",
        )
        .unwrap();
    let rows = select.query_map([], |row| row.get(0)).unwrap();
    let rows: Vec<String> = rows.collect::<Result<_, _>>().unwrap();
    assert_eq!(
        rows,
        [
            "collection 20: Lightning Bolt 5",
            "collection 21: Lightning Bolt 5",
            "collection 22: Opt 1",
            "collection 23: não entrou",
            "custom_tags 30: u:compra",
            "custom_tags 31: u:outra",
            "deck_cards 10: Lightning Bolt 4",
            "deck_cards 11: Opt 2",
            "deck_cards 12: não entrou",
            "decks 1: Burn",
            "decks 2: Azul",
            "locations 5: Caixa",
            "locations 6: Caixa",
            "multi_deck opt: Opt",
        ]
    );
    // Nada disto parece já ter subido para a conta nova.
    for table in [
        "decks",
        "deck_cards",
        "collection",
        "locations",
        "custom_tags",
    ] {
        let sql = format!("SELECT count(*) FROM {table} WHERE rev IS NOT NULL OR base IS NOT NULL");
        let marked: u32 = conn.query_row(&sql, [], |row| row.get(0)).unwrap();
        assert_eq!(marked, 0, "{table}");
    }
}

/// Duas cartas com o id zerado não viram uma, venham de onde vierem.
fn a_zeroed_id_is_not_a_card(file: &File) {
    let zeroed = "00000000-0000-0000-0000-000000000000";
    let rows = RawImport {
        collection: vec![
            owned(1, None, line("Um", zeroed, 2)),
            owned(2, None, line("Dois", zeroed, 3)),
        ],
        ..RawImport::default()
    };
    let mut store = file.store();
    enters(&mut store, &rows, ALL);
    let cards = store.collection_cards(&Place::Everywhere).unwrap();
    let cards = cards.iter();
    let mut cards: Vec<_> = cards.map(|card| (&*card.name, card.quantity)).collect();
    cards.sort_unstable();
    assert_eq!(cards, [("Dois", 3), ("Um", 2)]);
}

fn again_without_changes_changes_nothing(file: &File) {
    let mut store = file.store();
    enters(&mut store, &account(), ALL);
    let before = content(file);
    let mut again = account();
    // O que o site antigo muda sozinho, ou ao arrastar um deck, não é mudança.
    again.decks[0].order = Some(9);
    again.cards[0].line.english = text("Lightning Bolt");
    again.cards[0].line.set_code = text("lea");
    again.cards[0].line.tags = text("[\"auto\"]");
    let question = asks(&mut store, &again, ALL);
    assert_eq!(
        question.changes,
        grimorio_core::account::AccountChanges::default()
    );
    assert_eq!((question.first, question.confirmation), (None, None));
    assert!(question.new_decks.is_empty() && question.last_at.is_some());
    assert_eq!(content(file), before);
}

fn only_new_decks_enter_later(file: &File) {
    let mut store = file.store();
    enters(&mut store, &account(), ALL);
    store.create_deck("Novo", None).unwrap();
    let kept = |file: &File| {
        let conn = file.connect();
        let sql = "SELECT count(*) || ' ' || total(quantity) FROM collection";
        conn.query_row(sql, [], |row| row.get::<_, String>(0))
            .unwrap()
    };
    let before = kept(file);

    let mut later = account();
    later.decks.push(deck(3, "Novo"));
    later
        .cards
        .push(in_deck(13, 3, tagged(line("Opt", OPT, 1), "u:nova")));
    later.cards.push(in_deck(14, 3, line("Opt", OPT, -1)));
    // No deck que já veio, e na coleção: não entram.
    later.cards.push(in_deck(15, 1, line("Opt", OPT, 7)));
    later.collection.push(owned(24, None, line("Opt", OPT, 9)));
    // Só a etiqueta que o deck novo usa.
    later.tags.extend([tag(32, "u:nova"), tag(33, "u:solta")]);
    let question = asks(&mut store, &later, ALL);
    assert_eq!(question.new_decks, sample(&["Novo"]));
    assert_eq!((question.new.decks, question.new.collection_lines), (1, 0));
    assert_eq!(question.is_here.decks, 1);
    let done = confirm(&mut store, &question, ALL);
    // O nome já existe aqui, e o resumo diz.
    assert_eq!(done.summary.decks[0].name, "Novo (2)");
    assert_eq!(done.summary.decks[0].renamed_from.as_deref(), Some("Novo"));
    assert_eq!(
        (done.summary.new_tags, done.summary.left_out.first.len()),
        (1, 1)
    );
    assert_eq!(
        deck_lines(&store),
        ["Burn: 4 Lightning Bolt", "Azul: 2 Opt", "Novo (2): 1 Opt"]
    );
    assert_eq!(kept(file), before);

    // De novo: o deck já veio, e o que não entrou continua sendo dito.
    let question = asks(&mut store, &later, ALL);
    assert_eq!(question.confirmation, None);
    let one = RowChanges {
        new: 1,
        ..RowChanges::default()
    };
    assert_eq!(
        (question.changes.cards, question.changes.collection),
        (one, one)
    );
    assert_eq!(question.changes.others, one);
    assert_eq!(question.changes.changed_decks, sample(&["Burn"]));
}

/// A etiqueta que veio da conta e mudou de nome aqui continua sendo a dela. A que a conta tem com
/// o nome de uma fixa é a fixa.
fn tags_renamed_here_are_the_same(file: &File) {
    let mut store = file.store();
    enters(&mut store, &account(), ALL);
    let label = TagChange::Label("Final".to_owned());
    let old = TagKey("u:outra".to_owned());
    store.update_tag(&old, &label).unwrap();

    let mut later = account();
    later.decks.push(deck(3, "Novo"));
    let mut opt = tagged(line("Opt", OPT, 1), "u:outra");
    opt.tags = text(r#"["u:outra","u:remocao"]"#);
    later.cards.push(in_deck(13, 3, opt));
    later.tags.push(RawTag {
        label: text("Remoção"),
        ..tag(34, "u:remocao")
    });
    let question = asks(&mut store, &later, ALL);
    let done = confirm(&mut store, &question, ALL);
    assert_eq!(done.summary.new_tags, 0);
    let deck = store.read_deck(&done.summary.decks[0].deck).unwrap();
    assert_eq!(deck.cards[0].tags, [old, TagKey("removal".to_owned())]);
    let tags = store.list_tags().unwrap();
    assert!(tags.iter().all(|tag| tag.label != "Nome u:outra"));
}

/// A etiqueta veio com nome, mudou de nome aqui, e da outra vez a tabela da conta não veio.
fn a_key_the_account_named_before(file: &File) {
    let mut store = file.store();
    enters(&mut store, &account(), ALL);
    let label = TagChange::Label("Final".to_owned());
    let old = TagKey("u:outra".to_owned());
    store.update_tag(&old, &label).unwrap();
    let mut later = account();
    later.tags.clear();
    later.decks.push(deck(3, "Novo"));
    let opt = tagged(line("Opt", OPT, 1), "u:outra");
    later.cards.push(in_deck(13, 3, opt));
    let question = asks(&mut store, &later, ALL);
    let done = confirm(&mut store, &question, ALL);
    assert_eq!((done.summary.new_tags, done.summary.loose_tags), (0, 0));
    let deck = store.read_deck(&done.summary.decks[0].deck).unwrap();
    assert_eq!(deck.cards[0].tags, [old]);
}

/// Duas etiquetas da conta com a mesma chave: a que está só nas linhas é a mais nova, pelo número
/// do id, e não pelo texto dele.
fn two_tags_of_the_account_with_one_key(file: &File) {
    let mut store = file.store();
    enters(&mut store, &account(), ALL);
    let newest = store.create_tag("Nova", None).unwrap().tag.key;
    let conn = store.into_connection();
    conn.execute(
        "INSERT INTO account_rows (account, kind, remote_id, local_id, value)
         SELECT r.account, r.kind, '200', t.id, r.value FROM account_rows r, custom_tags t
         WHERE r.kind = 'custom_tags' AND r.remote_id = '31' AND t.tag_key = ?1",
        [&newest.0],
    )
    .unwrap();
    drop(conn);
    let mut store = file.store();
    let mut later = account();
    later.tags.clear();
    later.decks.push(deck(3, "Novo"));
    let opt = tagged(line("Opt", OPT, 1), "u:outra");
    later.cards.push(in_deck(13, 3, opt));
    let question = asks(&mut store, &later, ALL);
    let done = confirm(&mut store, &question, ALL);
    let deck = store.read_deck(&done.summary.decks[0].deck).unwrap();
    assert_eq!(deck.cards[0].tags, [newest]);
}

/// A tabela de etiquetas da conta veio vazia, e a chave da linha é aqui de outro nome.
fn a_key_the_account_does_not_name(file: &File) {
    let mut store = file.store();
    let combo = store.create_tag("Combo", None).unwrap().tag.key;
    let label = TagChange::Label("Final".to_owned());
    store.update_tag(&combo, &label).unwrap();
    let mut rows = account();
    rows.tags.clear();
    rows.cards = vec![in_deck(11, 2, tagged(line("Opt", OPT, 2), "u:combo"))];
    rows.collection = vec![
        owned(20, None, tagged(line("Lightning Bolt", BOLT, 3), "u:combo")),
        owned(21, None, tagged(line("Opt", OPT, 1), "u:remocao")),
    ];
    let done = match answer(&mut store, &rows, ALL) {
        AccountAnswer::Done(done) => done,
        AccountAnswer::Ask(question) => confirm(&mut store, &question, ALL),
        AccountAnswer::Empty => panic!("a conta veio vazia"),
    };
    assert_eq!((done.summary.new_tags, done.summary.loose_tags), (0, 1));
    let cards = store.collection_cards(&Place::Everywhere).unwrap();
    let tags: Vec<_> = cards.iter().map(|card| &*card.tags[0].0).collect();
    assert_eq!(tags, ["u:combo 2", "removal"]);
    let azul = done.summary.decks.iter().find(|deck| deck.lines > 0);
    let deck = store.read_deck(&azul.unwrap().deck).unwrap();
    assert_eq!(deck.cards[0].tags, [TagKey("u:combo 2".to_owned())]);
}

fn changes_there_are_only_told(file: &File) {
    let mut store = file.store();
    enters(&mut store, &account(), ALL);
    let before = content(file);
    let mut later = account();
    later.decks[0].name = text("Queima");
    later.cards[1].line.quantity = Some(3);
    later.cards.remove(2);
    later.collection[0].line.quantity = Some(30);
    later.collection.remove(2);
    later.locations[0].name = text("Gaveta");
    later.tags.remove(1);
    later.shared[0].quantity = Some(5);
    // Duas vezes: o que não entrou não some do relato.
    for _ in 0..2 {
        let changes = asks(&mut store, &later, ALL).changes;
        assert_eq!(changes.changed_decks, sample(&["Queima", "Azul"]));
        let both = RowChanges {
            changed: 1,
            gone: 1,
            ..RowChanges::default()
        };
        assert_eq!((changes.cards, changes.collection), (both, both));
        assert_eq!(changes.collection_names, sample(&["Lightning Bolt", "Opt"]));
        assert_eq!(changes.others, RowChanges { changed: 2, ..both });
        assert!(changes.emptied.is_empty() && changes.gone_decks.is_empty());
        assert_eq!(content(file), before);
    }
    // Um deck apagado lá: as cartas dele não contam uma a uma.
    let mut later = account();
    later.decks.remove(1);
    later.cards.retain(|card| card.deck != Some(2));
    let changes = asks(&mut store, &later, ImportChoice::Decks).changes;
    assert_eq!(changes.gone_decks, sample(&["Azul"]));
    assert_eq!(changes.cards, RowChanges::default());
    assert_eq!(content(file), before);
}

fn what_changed_here_stays(file: &File) {
    let mut store = file.store();
    enters(&mut store, &account(), ALL);
    let decks = store.list_decks().unwrap();
    store.delete_deck(&decks[0].id).unwrap();
    let opt = store.read_deck(&decks[1].id).unwrap().cards[0].id.clone();
    store.set_card_quantity(&opt, 9).unwrap();
    let mut later = account();
    later.decks.push(deck(3, "Outro"));
    later.cards.push(in_deck(13, 3, line("Opt", OPT, 1)));
    // Nem o que mudou lá num deck apagado aqui importa.
    later.cards[0].line.quantity = Some(1);
    let question = asks(&mut store, &later, ALL);
    assert_eq!(question.changes.deleted_here, sample(&["Burn"]));
    assert_eq!(question.changes.cards, RowChanges::default());
    assert!(question.changes.changed_decks.is_empty());
    confirm(&mut store, &question, ALL);
    assert_eq!(deck_lines(&store), ["Azul: 9 Opt", "Outro: 1 Opt"]);
}

fn decks_and_collection_have_their_own_first_time(file: &File) {
    let mut store = file.store();
    enters(&mut store, &account(), ImportChoice::Decks);
    assert_eq!(copies(&store), 0);
    // A coleção daqui está vazia, mas os decks já vieram: escolher tudo pergunta.
    let question = asks(&mut store, &account(), ALL);
    assert_eq!(question.first, Some(ImportChoice::Collection));
    assert_eq!((question.new.decks, question.new.collection_copies), (0, 6));
    // Só ela entra direto.
    enters(&mut store, &account(), ImportChoice::Collection);
    assert_eq!((copies(&store), store.list_decks().unwrap().len()), (6, 2));
    let question = asks(&mut store, &account(), ImportChoice::Collection);
    assert_eq!((question.first, question.confirmation), (None, None));

    // Conta sem a parte pedida, que também nunca veio.
    let mut clean = file.with(Connection::open_in_memory().unwrap());
    let only_decks = RawImport {
        decks: account().decks,
        ..RawImport::default()
    };
    upload(&mut clean, "ana", &only_decks).unwrap();
    let error = clean.finish_account(ImportChoice::Collection, None);
    assert!(
        error
            .unwrap_err()
            .to_string()
            .contains("não trouxe coleção")
    );
    // As linhas esperam outra escolha.
    let answer = clean.finish_account(ImportChoice::Decks, None).unwrap();
    assert!(matches!(answer, AccountAnswer::Ask(question) if question.is_without_cards));
}

fn what_was_here_makes_it_ask(file: &File) {
    let mut store = file.store();
    let mine = NewCollectionCard {
        name: "Shock".to_owned(),
        location: None,
        quantity: 5,
        finish: CardFinish::Nonfoil,
        condition: CardCondition::NearMint,
        proxy: false,
        for_trade: false,
        printing: None,
    };
    store.add_to_collection(&mine).unwrap();
    let burn = store.create_deck("Burn", None).unwrap().id;
    store
        .add_card(&burn, &card(printing("Shock", "a")))
        .unwrap();
    let before = content(file);
    let question = asks(&mut store, &account(), ALL);
    assert_eq!((question.first, question.last_at), (Some(ALL), None));
    assert_eq!((question.new.decks, question.is_here.decks), (2, 1));
    assert_eq!(content(file), before);
    confirm(&mut store, &question, ALL);
    assert_eq!(copies(&store), 11);
    assert_eq!(deck_lines(&store)[0], "Burn: 1 Shock");
}

fn another_account_is_a_first_time(file: &File) {
    let mut store = file.store();
    enters(&mut store, &account(), ALL);
    upload(&mut store, "bia", &account()).unwrap();
    let AccountAnswer::Ask(question) = store.finish_account(ALL, None).unwrap() else {
        panic!("entrou por cima da outra conta");
    };
    assert_eq!((question.first, question.last_at), (Some(ALL), None));
    assert_eq!(question.is_here.collection_copies, 6);
    confirm(&mut store, &question, ALL);
    assert_eq!(copies(&store), 12);
    // A primeira continua sendo a que veio.
    assert_eq!(asks(&mut store, &account(), ALL).confirmation, None);
}

/// Ler antes diz o que a conta trouxe e não muda nada. A tabela vazia não vira zero.
/// Mudar as cartas de lugar aqui não faz delas outras.
fn cards_in_another_place_are_here_too(file: &File) {
    let mut store = file.store();
    enters(&mut store, &account(), ALL);
    let count = |store: &mut Store| {
        upload(store, "bia", &account()).unwrap();
        let answer = store.finish_account(ALL, None).unwrap();
        let AccountAnswer::Ask(question) = answer else {
            panic!("entrou por cima da outra conta");
        };
        let is_here = question.is_here;
        (is_here.collection_lines, is_here.collection_copies)
    };
    assert_eq!(count(&mut store), (3, 6));
    let cards = store.collection_cards(&Place::Everywhere).unwrap();
    let ids: Vec<_> = cards.into_iter().map(|card| card.id).collect();
    let case = store.shelves().unwrap().locations[0].id.clone();
    let binder = store.create_location("Fichário").unwrap().id;
    store.move_collection(&ids, Some(&binder)).unwrap();
    assert_eq!(count(&mut store), (3, 6), "em outro local");
    store.set_for_trade(&ids, true).unwrap();
    assert_eq!(count(&mut store), (3, 6), "para troca");
    store.delete_location(&case).unwrap();
    assert_eq!(count(&mut store), (3, 6), "sem o local");
    // Proxy é outra carta.
    store.set_collection_proxy(&ids, true).unwrap();
    assert_eq!(count(&mut store), (0, 0));
}

fn reading_first_writes_nothing(file: &File) {
    let mut store = file.store();
    assert!(store.read_account().is_err());
    let expected = AccountContent {
        decks: Some(2),
        deck_copies: Some(6),
        collection_lines: Some(3),
        collection_copies: Some(6),
    };
    // Com o banco vazio e, depois, com o que entrou.
    for is_first in [true, false] {
        let before = content(file);
        upload(&mut store, "ana", &account()).unwrap();
        assert_eq!(store.read_account().unwrap(), expected);
        assert_eq!(store.read_account().unwrap(), expected);
        assert_eq!(content(file), before);
        match store.finish_account(ALL, None).unwrap() {
            AccountAnswer::Done(done) => {
                assert!(is_first);
                let totals = done.summary.totals();
                assert_eq!(
                    (Some(totals.decks), Some(totals.deck_copies)),
                    (expected.decks, expected.deck_copies)
                );
                assert_eq!(Some(totals.collection_lines), expected.collection_lines);
                assert_eq!(Some(totals.collection_copies), expected.collection_copies);
                assert!(store.read_account().is_err());
            }
            AccountAnswer::Ask(_) => {
                assert!(!is_first);
                assert_eq!(store.read_account().unwrap(), expected);
            }
            AccountAnswer::Empty => panic!("a conta tinha linhas"),
        }
    }
    store.cancel_account();
    assert!(store.read_account().is_err());

    let mut denied = account();
    denied.cards.clear();
    denied.collection.clear();
    upload(&mut store, "ana", &denied).unwrap();
    let only_decks = AccountContent {
        decks: Some(2),
        ..AccountContent::default()
    };
    assert_eq!(store.read_account().unwrap(), only_decks);
    denied.cards = vec![in_deck(10, 9, line("Opt", OPT, 4))];
    upload(&mut store, "ana", &denied).unwrap();
    assert_eq!(store.read_account().unwrap(), only_decks);
    let mut denied = account();
    denied.decks.clear();
    upload(&mut store, "ana", &denied).unwrap();
    let without_decks = AccountContent {
        decks: None,
        deck_copies: None,
        ..expected
    };
    assert_eq!(store.read_account().unwrap(), without_decks);
    upload(&mut store, "ana", &RawImport::default()).unwrap();
    assert_eq!(store.read_account().unwrap(), AccountContent::default());
    let answer = store.finish_account(ALL, None).unwrap();
    assert_eq!(answer, AccountAnswer::Empty);

    store.begin_account("ana".to_owned(), 2).unwrap();
    let cut = StoreError::Invalid("a conta chegou cortada".into());
    assert_eq!(store.read_account(), Err(cut));
    assert!(store.read_account().is_err());
}

fn an_empty_account_and_an_emptied_table(file: &File) {
    let mut store = file.store();
    let empty = RawImport::default();
    assert_eq!(answer(&mut store, &empty, ALL), AccountAnswer::Empty);
    assert_eq!(store.last_account("ana").unwrap(), None);
    enters(&mut store, &account(), ALL);
    let before = content(file);
    assert_eq!(answer(&mut store, &empty, ALL), AccountAnswer::Empty);
    let mut later = account();
    later.cards.clear();
    later.collection.clear();
    let changes = asks(&mut store, &later, ALL).changes;
    assert_eq!(
        changes.emptied,
        [ImportTable::Cards, ImportTable::Collection]
    );
    assert_eq!((changes.cards.gone, changes.collection.gone), (0, 0));
    assert_eq!(content(file), before);
}

fn an_old_yes_is_refused(file: &File) {
    let mut store = file.store();
    enters(&mut store, &account(), ALL);
    let mut later = account();
    later.decks.push(deck(3, "Três"));
    let old = asks(&mut store, &later, ALL);
    // Outro deck apareceu na conta depois da pergunta.
    later.decks.push(deck(4, "Quatro"));
    upload(&mut store, "ana", &later).unwrap();
    let yes = old.confirmation.as_ref();
    let AccountAnswer::Ask(new) = store.finish_account(ALL, yes).unwrap() else {
        panic!("entrou um deck que o usuário não viu");
    };
    assert_eq!(new.new_decks, sample(&["Três", "Quatro"]));
    // O banco mudou depois da pergunta.
    store.create_deck("Meu", None).unwrap();
    let yes = new.confirmation.as_ref();
    let AccountAnswer::Ask(new) = store.finish_account(ALL, yes).unwrap() else {
        panic!("entrou com o banco diferente do da pergunta");
    };
    // Uma carta mudou, com os mesmos totais.
    let line = store.collection_cards(&Place::Everywhere).unwrap()[0]
        .id
        .clone();
    store.set_for_trade(&[line], true).unwrap();
    let yes = new.confirmation.as_ref();
    let AccountAnswer::Ask(new) = store.finish_account(ALL, yes).unwrap() else {
        panic!("entrou com a coleção diferente da pergunta");
    };
    // Um deck com outro nome, e a mesma quantidade de decks.
    let id = store.list_decks().unwrap()[0].id.clone();
    let name = DeckChange::Name("Outro nome".to_owned());
    store.update_deck(&id, &name).unwrap();
    let yes = new.confirmation.as_ref();
    let AccountAnswer::Ask(new) = store.finish_account(ALL, yes).unwrap() else {
        panic!("entrou com os decks diferentes dos da pergunta");
    };
    confirm(&mut store, &new, ALL);
    assert_eq!(store.list_decks().unwrap().len(), 5);
    assert_eq!(
        store.finish_account(ALL, None),
        Err(StoreError::ArrivalLost)
    );
}

fn a_table_that_does_not_close_is_refused(file: &File) {
    let mut store = file.store();
    let before = content(file);
    let decks = |ids: &[i64]| AccountPart::Decks(ids.iter().map(|id| deck(*id, "D")).collect());
    let mut refusal = |rows: u32, parts: Vec<AccountPart>| {
        store.begin_account("ana".to_owned(), rows).unwrap();
        for part in parts {
            if let Err(error) = store.append_account(part) {
                return error.to_string();
            }
        }
        store.finish_account(ALL, None).unwrap_err().to_string()
    };
    assert!(refusal(2, vec![decks(&[1])]).contains("cortada"));
    assert!(refusal(1, vec![decks(&[1, 2])]).contains("mais linhas"));
    assert!(refusal(2, vec![decks(&[1]), decks(&[1])]).contains("repetida"));
    let nameless = AccountPart::Decks(vec![RawDeck::default()]);
    assert!(refusal(1, vec![nameless]).contains("sem identificação"));
    let with = |name: String, notes: String| {
        AccountPart::Decks(vec![RawDeck {
            name: Some(name),
            notes: Some(notes),
            ..deck(1, "")
        }])
    };
    let long = refusal(1, vec![with("é".repeat(10_001), String::new())]);
    assert!(long.contains("10 mil letras"));
    let long = refusal(1, vec![with("D".to_owned(), "a".repeat(1_000_001))]);
    assert!(long.contains("1 MB"));
    let many: Vec<i64> = (0..5_001).collect();
    assert!(refusal(5_001, vec![decks(&many)]).contains("5 mil decks"));
    assert!(store.begin_account("ana".to_owned(), 500_001).is_err());
    assert!(store.begin_account(String::new(), 1).is_err());
    assert_eq!(content(file), before);
    // Os limites, no limite.
    store.begin_account("ana".to_owned(), 1).unwrap();
    let most = with("é".repeat(10_000), "a".repeat(1_000_000));
    store.append_account(most).unwrap();
    let answer = store.finish_account(ALL, None).unwrap();
    assert!(matches!(answer, AccountAnswer::Ask(_)));
}

fn a_failure_writes_nothing(file: &File) {
    let conn = file.connect();
    let mut store = file.with(conn);
    let mut failures = 0;
    for at in 1.. {
        let conn = store.into_connection();
        let before = dump(&conn);
        arm(&conn, at);
        store = file.with(conn);
        upload(&mut store, "ana", &account()).unwrap();
        let Err(error) = store.finish_account(ALL, None) else {
            break;
        };
        assert!(error.to_string().contains("falha provocada"), "{error}");
        let conn = store.into_connection();
        assert_eq!(dump(&conn), before, "na gravação {at}");
        store = file.with(conn);
        failures += 1;
    }
    // Uma por linha da conta, mais as do conteúdo.
    assert!(failures > 25, "{failures}");
}

/// Um sorteio que se repete.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: i64) -> i64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        i64::try_from(self.0 >> 33).unwrap() % sides
    }
}

fn random(dice: &mut Dice, decks: i64, cards: i64, lines: i64) -> RawImport {
    let id = |card: i64| format!("{card:08x}-0000-4000-8000-000000000000");
    let some = |dice: &mut Dice| {
        let card = dice.roll(lines);
        line(&format!("Carta {card}"), &id(card), 1 + dice.roll(4))
    };
    RawImport {
        decks: (0..decks)
            .map(|id| deck(id, &format!("Deck {id}")))
            .collect(),
        cards: (0..cards)
            .map(|id| in_deck(id, dice.roll(decks), some(dice)))
            .collect(),
        collection: (0..lines)
            .map(|id| owned(id, Some(dice.roll(3)), some(dice)))
            .collect(),
        locations: (0..3).map(|id| place(id, &format!("Local {id}"))).collect(),
        ..RawImport::default()
    }
}

fn random_accounts_add_up(file: &File) {
    for seed in 1..=20 {
        let dice = &mut Dice(seed);
        let mut store = file.with(Connection::open_in_memory().unwrap());
        let (decks, cards, lines) = (1 + dice.roll(6), 1 + dice.roll(60), 1 + dice.roll(60));
        let mut rows = random(dice, decks, cards, lines);
        enters(&mut store, &rows, ALL);
        // Mais um deck, e mudanças que não entram.
        rows.decks.push(deck(100, "Mais um"));
        rows.cards.push(in_deck(1000, 100, line("Opt", OPT, 3)));
        let mut expected = BTreeMap::<String, i64>::new();
        for card in &rows.cards {
            let deck = rows.decks.iter().find(|deck| deck.id == card.deck);
            let name = deck.and_then(|deck| deck.name.clone()).unwrap();
            *expected.entry(name).or_default() += card.line.quantity.unwrap();
        }
        let total: i64 = rows.collection.iter().filter_map(|o| o.line.quantity).sum();
        for owned in &mut rows.collection {
            owned.line.quantity = Some(4_000);
        }
        let question = asks(&mut store, &rows, ALL);
        confirm(&mut store, &question, ALL);

        assert_eq!(
            copies(&store),
            u64::try_from(total).unwrap(),
            "sorteio {seed}"
        );
        let mut found = BTreeMap::<String, i64>::new();
        for deck in store.list_decks().unwrap() {
            let cards = store.read_deck(&deck.id).unwrap().cards;
            let sum = cards.iter().map(|card| i64::from(card.quantity)).sum();
            if sum > 0 {
                found.insert(deck.name, sum);
            }
        }
        assert_eq!(found, expected, "sorteio {seed}");
    }
}

/// Baixar de novo, em qualquer ordem e com qualquer escolha, não grava nada depois que a conta
/// entrou: nem linha repetida, nem de volta o que o usuário mudou ou apagou aqui.
fn downloading_again_never_doubles(file: &File) {
    fn shuffle<T>(dice: &mut Dice, rows: &mut [T]) {
        for at in (1..rows.len()).rev() {
            let other = dice.roll(i64::try_from(at + 1).unwrap());
            rows.swap(at, usize::try_from(other).unwrap());
        }
    }
    const CHOICES: [ImportChoice; 3] = [ALL, ImportChoice::Decks, ImportChoice::Collection];
    for seed in 1..=20 {
        let dice = &mut Dice(seed);
        let mut store = file.with(Connection::open_in_memory().unwrap());
        let (cards, lines) = (1 + dice.roll(60), 1 + dice.roll(60));
        let mut rows = random(dice, 4, cards, lines);
        // Metade das vezes, uma parte de cada vez.
        if dice.roll(2) == 0 {
            enters(&mut store, &rows, ImportChoice::Decks);
            enters(&mut store, &rows, ImportChoice::Collection);
        } else {
            enters(&mut store, &rows, ALL);
        }
        rows.decks.push(deck(100, "Mais um"));
        rows.cards.push(in_deck(1000, 100, line("Opt", OPT, 3)));
        let question = asks(&mut store, &rows, ALL);
        confirm(&mut store, &question, ALL);

        // O usuário mexe no que veio.
        let decks = store.list_decks().unwrap();
        assert_eq!(decks.len(), 5, "sorteio {seed}");
        store.delete_deck(&decks[0].id).unwrap();
        store.clear_deck(&decks[1].id).unwrap();
        let owned = store.collection_cards(&Place::Everywhere).unwrap();
        store.set_collection_quantity(&owned[0].id, 77).unwrap();
        let conn = store.into_connection();
        let before = dump(&conn);
        store = file.with(conn);

        for turn in 0..6 {
            shuffle(dice, &mut rows.decks);
            shuffle(dice, &mut rows.cards);
            shuffle(dice, &mut rows.collection);
            shuffle(dice, &mut rows.locations);
            let at = usize::try_from(dice.roll(3)).unwrap();
            let again = asks(&mut store, &rows, CHOICES[at]);
            assert_eq!(again.confirmation, None, "sorteio {seed}, vez {turn}");
            assert_eq!((again.first, again.new_decks.first.len()), (None, 0));
            // O sim da outra vez, mandado de novo, também não.
            let old = store.finish_account(CHOICES[at], question.confirmation.as_ref());
            assert!(!matches!(old, Ok(AccountAnswer::Done(_))), "sorteio {seed}");
            let conn = store.into_connection();
            assert_eq!(dump(&conn), before, "sorteio {seed}, vez {turn}");
            store = file.with(conn);
        }
    }
}

/// O acesso negado volta como tabela vazia: os locais sozinhos não fecham a porta da coleção.
fn locations_alone_are_not_the_collection(file: &File) {
    let mut store = file.store();
    let mut denied = account();
    denied.collection.clear();
    enters(&mut store, &denied, ALL);
    assert_eq!(
        (copies(&store), store.shelves().unwrap().locations.len()),
        (0, 1)
    );
    // De novo sem a coleção: os locais não voltam a entrar.
    let question = asks(&mut store, &denied, ALL);
    assert_eq!((question.first, question.confirmation), (None, None));

    let question = asks(&mut store, &account(), ALL);
    assert_eq!(question.first, Some(ImportChoice::Collection));
    assert_eq!(
        question.changes,
        grimorio_core::account::AccountChanges::default()
    );
    confirm(&mut store, &question, ALL);
    assert_eq!(
        (copies(&store), store.shelves().unwrap().locations.len()),
        (6, 1)
    );
    assert_eq!(asks(&mut store, &account(), ALL).confirmation, None);
}

/// Os locais vieram antes da coleção. O que mudou de nome aqui recebe as cartas dele, mesmo que
/// outro tenha tomado o nome antigo. O apagado volta com o nome da conta.
fn a_place_keeps_the_name_it_has_here(file: &File) {
    let mut denied = account();
    denied.collection.clear();
    let old = denied.locations[0].name.clone().unwrap();
    let places = |store: &Store| -> Vec<(String, u64)> {
        let places = store.shelves().unwrap().locations.into_iter();
        places.map(|at| (at.name, at.totals.copies)).collect()
    };
    let enter = |store: &mut Store| {
        let question = asks(store, &account(), ALL);
        confirm(store, &question, ALL);
    };

    let mut store = file.store();
    enters(&mut store, &account(), ALL);
    let whole = places(&store);
    assert!(whole[0].1 > 0);

    let mut renamed = file.with(Connection::open_in_memory().unwrap());
    enters(&mut renamed, &denied, ALL);
    let id = renamed.shelves().unwrap().locations[0].id.clone();
    renamed.rename_location(&id, "Armário").unwrap();
    renamed.create_location(&old).unwrap();
    enter(&mut renamed);
    let expected = [("Armário".to_owned(), whole[0].1), (old, 0)];
    assert_eq!(places(&renamed), expected);
    assert_eq!(renamed.shelves().unwrap().locations[0].id, id);

    let mut deleted = file.with(Connection::open_in_memory().unwrap());
    enters(&mut deleted, &denied, ALL);
    let id = deleted.shelves().unwrap().locations[0].id.clone();
    deleted.delete_location(&id).unwrap();
    enter(&mut deleted);
    assert_eq!(places(&deleted), whole);
}

/// Os locais e as cópias de cada um, na ordem do nome.
fn places(store: &Store) -> Vec<(String, u64)> {
    let places = store.shelves().unwrap().locations.into_iter();
    let mut places: Vec<_> = places.map(|at| (at.name, at.totals.copies)).collect();
    places.sort();
    places
}

const AS_THEY_CAME: [Option<&str>; 3] = [None; 3];
/// Os nomes na conta antes, os daqui (vazio apaga), os da conta depois, o que fica aqui e
/// quantos mudaram na conta.
type Case = (
    [&'static str; 3],
    [Option<&'static str>; 3],
    [&'static str; 3],
    &'static [(&'static str, u64)],
    u32,
);
const PLACES: [Case; 10] = [
    // Um tomou aqui o nome do que foi apagado.
    (
        ["A", "B", "C"],
        [Some("B"), Some(""), None],
        ["A", "B", "C"],
        &[("B", 1), ("B (2)", 2), ("C", 4)],
        0,
    ),
    // O apagado volta com o nome que tem agora na conta.
    (
        ["A", "B", "C"],
        [None, Some(""), None],
        ["A", "Z", "C"],
        &[("A", 1), ("C", 4), ("Z", 2)],
        1,
    ),
    // Dois que eram um só aqui se separam na conta, seja qual for o que mudou.
    (
        ["A", "a", "C"],
        AS_THEY_CAME,
        ["A", "B", "C"],
        &[("A", 1), ("B", 2), ("C", 4)],
        1,
    ),
    (
        ["A", "a", "C"],
        AS_THEY_CAME,
        ["B", "a", "C"],
        &[("A", 2), ("B", 1), ("C", 4)],
        1,
    ),
    (
        ["A", "a", "C"],
        [Some("X"), None, None],
        ["B", "X", "C"],
        &[("C", 4), ("X", 1), ("X (2)", 2)],
        2,
    ),
    // Os dois mudaram: fica o de id menor, e não o primeiro pelo nome.
    (
        ["A", "a", "C"],
        AS_THEY_CAME,
        ["Z", "B", "C"],
        &[("A", 1), ("B", 2), ("C", 4)],
        2,
    ),
    // Trocam de nome entre si, na conta e aqui.
    (
        ["A", "B", "C"],
        AS_THEY_CAME,
        ["B", "A", "C"],
        &[("A", 1), ("B", 2), ("C", 4)],
        2,
    ),
    (
        ["A", "B", "C"],
        [Some("T"), Some("A"), None],
        ["A", "B", "C"],
        &[("A", 2), ("C", 4), ("T", 1)],
        0,
    ),
    // Passam a ter o mesmo nome na conta, mas são dois aqui.
    (
        ["A", "B", "C"],
        AS_THEY_CAME,
        ["A", "a", "A"],
        &[("A", 1), ("B", 2), ("C", 4)],
        2,
    ),
    // "Nome (2)" já é de outro.
    (
        ["A", "B", "B (2)"],
        [Some("B"), Some(""), None],
        ["A", "B", "B (2)"],
        &[("B", 1), ("B (2)", 4), ("B (3)", 2)],
        0,
    ),
];

/// Os locais vieram antes da coleção, e depois mudaram de nome aqui, na conta ou nos dois. As
/// cartas de cada um vão para o dele: o 5 tem uma cópia, o 6 tem duas e o 7, quatro.
fn places_are_followed_by_their_id(file: &File) {
    for (at, (before, here, after, expected, changed)) in PLACES.into_iter().enumerate() {
        let rows = |names: [&str; 3]| RawImport {
            locations: (5..).zip(names).map(|(id, name)| place(id, name)).collect(),
            collection: vec![
                owned(20, Some(5), line("Lightning Bolt", BOLT, 1)),
                owned(21, Some(6), line("Lightning Bolt", BOLT, 2)),
                owned(22, Some(7), line("Lightning Bolt", BOLT, 4)),
            ],
            ..RawImport::default()
        };
        let mut store = file.with(Connection::open_in_memory().unwrap());
        let mut denied = rows(before);
        denied.collection.clear();
        enters(&mut store, &denied, ALL);
        let mine = store.shelves().unwrap().locations;
        let id = |name: &str| {
            let mut mine = mine.iter();
            let found = mine.find(|at| at.name.eq_ignore_ascii_case(name));
            found.unwrap().id.clone()
        };
        let here = || before.into_iter().zip(here);
        for (old, _) in here().filter(|(_, new)| *new == Some("")) {
            store.delete_location(&id(old)).unwrap();
        }
        for (old, new) in here() {
            if let Some(new) = new.filter(|new| !new.is_empty()) {
                store.rename_location(&id(old), new).unwrap();
            }
        }
        let question = asks(&mut store, &rows(after), ALL);
        assert_eq!(question.changes.others.changed, changed, "caso {at}");
        assert_eq!(question.changes.others.new, 0, "caso {at}");
        let done = confirm(&mut store, &question, ALL);
        let expected: Vec<_> = expected
            .iter()
            .map(|(n, c)| ((*n).to_owned(), *c))
            .collect();
        assert_eq!(places(&store), expected, "caso {at}");
        assert_eq!(done.summary.notices.joined_places, 0, "caso {at}");
        // Entrou, e a vez seguinte não tem o que dizer.
        let again = asks(&mut store, &rows(after), ALL);
        assert_eq!(
            (again.changes.others.changed, again.confirmation),
            (0, None)
        );
    }
}

/// Um local novo com o nome que outro tem na conta fica junto dele, venha com a coleção ou antes.
fn a_new_place_joins_its_namesake(file: &File) {
    let rows = |names: &[(i64, &str)]| RawImport {
        locations: names.iter().map(|(id, name)| place(*id, name)).collect(),
        ..RawImport::default()
    };
    let full = |names: &[(i64, &str)]| RawImport {
        collection: vec![
            owned(20, Some(5), line("Lightning Bolt", BOLT, 1)),
            owned(21, Some(8), line("Lightning Bolt", BOLT, 2)),
        ],
        ..rows(names)
    };
    for comes_before in [true, false] {
        let mut store = file.with(Connection::open_in_memory().unwrap());
        enters(&mut store, &rows(&[(5, "A")]), ALL);
        let id = store.shelves().unwrap().locations[0].id.clone();
        store.rename_location(&id, "Pasta").unwrap();
        // O 5 mudou de nome na conta, e o 8 nasceu com o mesmo nome novo.
        let now = [(5, "B"), (8, "b")];
        if comes_before {
            let question = asks(&mut store, &rows(&now), ALL);
            let done = confirm(&mut store, &question, ALL);
            assert_eq!(done.summary.notices.joined_places, 1);
            assert_eq!(places(&store), [("Pasta".to_owned(), 0)]);
        }
        let question = asks(&mut store, &full(&now), ALL);
        confirm(&mut store, &question, ALL);
        assert_eq!(places(&store), [("Pasta".to_owned(), 3)], "{comes_before}");
    }
}

fn decks_without_cards_wait_for_them(file: &File) {
    let mut store = file.store();
    let mut denied = account();
    denied.cards.clear();
    // Nada entra sem perguntar, mesmo com o banco vazio.
    let before = content(file);
    let question = asks(&mut store, &denied, ImportChoice::Decks);
    assert!(question.is_without_cards);
    assert_eq!(question.new_decks, sample(&["Burn", "Azul"]));
    assert_eq!(content(file), before);
    confirm(&mut store, &question, ImportChoice::Decks);
    assert_eq!(store.list_decks().unwrap().len(), 2);
    assert_eq!(
        asks(&mut store, &denied, ImportChoice::Decks).confirmation,
        None
    );

    // O deck em que o usuário já pôs cartas não muda, e o apagado não volta.
    let decks = store.list_decks().unwrap();
    let mine = card(printing("Shock", "a"));
    let mut other = file.with(Connection::open_in_memory().unwrap());
    let question = asks(&mut other, &denied, ImportChoice::Decks);
    confirm(&mut other, &question, ImportChoice::Decks);
    let others = other.list_decks().unwrap();
    other.add_card(&others[0].id, &mine).unwrap();
    other.delete_deck(&others[1].id).unwrap();
    let question = asks(&mut other, &account(), ImportChoice::Decks);
    assert_eq!(question.confirmation, None);
    assert_eq!(question.changes.changed_decks, sample(&["Burn"]));
    assert_eq!(question.changes.deleted_here, sample(&["Azul"]));
    assert_eq!(deck_lines(&other), ["Burn: 1 Shock"]);

    // Os vazios recebem as cartas, no mesmo deck, e a carta de vários decks entra com elas.
    let question = asks(&mut store, &account(), ImportChoice::Decks);
    assert_eq!(question.filled_decks, sample(&["Burn", "Azul"]));
    assert_eq!((question.new.decks, question.new.deck_copies), (0, 6));
    assert_eq!(
        (question.is_here.decks, question.is_without_cards),
        (0, false)
    );
    assert_eq!(question.changes.cards, RowChanges::default());
    let done = confirm(&mut store, &question, ImportChoice::Decks);
    assert_eq!((done.summary.decks.len(), done.summary.shared), (2, 1));
    assert!(
        done.summary
            .decks
            .iter()
            .all(|deck| deck.renamed_from.is_none())
    );
    assert_eq!(
        deck_lines(&store),
        ["Burn: 4 Lightning Bolt", "Azul: 2 Opt"]
    );
    let now = store.list_decks().unwrap();
    let ids = |all: &[grimorio_core::decks::DeckSummary]| -> Vec<_> {
        all.iter().map(|deck| deck.id.clone()).collect()
    };
    assert_eq!(ids(&now), ids(&decks));

    // Agora as cartas vieram: o deck esvaziado aqui fica vazio.
    store.clear_deck(&now[0].id).unwrap();
    assert_eq!(
        asks(&mut store, &account(), ImportChoice::Decks).confirmation,
        None
    );
}

/// Um deck novo sem cartas, vindo depois de outros completos ou de uma vez em que só se viram
/// as cartas, também as recebe.
fn each_deck_waits_for_its_own_cards(file: &File) {
    let whole = account();
    let mut first = account();
    first.decks.remove(1);
    first.cards.retain(|card| card.deck == Some(1));
    let mut only_cards = account();
    only_cards.decks.clear();
    let mut denied = account();
    denied.cards.clear();
    for (before, names) in [(first, vec!["Azul"]), (only_cards, vec!["Burn", "Azul"])] {
        let mut store = file.with(Connection::open_in_memory().unwrap());
        upload(&mut store, "ana", &before).unwrap();
        let answer = store.finish_account(ImportChoice::Decks, None).unwrap();
        if let AccountAnswer::Ask(question) = answer {
            confirm(&mut store, &question, ImportChoice::Decks);
        }
        let question = asks(&mut store, &denied, ImportChoice::Decks);
        assert!(question.is_without_cards);
        assert_eq!(question.new_decks, sample(&names));
        confirm(&mut store, &question, ImportChoice::Decks);
        let question = asks(&mut store, &whole, ImportChoice::Decks);
        assert_eq!(question.filled_decks, sample(&names));
        confirm(&mut store, &question, ImportChoice::Decks);
        assert_eq!(
            deck_lines(&store),
            ["Burn: 4 Lightning Bolt", "Azul: 2 Opt"]
        );
        assert_eq!(
            asks(&mut store, &whole, ImportChoice::Decks).confirmation,
            None
        );
    }
    // Carta que não serve não faz perguntar à toa.
    let mut store = file.store();
    let question = asks(&mut store, &denied, ImportChoice::Decks);
    confirm(&mut store, &question, ImportChoice::Decks);
    let mut bad = whole;
    for card in &mut bad.cards {
        card.line.quantity = Some(0);
    }
    assert_eq!(
        asks(&mut store, &bad, ImportChoice::Decks).confirmation,
        None
    );
}

/// O texto que fica gravado. Se este teste muda, o banco de quem já baixou a conta precisa de
/// migração: a conta inteira pareceria ter mudado.
fn what_is_kept_has_the_names_of_the_account(file: &File) {
    let line = || RawLine {
        name: text("N"),
        english: text("E"),
        quantity: Some(4),
        printing: text(BOLT),
        set_code: text("lea"),
        number: text("7"),
        proxy: Some(0),
        tags: text("[]"),
        tags_from: text("auto"),
        added_at: Some(5),
    };
    let rows = RawImport {
        decks: vec![RawDeck {
            id: Some(1),
            name: text("Burn"),
            format: text("modern"),
            notes: text("abc"),
            notes_cut: false,
            cover: text("c"),
            is_virtual: Some(0),
            order: Some(2),
            created_at: Some(1),
        }],
        cards: vec![RawCard {
            id: Some(10),
            deck: Some(1),
            line: line(),
            zone: text("main"),
            sideboard: Some(0),
        }],
        collection: vec![RawOwned {
            id: Some(20),
            line: line(),
            finish: text("foil"),
            condition: text("NM"),
            edition: text("defined"),
            location: Some(5),
            location_name: text("Caixa"),
            for_trade: Some(0),
        }],
        locations: vec![RawLocation {
            id: Some(5),
            name: text("Caixa"),
            cover: text("c"),
            order: Some(2),
            created_at: Some(1),
        }],
        tags: vec![RawTag {
            id: Some(30),
            key: text("u:compra"),
            label: text("Compra"),
            color: text("#fff"),
        }],
        shared: vec![RawShared {
            key: text("opt"),
            quantity: Some(2),
        }],
        ..RawImport::default()
    };
    let mut store = file.store();
    enters(&mut store, &rows, ALL);
    let conn = store.into_connection();
    let mut select = conn
        .prepare("SELECT kind || ' ' || value FROM account_rows ORDER BY kind")
        .unwrap();
    let kept = select.query_map([], |row| row.get(0)).unwrap();
    let kept: Vec<String> = kept.collect::<Result<_, _>>().unwrap();
    let common =
        format!(r#""name":"N","proxy":0,"quantity":4,"scryfall_id":"{BOLT}","set_code":"lea""#);
    assert_eq!(
        kept,
        [
            format!(
                r#"collection {{"added_at":5,"collector_number":"7","condition":"NM","edition_status":"defined","english_name":"E","finish":"foil","for_trade":0,"id":20,"location":"Caixa","location_id":5,{common},"tags":"[]","tags_src":"auto"}}"#
            ),
            r##"custom_tags {"color":"#fff","id":30,"key":"u:compra","label":"Compra"}"##.to_owned(),
            format!(
                r#"deck_cards {{"added_at":5,"collector_number":"7","deck_id":1,"english_name":"E","id":10,{common},"sideboard":0,"tags":"[]","tags_src":"auto","zone":"main"}}"#
            ),
            concat!(
                r#"decks {"cover_uri":"c","created_at":1,"format":"modern","id":1,"name":"Burn","#,
                r#""notes_sha256":"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad","#,
                r#""sort_order":2,"virtual":0}"#
            )
            .to_owned(),
            r#"locations {"cover_uri":"c","created_at":1,"id":5,"name":"Caixa","sort_order":2}"#
                .to_owned(),
            r#"multi_deck {"match_key":"opt","real_qty":2}"#.to_owned(),
        ]
    );
    drop(select);
    // Só as anotações mudaram lá, e a soma basta para dizer.
    let mut store = file.with(conn);
    let mut later = rows;
    later.decks[0].notes = text("abcd");
    let changes = asks(&mut store, &later, ALL).changes;
    assert_eq!(changes.changed_decks, sample(&["Burn"]));
}

/// A linha do deck pode sumir de vez, e não só ficar marcada como apagada.
fn a_deck_that_is_not_here_counts_as_deleted(file: &File) {
    let mut store = file.store();
    enters(&mut store, &account(), ALL);
    let conn = store.into_connection();
    conn.execute_batch(
        "DELETE FROM deck_cards WHERE deck_id = (SELECT id FROM decks WHERE name = 'Burn');
         DELETE FROM decks WHERE name = 'Burn';",
    )
    .unwrap();
    let mut store = file.with(conn);
    let mut later = account();
    later.cards[0].line.quantity = Some(3);
    let question = asks(&mut store, &later, ALL);
    assert_eq!(question.changes.deleted_here, sample(&["Burn"]));
    assert_eq!(question.changes.cards, RowChanges::default());
    assert_eq!(question.confirmation, None);
}

fn nothing_of_the_user_shows_in_debug(file: &File) {
    let mut rows = account();
    rows.decks[0].notes = text("segredo");
    let mut store = file.store();
    upload(&mut store, "ana", &rows).unwrap();
    let shown = format!(
        "{store:?} {rows:?} {:?}",
        AccountPart::Decks(rows.decks.clone())
    );
    for private in [
        "Burn",
        "segredo",
        "Lightning",
        "Opt",
        "opt",
        "Caixa",
        "ana",
        BOLT,
    ] {
        assert!(!shown.contains(private), "{private}: {shown}");
    }
}

/// Duas contas, com tabelas negadas em algumas descargas e a gravação falhando no meio. Quando
/// tudo enfim aparece, está tudo aqui, uma vez só.
fn denied_tables_and_failures_lose_nothing(file: &File) {
    for seed in 1..=30 {
        let dice = &mut Dice(seed);
        let mut store = file.with(Connection::open_in_memory().unwrap());
        let mut accounts = ["ana", "bia"].map(|user| {
            let (cards, lines) = (1 + dice.roll(30), 1 + dice.roll(30));
            let mut rows = random(dice, 3, cards, lines);
            for deck in &mut rows.decks {
                deck.name = Some(format!("{user} {}", deck.id.unwrap()));
            }
            (user, rows)
        });
        for turn in 0..8 {
            let at = usize::try_from(dice.roll(2)).unwrap();
            // As duas últimas vezes trazem tudo, uma de cada conta.
            let (at, is_whole) = if turn < 6 {
                (at, false)
            } else {
                (turn - 6, true)
            };
            let (user, rows) = &mut accounts[at];
            let mut seen = rows.clone();
            if !is_whole {
                if dice.roll(2) == 0 {
                    seen.decks.clear();
                }
                if dice.roll(2) == 0 {
                    seen.cards.clear();
                }
                if dice.roll(2) == 0 {
                    seen.collection.clear();
                }
                if dice.roll(2) == 0 {
                    seen.locations.clear();
                }
            }
            // Uma vez com falha, e outra sem.
            for fails in [true, false] {
                let conn = store.into_connection();
                let before = dump(&conn);
                arm(
                    &conn,
                    if fails {
                        u32::try_from(1 + dice.roll(20)).unwrap()
                    } else {
                        0
                    },
                );
                store = file.with(conn);
                upload(&mut store, user, &seen).unwrap();
                let mut result = store.finish_account(ALL, None);
                if let Ok(AccountAnswer::Ask(question)) = &result
                    && question.confirmation.is_some()
                {
                    result = store.finish_account(ALL, question.confirmation.as_ref());
                }
                let is_done = matches!(result, Ok(AccountAnswer::Done(_)));
                let conn = store.into_connection();
                if !is_done {
                    assert_eq!(dump(&conn), before, "sorteio {seed}, vez {turn}");
                }
                store = file.with(conn);
            }
        }
        let mut expected = BTreeMap::<String, i64>::new();
        let mut total = 0;
        for (user, rows) in &accounts {
            for card in &rows.cards {
                let name = format!("{user} {}", card.deck.unwrap());
                *expected.entry(name).or_default() += card.line.quantity.unwrap();
            }
            total += rows
                .collection
                .iter()
                .filter_map(|o| o.line.quantity)
                .sum::<i64>();
        }
        assert_eq!(
            copies(&store),
            u64::try_from(total).unwrap(),
            "sorteio {seed}"
        );
        let decks = store.list_decks().unwrap();
        assert_eq!(decks.len(), 6, "sorteio {seed}");
        let mut found = BTreeMap::<String, i64>::new();
        for deck in decks {
            let copies = i64::try_from(deck.card_count).unwrap();
            if copies > 0 {
                found.insert(deck.name, copies);
            }
        }
        assert_eq!(found, expected, "sorteio {seed}");
        for (user, rows) in &accounts {
            upload(&mut store, user, rows).unwrap();
            let AccountAnswer::Ask(again) = store.finish_account(ALL, None).unwrap() else {
                panic!("entrou de novo: sorteio {seed}");
            };
            assert_eq!(again.confirmation, None, "sorteio {seed}");
        }
    }
}

/// Quanto o banco cresce com o que se guarda de uma conta de 20 mil linhas.
fn the_size_of_what_is_kept(file: &File) {
    let mut rows = random(&mut Dice(7), 50, 5_000, 15_000);
    // Como o site antigo grava: com todas as colunas.
    let complete = |line: &mut RawLine| {
        line.english = line.name.clone();
        line.set_code = text("mh3");
        line.number = text("123");
        line.proxy = Some(0);
        line.tags = text("[\"remocao\",\"compra\"]");
        line.tags_from = text("auto");
    };
    for card in &mut rows.cards {
        complete(&mut card.line);
        card.sideboard = Some(0);
    }
    for owned in &mut rows.collection {
        complete(&mut owned.line);
        owned.location_name = text("Local");
        owned.for_trade = Some(0);
    }
    let mut store = file.store();
    upload(&mut store, "0f0e0d0c-0000-4000-8000-000000000001", &rows).unwrap();
    let before = common::now_ms();
    store.read_account().unwrap();
    let read = common::now_ms() - before;
    let before = common::now_ms();
    store.finish_account(ALL, None).unwrap();
    let entered = common::now_ms() - before;
    upload(&mut store, "0f0e0d0c-0000-4000-8000-000000000001", &rows).unwrap();
    let before = common::now_ms();
    store.finish_account(ALL, None).unwrap();
    let compared = common::now_ms() - before;
    let conn = store.into_connection();
    let size = || -> i64 {
        conn.execute_batch("VACUUM").unwrap();
        let sql = "SELECT page_count * page_size FROM pragma_page_count, pragma_page_size";
        conn.query_row(sql, [], |row| row.get(0)).unwrap()
    };
    let with = size();
    conn.execute_batch("DELETE FROM account_rows").unwrap();
    let without = size();
    say(&format!(
        "conta de 20 mil linhas: {} KB guardados, num banco de {} KB sem eles; ler antes {read:.0} ms, entrar {entered:.0} ms, comparar {compared:.0} ms",
        (with - without) / 1024,
        without / 1024
    ));
}
