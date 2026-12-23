//! A busca com respostas gravadas do Scryfall, sem rede.
#![cfg(not(target_arch = "wasm32"))]
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "num teste, o erro inesperado deve parar tudo"
)]

#[expect(dead_code, reason = "serve também às fichas que faltam")]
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
}

/// "Pó" é uma face, e há mais cartas com "po" no nome do que cabem na resposta.
#[test]
fn a_face_beyond_the_limit() {
    let (world, device, search) = scene();
    let many = (0..200).map(|at| printing(&format!("Porto {at}"), "en", None));
    device.listed.borrow_mut().extend(many);
    let dust = printing("Ash // Dust", "pt", Some("Cinza // Pó"));
    device.listed.borrow_mut().push(dust);
    let found = typed(&world, &search, "pó");
    assert_eq!((names(&found)[0], found.has_more), ("Cinza // Pó", true));
}

/// Com o índice, a lista não vai à rede pelo que ele tem.
#[test]
fn a_hundred_lines_with_an_index() {
    let (world, device, search) = scene();
    let before = resolve(&world, &search, LIST);
    let asked = world.times().len();
    let mut all = device.seen.take();
    all.retain(|printing| ["en", "pt"].contains(&&*printing.lang));
    let is_there = |line: &&ResolvedEntry| line.resolution != Resolution::NotFound;
    let there: Vec<_> = before.iter().filter(is_there).collect();
    let raws: Vec<_> = there.iter().map(|line| &*line.entry.raw).collect();
    assert_eq!((raws.len(), asked), (98, 5));

    let (world, device, search) = scene();
    world.0.is_down.set(true);
    *device.listed.borrow_mut() = all;
    let after = resolve(&world, &search, &raws.join("\n"));
    assert_eq!(after.len(), 98);
    for (after, before) in after.iter().zip(there) {
        assert_eq!(describe(after), describe(before));
    }
    assert_eq!(world.times(), Vec::<Duration>::new());
    // Estar no índice não é ter sido vista.
    assert_eq!(*device.seen.borrow(), []);
}

#[test]
fn a_list_with_an_index() {
    let (world, device, search) = scene();
    device.listed.borrow_mut().extend([
        printing("Opt", "xln", None),
        printing("Opt", "dmr", Some("Optar")),
        printing("Fire // Ice", "apc", None),
        printing("Hazmat Suit (Used)", "unf", None),
        // Nome com um sinal que o teclado não tem.
        printing("Non\u{2011}Human Cannonball", "unf", None),
        printing("Cancel", "a", Some("Repetido")),
        printing("Terror", "a", Some("Repetido")),
    ]);
    let list = "1 Optar\n1 opt (xln) 1\n1 Ice\n1 Fire/Ice\n1 Hazmat Suit (Used)\n\
                1 Non-Human Cannonball\n1 Repetido";
    let found = resolve(&world, &search, list);
    let found: Vec<_> = found.iter().map(describe).collect();
    assert_eq!(
        found,
        [
            "Optar sugerida (Opt)",
            "Opt pedida xln 1",
            "Fire // Ice sugerida (Fire // Ice)",
            "Fire // Ice sugerida (Fire // Ice)",
            "Hazmat Suit (Used) sugerida (Hazmat Suit (Used))",
            "Non\u{2011}Human Cannonball sugerida (Non\u{2011}Human Cannonball)",
            "2 cartas",
        ]
    );
    assert_eq!(world.times(), Vec::<Duration>::new());

    // Só a edição que o índice não mostra e o nome que ele não tem vão à rede.
    let list = "1 Opt\n1 Opt (TST) 7\n1 Ponder";
    world.fail([
        page(&[raw("Ponder", 1)], false),
        page(&[raw("Opt", 7)], false),
    ]);
    let found = resolve(&world, &search, list);
    let found: Vec<_> = found.iter().map(describe).collect();
    assert_eq!(
        found,
        [
            "Opt sugerida (Opt)",
            "Opt pedida tst 7",
            "Ponder sugerida (Ponder)"
        ]
    );
    let sent = world.0.sent.take();
    let bodies: Vec<_> = sent.into_iter().map(|(_, sent)| sent.body).collect();
    assert_eq!(bodies.len(), 2);
    assert!(!bodies[0].as_ref().unwrap().contains("Opt"));

    // Sem rede, a edição pedida não se troca calada.
    world.0.is_down.set(true);
    let found = resolve(&world, &search, "1 Opt (ZZZ) 9\n1 Counterspell\n1 Opt");
    let found: Vec<_> = found.iter().map(describe).collect();
    assert_eq!(found, ["Offline", "Offline", "Opt sugerida (Opt)"]);
}

