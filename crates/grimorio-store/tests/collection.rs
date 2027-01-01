//! Bateria da coleção, igual no aparelho e no navegador.
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "num teste, o erro inesperado deve parar tudo"
)]

#[expect(dead_code, reason = "serve também aos outros testes do banco")]
mod common;

use std::collections::BTreeMap;

use common::{File, arm, battery, card, dump, now_ms, pending, printing, say};
use grimorio_core::card_filter::{CollectionFilter, CollectionIndex, DeckFilter};
use grimorio_core::card_meta::TypeGroup;
use grimorio_core::collection::{
    CardInDecks, CardRef, CardUse, CollectionCard, CollectionCardId, CollectionEdit,
    CollectionPart, CollectionWritten, CopiesEdit, CsvAnswer, CsvCard, CsvQuestion, DeckTotals,
    ImportId, Imported, ImportedLine, LocationId, NewCollectionCard, Place, SomeCopies, Totals,
    Withdrawal, WithdrawnLine, deck_totals,
};
use grimorio_core::csv::{CardCondition, CardFinish};
use grimorio_core::deck_import::CardZone;
use grimorio_core::decks::{DeckChange, DeckId, NewDeckCard, Printing};
use grimorio_core::import::ImportConfirmation;
use grimorio_core::storage::StoreError;
use grimorio_core::tags::{TagEdit, TagKey};
use grimorio_core::undo::CollectionUndo;
use grimorio_store::Store;
use rusqlite::Connection;

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_dedicated_worker);

battery! {
    line_identity
    an_edition_keeps_the_place
    moving_keeps_proxies_apart
    moving_some_copies
    undoing_a_move
    conditions_do_not_mix
    a_proxy_keeps_the_real_copies
    editing_lines
    trade_marks
    locations
    deleting_a_location
    totals_count_real_cards
    the_cover_of_each_part
    which_decks_have_each_card
    a_doubt_is_told
    a_csv_asks_before_it_doubles
    a_yes_is_for_the_collection_as_it_was
    a_csv_counts_the_card_in_any_place
    undoing_an_import
    undoing_an_import_that_was_repeated
    undoing_a_big_import
    a_csv_with_the_printing
    the_printing_links_the_card
    importing_tells_each_line
    importing_twice
    quantities
    unknown_ids_change_nothing
    withdrawing
    each_language_has_its_line
    withdrawing_by_name
    where_cards_are
    copies_for_a_deck
    use_against_ownership
    shared_between_decks
    a_shared_card_that_gets_known
    names_without_edition
    new_printing_data
    a_shared_card_and_a_new_oracle_id
    a_shared_card_and_a_deleted_deck
    editing_with_a_new_oracle_id
    random_writes
    editing_some_copies
    a_new_edition_brings_its_name
    parted_copies_keep_the_date
    undoing_each_change
    undoing_a_join
    undoing_after_a_change
    undoing_a_write_twice
    undoing_what_the_bank_did_not_give
    undoing_and_the_card_data
    undoing_random_writes
    undoing_that_fails
    undoing_many_taps
    undoing_many_lines
    failures_change_nothing
    reading_in_parts
    a_read_tells_what_changed
    reads_that_are_dropped
    #[ignore = "só mede e imprime tempos: rode com --include-ignored"]
    timings
    #[ignore = "só mede e imprime tempos: rode com --include-ignored"]
    part_timings
    #[ignore = "só mede e imprime tempos: rode com --include-ignored"]
    csv_timings
}

/// Uma cópia comum, sem local.
fn new(printing: Printing) -> NewCollectionCard {
    NewCollectionCard {
        name: printing.name.clone(),
        printing: Some(printing),
        ..loose("")
    }
}

/// Uma cópia sem edição.
fn loose(name: &str) -> NewCollectionCard {
    NewCollectionCard {
        name: name.to_owned(),
        location: None,
        quantity: 1,
        finish: CardFinish::Nonfoil,
        condition: CardCondition::NearMint,
        proxy: false,
        for_trade: false,
        printing: None,
    }
}

fn opt() -> NewCollectionCard {
    new(printing("Opt", "a"))
}

fn times(quantity: u32, card: NewCollectionCard) -> NewCollectionCard {
    NewCollectionCard { quantity, ..card }
}

fn at(location: &LocationId, card: NewCollectionCard) -> NewCollectionCard {
    NewCollectionCard {
        location: Some(location.clone()),
        ..card
    }
}

fn as_proxy(card: NewCollectionCard) -> NewCollectionCard {
    NewCollectionCard {
        proxy: true,
        ..card
    }
}

fn for_trade(card: NewCollectionCard) -> NewCollectionCard {
    NewCollectionCard {
        for_trade: true,
        ..card
    }
}

fn worn(card: NewCollectionCard) -> NewCollectionCard {
    NewCollectionCard {
        condition: CardCondition::HeavilyPlayed,
        ..card
    }
}

fn foil(card: NewCollectionCard) -> NewCollectionCard {
    NewCollectionCard {
        finish: CardFinish::Foil,
        ..card
    }
}

/// Grava as cartas e devolve o id de cada uma.
fn add(store: &mut Store, cards: &[NewCollectionCard]) -> Vec<CollectionCardId> {
    let id = |written: CollectionWritten| written.changed[0].id.clone();
    cards
        .iter()
        .map(|card| id(store.add_to_collection(card).unwrap()))
        .collect()
}

fn place(store: &mut Store, name: &str) -> LocationId {
    store.create_location(name).unwrap().id
}

fn all(store: &Store) -> Vec<CollectionCard> {
    store.collection_cards(&Place::Everywhere).unwrap()
}

/// "2 Opt-a NM Caixa", uma por linha da coleção.
fn lines(store: &Store) -> Vec<String> {
    let locations = store.shelves().unwrap().locations;
    let describe = |c: CollectionCard| {
        let printing = c.printing_id.unwrap_or(format!("{} pendente", c.name));
        let mut line = format!("{} {printing} {}", c.quantity, c.condition.code());
        if c.finish != CardFinish::Nonfoil {
            line = format!("{line} {}", c.finish.code());
        }
        if c.proxy {
            line.push_str(" proxy");
        }
        if c.for_trade {
            line.push_str(" troca");
        }
        if let Some(id) = c.location {
            let location = locations.iter().find(|location| location.id == id);
            line = format!("{line} {}", location.unwrap().name);
        }
        line
    };
    all(store).into_iter().map(describe).collect()
}

fn named(name: &str) -> CardRef {
    CardRef {
        name: name.to_owned(),
        oracle_id: None,
    }
}

fn edit(card: &CollectionCardId) -> CollectionEdit {
    CollectionEdit {
        card: card.clone(),
        printing: None,
        name: None,
        finish: None,
        condition: None,
    }
}

fn line_identity(file: &File) {
    let mut store = file.store();
    let case = place(&mut store, "Caixa");
    add(&mut store, &[opt()]);
    let written = store.add_to_collection(&times(2, opt())).unwrap();
    assert_eq!(written.changed.len(), 1);
    assert_eq!(written.changed[0].quantity, 3);
    assert_eq!(written.changed[0].printing, Some(printing("Opt", "a")));
    // Cada campo diferente abre outra linha.
    let others = [
        new(printing("Opt", "b")),
        foil(opt()),
        worn(opt()),
        as_proxy(opt()),
        at(&case, opt()),
        loose("Opt"),
    ];
    for _ in 0..2 {
        add(&mut store, &others);
    }
    assert_eq!(
        lines(&store),
        [
            "3 Opt-a NM",
            "2 Opt-b NM",
            "2 Opt-a NM foil",
            "2 Opt-a HP",
            "2 Opt-a NM proxy",
            "2 Opt-a NM Caixa",
            "2 Opt pendente NM",
        ]
    );
}

/// Antes, a carta passava para o fichário que já tinha aquela edição.
fn an_edition_keeps_the_place(file: &File) {
    let mut store = file.store();
    let (binder, case) = (place(&mut store, "Fichário"), place(&mut store, "Caixa"));
    let ids = add(&mut store, &[at(&binder, opt()), at(&case, loose("Opt"))]);
    let change = CollectionEdit {
        printing: Some(printing("Opt", "a")),
        ..edit(&ids[1])
    };
    let written = store.edit_collection(&[change]).unwrap();
    assert_eq!(written.removed, []);
    assert_eq!(lines(&store), ["1 Opt-a NM Fichário", "1 Opt-a NM Caixa"]);
}

/// Antes, uma real movida para junto de uma proxy virava proxy.
fn moving_keeps_proxies_apart(file: &File) {
    let mut store = file.store();
    let case = place(&mut store, "Caixa");
    let cards = [as_proxy(at(&case, opt())), opt(), times(2, as_proxy(opt()))];
    let ids = add(&mut store, &cards);
    let written = store.move_collection(&ids[1..], Some(&case)).unwrap();
    assert_eq!(
        lines(&store),
        ["3 Opt-a NM proxy Caixa", "1 Opt-a NM Caixa"]
    );
    assert_eq!(written.removed, [ids[2].clone()]);
    // A que se juntou aponta para a que ficou, com a quantidade que tinha.
    let conn = store.into_connection();
    let read = |row: &rusqlite::Row<'_>| Ok((row.get(0)?, row.get(1)?));
    let sql = "SELECT merged_into, quantity FROM collection WHERE deleted_at IS NOT NULL";
    let gone: (String, u32) = conn.query_row(sql, [], read).unwrap();
    assert_eq!(gone, (ids[0].0.clone(), 2));
}

/// O "retirar de" do scanner: antes, desfazer perdia a cópia.
fn moving_some_copies(file: &File) {
    let mut store = file.store();
    let case = place(&mut store, "Caixa");
    let ids = add(&mut store, &[times(3, worn(opt())), at(&case, opt())]);
    let mut store = dated(store, "TRUE");
    store.set_for_trade(&ids[..1], true).unwrap();
    let conn = store.into_connection();
    conn.execute_batch("UPDATE collection SET tags = '[\"ramp\"]' WHERE condition = 'HP'")
        .unwrap();
    let mut store = Store::new(conn).unwrap();
    let some = |card: &CollectionCardId, quantity| SomeCopies {
        card: card.clone(),
        quantity,
    };
    let moved = store.move_collection_copies(&[some(&ids[0], 1)], Some(&case));
    let moved = moved.unwrap();
    assert_eq!((moved.changed.len(), moved.removed.len()), (2, 0));
    assert_eq!(moved.shelves.all.copies, 4);
    // A parte leva a condição e a marca, e não se junta à NM.
    let apart = [
        "2 Opt-a HP troca",
        "1 Opt-a NM Caixa",
        "1 Opt-a HP troca Caixa",
    ];
    assert_eq!(lines(&store), apart);
    let part = moved.changed[1].id.clone();

    // A segunda soma na primeira, e para o mesmo local nada muda.
    store
        .move_collection_copies(&[some(&ids[0], 1)], Some(&case))
        .unwrap();
    assert_eq!(lines(&store)[2], "2 Opt-a HP troca Caixa");
    let still = store.move_collection_copies(&[some(&part, 1)], Some(&case));
    assert_eq!(still.unwrap().changed, []);

    // Desfazer devolve as cópias à linha de onde saíram.
    let back = store
        .move_collection_copies(&[some(&part, 2)], None)
        .unwrap();
    assert_eq!(back.removed, [part]);
    assert_eq!(back.changed[0].id, ids[0]);
    assert_eq!(lines(&store), ["3 Opt-a HP troca", "1 Opt-a NM Caixa"]);

    let twice = [some(&ids[0], 1), some(&ids[0], 1)];
    let bad = [&twice[..], &[some(&ids[0], 0)], &[some(&ids[0], 4)]];
    for copies in bad {
        let error = store.move_collection_copies(copies, Some(&case));
        assert!(matches!(error.unwrap_err(), StoreError::Invalid(_)));
    }
    let nobody = [
        some(&ids[0], 1),
        some(&CollectionCardId("nenhum".into()), 1),
    ];
    let lost = store.move_collection_copies(&nobody, Some(&case));
    assert_eq!(lost, Err(StoreError::NotFound));
    assert_eq!(lines(&store)[0], "3 Opt-a HP troca");

    // As etiquetas vão com a parte.
    store
        .move_collection_copies(&[some(&ids[0], 1)], Some(&case))
        .unwrap();
    let conn = store.into_connection();
    let sql = "SELECT COUNT(*) FROM collection WHERE deleted_at IS NULL AND tags = '[\"ramp\"]'";
    let tagged: u32 = conn.query_row(sql, [], |row| row.get(0)).unwrap();
    assert_eq!(tagged, 2);
}

/// Mover parte das cópias e trazê-las de volta deixa tudo como estava, mesmo que no
/// destino haja uma linha igual com outras etiquetas, ou outra marcada para troca.
fn undoing_a_move(file: &File) {
    let mut store = file.store();
    let case = place(&mut store, "Caixa");
    for (there, tags) in [
        (at(&case, opt()), "'[\"ramp\"]'"),
        (at(&case, opt()), "NULL"),
        (at(&case, for_trade(opt())), "'[]'"),
        (at(&case, worn(opt())), "NULL"),
    ] {
        store.clear_collection(&Place::Everywhere).unwrap();
        let ids = add(&mut store, &[times(3, opt()), there]);
        let conn = store.into_connection();
        let sql = format!(
            "UPDATE collection SET tags = CASE WHEN location_id IS NULL
               THEN '[\"draw\"]' ELSE {tags} END"
        );
        conn.execute_batch(&sql).unwrap();
        let alive = |conn: &Connection| -> Vec<(String, u32, bool, Option<String>)> {
            let sql = "SELECT id, quantity, for_trade, tags FROM collection
                       WHERE deleted_at IS NULL ORDER BY id";
            let mut select = conn.prepare(sql).unwrap();
            let read =
                |row: &rusqlite::Row<'_>| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?));
            let rows = select.query_map([], read).unwrap();
            rows.map(Result::unwrap).collect()
        };
        let before = alive(&conn);
        let mut store_again = Store::new(conn).unwrap();
        let some = |card: &CollectionCardId| SomeCopies {
            card: card.clone(),
            quantity: 2,
        };
        let moved = store_again.move_collection_copies(&[some(&ids[0])], Some(&case));
        let moved = moved.unwrap();
        let there = moved.changed.iter().find(|card| card.location.is_some());
        let back = [some(&there.unwrap().id)];
        store_again.move_collection_copies(&back, None).unwrap();
        let conn = store_again.into_connection();
        assert_eq!(alive(&conn), before);
        store = Store::new(conn).unwrap();
    }
}

/// Antes, 1 NM mais 1 HP viravam 2 NM.
fn conditions_do_not_mix(file: &File) {
    let mut store = file.store();
    let case = place(&mut store, "Caixa");
    let ids = add(&mut store, &[opt(), worn(opt()), worn(loose("Opt"))]);
    let change = CollectionEdit {
        printing: Some(printing("Opt", "a")),
        ..edit(&ids[2])
    };
    store.edit_collection(&[change]).unwrap();
    store.move_collection(&ids[..2], Some(&case)).unwrap();
    assert_eq!(lines(&store), ["1 Opt-a NM Caixa", "2 Opt-a HP Caixa"]);
}

/// Antes, 4 reais mais 1 proxy viravam 5 proxies.
fn a_proxy_keeps_the_real_copies(file: &File) {
    let mut store = file.store();
    let ids = add(&mut store, &[times(4, opt()), as_proxy(opt())]);
    assert_eq!(lines(&store), ["4 Opt-a NM", "1 Opt-a NM proxy"]);
    // Só junta quando o usuário marca.
    let written = store.set_collection_proxy(&ids[..1], true).unwrap();
    assert_eq!(lines(&store), ["5 Opt-a NM proxy"]);
    assert_eq!(written.changed[0].id, ids[1]);
    assert_eq!(written.removed, [ids[0].clone()]);
}

