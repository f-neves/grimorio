//! O limite de cópias do formato, cumprido em cada porta de entrada do deck.
#![expect(
    clippy::unwrap_used,
    reason = "num teste, o erro inesperado deve parar tudo"
)]

#[expect(dead_code, reason = "serve também aos outros testes do banco")]
mod common;

use common::{File, battery, card, pending, printing};
use grimorio_core::deck_import::CardZone;
use grimorio_core::deck_limit::{CopyRule, room_for};
use grimorio_core::decks::{
    CardsWritten, DeckCardId, DeckChange, DeckId, NewDeckCard, NewPrinting, Printing,
    PrintingChange,
};
use grimorio_core::format_rules::CopyLimit;
use grimorio_core::tags::{TagEdit, TagKey};
use grimorio_store::Store;

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_dedicated_worker);

battery! {
    each_card_has_its_limit
    the_same_card_in_two_editions
    quantity_grows_to_the_limit
    leaving_the_maybeboard
    a_list_over_the_deck
    a_line_that_becomes_another_card
    two_windows
    a_deck_that_was_over
    the_screen_knows_before
}

fn times(quantity: u32, card: NewDeckCard) -> NewDeckCard {
    NewDeckCard { quantity, ..card }
}

fn in_zone(zone: CardZone, card: NewDeckCard) -> NewDeckCard {
    NewDeckCard { zone, ..card }
}

fn opt(edition: &str) -> NewDeckCard {
    card(printing("Opt", edition))
}

/// A mesma impressão em português.
fn optar(edition: &str) -> NewDeckCard {
    let printing = Printing {
        lang: "pt".to_owned(),
        printed_name: Some("Optar".to_owned()),
        ..printing("Opt", edition)
    };
    NewDeckCard {
        name: "Optar".to_owned(),
        ..card(printing)
    }
}

fn with_text(name: &str, type_line: &str, oracle_text: &str) -> NewDeckCard {
    card(Printing {
        type_line: type_line.to_owned(),
        oracle_text: oracle_text.to_owned(),
        ..printing(name, "one")
    })
}

fn new_deck(store: &mut Store, format: &str) -> DeckId {
    store.create_deck("Deck", Some(format)).unwrap().id
}

/// "4 main Opt-a", uma por linha do deck.
fn lines(store: &Store, deck: &DeckId) -> Vec<String> {
    let cards = store.read_deck(deck).unwrap().cards;
    let line = cards.iter().map(|card| {
        let printing = card.printing_id.as_deref().unwrap_or("pendente");
        format!("{} {} {printing}", card.quantity, card.zone.code())
    });
    line.collect()
}

fn id_of(store: &Store, deck: &DeckId, line: usize) -> DeckCardId {
    store.read_deck(deck).unwrap().cards[line].id.clone()
}

/// Nome, quantas entraram, quantas não, e o limite.
fn left(written: &CardsWritten) -> Vec<(&str, u32, u32, u32)> {
    let all = written.left_out.iter();
    all.map(|out| (&*out.name, out.entered, out.left_out, out.limit))
        .collect()
}

/// Pelas duas portas de somar e pela lista colada, em cada formato.
fn each_card_has_its_limit(file: &File) {
    let mut store = file.store();
    let rats = "A deck can have any number of cards named Relentless Rats.";
    let dwarves = "A deck can have up to seven cards named Seven Dwarves.";
    let cards = [
        ("Opt", "Instant", "Scry 1.", [Some(1), Some(4), None]),
        ("Forest", "Basic Land", "", [None; 3]),
        ("Relentless Rats", "Creature", rats, [None; 3]),
        ("Seven Dwarves", "Creature", dwarves, [Some(7); 3]),
    ];
    for (name, type_line, text, limits) in cards {
        let ready = times(30, with_text(name, type_line, text));
        // Sem ficha vale o nome.
        for new in [ready, times(30, pending(name))] {
            for (format, limit) in ["Commander", "Modern", "Casual"].into_iter().zip(limits) {
                let entered = limit.unwrap_or(30);
                let expected = limit.map(|limit| (name, limit, 30 - limit, limit));
                let expected: Vec<_> = expected.into_iter().collect();
                for door in 0..3 {
                    let at = format!("{name}, {format}, porta {door}");
                    let deck = new_deck(&mut store, format);
                    let list = std::slice::from_ref(&new);
                    let written = match door {
                        0 => store.add_card(&deck, &new),
                        1 => store.add_cards(&deck, list),
                        _ => store.replace_cards(&deck, list),
                    };
                    let written = written.unwrap();
                    assert_eq!(left(&written), expected, "{at}");
                    assert_eq!(written.over_limit, [], "{at}");
                    let deck = store.read_deck(&deck).unwrap();
                    assert_eq!(deck.summary.card_count, u64::from(entered), "{at}");
                }
            }
        }
    }
}