/// Os nomes que só um sinal ou um espaço separa. A segunda de cada par é de teste de jogo.
const ALMOST: [[&str; 2]; 8] = [
    ["Rampant Growth", "Rampant, Growth"],
    ["Lava Axe", "Lava, Axe"],
    ["Clear the Mind", "Clear, the Mind"],
    ["Gather the Townsfolk", "Gather, the Townsfolk"],
    ["Glimpse the Unthinkable", "Glimpse, the Unthinkable"],
    ["Ransack the Lab", "Ransack, the Lab"],
    ["Wasteland", "Waste Land"],
    ["Monster Mashup", "Monster Mash-Up"],
];

#[test]
fn names_that_differ_by_a_sign() {
    let (world, device, search) = scene();
    for [common, playtest] in ALMOST {
        let both = [printing(playtest, "unk", None), printing(common, "a", None)];
        device.listed.borrow_mut().extend(both);
    }
    // Os dois na mesma lista não se misturam.
    let names: Vec<_> = ALMOST.into_iter().flatten().collect();
    let list: Vec<_> = names.iter().map(|name| format!("1 {name}")).collect();
    let found = resolve(&world, &search, &list.join("\n"));
    let found: Vec<_> = found.iter().map(describe).collect();
    let expected = names.iter().map(|name| format!("{name} sugerida ({name})"));
    assert_eq!(found, expected.collect::<Vec<_>>());
    // Sem nome igual, vale o que só difere nos sinais, e a comum ganha.
    let found = resolve(&world, &search, "1 Lava-Axe\n1 wasteLAND");
    let found: Vec<_> = found.iter().map(describe).collect();
    let expected = [
        "Lava Axe sugerida (Lava Axe)",
        "Wasteland sugerida (Wasteland)",
    ];
    assert_eq!(found, expected);
    assert_eq!(world.times(), Vec::<Duration>::new());
}

/// Uma impressão de outra carta com o nome desta.
fn homonym(name: &str, edition: &str) -> Printing {
    Printing {
        oracle_id: format!("oracle-{name}-{edition}"),
        ..printing(name, edition, None)
    }
}

/// Entre cartas de mesmo nome, a de teste de jogo perde para a comum.
#[test]
fn homonyms_with_an_index() {
    let (world, device, search) = scene();
    let all = [
        homonym("Red Herring", "cmb"),
        homonym("Red Herring", "mkm"),
        homonym("Start // Fire", "cmb"),
        homonym("Fire // Ice", "dmr"),
        homonym("Sly Spy", "ust"),
        homonym("Sly Spy", "ulst"),
        homonym("Banding", "unk"),
        homonym("Banding", "cmb"),
        homonym("Slivdrazi", "cmb"),
    ];
    device.listed.borrow_mut().extend(all.clone());
    let list = "1 Red Herring\n1 Fire\n1 Sly Spy\n1 Banding\n1 Slivdrazi\n1 Red Herring (CMB) 1\n\
                1 Red Herring (MKM) 1";
    let expected = [
        "Red Herring sugerida (Red Herring)",
        "Fire // Ice sugerida (Fire // Ice)",
        "2 cartas",
        "2 cartas",
        "Slivdrazi sugerida (Slivdrazi)",
        "Red Herring pedida cmb 1",
        "Red Herring pedida mkm 1",
    ];
    // O mesmo se o aparelho já viu as duas: ele não sabe qual é de teste, e o índice sabe.
    for has_seen in [false, true] {
        if has_seen {
            device.seen.borrow_mut().extend(all.clone());
        }
        let found = resolve(&world, &search, list);
        let set = match &found[0].resolution {
            Resolution::Found(card) => &card.printing.as_ref().unwrap().printing().set_code,
            other => panic!("{other:?}"),
        };
        assert_eq!(set, "mkm");
        assert_eq!(found.iter().map(describe).collect::<Vec<_>>(), expected);
    }
    // Sem índice, as que o aparelho viu são a resposta, e o usuário separa.
    device.listed.borrow_mut().clear();
    let found = resolve(&world, &search, "1 Red Herring");
    assert_eq!(describe(&found[0]), "2 cartas");
    assert_eq!(world.times(), Vec::<Duration>::new());
}

