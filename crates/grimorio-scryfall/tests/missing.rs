//! As fichas que faltam, com respostas gravadas do Scryfall ou inventadas, sem rede.
#![cfg(not(target_arch = "wasm32"))]
#![expect(clippy::unwrap_used, clippy::panic, reason = "teste")]

#[expect(dead_code, reason = "serve também à busca")]
mod common;

use std::cell::RefCell;
use std::rc::Rc;
use std::task::Poll;
use std::time::Duration;

use common::{Device, Fault, World, poll, scene};
use grimorio_core::deck_import::parse_deck_list;
use grimorio_core::search::{
    CardSearch, MissingCards, MissingPrinting, Progress, Resolution, Search, SearchError,
};
use grimorio_scryfall::{INTERVAL, Scryfall};
use serde_json::{Value, json};

const FULL: &str = include_str!("respostas/34.json");

fn used(id: &str, name: &str) -> MissingPrinting {
    MissingPrinting {
        id: id.to_owned(),
        names: vec![name.to_owned()],
    }
}

fn use_cards(device: &Device, count: usize) {
    let ids = (0..count).map(|at| format!("1d000000-0000-4000-8000-00000000{at:04}"));
    *device.used.borrow_mut() = ids.map(|id| used(&id, &id)).collect();
}

/// Os ids que ficaram sem ficha, com o motivo.
fn without(device: &Device) -> Vec<(String, String)> {
    let unknown = device.unknown.borrow();
    let pairs = unknown.iter().map(|no| (no.id.clone(), no.reason.clone()));
    pairs.collect()
}

/// Uma carta inventada, como o Scryfall a mandaria.
fn raw(id: &str) -> Value {
    json!({
        "id": id, "oracle_id": format!("oracle-{id}"), "name": id, "lang": "en",
        "layout": "normal", "set": "tst", "collector_number": "1",
    })
}

/// A resposta para os lotes de `use_cards`, do primeiro id até antes do outro.
fn batch(ids: std::ops::Range<usize>) -> Fault {
    let cards: Vec<_> = ids
        .map(|at| raw(&format!("1d000000-0000-4000-8000-00000000{at:04}")))
        .collect();
    Fault::Says(json!({ "data": cards, "not_found": [] }))
}

fn fetch(world: &World, search: &Scryfall) -> (MissingCards, Vec<(usize, usize)>) {
    let steps = Rc::new(RefCell::new(Vec::new()));
    let ours = steps.clone();
    let note = move |step: Progress| ours.borrow_mut().push((step.done, step.total));
    let found = world.run(search.fetch_missing(Box::new(note)));
    (found, steps.take())
}

fn stopped(left: usize, error: SearchError) -> MissingCards {
    MissingCards {
        left,
        error: Some(error),
    }
}

/// Um lote de verdade: 71 cartas comuns, uma ficha de criatura, uma reversível, uma só digital
/// e um id que não existe.
#[test]
fn a_full_batch() {
    let record: Value = serde_json::from_str(FULL).unwrap();
    let ids = record["request"]["body"]["identifiers"].as_array().unwrap();
    let ids = ids.iter().map(|id| id["id"].as_str().unwrap().to_owned());
    let ids: Vec<_> = ids.collect();
    let (world, device, search) = scene();
    let names: Vec<_> = record["body"]["data"].as_array().unwrap().iter().collect();
    *device.used.borrow_mut() = ids
        .iter()
        .map(|id| {
            let card = names.iter().find(|card| card["id"] == **id);
            used(
                id,
                card.map_or("Não existe", |card| card["name"].as_str().unwrap()),
            )
        })
        .collect();
    let (found, steps) = fetch(&world, &search);
    assert_eq!(found, MissingCards::default());
    assert_eq!(steps, [(0, 75), (75, 75)]);
    let nobody = "00000000-0000-4000-8000-000000000000";
    let reason = "o Scryfall não conhece";
    assert_eq!(without(&device), [(nobody.to_owned(), reason.to_owned())]);
    let seen = device.seen.borrow().clone();
    assert_eq!(seen.len(), 74);
    assert!(seen.iter().all(|card| ids.contains(&card.id)));
    assert!(seen.iter().all(|card| !card.type_line.is_empty()));
    assert!(seen.iter().any(|card| card.layout == "token"));
    let digital: Vec<_> = seen
        .iter()
        .filter(|card| device.digital.borrow().contains(&card.id))
        .map(|card| &*card.name)
        .collect();
    assert_eq!(digital, ["Black Lotus"]);
    // Sem nenhuma faltando, não há pedido.
    assert_eq!(fetch(&world, &search), (found, vec![(0, 0)]));
    assert_eq!(world.times().len(), 1);
}

