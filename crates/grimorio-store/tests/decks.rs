//! Bateria dos decks, igual no aparelho e no navegador.
#![expect(
    clippy::unwrap_used,
    reason = "num teste, o erro inesperado deve parar tudo"
)]

#[expect(dead_code, reason = "serve também aos outros testes do banco")]
mod common;
mod random;

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fmt::Write;
use std::rc::Rc;

use common::{File, arm, battery, card, dump, now_ms, pending, printing, say};
use grimorio_core::card_meta::Color;
use grimorio_core::csv::CardFinish;
use grimorio_core::deck_import::CardZone;
use grimorio_core::decks::{
    CardsWritten, Deck, DeckCard, DeckCardId, DeckChange, DeckId, DeckStore, DeckSummary,
    DeckWritten, NewDeckCard, NewPrinting, Printing, PrintingChange,
};
use grimorio_core::storage::{Reply, StoreError};
use grimorio_core::tags::TagEdit;
use grimorio_store::Store;
use rusqlite::Connection;

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_dedicated_worker);

battery! {
    deck_line_identity
    collection_line_identity
    pending_line_identity
    limit_counts_the_card
    adding_keeps_the_commander
    pending_keeps_the_ready_card
    proxy_keeps_the_real_copies
    moving_joins_only_equal_lines
    swapping_editions
    quantities
    unknown_ids_change_nothing
    summaries_of_touched_decks
    deck_list
    deck_order
    importing_a_list
    importing_over_proxies
    one_card_many_names
    choosing_an_edition
    a_suggested_edition
    adding_a_list
    adding_a_list_is_adding_each_card
    no_door_passes_the_limit
    adding_a_suggested_edition
    adding_beside_a_line_from_a_backup
    adding_too_many
    cards_that_share_a_name
    names_of_editions_that_left
    names_only_shown
    a_corrected_name
    a_name_corrected_on_the_same_card
    a_learned_name_and_a_new_oracle_id
    a_learned_name_with_two_oracle_ids
    a_learned_name_with_two_faces
    a_learned_name_stays_in_its_deck
    a_wrong_learned_name
    names_learned_elsewhere
    loose_names_with_two_faces
    names_shown_in_another_zone
    one_printing_two_decks
    a_list_without_editions
    limit_does_not_depend_on_the_line
    a_new_oracle_id
    joined_lines_point_to_the_other
    importing_reuses_the_line
    importing_joins_lines
    bad_printings
    schema_refuses_unknown_codes
    joining_empty_tags
    sqlite_version
    reopening
    failures_change_nothing
    through_the_interface
    random_writes
    #[ignore = "só mede e imprime tempos: rode com --ignored"]
    timings
}

fn creature(name: &str, value: f64, colors: &[Color], identity: &[Color]) -> Printing {
    Printing {
        type_line: "Legendary Creature".to_owned(),
        mana_value: value,
        colors: colors.to_vec(),
        color_identity: identity.to_vec(),
        ..printing(name, "one")
    }
}

fn new_deck(store: &mut Store, format: &str) -> DeckId {
    store.create_deck("Deck", Some(format)).unwrap().id
}

/// O que passaria do limite no formato. O deck, que é de um formato sem limite, volta a ele.
fn over_in(store: &mut Store, deck: &DeckId, format: &str) -> Vec<(String, u64, u32)> {
    let mut change = |format: &str| {
        let change = DeckChange::Format(Some(format.to_owned()));
        store.update_deck(deck, &change).unwrap().over_limit
    };
    let over = change(format).into_iter();
    let over = over.map(|o| (o.name, o.copies, o.limit)).collect();
    change("casual");
    over
}

fn cards(store: &Store, deck: &DeckId) -> Vec<DeckCard> {
    store.read_deck(deck).unwrap().cards
}

/// "2 main Sol Ring-cmm", uma por linha do deck.
fn lines(store: &Store, deck: &DeckId) -> Vec<String> {
    let describe = |c: &DeckCard| {
        let printing = c.printing_id.as_deref().unwrap_or("pendente");
        let mut line = format!("{} {} {} {printing}", c.quantity, c.zone.code(), c.name);
        if c.finish != CardFinish::Nonfoil {
            write!(line, " {}", c.finish.code()).unwrap();
        }
        if c.proxy {
            line.push_str(" proxy");
        }
        line
    };
    cards(store, deck).iter().map(describe).collect()
}

fn id_of(store: &Store, deck: &DeckId, line: usize) -> DeckCardId {
    cards(store, deck)[line].id.clone()
}

fn in_zone(zone: CardZone, card: NewDeckCard) -> NewDeckCard {
    NewDeckCard { zone, ..card }
}

fn times(quantity: u32, card: NewDeckCard) -> NewDeckCard {
    NewDeckCard { quantity, ..card }
}

fn as_proxy(card: NewDeckCard) -> NewDeckCard {
    NewDeckCard {
        proxy: true,
        ..card
    }
}

/// Usa a conexão por baixo do banco.
fn raw<T>(store: Store, work: impl FnOnce(&Connection) -> T) -> (Store, T) {
    let conn = store.into_connection();
    let value = work(&conn);
    (Store::new(conn).unwrap(), value)
}

fn deck_line_identity(file: &File) {
    let mut store = file.store();
    let deck = new_deck(&mut store, "casual");
    let other = new_deck(&mut store, "casual");
    let base = || card(printing("Opt", "dmr"));
    store.add_card(&deck, &base()).unwrap();
    let written = store.add_card(&deck, &times(2, base())).unwrap();
    assert_eq!(written.changed.len(), 1);
    assert_eq!(written.changed[0].quantity, 3);
    assert_eq!(written.changed[0].printing, Some(printing("Opt", "dmr")));

    // Cada campo diferente abre outra linha.
    let foil = NewDeckCard {
        finish: CardFinish::Foil,
        ..base()
    };
    for card in [
        in_zone(CardZone::Side, base()),
        card(printing("Opt", "inv")),
        foil,
        as_proxy(base()),
    ] {
        store.add_card(&deck, &card).unwrap();
    }
    store.add_card(&other, &base()).unwrap();
    assert_eq!(
        lines(&store, &deck),
        [
            "3 main Opt Opt-dmr",
            "1 side Opt Opt-dmr",
            "1 main Opt Opt-inv",
            "1 main Opt Opt-dmr foil",
            "1 main Opt Opt-dmr proxy",
        ]
    );
    assert_eq!(lines(&store, &other), ["1 main Opt Opt-dmr"]);
}

/// O índice do esquema, sem passar pelos casos de uso.
fn collection_line_identity(file: &File) {
    let conn = file.store().into_connection();
    conn.execute_batch(
        "INSERT INTO locations (id, name, name_norm, sort_order, created_at)
         VALUES ('caixa', 'Caixa', 'caixa', 0, 0)",
    )
    .unwrap();
    let insert = |printing: Option<&str>,
                  finish: &str,
                  condition: &str,
                  proxy: bool,
                  location: Option<&str>| {
        conn.execute(
            "INSERT INTO collection (id, printing_id, name, name_norm, finish, condition, proxy,
               location_id, quantity, added_at)
             VALUES (hex(randomblob(16)), ?1, 'Opt', 'opt', ?2, ?3, ?4, ?5, 1, 0)",
            rusqlite::params![printing, finish, condition, proxy, location],
        )
    };
    let all = [
        (Some("a"), "nonfoil", "NM", false, None),
        (Some("b"), "nonfoil", "NM", false, None),
        (Some("a"), "foil", "NM", false, None),
        (Some("a"), "nonfoil", "HP", false, None),
        (Some("a"), "nonfoil", "NM", true, None),
        (Some("a"), "nonfoil", "NM", false, Some("caixa")),
        (None, "nonfoil", "NM", false, None),
    ];
    for (printing, finish, condition, proxy, location) in all {
        insert(printing, finish, condition, proxy, location).unwrap();
    }
    for (printing, finish, condition, proxy, location) in all {
        insert(printing, finish, condition, proxy, location).unwrap_err();
    }
    // A marca de troca também separa.
    let mark = "INSERT INTO collection (id, name, name_norm, finish, condition, proxy, quantity,
                  added_at, for_trade)
                VALUES (hex(randomblob(16)), 'Opt', 'opt', 'nonfoil', 'NM', 0, 1, 0, 1)";
    conn.execute(mark, []).unwrap();
    conn.execute(mark, []).unwrap_err();
    // Linha apagada não conta.
    conn.execute_batch("UPDATE collection SET deleted_at = 1")
        .unwrap();
    insert(Some("a"), "nonfoil", "NM", false, None).unwrap();
    // Local que não existe é recusado: as chaves estrangeiras estão ligadas.
    insert(Some("a"), "nonfoil", "NM", false, Some("sumiu")).unwrap_err();
}

fn pending_line_identity(file: &File) {
    let mut store = file.store();
    let deck = new_deck(&mut store, "casual");
    store.add_card(&deck, &pending("Pântano  Sombrio")).unwrap();
    store
        .add_card(&deck, &pending(" pantano sombrio "))
        .unwrap();
    store.add_card(&deck, &pending("Pântano")).unwrap();
    assert_eq!(
        lines(&store, &deck),
        [
            "2 main Pântano  Sombrio pendente",
            "1 main Pântano pendente"
        ]
    );
    assert_eq!(
        store.add_card(&deck, &pending("  ")),
        Err(StoreError::Invalid("carta sem nome".into()))
    );
}

fn limit_counts_the_card(file: &File) {
    let mut store = file.store();
    let deck = new_deck(&mut store, "casual");
    let opt = |edition| card(printing("Opt", edition));
    store.add_card(&deck, &times(2, opt("dmr"))).unwrap();
    let side = in_zone(CardZone::Side, times(2, opt("inv")));
    store.add_card(&deck, &side).unwrap();
    // O maybeboard não conta.
    let maybe = in_zone(CardZone::Maybe, times(9, opt("inv")));
    store.add_card(&deck, &maybe).unwrap();
    assert_eq!(over_in(&mut store, &deck, "modern"), []);
    // A pendente é a mesma carta, pelo nome.
    store.add_card(&deck, &pending("opt")).unwrap();
    let mut all = vec![("Opt".to_owned(), 5, 4)];
    assert_eq!(over_in(&mut store, &deck, "modern"), all);
    assert_eq!(cards(&store, &deck).len(), 4);
    // A gravação só fala da carta gravada.
    let elf = card(printing("Elfo", "a"));
    assert_eq!(store.add_card(&deck, &elf).unwrap().over_limit, []);

    // Texto da carta e terreno básico.
    let dwarves = |text: &str| Printing {
        oracle_text: text.to_owned(),
        ..printing("Anões", "eld")
    };
    let seven = dwarves("A deck can have up to seven cards named Anões.");
    let forest = Printing {
        type_line: "Basic Land".to_owned(),
        ..printing("Forest", "one")
    };
    let dwarf = times(7, card(dwarves("A deck can have any number.")));
    let id = store.add_card(&deck, &dwarf).unwrap().changed[0].id.clone();
    store.add_card(&deck, &times(30, card(forest))).unwrap();
    let forest = times(30, pending("Floresta"));
    store.add_card(&deck, &forest).unwrap();
    store.set_card_quantity(&id, 8).unwrap();
    // O texto que chega depois marca, e não tira.
    let change = PrintingChange {
        card: id,
        printing: seven,
        name: None,
        finish: None,
    };
    let written = store.set_card_printings(&[change]).unwrap();
    let eighth = written.over_limit.into_iter();
    let eighth: Vec<_> = eighth.map(|o| (o.name, o.copies, o.limit)).collect();
    assert_eq!(eighth, [("Anões".to_owned(), 8, 7)]);
    all.extend(eighth);
    assert_eq!(over_in(&mut store, &deck, "modern"), all);

    // Mudar o formato fala do deck inteiro.
    let commander = DeckChange::Format(Some("Commander".to_owned()));
    let written = store.update_deck(&deck, &commander).unwrap();
    let names: Vec<_> = written
        .over_limit
        .iter()
        .map(|o| (o.name.as_str(), o.limit))
        .collect();
    assert_eq!(names, [("Opt", 1), ("Anões", 7)]);
    let free = store.update_deck(&deck, &DeckChange::Format(None)).unwrap();
    // O limite da própria carta vale em qualquer formato.
    assert_eq!(free.over_limit.len(), 1);
    assert_eq!(free.over_limit[0].name, "Anões");
}

fn adding_keeps_the_commander(file: &File) {
    let mut store = file.store();
    let deck = new_deck(&mut store, "casual");
    let atraxa = || card(printing("Atraxa", "2x2"));
    store
        .add_card(&deck, &in_zone(CardZone::Commander, atraxa()))
        .unwrap();
    let written = store.add_card(&deck, &atraxa()).unwrap();
    assert_eq!(
        lines(&store, &deck),
        ["1 commander Atraxa Atraxa-2x2", "1 main Atraxa Atraxa-2x2"]
    );
    assert_eq!(written.removed, []);
    let over = over_in(&mut store, &deck, "commander");
    assert_eq!(over, [("Atraxa".to_owned(), 2, 1)]);
}