/// O pedido de lista do Scryfall às vezes traz a carta de teste, como em "No Way Out". A
/// pergunta seguinte traz a comum.
#[test]
fn homonyms_from_the_web() {
    let raw = |name: &str, set: &str, promo: Value| {
        let mut card = raw(name, 1);
        card["set"] = set.into();
        card["oracle_id"] = format!("oracle-{name}-{set}").into();
        card["promo_types"] = promo;
        card
    };
    let (world, _, search) = scene();
    world.fail([
        page(
            &[
                raw("No Way Out", "ounk", json!(["playtest"])),
                raw("Slivdrazi", "cmb1", json!(["playtest"])),
                raw("Opt", "dmr", json!([])),
            ],
            false,
        ),
        page(
            &[
                raw("No Way Out", "mid", json!([])),
                raw("Slivdrazi", "cmb1", json!(["playtest"])),
            ],
            false,
        ),
    ]);
    let list = "1 No Way Out\n1 Slivdrazi\n1 Opt\n1 No Way Out (OUNK) 1";
    let found = resolve(&world, &search, list);
    let sets: Vec<_> = found
        .iter()
        .map(|line| ready(&line.resolution).printing.as_ref().unwrap())
        .map(|printing| printing.printing().set_code.clone())
        .collect();
    assert_eq!(sets, ["mid", "cmb1", "dmr", "ounk"]);
    let sent = world.0.sent.borrow();
    assert_eq!(sent.len(), 2);
    assert!(!sent[1].1.url.contains("Opt"), "{}", sent[1].1.url);

    // A comum não existe, e a segunda pergunta volta vazia.
    let (world, _, search) = scene();
    let first = page(&[raw("Slivdrazi", "cmb1", json!(["playtest"]))], false);
    world.fail([first, page(&[], false)]);
    let found = resolve(&world, &search, "1 Slivdrazi");
    assert_eq!(describe(&found[0]), "Slivdrazi sugerida (Slivdrazi)");
}

/// Sem índice, a segunda importação dá o mesmo que a primeira: a carta de teste que perdeu
/// não ficou guardada.
#[test]
fn a_playtest_card_that_lost_is_not_kept() {
    let raw = |set: &str, promo: Value| {
        let mut card = raw("No Way Out", 1);
        card["set"] = set.into();
        card["oracle_id"] = format!("oracle-{set}").into();
        card["promo_types"] = promo;
        card
    };
    let answers = || {
        [
            page(&[raw("ounk", json!(["playtest"]))], false),
            page(&[raw("mid", json!([]))], false),
        ]
    };
    let kept = |device: &Device| -> Vec<String> {
        let seen = device.seen.borrow();
        seen.iter()
            .map(|printing| printing.set_code.clone())
            .collect()
    };
    let (world, device, search) = scene();
    world.fail(answers());
    for _ in 0..2 {
        let found = resolve(&world, &search, "1 No Way Out");
        let card = ready(&found[0].resolution).printing.as_ref().unwrap();
        assert_eq!(card.printing().set_code, "mid");
        assert_eq!(kept(&device), ["mid"]);
    }
    assert_eq!(world.times().len(), 2);

    // Quem pede a edição dela fica com ela.
    let (world, device, search) = scene();
    world.fail(answers());
    resolve(&world, &search, "1 No Way Out (OUNK) 1");
    assert!(kept(&device).contains(&"ounk".to_owned()));

    // A pergunta pela comum falhou: não se sabe se a de teste é a resposta.
    let (world, device, search) = scene();
    world.fail([page(&[raw("ounk", json!(["playtest"]))], false)]);
    world.fail([Fault::Status(400, None)]);
    let found = resolve(&world, &search, "1 No Way Out");
    assert!(matches!(found[0].resolution, Resolution::Unreached(_)));
    assert_eq!(kept(&device), Vec::<String>::new());
}

