//! As edições de um CSV, com respostas inventadas do Scryfall.
#![cfg(not(target_arch = "wasm32"))]
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "num teste, o erro inesperado deve parar tudo"
)]

#[expect(dead_code, reason = "serve também às outras buscas")]
mod common;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use common::{Fault, World, poll, scene};
use grimorio_core::csv::{CsvFound, CsvRow, CsvSearch, csv_cards, parse_collection_csv};
use grimorio_core::decks::Printing;
use grimorio_core::search::{CardSearch, SearchError};
use grimorio_scryfall::Scryfall;
use serde_json::{Value, json};

const HEADER: &str = "Name,Set,Number,Language,Scryfall ID,Quantity";

fn rows(lines: &[&str]) -> Vec<CsvRow> {
    let text = format!("{HEADER}\n{}\n", lines.join("\n"));
    let rows = parse_collection_csv(&text).unwrap().rows;
    assert_eq!(rows.len(), lines.len());
    rows
}

fn id(last: usize) -> String {
    format!("0a1b2c3d-0000-4000-8000-{last:012}")
}

/// Uma carta como o Scryfall a manda. `last` é o fim do id.
fn raw(last: usize, name: &str, edition: &str) -> Value {
    let [set, number, lang] = edition.split(' ').collect::<Vec<_>>()[..] else {
        panic!("{edition}");
    };
    json!({
        "id": id(last), "oracle_id": format!("oracle-{name}"), "name": name, "lang": lang,
        "layout": "normal", "set": set, "collector_number": number,
    })
}

fn digital(last: usize, name: &str, edition: &str) -> Value {
    let mut card = raw(last, name, edition);
    card["games"] = json!(["arena"]);
    card
}

fn page(cards: &[Value]) -> Fault {
    Fault::Says(json!({ "data": cards }))
}