fn pending_keeps_the_ready_card(file: &File) {
    let mut store = file.store();
    let deck = new_deck(&mut store, "modern");
    let ready = in_zone(CardZone::Side, card(printing("Negate", "m20")));
    store.add_card(&deck, &ready).unwrap();
    store.add_card(&deck, &pending("Negate")).unwrap();
    assert_eq!(
        lines(&store, &deck),
        ["1 side Negate Negate-m20", "1 main Negate pendente"]
    );
    // Na lista importada, a carta que não foi identificada fica com a edição.
    let list = [in_zone(CardZone::Side, times(3, pending("negate")))];
    store.replace_cards(&deck, &list).unwrap();
    assert_eq!(
        lines(&store, &deck),
        ["3 side Negate Negate-m20", "1 main Negate pendente"]
    );
    // Identificada, junta com a linha idêntica.
    let change = PrintingChange {
        card: id_of(&store, &deck, 1),
        printing: printing("Negate", "m20"),
        name: Some("Negar".to_owned()),
        finish: None,
    };
    store.set_card_printings(&[change]).unwrap();
    assert_eq!(
        lines(&store, &deck),
        ["3 side Negate Negate-m20", "1 main Negar Negate-m20"]
    );
    let moved = store
        .move_cards(&[id_of(&store, &deck, 1)], CardZone::Side)
        .unwrap();
    assert_eq!(moved.removed.len(), 1);
    assert_eq!(lines(&store, &deck), ["4 side Negate Negate-m20"]);
}

fn proxy_keeps_the_real_copies(file: &File) {
    let mut store = file.store();
    let deck = new_deck(&mut store, "casual");
    let ring = || card(printing("Sol Ring", "cmm"));
    store.add_card(&deck, &times(4, ring())).unwrap();
    store.add_card(&deck, &as_proxy(ring())).unwrap();
    assert_eq!(
        lines(&store, &deck),
        [
            "4 main Sol Ring Sol Ring-cmm",
            "1 main Sol Ring Sol Ring-cmm proxy"
        ]
    );
    // Mover só a real não a mistura com a proxy que já está lá.
    let side = as_proxy(in_zone(CardZone::Side, ring()));
    store.add_card(&deck, &side).unwrap();
    store
        .move_cards(&[id_of(&store, &deck, 0)], CardZone::Side)
        .unwrap();
    assert_eq!(cards(&store, &deck).len(), 3);
    // Marcar como proxy é pedido do usuário, e aí as duas coincidem.
    let real = cards(&store, &deck)
        .into_iter()
        .find(|c| !c.proxy)
        .unwrap()
        .id;
    let written = store
        .set_cards_proxy(std::slice::from_ref(&real), true)
        .unwrap();
    assert_eq!(written.removed, [real]);
    assert_eq!(written.changed[0].quantity, 5);
}

fn moving_joins_only_equal_lines(file: &File) {
    let mut store = file.store();
    let deck = new_deck(&mut store, "casual");
    for card in [
        card(printing("Opt", "dmr")),
        in_zone(CardZone::Side, card(printing("Opt", "dmr"))),
        in_zone(CardZone::Side, card(printing("Opt", "inv"))),
        in_zone(
            CardZone::Maybe,
            times(u32::MAX, card(printing("Opt", "dmr"))),
        ),
    ] {
        store.add_card(&deck, &card).unwrap();
    }
    let (mut store, ()) = raw(store, |conn| {
        conn.execute_batch(
            "UPDATE deck_cards SET tags = '[\"compra\",\"azul\"]' WHERE zone = 'main';
             UPDATE deck_cards SET tags = '[\"azul\",\"barata\"]' WHERE zone = 'maybe';",
        )
        .unwrap();
    });
    let ids: Vec<_> = cards(&store, &deck).into_iter().map(|c| c.id).collect();
    // Id repetido não soma duas vezes.
    let selected = [&ids[0], &ids[1], &ids[2], &ids[0]].map(Clone::clone);
    let written = store.move_cards(&selected, CardZone::Maybe).unwrap();
    assert_eq!(written.removed, ids[..2]);
    assert_eq!(
        lines(&store, &deck),
        ["1 maybe Opt Opt-inv", "4294967295 maybe Opt Opt-dmr"]
    );
    let (mut store, tags) = raw(store, |conn| {
        let sql = "SELECT tags FROM deck_cards WHERE deleted_at IS NULL AND quantity > 1";
        conn.query_row(sql, [], |row| row.get::<_, String>(0))
            .unwrap()
    });
    assert_eq!(tags, r#"["azul","barata","compra"]"#);
    // Mover para onde já está não grava nada.
    let same = store.move_cards(&ids[2..], CardZone::Maybe).unwrap();
    assert_eq!(same, CardsWritten::default());
}

fn swapping_editions(file: &File) {
    let mut store = file.store();
    let deck = new_deck(&mut store, "casual");
    store
        .add_card(&deck, &card(printing("Opt", "dmr")))
        .unwrap();
    store
        .add_card(&deck, &times(2, card(printing("Opt", "inv"))))
        .unwrap();
    let change = |line, edition| PrintingChange {
        card: id_of(&store, &deck, line),
        printing: printing("Opt", edition),
        name: None,
        finish: None,
    };
    let swap = [change(0, "inv"), change(1, "dmr")];
    let twice = [change(0, "inv"), change(0, "dmr")];
    store.set_card_printings(&swap).unwrap();
    assert_eq!(
        lines(&store, &deck),
        ["1 main Opt Opt-inv", "2 main Opt Opt-dmr"]
    );
    store.set_card_printings(&twice).unwrap_err();
    // Só o acabamento.
    let foil = PrintingChange {
        finish: Some(CardFinish::Foil),
        ..swap[0].clone()
    };
    store.set_card_printings(&[foil]).unwrap();
    assert_eq!(
        lines(&store, &deck),
        ["1 main Opt Opt-inv foil", "2 main Opt Opt-dmr"]
    );
}

fn quantities(file: &File) {
    let mut store = file.store();
    let deck = new_deck(&mut store, "casual");
    store
        .add_card(&deck, &card(printing("Opt", "dmr")))
        .unwrap();
    store
        .add_card(&deck, &card(printing("Elfo", "dmr")))
        .unwrap();
    store
        .add_card(&deck, &card(printing("Ilha", "dmr")))
        .unwrap();
    let (opt, elf) = (id_of(&store, &deck, 0), id_of(&store, &deck, 1));
    let written = store.set_card_quantity(&opt, 6).unwrap();
    assert_eq!(written.changed[0].quantity, 6);
    let over = over_in(&mut store, &deck, "modern");
    assert_eq!(over, [("Opt".to_owned(), 6, 4)]);
    let written = store.set_card_quantity(&opt, 0).unwrap();
    assert_eq!(
        (written.changed.len(), written.removed),
        (0, vec![opt.clone()])
    );
    // Quem saiu e voltou é outra linha.
    let back = store
        .add_card(&deck, &card(printing("Opt", "dmr")))
        .unwrap();
    assert_ne!(back.changed[0].id, opt);
    store.remove_cards(&[elf]).unwrap();
    assert_eq!(
        lines(&store, &deck),
        ["1 main Ilha Ilha-dmr", "1 main Opt Opt-dmr"]
    );
    assert_eq!(store.clear_deck(&deck).unwrap().removed.len(), 2);
    assert_eq!(store.read_deck(&deck).unwrap().summary.card_count, 0);
    store
        .add_card(&deck, &times(0, pending("Opt")))
        .unwrap_err();
}

/// A gravação devolve o resumo novo de cada deck mexido, e só deles.
fn summaries_of_touched_decks(file: &File) {
    let mut store = file.store();
    let elf = || card(creature("Elfo", 1.0, &[Color::Green], &[Color::Green]));
    let decks = ["modern", "modern", "modern"].map(|format| new_deck(&mut store, format));
    for deck in &decks {
        store.add_card(deck, &times(2, elf())).unwrap();
    }
    let ids = [0, 2].map(|at: usize| id_of(&store, &decks[at], 0));
    let written = store.remove_cards(&ids).unwrap();
    let mut found = written.decks;
    found.sort_by_key(|deck| deck.id != decks[0]);
    let expected = [0, 2].map(|at: usize| store.read_deck(&decks[at]).unwrap().summary);
    assert_eq!(found, expected);
    assert_eq!((found[0].card_count, found[0].colors.len()), (0, 0));

    let written = store.add_card(&decks[0], &elf()).unwrap();
    assert_eq!(written.decks[0].colors, [Color::Green]);
    assert_eq!(written.decks[0].card_count, 1);
}

fn unknown_ids_change_nothing(file: &File) {
    let mut store = file.store();
    let deck = new_deck(&mut store, "modern");
    store
        .add_card(&deck, &card(printing("Opt", "dmr")))
        .unwrap();
    let ids = [id_of(&store, &deck, 0), DeckCardId("sumiu".to_owned())];
    let none = DeckId("sumiu".to_owned());
    assert_eq!(store.remove_cards(&ids), Err(StoreError::NotFound));
    assert_eq!(
        store.move_cards(&ids, CardZone::Side),
        Err(StoreError::NotFound)
    );
    assert_eq!(store.set_cards_proxy(&ids, true), Err(StoreError::NotFound));
    assert_eq!(lines(&store, &deck), ["1 main Opt Opt-dmr"]);
    assert_eq!(store.read_deck(&none), Err(StoreError::NotFound));
    assert_eq!(store.clear_deck(&none), Err(StoreError::NotFound));
    assert_eq!(store.delete_deck(&none), Err(StoreError::NotFound));
    assert_eq!(
        store.add_card(&none, &pending("Opt")),
        Err(StoreError::NotFound)
    );
    assert_eq!(store.replace_cards(&none, &[]), Err(StoreError::NotFound));
    assert_eq!(
        store.update_deck(&none, &DeckChange::Virtual(true)),
        Err(StoreError::NotFound)
    );
    // Carta de deck excluído também não existe mais.
    store.delete_deck(&deck).unwrap();
    assert_eq!(
        store.set_card_quantity(&ids[0], 2),
        Err(StoreError::NotFound)
    );
}

fn deck_list(file: &File) {
    let mut store = file.store();
    assert_eq!(store.list_decks().unwrap(), []);
    let id = store.create_deck("  Atraxa ", Some(" ")).unwrap().id;
    let (white, blue, green) = (Color::White, Color::Blue, Color::Green);
    let small = creature("Tymna", 3.0, &[white], &[white]);
    let big = creature("Atraxa", 4.0, &[green], &[green, blue]);
    store
        .add_card(&id, &in_zone(CardZone::Commander, card(small)))
        .unwrap();
    store
        .add_card(&id, &in_zone(CardZone::Commander, card(big)))
        .unwrap();
    store
        .add_card(&id, &in_zone(CardZone::Maybe, times(3, pending("Opt"))))
        .unwrap();
    let mut expected = DeckSummary {
        id: id.clone(),
        name: "Atraxa".to_owned(),
        format: None,
        is_virtual: false,
        cover: None,
        commander: Some("Atraxa-one".to_owned()),
        card_count: 5,
        colors: vec![white, green],
    };
    assert_eq!(store.list_decks().unwrap(), [expected.clone()]);

    "Superamigos".clone_into(&mut expected.name);
    expected.format = Some("Commander".to_owned());
    expected.colors = vec![white, blue, green];
    expected.cover = Some("Opt-dmr".to_owned());
    expected.is_virtual = true;
    for change in [
        DeckChange::Name("Superamigos ".to_owned()),
        DeckChange::Format(Some("Commander".to_owned())),
        DeckChange::Cover(Some("Opt-dmr".to_owned())),
        DeckChange::Virtual(true),
    ] {
        store.update_deck(&id, &change).unwrap();
    }
    assert_eq!(store.read_deck(&id).unwrap().summary, expected);
    store
        .update_deck(&id, &DeckChange::Name(" ".to_owned()))
        .unwrap_err();
    store.create_deck("", None).unwrap_err();
}

fn deck_order(file: &File) {
    let mut store = file.store();
    let ids: Vec<_> = ["a", "b", "c", "d"]
        .map(|name| store.create_deck(name, None).unwrap().id)
        .to_vec();
    let order = |store: &Store| -> String {
        let decks = store.list_decks().unwrap();
        decks.iter().map(|deck| deck.name.as_str()).collect()
    };
    assert_eq!(order(&store), "dcba");
    store
        .reorder_decks(&[ids[1].clone(), ids[3].clone()])
        .unwrap();
    assert_eq!(order(&store), "bdca");
    let unknown = [ids[0].clone(), DeckId("sumiu".to_owned())];
    assert_eq!(store.reorder_decks(&unknown), Err(StoreError::NotFound));
    store.delete_deck(&ids[3]).unwrap();
    store.create_deck("e", None).unwrap();
    assert_eq!(order(&store), "ebca");

    // Os ids são uuids versão 4.
    for DeckId(id) in &ids {
        let parts: Vec<&str> = id.split('-').collect();
        let sizes: Vec<usize> = parts.iter().map(|part| part.len()).collect();
        assert_eq!(sizes, [8, 4, 4, 4, 12], "{id}");
        assert!(
            parts[2].starts_with('4') && parts[3].starts_with(['8', '9', 'a', 'b']),
            "{id}"
        );
        assert!(
            id.chars().all(|c| matches!(c, '-' | '0'..='9' | 'a'..='f')),
            "{id}"
        );
    }
}

fn importing_a_list(file: &File) {
    let mut store = file.store();
    let deck = new_deck(&mut store, "casual");
    for card in [
        times(2, card(printing("Opt", "dmr"))),
        as_proxy(card(printing("Opt", "dmr"))),
        in_zone(CardZone::Side, card(printing("Opt", "dmr"))),
        card(printing("Elfo", "a")),
        pending("Raio"),
        card(printing("Ilha", "a")),
    ] {
        store.add_card(&deck, &card).unwrap();
    }
    let (mut store, ()) = raw(store, |conn| {
        let sql = "UPDATE deck_cards SET tags = '[\"' || name || '\"]'";
        conn.execute(sql, []).unwrap();
    });
    let before = cards(&store, &deck);
    let list = [
        // Repetida na lista: soma.
        times(3, card(printing("Opt", "dmr"))),
        times(2, card(printing("Opt", "dmr"))),
        // Outra edição toma o lugar da que estava.
        times(4, card(printing("Elfo", "b"))),
        // A pendente ganha edição.
        card(printing("Raio", "a")),
        card(printing("Nova", "a")),
    ];
    let written = store.replace_cards(&deck, &list).unwrap();
    assert_eq!(
        lines(&store, &deck),
        [
            "4 main Opt Opt-dmr",
            "1 main Opt Opt-dmr proxy",
            "1 side Opt Opt-dmr",
            "4 main Elfo Elfo-b",
            "1 main Raio Raio-a",
            "1 main Ilha Ilha-a",
            "1 main Nova Nova-a",
        ]
    );
    assert_eq!(written.changed.len(), 4);
    // Uma sai e uma entra: é a mesma linha, com outra edição.
    assert_eq!(written.removed, []);
    assert_eq!(id_of(&store, &deck, 3), before[3].id);
    assert_eq!(id_of(&store, &deck, 4), before[4].id);
    let over = over_in(&mut store, &deck, "modern");
    assert_eq!(over, [("Opt".to_owned(), 6, 4)]);
    // A linha idêntica continua a mesma, e as etiquetas seguem a carta.
    assert_eq!(id_of(&store, &deck, 0), before[0].id);
    let (_, tags) = raw(store, |conn| {
        let sql = "SELECT GROUP_CONCAT(COALESCE(tags, '-'), ' ' ORDER BY added_at, rowid)
                   FROM deck_cards WHERE deleted_at IS NULL";
        conn.query_row(sql, [], |row| row.get::<_, String>(0))
            .unwrap()
    });
    assert_eq!(
        tags,
        r#"["Opt"] ["Opt"] ["Opt"] ["Elfo"] ["Raio"] ["Ilha"] -"#
    );
}

/// Nome do caso, o que há no deck, a lista e como o deck fica.
type Import<'a> = (&'a str, &'a [NewDeckCard], &'a [NewDeckCard], &'a [&'a str]);