/// O aparelho só viu uma carta do nome, e não sabe se ela é de teste.
#[test]
fn the_only_seen_card_may_be_a_playtest_one() {
    let (world, device, search) = scene();
    let all = [homonym("Red Herring", "cmb"), homonym("Red Herring", "mkm")];
    let set = |line: &ResolvedEntry| {
        let printing = ready(&line.resolution).printing.as_ref().unwrap();
        printing.printing().set_code.clone()
    };
    device.seen.borrow_mut().push(all[0].clone());
    // Sem índice, vale a vista.
    assert_eq!(set(&resolve(&world, &search, "1 Red Herring")[0]), "cmb");
    device.listed.borrow_mut().extend(all.clone());
    let list = "1 Red Herring\n1 Red Herring (CMB) 1\n1 Red Herring (MKM) 1";
    let sets: Vec<_> = resolve(&world, &search, list).iter().map(set).collect();
    assert_eq!(sets, ["mkm", "cmb", "mkm"]);
    // A comum que ele viu vale mais que a impressão do índice.
    let mine = Printing {
        oracle_id: all[1].oracle_id.clone(),
        ..printing("Red Herring", "minha", None)
    };
    device.seen.replace(vec![mine]);
    assert_eq!(set(&resolve(&world, &search, "1 Red Herring")[0]), "minha");
    // Só há a de teste.
    let only = homonym("Slivdrazi", "cmb");
    device.seen.borrow_mut().push(only.clone());
    device.listed.borrow_mut().push(only);
    assert_eq!(set(&resolve(&world, &search, "1 Slivdrazi")[0]), "cmb");
    assert_eq!(world.times(), Vec::<Duration>::new());
}

/// O aparelho só viu uma das cartas de mesmo nome, e a linha pede a edição de outra.
#[test]
fn asking_the_edition_of_another_variant() {
    let variant = |name: &str, set: &str, number: &str| Printing {
        set_code: set.to_owned(),
        collector_number: number.to_owned(),
        ..homonym(name, number)
    };
    let (world, device, search) = scene();
    let all = [
        variant("Sly Spy", "ust", "67a"),
        variant("Sly Spy", "ust", "67b"),
        variant("Scavenger Hunt", "unf", "188a"),
        variant("Scavenger Hunt", "unf", "188b"),
        variant("Everythingamajig", "ust", "147a"),
        // Desta, o índice tem outra edição.
        variant("Everythingamajig", "ulst", "61"),
    ];
    let seen = all.iter().step_by(2).cloned();
    device.seen.borrow_mut().extend(seen);
    device.listed.borrow_mut().extend(all);
    let list = "1 Sly Spy (UST) 67b\n1 Scavenger Hunt (UNF) 188b\n1 Sly Spy (UST) 67a\n1 Sly Spy";
    let found = resolve(&world, &search, list);
    assert_eq!(
        found.iter().map(describe).collect::<Vec<_>>(),
        [
            "Sly Spy pedida ust 67b",
            "Scavenger Hunt pedida unf 188b",
            "Sly Spy pedida ust 67a",
            // Sem edição pedida, vale a que ele já viu.
            "Sly Spy sugerida (Sly Spy)",
        ]
    );
    let card = ready(&found[3].resolution).printing.as_ref().unwrap();
    assert_eq!(card.printing().collector_number, "67a");
    assert_eq!(world.times(), Vec::<Duration>::new());

    let mut asked = raw("Everythingamajig", 1);
    asked["set"] = "ust".into();
    asked["collector_number"] = "147b".into();
    asked["oracle_id"] = "oracle-Everythingamajig-61".into();
    world.fail([page(&[asked], false)]);
    let found = resolve(&world, &search, "1 Everythingamajig (UST) 147b");
    assert_eq!(describe(&found[0]), "Everythingamajig pedida ust 147b");
    assert_eq!(world.times().len(), 1);
}