#[test]
fn a_network_that_falls_in_the_middle() {
    let (world, device, search) = scene();
    use_cards(&device, 200);
    world.fail([batch(0..75), Fault::Drop, Fault::Drop]);
    let (found, steps) = fetch(&world, &search);
    assert_eq!(found, stopped(125, SearchError::Offline));
    assert_eq!(steps, [(0, 200), (75, 200)]);
    assert_eq!(device.seen.borrow().len(), 75);
    // Na outra vez, só o que falta.
    world.fail([Fault::Drop, batch(75..150), batch(150..200)]);
    let (found, steps) = fetch(&world, &search);
    assert_eq!(found, MissingCards::default());
    assert_eq!(steps, [(0, 125), (75, 125), (125, 125)]);
    assert_eq!(device.seen.borrow().len(), 200);
    assert!(device.unknown.borrow().is_empty());
}

#[test]
fn when_scryfall_asks_to_wait() {
    let (world, device, search) = scene();
    use_cards(&device, 1);
    world.fail([Fault::Status(429, None), batch(0..1)]);
    assert_eq!(fetch(&world, &search).0, MissingCards::default());

    for limits in [vec![None, None], vec![Some(60)]] {
        let (world, device, search) = scene();
        use_cards(&device, 80);
        let count = limits.len();
        world.fail(limits.into_iter().map(|wait| Fault::Status(429, wait)));
        assert_eq!(fetch(&world, &search).0, stopped(80, SearchError::Busy));
        assert_eq!(world.times().len(), count);
        assert!(device.unknown.borrow().is_empty());
    }
}

/// A resposta que não chega inteira, ou não é de carta, não diz nada de nenhuma.
#[test]
fn an_answer_that_says_nothing_marks_nothing() {
    for bad in [
        Fault::Cut,
        Fault::Says(json!({})),
        Fault::Says(json!([])),
        Fault::Status(403, None),
    ] {
        let (world, device, search) = scene();
        use_cards(&device, 225);
        world.fail([batch(0..75), bad]);
        let (found, _) = fetch(&world, &search);
        assert_eq!(found.left, 150);
        assert!(matches!(found.error, Some(SearchError::Failed(_))));
        assert_eq!(device.seen.borrow().len(), 75);
        assert!(device.unknown.borrow().is_empty());
        assert_eq!(world.times().len(), 2);
    }
}

/// A que não veio, a que ninguém pediu e as que não dizem de que carta são. Nenhuma é pedida de
/// novo na abertura seguinte.
#[test]
fn a_card_without_data_is_not_asked_again() {
    let (world, device, search) = scene();
    use_cards(&device, 5);
    let (mut none, mut empty) = (
        raw("1d000000-0000-4000-8000-000000000001"),
        raw("1d000000-0000-4000-8000-000000000002"),
    );
    none["oracle_id"] = Value::Null;
    empty["oracle_id"] = json!("");
    world.fail([Fault::Says(json!({
        "data": [raw("1d000000-0000-4000-8000-000000000000"), none, empty, raw("outra")],
        "not_found": [{ "id": "1d000000-0000-4000-8000-000000000003" }, { "id": "mais uma" }, { "name": "x" }],
    }))]);
    assert_eq!(fetch(&world, &search).0, MissingCards::default());
    assert_eq!(device.seen.borrow().len(), 1);
    let reasons = [
        ("1d000000-0000-4000-8000-000000000001", "sem oracle_id"),
        ("1d000000-0000-4000-8000-000000000002", "sem oracle_id"),
        (
            "1d000000-0000-4000-8000-000000000003",
            "o Scryfall não conhece",
        ),
        (
            "1d000000-0000-4000-8000-000000000004",
            "não veio na resposta",
        ),
    ];
    let reasons = reasons.map(|(id, why)| (id.to_owned(), why.to_owned()));
    assert_eq!(without(&device), reasons);
    fetch(&world, &search);
    assert_eq!(world.times().len(), 1);
}