fn editing_lines(file: &File) {
    let mut store = file.store();
    let ids = add(&mut store, &[opt(), times(2, new(printing("Opt", "b")))]);
    // Trocar as edições entre si não mistura as linhas.
    let swap = [("b", &ids[0]), ("a", &ids[1])].map(|(edition, id)| CollectionEdit {
        printing: Some(printing("Opt", edition)),
        ..edit(id)
    });
    let written = store.edit_collection(&swap).unwrap();
    assert_eq!(written.removed, []);
    assert_eq!(lines(&store), ["1 Opt-b NM", "2 Opt-a NM"]);

    let change = CollectionEdit {
        name: Some(" Optar ".to_owned()),
        finish: Some(CardFinish::Etched),
        condition: Some(CardCondition::Damaged),
        ..edit(&ids[0])
    };
    let written = store.edit_collection(&[change]).unwrap();
    assert_eq!(written.changed[0].name, "Optar");
    assert_eq!(lines(&store), ["1 Opt-b DMG etched", "2 Opt-a NM"]);

    let twice = [edit(&ids[0]), edit(&ids[0])];
    let error = store.edit_collection(&twice).unwrap_err();
    assert!(matches!(error, StoreError::Invalid(_)));
    let nameless = CollectionEdit {
        name: Some(" ".to_owned()),
        ..edit(&ids[0])
    };
    let error = store.edit_collection(&[nameless]).unwrap_err();
    assert!(matches!(error, StoreError::Invalid(_)));
}

fn trade_marks(file: &File) {
    let mut store = file.store();
    let case = place(&mut store, "Caixa");
    let ids = add(&mut store, &[opt(), at(&case, opt())]);
    store.set_for_trade(&ids[..1], true).unwrap();
    // Cópia nova não entra marcada, e a marcada não marca as outras.
    add(&mut store, &[opt(), for_trade(opt())]);
    store.move_collection(&ids[..1], Some(&case)).unwrap();
    let apart = ["2 Opt-a NM troca Caixa", "1 Opt-a NM Caixa", "1 Opt-a NM"];
    assert_eq!(lines(&store), apart);
    // Só junta quando o usuário iguala as duas.
    let written = store.set_for_trade(&ids[..1], false).unwrap();
    assert_eq!(written.removed, ids[..1]);
    assert_eq!(lines(&store), ["3 Opt-a NM Caixa", "1 Opt-a NM"]);
}

fn locations(file: &File) {
    let mut store = file.store();
    let names = |store: &Store| -> Vec<String> {
        let locations = store.shelves().unwrap().locations.into_iter();
        locations.map(|location| location.name).collect()
    };
    let case = place(&mut store, " Caixa ");
    let binder = place(&mut store, "Fichário");
    assert_eq!(place(&mut store, "FICHARIO"), binder);
    let bag = place(&mut store, "Bolsa");
    assert_eq!(names(&store), ["Caixa", "Fichário", "Bolsa"]);
    store
        .reorder_locations(&[bag.clone(), binder.clone()])
        .unwrap();
    assert_eq!(names(&store), ["Bolsa", "Fichário", "Caixa"]);

    assert_eq!(store.rename_location(&case, "CAIXA").unwrap().name, "CAIXA");
    let taken = store.rename_location(&case, "bolsa");
    assert_eq!(taken, Err(StoreError::NameTaken));
    let error = store.rename_location(&case, " ").unwrap_err();
    assert!(matches!(error, StoreError::Invalid(_)));
    assert!(matches!(
        store.create_location(" ").unwrap_err(),
        StoreError::Invalid(_)
    ));

    // Sem capa escolhida, vale a impressão mais cara do local.
    let costly = Printing {
        mana_value: 7.0,
        ..printing("Karn", "a")
    };
    add(&mut store, &[at(&case, opt()), at(&case, new(costly))]);
    let written = store.set_location_cover(&case, Some("Opt-a")).unwrap();
    assert_eq!(written.cover.as_deref(), Some("Opt-a"));
    assert_eq!(written.priciest.as_deref(), Some("Karn-a"));
    assert_eq!(written.totals.copies, 2);
    assert_eq!(store.set_location_cover(&case, None).unwrap().cover, None);
}

fn deleting_a_location(file: &File) {
    let mut store = file.store();
    let case = place(&mut store, "Caixa");
    let cards = [
        opt(),
        at(&case, times(2, opt())),
        at(&case, worn(opt())),
        at(&case, as_proxy(opt())),
    ];
    let ids = add(&mut store, &cards);
    let written = store.delete_location(&case).unwrap();
    assert_eq!(written.removed, [ids[1].clone()]);
    assert_eq!(written.shelves.locations, []);
    assert_eq!(
        lines(&store),
        ["3 Opt-a NM", "1 Opt-a HP", "1 Opt-a NM proxy"]
    );
    assert_eq!(store.delete_location(&case), Err(StoreError::NotFound));
    // O nome fica livre, e é outro local.
    assert_ne!(place(&mut store, "Caixa"), case);
}

/// Antes, o valor da coleção somava as proxies.
fn totals_count_real_cards(file: &File) {
    let mut store = file.store();
    let (case, empty) = (place(&mut store, "Caixa"), place(&mut store, "Vazia"));
    let cards = [
        times(3, opt()),
        at(&case, times(2, new(printing("Opt", "b")))),
        at(&case, new(printing("Negate", "a"))),
        at(&case, as_proxy(times(9, new(printing("Karn", "a"))))),
        // Sem edição, mas é a mesma carta.
        loose("opt"),
        loose("Não sei qual"),
    ];
    add(&mut store, &cards);
    let shelves = store.shelves().unwrap();
    let totals = |copies, proxies, cards, pending| Totals {
        copies,
        proxies,
        cards,
        pending,
    };
    assert_eq!(shelves.unplaced, totals(5, 0, 2, 2));
    assert_eq!(shelves.locations[0].totals, totals(3, 9, 2, 0));
    assert_eq!(shelves.locations[1].id, empty);
    assert_eq!(shelves.locations[1].totals, Totals::default());
    assert_eq!(shelves.all, totals(8, 9, 3, 2));

    let pending = store.pending_collection().unwrap();
    assert_eq!(pending.len(), 2);
    let count = |place: &Place| store.collection_cards(place).unwrap().len();
    assert_eq!(count(&Place::Unplaced), 3);
    assert_eq!(count(&Place::Location(case.clone())), 3);

    // O filtro da tela conta as mesmas, em cada lugar e no total. O proxy sem edição também.
    add(&mut store, &[at(&case, as_proxy(times(4, loose("Vale"))))]);
    let shelves = store.shelves().unwrap();
    let cards = store.collection_cards(&Place::Everywhere).unwrap();
    let index = CollectionIndex::new(&cards, None);
    for (place, pending) in [
        (Place::Everywhere, shelves.all.pending),
        (Place::Unplaced, shelves.unplaced.pending),
        (Place::Location(case), shelves.locations[0].totals.pending),
        (Place::Location(empty), shelves.locations[1].totals.pending),
    ] {
        let filter = CollectionFilter {
            place: place.clone(),
            only_pending: true,
            ..CollectionFilter::default()
        };
        let found = index.filter(&cards, &filter);
        assert_eq!(found.cards.len() as u64, pending, "{place:?}");
        assert!(found.unsure.is_empty(), "{place:?}");
    }
    assert_eq!(shelves.all.pending, 3);
}

/// Antes, a tela dizia que tudo tinha entrado.
fn importing_tells_each_line(file: &File) {
    let mut store = file.store();
    let bad = Printing {
        oracle_id: String::new(),
        ..printing("Ruim", "a")
    };
    let list = [
        opt(),
        times(0, opt()),
        times(2, opt()),
        loose(" "),
        new(bad),
        loose("Negate"),
    ];
    let done = store
        .import_collection(&ImportId("um".into()), &list)
        .unwrap();
    let result = |line: &ImportedLine| match line {
        ImportedLine::Added(id) => {
            let card = done.written.changed.iter().find(|card| card.id == *id);
            card.unwrap().name.clone()
        }
        ImportedLine::Refused(reason) => reason.clone().into_owned(),
    };
    assert_eq!(
        done.lines.iter().map(result).collect::<Vec<_>>(),
        [
            "Opt",
            "carta com quantidade zero",
            "Opt",
            "carta sem nome",
            "impressão sem id ou sem oracle_id",
            "Negate",
        ]
    );
    assert!(!done.is_repeated);
    assert_eq!(done.written.shelves.all.pending, 1);
    assert_eq!(lines(&store), ["3 Opt-a NM", "1 Negate pendente NM"]);

    // Local que não existe não é defeito da linha: nada entra.
    let nowhere = [opt(), at(&LocationId("nenhum".into()), opt())];
    let result = store.import_collection(&ImportId("dois".into()), &nowhere);
    assert_eq!(result.unwrap_err(), StoreError::NotFound);
    assert_eq!(lines(&store)[0], "3 Opt-a NM");
}

/// Antes, tentar de novo depois de um erro somava tudo outra vez.
fn importing_twice(file: &File) {
    let mut store = file.store();
    let (id, list) = (ImportId("um".into()), [opt(), loose(" ")]);
    let first = store.import_collection(&id, &list).unwrap();
    // A resposta pode ter se perdido com o banco caído: vale para outra abertura.
    drop(store);
    let mut store = file.store();
    let again = store.import_collection(&id, &list).unwrap();
    assert!(again.is_repeated);
    assert_eq!(again.lines, first.lines);
    assert_eq!(again.written.changed, []);
    assert_eq!(lines(&store), ["1 Opt-a NM"]);

    // A mesma lista confirmada outra vez pelo usuário soma.
    let other = ImportId("dois".into());
    store.import_collection(&other, &list).unwrap();
    assert_eq!(lines(&store), ["2 Opt-a NM"]);
    // O id não serve para outra lista: ela ficaria de fora sem aviso.
    for (id, list) in [
        (&id, vec![loose("Negate")]),
        (&ImportId(" ".into()), vec![]),
    ] {
        let error = store.import_collection(id, &list).unwrap_err();
        assert!(matches!(error, StoreError::Invalid(_)));
    }
    assert_eq!(lines(&store), ["2 Opt-a NM"]);
}

fn quantities(file: &File) {
    let mut store = file.store();
    let case = place(&mut store, "Caixa");
    let cards = [opt(), foil(opt()), at(&case, opt()), at(&case, worn(opt()))];
    let ids = add(&mut store, &cards);
    let written = store.set_collection_quantity(&ids[0], 7).unwrap();
    assert_eq!(written.changed[0].quantity, 7);
    assert_eq!(written.shelves.all.copies, 10);
    let written = store.set_collection_quantity(&ids[0], 0).unwrap();
    assert_eq!(
        (written.changed, written.removed),
        (vec![], ids[..1].to_vec())
    );
    let written = store.remove_from_collection(&[ids[1].clone(), ids[1].clone()]);
    assert_eq!(written.unwrap().removed, ids[1..2]);

    add(&mut store, &[opt()]);
    let written = store.clear_collection(&Place::Location(case)).unwrap();
    assert_eq!(written.removed.len(), 2);
    assert_eq!(lines(&store), ["1 Opt-a NM"]);
    assert_eq!(written.shelves.locations.len(), 1);
    store.clear_collection(&Place::Unplaced).unwrap();
    assert_eq!(lines(&store), [""; 0]);
    add(&mut store, &[opt()]);
    let written = store.clear_collection(&Place::Everywhere).unwrap();
    assert_eq!(written.shelves.all, Totals::default());

    for bad in [times(0, opt()), loose(" ")] {
        let error = store.add_to_collection(&bad).unwrap_err();
        assert!(matches!(error, StoreError::Invalid(_)));
    }
}

fn unknown_ids_change_nothing(file: &File) {
    let mut store = file.store();
    let case = place(&mut store, "Caixa");
    let known = add(&mut store, &[opt()]).remove(0);
    let ids = [known, CollectionCardId("nenhum".into())];
    let nowhere = LocationId("nenhum".into());
    let before = lines(&store);
    let results = [
        store.move_collection(&ids, Some(&case)),
        store.move_collection(&ids[..1], Some(&nowhere)),
        store.set_collection_proxy(&ids, true),
        store.set_for_trade(&ids, true),
        store.remove_from_collection(&ids),
        store.set_collection_quantity(&ids[1], 1),
        store.edit_collection(&[edit(&ids[1])]),
        store.add_to_collection(&at(&nowhere, opt())),
        store.clear_collection(&Place::Location(nowhere.clone())),
        store.delete_location(&nowhere),
    ];
    for result in results {
        assert_eq!(result, Err(StoreError::NotFound));
    }
    let place = Place::Location(nowhere.clone());
    assert_eq!(store.collection_cards(&place), Err(StoreError::NotFound));
    let withdrawn = store.withdraw(&[], &place, false);
    assert_eq!(withdrawn, Err(StoreError::NotFound));
    let renamed = store.rename_location(&nowhere, "Outro");
    assert_eq!(renamed, Err(StoreError::NotFound));
    let covered = store.set_location_cover(&nowhere, None);
    assert_eq!(covered, Err(StoreError::NotFound));
    let ordered = store.reorder_locations(&[nowhere]);
    assert_eq!(ordered, Err(StoreError::NotFound));
    assert_eq!(lines(&store), before);
}

fn take(name: &str, quantity: u32) -> Withdrawal {
    Withdrawal {
        card: named(name),
        printing_id: None,
        quantity,
    }
}

fn withdrawing(file: &File) {
    let mut store = file.store();
    let case = place(&mut store, "Caixa");
    let cards = [
        as_proxy(times(5, opt())),
        foil(opt()),
        times(2, opt()),
        at(&case, new(printing("Opt", "b"))),
    ];
    let ids = add(&mut store, &cards);
    // A lista pode citar a carta duas vezes: a segunda acha o que a primeira deixou.
    let asked = [take("opt", 1), take("Opt", 2), take("Negate", 3)];
    let done = store.withdraw(&asked, &Place::Unplaced, false).unwrap();
    let summary: Vec<_> = done
        .lines
        .iter()
        .map(|line| {
            let taken = line.taken.iter();
            let taken = taken.map(|taken| (&taken.card.id, taken.quantity));
            (taken.collect::<Vec<_>>(), line.missing)
        })
        .collect();
    assert_eq!(
        summary,
        [
            (vec![(&ids[2], 1)], 0),
            (vec![(&ids[2], 1), (&ids[1], 1)], 0),
            (vec![], 3),
        ]
    );
    assert_eq!(done.written.changed, []);
    assert_eq!(done.written.removed, [ids[2].clone(), ids[1].clone()]);
    assert_eq!(lines(&store), ["5 Opt-a NM proxy", "1 Opt-b NM Caixa"]);

    // Só a impressão pedida.
    let only = Withdrawal {
        printing_id: Some("Opt-a".to_owned()),
        ..take("Opt", 1)
    };
    let done = store.withdraw(&[only], &Place::Everywhere, false).unwrap();
    assert_eq!(done.lines[0].missing, 1);
    // De todos os locais; as proxies só se pedidas, e depois das reais.
    let done = store
        .withdraw(&[take("Opt", 9)], &Place::Everywhere, false)
        .unwrap();
    assert_eq!((done.lines[0].taken.len(), done.lines[0].missing), (1, 8));
    add(&mut store, &[opt()]);
    let done = store
        .withdraw(&[take("Opt", 3)], &Place::Everywhere, true)
        .unwrap();
    assert!(!done.lines[0].taken[0].card.proxy);
    assert_eq!(done.lines[0].missing, 0);
    assert_eq!(lines(&store), ["3 Opt-a NM proxy"]);
}

/// A inglesa e a portuguesa da mesma edição são versões diferentes: cada uma na linha dela.
fn each_language_has_its_line(file: &File) {
    let mut store = file.store();
    let portuguese = Printing {
        id: "Opt-a-pt".to_owned(),
        lang: "pt".to_owned(),
        printed_name: Some("Optar".to_owned()),
        ..printing("Opt", "a")
    };
    let cards = [new(printing("Opt", "a")), new(portuguese)];
    add(&mut store, &cards);
    add(&mut store, &cards);
    assert_eq!(lines(&store), ["2 Opt-a NM", "2 Opt-a-pt NM"]);
}