/// "(UST)" sem número não diz qual das cartas de mesmo nome é.
#[test]
fn a_set_with_more_than_one_card_of_the_name() {
    let variant = |name: &str, set: &str, number: &str| Printing {
        set_code: set.to_owned(),
        collector_number: number.to_owned(),
        ..homonym(name, number)
    };
    let (world, device, search) = scene();
    device.listed.borrow_mut().extend([
        variant("Sly Spy", "ust", "67a"),
        variant("Sly Spy", "ust", "67b"),
        variant("Everythingamajig", "ust", "147a"),
        variant("Everythingamajig", "ulst", "61"),
        variant("Everythingamajig", "ulst", "62"),
    ]);
    let numbers = |line: &ResolvedEntry| match &line.resolution {
        Resolution::Ambiguous(cards) => cards
            .iter()
            .map(|card| {
                format!(
                    "{} {}",
                    card.printing.set_code, card.printing.collector_number
                )
            })
            .collect::<Vec<_>>(),
        other => panic!("{other:?}"),
    };
    // O índice tem as duas na edição: não vai à rede.
    let found = resolve(&world, &search, "1 Sly Spy (UST)");
    assert_eq!(numbers(&found[0]), ["ust 67a", "ust 67b"]);
    // Também se o aparelho já viu uma delas.
    let seen = variant("Sly Spy", "ust", "67a");
    device.seen.borrow_mut().push(seen);
    let found = resolve(&world, &search, "1 Sly Spy (UST)\n1 Sly Spy (UST) 67b");
    assert_eq!(numbers(&found[0]), ["ust 67a", "ust 67b"]);
    assert_eq!(describe(&found[1]), "Sly Spy pedida ust 67b");
    assert_eq!(world.times(), Vec::<Duration>::new());

    // Das que ele tem em outra edição, pergunta quais saíram nesta.
    let raw_variant = |oracle: &str, number: &str| {
        let mut card = raw("Everythingamajig", 1);
        card["set"] = "ust".into();
        card["collector_number"] = number.into();
        card["oracle_id"] = format!("oracle-Everythingamajig-{oracle}").into();
        card
    };
    world.fail([page(&[raw_variant("61", "147b")], false)]);
    let list = "1 Everythingamajig (UST)";
    let found = resolve(&world, &search, list);
    assert_eq!(numbers(&found[0]), ["ust 147a", "ust 147b"]);
    assert_eq!(world.times().len(), 1);
    // Sem resposta, não escolhe calada.
    let (world, device, search) = scene();
    device.listed.borrow_mut().extend([
        variant("Everythingamajig", "ust", "147a"),
        variant("Everythingamajig", "ulst", "61"),
    ]);
    world.0.is_down.set(true);
    assert_eq!(described(&world, &search, list), ["Offline"]);
    // Nem se o aparelho já viu a que saiu nela.
    let seen = variant("Everythingamajig", "ust", "147a");
    device.seen.borrow_mut().push(seen);
    assert_eq!(described(&world, &search, list), ["Offline"]);
    world.0.is_down.set(false);
    // Só uma saiu na edição.
    world.fail([page(&[], false)]);
    assert_eq!(
        described(&world, &search, list),
        ["Everythingamajig pedida ust 147a"]
    );
}

/// A edição que nenhuma das cartas do nome tem.
#[test]
fn an_edition_no_variant_has() {
    let variant = |number: &str| Printing {
        set_code: "ust".to_owned(),
        collector_number: number.to_owned(),
        ..homonym("Sly Spy", number)
    };
    let (world, device, search) = scene();
    device
        .listed
        .borrow_mut()
        .extend([variant("67a"), variant("67b")]);
    let list = "1 Sly Spy (UST) 99";
    world.fail([page(&[], false)]);
    assert_eq!(described(&world, &search, list), ["2 cartas"]);
    // Com uma já vista, ela é a sugestão, e a tela avisa que a edição mudou.
    device.seen.borrow_mut().push(variant("67a"));
    world.fail([page(&[], false)]);
    assert_eq!(
        described(&world, &search, list),
        ["outra edição: Sly Spy sugerida (Sly Spy)"]
    );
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
    world.fail([Fault::Status(403, None)]);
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
    // As duas da rede, a que o aparelho já tinha e a terceira, guardada da vez anterior.
    assert_eq!(found.editions.len(), 4);
    assert_eq!(found.editions[2].card.printing.set_code, "velha");
    assert_eq!(found.error, Some(SearchError::Offline));
}

/// As edições vistas com rede continuam lá sem ela.
#[test]
fn editions_stay_in_the_device() {
    let (world, _, search) = scene();
    world.fail([page(&[raw("Ilha", 1), raw("Ilha", 2)], false)]);
    world.run(search.editions("oracle-Ilha".to_owned()));
    world.0.is_down.set(true);
    let found = world.run(search.editions("oracle-Ilha".to_owned()));
    assert_eq!(found.error, Some(SearchError::Offline));
    let ids: Vec<_> = found.editions.iter().map(|e| &e.card.printing.id).collect();
    assert_eq!(ids, ["Ilha-1", "Ilha-2"]);
}