/// O que fazer com um id do lote.
#[derive(Clone, Copy)]
enum Bad {
    /// O Scryfall recusa o pedido inteiro.
    Refused,
    /// A carta vem num formato que não se lê.
    Odd,
}

/// Responde a cada pedido como o Scryfall, com estes ids estragados.
fn answer_all(world: &World, search: &Scryfall, bad: &[(&str, Bad)]) -> MissingCards {
    let mut fetching = search.fetch_missing(Box::new(|_| ()));
    let mut answered = 0;
    loop {
        // O pedido só lê a resposta depois da demora: dá tempo de prepará-la.
        let is_empty = world.0.faults.borrow().is_empty();
        world.fail(is_empty.then_some(Fault::Asked));
        if let Poll::Ready(found) = poll(&mut fetching) {
            world.0.faults.borrow_mut().clear();
            return found;
        }
        let sent = world.0.sent.borrow().len();
        if sent > answered {
            answered = sent;
            let body = world.0.sent.borrow()[sent - 1].1.body.clone().unwrap();
            let body: Value = serde_json::from_str(&body).unwrap();
            let ids = body["identifiers"].as_array().unwrap().iter();
            let ids: Vec<_> = ids.map(|id| id["id"].as_str().unwrap()).collect();
            let of = |id: &str| bad.iter().find(|(bad, _)| *bad == id).map(|(_, how)| *how);
            let reply = if ids.iter().any(|id| matches!(of(id), Some(Bad::Refused))) {
                Fault::Status(400, None)
            } else {
                let card = |id: &&str| match of(id) {
                    Some(_) => json!({ "id": id, "name": 7 }),
                    None => raw(id),
                };
                let cards: Vec<_> = ids.iter().map(card).collect();
                Fault::Says(json!({ "data": cards, "not_found": [] }))
            };
            *world.0.asked.borrow_mut() = Some(reply);
        }
        world.tick();
    }
}

/// Um id que o Scryfall recusa, ou dois, ou uma carta que não se lê: as outras ganham a ficha
/// na mesma vez, e os ruins não são pedidos de novo.
#[test]
fn bad_ids_do_not_hold_the_others() {
    let cases: [&[(&str, Bad)]; 5] = [
        &[("1d000000-0000-4000-8000-000000000030", Bad::Refused)],
        &[
            ("1d000000-0000-4000-8000-000000000000", Bad::Refused),
            ("1d000000-0000-4000-8000-000000000074", Bad::Refused),
        ],
        &[
            ("1d000000-0000-4000-8000-000000000040", Bad::Refused),
            ("1d000000-0000-4000-8000-000000000041", Bad::Refused),
        ],
        &[("1d000000-0000-4000-8000-000000000012", Bad::Odd)],
        &[
            ("1d000000-0000-4000-8000-000000000012", Bad::Odd),
            ("1d000000-0000-4000-8000-000000000100", Bad::Refused),
        ],
    ];
    for bad in cases {
        let (world, device, search) = scene();
        use_cards(&device, 150);
        assert_eq!(answer_all(&world, &search, bad), MissingCards::default());
        assert_eq!(device.seen.borrow().len(), 150 - bad.len());
        let marked = without(&device);
        assert_eq!(marked.len(), bad.len());
        for (id, _) in bad {
            assert!(marked.contains(&((*id).to_owned(), "pedido recusado".to_owned())));
        }
        let count = world.times().len();
        assert!(count <= 2 + 14 * bad.len(), "{count} pedidos");
        fetch(&world, &search);
        assert_eq!(world.times().len(), count);
    }
    // Sozinho, sem nenhuma outra resposta.
    let (world, device, search) = scene();
    use_cards(&device, 1);
    world.fail([Fault::Status(400, None)]);
    assert_eq!(fetch(&world, &search).0, MissingCards::default());
    assert_eq!(device.unknown.borrow().len(), 1);
}

