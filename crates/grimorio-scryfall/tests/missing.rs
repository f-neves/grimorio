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
use grimorio_core::search::{CardSearch, MissingCards, Progress, Search, SearchError};
use grimorio_scryfall::{INTERVAL, Scryfall};
use serde_json::{Value, json};

const FULL: &str = include_str!("respostas/34.json");

fn use_cards(device: &Device, count: usize) {
    *device.used.borrow_mut() = (0..count).map(|at| format!("id-{at:04}")).collect();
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
    let cards: Vec<_> = ids.map(|at| raw(&format!("id-{at:04}"))).collect();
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
    device.used.borrow_mut().clone_from(&ids);
    let (found, steps) = fetch(&world, &search);
    assert_eq!(found, MissingCards::default());
    assert_eq!(steps, [(0, 75), (75, 75)]);
    assert_eq!(
        *device.unknown.borrow(),
        ["00000000-0000-4000-8000-000000000000"]
    );
    let seen = device.seen.borrow().clone();
    assert_eq!(seen.len(), 74);
    assert!(seen.iter().all(|card| ids.contains(&card.id)));
    assert!(seen.iter().all(|card| !card.type_line.is_empty()));
    assert!(seen.iter().any(|card| card.layout == "token"));
    assert!(seen.iter().any(|card| card.name == "Black Lotus"));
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

/// Só o que o Scryfall diz não conhecer fica anotado.
#[test]
fn an_answer_that_says_nothing_marks_nothing() {
    for bad in [
        Fault::Cut,
        Fault::Says(json!({})),
        Fault::Says(json!([])),
        Fault::Status(400, None),
    ] {
        let (world, device, search) = scene();
        use_cards(&device, 225);
        // Um lote assim não segura o seguinte. O segundo encerra.
        world.fail([bad.clone(), batch(75..150), bad]);
        let (found, _) = fetch(&world, &search);
        assert_eq!(found.left, 150);
        assert!(matches!(found.error, Some(SearchError::Failed(_))));
        assert_eq!(device.seen.borrow().len(), 75);
        assert!(device.unknown.borrow().is_empty());
    }
    // A que não veio, a que ninguém pediu e a que não diz de que carta é.
    let (world, device, search) = scene();
    use_cards(&device, 3);
    let mut nameless = raw("id-0001");
    nameless["oracle_id"] = Value::Null;
    world.fail([Fault::Says(json!({
        "data": [raw("id-0000"), nameless, raw("outra")],
        "not_found": [{ "id": "mais uma" }, { "name": "x" }],
    }))]);
    let left = MissingCards {
        left: 2,
        error: None,
    };
    assert_eq!(fetch(&world, &search).0, left);
    assert_eq!(device.seen.borrow().len(), 1);
    assert!(device.unknown.borrow().is_empty());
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
