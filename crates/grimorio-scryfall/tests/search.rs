//! A busca com respostas gravadas do Scryfall, sem rede.
#![cfg(not(target_arch = "wasm32"))]
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "num teste, o erro inesperado deve parar tudo"
)]

mod common;

use std::cell::RefCell;
use std::rc::Rc;
use std::task::Poll;
use std::time::Duration;

use common::{DELAY, Device, Fault, World, index_state, poll, scene};
use grimorio_core::csv::CardFinish;
use grimorio_core::deck_import::{ParsedEntry, parse_deck_list};
use grimorio_core::decks::{NewDeckCard, NewPrinting, Printing};
use grimorio_core::search::{
    CardSearch, FoundCards, Progress, Resolution, ResolvedEntry, SearchError, Source,
};
use grimorio_scryfall::{INTERVAL, Scryfall};
use serde_json::{Value, json};

const LIST: &str = include_str!("lista.txt");

/// O tempo entre um pedido e o seguinte.
fn gaps(times: &[Duration]) -> Vec<Duration> {
    let pairs = times.windows(2);
    pairs.map(|pair| pair[1].saturating_sub(pair[0])).collect()
}

fn entries(list: &str) -> Vec<ParsedEntry> {
    parse_deck_list(list).entries
}

fn resolve(world: &World, search: &Scryfall, list: &str) -> Vec<ResolvedEntry> {
    world.run(search.resolve_list(entries(list), Box::new(|_| ())))
}

fn typed(world: &World, search: &Scryfall, text: &str) -> FoundCards {
    world.run(search.search(text.to_owned()))
}

fn names(found: &FoundCards) -> Vec<&str> {
    found.cards.iter().map(|card| &*card.name).collect()
}

fn ready(resolution: &Resolution) -> &NewDeckCard {
    match resolution {
        Resolution::Found(card) | Resolution::OtherEdition(card) => card,
        other => panic!("não achou: {other:?}"),
    }
}

/// Como cada linha ficou, em texto curto.
fn describe(line: &ResolvedEntry) -> String {
    let edition = |card: &NewDeckCard| match card.printing.as_ref().unwrap() {
        NewPrinting::Asked(p) => {
            format!("{} pedida {} {}", card.name, p.set_code, p.collector_number)
        }
        NewPrinting::Suggested(p) => format!("{} sugerida ({})", card.name, p.name),
    };
    match &line.resolution {
        Resolution::Found(card) => edition(card),
        Resolution::OtherEdition(card) => format!("outra edição: {}", edition(card)),
        Resolution::Ambiguous(cards) => format!("{} cartas", cards.len()),
        Resolution::NotFound => "não existe".to_owned(),
        Resolution::Unreached(error) => format!("{error:?}"),
    }
}

fn printing(name: &str, edition: &str, printed: Option<&str>) -> Printing {
    Printing {
        id: format!("{name}-{edition}"),
        oracle_id: format!("oracle-{name}"),
        set_code: edition.to_owned(),
        collector_number: "1".to_owned(),
        lang: if printed.is_some() { "pt" } else { "en" }.to_owned(),
        name: name.to_owned(),
        printed_name: printed.map(str::to_owned),
        type_line: String::new(),
        oracle_text: String::new(),
        mana_cost: String::new(),
        mana_value: 0.0,
        colors: vec![],
        color_identity: vec![],
        layout: "normal".to_owned(),
        has_back: false,
    }
}

/// Uma carta inventada, como o Scryfall a mandaria.
fn raw(name: &str, number: usize) -> Value {
    json!({
        "id": format!("{name}-{number}"), "oracle_id": format!("oracle-{name}"), "name": name,
        "lang": "en", "layout": "normal", "set": "tst", "collector_number": number.to_string(),
    })
}

fn page(cards: &[Value], has_more: bool) -> Fault {
    Fault::Says(json!({ "data": cards, "has_more": has_more }))
}