/// Se o Scryfall recusa tudo, a culpa não é dos ids: para logo e não anota nenhum.
#[test]
fn a_scryfall_that_refuses_everything_marks_nothing() {
    let (world, device, search) = scene();
    use_cards(&device, 300);
    world.fail(vec![Fault::Status(400, None); 100]);
    let (found, _) = fetch(&world, &search);
    assert_eq!(found.left, 300);
    assert!(matches!(found.error, Some(SearchError::Failed(_))));
    assert!(device.unknown.borrow().is_empty());
    assert!(world.times().len() < 60, "{}", world.times().len());
}

/// Ids ruins vizinhos, no começo da lista: uma resposta boa do outro lado diz que a culpa é
/// deles, e nenhuma carta boa fica sem ficha.
#[test]
fn bad_neighbours_do_not_hold_the_others() {
    let id = |at: usize| format!("1d000000-0000-4000-8000-00000000{at:04}");
    for (count, bad) in [(150, 0..10), (150, 0..15), (150, 60..79), (12, 0..11)] {
        let (world, device, search) = scene();
        use_cards(&device, count);
        let ids: Vec<_> = bad.map(id).collect();
        let bad: Vec<_> = ids.iter().map(|id| (&**id, Bad::Refused)).collect();
        assert_eq!(answer_all(&world, &search, &bad), MissingCards::default());
        assert_eq!(device.seen.borrow().len(), count - bad.len());
        assert_eq!(without(&device).len(), bad.len());
    }
    // Sem nenhuma carta boa, não se sabe de quem é a culpa.
    let (world, device, search) = scene();
    use_cards(&device, 12);
    world.fail(vec![Fault::Status(400, None); 100]);
    let (found, _) = fetch(&world, &search);
    assert_eq!(found.left, 12);
    assert!(found.error.is_some());
    assert!(device.unknown.borrow().is_empty());
}

/// Com uma ficha no aparelho, um pedido por ela diz que a culpa é dos ids, quantos forem e
/// onde estiverem.
#[test]
fn a_known_card_tells_whose_fault_it_is() {
    let id = |at: usize| format!("1d000000-0000-4000-8000-00000000{at:04}");
    for bad in [140..150, 0..45, 100..150, 0..150] {
        let (world, device, search) = scene();
        use_cards(&device, 1);
        assert_eq!(answer_all(&world, &search, &[]), MissingCards::default());
        let ids: Vec<_> = (1000..1150).map(id).collect();
        *device.used.borrow_mut() = ids.iter().map(|id| used(id, id)).collect();
        let count = bad.len();
        let bad: Vec<_> = ids[bad].iter().map(|id| (&**id, Bad::Refused)).collect();
        assert_eq!(answer_all(&world, &search, &bad), MissingCards::default());
        assert_eq!(device.seen.borrow().len(), 151 - count);
        assert_eq!(without(&device).len(), count);
    }
    // Recusa também a que já veio: a culpa não é dos ids.
    let (world, device, search) = scene();
    use_cards(&device, 1);
    assert_eq!(answer_all(&world, &search, &[]), MissingCards::default());
    use_cards(&device, 100);
    let before = world.times().len();
    world.fail(vec![Fault::Status(400, None); 300]);
    let (found, _) = fetch(&world, &search);
    assert_eq!(found.left, 99);
    assert!(found.error.is_some());
    assert!(device.unknown.borrow().is_empty());
    assert!(world.times().len() - before < 50);
}