/// A quantidade da lista é o total da carta na zona, e proxy não vira real.
fn importing_over_proxies(file: &File) {
    let mut store = file.store();
    let ring = |quantity, edition| times(quantity, card(printing("Sol Ring", edition)));
    let proxy = |quantity, edition| as_proxy(ring(quantity, edition));
    let unknown = |quantity| times(quantity, pending("sol ring"));
    let cases: [Import<'_>; 11] = [
        (
            "nada muda",
            &[proxy(1, "a")],
            &[ring(1, "a")],
            &["1 a proxy"],
        ),
        (
            "o que falta entra como real",
            &[proxy(1, "a")],
            &[ring(4, "a")],
            &["1 a proxy", "3 a"],
        ),
        (
            "as reais bastam",
            &[ring(4, "a"), proxy(2, "a")],
            &[ring(3, "a")],
            &["3 a"],
        ),
        (
            "a proxy completa",
            &[ring(2, "a"), proxy(2, "a")],
            &[ring(3, "a")],
            &["2 a", "1 a proxy"],
        ),
        (
            "a proxy fica na edição dela",
            &[ring(1, "a"), proxy(1, "b")],
            &[ring(3, "c")],
            &["2 c", "1 b proxy"],
        ),
        (
            "a proxy cobre a cópia que seria nova",
            &[ring(1, "a"), proxy(1, "a")],
            &[ring(1, "a"), ring(1, "b")],
            &["1 a", "1 a proxy"],
        ),
        (
            "duas proxies",
            &[proxy(2, "a"), proxy(2, "b")],
            &[ring(3, "a")],
            &["2 a proxy", "1 b proxy"],
        ),
        (
            "a lista marca proxy",
            &[ring(2, "a"), proxy(1, "b")],
            &[ring(1, "a"), proxy(3, "a")],
            &["1 a", "3 a proxy"],
        ),
        (
            "não identificada, só com proxy",
            &[proxy(1, "a")],
            &[unknown(3)],
            &["1 a proxy", "2 a"],
        ),
        (
            "não identificada, com a real pronta",
            &[proxy(1, "a"), ring(1, "b")],
            &[unknown(3)],
            &["1 a proxy", "2 b"],
        ),
        (
            "outra zona não conta",
            &[in_zone(CardZone::Side, proxy(1, "a"))],
            &[ring(1, "a")],
            &["1 a proxy side", "1 a"],
        ),
    ];
    for (name, before, list, after) in cases {
        let deck = new_deck(&mut store, "casual");
        for card in before {
            store.add_card(&deck, card).unwrap();
        }
        let written = store.replace_cards(&deck, list).unwrap();
        let describe = |c: &DeckCard| {
            let edition = c.printing.as_ref().map_or("pendente", |p| &p.set_code);
            let proxy = if c.proxy { " proxy" } else { "" };
            let side = if c.zone == CardZone::Side {
                " side"
            } else {
                ""
            };
            format!("{} {edition}{proxy}{side}", c.quantity)
        };
        let found: Vec<_> = cards(&store, &deck).iter().map(describe).collect();
        assert_eq!(found, after, "{name}");
        // Importar de novo não grava nada.
        let again = store.replace_cards(&deck, list).unwrap();
        assert_eq!(again, CardsWritten::default(), "{name}");
        if name == "nada muda" {
            assert_eq!(written, CardsWritten::default());
        }
    }
}

/// Um banco só na memória, que não conhece nenhuma impressão.
fn blank() -> Store {
    Store::new(Connection::open_in_memory().unwrap()).unwrap()
}

/// Importa cada caso num banco novo, duas vezes. A ordem das linhas não importa.
fn check_imports(cases: &[Import<'_>]) {
    for (name, before, list, after) in cases {
        let store = &mut blank();
        let deck = new_deck(store, "casual");
        for card in *before {
            store.add_card(&deck, card).unwrap();
        }
        store.replace_cards(&deck, list).unwrap();
        let describe = |c: &DeckCard| {
            let edition = c.printing.as_ref().map_or("pendente", |p| &p.set_code);
            let foil = match c.finish {
                CardFinish::Nonfoil => "",
                CardFinish::Foil => " foil",
                CardFinish::Etched => " etched",
            };
            let proxy = if c.proxy { " proxy" } else { "" };
            format!("{} {edition}{foil}{proxy}", c.quantity)
        };
        let mut found: Vec<_> = cards(store, &deck).iter().map(describe).collect();
        let mut after = after.to_vec();
        found.sort_unstable();
        after.sort_unstable();
        assert_eq!(found, after, "{name}");
        let again = store.replace_cards(&deck, list).unwrap();
        assert_eq!(again, CardsWritten::default(), "{name}");
    }
}

/// Uma carta em português ou de duas faces é a mesma, com qualquer dos nomes.
fn one_card_many_names(_: &File) {
    let en = |quantity, edition| times(quantity, card(printing("Negate", edition)));
    let pt = |quantity| {
        let printing = Printing {
            printed_name: Some("Negar".to_owned()),
            ..printing("Negate", "pt")
        };
        times(quantity, card(printing))
    };
    let shown = |name: &str, card| NewDeckCard {
        name: name.to_owned(),
        ..card
    };
    let only = |quantity, name| times(quantity, pending(name));
    let foil = |card| NewDeckCard {
        finish: CardFinish::Foil,
        ..card
    };
    let split = |quantity| times(quantity, card(printing("Fire // Ice", "a")));
    let cases: [Import<'_>; 13] = [
        ("impresso", &[pt(4)], &[only(4, "Negar")], &["4 pt"]),
        ("inglês", &[pt(4)], &[only(4, "negate")], &["4 pt"]),
        ("face", &[split(4)], &[only(4, "Fire")], &["4 a"]),
        ("outra face", &[split(4)], &[only(4, "Ice")], &["4 a"]),
        ("lista pronta", &[only(4, "Ice")], &[split(4)], &["4 a"]),
        (
            "duas linhas ligadas por uma pendente",
            &[
                shown("Negar", en(2, "a")),
                as_proxy(shown("Negar", en(2, "a"))),
            ],
            &[only(1, "Negar"), en(3, "a")],
            &["2 a", "2 a proxy"],
        ),
        (
            "a pendente usa a edição da lista",
            &[],
            &[only(1, "Negate"), en(1, "a")],
            &["2 a"],
        ),
        (
            "a mesma lista na outra ordem",
            &[],
            &[en(1, "a"), only(1, "Negate")],
            &["2 a"],
        ),
        (
            "a edição do deck, se a lista não a cita",
            &[en(1, "b")],
            &[only(1, "Negate"), en(1, "a")],
            &["1 b", "1 a"],
        ),
        (
            "foil marcado",
            &[en(1, "a")],
            &[foil(only(2, "Negate")), only(1, "Negate")],
            &["1 a", "2 a foil"],
        ),
        (
            "foil herdado",
            &[foil(en(1, "a"))],
            &[only(2, "Negate")],
            &["2 a foil"],
        ),
        (
            "foil marcado sobre a comum",
            &[en(2, "a")],
            &[foil(only(2, "Negate"))],
            &["2 a foil"],
        ),
        (
            "foil sem nada pronto",
            &[],
            &[foil(only(1, "Negate"))],
            &["1 pendente foil"],
        ),
    ];
    check_imports(&cases);
}

/// A mesma carta, com a edição só sugerida.
fn suggested(printing: Printing) -> NewDeckCard {
    NewDeckCard {
        name: printing.name.clone(),
        printing: Some(NewPrinting::Suggested(printing)),
        ..pending("")
    }
}

/// Nome do caso, o deck, a lista e como o deck fica.
type Suggestion = (
    &'static str,
    Vec<NewDeckCard>,
    Vec<NewDeckCard>,
    &'static [&'static str],
);

/// A edição só sugerida não troca nada do que o deck tem.
fn a_suggested_edition(_: &File) {
    let opt = |edition| card(printing("Opt", edition));
    let new = |quantity| times(quantity, suggested(printing("Opt", "novo")));
    let foil = |card| NewDeckCard {
        finish: CardFinish::Foil,
        ..card
    };
    let cases: [Suggestion; 10] = [
        (
            "deck sem a carta",
            vec![],
            vec![new(4)],
            &["4 main Opt Opt-novo"],
        ),
        (
            "o deck tem todas",
            vec![times(4, opt("a"))],
            vec![new(4)],
            &["4 main Opt Opt-a"],
        ),
        (
            "faltam duas",
            vec![times(2, opt("a"))],
            vec![new(4)],
            &["2 main Opt Opt-a", "2 main Opt Opt-novo"],
        ),
        (
            "sobram duas",
            vec![times(2, opt("a")), times(2, foil(opt("b")))],
            vec![new(2)],
            &["2 main Opt Opt-a"],
        ),
        (
            "o acabamento do deck fica",
            vec![times(4, foil(opt("a")))],
            vec![new(4)],
            &["4 main Opt Opt-a foil"],
        ),
        (
            "a pendente ganha a edição",
            vec![times(4, pending("Opt"))],
            vec![new(4)],
            &["4 main Opt Opt-novo"],
        ),
        (
            // As que já estavam pendentes ficam: a sugestão é só para as que faltam.
            "duas pendentes, e faltam duas",
            vec![times(2, pending("Opt"))],
            vec![new(4)],
            &["2 main Opt Opt-novo", "2 main Opt pendente"],
        ),
        (
            "a proxy continua proxy",
            vec![as_proxy(opt("a"))],
            vec![new(3)],
            &["1 main Opt Opt-a proxy", "2 main Opt Opt-novo"],
        ),
        (
            "outra linha da lista pede edição",
            vec![times(3, opt("a"))],
            vec![times(2, opt("b")), new(2)],
            &["2 main Opt Opt-a", "2 main Opt Opt-b"],
        ),
        (
            "a lista marca foil",
            vec![times(2, opt("a"))],
            vec![foil(new(2))],
            &["2 main Opt Opt-novo foil"],
        ),
    ];
    for (case, before, list, expected) in cases {
        let mut store = blank();
        let deck = new_deck(&mut store, "casual");
        for new in &before {
            store.add_card(&deck, new).unwrap();
        }
        store.replace_cards(&deck, &list).unwrap();
        let mut found = lines(&store, &deck);
        found.sort();
        assert_eq!(found, expected, "{case}");
        let again = store.replace_cards(&deck, &list).unwrap();
        assert_eq!(again, CardsWritten::default(), "{case}");
    }
}