#[test]
fn typing_a_name() {
    let cases = [
        // Nome curto: a exata na frente, e nenhuma cortada.
        ("opt", "Opt", 50),
        ("negar", "Negar", 8),
        ("Contramagica", "Contramágica", 1),
        ("light bol", "Lightning Bolt", 2),
        ("ice cold", "Ice Cold", 0),
        ("golbez, clad", "Golbez, Clad In Darkness", 1),
    ];
    for (text, first, count) in cases {
        let (world, _, search) = scene();
        let found = typed(&world, &search, text);
        assert_eq!(found.error, None, "{text}");
        assert_eq!(
            (found.cards.len(), found.has_more),
            (count, false),
            "{text}"
        );
        if count > 0 {
            assert!(
                names(&found).contains(&first),
                "{text}: {:?}",
                names(&found)
            );
        }
        if text.len() < 6 {
            assert_eq!(found.cards[0].name, first, "{text}");
        }
    }
}

#[test]
fn an_exact_name_on_another_page() {
    let (world, _, search) = scene();
    let first = [raw("Angelfire", 1), raw("Fireball", 2), raw("Backfire", 3)];
    world.fail([page(&first, true), page(&[raw("Fire // Ice", 4)], false)]);
    let found = typed(&world, &search, "fire");
    assert_eq!(
        names(&found),
        ["Fire // Ice", "Fireball", "Angelfire", "Backfire"]
    );
    assert!(found.has_more);
    assert_eq!(world.0.sent.borrow().len(), 2);
}

#[test]
fn typing_without_a_network() {
    let (world, device, search) = scene();
    device.seen.borrow_mut().extend([
        printing("Option", "a", None),
        printing("Opt", "a", Some("Optar")),
    ]);
    world.0.is_down.set(true);
    let found = typed(&world, &search, "opt");
    assert_eq!(found.error, Some(SearchError::Offline));
    assert_eq!(names(&found), ["Opt", "Option"]);
    // Uma letra não vai à rede.
    let before = world.0.sent.borrow().len();
    let found = typed(&world, &search, "o");
    assert_eq!((found.error, found.has_more), (None, true));
    assert_eq!(world.0.sent.borrow().len(), before);
}

/// O índice responde sem rede, também com uma letra só. O que ele não tem vai à rede.
#[test]
fn typing_with_an_index() {
    let (world, device, search) = scene();
    world.0.is_down.set(true);
    device.listed.borrow_mut().extend([
        printing("Opt", "en", None),
        printing("Opt", "pt", Some("Optar")),
        printing("Adopt", "en", None),
    ]);
    // A que o aparelho já viu completa o que o índice acha.
    device
        .seen
        .borrow_mut()
        .push(printing("Option", "en", None));
    let found = typed(&world, &search, "opt");
    assert_eq!(names(&found), ["Opt", "Option", "Adopt"]);
    assert_eq!((&found.error, found.has_more), (&None, false));
    assert_eq!(found.source, Source::Index(index_state()));
    assert_eq!(names(&typed(&world, &search, "optar")), ["Optar"]);
    assert_eq!(typed(&world, &search, "o").error, None);
    assert_eq!(world.times(), Vec::<Duration>::new());

    let found = typed(&world, &search, "carta nova");
    assert_eq!(found.error, Some(SearchError::Offline));
    assert_eq!(found.source, Source::Device);
    assert_ne!(world.times(), Vec::<Duration>::new());

    // Na importação ele não conta como carta conhecida.
    let list = resolve(&world, &search, "1 Opt");
    let offline = Resolution::Unreached(SearchError::Offline);
    assert_eq!(list[0].resolution, offline);
}

/// A carta que saiu depois do índice aparece quando o usuário pede a rede.
#[test]
fn asking_the_web_for_the_same_text() {
    let (world, device, search) = scene();
    let listed = printing("Adopt", "en", None);
    device.listed.borrow_mut().push(listed);
    assert_eq!(names(&typed(&world, &search, "opt")), ["Adopt"]);
    assert_eq!(world.times(), Vec::<Duration>::new());

    world.fail([page(&[raw("Opt", 1)], false)]);
    let found = world.run(search.search_web("opt".to_owned()));
    assert_eq!(names(&found), ["Opt", "Adopt"]);
    assert_eq!((found.source, found.error), (Source::Web, None));
    assert_eq!(world.times().len(), 1);

    // Sem rede, o que há no aparelho continua na tela, com o erro.
    world.0.is_down.set(true);
    let found = world.run(search.search_web("adopt".to_owned()));
    assert_eq!(names(&found), ["Adopt"]);
    assert_eq!(found.source, Source::Index(index_state()));
    assert_eq!(found.error, Some(SearchError::Offline));
}