/// Duas cartas com o mesmo nome impresso: tirar pelo nome não escolhe uma.
fn withdrawing_by_name(file: &File) {
    let mut store = file.store();
    let printed = |name: &str| Printing {
        printed_name: Some("Negar".to_owned()),
        ..printing(name, "pt")
    };
    add(
        &mut store,
        &[new(printed("Negate")), new(printed("Cancel"))],
    );
    let done = store
        .withdraw(&[take("Negar", 1)], &Place::Everywhere, false)
        .unwrap();
    assert_eq!(done.lines[0].missing, 1);
    let sure = Withdrawal {
        card: CardRef {
            name: "Negar".to_owned(),
            oracle_id: Some("oracle-Cancel".to_owned()),
        },
        ..take("", 1)
    };
    store.withdraw(&[sure], &Place::Everywhere, false).unwrap();
    assert_eq!(lines(&store), ["1 Negate-pt NM"]);
    // Pelo nome em inglês não há dúvida.
    store
        .withdraw(&[take("Negate", 1)], &Place::Everywhere, false)
        .unwrap();
    assert_eq!(lines(&store), [""; 0]);
}

/// Um deck com estas cartas.
fn deck(store: &mut Store, name: &str, cards: &[NewDeckCard]) -> DeckId {
    let deck = store.create_deck(name, None).unwrap().id;
    for card in cards {
        store.add_card(&deck, card).unwrap();
    }
    deck
}

fn copies(quantity: u32, zone: CardZone, proxy: bool, card: NewDeckCard) -> NewDeckCard {
    NewDeckCard {
        quantity,
        zone,
        proxy,
        ..card
    }
}

fn where_cards_are(file: &File) {
    let mut store = file.store();
    let case = place(&mut store, "Caixa");
    let other = || card(printing("Opt", "b"));
    let cards = [
        card(printing("Opt", "a")),
        copies(2, CardZone::Main, false, other()),
        copies(1, CardZone::Side, true, other()),
        card(printing("Negate", "a")),
    ];
    let one = deck(&mut store, "Um", &cards);
    let gone = deck(&mut store, "Apagado", &cards);
    store.delete_deck(&gone).unwrap();
    let mine = [
        opt(),
        at(&case, opt()),
        at(&case, new(printing("Opt", "b"))),
    ];
    add(&mut store, &mine);

    let found = store.find_cards(&[named("Karn"), named("opt")]).unwrap();
    assert_eq!(found[0].card, named("Karn"));
    assert_eq!(
        (&found[0].decks[..], &found[0].locations[..]),
        (&[][..], &[][..])
    );
    let opt = &found[1];
    let decks: Vec<_> = opt
        .decks
        .iter()
        .map(|it| (&it.deck, it.zone, it.proxy, it.quantity))
        .collect();
    assert_eq!(
        decks,
        [
            (&one, CardZone::Main, false, 3),
            (&one, CardZone::Side, true, 1)
        ]
    );
    let locations: Vec<_> = opt
        .locations
        .iter()
        .map(|it| (it.location.as_ref(), it.proxy, it.quantity))
        .collect();
    assert_eq!(locations, [(None, false, 1), (Some(&case), false, 2)]);
}

fn copies_for_a_deck(file: &File) {
    let mut store = file.store();
    let cards = [
        card(printing("Opt", "a")),
        copies(1, CardZone::Side, false, card(printing("Opt", "b"))),
        card(printing("Negate", "a")),
        pending("opt"),
    ];
    let id = deck(&mut store, "Um", &cards);
    let mine = [
        times(3, new(printing("Opt", "c"))),
        as_proxy(times(9, new(printing("Negate", "a")))),
        new(printing("Karn", "a")),
    ];
    add(&mut store, &mine);
    let copies = store.deck_copies(&id).unwrap();
    let lines = store.read_deck(&id).unwrap().cards;
    let ids = |found: &[_]| found.len();
    assert_eq!(ids(&copies), lines.len());
    assert!(
        copies
            .iter()
            .zip(&lines)
            .all(|(one, line)| one.card == line.id)
    );
    let counts: Vec<u64> = copies.iter().map(|one| one.copies).collect();
    assert_eq!(counts, [3, 3, 0, 3]);
    let nowhere = store.deck_copies(&DeckId("nenhum".into()));
    assert_eq!(nowhere, Err(StoreError::NotFound));
}

fn counts(found: &CardUse) -> (u64, u64, u64, u64) {
    (
        found.owned(),
        found.used(),
        found.proxies(),
        found.missing(),
    )
}

fn use_against_ownership(file: &File) {
    let mut store = file.store();
    let plains = Printing {
        type_line: "Basic Land".to_owned(),
        ..printing("Plains", "a")
    };
    let cards = [
        copies(2, CardZone::Main, false, card(printing("Opt", "a"))),
        copies(1, CardZone::Side, true, card(printing("Opt", "a"))),
        copies(4, CardZone::Maybe, false, card(printing("Opt", "b"))),
        copies(9, CardZone::Main, false, card(plains)),
        pending("Ilha"),
        pending("Solta"),
    ];
    deck(&mut store, "Um", &cards);
    let ghost = deck(&mut store, "Virtual", &cards[..1]);
    let only = card(printing("Karn", "a"));
    store.add_card(&ghost, &only).unwrap();
    store
        .update_deck(&ghost, &DeckChange::Virtual(true))
        .unwrap();
    add(&mut store, &[times(5, opt()), as_proxy(times(9, opt()))]);
    add(&mut store, &[new(printing("Negate", "a"))]);

    let usage = store.card_usage().unwrap();
    let names: Vec<_> = usage.iter().map(|found| &*found.card.name).collect();
    // Sem básicos, e sem a carta que nenhum deck tem.
    assert_eq!(names, ["Karn", "Opt", "Solta"]);
    // 5 na coleção e 2 no deck, que cobrem as 2 do virtual; falta a que é proxy.
    assert_eq!(counts(&usage[1]), (7, 2, 1, 1));
    // O virtual pede a carta que não existe.
    assert_eq!(counts(&usage[0]), (0, 0, 0, 1));
    assert_eq!(usage[0].requested(), 1);
    // Pedir não reserva: com 6 pedidas e 5 livres, falta mais uma, e o deck físico
    // continua com as dele.
    let more = copies(4, CardZone::Side, false, card(printing("Opt", "b")));
    store.add_card(&ghost, &more).unwrap();
    let usage = store.card_usage().unwrap();
    assert_eq!(counts(&usage[1]), (7, 2, 1, 2));
}

fn shared_between_decks(file: &File) {
    let mut store = file.store();
    for name in ["Um", "Dois", "Três"] {
        deck(&mut store, name, &[card(printing("Opt", "a"))]);
    }
    let usage = |store: &Store| counts(&store.card_usage().unwrap()[0]);
    assert_eq!(usage(&store), (3, 3, 0, 0));
    // A mesma cópia serve aos três.
    let found = store.set_shared(&named("Opt"), Some(1)).unwrap();
    assert_eq!((found.shared, counts(&found)), (Some(1), (1, 3, 0, 2)));
    add(&mut store, &[opt()]);
    assert_eq!(usage(&store), (2, 3, 0, 1));
    store.set_shared(&named("OPT"), Some(4)).unwrap();
    assert_eq!(usage(&store), (5, 3, 0, 0));
    let conn = store.into_connection();
    let sql = "SELECT COUNT(*) FROM shared_cards";
    let rows: u32 = conn.query_row(sql, [], |row| row.get(0)).unwrap();
    assert_eq!(rows, 1, "a mesma linha muda");
    let mut store = Store::new(conn).unwrap();
    assert_eq!(store.set_shared(&named("Opt"), None).unwrap().shared, None);
    assert_eq!(usage(&store), (4, 3, 0, 0));
    let error = store.set_shared(&named(" "), Some(1)).unwrap_err();
    assert!(matches!(error, StoreError::Invalid(_)));
}

/// A carta marcada só pelo nome é a mesma depois de ganhar edição.
fn a_shared_card_that_gets_known(file: &File) {
    let mut store = file.store();
    let id = deck(&mut store, "Um", &[pending("Opt")]);
    store.set_shared(&named("Opt"), Some(2)).unwrap();
    store.add_card(&id, &card(printing("Opt", "a"))).unwrap();
    let usage = store.card_usage().unwrap();
    assert_eq!(usage.len(), 1);
    assert_eq!(usage[0].shared, Some(2));
    let known = CardRef {
        oracle_id: Some("oracle-Opt".to_owned()),
        ..named("Opt")
    };
    store.set_shared(&known, Some(3)).unwrap();
    let conn = store.into_connection();
    let sql = "SELECT oracle_id, quantity FROM shared_cards WHERE deleted_at IS NULL";
    let read = |row: &rusqlite::Row<'_>| Ok((row.get(0)?, row.get(1)?));
    let rows: (String, u32) = conn.query_row(sql, [], read).unwrap();
    assert_eq!(rows, ("oracle-Opt".to_owned(), 3));
}

/// O nome acha a carta como na importação de lista.
fn names_without_edition(file: &File) {
    let mut store = file.store();
    let two_faces = Printing {
        printed_name: Some("Fogo // Gelo".to_owned()),
        ..printing("Fire // Ice", "pt")
    };
    let copies = |store: &Store, name: &str| {
        let found = store.find_cards(&[named(name)]).unwrap();
        found[0].in_collection()
    };
    let cards = [
        new(two_faces),
        loose("Ice"),
        loose("Fogo // Gelo"),
        loose("Zelo"),
    ];
    add(&mut store, &cards);
    for (name, wanted) in [("Fire // Ice", 3), ("Fogo", 3), ("Zelo", 1), ("Nada", 0)] {
        assert_eq!(copies(&store, name), wanted, "{name}");
    }
    assert_eq!(store.shelves().unwrap().all.cards, 2);
    // O nome inteiro em inglês de uma linha ganha da face.
    let shown = NewCollectionCard {
        name: "Gelado".to_owned(),
        ..new(printing("Ice", "a"))
    };
    add(&mut store, &[shown]);
    assert_eq!(copies(&store, "Ice"), 2);
    assert_eq!(copies(&store, "Fire // Ice"), 2);
    // A face de uma carta sem edição também serve.
    add(&mut store, &[loose("Vida // Morte"), loose("Morte")]);
    assert_eq!(copies(&store, "Vida // Morte"), 2);
    // Com duas donas, fica à parte.
    add(&mut store, &[new(printing("Morte // Fim", "a"))]);
    assert_eq!(copies(&store, "Morte"), 1);
    assert_eq!(copies(&store, "Vida // Morte"), 1);
}

/// Os dados novos de uma impressão chegam às linhas que já a usavam.
fn new_printing_data(file: &File) {
    let mut store = file.store();
    let case = place(&mut store, "Caixa");
    let ids = add(&mut store, &[opt(), at(&case, opt())]);
    let fresh = Printing {
        oracle_id: "oracle-novo".to_owned(),
        ..printing("Opt", "a")
    };
    let written = store.add_to_collection(&foil(new(fresh.clone()))).unwrap();
    assert_eq!(written.changed.len(), 3);
    for card in &written.changed {
        assert_eq!(card.printing.as_ref(), Some(&fresh));
        assert_eq!(card.oracle_id.as_deref(), Some("oracle-novo"));
    }
    assert!(
        ids.iter()
            .all(|id| written.changed.iter().any(|card| card.id == *id))
    );
}

/// O Scryfall troca o `oracle_id`: a marca de usada em múltiplos decks vai junto.
fn a_shared_card_and_a_new_oracle_id(file: &File) {
    let mut store = file.store();
    let opt = |edition, oracle: &str| Printing {
        oracle_id: oracle.to_owned(),
        ..printing("Opt", edition)
    };
    let known = |oracle: &str| CardRef {
        oracle_id: Some(oracle.to_owned()),
        ..named("Opt")
    };
    let four = |printing| NewDeckCard {
        quantity: 4,
        ..card(printing)
    };
    for name in ["Um", "Dois"] {
        deck(&mut store, name, &[four(opt("a", "velho"))]);
    }
    // Uma impressão que nenhuma linha usa fica com o `oracle_id` velho.
    let other = deck(&mut store, "Três", &[card(opt("b", "velho"))]);
    store.clear_deck(&other).unwrap();
    let before = store.set_shared(&known("velho"), Some(4)).unwrap();
    assert_eq!(before.shared, Some(4));
    add(&mut store, &[new(opt("a", "novo"))]);
    let after = store.find_cards(&[known("novo")]).unwrap().remove(0);
    assert_eq!(after.shared, Some(4));
    // Só a que acabou de entrar na coleção deixa de faltar.
    assert_eq!((before.missing(), after.missing()), (4, 3));

    // As duas marcadas viram uma, com a quantidade maior.
    store.set_shared(&known("outro"), Some(7)).unwrap();
    add(&mut store, &[new(opt("a", "outro"))]);
    let found = store.find_cards(&[known("outro"), known("novo")]).unwrap();
    assert_eq!([found[0].shared, found[1].shared], [Some(7), None]);
}

/// A linha de um deck apagado não segura a marca no `oracle_id` velho.
fn a_shared_card_and_a_deleted_deck(file: &File) {
    let mut store = file.store();
    let opt = |edition, oracle: &str| Printing {
        oracle_id: oracle.to_owned(),
        ..printing("Opt", edition)
    };
    let known = |oracle: &str| CardRef {
        oracle_id: Some(oracle.to_owned()),
        ..named("Opt")
    };
    deck(&mut store, "Um", &[card(opt("a", "velho"))]);
    let gone = deck(&mut store, "Dois", &[card(opt("b", "velho"))]);
    store.delete_deck(&gone).unwrap();
    store.set_shared(&known("velho"), Some(4)).unwrap();
    add(&mut store, &[new(opt("a", "novo"))]);
    let found = store.find_cards(&[known("velho"), known("novo")]).unwrap();
    assert_eq!([found[0].shared, found[1].shared], [None, Some(4)]);
}

/// A impressão que uma mudança traz vale para as linhas das outras.
fn editing_with_a_new_oracle_id(file: &File) {
    let mut store = file.store();
    let ids = add(&mut store, &[opt(), foil(opt())]);
    let edit = |at: usize, finish, printing| CollectionEdit {
        card: ids[at].clone(),
        printing,
        name: None,
        finish: Some(finish),
        condition: None,
    };
    let fresh = Printing {
        oracle_id: "oracle-novo".to_owned(),
        ..printing("Opt", "a")
    };
    let edits = [
        edit(0, CardFinish::Etched, None),
        edit(1, CardFinish::Foil, Some(fresh)),
    ];
    let written = store.edit_collection(&edits).unwrap();
    assert_eq!(written.changed.len(), 2);
    for card in written.changed {
        assert_eq!(card.oracle_id.as_deref(), Some("oracle-novo"));
    }
}

fn the_cover_of_each_part(file: &File) {
    let mut store = file.store();
    let costs = |cost: f64, name: &str| Printing {
        mana_value: cost,
        ..printing(name, "a")
    };
    let case = place(&mut store, "Caixa");
    place(&mut store, "Vazia");
    assert_eq!(store.shelves().unwrap().all_priciest, None);
    let cards = [
        new(costs(3.0, "Primeira")),
        new(costs(3.0, "Empate")),
        new(costs(1.0, "Barata")),
        at(&case, new(costs(2.0, "Outra"))),
        at(&case, as_proxy(new(costs(7.0, "Cara")))),
        loose("Sem edição"),
    ];
    let ids = add(&mut store, &cards);
    let covers = |store: &Store| {
        let shelves = store.shelves().unwrap();
        let mut all: Vec<_> = shelves.locations.into_iter().map(|l| l.priciest).collect();
        all.extend([shelves.unplaced_priciest, shelves.all_priciest]);
        let all = all.into_iter().map(Option::unwrap_or_default);
        all.collect::<Vec<_>>().join(" ")
    };
    assert_eq!(covers(&store), "Cara-a  Primeira-a Cara-a");
    store
        .remove_from_collection(&[ids[4].clone(), ids[0].clone()])
        .unwrap();
    assert_eq!(covers(&store), "Outra-a  Empate-a Empate-a");
}

/// "Opt: 1 Virtual virtual, 2 Um | linhas 0 1 | dúvida 2", com as linhas pela posição.
fn describe(card: &CardInDecks, ids: &[CollectionCardId]) -> String {
    let decks = card.decks.iter().map(|uses| {
        let kind = if uses.is_virtual { " virtual" } else { "" };
        let zone = if uses.zone == CardZone::Maybe {
            " talvez"
        } else {
            ""
        };
        format!("{} {}{kind}{zone}", uses.quantity, uses.deck_name)
    });
    let decks: Vec<_> = decks.collect();
    let places = |lines: &[CollectionCardId]| {
        let at = |id| ids.iter().position(|other| other == id).unwrap();
        let places = lines.iter().map(|id| format!(" {}", at(id)));
        places.collect::<String>()
    };
    let (lines, doubts) = (places(&card.lines), places(&card.doubtful));
    format!(
        "{}: {} | linhas{lines} | dúvida{doubts}",
        card.card.name,
        decks.join(", ")
    )
}