/// Duas edições e dois idiomas são a mesma carta, em todas as zonas menos o maybeboard, e o total não
/// depende da ordem.
fn the_same_card_in_two_editions(file: &File) {
    let mut store = file.store();
    let list = [
        times(3, opt("a")),
        times(2, optar("b")),
        times(2, in_zone(CardZone::Side, opt("b"))),
        times(1, in_zone(CardZone::Commander, optar("a"))),
        times(9, in_zone(CardZone::Maybe, opt("a"))),
    ];
    for turn in 0..list.len() {
        for is_back in [false, true] {
            let mut list = list.to_vec();
            list.rotate_left(turn);
            if is_back {
                list.reverse();
            }
            for door in 0..3 {
                let at = format!("{turn} {is_back} {door}");
                let deck = new_deck(&mut store, "modern");
                let mut found = Vec::new();
                match door {
                    0 => found = store.add_cards(&deck, &list).unwrap().left_out,
                    1 => found = store.replace_cards(&deck, &list).unwrap().left_out,
                    _ => {
                        for card in &list {
                            store.add_card(&deck, card).unwrap();
                        }
                    }
                }
                let cards = store.read_deck(&deck).unwrap().cards;
                let copies = |is_maybe: bool| -> u32 {
                    let zone = cards.iter();
                    let zone = zone.filter(|card| (card.zone == CardZone::Maybe) == is_maybe);
                    zone.map(|card| card.quantity).sum()
                };
                assert_eq!((copies(false), copies(true)), (4, 9), "{at}");
                let found: Vec<_> = found
                    .iter()
                    .map(|out| (out.entered, out.left_out, out.limit))
                    .collect();
                let expected = [(4, 4, 4)];
                assert_eq!(found, expected[..usize::from(door < 2)], "{at}");
            }
        }
    }
    // Quem perde é o fim do pedido, e cada carta aparece uma vez, na ordem.
    let deck = new_deck(&mut store, "commander");
    let list = [
        opt("a"),
        card(printing("Elfo", "a")),
        optar("b"),
        times(2, card(printing("Elfo", "b"))),
    ];
    let written = store.add_cards(&deck, &list).unwrap();
    assert_eq!(lines(&store, &deck), ["1 main Opt-a", "1 main Elfo-a"]);
    assert_eq!(left(&written), [("Elfo", 1, 2, 1), ("Optar", 1, 1, 1)]);
}

fn quantity_grows_to_the_limit(file: &File) {
    let mut store = file.store();
    let deck = new_deck(&mut store, "modern");
    store.add_card(&deck, &opt("a")).unwrap();
    store
        .add_card(&deck, &in_zone(CardZone::Side, optar("b")))
        .unwrap();
    let id = id_of(&store, &deck, 0);
    let written = store.set_card_quantity(&id, 6).unwrap();
    assert_eq!(left(&written), [("Opt", 2, 3, 4)]);
    assert_eq!(lines(&store, &deck), ["3 main Opt-a", "1 side Opt-b"]);
    // Não cabe mais nenhuma: nada muda, e a resposta o diz.
    let written = store.set_card_quantity(&id, 4).unwrap();
    assert_eq!(left(&written), [("Opt", 0, 1, 4)]);
    assert!(written.changed.is_empty());
    let written = store.set_card_quantity(&id, 2).unwrap();
    assert!(written.left_out.is_empty());
    assert_eq!(lines(&store, &deck)[0], "2 main Opt-a");
    // No maybeboard não há limite.
    store
        .move_cards(std::slice::from_ref(&id), CardZone::Maybe)
        .unwrap();
    let written = store.set_card_quantity(&id, 20).unwrap();
    assert!(written.left_out.is_empty());
}