#[test]
fn a_list_of_a_hundred_lines() {
    let (world, device, search) = scene();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    let progress = Box::new(move |step: Progress| log.borrow_mut().push(step));
    let asked = entries(LIST);
    assert_eq!(asked.len(), 100);
    let found = world.run(search.resolve_list(asked.clone(), progress));

    let back: Vec<_> = found.iter().map(|line| line.entry.clone()).collect();
    assert_eq!(back, asked, "uma resposta por linha, na ordem dela");
    for line in &found {
        // A carta se chama "Assassinar": parecido não basta.
        if ["Carta Que Nao Existe", "Assassinato"].contains(&&*line.entry.name) {
            assert_eq!(line.resolution, Resolution::NotFound);
            continue;
        }
        let card = ready(&line.resolution);
        assert!(matches!(card.printing, Some(NewPrinting::Suggested(_))));
        assert_eq!(
            (card.quantity, card.zone),
            (line.entry.quantity, line.entry.zone)
        );
    }
    let by_name = |name: &str| {
        let line = found.iter().find(|line| line.entry.name == name).unwrap();
        describe(line)
    };
    assert_eq!(by_name("Opt"), "Opt sugerida (Opt)");
    assert_eq!(by_name("Raio"), "Raio sugerida (Lightning Bolt)");
    assert_eq!(
        by_name("Fogo // Gelo"),
        "Fogo // Gelo sugerida (Fire // Ice)"
    );
    // Em espanhol é a Lightning Bolt: o português vem antes.
    assert_eq!(by_name("Relâmpago"), "Relâmpago sugerida (Thunderbolt)");
    assert_eq!(by_name("Jotun Grunt"), "Jötun Grunt sugerida (Jötun Grunt)");
    assert_eq!(
        by_name("Hazmat Suit"),
        "Hazmat Suit (Used) sugerida (Hazmat Suit (Used))"
    );

    let seen = seen.borrow();
    assert_eq!(
        seen[0],
        Progress {
            done: 0,
            total: 100
        }
    );
    assert_eq!(
        seen[seen.len() - 1],
        Progress {
            done: 100,
            total: 100
        }
    );
    assert!(seen.windows(2).all(|pair| pair[0].done <= pair[1].done));
    assert!(seen.len() > 4);

    let times = world.times();
    assert!(times.len() <= 6, "{} pedidos", times.len());
    assert!(gaps(&times).iter().all(|gap| *gap >= INTERVAL));

    // Ficou no aparelho: os nomes em inglês não vão mais à rede.
    assert!(device.seen.borrow().len() > 90);
    world.0.is_down.set(true);
    let again = resolve(&world, &search, LIST);
    for (line, before) in again.iter().zip(&found) {
        if before.resolution == Resolution::NotFound {
            assert_eq!(line.resolution, Resolution::Unreached(SearchError::Offline));
        } else {
            assert_eq!(ready(&line.resolution).name, ready(&before.resolution).name);
        }
    }
}

#[test]
fn names_of_two_faces_and_of_flavor() {
    let (world, _, search) = scene();
    let list = "1 Ice\n1 Fire/Ice\n1 Gelo\n1 Kodama’s Reach\n1 _____\n\
                1 Golbez, Clad in Darkness\n1 Who // What // When // Where // Why\n\
                1 Relámpago";
    let found = resolve(&world, &search, list);
    assert_eq!(
        found.iter().map(describe).collect::<Vec<_>>(),
        [
            "Fire // Ice sugerida (Fire // Ice)",
            "Fire // Ice sugerida (Fire // Ice)",
            "Fogo // Gelo sugerida (Fire // Ice)",
            "Kodama's Reach sugerida (Kodama's Reach)",
            "_____ sugerida (_____)",
            "Golbez, Clad In Darkness sugerida (Syr Konrad, the Grim)",
            "Who // What // When // Where // Why sugerida (Who // What // When // Where // Why)",
            // Sem acento, é o mesmo nome da carta em português.
            "Relâmpago sugerida (Thunderbolt)",
        ]
    );
}