fn which_decks_have_each_card(file: &File) {
    let mut store = file.store();
    let plains = printing("Plains", "a");
    let one = [
        copies(2, CardZone::Main, false, card(printing("Opt", "a"))),
        copies(9, CardZone::Main, false, card(plains.clone())),
        copies(1, CardZone::Maybe, false, card(printing("Karn", "a"))),
        pending("Só no deck"),
    ];
    deck(&mut store, "Um", &one);
    let ghost = deck(&mut store, "Virtual", &[card(printing("Opt", "b"))]);
    let change = DeckChange::Virtual(true);
    store.update_deck(&ghost, &change).unwrap();
    let cards = [
        new(printing("Opt", "c")),
        // Sem edição, é a mesma carta pelo nome.
        loose("opt"),
        new(plains),
        new(printing("Karn", "b")),
        new(printing("Livre", "a")),
    ];
    let ids = add(&mut store, &cards);
    let found = store.in_decks().unwrap();
    let shown: Vec<_> = found.iter().map(|card| describe(card, &ids)).collect();
    assert_eq!(
        shown,
        [
            "Karn: 1 Um talvez | linhas 3 | dúvida",
            "Opt: 1 Virtual virtual, 2 Um | linhas 0 1 | dúvida",
            "Plains: 9 Um | linhas 2 | dúvida",
            "Só no deck: 1 Um | linhas | dúvida",
        ]
    );
    // A do primeiro deck da lista.
    assert_eq!(found[1].printing, Some(printing("Opt", "b")));
    // A mesma impressão, sem ficha e com outro nome, é a mesma carta.
    drop(store);
    let mut store = file.store();
    let id = printing("Opt", "a").id;
    let list = [from_csv(loose("Optar"), Some(&id))];
    let import = ImportId("csv".to_owned());
    let CsvAnswer::Ask(question) = store.import_csv(&import, &list, None).unwrap() else {
        panic!("sem pergunta");
    };
    let yes = Some(&question.confirmation);
    let CsvAnswer::Done(done) = store.import_csv(&import, &list, yes).unwrap() else {
        panic!("sem importar");
    };
    let new = done.written.changed[0].id.clone();
    let found = store.in_decks().unwrap();
    assert_eq!(found[1].lines.last(), Some(&new));
    assert!(found.iter().all(|card| card.doubtful.is_empty()));
    store.remove_from_collection(&[new]).unwrap();
    // O maybeboard e o virtual não contam.
    let totals = |copies, cards| DeckTotals {
        copies,
        proxies: 0,
        cards,
    };
    assert_eq!(deck_totals(&found), totals(12, 3));
    // O total da coleção não leva as dos decks.
    assert_eq!(store.shelves().unwrap().all.copies, 5);
    store.set_shared(&named("Opt"), Some(1)).unwrap();
    assert_eq!(deck_totals(&store.in_decks().unwrap()), totals(11, 3));
}

/// Um nome que serve a duas cartas não escolhe nenhuma, e também não some.
fn a_doubt_is_told(file: &File) {
    let mut store = file.store();
    let named_like = |name: &str, printed: &str| Printing {
        printed_name: Some(printed.to_owned()),
        ..printing(name, "pt")
    };
    let cards = [
        card(named_like("Thunderbolt", "Relâmpago")),
        card(printing("Outra", "a")),
    ];
    deck(&mut store, "Um", &cards);
    let ids = add(
        &mut store,
        &[
            new(named_like("Lightning Bolt", "Relâmpago")),
            loose("Relampago"),
            new(printing("Outra", "a")),
        ],
    );
    let shown = |store: &Store| -> Vec<String> {
        let found = store.in_decks().unwrap();
        found.iter().map(|card| describe(card, &ids)).collect()
    };
    assert_eq!(
        shown(&store),
        [
            "Outra: 1 Um | linhas 2 | dúvida",
            "Thunderbolt: 1 Um | linhas | dúvida 1",
        ]
    );
    // Agora a dúvida é do deck: o nome dele pode ser o da carta que está na coleção.
    deck(&mut store, "Dois", &[pending("Relâmpago")]);
    assert_eq!(
        shown(&store),
        [
            "Outra: 1 Um | linhas 2 | dúvida",
            "Relâmpago: 1 Dois | linhas 1 | dúvida 0",
            "Thunderbolt: 1 Um | linhas | dúvida 1",
        ]
    );
}

fn from_csv(card: NewCollectionCard, id: Option<&str>) -> CsvCard {
    CsvCard {
        card,
        printing_id: id.map(str::to_owned),
    }
}

fn a_csv_asks_before_it_doubles(file: &File) {
    let mut store = file.store();
    let list = [
        from_csv(times(2, opt()), None),
        from_csv(foil(opt()), None),
        from_csv(loose(" "), None),
    ];
    let id = |name: &str| ImportId(name.to_owned());
    // Vazia, entra direto. A mesma importação de novo não soma.
    for is_repeated in [false, true] {
        let answer = store.import_csv(&id("um"), &list, None).unwrap();
        let CsvAnswer::Done(done) = answer else {
            panic!("{answer:?}");
        };
        assert_eq!(done.is_repeated, is_repeated);
        assert!(matches!(done.lines[2], ImportedLine::Refused(_)));
        assert_eq!(lines(&store), ["2 Opt-a NM", "1 Opt-a NM foil"]);
    }
    let ask = |store: &mut Store, list: &[CsvCard], yes: Option<_>| {
        let answer = store.import_csv(&id("dois"), list, yes.as_ref()).unwrap();
        let CsvAnswer::Ask(question) = answer else {
            panic!("{answer:?}");
        };
        question
    };
    let first = ask(&mut store, &list, None);
    assert_eq!(
        (first.new.collection_lines, first.new.collection_copies),
        (2, 3)
    );
    assert_eq!(first.is_here.collection_copies, 3);
    assert_eq!(lines(&store).len(), 2);
    // O sim é para este arquivo, e para a coleção como estava.
    let yes = Some(first.confirmation.clone());
    ask(&mut store, &list[..1], yes.clone());
    add(&mut store, &[new(printing("Karn", "a"))]);
    let again = ask(&mut store, &list, yes);
    let yes = Some(&again.confirmation);
    let done = store.import_csv(&id("dois"), &list, yes).unwrap();
    assert!(matches!(done, CsvAnswer::Done(_)));
    assert_eq!(
        lines(&store),
        ["4 Opt-a NM", "2 Opt-a NM foil", "1 Karn-a NM"]
    );
}

fn asked(store: &mut Store, list: &[CsvCard]) -> CsvQuestion {
    let id = ImportId("pergunta".into());
    match store.import_csv(&id, list, None).unwrap() {
        CsvAnswer::Ask(question) => question,
        CsvAnswer::Done(done) => panic!("entrou sem perguntar: {done:?}"),
    }
}

/// Repetir o arquivo em outro local também dobra a coleção.
fn a_csv_counts_the_card_in_any_place(file: &File) {
    let mut store = file.store();
    let (case, binder) = (place(&mut store, "Caixa"), place(&mut store, "Fichário"));
    let cards = [times(2, opt()), foil(opt()), times(3, loose("Ponder"))];
    let here = |to: Option<&LocationId>, change: fn(NewCollectionCard) -> NewCollectionCard| {
        let list = cards.iter().map(|card| {
            let card = NewCollectionCard {
                location: to.cloned(),
                ..card.clone()
            };
            from_csv(change(card), None)
        });
        list.collect::<Vec<_>>()
    };
    let same = |card| card;
    for card in here(Some(&case), same) {
        store.add_to_collection(&card.card).unwrap();
    }
    let count = |store: &mut Store, list: &[CsvCard]| {
        let is_here = asked(store, list).is_here;
        (is_here.collection_lines, is_here.collection_copies)
    };
    for to in [Some(&case), Some(&binder), None] {
        assert_eq!(count(&mut store, &here(to, same)), (3, 6));
        assert_eq!(count(&mut store, &here(to, for_trade)), (3, 6));
        // Outra condição, e proxy, são outras cartas.
        assert_eq!(count(&mut store, &here(to, worn)), (0, 0));
        assert_eq!(count(&mut store, &here(to, as_proxy)), (0, 0));
        // O acabamento também: a comum já está aqui em foil, com uma cópia, e a etched não está.
        let foils = here(to, foil);
        assert_eq!(count(&mut store, &foils[..1]), (1, 2));
        assert_eq!(count(&mut store, &foils[2..]), (0, 0));
    }
    // Só com o id da impressão, é a mesma. Só com o nome, não se sabe que é.
    let by_id = from_csv(loose("Opt"), Some("Opt-a"));
    assert_eq!(count(&mut store, &[by_id]), (1, 1));
    assert_eq!(count(&mut store, &[from_csv(loose("Opt"), None)]), (0, 0));
    assert_eq!(
        count(&mut store, &[from_csv(loose("PONDER"), None)]),
        (1, 1)
    );
    // A marcada para troca aqui conta para a que vem sem a marca.
    let ids: Vec<_> = all(&store).into_iter().map(|card| card.id).collect();
    store.set_for_trade(&ids, true).unwrap();
    assert_eq!(count(&mut store, &here(None, same)), (3, 6));
    // A que saiu da coleção não conta.
    store.remove_from_collection(&ids).unwrap();
    add(&mut store, &[new(printing("Karn", "a"))]);
    assert_eq!(count(&mut store, &here(None, same)), (0, 0));
}

fn import_csv(store: &mut Store, id: &str, list: &[CsvCard]) -> Imported {
    let id = ImportId(id.into());
    let mut answer = store.import_csv(&id, list, None).unwrap();
    if let CsvAnswer::Ask(question) = answer {
        let yes = Some(&question.confirmation);
        answer = store.import_csv(&id, list, yes).unwrap();
    }
    match answer {
        CsvAnswer::Done(done) => done,
        CsvAnswer::Ask(question) => panic!("perguntou de novo: {question:?}"),
    }
}

fn undoing_an_import(file: &File) {
    let mut store = file.store();
    let case = place(&mut store, "Caixa");
    let ids = add(
        &mut store,
        &[times(4, at(&case, opt())), at(&case, loose("Ponder"))],
    );
    tag(&mut store, &ids[0], "ramp");
    let old = || from_csv(times(2, at(&case, opt())), None);
    let new_line = || from_csv(foil(at(&case, opt())), None);
    let by_name = || from_csv(at(&case, loose("Ponder")), None);
    let refused = || from_csv(loose(" "), None);
    let by_id = || from_csv(at(&case, loose("Karn")), Some("Karn-a"));
    let lists = [
        ("tudo novo", vec![new_line(), by_id()]),
        ("tudo somado", vec![old(), by_name()]),
        ("misturado", vec![old(), new_line(), refused(), by_id()]),
        ("duas vezes", vec![old(), new_line(), old(), new_line()]),
    ];
    let before = all(&store);
    for (name, list) in lists {
        let plain: Vec<_> = list.iter().map(|line| line.card.clone()).collect();
        for way in ["csv", "lista"] {
            let what = format!("{name}, {way}");
            let id = ImportId(what.clone());
            let done = if way == "csv" {
                import_csv(&mut store, &what, &list)
            } else {
                store.import_collection(&id, &plain).unwrap()
            };
            let after = all(&store);
            assert_ne!(after, before, "{what}");
            let undo = undone(done.written);
            let back = store.restore_collection(&undo).unwrap();
            assert_eq!(all(&store), before, "{what}");
            check_answer(&store, &after, &before, &back);
            let again = store.restore_collection(&undo);
            assert_eq!(again, Err(StoreError::CannotUndo), "{what}");
        }
    }
    // Nada entrou: não há o que desfazer.
    assert_eq!(
        import_csv(&mut store, "nada", &[refused()]).written.undo,
        None
    );
    // Alguém mudou uma das linhas, a que nasceu ou a que cresceu.
    let list = [old(), new_line()];
    for (turn, at) in [("a", 0), ("b", 1)] {
        let done = import_csv(&mut store, turn, &list);
        let ImportedLine::Added(id) = &done.lines[at] else {
            panic!("{done:?}");
        };
        let quantity = |store: &Store| {
            let cards = all(store);
            cards.iter().find(|card| card.id == *id).unwrap().quantity
        };
        let was = quantity(&store);
        store.set_collection_quantity(id, was + 1).unwrap();
        let changed = all(&store);
        let undo = undone(done.written);
        let result = store.restore_collection(&undo);
        assert_eq!(result, Err(StoreError::CannotUndo));
        assert_eq!(all(&store), changed);
        store.set_collection_quantity(id, was).unwrap();
        store.restore_collection(&undo).unwrap();
        assert_eq!(all(&store), before);
    }
}

/// A resposta que se perdeu volta com o mesmo desfazer, enquanto ele serve.
fn undoing_an_import_that_was_repeated(file: &File) {
    let mut store = file.store();
    let ids = add(&mut store, &[opt()]);
    let before = all(&store);
    let list = [from_csv(opt(), None), from_csv(foil(opt()), None)];
    let first = import_csv(&mut store, "um", &list);
    let undo = undone(first.written);
    let again = |store: &mut Store| {
        let done = import_csv(store, "um", &list);
        assert!(done.is_repeated);
        assert_eq!(done.lines, first.lines);
        assert_eq!(done.written.changed, []);
        done.written.undo
    };
    assert_eq!(again(&mut store), Some(undo.clone()));
    // Outra gravação, em outra linha, não atrapalha, nem o desfazer é o dela.
    let other = [from_csv(loose("Karn"), None)];
    let other = undone(import_csv(&mut store, "dois", &other).written);
    assert_eq!(again(&mut store), Some(undo.clone()));
    store.restore_collection(&other).unwrap();
    // Uma das linhas mudou: já não serve, até ela voltar.
    store.set_collection_quantity(&ids[0], 9).unwrap();
    assert_eq!(again(&mut store), None);
    store.set_collection_quantity(&ids[0], 2).unwrap();
    assert_eq!(again(&mut store), Some(undo.clone()));
    store.restore_collection(&undo).unwrap();
    assert_eq!(all(&store), before);
    // Desfeita, a mesma importação ainda é a que já entrou. Com outro id, entra de novo.
    assert_eq!(again(&mut store), None);
    assert_eq!(all(&store), before);
    let anew = import_csv(&mut store, "três", &list);
    assert!(!anew.is_repeated);
    assert_eq!(lines(&store), ["2 Opt-a NM", "1 Opt-a NM foil"]);
    // O banco que reabre não lembra.
    let mut store = Store::new(store.into_connection()).unwrap();
    let anew = import_csv(&mut store, "três", &list);
    assert_eq!((anew.is_repeated, anew.written.undo), (true, None));
}

/// Passa do que o banco lembra: entra, e não se desfaz. A gravação de antes continua a valer.
fn undoing_a_big_import(_: &File) {
    let mut store = Store::new(Connection::open_in_memory().unwrap()).unwrap();
    let before = undone(store.add_to_collection(&opt()).unwrap());
    let list = |count: usize| -> Vec<_> {
        (0..count)
            .map(|n| from_csv(loose(&format!("Carta {n}")), None))
            .collect()
    };
    let done = import_csv(&mut store, "grande", &list(50_001));
    assert_eq!((done.lines.len(), done.written.undo), (50_001, None));
    let again = import_csv(&mut store, "grande", &list(50_001));
    assert_eq!((again.is_repeated, again.written.undo), (true, None));
    store.restore_collection(&before).unwrap();
    assert_eq!(all(&store).len(), 50_001);
}

/// O nome de uma mudança, e ela.
type Case<'a> = (&'a str, &'a dyn Fn(&mut Store) -> CollectionWritten);