/// De onde a carta que a lista não identificou tira a edição.
fn choosing_an_edition(_: &File) {
    let real = |quantity, edition| times(quantity, card(printing("Negate", edition)));
    let only = |quantity, name| times(quantity, pending(name));
    let foil = |card| NewDeckCard {
        finish: CardFinish::Foil,
        ..card
    };
    let shown = NewDeckCard {
        name: "Negar".to_owned(),
        ..real(2, "x")
    };
    let etched = |card| NewDeckCard {
        finish: CardFinish::Etched,
        ..card
    };
    let cases: [Import<'_>; 7] = [
        (
            "a proxy que só tem nome ganha a edição da lista",
            &[as_proxy(only(1, "Negate"))],
            &[real(1, "a")],
            &["1 a proxy"],
        ),
        (
            "a comum herda o acabamento que a lista não marcou",
            &[etched(real(1, "a"))],
            &[foil(only(2, "Negate")), only(3, "Negate")],
            &["2 a foil", "3 a etched"],
        ),
        (
            "a comum ao lado da marcada",
            &[foil(real(1, "a"))],
            &[foil(only(2, "Negate")), only(3, "Negate")],
            &["2 a foil", "3 a"],
        ),
        (
            "a marcada fica com a edição que o deck tem",
            &[real(1, "a")],
            &[real(2, "x"), foil(only(4, "Negate")), foil(real(3, "a"))],
            &["2 x", "7 a foil"],
        ),
        (
            "a cópia real usa a edição da real",
            &[],
            &[as_proxy(real(1, "a")), only(1, "Negate"), real(1, "b")],
            &["1 a proxy", "2 b"],
        ),
        (
            "a proxy pronta fica antes da que só tem nome",
            &[as_proxy(only(3, "Negar")), as_proxy(shown)],
            &[only(2, "Negate")],
            &["2 x proxy"],
        ),
        (
            "entre duas cartas, a que tem o nome",
            &[
                card(printing("Fire", "a")),
                card(printing("Zelo // Fire", "b")),
            ],
            &[only(2, "Zelo"), only(1, "Fire")],
            &["1 a", "2 b"],
        ),
    ];
    check_imports(&cases);
}

/// Cartas diferentes com um nome ou uma face em comum: a lista só mexe na que ela
/// cita, e o limite não as soma.
fn cards_that_share_a_name(file: &File) {
    let mut store = file.store();
    let bind = |quantity| times(quantity, card(printing("Bind", "x")));
    let split = |quantity| times(quantity, card(printing("Bind // Liberate", "y")));
    let only = |quantity, name| times(quantity, pending(name));
    let printed = |quantity, name| {
        let printing = Printing {
            printed_name: Some("Vinculo".to_owned()),
            ..printing(name, name)
        };
        times(quantity, card(printing))
    };
    let cases: [Import<'_>; 8] = [
        (
            "a pendente do deck é da que tem o nome inteiro",
            &[bind(4), split(3), only(1, "Bind")],
            &[bind(4)],
            &["4 x", "3 y"],
        ),
        (
            "lista sem edição",
            &[bind(4), split(3)],
            &[only(2, "Bind")],
            &["2 x", "3 y"],
        ),
        (
            "a face que só uma tem",
            &[bind(4), split(3)],
            &[only(2, "Liberate")],
            &["4 x", "2 y"],
        ),
        (
            "as duas na lista, com a pendente",
            &[bind(1), split(1)],
            &[bind(2), split(2), only(1, "Bind")],
            &["3 x", "2 y"],
        ),
        (
            "a face, se é a única",
            &[split(3)],
            &[only(4, "Bind")],
            &["4 y"],
        ),
        (
            "o nome impresso é das duas",
            &[printed(4, "Um"), printed(3, "Dois")],
            &[only(4, "Vinculo")],
            &["4 Um", "3 Dois", "4 pendente"],
        ),
        (
            "a pendente do deck que é das duas",
            &[printed(4, "Um"), printed(3, "Dois"), only(1, "Vinculo")],
            &[printed(2, "Um")],
            &["2 Um", "3 Dois", "1 pendente"],
        ),
        (
            "o nome que era das duas não passa para a outra",
            &[printed(4, "Um"), printed(3, "Dois")],
            &[card(printing("Um", "outra")), only(4, "Vinculo")],
            &["1 outra", "3 Dois", "4 pendente"],
        ),
    ];
    check_imports(&cases);

    let deck = new_deck(&mut store, "casual");
    for new in [bind(4), split(4), printed(4, "Um"), printed(4, "Dois")] {
        store.add_card(&deck, &new).unwrap();
        let over = over_in(&mut store, &deck, "modern");
        assert_eq!(over, [], "{}", new.name);
    }
    store.add_card(&deck, &only(1, "Vinculo")).unwrap();
    assert_eq!(over_in(&mut store, &deck, "modern"), []);
    store.add_card(&deck, &only(1, "Bind")).unwrap();
    let over = over_in(&mut store, &deck, "modern");
    assert_eq!(over, [("Bind".to_owned(), 5, 4)]);
}

/// A edição que tinha o nome impresso sai, e a lista continua a achar a carta por
/// ele. Vale também quando outra carta tem o mesmo nome: ela não perde cópias.
fn names_of_editions_that_left(_: &File) {
    let negate = |edition: &str, printed: Option<&str>| {
        card(Printing {
            printed_name: printed.map(str::to_owned),
            ..printing("Negate", edition)
        })
    };
    let before = |other: &str| {
        [
            times(3, negate("a", None)),
            as_proxy(negate("pt", Some("Negar"))),
            as_proxy(negate("es", Some("Anular"))),
            times(4, card(printing(other, "b"))),
        ]
    };
    let list = |one: &str, two: &str| [negate("a", None), pending(one), pending(two)];
    let cases = [
        ("Opt", ["Negar", "Anular"], vec!["3 Negate-a", "4 Opt-b"]),
        ("Opt", ["Anular", "Negar"], vec!["3 Negate-a", "4 Opt-b"]),
        // Também é face de outra carta, e nenhuma linha o exibe: fica à parte.
        (
            "Negar // Gelo",
            ["Negar", "Anular"],
            vec!["1 nome:Negar", "2 Negate-a", "4 Negar // Gelo-b"],
        ),
        // Nome inteiro das duas: fica pendente, à parte.
        (
            "Negar",
            ["Negar", "Anular"],
            vec!["1 nome:Negar", "2 Negate-a", "4 Negar-b"],
        ),
    ];
    for (other, [one, two], after) in cases {
        let mut store = blank();
        let deck = new_deck(&mut store, "casual");
        for card in before(other) {
            store.add_card(&deck, &card).unwrap();
        }
        let list = list(one, two);
        store.replace_cards(&deck, &list).unwrap();
        let found = cards(&store, &deck);
        let mut found: Vec<_> = found
            .iter()
            .map(|c| {
                let pending = || format!("nome:{}", c.name);
                let line = c.printing_id.clone().unwrap_or_else(pending);
                format!("{} {line}", c.quantity)
            })
            .collect();
        found.sort();
        assert_eq!(found, after, "{other}, {one}");
        let again = store.replace_cards(&deck, &list).unwrap();
        assert_eq!(again, CardsWritten::default(), "{other}, {one}");
    }
}

/// As impressões vistas em outro deck também dizem de quem é o nome. Se ele é de
/// duas cartas, nenhuma perde cópias, mesmo que só uma esteja no deck.
fn names_learned_elsewhere(_: &File) {
    let edition = |quantity, name: &str, printed: Option<&str>| {
        let edition = if printed.is_some() { "pt" } else { "a" };
        let printing = Printing {
            printed_name: printed.map(str::to_owned),
            ..printing(name, edition)
        };
        times(quantity, card(printing))
    };
    let negate = || edition(4, "Negate", None);
    let pt = |name| edition(1, name, Some("Negar"));
    let split = || edition(4, "Fire // Ice", Some("Fogo // Gelo"));
    let fire = || edition(4, "Fire", None);
    let cases = [
        (
            "de ninguém",
            vec![negate()],
            vec![],
            ("Negar", 1),
            vec!["1 Negar", "4 Negate-a"],
        ),
        (
            "só da carta do deck",
            vec![negate()],
            vec![pt("Negate")],
            ("Negar", 1),
            vec!["1 Negate-a"],
        ),
        (
            "só de outra carta",
            vec![negate()],
            vec![pt("Cancel")],
            ("Negar", 1),
            vec!["1 Negar", "4 Negate-a"],
        ),
        (
            "das duas, com uma no deck",
            vec![negate()],
            vec![pt("Cancel"), pt("Negate")],
            ("Negar", 1),
            vec!["1 Negar", "4 Negate-a"],
        ),
        (
            "face de uma, inteiro da outra",
            vec![fire(), split()],
            vec![edition(1, "Fire", Some("Fogo"))],
            ("Fogo", 2),
            vec!["2 Fogo", "4 Fire // Ice-pt", "4 Fire-a"],
        ),
        (
            "face de duas",
            vec![split()],
            vec![edition(1, "Zelo // Lar", Some("Gelo // Lar"))],
            ("Gelo", 2),
            vec!["2 Gelo", "4 Fire // Ice-pt"],
        ),
        (
            "face de uma só",
            vec![split()],
            vec![],
            ("Gelo", 2),
            vec!["2 Fire // Ice-pt"],
        ),
    ];
    for (case, before, learned, (name, quantity), after) in cases {
        let mut store = blank();
        let [deck, other] = [(); 2].map(|()| new_deck(&mut store, "casual"));
        for new in &before {
            store.add_card(&deck, new).unwrap();
        }
        for new in &learned {
            store.add_card(&other, new).unwrap();
        }
        let list = [times(quantity, pending(name))];
        store.replace_cards(&deck, &list).unwrap();
        let line = |c: &DeckCard| c.printing_id.clone().unwrap_or_else(|| c.name.clone());
        let found = cards(&store, &deck);
        let found = found.iter().map(|c| format!("{} {}", c.quantity, line(c)));
        assert_eq!(
            found.collect::<BTreeSet<_>>(),
            after.iter().map(|&line| line.to_owned()).collect(),
            "{case}"
        );
        let again = store.replace_cards(&deck, &list).unwrap();
        assert_eq!(again, CardsWritten::default(), "{case}");
    }
}

/// A pendente de duas faces é dona delas: se saísse do deck, a face passaria a ser
/// só da outra carta, e a mesma lista a reduziria na segunda vez.
fn loose_names_with_two_faces(_: &File) {
    let fire = |quantity, printed: Option<&str>| {
        let printing = Printing {
            printed_name: printed.map(str::to_owned),
            ..printing("Fire", "a")
        };
        times(quantity, card(printing))
    };
    let (gelo, both) = (|| pending("Gelo"), || pending("Fogo // Gelo"));
    let foil = |card| NewDeckCard {
        finish: CardFinish::Foil,
        ..card
    };
    let cases = [
        ("a de uma face é mais antiga", vec![gelo(), both()], gelo()),
        ("a de duas é mais antiga", vec![both(), gelo()], gelo()),
        (
            "só a de duas é proxy",
            vec![gelo(), as_proxy(both())],
            gelo(),
        ),
        (
            "só a de uma é proxy",
            vec![as_proxy(gelo()), both()],
            gelo(),
        ),
        (
            "acabamento da que sai",
            vec![foil(gelo()), both()],
            foil(gelo()),
        ),
        ("acabamento de nenhuma", vec![gelo(), both()], foil(gelo())),
        (
            "cópias das duas",
            vec![times(2, gelo()), both()],
            times(3, gelo()),
        ),
        (
            "as duas são proxy, de acabamentos diferentes",
            vec![as_proxy(foil(gelo())), as_proxy(both())],
            gelo(),
        ),
    ];
    for is_learned in [false, true] {
        for (case, before, asked) in &cases {
            let mut store = blank();
            let [deck, other] = [(); 2].map(|()| new_deck(&mut store, "casual"));
            // O nome impresso está no deck, ou só foi visto em outro.
            let printed = Some("Fogo");
            store
                .add_card(&deck, &fire(4, printed.filter(|_| !is_learned)))
                .unwrap();
            if is_learned {
                let mut seen = fire(1, printed);
                let mut printing = seen.printing.unwrap().into_printing();
                "pt".clone_into(&mut printing.id);
                seen.printing = Some(NewPrinting::Asked(printing));
                store.add_card(&other, &seen).unwrap();
            }
            for new in before {
                store.add_card(&deck, new).unwrap();
            }
            let list = [asked.clone(), pending("Fogo")];
            store.replace_cards(&deck, &list).unwrap();
            let after = cards(&store, &deck);
            let total = |name: &str| -> u32 {
                let same = after.iter().filter(|card| card.name == name);
                same.map(|card| card.quantity).sum()
            };
            assert_eq!((total("Fire"), total("Fogo")), (4, 1), "{case}: {after:?}");
            let copies = total("Gelo") + total("Fogo // Gelo");
            assert_eq!(copies, asked.quantity, "{case}: {after:?}");
            assert!(total("Fogo // Gelo") > 0, "{case}: {after:?}");
            // Proxy não muda de nome nem de acabamento.
            let is_old = |card: &&DeckCard| {
                let mut before = before.iter();
                before.any(|old| (&old.name, old.finish) == (&card.name, card.finish))
            };
            let mut proxies = after.iter().filter(|card| card.proxy);
            assert!(proxies.all(|card| is_old(&card)), "{case}: {after:?}");
            let again = store.replace_cards(&deck, &list).unwrap();
            assert_eq!(again, CardsWritten::default(), "{case}");
        }
    }
}