#[test]
fn a_list_with_editions() {
    let (world, _, search) = scene();
    let list = "2 Opt (XLN) 65\n3 Contramágica (DMR) 45 *F*\n1 Opt (DMR) 60\n1 Opt (ZZZ)\n\
                1 Fire // Ice (DMR)\n1 Carta Que Nao Existe (DMR) 1";
    let found = resolve(&world, &search, list);
    assert_eq!(
        found.iter().map(describe).collect::<Vec<_>>(),
        [
            "Opt pedida xln 65",
            "Contramágica pedida dmr 45",
            // O 60 da edição é a Mystical Tutor.
            "outra edição: Opt sugerida (Opt)",
            "outra edição: Opt sugerida (Opt)",
            "Fire // Ice pedida dmr 215",
            "não existe",
        ]
    );
    let foil = ready(&found[1].resolution);
    assert_eq!((foil.quantity, foil.finish), (3, CardFinish::Foil));
}

#[test]
fn when_scryfall_asks_to_wait() {
    // O que o cabeçalho diz, ou uma espera que cresce.
    let cases: [(&[Option<u64>], &[u64]); 3] = [
        (&[Some(7)], &[0, 7100]),
        (&[None], &[0, 2100]),
        (&[None, None], &[0, 2100, 6200]),
    ];
    for (limits, expected) in cases {
        let (world, _, search) = scene();
        world.fail(limits.iter().map(|seconds| Fault::Status(429, *seconds)));
        world.fail([page(&[raw("Opt", 1)], false)]);
        let found = resolve(&world, &search, "1 Opt");
        assert_eq!(describe(&found[0]), "Opt sugerida (Opt)");
        let times: Vec<_> = world.times().iter().map(Duration::as_millis).collect();
        let expected: Vec<_> = expected.iter().map(|time| u128::from(*time)).collect();
        assert_eq!(times, expected);
    }
    // Não insiste para sempre, nem espera demais calado.
    for (limits, count) in [(vec![Some(1); 3], 3), (vec![Some(60)], 1)] {
        let (world, _, search) = scene();
        world.fail(
            limits
                .into_iter()
                .map(|seconds| Fault::Status(429, seconds)),
        );
        let found = resolve(&world, &search, "1 Opt");
        assert_eq!(
            found[0].resolution,
            Resolution::Unreached(SearchError::Busy)
        );
        assert_eq!(world.0.sent.borrow().len(), count);
    }
}

#[test]
fn a_network_that_falls_in_the_middle() {
    let (world, _, search) = scene();
    world.fail([
        Fault::None,
        Fault::Drop,
        Fault::Status(503, None),
        Fault::Drop,
    ]);
    let found = resolve(&world, &search, LIST);
    let is_left = |line: &&ResolvedEntry| matches!(line.resolution, Resolution::Unreached(_));
    let left: Vec<_> = found.iter().filter(is_left).collect();
    assert!((1..50).contains(&left.len()), "{}", left.len());
    assert!(
        found
            .iter()
            .all(|line| line.resolution != Resolution::NotFound)
    );
    let error = Resolution::Unreached(SearchError::Offline);
    assert!(left.iter().all(|line| line.resolution == error));

    // A tela tenta de novo só essas.
    let again: Vec<_> = left.iter().map(|line| line.entry.clone()).collect();
    world.fail([Fault::Status(400, None)]);
    let failed = world.run(search.resolve_list(again.clone(), Box::new(|_| ())));
    let failure = |line: &ResolvedEntry| {
        matches!(
            &line.resolution,
            Resolution::Unreached(SearchError::Failed(_))
        )
    };
    assert!(failed.iter().all(failure));
    let back: Vec<_> = failed.into_iter().map(|line| line.entry).collect();
    assert_eq!(back, again);
}

#[test]
fn leaving_in_the_middle() {
    // Antes da pausa da digitação, nada sai.
    let (world, _, search) = scene();
    let mut typing = search.search("opt".to_owned());
    assert!(poll(&mut typing).is_pending());
    drop(typing);
    while world.tick() {}
    assert_eq!(world.0.sent.borrow().len(), 0);

    // No meio da lista, com um pedido a caminho e outros por fazer.
    let mut list = search.resolve_list(entries(LIST), Box::new(|_| ()));
    while world.0.sent.borrow().len() < 2 {
        assert!(poll(&mut list).is_pending());
        world.tick();
    }
    drop(list);
    while world.tick() {}
    assert_eq!(world.0.sent.borrow().len(), 2);

    // Quem espera a vez e desiste não a gasta.
    let before = *world.times().last().unwrap();
    world.fail([page(&[raw("Opt", 1)], false)]);
    resolve(&world, &search, "1 Opt");
    let gap = world.times().last().unwrap().saturating_sub(before);
    assert!(gap <= INTERVAL + DELAY, "{gap:?}");
}