/// Mudar sem mexer nos totais também faz perguntar de novo: a carta que mudou de local já não é
/// a que dobraria.
fn a_yes_is_for_the_collection_as_it_was(file: &File) {
    let mut store = file.store();
    let case = place(&mut store, "Caixa");
    let from_list = CsvCard {
        card: loose("Ponder"),
        printing_id: Some("Ponder-a".into()),
    };
    let list = [from_csv(times(2, opt()), None), from_list.clone()];
    let id = ImportId("um".into());
    store.import_csv(&id, &[from_list], None).unwrap();
    let ids = add(
        &mut store,
        &[times(2, opt()), times(2, at(&case, worn(opt())))],
    );
    let id = ImportId("dois".into());
    let ask = |store: &mut Store, yes: Option<&ImportConfirmation>| match store
        .import_csv(&id, &list, yes)
        .unwrap()
    {
        CsvAnswer::Ask(question) => question.confirmation,
        CsvAnswer::Done(done) => panic!("entrou sem perguntar: {done:?}"),
    };

    let one = |card: &CollectionCardId| SomeCopies {
        card: card.clone(),
        quantity: 1,
    };
    let to_damaged = CollectionEdit {
        card: ids[1].clone(),
        name: None,
        printing: None,
        finish: None,
        condition: Some(CardCondition::Damaged),
    };
    let changes: [Case<'_>; 8] = [
        ("trocar de lugar", &|store| {
            store.move_collection(&ids[..1], Some(&case)).unwrap();
            store.move_collection(&ids[1..], None).unwrap()
        }),
        ("mover uma cópia", &|store| {
            store.move_collection_copies(&[one(&ids[0])], None).unwrap()
        }),
        ("uma a mais e uma a menos", &|store| {
            let quantity = |id| {
                let cards = all(store);
                cards.iter().find(|card| card.id == id).unwrap().quantity
            };
            let (first, second) = (quantity(ids[0].clone()), quantity(ids[1].clone()));
            store.set_collection_quantity(&ids[0], first + 1).unwrap();
            store.set_collection_quantity(&ids[1], second - 1).unwrap()
        }),
        ("condição", &|store| {
            store
                .edit_collection(std::slice::from_ref(&to_damaged))
                .unwrap()
        }),
        ("proxy", &|store| {
            store.set_collection_proxy(&ids[1..], true).unwrap()
        }),
        ("troca", &|store| {
            store.set_for_trade(&ids[1..], true).unwrap()
        }),
        ("etiqueta", &|store| {
            store
                .tag_collection(&ids[..1], &tagged(&["ramp"], &[]))
                .unwrap()
        }),
        ("mudar e desfazer", &|store| {
            let written = store.set_for_trade(&ids[..1], true).unwrap();
            store.restore_collection(&undone(written)).unwrap()
        }),
    ];
    let mut yes = ask(&mut store, None);
    for (name, change) in changes {
        assert_eq!(ask(&mut store, None), yes, "antes de {name}");
        change(&mut store);
        let next = ask(&mut store, Some(&yes));
        assert_ne!(next, yes, "{name}");
        yes = next;
    }
    // Outro nome para o local: o que está nele já não é igual ao que vem.
    store.rename_location(&case, "Gaveta").unwrap();
    let next = ask(&mut store, Some(&yes));
    // Nem com o banco igual o sim passa para a próxima vez em que ele abre.
    let mut store = Store::new(store.into_connection()).unwrap();
    let yes = ask(&mut store, Some(&next));

    // A ficha que chega não muda a coleção, nem a gravação que falhou.
    store.remember(&[printing("Ponder", "a")]).unwrap();
    let nobody = [CollectionCardId("nenhum".into())];
    let failed = store.move_collection(&[&ids[..1], &nobody].concat(), None);
    assert_eq!(failed, Err(StoreError::NotFound));
    let done = store.import_csv(&id, &list, Some(&yes)).unwrap();
    assert!(matches!(done, CsvAnswer::Done(_)), "{done:?}");
}

/// A mesma impressão é a mesma carta em toda pergunta, com ficha ou só com o id.
fn the_printing_links_the_card(file: &File) {
    let mut store = file.store();
    let lines = [
        card(printing("Opt", "a")),
        card(printing("Negate", "a")),
        pending("Ponder"),
    ];
    let id = deck(&mut store, "Um", &lines);
    let list = [
        from_csv(times(3, loose("Optar")), Some("Opt-a")),
        // Dois nomes da mesma impressão, sem ficha nenhuma.
        from_csv(times(2, loose("Ponder")), Some("Ponder-a")),
        from_csv(foil(loose("Ponderar")), Some("Ponder-a")),
    ];
    let import = ImportId("csv".to_owned());
    store.import_csv(&import, &list, None).unwrap();
    let copies = |store: &Store| -> Vec<u64> {
        let found = store.deck_copies(&id).unwrap();
        found.iter().map(|one| one.copies).collect()
    };
    assert_eq!(copies(&store), [3, 0, 3]);
    let asked = ["Opt", "Optar", "Ponderar", "Negate"].map(named);
    let found = store.find_cards(&asked).unwrap();
    let owned: Vec<_> = found.iter().map(CardUse::in_collection).collect();
    assert_eq!(owned, [3, 3, 3, 0]);
    let shown = store.in_decks().unwrap();
    let lines: Vec<_> = shown
        .iter()
        .map(|c| (&*c.card.name, c.lines.len()))
        .collect();
    assert_eq!(lines, [("Negate", 0), ("Opt", 1), ("Ponder", 2)]);
    // Retirar pelo nome da carta acha a linha que tem outro.
    let taken = store
        .withdraw(&[take("Opt", 1)], &Place::Unplaced, false)
        .unwrap();
    assert_eq!(taken.lines[0].missing, 0);
    // A ficha que chega não muda nada.
    store.remember(&[printing("Ponder", "a")]).unwrap();
    assert_eq!(copies(&store), [2, 0, 3]);
}

/// O id do arquivo entra sem a ficha, na linha que já tem a mesma impressão.
fn a_csv_with_the_printing(file: &File) {
    let mut store = file.store();
    let list = [
        from_csv(loose("Opt"), Some("Opt-a")),
        from_csv(loose("Ponder"), Some("Ponder-a")),
    ];
    add(&mut store, &[opt()]);
    let id = ImportId("um".to_owned());
    let CsvAnswer::Ask(question) = store.import_csv(&id, &list, None).unwrap() else {
        panic!("não perguntou");
    };
    assert_eq!(question.is_here.collection_lines, 1);
    let yes = Some(&question.confirmation);
    store.import_csv(&id, &list, yes).unwrap();
    assert_eq!(lines(&store), ["2 Opt-a NM", "1 Ponder-a NM"]);
    let cards = all(&store);
    assert_eq!(cards[0].oracle_id.as_deref(), Some("oracle-Opt"));
    assert_eq!((&cards[1].oracle_id, &cards[1].printing), (&None, &None));
    store.remember(&[printing("Ponder", "a")]).unwrap();
    assert_eq!(all(&store)[1].printing, Some(printing("Ponder", "a")));
}

/// Impressão ou nome, acabamento, condição, proxy, local e marca de troca.
type Key = (
    String,
    &'static str,
    &'static str,
    bool,
    Option<LocationId>,
    bool,
);

/// As cópias de cada linha.
type Model = BTreeMap<Key, u64>;

fn key(card: &CollectionCard) -> Key {
    let printing = card.printing_id.clone();
    (
        printing.unwrap_or_else(|| format!("nome:{}", card.name.to_lowercase())),
        card.finish.code(),
        card.condition.code(),
        card.proxy,
        card.location.clone(),
        card.for_trade,
    )
}

fn new_key(card: &NewCollectionCard) -> Key {
    let printing = card.printing.as_ref().map(|printing| printing.id.clone());
    (
        printing.unwrap_or_else(|| format!("nome:{}", card.name.to_lowercase())),
        card.finish.code(),
        card.condition.code(),
        card.proxy,
        card.location.clone(),
        card.for_trade,
    )
}

fn put(model: &mut Model, key: Key, copies: u64) {
    *model.entry(key).or_default() += copies;
}

struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % u64::try_from(sides).unwrap()).unwrap()
    }

    fn pick<T: Clone>(&mut self, from: &[T]) -> T {
        from[self.roll(from.len())].clone()
    }

    fn card(&mut self, locations: &[Option<LocationId>]) -> NewCollectionCard {
        let name = self.pick(&["Opt", "Negate"]);
        let base = match self.roll(4) {
            0 => loose(name),
            1 => new(printing(name, "b")),
            _ => new(printing(name, "a")),
        };
        NewCollectionCard {
            location: self.pick(locations),
            quantity: u32::try_from(1 + self.roll(4)).unwrap(),
            finish: self.pick(&[CardFinish::Nonfoil, CardFinish::Foil]),
            condition: self.pick(&[CardCondition::NearMint, CardCondition::HeavilyPlayed]),
            proxy: self.roll(3) == 0,
            for_trade: self.roll(4) == 0,
            ..base
        }
    }

    /// De nenhuma a três linhas.
    fn some(&mut self, cards: &[CollectionCard]) -> Vec<CollectionCard> {
        let count = self.roll(4).min(cards.len());
        let first = self.roll(cards.len().max(1));
        cards
            .iter()
            .cycle()
            .skip(first)
            .take(count)
            .cloned()
            .collect()
    }
}

fn random_writes(_: &File) {
    for seed in 1..=20 {
        let mut store = Store::new(Connection::open_in_memory().unwrap()).unwrap();
        random_run(&mut store, seed);
    }
}

/// As linhas mudadas saem do modelo e voltam com a chave nova.
fn change_lines(model: &mut Model, cards: &[CollectionCard], change: impl Fn(&mut Key, &mut u64)) {
    let gone: Vec<_> = cards
        .iter()
        .map(|card| (key(card), model.remove(&key(card)).unwrap()))
        .collect();
    for (mut key, mut line) in gone {
        change(&mut key, &mut line);
        if line > 0 {
            put(model, key, line);
        }
    }
}

fn check_withdrawn(
    model: &mut Model,
    line: &WithdrawnLine,
    from: Option<&LocationId>,
    proxies: bool,
) {
    let mut out = 0;
    for taken in &line.taken {
        assert!(proxies || !taken.card.proxy);
        assert_eq!(taken.card.location.as_ref(), from);
        *model.get_mut(&key(&taken.card)).unwrap() -= u64::from(taken.quantity);
        out += taken.quantity;
    }
    model.retain(|_, line| *line > 0);
    assert_eq!(out + line.missing, 2);
}

fn move_some(
    store: &mut Store,
    dice: &mut Dice,
    model: &mut Model,
    some: &[CollectionCard],
    locations: &[Option<LocationId>],
) -> CollectionWritten {
    let to = dice.pick(locations);
    let some: Vec<_> = some
        .iter()
        .map(|card| (card, 1 + u32::try_from(dice.roll(3)).unwrap()))
        .map(|(card, wanted)| (card, wanted.min(card.quantity)))
        .collect();
    for (card, quantity) in &some {
        *model.get_mut(&key(card)).unwrap() -= u64::from(*quantity);
        model.retain(|_, line| *line > 0);
        let mut key = key(card);
        key.4.clone_from(&to);
        put(model, key, u64::from(*quantity));
    }
    let copies = some.iter().map(|(card, quantity)| SomeCopies {
        card: card.id.clone(),
        quantity: *quantity,
    });
    let copies: Vec<_> = copies.collect();
    store.move_collection_copies(&copies, to.as_ref()).unwrap()
}

fn edit_some(
    store: &mut Store,
    dice: &mut Dice,
    model: &mut Model,
    some: &[CollectionCard],
) -> CollectionWritten {
    let condition = dice.pick(&[CardCondition::NearMint, CardCondition::Damaged]);
    let finish = dice.pick(&[CardFinish::Nonfoil, CardFinish::Foil]);
    change_lines(model, some, |key, _| {
        (key.1, key.2) = (finish.code(), condition.code());
        key.0 = key
            .0
            .replace("nome:opt", "Opt-a")
            .replace("nome:negate", "Negate-a");
    });
    let edits: Vec<_> = some
        .iter()
        .map(|card| CollectionEdit {
            printing: (card.printing_id.is_none()).then(|| printing(&card.name, "a")),
            finish: Some(finish),
            condition: Some(condition),
            ..edit(&card.id)
        })
        .collect();
    store.edit_collection(&edits).unwrap()
}

fn random_run(store: &mut Store, seed: u64) {
    let mut dice = Dice(seed * 0x9E37_79B9);
    let mut locations = vec![None, Some(place(store, "Um")), Some(place(store, "Dois"))];
    let mut model = Model::new();
    for step in 0..60 {
        let cards = all(store);
        let some = dice.some(&cards);
        let ids: Vec<_> = some.iter().map(|card| card.id.clone()).collect();
        let change = |model: &mut Model, change: &dyn Fn(&mut Key, &mut u64)| {
            change_lines(model, &some, change);
        };
        let total = |cards: &[CollectionCard]| -> u64 {
            cards.iter().map(|card| u64::from(card.quantity)).sum()
        };
        let mut keeps_total = true;
        let written = match dice.roll(10) {
            0 | 1 => {
                keeps_total = false;
                let list: Vec<_> = (0..3).map(|_| dice.card(&locations)).collect();
                let id = ImportId(format!("{step}"));
                let done = store.import_collection(&id, &list).unwrap();
                for card in &list {
                    put(&mut model, new_key(card), card.quantity.into());
                }
                done.written
            }
            2 => {
                let to = dice.pick(&locations);
                change(&mut model, &|key, _| key.4.clone_from(&to));
                store.move_collection(&ids, to.as_ref()).unwrap()
            }
            3 => {
                let proxy = dice.roll(2) == 0;
                change(&mut model, &|key, _| key.3 = proxy);
                store.set_collection_proxy(&ids, proxy).unwrap()
            }
            4 => {
                let trade = dice.roll(2) == 0;
                change(&mut model, &|key, _| key.5 = trade);
                store.set_for_trade(&ids, trade).unwrap()
            }
            5 => edit_some(store, &mut dice, &mut model, &some),
            6 => {
                keeps_total = false;
                change(&mut model, &|_, line| *line = 0);
                store.remove_from_collection(&ids).unwrap()
            }
            8 => move_some(store, &mut dice, &mut model, &some, &locations),
            7 if locations.len() > 1 && dice.roll(6) == 0 => {
                let location = locations.pop().unwrap();
                for (mut key, line) in std::mem::take(&mut model) {
                    if key.4 == location {
                        key.4 = None;
                    }
                    put(&mut model, key, line);
                }
                store.delete_location(&location.unwrap()).unwrap()
            }
            _ => {
                keeps_total = false;
                let (from, proxies) = (dice.pick(&locations), dice.roll(2) == 0);
                let place = from.clone().map_or(Place::Unplaced, Place::Location);
                let asked = take(dice.pick(&["Opt", "Negate"]), 2);
                let done = store.withdraw(&[asked], &place, proxies).unwrap();
                check_withdrawn(&mut model, &done.lines[0], from.as_ref(), proxies);
                done.written
            }
        };
        let after = all(store);
        if keeps_total {
            assert_eq!(total(&cards), total(&after), "semente {seed}, passo {step}");
        }
        let found: Model = after
            .iter()
            .map(|card| (key(card), u64::from(card.quantity)))
            .collect();
        assert_eq!(found, model, "semente {seed}, passo {step}");
        check_answer(store, &cards, &after, &written);
    }
}

/// A tela que aplica a resposta fica igual à que relê.
fn check_answer(
    store: &Store,
    before: &[CollectionCard],
    after: &[CollectionCard],
    written: &CollectionWritten,
) {
    let by_id = |cards: &[CollectionCard]| -> BTreeMap<_, _> {
        let pairs = cards.iter().map(|card| (card.id.clone(), card.clone()));
        pairs.collect()
    };
    let mut screen = by_id(before);
    screen.retain(|id, _| !written.removed.contains(id));
    screen.extend(by_id(&written.changed));
    assert_eq!(screen, by_id(after));
    assert_eq!(written.shelves, store.shelves().unwrap());
    let real = after.iter().filter(|card| !card.proxy);
    let real: u64 = real.map(|card| u64::from(card.quantity)).sum();
    assert_eq!(written.shelves.all.copies, real);
}