/// O Scryfall recusa o lote inteiro por um id que não é UUID da versão 4: esses nem vão.
#[test]
fn a_malformed_id_is_not_sent() {
    let (world, device, search) = scene();
    use_cards(&device, 1);
    let malformed = [
        "",
        "xyz",
        "00000000000040008000000000000000",
        "00000000-0000-0000-0000-000000000000",
        "1d000000-0000-1000-8000-000000000001",
        "1d000000-0000-4000-c000-000000000001",
    ];
    let mut cards = device.used.borrow_mut();
    cards.extend(malformed.map(|id| used(id, "Opt")));
    drop(cards);
    world.fail([batch(0..1)]);
    let (found, steps) = fetch(&world, &search);
    assert_eq!(found, MissingCards::default());
    assert_eq!(steps, [(0, 7), (6, 7), (7, 7)]);
    let marked = without(&device);
    assert_eq!(marked.len(), 6);
    assert!(marked.iter().all(|(_, why)| why == "id fora do formato"));
    let sent = world.0.sent.borrow();
    assert_eq!(sent.len(), 1);
    let body = sent[0].1.body.as_ref().unwrap();
    assert_eq!(body.matches("\"id\"").count(), 1);
}

/// O id certo com a ficha de outra carta. O nome em português numa impressão em inglês não é
/// outra carta: o aplicativo antigo trocava a edição e deixava o nome.
#[test]
fn the_name_tells_another_card() {
    let named = |id: &str, name: &str, printed: Option<&str>| {
        let mut card = raw(id);
        card["name"] = json!(name);
        card["printed_name"] = json!(printed);
        card["oracle_id"] = json!(format!("oracle-{name}"));
        card
    };
    let (world, device, search) = scene();
    let read = |card: Value| {
        let (world, device, search) = scene();
        let id = card["id"].as_str().unwrap().to_owned();
        let name = card["name"].as_str().unwrap().to_owned();
        *device.used.borrow_mut() = vec![used(&id, &name)];
        world.fail([Fault::Says(json!({ "data": [card] }))]);
        fetch(&world, &search);
        device.seen.borrow()[0].clone()
    };
    *device.listed.borrow_mut() = vec![
        read(named(
            "1d000000-0000-4000-8000-000000000001",
            "Lightning Bolt",
            Some("Raio"),
        )),
        read(named(
            "1d000000-0000-4000-8000-000000000002",
            "Shock",
            Some("Choque"),
        )),
    ];
    *device.used.borrow_mut() = vec![
        used("1d000000-0000-4000-8000-00000000000a", "Raio"),
        used("1d000000-0000-4000-8000-00000000000b", "Choque"),
        used(
            "1d000000-0000-4000-8000-00000000000c",
            "Nome que ninguém conhece",
        ),
        used("1d000000-0000-4000-8000-00000000000d", "Relâmpago"),
    ];
    world.fail([Fault::Says(json!({ "data": [
        named("1d000000-0000-4000-8000-00000000000a", "Lightning Bolt", None),
        named("1d000000-0000-4000-8000-00000000000b", "Lightning Bolt", None),
        named("1d000000-0000-4000-8000-00000000000c", "Lightning Bolt", None),
        named("1d000000-0000-4000-8000-00000000000d", "Lightning Bolt", Some("Relampago")),
    ] }))]);
    assert_eq!(fetch(&world, &search).0, MissingCards::default());
    let seen = device.seen.borrow();
    let seen: Vec<_> = seen.iter().map(|card| &*card.id).collect();
    assert_eq!(
        seen,
        [
            "1d000000-0000-4000-8000-00000000000a",
            "1d000000-0000-4000-8000-00000000000c",
            "1d000000-0000-4000-8000-00000000000d"
        ]
    );
    let other = "a ficha é de outra carta";
    assert_eq!(
        without(&device),
        [(
            "1d000000-0000-4000-8000-00000000000b".to_owned(),
            other.to_owned()
        )]
    );
}