fn printing(last: usize, name: &str, edition: &str, printed: Option<&str>) -> Printing {
    let [set, number, lang] = edition.split(' ').collect::<Vec<_>>()[..] else {
        panic!("{edition}");
    };
    Printing {
        id: id(last),
        oracle_id: format!("oracle-{name}"),
        set_code: set.to_owned(),
        collector_number: number.to_owned(),
        lang: lang.to_owned(),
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

/// Como cada linha ficou, em texto curto.
fn resolve(world: &World, search: &Scryfall, lines: &[&str]) -> Vec<String> {
    let found = world.run(search.resolve_csv(rows(lines), Box::new(|_| ())));
    let describe = |found: &CsvFound| match found {
        CsvFound::Card(card) => {
            let p = &card.printing;
            format!("{} {} {}", p.set_code, p.collector_number, p.lang)
        }
        CsvFound::Unreached(SearchError::Offline) => "sem rede".to_owned(),
        CsvFound::Unreached(SearchError::Busy) => "espera".to_owned(),
        CsvFound::Versions(Some(card)) => {
            let p = &card.printing;
            format!("escolher: {} {} {}", p.set_code, p.collector_number, p.lang)
        }
        CsvFound::OtherName(Some(card)) => {
            let p = &card.printing;
            format!(
                "sem conferir: {} {} {}",
                p.set_code, p.collector_number, p.lang
            )
        }
        other => format!("{other:?}"),
    };
    found.iter().map(describe).collect()
}

/// O que cada pedido perguntou: a busca, ou a lista.
fn asked(world: &World) -> Vec<String> {
    let sent = world.0.sent.borrow();
    let text = |(_, request): &(_, grimorio_scryfall::Request)| match &request.body {
        Some(body) => {
            let body: Value = serde_json::from_str(body).unwrap();
            body["identifiers"].to_string()
        }
        None => request.url.clone(),
    };
    sent.iter().map(text).collect()
}

/// O que o arquivo não diz não se pergunta.
#[test]
fn what_needs_no_network() {
    let (world, _, search) = scene();
    let found = resolve(
        &world,
        &search,
        &[
            "Opt,,,,,1",
            "Opt,,,English,,1",
            "Opt,,60,,,1",
            "Opt,,,pt,,1",
            "Opt,dmr,60,klingon,,1",
            "Opt,não é,60,,,1",
            "Opt,dmr,\"6 0\",,,1",
        ],
    );
    let lost = ["Lost"; 5];
    assert_eq!(found[..2], ["NoEdition", "NoEdition"]);
    assert_eq!(found[2..], lost);
    assert_eq!(asked(&world), [""; 0]);
}

#[test]
fn the_language_is_part_of_the_edition() {
    let (world, _, search) = scene();
    world.fail([
        // A lista não diz idioma: a de inglês declarado que vem em outro não serve.
        page(&[raw(1, "Opt", "dmr 60 en"), raw(2, "Liliana", "war 97 ja")]),
        page(&[raw(3, "Karn", "dom 1 ja")]),
        page(&[raw(4, "Opt", "dmr 60 pt")]),
    ]);
    let found = resolve(
        &world,
        &search,
        &[
            "Opt,DMR,60,,,1",
            "Opt,DMR,60,Portuguese,,1",
            "Karn,dom,1,Japanese,,1",
            "Karn,dom,1,pt,,1",
            "Liliana,war,97,,,1",
            "Liliana,war,97,English,,1",
        ],
    );
    let expected = [
        "dmr 60 en",
        "dmr 60 pt",
        "dom 1 ja",
        "Lost",
        "war 97 ja",
        "Lost",
    ];
    assert_eq!(found, expected);
    let asked = asked(&world);
    assert_eq!(asked.len(), 3);
    assert!(asked[1].contains("lang%3Aja"), "{}", asked[1]);
    assert!(asked[2].contains("lang%3Apt"), "{}", asked[2]);
}

/// A coleção sem número só vale se a carta tem uma versão nela.
#[test]
fn a_set_without_a_number() {
    let (world, device, search) = scene();
    // O índice sabe o nome em inglês, que é o da pergunta, e que a carta é a em português.
    let listed = printing(9, "Ponder", "lrw 79 pt", Some("Ponderar"));
    device.listed.borrow_mut().push(listed);
    world.fail([
        page(&[
            raw(1, "Forest", "m11 246 en"),
            raw(2, "Forest", "m11 247 en"),
            raw(3, "Opt", "dmr 60 en"),
        ]),
        page(&[raw(4, "Ponder", "lrw 79 pt")]),
    ]);
    let found = resolve(
        &world,
        &search,
        &[
            "Forest,m11,,,,1",
            "Opt,dmr,,,,1",
            "Karn,dom,,,,1",
            "Ponderar,lrw,,,,1",
        ],
    );
    assert_eq!(found, ["Versions(None)", "dmr 60 en", "Lost", "lrw 79 pt"]);
    let asked = asked(&world);
    assert!(asked[1].contains("Ponder") && !asked[1].contains("Ponderar"));
}

/// O id que não serve não leva junto a coleção e o número.
#[test]
fn an_unknown_id_leaves_the_edition() {
    let (world, _, search) = scene();
    let line = |rest: &str, last| format!("{rest},,{},1", id(last));
    let lines = [
        line("Opt,dmr,60", 1),
        line("Karn,dom,1", 2),
        line("Negate,m11,68", 3),
        line("Digital,sta,1", 4),
        line("Perdida,zzz,1", 5),
    ];
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    world.fail([
        page(&[
            raw(1, "Opt", "dmr 60 pt"),
            digital(4, "Digital", "sta 1 en"),
        ]),
        page(&[raw(7, "Karn", "dom 1 en"), raw(8, "Negate", "m11 68 en")]),
    ]);
    let found = resolve(&world, &search, &lines);
    assert_eq!(found, ["dmr 60 pt", "dom 1 en", "m11 68 en", "Id", "Lost"]);
    assert_eq!(asked(&world).len(), 2);
}

/// O número de outra carta não é a carta que a linha diz.
#[test]
fn the_name_must_agree() {
    let (world, device, search) = scene();
    device
        .listed
        .borrow_mut()
        .push(printing(9, "Opt", "dmr 60 en", None));
    world.fail([
        page(&[raw(1, "Karn", "dmr 1 en")]),
        page(&[raw(2, "Negate", "dmr 60 en")]),
    ]);
    let with_id = format!("Opt,dmr,60,,{},1", id(1));
    let found = resolve(&world, &search, &[&with_id]);
    assert_eq!(found, ["escolher: dmr 1 en"]);
}

/// Sem o índice, como no aplicativo Android, o nome se compara com os que a impressão traz.
#[test]
fn without_the_index_the_name_is_still_compared() {
    let line = |rest: &str, last| format!("{rest},{},1", id(last));
    let bolt = || raw(1, "Lightning Bolt", "m11 149 en");
    let run = |cards: &[Value], line: &str| {
        let (world, _, search) = scene();
        world.fail([page(cards)]);
        let found = resolve(&world, &search, &[line]).remove(0);
        // Se só o nome é outro, não há mais o que perguntar.
        assert_eq!(asked(&world).len(), 1);
        found
    };
    for rest in ["Opt,,,en", "Opt,m11,149,", "Opt,m11,149,English"] {
        assert_eq!(
            run(&[bolt()], &line(rest, 1)),
            "escolher: m11 149 en",
            "{rest}"
        );
    }
    assert_eq!(
        run(&[bolt()], &line("LIGHTNING  BOLT,m11,,", 1)),
        "m11 149 en"
    );

    let mut japanese = raw(1, "Lightning Bolt", "m11 149 ja");
    japanese["printed_name"] = json!("稲妻");
    let japanese = [japanese];
    for (name, expected) in [
        ("稲妻", "m11 149 ja"),
        ("Lightning Bolt", "m11 149 ja"),
        ("Opt", "sem conferir: m11 149 ja"),
    ] {
        let line = line(&format!("{name},m11,149,ja"), 1);
        assert_eq!(run(&japanese, &line), expected, "{name}");
    }
    // Sem idioma dito, o nome tem de bater.
    let unsaid = line("Opt,m11,149,", 1);
    assert_eq!(run(&japanese, &unsaid), "escolher: m11 149 ja");
    let mut arena = digital(1, "Lightning Bolt", "m11 149 ja");
    let named = line("Opt,m11,149,ja", 1);
    assert_eq!(run(&[arena.clone()], &named), "OtherName(None)");
    arena["name"] = json!("Opt");
    assert_eq!(run(&[arena], &named), "Id");
}

/// A linha só com o nome e o id também se confere.
#[test]
fn a_name_and_an_id_are_compared() {
    let line = |name: &str, last| format!("{name},,,,{},1", id(last));
    let lines = [line("Opt", 1), line("Karn", 2), line("Shock", 3)];
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let cards = [
        raw(1, "Lightning Bolt", "m11 149 en"),
        raw(2, "Karn", "dom 1 en"),
    ];
    for has_index in [false, true] {
        let (world, device, search) = scene();
        if has_index {
            let opt = printing(9, "Opt", "dmr 60 en", None);
            device.listed.borrow_mut().push(opt);
        }
        world.fail([page(&cards)]);
        let expected = ["escolher: m11 149 en", "dom 1 en", "Lost"];
        assert_eq!(resolve(&world, &search, &lines), expected);
        assert_eq!(asked(&world).len(), 1);
        // A que o aparelho já tem não vai à rede.
        assert_eq!(resolve(&world, &search, &lines[1..2]), ["dom 1 en"]);
        assert_eq!(asked(&world).len(), 1);
    }
}

/// Num aparelho novo sem internet, a coleção inteira volta pelo CSV, com os ids dele.
#[test]
fn a_collection_comes_back_without_a_network() {
    let (world, _, search) = scene();
    world.0.is_down.set(true);
    let lines: Vec<String> = (0..200)
        .map(|n| format!("Carta {n},,,,{},1", id(n)))
        .collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let rows = rows(&lines);
    let found = world.run(search.resolve_csv(rows.clone(), Box::new(|_| ())));
    let all = csv_cards(&rows, &found, None);
    assert_eq!((all.cards.len(), all.left.len()), (0, 200));
    for (at, left) in all.left.iter().enumerate() {
        assert_eq!(left.error, Some(SearchError::Offline));
        assert_eq!(left.row.unchecked(None).printing_id, Some(id(at)));
    }
}

/// Os nomes que servem: o de antes de a carta ser rebatizada, o de sabor e o de uma face.
#[test]
fn a_card_has_many_names() {
    let mut renamed = raw(1, "Sophina, Spearsage Deserter", "sld 341 en");
    renamed["printed_name"] = json!("Chief Jim Hopper");
    let mut both = raw(1, "Karn", "sld 1 en");
    both["printed_name"] = json!("Impresso");
    both["flavor_name"] = json!("Sabor");
    let mut faces = raw(1, "Fire // Ice", "mh2 290 en");
    faces["card_faces"] = json!([
        { "name": "Fire", "printed_name": "Fogo" }, { "name": "Ice", "printed_name": "Gelo" },
    ]);
    let mut twice = raw(1, "Etali // Etali", "sld 1 en");
    twice["layout"] = json!("reversible_card");
    twice["card_faces"] = json!([{ "name": "Etali" }, { "name": "Etali" }]);
    for (card, names) in [
        (
            &renamed,
            &["Chief Jim Hopper", "Sophina, Spearsage Deserter"][..],
        ),
        (&both, &["Karn", "Impresso", "Sabor"]),
        (
            &faces,
            &[
                "Fire // Ice",
                "Fire/Ice",
                "Fire",
                "Ice",
                "Fogo",
                "Fogo // Gelo",
            ],
        ),
        (&twice, &["Etali", "Etali // Etali"]),
    ] {
        for name in names {
            let (world, _, search) = scene();
            world.fail([page(std::slice::from_ref(card))]);
            let line = format!("\"{name}\",,,en,{},1", id(1));
            let found = resolve(&world, &search, &[&line]);
            assert!(!found[0].contains("escolher"), "{name}: {}", found[0]);
            assert_eq!(asked(&world).len(), 1, "{name}");
        }
    }
    // O nome antigo com o id de outra impressão, que não o traz: a pessoa confere.
    let (world, _, search) = scene();
    let new = [raw(1, "Sophina, Spearsage Deserter", "slx 1 en")];
    world.fail([page(&new)]);
    let line = format!("Chief Jim Hopper,,,en,{},1", id(1));
    assert_eq!(resolve(&world, &search, &[&line]), ["escolher: slx 1 en"]);
}

/// Com o índice, o nome que ele não conhece não desmente o id, e o que é de outra carta, sim.
#[test]
fn the_index_says_whose_name_it_is() {
    let (world, device, search) = scene();
    let opt = printing(9, "Opt", "dmr 60 en", None);
    device.listed.borrow_mut().push(opt);
    let japanese = [raw(1, "Lightning Bolt", "m11 149 ja")];
    world.fail([page(&japanese)]);
    let line = |name: &str| format!("{name},m11,149,ja,{},1", id(1));
    let found = resolve(&world, &search, &[&line("Desconhecida"), &line("Opt")]);
    assert_eq!(found, ["m11 149 ja", "escolher: m11 149 ja"]);
}

/// O que o aparelho já viu não vai à rede, e o que chega fica nele.
#[test]
fn the_device_answers_first() {
    let (world, device, search) = scene();
    let seen = [
        printing(1, "Opt", "dmr 60 en", None),
        printing(2, "Opt", "dmr 60 pt", Some("Optar")),
        printing(3, "Negate", "plst DD1-33 en", None),
    ];
    device.seen.borrow_mut().extend(seen);
    let by_id = format!("Opt,dmr,60,,{},1", id(2));
    let lines = [
        "Opt,dmr,60,,,1",
        "Opt,dmr,60,pt,,1",
        &*by_id,
        "Negate,PLST,DD1-33,,,1",
    ];
    let expected = ["dmr 60 en", "dmr 60 pt", "dmr 60 pt", "plst DD1-33 en"];
    assert_eq!(resolve(&world, &search, &lines), expected);
    assert_eq!(asked(&world), [""; 0]);

    world.fail([page(&[raw(4, "Karn", "plst DD1-34 en")])]);
    for _ in 0..2 {
        let found = resolve(&world, &search, &["Karn,PLST,DD1-34,,,1"]);
        assert_eq!(found, ["plst DD1-34 en"]);
    }
    // O pedido leva o número como está no arquivo: ele distingue maiúsculas.
    assert_eq!(
        asked(&world),
        [r#"[{"collector_number":"DD1-34","set":"plst"}]"#]
    );
}

#[test]
fn a_network_that_falls_keeps_what_was_found() {
    let (world, device, search) = scene();
    // Linhas iguais são uma pergunta só.
    let lines: Vec<String> = (0..200)
        .map(|n| format!("Carta {0},tst,{0},,,1", n % 100))
        .collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    // As edições vão na ordem do número em texto.
    let mut numbers: Vec<String> = (0..100).map(|n| n.to_string()).collect();
    numbers.sort();
    let cards: Vec<Value> = numbers[..75]
        .iter()
        .map(|n| {
            raw(
                n.parse().unwrap(),
                &format!("Carta {n}"),
                &format!("tst {n} en"),
            )
        })
        .collect();
    world.fail([page(&cards), Fault::Drop, Fault::Drop, Fault::Drop]);
    let steps = Rc::new(RefCell::new(Vec::new()));
    let seen = steps.clone();
    let progress = Box::new(move |p: grimorio_core::search::Progress| {
        seen.borrow_mut().push((p.done, p.total));
    });
    let found = world.run(search.resolve_csv(rows(&lines), progress));
    let count = |wanted: fn(&CsvFound) -> bool| found.iter().filter(|f| wanted(f)).count();
    assert_eq!(count(|f| matches!(f, CsvFound::Card(_))), 150);
    assert_eq!(
        count(|f| matches!(f, CsvFound::Unreached(SearchError::Offline))),
        50
    );
    assert_eq!(*steps.borrow(), [(0, 200), (150, 200)]);
    assert_eq!(device.seen.borrow().len(), 75);
}

/// O pedido que o Scryfall recusa não leva junto as outras linhas.
#[test]
fn a_refused_line_does_not_stop_the_others() {
    let (world, _, search) = scene();
    world.fail([
        Fault::Status(400, None),
        page(&[raw(1, "Karn", "dom 1 en")]),
        Fault::Status(400, None),
    ]);
    let found = resolve(&world, &search, &["Karn,dom,1,,,1", "Opt,xx1,1,,,1"]);
    assert_eq!(found[0], "dom 1 en");
    assert!(found[1].starts_with("Unreached(Failed"), "{}", found[1]);
}

/// O que o arquivo escreve vale mais que o id. Não se achando, o usuário vê as duas edições.
#[test]
fn the_written_edition_wins_over_the_id() {
    let (world, device, search) = scene();
    let line = |rest: &str, last| format!("{rest},{},1", id(last));
    // Os ids são todos de impressões em inglês.
    let lines = [
        line("Opt,dmr,60,Portuguese", 1),
        line("Karn,,,pt", 2),
        line("Negate,m11,68,klingon", 3),
        line("Ponder,lrw,79,", 4),
        line("Shock,,,English", 5),
        line("Duress,m11,,", 6),
    ];
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    world.fail([
        page(&[
            raw(1, "Opt", "dmr 60 en"),
            raw(2, "Karn", "dom 1 en"),
            raw(3, "Negate", "m11 68 en"),
            raw(4, "Ponder", "m10 68 en"),
            raw(5, "Shock", "m21 159 en"),
            raw(6, "Duress", "m11 91 en"),
        ]),
        page(&[]),
        page(&[raw(7, "Opt", "dmr 60 pt")]),
    ]);
    let expected = [
        "dmr 60 pt",
        "escolher: dom 1 en",
        "escolher: m11 68 en",
        "escolher: m10 68 en",
        "m21 159 en",
        "m11 91 en",
    ];
    assert_eq!(resolve(&world, &search, &lines), expected);
    // O id em português é a mesma coleção e o mesmo número.
    let sent = asked(&world);
    assert!(
        sent[2].contains("dom") && sent[2].contains("lang%3Apt"),
        "{}",
        sent[2]
    );

    // Com a impressão do id no aparelho é igual, e a escrita por inteiro nem pergunta dele.
    let seen = printing(8, "Island", "m11 234 pt", Some("Ilha"));
    device.seen.borrow_mut().push(seen);
    let whole = line("Island,m11,234,pt", 9);
    assert_eq!(
        resolve(&world, &search, &[lines[0], &whole]),
        ["dmr 60 pt", "m11 234 pt"]
    );
    assert_eq!(asked(&world).len(), 3);
}

/// O nome da coleção no lugar da sigla não desmente o id. O número e o idioma, sim.
#[test]
fn the_name_of_the_set_does_not_deny_the_id() {
    let (world, device, search) = scene();
    let line = |rest: &str, last| format!("{rest},{},1", id(last));
    // "Mirage" parece sigla. As outras células dizem que a coluna é de nomes.
    let lines = [
        line("Opt,Dominaria Remastered,60,en", 1),
        line("Shock,Mirage,9,", 2),
        line("Negate,Magic 2011,69,", 3),
        line("Ponder,Dominaria Remastered,,", 4),
        "Karn,Mirage,1,en,,1".to_owned(),
        line("Duress,Mirage,1,", 6),
    ];
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let all = [
        raw(1, "Opt", "dmr 60 en"),
        raw(2, "Shock", "mir 9 pt"),
        raw(3, "Negate", "m11 68 en"),
        raw(4, "Ponder", "dmr 66 en"),
    ];
    world.fail([page(&all)]);
    let expected = [
        "dmr 60 en",
        "mir 9 pt",
        "escolher: m11 68 en",
        "dmr 66 en",
        "Lost",
        "Lost",
    ];
    assert_eq!(resolve(&world, &search, &lines), expected);
    assert_eq!(asked(&world).len(), 1);

    // Uma coluna toda com forma de sigla se confere com o nome que o Scryfall dá à coleção.
    device.seen.borrow_mut().clear();
    let mut mirage = raw(2, "Shock", "mir 9 en");
    mirage["set_name"] = json!("Mirage");
    for _ in 0..2 {
        world.fail([page(std::slice::from_ref(&mirage))]);
        let line = line("Shock,MIRAGE,9,", 2);
        assert_eq!(resolve(&world, &search, &[&line]), ["mir 9 en"]);
    }
    assert_eq!(asked(&world).len(), 3);
}

/// O que a linha não escreve vem do id: o idioma, sempre; a coleção, só com o número dela.
#[test]
fn what_is_not_written_comes_from_the_id() {
    let (world, device, search) = scene();
    let seen = printing(1, "Opt", "dmr 60 pt", Some("Optar"));
    device.seen.borrow_mut().push(seen);
    let line = |rest: &str| format!("{rest},{},1", id(1));
    let lines = [line("Opt,dmr,61,"), line("Opt,,61,"), line("Opt,,60,en")];
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    world.fail([
        page(&[raw(2, "Opt", "dmr 60 en")]),
        page(&[raw(3, "Opt", "dmr 61 pt")]),
    ]);
    let expected = ["dmr 61 pt", "escolher: dmr 60 pt", "dmr 60 en"];
    assert_eq!(resolve(&world, &search, &lines), expected);
    assert!(asked(&world)[1].contains("lang%3Apt"));
}

/// Uma falha de passagem não para a importação: três tentativas, com espera.
#[test]
fn a_passing_failure_is_tried_again() {
    let (world, _, search) = scene();
    world.fail([
        Fault::Status(503, None),
        Fault::Status(503, None),
        page(&[raw(1, "Karn", "dom 1 en")]),
    ]);
    assert_eq!(resolve(&world, &search, &["Karn,dom,1,,,1"]), ["dom 1 en"]);
    let times = world.times();
    assert!(times[1].saturating_sub(times[0]) >= Duration::from_secs(2));
    assert!(times[2].saturating_sub(times[1]) >= Duration::from_secs(4));
    world.fail([(); 3].map(|()| Fault::Status(503, None)));
    let found = resolve(&world, &search, &["Opt,dmr,60,,,1"]);
    assert!(found[0].starts_with("Unreached"), "{}", found[0]);
    assert_eq!(asked(&world).len(), 6);
}

/// Largar a resposta não manda mais nada, e o que já chegou fica no aparelho.
#[test]
fn leaving_in_the_middle_sends_nothing_more() {
    let (world, device, search) = scene();
    let lines: Vec<String> = (0..200).map(|n| format!("Carta {n},tst,{n},,,1")).collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    world.fail([page(&[raw(0, "Carta 0", "tst 0 en")]), page(&[])]);
    let mut found = search.resolve_csv(rows(&lines), Box::new(|_| ()));
    while world.times().len() < 2 {
        assert!(poll(&mut found).is_pending());
        world.tick();
    }
    drop(found);
    while world.tick() {}
    assert_eq!((world.times().len(), device.seen.borrow().len()), (2, 1));
}

/// O 429 passa se a espera é curta. Se é longa, a tela sabe logo.
#[test]
fn when_scryfall_asks_to_wait() {
    let (world, _, search) = scene();
    world.fail([
        Fault::Status(429, Some(3)),
        page(&[raw(1, "Karn", "dom 1 en")]),
    ]);
    assert_eq!(resolve(&world, &search, &["Karn,dom,1,,,1"]), ["dom 1 en"]);
    let times = world.times();
    assert!(times[1].saturating_sub(times[0]) >= Duration::from_secs(3));
    world.fail([Fault::Status(429, Some(60))]);
    assert_eq!(resolve(&world, &search, &["Opt,dmr,60,,,1"]), ["espera"]);
    assert_eq!(world.times().len(), 3);
}

/// A resposta que não cabe numa página se pergunta em partes.
#[test]
fn an_answer_with_more_pages_is_split() {
    let (world, _, search) = scene();
    let more = |cards: &[Value]| Fault::Says(json!({ "data": cards, "has_more": true }));
    // Os idiomas vão em ordem: o inglês primeiro.
    world.fail([
        // Sozinha e com mais páginas: não se sabe se é a única versão.
        more(&[raw(3, "Forest", "m11 246 en")]),
        more(&[raw(1, "Karn", "dom 1 pt")]),
        page(&[raw(2, "Opt", "dmr 60 pt")]),
        page(&[raw(1, "Karn", "dom 1 pt")]),
    ]);
    let lines = ["Karn,dom,1,pt,,1", "Opt,dmr,60,pt,,1", "Forest,m11,,en,,1"];
    let found = resolve(&world, &search, &lines);
    assert_eq!(found, ["dom 1 pt", "dmr 60 pt", "Versions(None)"]);
    assert_eq!(asked(&world).len(), 4);
}

/// Quem digita passa na frente da importação.
#[test]
fn typing_goes_ahead() {
    let (world, _, search) = scene();
    let lines: Vec<String> = (0..300).map(|n| format!("Carta {n},tst,{n},,,1")).collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    world.fail((0..6).map(|_| page(&[])));
    let mut import = search.resolve_csv(rows(&lines), Box::new(|_| ()));
    while world.times().is_empty() {
        assert!(poll(&mut import).is_pending());
        world.tick();
    }
    let mut typed = search.search("opt".to_owned());
    while poll(&mut typed).is_pending() {
        assert!(poll(&mut import).is_pending());
        world.tick();
    }
    let sent = asked(&world);
    assert!(sent[1].starts_with("http"), "{sent:?}");
    drop(typed);
    world.run(import);
}