fn tagged(put: &[&str], take: &[&str]) -> TagEdit {
    let keys = |keys: &[&str]| keys.iter().map(|key| TagKey((*key).to_owned())).collect();
    TagEdit {
        put: keys(put),
        take: keys(take),
    }
}

fn tag(store: &mut Store, card: &CollectionCardId, key: &str) {
    let card = std::slice::from_ref(card);
    store.tag_collection(card, &tagged(&[key], &[])).unwrap();
}

fn undone(written: CollectionWritten) -> CollectionUndo {
    written.undo.unwrap()
}

/// Uma coleção com linhas que se juntam, etiquetas, proxy, troca e carta sem edição.
fn varied(store: &mut Store) -> (Vec<CollectionCardId>, LocationId) {
    let (case, binder) = (place(store, "Caixa"), place(store, "Fichário"));
    let cards = [
        times(4, opt()),
        times(3, at(&case, opt())),
        times(2, as_proxy(opt())),
        worn(opt()),
        at(&binder, for_trade(opt())),
        times(2, loose("Negate")),
    ];
    let ids = add(store, &cards);
    tag(store, &ids[0], "ramp");
    tag(store, &ids[1], "draw");
    (ids, case)
}

fn part_of(card: &CollectionCardId, quantity: u32) -> CopiesEdit {
    CopiesEdit {
        copies: SomeCopies {
            card: card.clone(),
            quantity,
        },
        printing: None,
        finish: None,
        condition: None,
        proxy: None,
        for_trade: None,
        tags: TagEdit::default(),
    }
}

/// A linha em português, com o nome que a busca grava.
fn optar() -> Printing {
    Printing {
        lang: "pt".to_owned(),
        printed_name: Some("Optar".to_owned()),
        ..printing("Opt", "pt")
    }
}

fn a_new_edition_brings_its_name(file: &File) {
    let mut store = file.store();
    let names = |store: &Store| -> Vec<(String, String, u32)> {
        let cards = all(store).into_iter();
        let names = cards.map(|card| {
            (
                card.name.clone(),
                card.shown_name().to_owned(),
                card.quantity,
            )
        });
        names.collect()
    };
    let name = |saved: &str, shown: &str, copies| (saved.to_owned(), shown.to_owned(), copies);
    for (saved, shown, after) in [
        ("Optar", "Optar", "Opt"),
        ("Opt", "Optar", "Opt"),
        ("Minha Opt", "Minha Opt", "Minha Opt"),
    ] {
        store.clear_collection(&Place::Everywhere).unwrap();
        let card = NewCollectionCard {
            name: saved.to_owned(),
            ..times(3, new(optar()))
        };
        let id = add(&mut store, &[card]).remove(0);
        let before = all(&store);
        assert_eq!(names(&store), [name(saved, shown, 3)]);
        // A mesma edição não é troca.
        let to = |printing| CollectionEdit {
            printing: Some(printing),
            ..edit(&id)
        };
        store.edit_collection(&[to(optar())]).unwrap();
        assert_eq!(all(&store), before);
        let whole = store.edit_collection(&[to(printing("Opt", "a"))]).unwrap();
        assert_eq!(names(&store), [name(after, after, 3)]);
        store.restore_collection(&undone(whole)).unwrap();
        assert_eq!(all(&store), before);
        // O nome dito vale mais.
        let said = CollectionEdit {
            name: Some("Outra".to_owned()),
            ..to(printing("Opt", "a"))
        };
        let said = store.edit_collection(&[said]).unwrap();
        assert_eq!(names(&store), [name("Outra", "Outra", 3)]);
        store.restore_collection(&undone(said)).unwrap();
        // Só uma das cópias.
        let part = CopiesEdit {
            printing: Some(printing("Opt", "a")),
            ..part_of(&id, 1)
        };
        let part = store.edit_collection_copies(&part).unwrap();
        let mut both = names(&store);
        both.sort_by_key(|name| name.2);
        assert_eq!(both, [name(after, after, 1), name(saved, shown, 2)]);
        store.restore_collection(&undone(part)).unwrap();
        assert_eq!(all(&store), before);
    }
    // Sem a ficha de antes, não se sabe de quem é o nome.
    store.clear_collection(&Place::Everywhere).unwrap();
    let id = add(&mut store, &[loose("Optar")]).remove(0);
    let edit = CollectionEdit {
        printing: Some(printing("Opt", "a")),
        ..edit(&id)
    };
    store.edit_collection(&[edit]).unwrap();
    assert_eq!(names(&store), [name("Optar", "Optar", 1)]);
}

fn editing_some_copies(file: &File) {
    let mut store = file.store();
    let ids = add(&mut store, &[times(4, opt()), times(2, worn(opt()))]);
    let mut store = dated(store, "TRUE");
    tag(&mut store, &ids[0], "ramp");
    tag(&mut store, &ids[1], "draw");
    let before = all(&store);
    let tags = |store: &Store| -> Vec<Vec<String>> {
        let tags = |card: CollectionCard| card.tags.into_iter().map(|key| key.0).collect();
        all(store).into_iter().map(tags).collect()
    };
    let mut check = |edit: &CopiesEdit, right: &[&str], tagged: &[&[&str]]| {
        let written = store.edit_collection_copies(edit).unwrap();
        assert_eq!(lines(&store), right);
        assert_eq!(tags(&store), tagged);
        check_answer(&store, &before, &all(&store), &written);
        store.restore_collection(&undone(written)).unwrap();
        assert_eq!(all(&store), before);
    };
    // Para uma linha nova, que leva as etiquetas de onde saiu.
    let both = tagged(&["removal"], &["ramp", "draw"]);
    let apart = CopiesEdit {
        printing: Some(printing("Opt", "b")),
        proxy: Some(true),
        for_trade: Some(true),
        tags: both.clone(),
        ..part_of(&ids[0], 1)
    };
    let right = ["3 Opt-a NM", "2 Opt-a HP", "1 Opt-b NM proxy troca"];
    check(&apart, &right, &[&["ramp"], &["draw"], &["removal"]]);
    // Para a que já há: a etiqueta posta entra, e as dela ficam.
    let joined = CopiesEdit {
        condition: Some(CardCondition::HeavilyPlayed),
        tags: both.clone(),
        ..part_of(&ids[0], 3)
    };
    let right = ["1 Opt-a NM", "5 Opt-a HP"];
    check(&joined, &right, &[&["ramp"], &["draw", "removal"]]);
    // A linha inteira: junta-se, e as etiquetas se somam.
    let whole = CopiesEdit {
        copies: part_of(&ids[0], 4).copies,
        ..joined
    };
    check(&whole, &["6 Opt-a HP"], &[&["draw", "removal"]]);
    let only_tags = CopiesEdit {
        tags: both.clone(),
        ..part_of(&ids[0], 4)
    };
    let same = ["4 Opt-a NM", "2 Opt-a HP"];
    check(&only_tags, &same, &[&["removal"], &["draw"]]);
    check(&part_of(&ids[0], 1), &same, &[&["ramp"], &["draw"]]);

    // Só etiqueta em parte da linha, nenhuma cópia, e cópia que não há.
    let part = CopiesEdit {
        tags: both,
        ..part_of(&ids[0], 1)
    };
    for edit in [part, part_of(&ids[0], 0), part_of(&ids[0], 5)] {
        let result = store.edit_collection_copies(&edit);
        assert!(matches!(result, Err(StoreError::Invalid(_))), "{result:?}");
        assert_eq!(all(&store), before);
    }

    // Sem a ficha, a parte continua com a edição.
    let list = [CsvCard {
        card: times(2, loose("Negate")),
        printing_id: Some("Negate-a".into()),
    }];
    let id = ImportId("um".into());
    let CsvAnswer::Ask(question) = store.import_csv(&id, &list, None).unwrap() else {
        panic!("a coleção já tem cartas");
    };
    let sure = Some(&question.confirmation);
    store.import_csv(&id, &list, sure).unwrap();
    let line = all(&store).remove(2).id;
    let foil = CopiesEdit {
        finish: Some(CardFinish::Foil),
        ..part_of(&line, 1)
    };
    store.edit_collection_copies(&foil).unwrap();
    assert_eq!(lines(&store)[2..], ["1 Negate-a NM", "1 Negate-a NM foil"]);
}

/// As linhas entraram há muito tempo, e no mesmo instante.
fn dated(store: Store, filter: &str) -> Store {
    let conn = store.into_connection();
    let sql = format!("UPDATE collection SET added_at = 1000 WHERE {filter}");
    conn.execute_batch(&sql).unwrap();
    Store::new(conn).unwrap()
}

/// São as mesmas cartas de papel: trocar de caixa não muda quando elas entraram.
fn parted_copies_keep_the_date(file: &File) {
    let mut store = file.store();
    let case = place(&mut store, "Caixa");
    let ids = add(&mut store, &[times(4, opt()), at(&case, worn(opt()))]);
    let mut store = dated(store, "condition = 'NM'");
    let some = SomeCopies {
        card: ids[0].clone(),
        quantity: 1,
    };
    let moved = store.move_collection_copies(&[some], Some(&case)).unwrap();
    let foil = CopiesEdit {
        finish: Some(CardFinish::Foil),
        ..part_of(&ids[0], 1)
    };
    let edited = store.edit_collection_copies(&foil).unwrap();
    for written in [moved, edited] {
        let dates: Vec<_> = written.changed.iter().map(|card| card.added_at).collect();
        assert_eq!(dates, [1000, 1000]);
    }
    // A que já havia fica com a dela.
    let date = |store: &Store| {
        let cards = all(store);
        let card = cards.iter().find(|card| card.id == ids[1]).unwrap();
        (card.quantity, card.added_at)
    };
    let (copies, entered) = date(&store);
    let some = CopiesEdit {
        condition: Some(CardCondition::HeavilyPlayed),
        ..part_of(&ids[0], 1)
    };
    store.edit_collection_copies(&some).unwrap();
    let loose = all(&store)
        .into_iter()
        .find(|card| card.location.is_none() && card.condition == CardCondition::HeavilyPlayed);
    let some = SomeCopies {
        card: loose.unwrap().id,
        quantity: 1,
    };
    store.move_collection_copies(&[some], Some(&case)).unwrap();
    assert_eq!(date(&store), (copies + 1, entered));
}

type Change = fn(&mut Store, &[CollectionCardId], &LocationId) -> CollectionWritten;

/// Cada gravação e o desfazer dela: ids, datas, etiquetas e edição como eram.
fn undoing_each_change(_: &File) {
    let changes: [(&str, Change); 14] = [
        ("somar", |s, _, _| s.add_to_collection(&opt()).unwrap()),
        ("linha nova", |s, _, _| {
            s.add_to_collection(&foil(opt())).unwrap()
        }),
        ("quantidade", |s, ids, _| {
            s.set_collection_quantity(&ids[0], 9).unwrap()
        }),
        ("zero", |s, ids, _| {
            s.set_collection_quantity(&ids[0], 0).unwrap()
        }),
        ("remover", |s, ids, _| {
            s.remove_from_collection(ids).unwrap()
        }),
        ("mover, juntando", |s, ids, to| {
            s.move_collection(ids, Some(to)).unwrap()
        }),
        ("mover parte para linha que há", |s, ids, to| {
            let copies = [SomeCopies {
                card: ids[0].clone(),
                quantity: 1,
            }];
            s.move_collection_copies(&copies, Some(to)).unwrap()
        }),
        ("mover parte para linha nova", |s, ids, to| {
            let copies = [
                SomeCopies {
                    card: ids[2].clone(),
                    quantity: 1,
                },
                SomeCopies {
                    card: ids[1].clone(),
                    quantity: 3,
                },
            ];
            s.move_collection_copies(&copies, Some(to)).unwrap()
        }),
        ("proxy", |s, ids, _| {
            s.set_collection_proxy(ids, true).unwrap()
        }),
        ("troca", |s, ids, _| s.set_for_trade(ids, true).unwrap()),
        ("etiqueta", |s, ids, _| {
            s.tag_collection(ids, &tagged(&["removal"], &["ramp"]))
                .unwrap()
        }),
        ("edição, juntando", |s, ids, _| {
            let change = |card| CollectionEdit {
                printing: Some(printing("Outra", "z")),
                name: Some("Outra".into()),
                condition: Some(CardCondition::NearMint),
                ..edit(card)
            };
            let changes: Vec<_> = ids.iter().map(change).collect();
            s.edit_collection(&changes).unwrap()
        }),
        ("retirar", |s, _, _| {
            s.withdraw(&[take("Opt", 6)], &Place::Everywhere, true)
                .unwrap()
                .written
        }),
        ("nada", |s, ids, _| {
            s.set_collection_quantity(&ids[0], 4).unwrap()
        }),
    ];
    let conn = Connection::open_in_memory().unwrap();
    let mut store = Store::new(conn).unwrap();
    let (ids, to) = varied(&mut store);
    for (name, change) in changes {
        let before = all(&store);
        let written = change(&mut store, &ids, &to);
        let after = all(&store);
        assert_eq!(before == after, name == "nada", "{name}");
        let undo = undone(written);
        assert_eq!(undo.is_empty(), name == "nada", "{name}");
        let back = store.restore_collection(&undo).unwrap();
        assert_eq!(all(&store), before, "{name}");
        assert_eq!(back.undo, None, "{name}");
        check_answer(&store, &after, &before, &back);
        // Só uma vez.
        let again = store.restore_collection(&undo);
        assert_eq!(again, Err(StoreError::CannotUndo), "{name}");
    }
    // O que não se desfaz diz isso.
    let id = ImportId("uma".into());
    let imported = store.import_collection(&id, &[opt()]).unwrap();
    assert!(imported.written.undo.is_some());
    assert_eq!(store.clear_collection(&Place::Unplaced).unwrap().undo, None);
    assert_eq!(store.delete_location(&to).unwrap().undo, None);
}

/// O id, as cópias, as etiquetas, a linha a que se juntou e quando saiu.
type Raw = (String, u32, Option<String>, Option<String>, Option<i64>);

/// A linha juntada volta com as etiquetas dela, e a que a recebeu, sem as que ganhou.
fn undoing_a_join(file: &File) {
    let mut store = file.store();
    let case = place(&mut store, "Caixa");
    let ids = add(&mut store, &[times(4, opt()), times(3, at(&case, opt()))]);
    tag(&mut store, &ids[0], "ramp");
    let moved = store.move_collection(&ids[..1], Some(&case)).unwrap();
    assert_eq!(
        (moved.changed[0].quantity, moved.changed[0].tags.len()),
        (7, 1)
    );
    store.restore_collection(&undone(moved)).unwrap();
    let conn = store.into_connection();
    let sql = "SELECT id, quantity, tags, merged_into, deleted_at FROM collection ORDER BY rowid";
    let mut select = conn.prepare(sql).unwrap();
    let rows = select.query_map([], |row| {
        Ok((
            row.get(0)?,
            row.get(1)?,
            row.get(2)?,
            row.get(3)?,
            row.get(4)?,
        ))
    });
    let rows: Vec<Raw> = rows.unwrap().map(Result::unwrap).collect();
    // A que nunca teve etiqueta volta a não ter lista nenhuma, e não a ter uma vazia.
    let right = [
        (
            ids[0].0.clone(),
            4,
            Some("[\"ramp\"]".to_owned()),
            None,
            None,
        ),
        (ids[1].0.clone(), 3, None, None, None),
    ];
    assert_eq!(rows, right);
}