fn leaving_the_maybeboard(file: &File) {
    let mut store = file.store();
    let deck = new_deck(&mut store, "modern");
    store.add_card(&deck, &times(3, opt("a"))).unwrap();
    for card in [times(3, optar("b")), times(2, card(printing("Elfo", "a")))] {
        store
            .add_card(&deck, &in_zone(CardZone::Maybe, card))
            .unwrap();
    }
    let ids = [id_of(&store, &deck, 1), id_of(&store, &deck, 2)];
    let tag = TagKey("minha".to_owned());
    let edit = TagEdit {
        put: vec![tag.clone()],
        ..TagEdit::default()
    };
    store.tag_cards(&ids[..1], &edit).unwrap();
    let written = store.move_cards(&ids, CardZone::Main).unwrap();
    // Vai o que cabe, e o resto fica: a linha se divide, com as etiquetas nas duas.
    assert_eq!(left(&written), [("Optar", 1, 2, 4)]);
    assert_eq!(
        lines(&store, &deck),
        [
            "3 main Opt-a",
            "2 maybe Opt-b",
            "2 main Elfo-a",
            "1 main Opt-b"
        ]
    );
    let cards = store.read_deck(&deck).unwrap().cards;
    assert_eq!(cards[1].id, ids[0]);
    assert!(cards[1].tags == [tag.clone()] && cards[3].tags == [tag]);
    assert_eq!(written.changed.len(), 3);
    // Agora não cabe nenhuma.
    let written = store.move_cards(&ids[..1], CardZone::Side).unwrap();
    assert_eq!(left(&written), [("Optar", 0, 2, 4)]);
    assert!(written.changed.is_empty() && written.removed.is_empty());
    // Entre as outras zonas nada muda no total.
    let id = id_of(&store, &deck, 0);
    let written = store.move_cards(&[id], CardZone::Side).unwrap();
    assert!(written.left_out.is_empty());
}

fn a_list_over_the_deck(file: &File) {
    let mut store = file.store();
    let deck = new_deck(&mut store, "modern");
    store.add_card(&deck, &times(2, opt("a"))).unwrap();
    store
        .add_card(&deck, &in_zone(CardZone::Side, opt("a")))
        .unwrap();
    // A reserva não está na lista: fica, e gasta uma.
    let list = [times(5, optar("b")), card(printing("Elfo", "a"))];
    let written = store.replace_cards(&deck, &list).unwrap();
    assert_eq!(left(&written), [("Optar", 3, 2, 4)]);
    let now = lines(&store, &deck);
    assert_eq!(now, ["3 main Opt-b", "1 side Opt-a", "1 main Elfo-a"]);
    // O que não cabe numa zona não tira o que já estava nela.
    let list = [times(4, opt("a")), in_zone(CardZone::Side, opt("a"))];
    let written = store.replace_cards(&deck, &list).unwrap();
    assert_eq!(left(&written), [("Opt", 3, 2, 4)]);
    let copies = store.read_deck(&deck).unwrap().summary.card_count;
    assert_eq!(copies, 5);
    // A pendente que a importação sabe de quem é conta com ela.
    let deck = new_deck(&mut store, "modern");
    let list = [times(3, optar("b")), times(3, pending("Optar"))];
    let written = store.replace_cards(&deck, &list).unwrap();
    assert_eq!(left(&written), [("Optar", 4, 2, 4)]);
    assert_eq!(lines(&store, &deck), ["4 main Opt-b"]);
}

fn a_line_that_becomes_another_card(file: &File) {
    let mut store = file.store();
    let deck = new_deck(&mut store, "commander");
    for name in ["Opt", "Elfo", "Raio"] {
        store.add_card(&deck, &card(printing(name, "a"))).unwrap();
    }
    let change = |store: &Store, line: usize, to: Printing| PrintingChange {
        card: id_of(store, &deck, line),
        name: Some(to.name.clone()),
        printing: to,
        finish: None,
    };
    // Outra edição da mesma sempre vale; a que vira outra carta que já está, não.
    let changes = [
        change(&store, 0, printing("Opt", "b")),
        change(&store, 1, printing("Raio", "b")),
    ];
    let written = store.set_card_printings(&changes).unwrap();
    assert_eq!(left(&written), [("Raio", 0, 1, 1)]);
    let now = ["1 main Opt-b", "1 main Elfo-a", "1 main Raio-a"];
    assert_eq!(lines(&store, &deck), now);
    // Duas que trocam entre si cabem.
    let changes = [
        change(&store, 1, printing("Raio", "b")),
        change(&store, 2, printing("Elfo", "b")),
    ];
    let written = store.set_card_printings(&changes).unwrap();
    assert!(written.left_out.is_empty());
    let now = ["1 main Opt-b", "1 main Raio-b", "1 main Elfo-b"];
    assert_eq!(lines(&store, &deck), now);
    // A que não coube continua a ocupar o lugar dela.
    let changes = [
        change(&store, 1, printing("Elfo", "c")),
        change(&store, 2, printing("Opt", "c")),
    ];
    let written = store.set_card_printings(&changes).unwrap();
    assert_eq!(left(&written).len(), 2);
    assert_eq!(lines(&store, &deck), now);
    // A pendente que se identifica já estava no deck: marca, e não fica de fora.
    store.add_card(&deck, &pending("Relâmpago")).unwrap();
    let changes = [change(&store, 3, printing("Raio", "c"))];
    let written = store.set_card_printings(&changes).unwrap();
    assert!(written.left_out.is_empty());
    assert_eq!(written.over_limit.len(), 1);
}

