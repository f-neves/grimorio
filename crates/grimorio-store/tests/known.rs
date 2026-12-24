//! As cartas que o aparelho já viu, no aparelho e no navegador.
#![expect(
    clippy::unwrap_used,
    reason = "num teste, o erro inesperado deve parar tudo"
)]

#[expect(dead_code, reason = "serve também aos outros testes do banco")]
mod common;

use common::{File, battery, card, dump, pending, printing};
use grimorio_core::collection::{NewCollectionCard, Place};
use grimorio_core::csv::{CardCondition, CardFinish};
use grimorio_core::decks::{NewDeckCard, Printing};
use grimorio_core::search::{LearnedPrinting, UnknownPrinting};
use grimorio_core::storage::StoreError;
use grimorio_store::Store;

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_dedicated_worker);

battery! {
    by_name
    by_part_of_the_name
    editions_of_a_card
    bad_data_changes_nothing
    what_is_missing
    names_of_what_is_missing
    digital_only_shows_its_data
    unknown_ids_wait_a_month
    cards_to_ask_again
    only_the_card_data_changes
}

fn printed(name: &str, edition: &str, printed: &str) -> Printing {
    Printing {
        printed_name: Some(printed.to_owned()),
        ..printing(name, edition)
    }
}

fn filled(file: &File) -> Store {
    let mut store = file.store();
    let all = [
        printing("Opt", "a"),
        printed("Opt", "pt", "Optar"),
        printed("Fire // Ice", "pt", "Fogo // Gelo"),
        printing("Ice", "a"),
        printed("Counterspell", "pt", "Contramágica"),
        printing("Kodama's Reach", "a"),
        printing("Reach of Branches", "a"),
        printed("Aether Sting", "pt", "Ferroada do Æther"),
        printing("Aether Sting", "a"),
    ];
    store.remember(&all).unwrap();
    // De novo, com um dado que mudou.
    let newer = Printing {
        oracle_text: "Compre um card.".to_owned(),
        ..printing("Opt", "a")
    };
    store.remember(&[newer]).unwrap();
    store
}

fn ids(found: &[Printing]) -> Vec<&str> {
    found.iter().map(|printing| &*printing.id).collect()
}

fn by_name(file: &File) {
    let store = filled(file);
    let names = ["OPT", "optar", "Gelo", "Ice", "Kodama’s  Reach", "Nada"];
    let found = store.known_by_names(&names.map(str::to_owned)).unwrap();
    let found: Vec<_> = found.iter().map(|found| ids(found)).collect();
    assert_eq!(
        found,
        [
            vec!["Opt-a", "Opt-pt"],
            vec!["Opt-pt"],
            vec!["Fire // Ice-pt"],
            // O nome inteiro ganha da face.
            vec!["Ice-a"],
            vec!["Kodama's Reach-a"],
            vec![],
        ]
    );
    // "æ" e "ae" são o mesmo nome, dos dois lados.
    for (name, id) in [
        ("Ferroada do Aether", "Aether Sting-pt"),
        ("Ferroada do Æther", "Aether Sting-pt"),
    ] {
        let found = store.known_by_names(&[name.to_owned()]).unwrap();
        assert_eq!(ids(&found[0]), [id], "{name}");
    }
    let found = store.known_by_names(&["Æther Sting".to_owned()]).unwrap();
    assert_eq!(ids(&found[0]), ["Aether Sting-a", "Aether Sting-pt"]);
}

fn by_part_of_the_name(file: &File) {
    let store = filled(file);
    let find = |text: &str, limit| {
        let found = store.known_containing(text, limit).unwrap();
        found.into_iter().map(|p| p.id).collect::<Vec<_>>()
    };
    assert_eq!(find("opt", 9), ["Opt-a", "Opt-pt"]);
    assert_eq!(find("reach kodama's", 9), ["Kodama's Reach-a"]);
    assert_eq!(find("Contramag", 9), ["Counterspell-pt"]);
    assert_eq!(find("ice", 9), ["Ice-a", "Fire // Ice-pt"]);
    assert_eq!(find("reach", 1), ["Kodama's Reach-a"]);
    assert_eq!(find("%", 9), Vec::<String>::new());
    for text in ["ferroada aeth", "ferroada æth"] {
        assert_eq!(find(text, 9), ["Aether Sting-pt"], "{text}");
    }
}