/// O nome que uma linha exibe numa zona serve à lista em outra, também depois que
/// ela sai.
fn names_shown_in_another_zone(_: &File) {
    let fire = |quantity, edition: &str, shown: &str| NewDeckCard {
        name: shown.to_owned(),
        ..times(quantity, card(printing("Fire", edition)))
    };
    let side = |new| in_zone(CardZone::Side, new);
    let loose = |quantity, name| times(quantity, pending(name));
    let cases = [
        (
            "a face é de uma pendente",
            vec![fire(4, "b", "Fire"), side(fire(3, "x", "Fogo"))],
            vec![
                loose(1, "Fogo"),
                side(fire(3, "a", "Fire")),
                loose(3, "Fogo // Zelo"),
            ],
            vec!["main 1 Fire-b", "main 3 Fogo // Zelo", "side 3 Fire-a"],
        ),
        (
            "as pendentes que usavam os nomes saem com a lista",
            vec![
                side(fire(3, "x", "Feuer")),
                side(fire(1, "y", "Fuego")),
                side(loose(1, "Feuer")),
                side(loose(1, "Fuego")),
            ],
            vec![side(fire(4, "a", "Fire"))],
            vec!["side 4 Fire-a"],
        ),
        (
            "dois nomes, com cópias para os dois",
            vec![
                fire(2, "a", "Fire"),
                side(fire(3, "x", "Fuego")),
                side(fire(1, "y", "Feuer")),
            ],
            vec![side(loose(2, "Feuer")), loose(1, "Fuego")],
            vec!["main 1 Fire-a", "side 2 Fire-x"],
        ),
    ];
    for (case, before, list, after) in cases {
        let mut store = blank();
        // A impressão guardada faz o nome ter dono sem ninguém o exibir.
        let other = new_deck(&mut store, "casual");
        let printed = Printing {
            printed_name: Some("Fogo".to_owned()),
            ..printing("Fire", "pt")
        };
        store.add_card(&other, &card(printed)).unwrap();
        let deck = new_deck(&mut store, "casual");
        for new in &before {
            store.add_card(&deck, new).unwrap();
        }
        store.replace_cards(&deck, &list).unwrap();
        let found = cards(&store, &deck);
        let mut found: Vec<_> = found
            .iter()
            .map(|c| {
                let line = c.printing_id.as_ref().unwrap_or(&c.name);
                format!("{} {} {line}", c.zone.code(), c.quantity)
            })
            .collect();
        found.sort();
        assert_eq!(found, after, "{case}");
        let again = store.replace_cards(&deck, &list).unwrap();
        assert_eq!(again, CardsWritten::default(), "{case}");
    }
}

/// A mesma impressão, com dados novos, para linhas de dois decks de uma vez.
fn one_printing_two_decks(file: &File) {
    let mut store = file.store();
    let decks = ["a", "b"].map(|_| new_deck(&mut store, "casual"));
    let ids = [("z", 0), ("a", 1)].map(|(edition, at): (_, usize)| {
        let new = card(printing("Opt", edition));
        store.add_card(&decks[at], &new).unwrap();
        id_of(&store, &decks[at], 0)
    });
    let changes = ids.map(|card| PrintingChange {
        card,
        printing: Printing {
            colors: vec![Color::Blue],
            ..printing("Opt", "a")
        },
        name: None,
        finish: None,
    });
    let written = store.set_card_printings(&changes).unwrap();
    assert_eq!(written.changed.len(), 2);
    let by_id = |deck: &DeckSummary| deck.id.0.clone();
    let (mut found, mut expected) = (written.decks, store.list_decks().unwrap());
    found.sort_by_key(by_id);
    expected.sort_by_key(by_id);
    assert_eq!(found, expected);
}

/// O nome que só a linha do deck exibe, sem estar na impressão, continua valendo
/// depois que ela sai, e não segura cópia nem proxy.
fn names_only_shown(file: &File) {
    let mut store = file.store();
    let shown = |quantity, name: &str, edition| NewDeckCard {
        name: name.to_owned(),
        ..times(quantity, card(printing("Negate", edition)))
    };
    let other = |name| times(4, card(printing(name, "b")));
    let before = |name| {
        [
            shown(3, "Negate", "a"),
            as_proxy(shown(1, "Negar", "c")),
            as_proxy(shown(1, "Anular", "d")),
            other(name),
        ]
    };
    let (one, two) = (pending("Negar"), pending("Anular"));
    let real = shown(1, "Negate", "a");
    let cases: [Import<'_>; 4] = [
        (
            "o nome não é de outra carta",
            &before("Opt"),
            &[real.clone(), one.clone(), two.clone()],
            &["3 a", "4 b"],
        ),
        (
            "o nome é face de outra",
            &before("Negar // Gelo"),
            &[real.clone(), two.clone(), one.clone()],
            &["3 a", "4 b"],
        ),
        (
            "o nome é o de outra",
            &before("Negar"),
            &[real, one.clone(), two.clone()],
            &["2 a", "4 b", "1 pendente"],
        ),
        (
            "a real não cede lugar à proxy",
            &[as_proxy(shown(1, "Negar", "a")), shown(3, "Fuego", "b")],
            &[one.clone(), pending("Fuego")],
            &["2 b"],
        ),
    ];
    check_imports(&cases);

    // O nome que também é de outra carta fica à parte, e ela não perde cópias.
    let deck = new_deck(&mut store, "casual");
    for card in before("Negar") {
        store.add_card(&deck, &card).unwrap();
    }
    for _ in 0..3 {
        store
            .replace_cards(&deck, &[one.clone(), two.clone()])
            .unwrap();
        let cards = cards(&store, &deck);
        let same = cards
            .iter()
            .find(|c| c.printing_id.as_deref() == Some("Negar-b"));
        assert_eq!(same.unwrap().quantity, 4);
    }
}

/// A lista sem edição não troca o que o deck já tem.
fn a_list_without_editions(_: &File) {
    let opt = |quantity, edition| times(quantity, card(printing("Opt", edition)));
    let only = |quantity| times(quantity, pending("Opt"));
    let foil = |card| NewDeckCard {
        finish: CardFinish::Foil,
        ..card
    };
    let deck: &[NewDeckCard] = &[opt(1, "a"), opt(3, "z")];
    let mixed: &[NewDeckCard] = &[opt(1, "a"), foil(opt(3, "a"))];
    let cases: [Import<'_>; 9] = [
        ("o mesmo total", deck, &[only(4)], &["1 a", "3 z"]),
        ("menos: corta da última", deck, &[only(2)], &["1 a", "1 z"]),
        ("só a primeira", deck, &[only(1)], &["1 a"]),
        (
            "mais: a edição da primeira",
            deck,
            &[only(6)],
            &["3 a", "3 z"],
        ),
        ("comum e foil", mixed, &[only(4)], &["1 a", "3 a foil"]),
        (
            "a marcada escolhe antes",
            mixed,
            &[only(1), foil(only(2))],
            &["1 a", "2 a foil"],
        ),
        (
            "a pendente também fica",
            &[opt(1, "a"), only(2)],
            &[only(3)],
            &["1 a", "2 pendente"],
        ),
        (
            "a lista cita uma das duas",
            deck,
            &[opt(2, "a"), only(2)],
            &["2 a", "2 z"],
        ),
        (
            "e o resto fica com a citada",
            &[opt(4, "a")],
            &[opt(1, "a"), only(3)],
            &["4 a"],
        ),
    ];
    check_imports(&cases);
}

/// Um nome aprendido por engano não prende a carta: quando o usuário diz que a
/// linha é de outra, ele passa a valer só para a nova.
fn a_corrected_name(file: &File) {
    let mut store = file.store();
    let deck = new_deck(&mut store, "casual");
    let wrong = NewDeckCard {
        name: "Negar".to_owned(),
        ..card(printing("Cancel", "a"))
    };
    store.add_card(&deck, &wrong).unwrap();
    let list = [times(2, pending("Negar"))];
    store.replace_cards(&deck, &list).unwrap();
    let change = PrintingChange {
        card: id_of(&store, &deck, 0),
        printing: printing("Negate", "a"),
        name: Some("Negar".to_owned()),
        finish: None,
    };
    store.set_card_printings(&[change]).unwrap();
    store
        .replace_cards(&deck, &[times(3, pending("Negar"))])
        .unwrap();
    let after = cards(&store, &deck);
    assert_eq!(after.len(), 1, "{after:?}");
    assert_eq!(after[0].printing_id.as_deref(), Some("Negate-a"));
    assert_eq!(after[0].quantity, 3);
}

/// O usuário corrige só o nome exibido: o antigo deixa de valer para a carta, a não ser
/// que outra linha dela ainda o exiba.
fn a_name_corrected_on_the_same_card(_: &File) {
    let shown = |name: &str, printing| NewDeckCard {
        name: name.to_owned(),
        ..times(4, card(printing))
    };
    for is_shown_elsewhere in [false, true] {
        let mut store = blank();
        let deck = new_deck(&mut store, "casual");
        let ice = shown("Fogo // Gelo", printing("Fire // Ice", "a"));
        store.add_card(&deck, &ice).unwrap();
        store
            .add_card(&deck, &shown("Gelo", printing("Zed", "a")))
            .unwrap();
        if is_shown_elsewhere {
            let other = shown("Gelo", printing("Zed", "b"));
            store
                .add_card(&deck, &in_zone(CardZone::Side, other))
                .unwrap();
        }
        store
            .replace_cards(&deck, &[times(4, pending("Gelo"))])
            .unwrap();
        let zed = cards(&store, &deck)
            .into_iter()
            .find(|card| card.printing_id.as_deref() == Some("Zed-a"))
            .unwrap();
        let change = PrintingChange {
            card: zed.id.clone(),
            printing: printing("Zed", "a"),
            name: Some("Zed".to_owned()),
            finish: None,
        };
        store.set_card_printings(&[change]).unwrap();
        store.replace_cards(&deck, &[pending("Gelo")]).unwrap();
        let after = cards(&store, &deck);
        let zed = after.iter().find(|card| card.id == zed.id).unwrap();
        let expected = if is_shown_elsewhere { 1 } else { 4 };
        assert_eq!(zed.quantity, expected, "{after:?}");
    }
}

/// O nome aprendido acompanha a carta que ganhou outro `oracle_id`.
fn a_learned_name_and_a_new_oracle_id(file: &File) {
    let mut store = file.store();
    let deck = new_deck(&mut store, "casual");
    let opt = |name: &str, oracle: &str| NewDeckCard {
        name: name.to_owned(),
        ..card(Printing {
            oracle_id: oracle.to_owned(),
            ..printing("Opt", "a")
        })
    };
    store.add_card(&deck, &opt("Optar", "velho")).unwrap();
    store.replace_cards(&deck, &[pending("Optar")]).unwrap();
    // A linha que exibia o nome sai, e a carta fica.
    let newer = |oracle: &str| {
        card(Printing {
            oracle_id: oracle.to_owned(),
            ..printing("Opt", "b")
        })
    };
    store.replace_cards(&deck, &[newer("velho")]).unwrap();
    let other = new_deck(&mut store, "casual");
    for card in [opt("Opt", "novo"), newer("novo")] {
        store.add_card(&other, &card).unwrap();
    }
    let list = [times(2, pending("Optar"))];
    store.replace_cards(&deck, &list).unwrap();
    assert_eq!(lines(&store, &deck), ["2 main Opt Opt-b"]);
}