/// Duas janelas com o mesmo deck: vale o que está gravado, e não o que cada uma mostra.
fn two_windows(file: &File) {
    let mut one = file.store();
    let mut two = file.store();
    let deck = new_deck(&mut one, "commander");
    let seen = two.read_deck(&deck).unwrap().cards;
    let line = opt("b");
    assert!(left(&one.add_card(&deck, &opt("a")).unwrap()).is_empty());
    assert!(seen.is_empty());
    let written = two.add_card(&deck, &line).unwrap();
    assert_eq!(left(&written), [("Opt", 0, 1, 1)]);
    assert_eq!(lines(&one, &deck), ["1 main Opt-a"]);
}

/// Mudar de formato nunca se recusa, e o que passou fica.
fn a_deck_that_was_over(file: &File) {
    let mut store = file.store();
    let deck = new_deck(&mut store, "casual");
    store.add_card(&deck, &times(6, opt("a"))).unwrap();
    let modern = DeckChange::Format(Some("Modern".to_owned()));
    let written = store.update_deck(&deck, &modern).unwrap();
    assert_eq!(written.over_limit[0].copies, 6);
    assert_eq!(lines(&store, &deck), ["6 main Opt-a"]);
    let written = store.add_card(&deck, &optar("b")).unwrap();
    assert_eq!(left(&written), [("Optar", 0, 1, 4)]);
    let id = id_of(&store, &deck, 0);
    let written = store.set_card_quantity(&id, 7).unwrap();
    assert_eq!(left(&written), [("Opt", 0, 1, 4)]);
    // A lista que repete o que já havia não perde nada, nem muda de edição com menos.
    let written = store.replace_cards(&deck, &[times(6, opt("b"))]).unwrap();
    assert!(written.left_out.is_empty());
    assert_eq!(lines(&store, &deck), ["6 main Opt-b"]);
    // Diminuir sempre vale, ainda que continue acima.
    let written = store.set_card_quantity(&id, 5).unwrap();
    assert!(written.left_out.is_empty());
    assert_eq!(written.over_limit[0].copies, 5);
    // Mudar de zona, também.
    let written = store.move_cards(&[id], CardZone::Side).unwrap();
    assert!(written.left_out.is_empty());
    assert_eq!(lines(&store, &deck), ["5 side Opt-b"]);
}

/// A conta que a tela faz para apagar o "+" é a da gravação.
fn the_screen_knows_before(file: &File) {
    let mut store = file.store();
    let deck = new_deck(&mut store, "modern");
    let line = |new: &NewDeckCard| {
        new.line(grimorio_core::decks::NewLine {
            id: DeckCardId(String::new()),
            deck_id: deck.clone(),
            added_at: 0,
        })
    };
    let suggested = NewDeckCard {
        printing: Some(NewPrinting::Suggested(printing("Opt", "c"))),
        ..opt("c")
    };
    for (new, room) in [
        (opt("a"), 4),
        (optar("b"), 3),
        (suggested, 2),
        (opt("a"), 1),
        (opt("a"), 0),
    ] {
        let cards = store.read_deck(&deck).unwrap().cards;
        let found = room_for(CopyRule::Format(Some("modern")), &cards, &line(&new));
        assert_eq!(found, CopyLimit::AtMost(room));
        assert_eq!(
            room_for(CopyRule::Format(None), &cards, &line(&new)),
            CopyLimit::Unlimited
        );
        let written = store.add_card(&deck, &new).unwrap();
        assert_eq!(written.left_out.is_empty(), room > 0);
    }
}