fn editions_of_a_card(file: &File) {
    let store = filled(file);
    let found = store.known_of_card("oracle-Opt").unwrap();
    assert_eq!(ids(&found), ["Opt-a", "Opt-pt"]);
    assert_eq!(found[0].oracle_text, "Compre um card.");
    assert_eq!(store.known_of_card("outra").unwrap(), []);
}

fn bad_data_changes_nothing(file: &File) {
    let mut store = file.store();
    let bad = Printing {
        oracle_id: String::new(),
        ..printing("Opt", "b")
    };
    let error = store.remember(&[printing("Opt", "a"), bad]).unwrap_err();
    assert!(matches!(error, StoreError::Invalid(_)));
    assert_eq!(store.known_of_card("oracle-Opt").unwrap(), []);
}

fn owned(printing: Option<Printing>, name: &str, quantity: u32) -> NewCollectionCard {
    NewCollectionCard {
        name: name.to_owned(),
        location: None,
        quantity,
        finish: CardFinish::Nonfoil,
        condition: CardCondition::NearMint,
        proxy: false,
        for_trade: false,
        printing,
    }
}

/// O banco como a conta e o backup o deixam: as linhas com a impressão, e nada dela.
fn forget(store: Store, file: &File) -> Store {
    let conn = store.into_connection();
    conn.execute_batch(
        "DELETE FROM printings;
         UPDATE deck_cards SET oracle_id = NULL;
         UPDATE collection SET oracle_id = NULL;",
    )
    .unwrap();
    file.with(conn)
}

fn learned(printing: Printing) -> LearnedPrinting {
    LearnedPrinting {
        printing,
        is_digital: false,
    }
}

fn unknown(id: &str) -> UnknownPrinting {
    UnknownPrinting {
        id: id.to_owned(),
        reason: "motivo".to_owned(),
    }
}

/// Os ids que faltam.
fn missing(store: &Store) -> Vec<String> {
    let missing = store.missing_printings().unwrap();
    assert_eq!(store.lacks_card_data().unwrap(), !missing.is_empty());
    missing.into_iter().map(|card| card.id).collect()
}

fn what_is_missing(file: &File) {
    let mut store = file.store();
    let deck = store.create_deck("Um", None).unwrap().id;
    let gone = store.create_deck("Outro", None).unwrap().id;
    store.add_card(&deck, &card(printing("Opt", "a"))).unwrap();
    store.add_card(&deck, &pending("Sem edição")).unwrap();
    let left = store.add_card(&deck, &card(printing("Saiu", "a"))).unwrap();
    store.remove_cards(&[left.changed[0].id.clone()]).unwrap();
    store
        .add_card(&gone, &card(printing("Apagada", "a")))
        .unwrap();
    store.delete_deck(&gone).unwrap();
    for name in ["Opt", "Ponder"] {
        let card = owned(Some(printing(name, "a")), name, 1);
        store.add_to_collection(&card).unwrap();
    }
    assert_eq!(missing(&store), Vec::<String>::new());
    let mut store = forget(store, file);
    // Uma vez cada, e só do que se usa.
    assert_eq!(missing(&store), ["Opt-a", "Ponder-a"]);
    store.learn(&[learned(printing("Opt", "a"))], &[]).unwrap();
    assert_eq!(missing(&store), ["Ponder-a"]);
}