/// Outra impressão da carta ficou guardada com o `oracle_id` velho: o nome aprendido
/// segue a linha do deck, e não fica com dois donos.
fn a_learned_name_with_two_oracle_ids(_: &File) {
    let opt = |name: &str, edition: &str, oracle: &str| NewDeckCard {
        name: name.to_owned(),
        ..card(Printing {
            oracle_id: oracle.to_owned(),
            ..printing("Opt", edition)
        })
    };
    // A outra impressão fica num deck que a usa, e depois em nenhum.
    for is_used in [true, false] {
        let mut store = blank();
        let deck = new_deck(&mut store, "casual");
        store.add_card(&deck, &opt("Optar", "a", "velho")).unwrap();
        store.replace_cards(&deck, &[pending("Optar")]).unwrap();
        let other = new_deck(&mut store, "casual");
        store.add_card(&other, &opt("Opt", "b", "velho")).unwrap();
        if !is_used {
            store.clear_deck(&other).unwrap();
        }
        let third = new_deck(&mut store, "casual");
        store.add_card(&third, &opt("Opt", "a", "novo")).unwrap();
        store
            .replace_cards(&deck, &[times(3, pending("Optar"))])
            .unwrap();
        assert_eq!(lines(&store, &deck), ["3 main Optar Opt-a"]);
    }
}

/// A pendente de duas faces, achada por um nome aprendido, sai do deck: a face
/// continua achando a mesma carta.
fn a_learned_name_with_two_faces(file: &File) {
    let mut store = file.store();
    let deck = new_deck(&mut store, "casual");
    let ice = |name: &str| NewDeckCard {
        name: name.to_owned(),
        ..card(printing("Fire // Ice", "a"))
    };
    store.add_card(&deck, &ice("Fogo // Gelo")).unwrap();
    let whole = pending("Fogo // Gelo");
    store
        .replace_cards(&deck, std::slice::from_ref(&whole))
        .unwrap();
    let newer = card(printing("Fire // Ice", "b"));
    store.replace_cards(&deck, &[newer]).unwrap();
    store.add_card(&deck, &as_proxy(whole)).unwrap();
    for _ in 0..2 {
        store.replace_cards(&deck, &[pending("Gelo")]).unwrap();
        assert_eq!(lines(&store, &deck), ["1 main Fire // Ice Fire // Ice-b"]);
    }
}

/// O que um deck aprendeu não muda a importação de outro.
fn a_learned_name_stays_in_its_deck(_: &File) {
    let shown = |quantity, name: &str, printing| NewDeckCard {
        name: name.to_owned(),
        ..times(quantity, card(printing))
    };
    let mut found = Vec::new();
    for is_taught in [false, true] {
        let mut store = blank();
        let [deck, other] = [(); 2].map(|()| new_deck(&mut store, "casual"));
        let ice = Printing {
            printed_name: Some("Fogo // Gelo".to_owned()),
            ..printing("Fire // Ice", "pt")
        };
        for card in [
            shown(4, "Fire // Ice", ice),
            shown(4, "Zed", printing("Zed", "a")),
        ] {
            store.add_card(&deck, &card).unwrap();
        }
        if is_taught {
            let zed = shown(1, "Gelo", printing("Zed", "a"));
            store.add_card(&other, &zed).unwrap();
            store.replace_cards(&other, &[pending("Gelo")]).unwrap();
            store.delete_deck(&other).unwrap();
        }
        store.replace_cards(&deck, &[pending("Gelo")]).unwrap();
        found.push(lines(&store, &deck));
    }
    assert_eq!(
        found[0],
        ["1 main Fire // Ice Fire // Ice-pt", "4 main Zed Zed-a"]
    );
    assert_eq!(found[0], found[1]);
}

/// O usuário corrige a carta da linha, já com outro nome exibido, ou tira a carta do
/// deck: o que o deck aprendeu dela não volta.
fn a_wrong_learned_name(_: &File) {
    let shown = |quantity, name: &str, printing| NewDeckCard {
        name: name.to_owned(),
        ..times(quantity, card(printing))
    };
    for is_removed in [false, true] {
        let mut store = blank();
        let deck = new_deck(&mut store, "casual");
        store
            .add_card(&deck, &shown(3, "Cancel", printing("Cancel", "a")))
            .unwrap();
        store
            .add_card(&deck, &shown(1, "Negar", printing("Cancel", "b")))
            .unwrap();
        store.replace_cards(&deck, &[pending("Negar")]).unwrap();
        assert_eq!(lines(&store, &deck), ["1 main Cancel Cancel-a"]);
        let line = id_of(&store, &deck, 0);
        if is_removed {
            store.remove_cards(&[line]).unwrap();
            let right = shown(1, "Negar", printing("Negate", "a"));
            store.add_card(&deck, &right).unwrap();
        } else {
            let change = PrintingChange {
                card: line,
                printing: printing("Negate", "a"),
                name: Some("Negar".to_owned()),
                finish: None,
            };
            store.set_card_printings(&[change]).unwrap();
        }
        let list = [times(2, pending("Negar"))];
        store.replace_cards(&deck, &list).unwrap();
        assert_eq!(lines(&store, &deck), ["2 main Negar Negate-a"]);
    }
}

/// O aviso conta as mesmas linhas, qualquer que seja a gravada.
fn limit_does_not_depend_on_the_line(file: &File) {
    let mut store = file.store();
    let deck = new_deck(&mut store, "casual");
    let shown = NewDeckCard {
        name: "Negar".to_owned(),
        ..times(2, card(printing("Negate", "a")))
    };
    let english = card(printing("Negate", "b"));
    for card in [shown, times(2, pending("Negar")), english] {
        store.add_card(&deck, &card).unwrap();
    }
    for line in cards(&store, &deck) {
        let quantity = line.quantity + 1;
        store.set_card_quantity(&line.id, quantity).unwrap();
        let over = over_in(&mut store, &deck, "modern");
        assert_eq!((over.len(), over[0].1), (1, 6), "{}", line.name);
        store.set_card_quantity(&line.id, line.quantity).unwrap();
    }
}

/// O Scryfall trocou o `oracle_id` de uma impressão: é a mesma carta.
fn a_new_oracle_id(file: &File) {
    let mut store = file.store();
    let deck = new_deck(&mut store, "casual");
    let opt = |oracle: &str| {
        let printing = Printing {
            oracle_id: oracle.to_owned(),
            ..printing("Opt", "a")
        };
        times(4, card(printing))
    };
    store.add_card(&deck, &opt("velho")).unwrap();
    let side = in_zone(CardZone::Side, opt("velho"));
    store.add_card(&deck, &side).unwrap();
    let (mut store, ()) = raw(store, |conn| {
        conn.execute_batch(
            "INSERT INTO collection (id, printing_id, oracle_id, name, name_norm, finish,
               condition, proxy, quantity, added_at)
             VALUES ('c', 'Opt-a', 'velho', 'Opt', 'opt', 'nonfoil', 'NM', 0, 1, 0);",
        )
        .unwrap();
    });
    let written = store.replace_cards(&deck, &[opt("novo")]).unwrap();
    assert_eq!(
        lines(&store, &deck),
        ["4 main Opt Opt-a", "4 side Opt Opt-a"]
    );
    // A tela recebe as duas linhas: só os dados da impressão mudaram.
    assert_eq!(written.changed, cards(&store, &deck));
    for card in &written.changed {
        assert_eq!(card.oracle_id.as_deref(), Some("novo"));
    }
    let (mut store, oracle) = raw(store, |conn| {
        let sql = "SELECT oracle_id FROM collection";
        conn.query_row(sql, [], |row| row.get::<_, String>(0))
            .unwrap()
    });
    assert_eq!(oracle, "novo");

    // O mesmo ao trocar para a edição que a linha já tem.
    let newer = PrintingChange {
        card: id_of(&store, &deck, 1),
        printing: Printing {
            oracle_text: "Compre um card.".to_owned(),
            ..opt("novo").printing.unwrap().into_printing()
        },
        name: None,
        finish: None,
    };
    let written = store
        .set_card_printings(std::slice::from_ref(&newer))
        .unwrap();
    assert_eq!(written.changed, cards(&store, &deck));
    let same = store.set_card_printings(&[newer]).unwrap();
    assert_eq!(same, CardsWritten::default());
}

fn joined_lines_point_to_the_other(file: &File) {
    let mut store = file.store();
    let deck = new_deck(&mut store, "casual");
    let zones = [CardZone::Main, CardZone::Side, CardZone::Maybe];
    for (zone, quantity) in zones.into_iter().zip([1, 2, 4]) {
        let line = in_zone(zone, times(quantity, card(printing("Opt", "a"))));
        store.add_card(&deck, &line).unwrap();
    }
    let ids: Vec<_> = cards(&store, &deck).into_iter().map(|c| c.id).collect();
    store.move_cards(&ids[..1], CardZone::Side).unwrap();
    store.move_cards(&ids[1..2], CardZone::Maybe).unwrap();
    store.remove_cards(&ids[2..]).unwrap();
    let (_, found) = raw(store, |conn| {
        ids.iter()
            .map(|DeckCardId(id)| {
                let sql = "SELECT quantity, merged_into FROM deck_cards
                           WHERE id = ?1 AND deleted_at IS NOT NULL";
                conn.query_row(sql, [id], |row| Ok((row.get(0)?, row.get(1)?)))
                    .unwrap()
            })
            .collect::<Vec<(u32, Option<String>)>>()
    });
    // Cada uma com a quantidade que tinha ao sair, e o caminho até a última. A
    // apagada pelo usuário não aponta para ninguém.
    let to = |line: usize| Some(ids[line].0.clone());
    assert_eq!(found, [(1, to(1)), (3, to(2)), (7, None)]);
}

fn importing_reuses_the_line(file: &File) {
    let mut store = file.store();
    let deck = new_deck(&mut store, "casual");
    let opt = |quantity, edition| times(quantity, card(printing("Opt", edition)));
    store.add_card(&deck, &opt(2, "a")).unwrap();
    store.add_card(&deck, &as_proxy(opt(1, "a"))).unwrap();
    let before = cards(&store, &deck);
    let written = store.replace_cards(&deck, &[opt(4, "b")]).unwrap();
    assert_eq!(
        lines(&store, &deck),
        ["3 main Opt Opt-b", "1 main Opt Opt-a proxy"]
    );
    assert_eq!(id_of(&store, &deck, 0), before[0].id);
    assert_eq!((written.changed.len(), written.removed.len()), (1, 0));
    // Uma por duas: não se sabe qual é qual.
    let written = store
        .replace_cards(&deck, &[opt(2, "c"), opt(2, "d")])
        .unwrap();
    assert_eq!(written.removed, [before[0].id.clone()]);
}