/// Como cada linha da lista ficou.
fn described(world: &World, search: &Scryfall, list: &str) -> Vec<String> {
    let found = resolve(world, search, list);
    found.iter().map(describe).collect()
}

/// O Scryfall não conta os sinais: `!"-----"` traz todas as cartas em português.
#[test]
fn a_line_of_signs_is_not_a_question() {
    let (world, device, search) = scene();
    let list = "1 Raio\n1 -----\n1 Opt\n1 ***\n1 ---";
    assert_eq!(
        described(&world, &search, list),
        [
            "Raio sugerida (Lightning Bolt)",
            "não existe",
            "Opt sugerida (Opt)",
            "não existe",
            "não existe",
        ]
    );
    let sent = world.0.sent.borrow().clone();
    assert_eq!(sent.len(), 2);
    for (_, request) in &sent {
        let text = format!("{}{:?}", request.url, request.body);
        assert!(!text.contains("--") && !text.contains("***"), "{text}");
    }
    assert_eq!(device.seen.borrow().len(), 2);

    let found = typed(&world, &search, "-----");
    assert_eq!((names(&found), &found.error), (vec![], &None));
    assert_eq!(world.0.sent.borrow().len(), 2);
}

/// Um texto inteiro colado na busca, ou numa linha da lista.
#[test]
fn a_long_text_is_not_a_question() {
    let (world, _, search) = scene();
    let text = "opt ".repeat(76);
    let found = typed(&world, &search, &text);
    assert_eq!((names(&found), &found.error), (vec![], &None));
    let found = described(&world, &search, &format!("1 {text}"));
    assert_eq!(found, ["não existe"]);
    assert_eq!(world.0.sent.borrow().len(), 0);
}

/// Resposta que não coube numa página não prova que a carta não existe, e o que veio sem
/// ninguém pedir não fica no aparelho.
#[test]
fn an_answer_with_more_pages() {
    let (world, device, search) = scene();
    let other = [raw("Abandon Hope", 1), raw("Abbey Griffin", 2)];
    world.fail([
        page(&[], false),
        // Em português, os dois juntos e depois um de cada vez.
        page(&other, true),
        page(&[raw("Alfa", 3)], true),
        page(&other, true),
        // Em qualquer idioma, só o que falta.
        page(&other, true),
    ]);
    let found = resolve(&world, &search, "1 Alfa\n1 Beta");
    assert_eq!(describe(&found[0]), "Alfa sugerida (Alfa)");
    assert!(
        matches!(
            found[1].resolution,
            Resolution::Unreached(SearchError::Failed(_))
        ),
        "{:?}",
        found[1].resolution
    );
    assert_eq!(world.0.sent.borrow().len(), 5);
    let seen = device.seen.borrow();
    let seen: Vec<_> = seen.iter().map(|printing| &*printing.name).collect();
    assert_eq!(seen, ["Alfa"]);
}

/// Para um deck de papel, a edição sugerida é de papel.
#[test]
fn a_digital_edition_is_not_suggested() {
    let (world, device, search) = scene();
    let found = resolve(&world, &search, "1 Black Lotus");
    assert_eq!(describe(&found[0]), "Black Lotus sugerida (Black Lotus)");
    let card = ready(&found[0].resolution);
    let printing = card.printing.as_ref().unwrap().printing();
    assert_eq!(printing.set_code, "2ed");
    let seen = device.seen.borrow();
    assert!(seen.iter().all(|printing| printing.set_code != "vma"));
    drop(seen);

    // Pedida na lista, a digital também não entra, e a troca vem marcada.
    let found = resolve(&world, &search, "1 Black Lotus (VMA) 4");
    assert_eq!(
        describe(&found[0]),
        "outra edição: Black Lotus sugerida (Black Lotus)"
    );
    let card = ready(&found[0].resolution);
    let printing = card.printing.as_ref().unwrap().printing();
    assert_eq!(printing.set_code, "2ed");
    let seen = device.seen.borrow();
    assert!(seen.iter().all(|printing| printing.set_code != "vma"));
}