/// Só ids que o Scryfall aceita, e só de quem tem ficha.
fn cards_to_ask_again(file: &File) {
    let mut store = file.store();
    let with_id = |id: &str| Printing {
        id: id.to_owned(),
        ..printing("Opt", "a")
    };
    let good = ["1", "2", "3"].map(|n| format!("0a1b2c3d-0000-4000-8000-00000000000{n}"));
    let bad = ["x", "0a1b2c3d-0000-1000-8000-000000000001"];
    let ids = good.iter().map(|id| &**id).chain(bad);
    store
        .remember(&ids.map(with_id).collect::<Vec<_>>())
        .unwrap();
    assert_eq!(store.printings_with_data(9).unwrap(), good);
    assert_eq!(store.printings_with_data(2).unwrap(), good[..2]);
}

fn names_of_what_is_missing(file: &File) {
    let mut store = file.store();
    let deck = store.create_deck("Um", None).unwrap().id;
    store.add_card(&deck, &card(printing("Opt", "a"))).unwrap();
    for name in ["Optar", "Opt", "Optar"] {
        let card = owned(Some(printing("Opt", "a")), name, 1);
        store.add_to_collection(&card).unwrap();
    }
    let store = forget(store, file);
    let found = store.missing_printings().unwrap();
    assert_eq!(found.len(), 1);
    // A linha da coleção fica com o nome de quando entrou.
    assert_eq!(found[0].names, ["Opt", "Optar"]);
}

fn digital_only_shows_its_data(file: &File) {
    let mut store = file.store();
    let deck = store.create_deck("Um", None).unwrap().id;
    let lotus = printing("Black Lotus", "vma");
    store.add_card(&deck, &card(lotus.clone())).unwrap();
    let mut store = forget(store, file);
    let new = LearnedPrinting {
        printing: lotus.clone(),
        is_digital: true,
    };
    store.learn(&[new], &[]).unwrap();
    let is_hidden = |store: &Store| {
        let name = ["Black Lotus".to_owned()];
        assert_eq!(store.known_by_names(&name).unwrap(), [vec![]]);
        assert_eq!(store.known_containing("lotus", 9).unwrap(), []);
        assert_eq!(store.known_of_card("oracle-Black Lotus").unwrap(), []);
    };
    is_hidden(&store);
    let shown = store.read_deck(&deck).unwrap().cards;
    assert_eq!(shown[0].printing, Some(lotus.clone()));
    assert_eq!(missing(&store), Vec::<String>::new());

    // Copiada para outro deck, com um dado a mais, continua digital.
    let other = store.create_deck("Dois", None).unwrap().id;
    let changed = Printing {
        oracle_text: "Outro texto.".to_owned(),
        ..lotus
    };
    store.add_card(&other, &card(changed)).unwrap();
    is_hidden(&store);
    // Com a de papel, só ela responde.
    store.remember(&[printing("Black Lotus", "lea")]).unwrap();
    let found = store.known_of_card("oracle-Black Lotus").unwrap();
    assert_eq!(ids(&found), ["Black Lotus-lea"]);
}

fn unknown_ids_wait_a_month(file: &File) {
    let mut store = file.store();
    let card = owned(Some(printing("Opt", "a")), "Opt", 1);
    store.add_to_collection(&card).unwrap();
    let mut store = forget(store, file);
    let id = ["Opt-a"];
    let gone = [unknown("Opt-a")];
    store.learn(&[], &gone).unwrap();
    assert_eq!(missing(&store), Vec::<String>::new());

    let day = 24 * 60 * 60 * 1000_i64;
    // Venceu, ainda não, e a do relógio que voltou.
    for (moved, is_missing) in [(-31 * day, true), (-29 * day, false), (day, true)] {
        let conn = store.into_connection();
        conn.execute(
            "UPDATE unknown_printings SET asked_at = unixepoch() * 1000 + ?1",
            [moved],
        )
        .unwrap();
        store = file.with(conn);
        assert_eq!(missing(&store) == id, is_missing, "{moved}");
    }
    // Perguntar de novo renova a data.
    store.learn(&[], &gone).unwrap();
    assert_eq!(missing(&store), Vec::<String>::new());

    // A ficha que chega por outro caminho tira a marca, e quem chega depois dela não a põe.
    let marks = |store: Store| -> (u32, Store) {
        let conn = store.into_connection();
        let sql = "SELECT count(*) FROM unknown_printings";
        let count = conn.query_row(sql, [], |row| row.get(0)).unwrap();
        (count, file.with(conn))
    };
    store.remember(&[printing("Opt", "a")]).unwrap();
    let (count, mut store) = marks(store);
    assert_eq!(count, 0);
    store.learn(&[], &gone).unwrap();
    assert_eq!(marks(store).0, 0);
}