/// A linha que sai porque a lista trocou a edição aponta para a que ficou. A que a
/// lista só reduziu a zero, não.
fn importing_joins_lines(file: &File) {
    type Lines<'a> = &'a [(u32, &'a str)];
    let mut store = file.store();
    let list = |lines: Lines<'_>| -> Vec<NewDeckCard> {
        let line = |&(quantity, edition): &(u32, &str)| match edition {
            "" => times(quantity, pending("Opt")),
            _ => times(quantity, card(printing("Opt", edition))),
        };
        lines.iter().map(line).collect()
    };
    let cases: [(Lines<'_>, Lines<'_>, &[&str]); 6] = [
        (&[(2, "a"), (2, "b")], &[(4, "a")], &["2 b > a"]),
        (&[(2, "a"), (2, "b")], &[(4, "c")], &["2 a > c", "2 b > c"]),
        (&[(2, "a"), (2, "b")], &[(3, "a")], &["2 b > a"]),
        (&[(2, "a"), (2, "b")], &[(2, "a")], &["2 b"]),
        (&[(1, "a"), (3, "z")], &[(1, "")], &["3 z"]),
        // Só uma cópia mudou de lugar: a segunda linha não tem para onde ir.
        (
            &[(2, "a"), (2, "b"), (1, "c")],
            &[(3, "a")],
            &["2 b > a", "1 c"],
        ),
    ];
    for (before, after, gone) in cases {
        let deck = new_deck(&mut store, "casual");
        for card in list(before) {
            store.add_card(&deck, &card).unwrap();
        }
        let written = store.replace_cards(&deck, &list(after)).unwrap();
        assert_eq!(written.removed.len(), gone.len());
        let (next, found) = raw(store, |conn| {
            let sql = "SELECT gone.quantity || ' ' || substr(gone.printing_id, 5)
                         || COALESCE(' > ' || substr(kept.printing_id, 5), '')
                       FROM deck_cards gone LEFT JOIN deck_cards kept ON kept.id = gone.merged_into
                       WHERE gone.deck_id = ?1 AND gone.deleted_at IS NOT NULL
                       ORDER BY gone.added_at, gone.rowid";
            let mut select = conn.prepare(sql).unwrap();
            let rows = select.query_map([&deck.0], |row| row.get(0)).unwrap();
            rows.collect::<Result<Vec<String>, _>>().unwrap()
        });
        store = next;
        assert_eq!(found, gone, "{before:?} com {after:?}");
    }
}

fn bad_printings(file: &File) {
    let mut store = file.store();
    let deck = new_deck(&mut store, "casual");
    store.add_card(&deck, &card(printing("Opt", "a"))).unwrap();
    let before = store.read_deck(&deck).unwrap();
    let opt = printing("Opt", "a");
    let no_id = Printing {
        id: String::new(),
        ..opt.clone()
    };
    let no_oracle = Printing {
        oracle_id: " ".to_owned(),
        ..opt
    };
    for printing in [no_id, no_oracle] {
        let new = card(printing.clone());
        let change = PrintingChange {
            card: before.cards[0].id.clone(),
            printing,
            name: None,
            finish: None,
        };
        for result in [
            store.add_card(&deck, &new),
            store.replace_cards(&deck, &[new]),
            store.set_card_printings(&[change]),
        ] {
            assert!(matches!(result, Err(StoreError::Invalid(_))), "{result:?}");
        }
    }
    assert_eq!(store.read_deck(&deck).unwrap(), before);
}

fn schema_refuses_unknown_codes(file: &File) {
    let mut store = file.store();
    let deck = new_deck(&mut store, "casual");
    store.add_card(&deck, &card(printing("Opt", "a"))).unwrap();
    raw(store, |conn| {
        conn.execute_batch(
            "INSERT INTO collection (id, name, name_norm, finish, condition, proxy, quantity,
               added_at) VALUES ('c', 'Opt', 'opt', 'nonfoil', 'NM', 0, 1, 0);",
        )
        .unwrap();
        let both = ["deck_cards", "collection"];
        let run =
            |table: &str, change: &str| conn.execute_batch(&format!("UPDATE {table} SET {change}"));
        for change in [
            "quantity = 0",
            "quantity = -1, deleted_at = 1",
            "quantity = 4294967296",
            "finish = 'brilhante'",
            "tags = 'azul'",
            "tags = 'null'",
            "tags = '{}'",
            "base = '{'",
            "merged_into = id, deleted_at = 1",
            "merged_into = 'outra', deleted_at = 1",
        ] {
            for table in both {
                assert!(run(table, change).is_err(), "{table}: {change}");
            }
        }
        run("deck_cards", "zone = 'banco'").unwrap_err();
        run("collection", "condition = 'nova'").unwrap_err();
        for zone in ["main", "side", "maybe", "commander", "companion"] {
            assert!(CardZone::from_code(zone).is_some());
            run("deck_cards", &format!("zone = '{zone}'")).unwrap();
        }
        for finish in ["nonfoil", "foil", "etched"] {
            assert!(CardFinish::from_code(finish).is_some());
            run("deck_cards", &format!("finish = '{finish}'")).unwrap();
        }
        for condition in ["NM", "SP", "MP", "HP", "DMG"] {
            run("collection", &format!("condition = '{condition}'")).unwrap();
        }
        for table in both {
            run(table, "tags = '[]', base = '{}'").unwrap();
            run(table, "quantity = 0, deleted_at = 1").unwrap();
        }
    });
}

/// `[]` é "sem etiqueta"; vazio (`NULL`) é a automática, e ganha.
fn joining_empty_tags(file: &File) {
    let mut store = file.store();
    for (main, side, joined) in [
        ("'[]'", "NULL", None),
        ("NULL", "'[]'", None),
        ("'[]'", "'[]'", Some("[]")),
        ("NULL", "'[\"azul\"]'", Some("[\"azul\"]")),
        ("'[\"azul\"]'", "'[]'", Some("[\"azul\"]")),
    ] {
        let deck = new_deck(&mut store, "casual");
        let opt = || card(printing("Opt", "a"));
        store.add_card(&deck, &opt()).unwrap();
        store
            .add_card(&deck, &in_zone(CardZone::Side, opt()))
            .unwrap();
        store = raw(store, |conn| {
            conn.execute_batch(&format!(
                "UPDATE deck_cards SET tags = IIF(zone = 'main', {main}, {side})
                 WHERE deck_id = '{}'",
                deck.0
            ))
            .unwrap();
        })
        .0;
        let moved = [id_of(&store, &deck, 0)];
        store.move_cards(&moved, CardZone::Side).unwrap();
        let (next, tags) = raw(store, |conn| {
            let sql = "SELECT tags FROM deck_cards WHERE deck_id = ?1 AND deleted_at IS NULL";
            conn.query_row(sql, [&deck.0], |row| row.get::<_, Option<String>>(0))
                .unwrap()
        });
        store = next;
        assert_eq!(tags.as_deref(), joined, "{main} com {side}");
    }

    // A linha que a lista só reduziu a zero não passa as etiquetas adiante.
    let deck = new_deck(&mut store, "casual");
    for edition in ["a", "z"] {
        let opt = card(printing("Opt", edition));
        store.add_card(&deck, &opt).unwrap();
    }
    let (mut store, ()) = raw(store, |conn| {
        let sql = "UPDATE deck_cards SET tags = json_array(printing_id) WHERE deck_id = ?1";
        conn.execute(sql, [&deck.0]).unwrap();
    });
    let written = store.replace_cards(&deck, &[pending("Opt")]).unwrap();
    assert_eq!((written.changed.len(), written.removed.len()), (0, 1));
}

/// O aparelho e o navegador têm de usar o mesmo SQLite. Ao atualizar um, este
/// teste para no outro.
fn sqlite_version(_: &File) {
    assert_eq!(rusqlite::version(), "3.55.0");
}

fn reopening(file: &File) {
    let mut store = file.store();
    let deck = new_deck(&mut store, "modern");
    store
        .add_card(&deck, &card(printing("Opt", "dmr")))
        .unwrap();
    let before = store.read_deck(&deck).unwrap();
    store.into_connection().close().unwrap();
    let store = file.store();
    assert_eq!(store.read_deck(&deck).unwrap(), before);
    // Banco de versão mais nova não abre, e não é tocado.
    let conn = store.into_connection();
    let supported = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    conn.execute_batch("PRAGMA user_version = 99").unwrap();
    conn.close().unwrap();
    let newer = StoreError::NewerSchema {
        found: 99,
        supported,
    };
    assert_eq!(Store::new(file.connect()).unwrap_err(), newer);
}

fn random_writes(_: &File) {
    random::run();
}

fn no_door_passes_the_limit(_: &File) {
    random::within_the_limit();
}

fn adding_a_list_is_adding_each_card(_: &File) {
    random::add_lists();
}

fn adding_a_list(file: &File) {
    let mut store = file.store();
    let deck = new_deck(&mut store, "casual");
    let opt = |edition| card(printing("Opt", edition));
    store.add_card(&deck, &times(2, opt("a"))).unwrap();
    let kept = store.read_deck(&deck).unwrap();

    // A repetida, a que já está no deck e a sugerida, que soma à de mais cópias.
    let list = [
        times(2, opt("a")),
        opt("b"),
        opt("a"),
        times(3, suggested(printing("Opt", "c"))),
        pending("Negate"),
        in_zone(CardZone::Side, opt("a")),
    ];
    let written = store.add_cards(&deck, &list).unwrap();
    let lines = |cards: &[DeckCard]| -> Vec<(CardZone, Option<String>, u32)> {
        let line = |card: &DeckCard| (card.zone, card.printing_id.clone(), card.quantity);
        cards.iter().map(line).collect()
    };
    let main = |edition: &str, quantity| {
        let id = Some(format!("Opt-{edition}"));
        (CardZone::Main, id, quantity)
    };
    let expected = [
        main("a", 8),
        main("b", 1),
        (CardZone::Main, None, 1),
        (CardZone::Side, Some("Opt-a".to_owned()), 1),
    ];
    assert_eq!(lines(&written.changed), expected);
    assert_eq!(written.changed[0].id, kept.cards[0].id);
    assert_eq!(written.removed, []);
    // Um aviso por carta, com todas as edições dela.
    let over = over_in(&mut store, &deck, "modern");
    assert_eq!(over, [("Opt".to_owned(), 10, 4)]);
    let deck_now = store.read_deck(&deck).unwrap();
    assert_eq!(written.decks, std::slice::from_ref(&deck_now.summary));
    assert_eq!(lines(&deck_now.cards), expected);

    // Nada entra se uma não serve, e o erro diz qual.
    let nameless = NewDeckCard {
        name: " ".to_owned(),
        ..opt("a")
    };
    let nothing = times(0, opt("d"));
    let too_many = times(u32::MAX, opt("a"));
    for (bad, reason) in [
        (nameless, "carta 2 da lista: carta sem nome"),
        (nothing, "carta 2 da lista (Opt): carta com quantidade zero"),
        (
            too_many,
            "carta 2 da lista (Opt): a soma das cópias de Opt passa de 4.294.967.295",
        ),
    ] {
        let error = store.add_cards(&deck, &[opt("novo"), bad]).unwrap_err();
        assert_eq!(error, StoreError::Invalid(reason.into()));
    }
    // Também quando só não cabe com outra da própria lista.
    let most = times(u32::MAX, opt("e"));
    let error = store.add_cards(&deck, &[most.clone(), opt("e")]);
    assert!(error.unwrap_err().to_string().contains("carta 2 da lista"));
    let gone = DeckId("não há".to_owned());
    let error = store.add_cards(&gone, &[opt("a")]).unwrap_err();
    assert_eq!(error, StoreError::NotFound);
    let empty = store.add_cards(&deck, &[]).unwrap();
    assert_eq!(empty, CardsWritten::default());
    assert_eq!(store.read_deck(&deck).unwrap(), deck_now);
    // O máximo cabe.
    let written = store.add_cards(&deck, &[most]).unwrap();
    assert_eq!(written.changed[0].quantity, u32::MAX);
}

/// A sugerida soma à linha que a carta já tem.
fn adding_a_suggested_edition(_: &File) {
    let opt = |quantity, edition| times(quantity, card(printing("Opt", edition)));
    let loose = |quantity| times(quantity, pending("Opt"));
    let new = || times(3, suggested(printing("Opt", "novo")));
    let foil = |card| NewDeckCard {
        finish: CardFinish::Foil,
        ..card
    };
    let side = |card| in_zone(CardZone::Side, card);
    let cases: [Suggestion; 13] = [
        ("deck vazio", vec![], vec![new()], &["3 main Opt Opt-novo"]),
        (
            "a de outra edição",
            vec![opt(1, "a")],
            vec![new()],
            &["4 main Opt Opt-a"],
        ),
        (
            "a de mais cópias",
            vec![opt(1, "a"), opt(2, "b")],
            vec![new()],
            &["1 main Opt Opt-a", "5 main Opt Opt-b"],
        ),
        (
            "a de mais cópias, mesmo tendo a edição sugerida",
            vec![opt(1, "novo"), opt(2, "b")],
            vec![new()],
            &["1 main Opt Opt-novo", "5 main Opt Opt-b"],
        ),
        (
            "no empate, a primeira",
            vec![opt(2, "b"), opt(2, "a")],
            vec![new()],
            &["2 main Opt Opt-a", "5 main Opt Opt-b"],
        ),
        (
            "outra zona, outro acabamento e proxy não servem",
            vec![side(opt(4, "a")), foil(opt(4, "a")), as_proxy(opt(4, "a"))],
            vec![new()],
            &[
                "3 main Opt Opt-novo",
                "4 main Opt Opt-a foil",
                "4 main Opt Opt-a proxy",
                "4 side Opt Opt-a",
            ],
        ),
        (
            "a proxy soma à proxy",
            vec![opt(4, "b"), as_proxy(opt(1, "a"))],
            vec![as_proxy(new())],
            &["4 main Opt Opt-a proxy", "4 main Opt Opt-b"],
        ),
        (
            "a pendente ganha a edição",
            vec![loose(2)],
            vec![new()],
            &["5 main Opt Opt-novo"],
        ),
        (
            "a pendente de mais cópias soma, e fica como está ao lado da que tem edição",
            vec![opt(1, "a"), loose(2)],
            vec![new()],
            &["1 main Opt Opt-a", "5 main Opt pendente"],
        ),
        (
            "a que tem edição ganha da pendente de menos cópias",
            vec![opt(2, "a"), loose(1)],
            vec![new()],
            &["1 main Opt pendente", "5 main Opt Opt-a"],
        ),
        (
            "a edição em outro acabamento também deixa a pendente como está",
            vec![foil(opt(1, "a")), loose(2)],
            vec![new()],
            &["1 main Opt Opt-a foil", "5 main Opt pendente"],
        ),
        (
            "outra carta não serve",
            vec![times(4, card(printing("Negate", "a")))],
            vec![new()],
            &["3 main Opt Opt-novo", "4 main Negate Negate-a"],
        ),
        (
            "a pedida fica na edição dela",
            vec![opt(4, "a"), loose(4)],
            vec![opt(1, "novo")],
            &[
                "1 main Opt Opt-novo",
                "4 main Opt Opt-a",
                "4 main Opt pendente",
            ],
        ),
    ];
    check_additions(cases);
}