/// Quem tem a Black Lotus do Magic Online vê a ficha dela, e a lista de outro deck continua a
/// trazer a de papel.
#[test]
fn a_digital_card_is_never_the_answer() {
    let (world, device, search) = scene();
    let mut digital = raw("1d000000-0000-4000-8000-000000000001");
    digital["name"] = json!("Black Lotus");
    digital["games"] = json!(["mtgo"]);
    *device.used.borrow_mut() = vec![used("1d000000-0000-4000-8000-000000000001", "Black Lotus")];
    world.fail([Fault::Says(json!({ "data": [digital] }))]);
    assert_eq!(fetch(&world, &search).0, MissingCards::default());
    let mut paper = device.seen.borrow()[0].clone();
    assert_eq!(paper.id, "1d000000-0000-4000-8000-000000000001");
    "lea".clone_into(&mut paper.id);
    *device.listed.borrow_mut() = vec![paper];

    let lines = parse_deck_list("1 Black Lotus").entries;
    let found = world.run(search.resolve_list(lines, Box::new(|_| ())));
    let Resolution::Found(card) = &found[0].resolution else {
        panic!("{found:?}");
    };
    assert_eq!(card.printing.as_ref().unwrap().printing().id, "lea");
    let typed = world.run(search.search("black lotus".to_owned()));
    let ids: Vec<_> = typed.cards.iter().map(|card| &*card.printing.id).collect();
    assert_eq!(ids, ["lea"]);
}

#[test]
fn a_device_that_fails_stops_it() {
    let (world, device, search) = scene();
    use_cards(&device, 80);
    device.is_broken.set(true);
    let (found, _) = fetch(&world, &search);
    assert!(matches!(found.error, Some(SearchError::Failed(_))));
    assert_eq!(world.times().len(), 0);
}

/// Anda até `at`, com o pedido de trás andando junto.
fn until(world: &World, behind: &mut Search<MissingCards>, at: usize) {
    while world.times().len() < at {
        assert!(poll(behind).is_pending());
        world.tick();
    }
}

#[test]
fn leaving_or_asking_again_stops_the_first() {
    let (world, device, search) = scene();
    use_cards(&device, 300);
    world.fail([batch(0..75), batch(75..150)]);
    let mut first = search.fetch_missing(Box::new(|_| ()));
    until(&world, &mut first, 2);
    drop(first);
    while world.tick() {}
    assert_eq!(world.times().len(), 2);
    assert_eq!(device.seen.borrow().len(), 75);

    world.fail([
        batch(75..150),
        batch(75..150),
        batch(150..225),
        batch(225..300),
    ]);
    let mut first = search.fetch_missing(Box::new(|_| ()));
    until(&world, &mut first, 3);
    let mut second = search.fetch_missing(Box::new(|_| ()));
    let (mut one, mut two) = (None, None);
    while one.is_none() || two.is_none() {
        if two.is_none()
            && let Poll::Ready(found) = poll(&mut second)
        {
            two = Some(found);
        }
        if one.is_none()
            && let Poll::Ready(found) = poll(&mut first)
        {
            one = Some(found);
        }
        world.tick();
    }
    // O lote que já ia a caminho ainda se guarda.
    assert_eq!(one.unwrap().left, 150);
    assert_eq!(two, Some(MissingCards::default()));
    assert_eq!(world.times().len(), 6);
}

/// A chamada que espera a vez e é substituída não manda o lote: quem o pede é a nova.
#[test]
fn the_replaced_call_sends_nothing_more() {
    let (world, device, search) = scene();
    use_cards(&device, 150);
    world.fail([batch(0..75), batch(75..150)]);
    let mut first = search.fetch_missing(Box::new(|_| ()));
    until(&world, &mut first, 1);
    while device.seen.borrow().is_empty() {
        assert!(poll(&mut first).is_pending());
        world.tick();
    }
    // Já espera a vez do segundo lote.
    let mut second = search.fetch_missing(Box::new(|_| ()));
    assert!(poll(&mut second).is_pending());
    let stopped = world.run(first);
    assert_eq!((stopped.left, stopped.error), (75, None));
    assert_eq!(world.run(second), MissingCards::default());
    assert_eq!(world.times().len(), 2);
}

/// Quando saiu cada pedido, e se foi de fichas.
fn sent(world: &World) -> Vec<(Duration, bool)> {
    let sent = world.0.sent.borrow();
    let is_behind = |body: &Option<String>| body.as_ref().is_some_and(|b| b.contains("\"id\""));
    sent.iter()
        .map(|(at, request)| (*at, is_behind(&request.body)))
        .collect()
}

