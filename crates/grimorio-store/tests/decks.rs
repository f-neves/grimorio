//! Bateria dos decks, igual no aparelho e no navegador.
#![expect(
    clippy::unwrap_used,
    reason = "num teste, o erro inesperado deve parar tudo"
)]

mod common;

use std::cell::RefCell;
use std::fmt::Write;
use std::rc::Rc;

use common::{File, battery, card, creature, now_ms, pending, printing, say};
use grimorio_core::card_meta::Color;
use grimorio_core::csv::CardFinish;
use grimorio_core::deck_import::CardZone;
use grimorio_core::decks::{
    CardsWritten, Deck, DeckCard, DeckCardId, DeckChange, DeckId, DeckStore, DeckSummary,
    DeckWritten, NewDeckCard, OverLimit, Printing, PrintingChange,
};
use grimorio_core::storage::{Reply, StoreError};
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
    deck_list
    deck_order
    importing_a_list
    importing_over_proxies
    reopening
    failures_change_nothing
    through_the_interface
    timings
}

fn new_deck(store: &mut Store, format: &str) -> DeckId {
    store.create_deck("Deck", Some(format)).unwrap().id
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

/// A coleção ainda não tem caso de uso: confere o índice do esquema.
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
        Err(StoreError::Invalid("carta sem nome"))
    );
}

fn limit_counts_the_card(file: &File) {
    let mut store = file.store();
    let deck = new_deck(&mut store, "modern");
    let over = |written: CardsWritten| -> Vec<(String, u64, u32)> {
        let plain = |o: OverLimit| (o.name, o.copies, o.limit);
        written.over_limit.into_iter().map(plain).collect()
    };
    let opt = |edition| card(printing("Opt", edition));
    assert_eq!(
        over(store.add_card(&deck, &times(2, opt("dmr"))).unwrap()),
        []
    );
    let side = in_zone(CardZone::Side, times(2, opt("inv")));
    assert_eq!(over(store.add_card(&deck, &side).unwrap()), []);
    // O maybeboard não conta.
    let maybe = in_zone(CardZone::Maybe, times(9, opt("inv")));
    assert_eq!(over(store.add_card(&deck, &maybe).unwrap()), []);
    // A pendente é a mesma carta, pelo nome. Nada é cortado.
    let fifth = over(store.add_card(&deck, &pending("opt")).unwrap());
    assert_eq!(fifth, [("opt".to_owned(), 5, 4)]);
    assert_eq!(cards(&store, &deck).len(), 4);
    // Só fala da carta gravada.
    assert_eq!(
        over(store.add_card(&deck, &card(printing("Elfo", "a"))).unwrap()),
        []
    );

    // Texto da carta e terreno básico.
    let seven = Printing {
        oracle_text: "A deck can have up to seven cards named Anões.".to_owned(),
        ..printing("Anões", "eld")
    };
    let forest = Printing {
        type_line: "Basic Land".to_owned(),
        ..printing("Forest", "one")
    };
    assert_eq!(
        over(
            store
                .add_card(&deck, &times(7, card(seven.clone())))
                .unwrap()
        ),
        []
    );
    let eighth = over(store.add_card(&deck, &card(seven)).unwrap());
    assert_eq!(eighth, [("Anões".to_owned(), 8, 7)]);
    assert_eq!(
        over(store.add_card(&deck, &times(30, card(forest))).unwrap()),
        []
    );
    assert_eq!(
        over(
            store
                .add_card(&deck, &times(30, pending("Floresta")))
                .unwrap()
        ),
        []
    );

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
    let deck = new_deck(&mut store, "commander");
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
    assert_eq!(written.over_limit[0].copies, 2);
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
    let deck = new_deck(&mut store, "modern");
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
    assert_eq!(written.over_limit[0].copies, 6);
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
    let deck = new_deck(&mut store, "modern");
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
            "1 main Ilha Ilha-a",
            "4 main Elfo Elfo-b",
            "1 main Raio Raio-a",
            "1 main Nova Nova-a",
        ]
    );
    assert_eq!(written.changed.len(), 4);
    assert_eq!(written.removed.len(), 2);
    assert_eq!(written.over_limit.len(), 1);
    assert_eq!(
        (written.over_limit[0].copies, written.over_limit[0].limit),
        (6, 4)
    );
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
        r#"["Opt"] ["Opt"] ["Opt"] ["Ilha"] ["Elfo"] ["Raio"] -"#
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
            &["1 b proxy", "2 c"],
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
    conn.execute_batch("PRAGMA user_version = 99").unwrap();
    conn.close().unwrap();
    let newer = StoreError::NewerSchema {
        found: 99,
        supported: 1,
    };
    assert_eq!(Store::new(file.connect()).unwrap_err(), newer);
}

/// Todo o conteúdo do banco, em texto.
fn dump(conn: &Connection) -> String {
    let mut text = String::new();
    for table in ["decks", "deck_cards", "printings"] {
        let sql = format!("SELECT * FROM {table} ORDER BY id");
        let mut select = conn.prepare(&sql).unwrap();
        let columns = select.column_count();
        let mut rows = select.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            for column in 0..columns {
                write!(text, "{:?} ", row.get_ref(column).unwrap()).unwrap();
            }
            text.push('\n');
        }
    }
    text
}

/// Faz falhar a gravação de número `at` das próximas.
fn arm(conn: &Connection, at: u32) {
    let mut sql = "DROP TABLE IF EXISTS temp.fault;
                   CREATE TEMP TABLE fault (left_count INTEGER);"
        .to_owned();
    for table in ["decks", "deck_cards", "printings"] {
        for action in ["INSERT", "UPDATE"] {
            write!(
                sql,
                "DROP TRIGGER IF EXISTS temp.fault_{table}_{action};
                 CREATE TEMP TRIGGER fault_{table}_{action} BEFORE {action} ON main.{table}
                 BEGIN
                   UPDATE fault SET left_count = left_count - 1;
                   SELECT RAISE(ABORT, 'falha provocada') FROM fault WHERE left_count = 0;
                 END;"
            )
            .unwrap();
        }
    }
    write!(sql, "INSERT INTO fault VALUES ({at});").unwrap();
    conn.execute_batch(&sql).unwrap();
}

type Step = fn(&mut Store, &DeckId) -> Result<(), StoreError>;

/// Gravações de várias linhas, uma depois da outra no mesmo deck, com o mínimo
/// de passos de cada uma.
const WRITES: [(&str, u32, Step); 9] = [
    ("importar", 60, |store, deck| {
        let list: Vec<_> = (0..30).map(|n| numbered(n, "a")).collect();
        store.replace_cards(deck, &list).map(drop)
    }),
    ("importar por cima", 79, |store, deck| {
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
        assert_eq!(store.list_decks().unwrap().len(), 100);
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
    measure("adicionar uma carta", &mut |store, _| {
        store
            .add_card(&deck, &card(printing("Opt", "dmr")))
            .unwrap();
    });
}
