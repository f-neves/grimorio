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
use grimorio_core::account::{AccountAnswer, AccountPart, AccountQuestion, RowChanges};
use grimorio_core::collection::{NewCollectionCard, Place};
use grimorio_core::csv::{CardCondition, CardFinish};
use grimorio_core::import::{
    ImportChoice, ImportDone, ImportTable, RawCard, RawDeck, RawImport, RawLine, RawLocation,
    RawOwned, RawShared, RawTag, Sample,
};
use grimorio_core::storage::StoreError;
use grimorio_store::Store;
use rusqlite::Connection;

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_dedicated_worker);

battery! {
    every_row_says_where_it_came_from
    again_without_changes_changes_nothing
    only_new_decks_enter_later
    changes_there_are_only_told
    what_changed_here_stays
    decks_and_collection_have_their_own_first_time
    what_was_here_makes_it_ask
    another_account_is_a_first_time
    an_empty_account_and_an_emptied_table
    an_old_yes_is_refused
    a_table_that_does_not_close_is_refused
    a_failure_writes_nothing
    random_accounts_add_up
    downloading_again_never_doubles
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
        label: text("Nome"),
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
    let done = clean.finish_account(ImportChoice::Decks, None).unwrap();
    assert!(matches!(done, AccountAnswer::Done(_)));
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
    confirm(&mut store, &new, ALL);
    assert_eq!(store.list_decks().unwrap().len(), 5);
    let error = store.finish_account(ALL, None).unwrap_err();
    assert!(error.to_string().contains("sem começo"));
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
    let done = store.finish_account(ALL, None).unwrap();
    assert!(matches!(done, AccountAnswer::Done(_)));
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
        let (decks, cards, lines) = (1 + dice.roll(6), dice.roll(60), 1 + dice.roll(60));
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
        "conta de 20 mil linhas: {} KB guardados, num banco de {} KB sem eles; entrar {entered:.0} ms, comparar {compared:.0} ms",
        (with - without) / 1024,
        without / 1024
    ));
}