/// Soma cada caso num banco novo, com uma chamada e com a outra. A ordem das linhas não importa.
fn check_additions(cases: [Suggestion; 13]) {
    for (case, before, list, expected) in cases {
        for at_once in [false, true] {
            let mut store = blank();
            let deck = new_deck(&mut store, "casual");
            store.add_cards(&deck, &before).unwrap();
            let count = store.read_deck(&deck).unwrap().cards.len();
            assert_eq!(count, before.len(), "{case}");
            if at_once {
                store.add_cards(&deck, &list).unwrap();
            } else {
                store.add_card(&deck, &list[0]).unwrap();
            }
            let mut found = lines(&store, &deck);
            found.sort();
            assert_eq!(found, expected, "{case}");
        }
    }
}

/// A linha do backup tem a impressão e não diz a carta. A sugerida a acha pelo nome, haja ou não
/// uma pendente na zona.
fn adding_beside_a_line_from_a_backup(_: &File) {
    for beside in [None, Some("Negate"), Some("Opt")] {
        let mut store = blank();
        let deck = new_deck(&mut store, "casual");
        let opt = times(4, card(printing("Opt", "a")));
        store.add_card(&deck, &opt).unwrap();
        if let Some(name) = beside {
            store.add_card(&deck, &pending(name)).unwrap();
        }
        store = raw(store, |conn| {
            conn.execute_batch("UPDATE deck_cards SET oracle_id = NULL; DELETE FROM printings;")
                .unwrap();
        })
        .0;
        let new = suggested(printing("Opt", "novo"));
        store.add_card(&deck, &new).unwrap();
        let found = lines(&store, &deck);
        assert_eq!(found[0], "5 main Opt Opt-a", "{beside:?}");
        assert_eq!(found.len(), 1 + usize::from(beside.is_some()));
    }
}

/// Uma carta só também não perde cópias calada.
fn adding_too_many(file: &File) {
    let mut store = file.store();
    let deck = new_deck(&mut store, "casual");
    let opt = card(printing("Opt", "a"));
    store
        .add_card(&deck, &times(u32::MAX, opt.clone()))
        .unwrap();
    let before = store.read_deck(&deck).unwrap();
    let error = store.add_card(&deck, &opt).unwrap_err();
    let reason = "a soma das cópias de Opt passa de 4.294.967.295";
    assert_eq!(error, StoreError::Invalid(reason.into()));
    assert_eq!(store.read_deck(&deck).unwrap(), before);
}

type Step = fn(&mut Store, &DeckId) -> Result<(), StoreError>;

/// Gravações de várias linhas, uma depois da outra no mesmo deck, com o mínimo
/// de passos de cada uma.
const WRITES: [(&str, u32, Step); 10] = [
    ("importar", 60, |store, deck| {
        let list: Vec<_> = (0..30).map(|n| numbered(n, "a")).collect();
        store.replace_cards(deck, &list).map(drop)
    }),
    ("importar por cima", 62, |store, deck| {
        let edition = |n| if n < 15 { "a" } else { "b" };
        let side = [0, 1].map(|n| in_zone(CardZone::Side, numbered(n, "a")));
        let list: Vec<_> = (0..30)
            .map(|n| times(2, numbered(n, edition(n))))
            .chain(side)
            .collect();
        store.replace_cards(deck, &list).map(drop)
    }),
    ("adicionar", 2, |store, deck| {
        store.add_card(deck, &card(printing("Nova", "a"))).map(drop)
    }),
    ("somar uma lista", 60, |store, deck| {
        let list: Vec<_> = (20..50).map(|n| numbered(n, "a")).collect();
        store.add_cards(deck, &list).map(drop)
    }),
    ("mover, juntando", 8, |store, deck| {
        store
            .move_cards(&first(store, deck, 4), CardZone::Side)
            .map(drop)
    }),
    ("proxy", 8, |store, deck| {
        store
            .set_cards_proxy(&first(store, deck, 4), true)
            .map(drop)
    }),
    ("trocar edição", 6, |store, deck| {
        let change = |card| PrintingChange {
            card,
            printing: printing("Outra", "z"),
            name: None,
            finish: None,
        };
        let changes: Vec<_> = first(store, deck, 2).into_iter().map(change).collect();
        store.set_card_printings(&changes).map(drop)
    }),
    ("remover", 3, |store, deck| {
        store.remove_cards(&first(store, deck, 3)).map(drop)
    }),
    ("reordenar", 2, |store, _| {
        let mut decks: Vec<_> = store.list_decks()?.into_iter().map(|d| d.id).collect();
        decks.reverse();
        store.reorder_decks(&decks)
    }),
    ("esvaziar", 20, |store, deck| {
        store.clear_deck(deck).map(drop)
    }),
];

fn numbered(number: usize, edition: &str) -> NewDeckCard {
    card(printing(&format!("Carta {number}"), edition))
}

fn first(store: &Store, deck: &DeckId, count: usize) -> Vec<DeckCardId> {
    let some = cards(store, deck).into_iter().take(count);
    some.map(|card| card.id).collect()
}

/// Cada gravação é interrompida em cada um dos seus passos, do primeiro ao
/// último, e só depois entra inteira.
fn failures_change_nothing(file: &File) {
    let mut store = file.store();
    let deck = new_deck(&mut store, "modern");
    store.create_deck("Outro", None).unwrap();
    for (name, at_least, write) in WRITES {
        let mut failures = 0;
        loop {
            let (mut armed, before) = raw(store, |conn| {
                arm(conn, failures + 1);
                dump(conn)
            });
            let result = write(&mut armed, &deck);
            let (next, after) = raw(armed, dump);
            store = next;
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

/// Liga o banco à interface do núcleo, como farão o worker e a casca.
struct Local(Rc<RefCell<Store>>);

impl Local {
    fn run<T: 'static>(
        &self,
        work: impl FnOnce(&mut Store) -> Result<T, StoreError> + 'static,
    ) -> Reply<T> {
        let store = Rc::clone(&self.0);
        Box::pin(async move { work(&mut store.borrow_mut()) })
    }
}

impl DeckStore for Local {
    fn lacks_card_data(&self) -> Reply<bool> {
        self.run(|s| s.lacks_card_data())
    }
    fn list(&self) -> Reply<Vec<DeckSummary>> {
        self.run(|s| s.list_decks())
    }
    fn read(&self, deck: DeckId) -> Reply<Deck> {
        self.run(move |s| s.read_deck(&deck))
    }
    fn create(&self, name: String, format: Option<String>) -> Reply<DeckSummary> {
        self.run(move |s| s.create_deck(&name, format.as_deref()))
    }
    fn update(&self, deck: DeckId, change: DeckChange) -> Reply<DeckWritten> {
        self.run(move |s| s.update_deck(&deck, &change))
    }
    fn reorder(&self, decks: Vec<DeckId>) -> Reply<()> {
        self.run(move |s| s.reorder_decks(&decks))
    }
    fn delete(&self, deck: DeckId) -> Reply<()> {
        self.run(move |s| s.delete_deck(&deck))
    }
    fn add_card(&self, deck: DeckId, card: NewDeckCard) -> Reply<CardsWritten> {
        self.run(move |s| s.add_card(&deck, &card))
    }
    fn add_cards(&self, deck: DeckId, cards: Vec<NewDeckCard>) -> Reply<CardsWritten> {
        self.run(move |s| s.add_cards(&deck, &cards))
    }
    fn set_quantity(&self, card: DeckCardId, quantity: u32) -> Reply<CardsWritten> {
        self.run(move |s| s.set_card_quantity(&card, quantity))
    }
    fn remove_cards(&self, cards: Vec<DeckCardId>) -> Reply<CardsWritten> {
        self.run(move |s| s.remove_cards(&cards))
    }
    fn clear(&self, deck: DeckId) -> Reply<CardsWritten> {
        self.run(move |s| s.clear_deck(&deck))
    }
    fn move_cards(&self, cards: Vec<DeckCardId>, zone: CardZone) -> Reply<CardsWritten> {
        self.run(move |s| s.move_cards(&cards, zone))
    }
    fn set_proxy(&self, cards: Vec<DeckCardId>, proxy: bool) -> Reply<CardsWritten> {
        self.run(move |s| s.set_cards_proxy(&cards, proxy))
    }
    fn tag_cards(&self, cards: Vec<DeckCardId>, edit: TagEdit) -> Reply<CardsWritten> {
        self.run(move |s| s.tag_cards(&cards, &edit))
    }
    fn set_printings(&self, changes: Vec<PrintingChange>) -> Reply<CardsWritten> {
        self.run(move |s| s.set_card_printings(&changes))
    }
    fn replace_cards(&self, deck: DeckId, cards: Vec<NewDeckCard>) -> Reply<CardsWritten> {
        self.run(move |s| s.replace_cards(&deck, &cards))
    }
}

/// O valor de uma resposta que não espera nada.
fn ready<T>(mut reply: Reply<T>) -> Result<T, StoreError> {
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    match reply.as_mut().poll(&mut context) {
        std::task::Poll::Ready(value) => value,
        std::task::Poll::Pending => Err(StoreError::Failed("ficou esperando".to_owned())),
    }
}

fn through_the_interface(file: &File) {
    let decks: Rc<dyn DeckStore> = Rc::new(Local(Rc::new(RefCell::new(file.store()))));
    let id = ready(decks.create("Deck".to_owned(), None)).unwrap().id;
    let added = ready(decks.add_card(id.clone(), card(printing("Opt", "dmr")))).unwrap();
    let line = added.changed[0].id.clone();
    ready(decks.set_quantity(line.clone(), 3)).unwrap();
    ready(decks.move_cards(vec![line], CardZone::Side)).unwrap();
    let deck = ready(decks.read(id)).unwrap();
    assert_eq!(
        (deck.cards[0].quantity, deck.cards[0].zone),
        (3, CardZone::Side)
    );
    assert_eq!(ready(decks.list()).unwrap(), [deck.summary]);
}

/// Só mede: 100 decks de 100 cartas.
fn timings(file: &File) {
    let mut store = file.store();
    let list = |number: usize, edition: &str| -> Vec<NewDeckCard> {
        let card = |n| card(printing(&format!("Carta {}", number * 50 + n), edition));
        (0..100).map(card).collect()
    };
    let start = now_ms();
    let mut deck = DeckId(String::new());
    for number in 0..100 {
        deck = new_deck(&mut store, "commander");
        store.replace_cards(&deck, &list(number, "a")).unwrap();
    }
    say(&format!("criar 100 decks: {:.0} ms", now_ms() - start));

    // O pior caso: cada sugerida procura entre pendentes que não são dela.
    let apart = new_deck(&mut store, "commander");
    let missing: Vec<_> = (0..100).map(|n| pending(&format!("Falta {n}"))).collect();
    store.add_cards(&apart, &missing).unwrap();
    let mut measure = |name: &str, work: &mut dyn FnMut(&mut Store, usize)| {
        let mut all: Vec<f64> = (0..20)
            .map(|turn| {
                let start = now_ms();
                work(&mut store, turn);
                now_ms() - start
            })
            .collect();
        all.sort_by(f64::total_cmp);
        say(&format!(
            "{name}: mediana {:.0} ms, pior {:.0} ms",
            all[10], all[19]
        ));
    };
    measure("listar decks", &mut |store, _| {
        assert_eq!(store.list_decks().unwrap().len(), 101);
    });
    measure("abrir um deck", &mut |store, _| {
        assert_eq!(cards(store, &deck).len(), 100);
    });
    measure("substituir a lista, mesma edição", &mut |store, _| {
        store.replace_cards(&deck, &list(99, "a")).unwrap();
    });
    measure("substituir a lista, outra edição", &mut |store, turn| {
        let edition = if turn % 2 == 0 { "b" } else { "a" };
        store.replace_cards(&deck, &list(99, edition)).unwrap();
    });
    let list: Vec<_> = (0..100).map(|n| pending(&format!("Carta {n}"))).collect();
    measure(
        "substituir por uma lista não identificada",
        &mut |store, _| {
            store.replace_cards(&deck, &list).unwrap();
        },
    );
    for size in [100, 500] {
        let list: Vec<_> = (0..size).map(|n| numbered(n, "a")).collect();
        measure(&format!("somar {size} linhas"), &mut |store, _| {
            store.add_cards(&deck, &list).unwrap();
        });
    }
    for size in [100, 500, 2_000] {
        let list: Vec<_> = (0..size)
            .map(|n| suggested(printing(&format!("Carta {n}"), "a")))
            .collect();
        let name = format!("somar {size} sugeridas com 100 pendentes");
        measure(&name, &mut |store, _| {
            store.add_cards(&apart, &list).unwrap();
        });
    }
    measure("adicionar uma carta", &mut |store, _| {
        store
            .add_card(&deck, &card(printing("Opt", "dmr")))
            .unwrap();
    });
}