#[test]
fn a_card_without_paper_stays_pending() {
    let mut digital = raw("Só Digital", 1);
    digital["games"] = json!(["arena"]);
    let nothing = || page(&[], false);
    let (world, device, search) = scene();
    world.fail([
        page(&[digital.clone()], false),
        nothing(),
        nothing(),
        nothing(),
    ]);
    let found = resolve(&world, &search, "2 Só Digital");
    let Resolution::Found(card) = &found[0].resolution else {
        panic!("{:?}", found[0].resolution);
    };
    assert_eq!((&*card.name, card.quantity), ("Só Digital", 2));
    assert_eq!(card.printing, None);
    assert_eq!(*device.seen.borrow(), []);

    // Com a edição digital pedida, avisa que ela não serve.
    let (world, _, search) = scene();
    world.fail([
        page(&[digital.clone()], false),
        nothing(),
        nothing(),
        nothing(),
    ]);
    let found = resolve(&world, &search, "2 Só Digital (TST) 1");
    assert!(
        matches!(&found[0].resolution, Resolution::OtherEdition(card) if card.printing.is_none())
    );

    // Se a rede cai antes de saber, não se conclui nada.
    let (world, _, search) = scene();
    world.fail([
        page(&[digital], false),
        Fault::Drop,
        Fault::Drop,
        Fault::Drop,
    ]);
    let found = resolve(&world, &search, "2 Só Digital");
    let offline = Resolution::Unreached(SearchError::Offline);
    assert_eq!(found[0].resolution, offline);
}

/// O Scryfall devolve cada carta numa impressão só, e um nome escondia o outro.
#[test]
fn two_foreign_names_of_the_same_card() {
    let (world, _, search) = scene();
    let bolt = "Lightning Bolt sugerida (Lightning Bolt)";
    let found = described(&world, &search, "1 Fulmine\n1 Blitzschlag");
    assert_eq!(found, [bolt, bolt]);
}

/// "Goblin" não é a "_____ Goblin", nem "Soldier" a ficha "Goblin // Soldier".
#[test]
fn blanks_and_tokens_are_other_names() {
    let (world, device, search) = scene();
    let blank = printing("_____ Goblin", "unf", None);
    let mut token = printing("Goblin // Soldier", "tgk1", None);
    token.layout = "double_faced_token".to_owned();
    assert_eq!(
        described(&world, &search, "1 _____ Goblin\n1 Goblin\n1 Soldier"),
        [
            "_____ Goblin sugerida (_____ Goblin)",
            "não existe",
            "não existe"
        ]
    );
    // Nem quando o aparelho já as tem.
    world.0.is_down.set(true);
    device.seen.borrow_mut().extend([blank, token]);
    let found = described(&world, &search, "1 Goblin\n1 Soldier");
    assert_eq!(found, ["Offline", "Offline"]);
    assert_eq!(names(&typed(&world, &search, "soldier")), [""; 0]);
}

/// O cartão de tema, o marcador e a ficha que o Scryfall mostra como cartas.
#[test]
fn what_does_not_go_in_a_deck_is_not_an_answer() {
    for (name, layout, kind) in [
        ("Goblins", "front_card", "Card"),
        ("Experience", "normal", "Card"),
        ("Monster // Sorcerer", "flip", "Token Enchantment"),
    ] {
        let mut extra = raw(name, 1);
        extra["layout"] = layout.into();
        extra["type_line"] = kind.into();
        let all = page(&[extra], false);
        let (world, device, search) = scene();
        world.fail([all.clone(), page(&[], false), all]);
        let found = described(&world, &search, &format!("1 {name}"));
        assert_eq!(found, ["não existe"], "{name}");
        assert_eq!(*device.seen.borrow(), []);
    }
}

/// A recusa vale só para a linha que o Scryfall não aceita.
#[test]
fn a_refused_line_does_not_stop_the_others() {
    let (world, _, search) = scene();
    let refused = || Fault::Status(400, None);
    world.fail([
        refused(),
        refused(),
        refused(),
        page(&[raw("Beta", 1)], false),
        page(&[raw("Delta", 2), raw("Gama", 3)], false),
    ]);
    let found = resolve(&world, &search, "1 Alfa\n1 Beta\n1 Gama\n1 Delta");
    assert!(matches!(
        found[0].resolution,
        Resolution::Unreached(SearchError::Failed(_))
    ));
    let others: Vec<_> = found[1..].iter().map(describe).collect();
    assert_eq!(
        others,
        [
            "Beta sugerida (Beta)",
            "Gama sugerida (Gama)",
            "Delta sugerida (Delta)"
        ]
    );
    assert_eq!(world.0.sent.borrow().len(), 5);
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