/// Tudo o que há nas linhas do usuário, menos de que carta são.
fn lines(store: Store, file: &File) -> (String, Store) {
    let conn = store.into_connection();
    conn.execute_batch(
        "SAVEPOINT look;
         UPDATE deck_cards SET oracle_id = NULL;
         UPDATE collection SET oracle_id = NULL;
         DELETE FROM printings;
         DELETE FROM unknown_printings;",
    )
    .unwrap();
    let text = dump(&conn);
    conn.execute_batch("ROLLBACK TO look; RELEASE look;")
        .unwrap();
    (text, file.with(conn))
}

/// Decks e coleção sorteados, com a mesma carta em várias edições e só com o nome. As fichas
/// chegam aos pedaços e fora de ordem: nenhuma linha se junta, some ou muda de quantidade.
fn only_the_card_data_changes(file: &File) {
    const NAMES: [&str; 3] = ["Opt", "Ponder", "Fire // Ice"];
    const SETS: [&str; 3] = ["a", "b", "c"];
    for seed in 1..=30_u64 {
        let mut dice = seed;
        let mut roll = |sides: usize| {
            dice ^= dice << 13;
            dice ^= dice >> 7;
            dice ^= dice << 17;
            usize::try_from(dice % 1_000).unwrap() % sides
        };
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        let mut store = file.with(conn);
        let decks: Vec<_> = ["Um", "Dois"]
            .map(|name| store.create_deck(name, Some("modern")).unwrap().id)
            .into();
        for _ in 0..25 {
            let name = NAMES[roll(3)];
            let known = (roll(4) > 0).then(|| printing(name, SETS[roll(3)]));
            let quantity = u32::try_from(1 + roll(4)).unwrap();
            if roll(2) == 0 {
                let line = known.map_or_else(|| pending(name), card);
                let line = NewDeckCard { quantity, ..line };
                store.add_card(&decks[roll(2)], &line).unwrap();
            } else {
                let line = owned(known, name, quantity);
                store.add_to_collection(&line).unwrap();
            }
        }
        let mut store = forget(store, file);
        let copies = |store: &Store| -> u64 {
            let cards = store.collection_cards(&Place::Everywhere).unwrap();
            cards.iter().map(|card| u64::from(card.quantity)).sum()
        };
        let (total, before);
        total = copies(&store);
        (before, store) = lines(store, file);

        let mut ids = missing(&store);
        let count = ids.len();
        while !ids.is_empty() {
            let id = ids.swap_remove(roll(ids.len()));
            let (name, set) = id.rsplit_once('-').unwrap();
            if roll(5) == 0 {
                store.learn(&[], &[unknown(&id)]).unwrap();
            } else {
                store.learn(&[learned(printing(name, set))], &[]).unwrap();
            }
            let after;
            (after, store) = lines(store, file);
            assert_eq!(after, before, "sorteio {seed}");
        }
        assert!(count > 0 && missing(&store).is_empty());
        assert_eq!(copies(&store), total);
        // Quem ganhou ficha sabe de que carta é; a que só tem nome continua à parte.
        for deck in &decks {
            for card in store.read_deck(deck).unwrap().cards {
                let oracle = card.printing.as_ref().map(|p| p.oracle_id.clone());
                assert_eq!(card.oracle_id, oracle, "sorteio {seed}");
            }
        }
    }
}