/// Anda com o pedido de trás, que pode acabar antes do resto.
fn go_on(behind: &mut Option<Search<MissingCards>>) {
    if behind
        .as_mut()
        .is_some_and(|search| poll(search).is_ready())
    {
        *behind = None;
    }
}

/// Quem digita não espera pelas fichas, em qualquer ponto de um lote. Enquanto a busca dura,
/// nenhum lote sai.
#[test]
fn typing_goes_ahead() {
    let page = || Fault::Says(json!({ "data": [raw("Opt")], "has_more": false }));
    let took =
        |world: &World, start: Duration, mut search: Search<_>, behind: &mut Option<Search<_>>| {
            loop {
                if let Poll::Ready(found) = poll(&mut search) {
                    let _: grimorio_core::search::FoundCards = found;
                    return world.now_at().saturating_sub(start);
                }
                go_on(behind);
                world.tick();
            }
        };
    let (world, _, search) = scene();
    world.fail([page()]);
    let mut nothing = None;
    let alone = took(
        &world,
        Duration::ZERO,
        search.search("opt".into()),
        &mut nothing,
    );

    for ms in (0..1200).step_by(50) {
        let (world, device, search) = scene();
        use_cards(&device, 750);
        world.fail([batch(0..75)]);
        let mut behind = search.fetch_missing(Box::new(|_| ()));
        until(&world, &mut behind, 1);
        let mut behind = Some(behind);
        // Um despertador neste ponto do intervalo.
        let start = world.now_at() + Duration::from_millis(ms);
        let mut alarm = world.alarm(Duration::from_millis(ms));
        // O segundo lote sai um segundo depois do primeiro, que saiu no zero.
        let next = if start > INTERVAL * 2 {
            vec![batch(75..150)]
        } else {
            vec![]
        };
        world.fail(next);
        while poll(&mut alarm).is_pending() {
            go_on(&mut behind);
            world.tick();
        }
        world.fail([page()]);
        let time = took(&world, start, search.search("opt".into()), &mut behind);
        assert_eq!(time, alone, "{ms} ms depois do lote");
        let last = sent(&world).pop().unwrap();
        assert!(!last.1, "saiu um lote no meio da busca");
    }
}

/// Lotes, buscas e listas misturados: nunca mais de dois pedidos num segundo, e nenhum lote
/// entre o começo e o fim de uma lista.
#[test]
fn everyone_together_keeps_the_limit() {
    let (world, device, search) = scene();
    use_cards(&device, 3000);
    let answer = || Fault::Says(json!({ "data": [], "not_found": [] }));
    world.fail(vec![answer(); 200]);
    let mut behind = Some(search.fetch_missing(Box::new(|_| ())));
    let mut seed = 7_u64;
    let mut lists = Vec::new();
    for _ in 0..12 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let mut alarm = world.alarm(Duration::from_millis(seed % 3000));
        while poll(&mut alarm).is_pending() {
            go_on(&mut behind);
            world.tick();
        }
        let start = world.now_at();
        let lines = parse_deck_list("1 Opt\n1 Ponder").entries;
        let mut list = search.resolve_list(lines, Box::new(|_| ()));
        while poll(&mut list).is_pending() {
            go_on(&mut behind);
            world.tick();
        }
        lists.push((start, world.now_at()));
    }
    while behind.is_some() {
        go_on(&mut behind);
        world.tick();
    }
    let sent = sent(&world);
    let batches = sent.iter().filter(|(_, is_batch)| *is_batch);
    assert_eq!(batches.clone().count(), 40);
    for three in sent.windows(3) {
        let time = three[2].0.saturating_sub(three[0].0);
        assert!(time >= INTERVAL * 2, "{three:?}");
    }
    for (at, _) in batches {
        let is_inside = |(start, end): &(Duration, Duration)| start < at && at < end;
        assert!(!lists.iter().any(is_inside), "{at:?}");
    }
}