fn undoing_after_a_change(file: &File) {
    let mut store = file.store();
    let (ids, to) = varied(&mut store);
    let refused = |store: &mut Store, undo: &CollectionUndo, what: &str| {
        let before = all(store);
        let result = store.restore_collection(undo);
        assert_eq!(result, Err(StoreError::CannotUndo), "{what}");
        assert_eq!(all(store), before, "{what}");
    };
    // Uma das linhas mudou.
    let moved = undone(store.move_collection(&ids[..3], Some(&to)).unwrap());
    store.set_collection_quantity(&ids[2], 8).unwrap();
    refused(&mut store, &moved, "quantidade");
    // Voltando ela ao que era, dá.
    store.set_collection_quantity(&ids[2], 2).unwrap();
    store.restore_collection(&moved).unwrap();

    // Outra igual entrou no lugar da que saiu.
    let gone = undone(store.remove_from_collection(&ids[3..4]).unwrap());
    let new = add(&mut store, &[worn(opt())]);
    refused(&mut store, &gone, "outra no lugar");
    store.remove_from_collection(&new).unwrap();
    store.restore_collection(&gone).unwrap();

    // Outra linha não conta.
    let more = undone(store.set_collection_quantity(&ids[0], 5).unwrap());
    store.set_collection_quantity(&ids[1], 5).unwrap();
    store.restore_collection(&more).unwrap();

    // A etiqueta e o local que já não existem não voltam.
    let label = store.create_tag("Minha", None).unwrap().tag.key;
    tag(&mut store, &ids[0], &label.0);
    let gone = undone(store.remove_from_collection(&ids[..1]).unwrap());
    store.delete_tag(&label).unwrap();
    refused(&mut store, &gone, "etiqueta excluída");
    let gone = undone(store.move_collection(&ids[1..2], None).unwrap());
    store.delete_location(&to).unwrap();
    refused(&mut store, &gone, "local excluído");

    // O banco que reabriu não lembra.
    let gone = undone(store.remove_from_collection(&ids[2..3]).unwrap());
    let mut store = Store::new(store.into_connection()).unwrap();
    refused(&mut store, &gone, "reabriu");
}

/// Mudar o que veio criaria cópias.
fn undoing_what_the_bank_did_not_give(file: &File) {
    let mut store = file.store();
    let (ids, to) = varied(&mut store);
    let right = undone(store.move_collection(&ids[..2], Some(&to)).unwrap());
    let before = all(&store);
    let without = |id: &CollectionCardId| {
        let mut undo = right.clone();
        undo.lines.remove(id).unwrap();
        undo
    };
    let mut more = right.clone();
    let line = more.lines.get_mut(&ids[0]).unwrap();
    line.was.as_mut().unwrap().quantity = 40;
    let twice = CollectionUndo {
        writes: [right.writes.clone(), right.writes.clone()].concat(),
        ..right.clone()
    };
    let unnamed = CollectionUndo {
        writes: Vec::new(),
        ..right.clone()
    };
    for undo in [without(&ids[0]), without(&ids[1]), more, twice, unnamed] {
        let result = store.restore_collection(&undo);
        assert!(matches!(result, Err(StoreError::Invalid(_))), "{result:?}");
        assert_eq!(all(&store), before);
    }
    store.restore_collection(&right).unwrap();
}

/// A mesma gravação duas vezes, com outra no meio que devolve a linha ao que era.
fn undoing_a_write_twice(file: &File) {
    let mut store = file.store();
    let (case, binder) = (place(&mut store, "Caixa"), place(&mut store, "Fichário"));
    let ids = add(&mut store, &[times(5, opt()), times(3, at(&case, opt()))]);
    let one = |card: &CollectionCardId| SomeCopies {
        card: card.clone(),
        quantity: 1,
    };
    let first = undone(store.set_collection_quantity(&ids[0], 4).unwrap());
    let second = undone(store.move_collection_copies(&[one(&ids[1])], None).unwrap());
    store
        .move_collection_copies(&[one(&ids[0])], Some(&binder))
        .unwrap();
    let before = all(&store);
    let copies = |store: &Store| store.shelves().unwrap().all.copies;
    assert_eq!(copies(&store), 7);

    let both = first.clone().then(second).unwrap();
    assert_eq!(both.clone().then(first.clone()), Err(first.clone()));
    // O que `then` daria se juntasse.
    let mut twice = both;
    let line = first.lines[&ids[0]].clone();
    twice.lines.insert(ids[0].clone(), line);
    twice.writes.extend(first.writes);
    let result = store.restore_collection(&twice);
    assert!(matches!(result, Err(StoreError::Invalid(_))), "{result:?}");
    assert_eq!(all(&store), before);
    assert_eq!(copies(&store), 7);
}

/// A ficha que chega no meio não conta como mudança, e vale na linha que volta.
fn undoing_and_the_card_data(file: &File) {
    let mut store = file.store();
    let case = place(&mut store, "Caixa");
    let list = [CsvCard {
        card: times(2, loose("Opt")),
        printing_id: Some("Opt-a".into()),
    }];
    let id = ImportId("um".into());
    let done = store.import_csv(&id, &list, None).unwrap();
    assert!(matches!(done, CsvAnswer::Done(_)));
    let line = all(&store).remove(0);
    assert_eq!(
        (line.printing_id.as_deref(), &line.printing),
        (Some("Opt-a"), &None)
    );
    let ids = [line.id.clone()];

    // Sem a ficha, a edição volta mesmo assim.
    let moved = undone(store.move_collection(&ids, Some(&case)).unwrap());
    store.restore_collection(&moved).unwrap();
    assert_eq!(all(&store), std::slice::from_ref(&line));

    for is_removed in [false, true] {
        let undo = undone(if is_removed {
            store.remove_from_collection(&ids).unwrap()
        } else {
            store.move_collection(&ids, Some(&case)).unwrap()
        });
        let sheet = Printing {
            oracle_id: format!("carta-{is_removed}"),
            ..printing("Opt", "a")
        };
        store.remember(std::slice::from_ref(&sheet)).unwrap();
        store.restore_collection(&undo).unwrap();
        let back = all(&store).remove(0);
        assert_eq!(back.printing_id, line.printing_id);
        assert_eq!(back.oracle_id.as_ref(), Some(&sheet.oracle_id));
        assert_eq!((back.printing, back.added_at), (Some(sheet), line.added_at));
    }
}

/// O "- n +" grava a cada toque, e tudo se desfaz de uma vez.
fn undoing_many_taps(file: &File) {
    let mut store = file.store();
    let (ids, _) = varied(&mut store);
    let before = all(&store);
    let mut undo = CollectionUndo::default();
    for copies in 5..305 {
        let written = store.set_collection_quantity(&ids[0], copies).unwrap();
        undo = undo.then(undone(written)).unwrap();
    }
    assert_eq!((undo.lines.len(), undo.writes.len()), (1, 300));
    store.restore_collection(&undo).unwrap();
    assert_eq!(all(&store), before);
}

/// Várias mudanças juntas num desfazer só, e o banco como era.
fn undoing_random_writes(_: &File) {
    for seed in 1..=60 {
        let mut store = Store::new(Connection::open_in_memory().unwrap()).unwrap();
        let mut dice = Dice(seed * 0x9E37_79B9);
        let locations = [
            None,
            Some(place(&mut store, "Um")),
            Some(place(&mut store, "Dois")),
        ];
        let list: Vec<_> = (0..8).map(|_| dice.card(&locations)).collect();
        store
            .import_collection(&ImportId("um".into()), &list)
            .unwrap();
        for round in 0..6 {
            let before = all(&store);
            let mut undo = CollectionUndo::default();
            for _ in 0..=dice.roll(5) {
                let written = change_at_random(&mut store, &mut dice, &locations);
                undo = undo.then(undone(written)).unwrap();
            }
            let after = all(&store);
            let back = store.restore_collection(&undo).unwrap();
            assert_eq!(all(&store), before, "semente {seed}, volta {round}");
            check_answer(&store, &after, &before, &back);
            // Para a próxima não partir sempre do mesmo.
            change_at_random(&mut store, &mut dice, &locations);
        }
    }
}

fn change_at_random(
    store: &mut Store,
    dice: &mut Dice,
    locations: &[Option<LocationId>],
) -> CollectionWritten {
    let some = dice.some(&all(store));
    let ids: Vec<_> = some.iter().map(|card| card.id.clone()).collect();
    let to = dice.pick(locations);
    match dice.roll(10) {
        0 => store.add_to_collection(&dice.card(locations)).unwrap(),
        1 => store.move_collection(&ids, to.as_ref()).unwrap(),
        2 => store.set_collection_proxy(&ids, dice.roll(2) == 0).unwrap(),
        3 => store.set_for_trade(&ids, dice.roll(2) == 0).unwrap(),
        4 => edit_some(store, dice, &mut model_of(store), &some),
        5 => store.remove_from_collection(&ids).unwrap(),
        6 => move_some(store, dice, &mut model_of(store), &some, locations),
        7 => {
            let (put, take) = dice.pick(&[("ramp", "draw"), ("draw", "ramp")]);
            store
                .tag_collection(&ids, &tagged(&[put], &[take]))
                .unwrap()
        }
        8 => {
            let cards = all(store);
            let Some(card) = cards.get(dice.roll(cards.len().max(1))) else {
                return store.add_to_collection(&opt()).unwrap();
            };
            let most = usize::try_from(card.quantity).unwrap();
            let edit = CopiesEdit {
                condition: Some(CardCondition::Damaged),
                proxy: Some(!card.proxy),
                tags: tagged(&["ramp"], &["draw"]),
                ..part_of(&card.id, u32::try_from(1 + dice.roll(most)).unwrap())
            };
            store.edit_collection_copies(&edit).unwrap()
        }
        _ => {
            let asked = [take(dice.pick(&["Opt", "Negate"]), 2)];
            let done = store.withdraw(&asked, &Place::Everywhere, true).unwrap();
            done.written
        }
    }
}

fn model_of(store: &Store) -> Model {
    let cards = all(store);
    let lines = cards.iter().map(|card| (key(card), card.quantity.into()));
    lines.collect()
}

/// O desfazer interrompido em cada um dos passos não deixa nada pela metade, e ainda vale.
fn undoing_that_fails(_: &File) {
    let (mut moved, mut failures) = (false, 0);
    for step in 1.. {
        let mut store = Store::new(Connection::open_in_memory().unwrap()).unwrap();
        let (ids, to) = varied(&mut store);
        let conn = store.into_connection();
        arm(&conn, step);
        let mut store = Store::new(conn).unwrap();
        let Ok(written) = store.move_collection(&ids, Some(&to)) else {
            assert!(!moved);
            continue;
        };
        moved = true;
        let (before, undo) = (all(&store), undone(written));
        if store.restore_collection(&undo).is_ok() {
            break;
        }
        // O banco ainda lembra a gravação: a segunda tentativa falha pelo mesmo motivo.
        let error = store.restore_collection(&undo).unwrap_err().to_string();
        assert!(error.contains("falha provocada"), "{error}");
        assert_eq!(all(&store), before);
        failures += 1;
    }
    assert!(failures >= 8, "só {failures} passos");
}

fn undoing_many_lines(file: &File) {
    let mut store = file.store();
    fill(&mut store, 500);
    let case = place(&mut store, "Caixa");
    // Metade se junta às de lá.
    let ids = first(&store, 500);
    let half: Vec<_> = all(&store).into_iter().step_by(2).collect();
    for card in &half {
        let twin = NewCollectionCard {
            printing: card.printing.clone(),
            ..at(&case, loose(&card.name))
        };
        store.add_to_collection(&twin).unwrap();
    }
    let before = all(&store);
    let start = now_ms();
    let moved = store.move_collection(&ids, Some(&case)).unwrap();
    let middle = now_ms();
    assert_eq!(moved.removed.len(), 250);
    store.restore_collection(&undone(moved)).unwrap();
    let end = now_ms();
    assert_eq!(all(&store), before);
    say(&format!(
        "500 linhas: mover {:.0} ms, desfazer {:.0} ms",
        middle - start,
        end - middle
    ));
}

type Step = fn(&mut Store) -> Result<(), StoreError>;

fn first(store: &Store, count: usize) -> Vec<CollectionCardId> {
    let some = all(store).into_iter().take(count);
    some.map(|card| card.id).collect()
}

fn location(store: &Store, at: usize) -> LocationId {
    store.shelves().unwrap().locations[at].id.clone()
}

/// Todas as gravações, uma depois da outra, com o mínimo de passos de cada uma.
const WRITES: [(&str, u32, Step); 17] = [
    ("criar local", 1, |store| {
        store.create_location("Um").map(drop)
    }),
    ("criar outro", 1, |store| {
        store.create_location("Dois").map(drop)
    }),
    ("importar", 60, |store| {
        let place = location(store, 0);
        let card = |n: usize| new(printing(&format!("Carta {n}"), "a"));
        let list: Vec<_> = (0..20)
            .flat_map(|n| [card(n), at(&place, card(n)), as_proxy(card(n))])
            .collect();
        let id = ImportId("um".into());
        store.import_collection(&id, &list).map(drop)
    }),
    ("adicionar", 2, |store| {
        store.add_to_collection(&opt()).map(drop)
    }),
    ("renomear", 1, |store| {
        store.rename_location(&location(store, 0), "Três").map(drop)
    }),
    ("capa", 1, |store| {
        let place = location(store, 0);
        store.set_location_cover(&place, Some("Opt-a")).map(drop)
    }),
    ("reordenar", 2, |store| {
        store.reorder_locations(&[location(store, 1)])
    }),
    ("mover, juntando", 5, |store| {
        let place = location(store, 1);
        store
            .move_collection(&first(store, 3), Some(&place))
            .map(drop)
    }),
    ("mudar quantidade", 1, |store| {
        let card = store.collection_cards(&Place::Unplaced)?.remove(0);
        store.set_collection_quantity(&card.id, 5).map(drop)
    }),
    ("mover parte", 3, |store| {
        let card = store.collection_cards(&Place::Unplaced)?.remove(0);
        let some = SomeCopies {
            card: card.id,
            quantity: 2,
        };
        let place = location(store, 0);
        store
            .move_collection_copies(&[some], Some(&place))
            .map(drop)
    }),
    ("proxy", 4, |store| {
        store.set_collection_proxy(&first(store, 3), true).map(drop)
    }),
    ("troca", 4, |store| {
        store.set_for_trade(&first(store, 2), true).map(drop)
    }),
    ("editar", 6, |store| {
        let change = |card: &CollectionCardId| CollectionEdit {
            printing: Some(printing("Outra", "z")),
            condition: Some(CardCondition::Damaged),
            ..edit(card)
        };
        let changes: Vec<_> = first(store, 2).iter().map(change).collect();
        store.edit_collection(&changes).map(drop)
    }),
    ("retirar", 4, |store| {
        let asked: Vec<_> = (5..9).map(|n| take(&format!("Carta {n}"), 1)).collect();
        store.withdraw(&asked, &Place::Everywhere, false).map(drop)
    }),
    ("múltiplos decks", 1, |store| {
        store.set_shared(&named("Opt"), Some(1)).map(drop)
    }),
    ("excluir local", 20, |store| {
        store.delete_location(&location(store, 1)).map(drop)
    }),
    ("esvaziar", 20, |store| {
        store.clear_collection(&Place::Everywhere).map(drop)
    }),
];

/// Cada gravação é interrompida em cada um dos seus passos, do primeiro ao
/// último, e só depois entra inteira.
fn failures_change_nothing(file: &File) {
    let mut store = file.store();
    for (name, at_least, write) in WRITES {
        let mut failures = 0;
        loop {
            let conn = store.into_connection();
            arm(&conn, failures + 1);
            let before = dump(&conn);
            let mut armed = Store::new(conn).unwrap();
            let result = write(&mut armed);
            let conn = armed.into_connection();
            let after = dump(&conn);
            store = Store::new(conn).unwrap();
            if result.is_ok() {
                assert!(before != after, "{name}: não gravou nada");
                break;
            }
            let error = result.unwrap_err().to_string();
            assert!(error.contains("falha provocada"), "{name}: {error}");
            assert!(
                before == after,
                "{name}: sobrou algo do passo {}",
                failures + 1
            );
            failures += 1;
        }
        say(&format!("{name}: {failures} passos"));
        assert!(failures >= at_least, "{name}: só {failures} passos");
    }
}

fn clock(name: &str, turns: usize, work: &mut dyn FnMut(usize)) {
    let mut all: Vec<f64> = (0..turns)
        .map(|turn| {
            let start = now_ms();
            work(turn);
            now_ms() - start
        })
        .collect();
    all.sort_by(f64::total_cmp);
    let (middle, worst) = (all[turns / 2], all[turns - 1]);
    say(&format!(
        "{name}: mediana {middle:.0} ms, pior {worst:.0} ms"
    ));
}