#[test]
fn a_list_without_a_network() {
    let (world, device, search) = scene();
    device.seen.borrow_mut().extend([
        printing("Opt", "dmr", None),
        printing("Negate", "mom", Some("Negar")),
        printing("Cancel", "a", Some("Repetido")),
        printing("Terror", "a", Some("Repetido")),
    ]);
    world.0.is_down.set(true);
    let list = "4 Opt\n1 Opt (DMR) 1\n1 Opt (XLN) 65\n1 Negar\n1 Repetido\n1 Ponder";
    let found = resolve(&world, &search, list);
    assert_eq!(
        found.iter().map(describe).collect::<Vec<_>>(),
        [
            "Opt sugerida (Opt)",
            "Opt pedida dmr 1",
            // A edição não se troca calada.
            "Offline",
            "Negar sugerida (Negate)",
            "2 cartas",
            "Offline",
        ]
    );
}

#[test]
fn a_device_that_fails() {
    let (world, device, search) = scene();
    device.is_broken.set(true);
    world.fail([page(&[raw("Opt", 1)], false), page(&[raw("Opt", 1)], false)]);
    let found = resolve(&world, &search, "1 Opt");
    assert_eq!(describe(&found[0]), "Opt sugerida (Opt)");
    let found = typed(&world, &search, "opt");
    assert_eq!(names(&found), ["Opt"]);
    assert_eq!(found.error, None);
}

#[test]
fn all_editions_of_a_card() {
    let (world, _, search) = scene();
    let colossus = "1b09d0cf-403c-4a15-aeee-602a1bdaf0c1".to_owned();
    let found = world.run(search.editions(colossus));
    assert_eq!((found.editions.len(), found.error), (8, None));
    let twice = found
        .editions
        .iter()
        .find(|e| e.card.printing.layout == "reversible_card");
    let twice = &twice.unwrap().card;
    assert_eq!(twice.printing.name, "Darksteel Colossus");
    assert!(twice.printing.has_back);
    let dates: Vec<_> = found
        .editions
        .iter()
        .map(|e| e.released_at.clone())
        .collect();
    assert!(dates.is_sorted_by(|newer, older| newer >= older));
    assert!(
        found
            .editions
            .iter()
            .all(|e| e.set_name.is_some() && !e.finishes.is_empty())
    );

    // Duas páginas, e a rede que cai na segunda.
    let (world, device, search): (World, Device, Scryfall) = scene();
    device
        .seen
        .borrow_mut()
        .push(printing("Ilha", "velha", None));
    let first = [raw("Ilha", 1), raw("Ilha", 2)];
    world.fail([page(&first, true), page(&[raw("Ilha", 3)], false)]);
    let found = world.run(search.editions("oracle-Ilha".to_owned()));
    assert_eq!((found.editions.len(), found.error), (3, None));
    world.fail([page(&first, true), Fault::Drop, Fault::Drop, Fault::Drop]);
    let found = world.run(search.editions("oracle-Ilha".to_owned()));
    assert_eq!(found.editions.len(), 3);
    assert_eq!(found.editions[2].card.printing.set_code, "velha");
    assert_eq!(found.error, Some(SearchError::Offline));
}

/// Duas buscas ao mesmo tempo dividem o limite.
#[test]
fn two_searches_share_the_limit() {
    let (world, _, search) = scene();
    world.fail(vec![page(&[raw("Opt", 1)], false); 2]);
    let mut one = search.resolve_list(entries("1 Opt"), Box::new(|_| ()));
    let mut two = search.resolve_list(entries("1 Opt"), Box::new(|_| ()));
    let mut left = 2;
    let (mut is_one, mut is_two) = (false, false);
    while left > 0 {
        if !is_one && let Poll::Ready(_) = poll(&mut one) {
            (is_one, left) = (true, left - 1);
        }
        if !is_two && let Poll::Ready(_) = poll(&mut two) {
            (is_two, left) = (true, left - 1);
        }
        world.tick();
    }
    let times = world.times();
    assert_eq!(times.len(), 2);
    assert!(gaps(&times)[0] >= INTERVAL);
}