/// O que a página paga: o texto que vem do worker, o índice e cada tecla.
fn page_timings(name: &str, store: &Store) {
    let cards = serde_json::to_string(&all(store)).unwrap();
    let decks = serde_json::to_string(&store.in_decks().unwrap()).unwrap();
    let size = |text: &str| text.len() / 1024;
    say(&format!(
        "{name}: mensagens de {} e {} KiB",
        size(&cards),
        size(&decks)
    ));
    clock(&format!("{name}: escrever a mensagem"), 5, &mut |_| {
        serde_json::to_string(&all(store)).unwrap();
    });
    let read = || -> Vec<CollectionCard> { serde_json::from_str(&cards).unwrap() };
    clock(&format!("{name}: ler a mensagem"), 5, &mut |_| {
        read();
    });
    let (cards, decks) = (read(), serde_json::from_str::<Vec<_>>(&decks).unwrap());
    clock(
        &format!("{name}: montar o índice do filtro"),
        5,
        &mut |_| {
            CollectionIndex::new(&cards, Some(&decks));
        },
    );
    let index = CollectionIndex::new(&cards, Some(&decks));
    let mut filter = CollectionFilter::default();
    for search in ["c", "carta 7", "nada disto"] {
        search.clone_into(&mut filter.card.search);
        clock(&format!("{name}: filtrar por {search}"), 10, &mut |_| {
            index.filter(&cards, &filter);
        });
    }
    filter.card.types = vec![TypeGroup::Creature];
    filter.decks = DeckFilter::Free;
    "carta".clone_into(&mut filter.card.search);
    clock(
        &format!("{name}: filtrar com tudo marcado"),
        10,
        &mut |_| {
            index.filter(&cards, &filter);
        },
    );
}

/// `count` cartas diferentes, postas aos poucos: a importação não pode ocupar mais memória do que
/// a leitura que se mede.
fn fill(store: &mut Store, count: usize) {
    let numbers: Vec<_> = (0..count).collect();
    for part in numbers.chunks(1_000) {
        let list: Vec<_> = part
            .iter()
            .map(|n| new(printing(&format!("Carta {n}"), "a")))
            .collect();
        let id = ImportId(format!("{count}, parte {}", part[0]));
        store.import_collection(&id, &list).unwrap();
    }
}

/// O resto de uma leitura, e se ela envelheceu.
fn rest(store: &mut Store, read: u32, most: u32) -> (Vec<CollectionCard>, bool) {
    let mut cards = Vec::new();
    loop {
        let part = store.next_cards(read, most).unwrap();
        cards.extend(part.cards);
        if !part.has_more {
            return (cards, part.is_outdated);
        }
        assert!(!part.is_outdated, "só a última sabe");
    }
}

fn reading_in_parts(file: &File) {
    let mut store = file.store();
    let empty = store.begin_cards(0, &Place::Everywhere, 5).unwrap();
    assert!(empty.cards.is_empty() && !empty.has_more && !empty.is_outdated);
    fill(&mut store, 23);
    let whole = all(&store);
    for most in [1, 5, 22, 23, 24] {
        let first = store.begin_cards(7, &Place::Everywhere, most).unwrap();
        assert_eq!(first.has_more, most < 23, "{most}");
        assert_eq!(first.cards.len(), 23.min(most as usize));
        let mut cards = first.cards;
        if first.has_more {
            let (more, is_outdated) = rest(&mut store, 7, most);
            assert!(!is_outdated, "{most}");
            cards.extend(more);
        }
        assert_eq!(cards, whole, "{most}");
        assert_eq!(store.held_reads(), 0);
    }
    let nowhere = Place::Location(LocationId("nada".into()));
    let error = store.begin_cards(8, &nowhere, 5).unwrap_err();
    assert_eq!((error, store.held_reads()), (StoreError::NotFound, 0));
}

/// Que gravações envelhecem uma leitura. A lista dela é sempre a de antes.
fn a_read_tells_what_changed(file: &File) {
    let mut store = file.store();
    fill(&mut store, 6);
    let deck = store.create_deck("Um", None).unwrap().id;
    let mut check = |what: &str, expected: bool, work: &dyn Fn(&mut Store)| {
        let before = all(&store);
        let first = store.begin_cards(1, &Place::Everywhere, 4).unwrap();
        work(&mut store);
        let (more, is_outdated) = rest(&mut store, 1, 4);
        assert_eq!(is_outdated, expected, "{what}");
        assert_eq!([first.cards, more].concat(), before, "{what}");
    };
    let line = |store: &Store| all(store)[0].id.clone();
    check("nada", false, &|_| {});
    check("quantidade", true, &|store| {
        store.set_collection_quantity(&line(store), 9).unwrap();
    });
    check("carta nova", true, &|store| {
        store
            .add_to_collection(&new(printing("Outra", "a")))
            .unwrap();
    });
    check("carta tirada", true, &|store| {
        store.remove_from_collection(&[line(store)]).unwrap();
    });
    check("local novo", false, &|store| {
        place(store, "Caixa");
    });
    check("mudança de local", true, &|store| {
        let place = place(store, "Caixa");
        store.move_collection(&[line(store)], Some(&place)).unwrap();
    });
    let changed = |name: &str| Printing {
        oracle_text: "outro texto".into(),
        ..printing(name, "a")
    };
    check("ficha de uma linha", true, &|store| {
        store.remember(&[changed("Carta 3")]).unwrap();
    });
    check("a mesma ficha", false, &|store| {
        store.remember(&[changed("Carta 3")]).unwrap();
    });
    check("ficha de fora", false, &|store| {
        store.remember(&[changed("Ninguém")]).unwrap();
    });
    check("deck", false, &|store| {
        store.add_card(&deck, &card(changed("Só no deck"))).unwrap();
    });
    check("gravação desfeita", false, &|store| {
        let lines = [line(store), CollectionCardId("nada".into())];
        store.remove_from_collection(&lines).unwrap_err();
    });
    check("esvaziar", true, &|store| {
        store.clear_collection(&Place::Everywhere).unwrap();
    });
}

fn reads_that_are_dropped(file: &File) {
    let mut store = file.store();
    fill(&mut store, 3_000);
    let begin = |store: &mut Store, read| {
        let part = store.begin_cards(read, &Place::Everywhere, 10).unwrap();
        assert!(part.has_more);
    };
    for read in 1..5 {
        begin(&mut store, read);
    }
    // A primeira andou, e a parada há mais tempo passou a ser a segunda: é ela que a quinta larga.
    let whole = all(&store);
    assert_eq!(store.next_cards(1, 10).unwrap().cards, whole[10..20]);
    begin(&mut store, 5);
    assert_eq!(store.held_reads(), 4);
    assert_eq!(store.next_cards(2, 10), Err(StoreError::ReadDropped));
    assert_eq!(store.next_cards(1, 10).unwrap().cards, whole[20..30]);
    for read in 3..6 {
        assert_eq!(store.next_cards(read, 10).unwrap().cards, whole[10..20]);
    }
    store.drop_cards(1);
    store.drop_cards(1);
    assert_eq!(store.next_cards(1, 10), Err(StoreError::ReadDropped));
    assert_eq!(rest(&mut store, 3, 1_000).0, whole[20..]);
    assert_eq!(store.held_reads(), 2);
    store.forget_page();
    assert_eq!(store.held_reads(), 0);
    assert_eq!(store.next_cards(4, 10), Err(StoreError::ReadDropped));

    // A memória da WebAssembly só cresce: se a largada voltasse, 40 leituras não caberiam nela.
    let mut abandon = |turns: u32| {
        for read in 0..turns {
            begin(&mut store, read);
            store.next_cards(read, 10).unwrap();
            store.drop_cards(read);
        }
        memory()
    };
    let before = abandon(4);
    let after = abandon(40);
    assert!(after <= before, "de {before} a {after} MB");
}

/// Em MB. No aparelho, a conta é do sistema e não serve de prova.
#[cfg(target_arch = "wasm32")]
fn memory() -> usize {
    core::arch::wasm32::memory_size(0) / 16
}

#[cfg(not(target_arch = "wasm32"))]
fn memory() -> usize {
    0
}

/// O maior tamanho que o processo já teve, em MB, e recomeça a conta.
#[cfg(target_os = "linux")]
fn peak() -> usize {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = status
        .lines()
        .find(|line| line.starts_with("VmHWM"))
        .unwrap();
    let size: usize = line.split_whitespace().nth(1).unwrap().parse().unwrap();
    std::fs::write("/proc/self/clear_refs", "5").unwrap();
    size / 1024
}

#[cfg(not(target_os = "linux"))]
fn peak() -> usize {
    memory()
}

/// A coleção por partes de vários tamanhos: quanto o banco fica sem atender outro pedido, quanto a
/// página fica sem responder, e a memória. Do que ocupa menos ao que ocupa mais.
fn part_timings(file: &File) {
    let mut store = file.store();
    for lines in [20_000, 100_000] {
        store.clear_collection(&Place::Everywhere).unwrap();
        fill(&mut store, lines);
        for most in [1_000, 5_000, 10_000, 100_000] {
            let start = peak();
            let mut calls = Vec::new();
            let mut parses = Vec::new();
            let mut longest = 0;
            let mut read = 0;
            let (mut has_more, mut cards) = (true, Vec::new());
            while has_more {
                let begun = now_ms();
                let part = if read == 0 {
                    store.begin_cards(1, &Place::Everywhere, most).unwrap()
                } else {
                    store.next_cards(1, most).unwrap()
                };
                let text = serde_json::to_string(&part).unwrap();
                drop(part);
                calls.push(now_ms() - begun);
                longest = longest.max(text.len());
                let begun = now_ms();
                let part: CollectionPart = serde_json::from_str(&text).unwrap();
                parses.push(now_ms() - begun);
                read += part.cards.len();
                has_more = part.has_more;
                // A página junta em outra memória: aqui só a conta.
                cards = part.cards;
            }
            drop(cards);
            assert_eq!(read, lines);
            let worst = |all: &[f64]| all.iter().copied().fold(0.0, f64::max);
            say(&format!(
                "{lines} linhas de {most} em {most}: {} partes, a primeira {:.0} ms, a pior das outras {:.0} ms, banco ao todo {:.0} ms, ler a pior {:.0} ms, mensagem de {} KiB, memória de {start} a {} MB",
                calls.len(),
                calls[0],
                worst(&calls[1..]),
                calls.iter().sum::<f64>(),
                worst(&parses),
                longest / 1024,
                peak()
            ));
        }
    }
}

/// 20 mil linhas de coleção e 100 decks de 100 cartas. Só mede.
fn timings(file: &File) {
    let mut store = file.store();
    let places: Vec<_> = (0..20)
        .map(|n| place(&mut store, &format!("Local {n}")))
        .collect();
    let name = |n: usize| format!("Carta {n}");
    let list = |from: usize, count: usize| -> Vec<_> {
        (from..from + count)
            .map(|n| {
                at(
                    &places[n % 20],
                    new(printing(&name(n % 8000), &format!("{}", n / 8000))),
                )
            })
            .collect()
    };
    clock("importar 1000 linhas", 20, &mut |turn| {
        let id = ImportId(format!("{turn}"));
        store
            .import_collection(&id, &list(turn * 1000, 1000))
            .unwrap();
    });
    let mut deck = DeckId(String::new());
    for number in 0..100 {
        deck = store.create_deck("Deck", None).unwrap().id;
        let cards: Vec<_> = (0..100)
            .map(|n| card(printing(&name(number * 50 + n), "0")))
            .collect();
        store.replace_cards(&deck, &cards).unwrap();
    }
    let mut measure = |name: &str| {
        clock(&format!("{name}: abrir tudo"), 10, &mut |_| {
            assert!(all(&store).len() >= 20_000);
        });
        clock(&format!("{name}: totais"), 10, &mut |_| {
            store.shelves().unwrap();
        });
        clock(&format!("{name}: cópias para um deck"), 10, &mut |_| {
            assert_eq!(store.deck_copies(&deck).unwrap().len(), 100);
        });
        clock(&format!("{name}: onde está uma carta"), 10, &mut |_| {
            store.find_cards(&[named("Carta 7")]).unwrap();
        });
        clock(&format!("{name}: uso de tudo"), 10, &mut |_| {
            store.card_usage().unwrap();
        });
        clock(&format!("{name}: decks de cada carta"), 10, &mut |_| {
            store.in_decks().unwrap();
        });
        page_timings(name, &store);
        let id = all(&store)[0].id.clone();
        clock(&format!("{name}: mudar uma quantidade"), 10, &mut |turn| {
            let quantity = u32::try_from(turn + 2).unwrap();
            store.set_collection_quantity(&id, quantity).unwrap();
        });
        let loose: Vec<_> = (0..500).map(|n| loose(&format!("Carta {n}"))).collect();
        let id = ImportId("soltas".into());
        store.import_collection(&id, &loose).unwrap();
    };
    measure("tudo com edição");
    measure("com 500 sem edição");
    clock("mover 1000", 2, &mut |turn| {
        let ids = first(&store, 1000);
        store.move_collection(&ids, Some(&places[turn])).unwrap();
    });
    clock("retirar 100", 5, &mut |turn| {
        let asked: Vec<_> = (0..100).map(|n| take(&name(turn * 100 + n), 1)).collect();
        store.withdraw(&asked, &Place::Everywhere, false).unwrap();
    });
    clock("esvaziar", 1, &mut |_| {
        store.clear_collection(&Place::Everywhere).unwrap();
    });
    // O arquivo só com nome e id, antes das fichas: 5 mil das impressões estão nos decks.
    let list: Vec<_> = (0..20_000)
        .map(|n| {
            let id = format!("Carta {n}-0");
            from_csv(loose(&format!("Outra {n}")), Some(&id))
        })
        .collect();
    clock("importar 20 mil sem ficha", 1, &mut |_| {
        let id = ImportId("sem ficha".into());
        store.import_csv(&id, &list, None).unwrap();
    });
    clock("20 mil sem ficha: cópias para um deck", 5, &mut |_| {
        store.deck_copies(&deck).unwrap();
    });
    clock("20 mil sem ficha: onde está uma carta", 5, &mut |_| {
        store.find_cards(&[named("Carta 7")]).unwrap();
    });
    clock("20 mil sem ficha: decks de cada carta", 5, &mut |_| {
        store.in_decks().unwrap();
    });
    clock("20 mil sem ficha: totais", 5, &mut |_| {
        store.shelves().unwrap();
    });
    page_timings("20 mil sem ficha", &store);
}

/// Um CSV de 20 mil linhas sobre as mesmas 20 mil, em outro local e depois no mesmo. Só mede.
fn csv_timings(file: &File) {
    let mut store = file.store();
    let (case, binder) = (place(&mut store, "Caixa"), place(&mut store, "Fichário"));
    let list = |to: &LocationId| -> Vec<_> {
        let cards = (0..20_000).map(|n| {
            let card = new(printing(
                &format!("Carta {}", n % 8000),
                &format!("{}", n / 8000),
            ));
            from_csv(at(to, card), None)
        });
        cards.collect()
    };
    let first = list(&case);
    store
        .import_csv(&ImportId("base".into()), &first, None)
        .unwrap();
    for (name, list) in [("linhas novas", list(&binder)), ("linhas somadas", first)] {
        let id = ImportId(name.into());
        let mut yes = None;
        clock(&format!("{name}: a pergunta"), 5, &mut |_| {
            let answer = store.import_csv(&id, &list, None).unwrap();
            let CsvAnswer::Ask(question) = answer else {
                panic!("entrou sem perguntar");
            };
            say(&format!("já aqui: {}", question.is_here.collection_lines));
            yes = Some(question.confirmation);
        });
        let start = peak();
        let begun = now_ms();
        let answer = store.import_csv(&id, &list, yes.as_ref()).unwrap();
        let written = now_ms();
        let text = serde_json::to_string(&answer).unwrap();
        let sent = now_ms();
        let answer: CsvAnswer = serde_json::from_str(&text).unwrap();
        let read = now_ms();
        say(&format!(
            "{name}: gravar {:.0} ms, montar a resposta {:.0} ms, ler {:.0} ms, {} KiB, memória de {start} a {} MB",
            written - begun,
            sent - written,
            read - sent,
            text.len() / 1024,
            peak()
        ));
        let CsvAnswer::Done(done) = answer else {
            panic!("perguntou de novo");
        };
        if let Some(undo) = done.written.undo {
            clock(&format!("{name}: desfazer"), 1, &mut |_| {
                store.restore_collection(&undo).unwrap();
            });
        }
    }
}
