//! Compara as regras com as referências gravadas do TypeScript por
//! `tools/referencias/gera.mjs`.

#![expect(
    clippy::unwrap_used,
    reason = "referência malformada tem de derrubar o teste"
)]

use std::fs;

use grimorio_core::card_meta::{
    self, Color, ColorMode, ColorSelection, TypeGroup, card_colors, color_matches,
};
use grimorio_core::card_sort::{SortMode, SortableCard, color_rank, sort_cards};
use grimorio_core::collation::compare_names;
use grimorio_core::csv::{
    CardCondition, CardFinish, CsvError, ParsedCollection, parse_collection_csv,
};
use grimorio_core::deck_import::{CardZone, has_quantity, parse_deck_list};
use grimorio_core::deck_stats::{DeckStats, deck_stats, mana_column};
use grimorio_core::decks::{DeckCard, DeckCardId, DeckId, Printing};
use grimorio_core::format_rules::{
    CopyLimit, CopyRules, copy_limit, format_profile, limit_from_name, limit_from_text,
};
use grimorio_core::text::normalize_name;
use serde_json::{Value, json};

/// Roda `actual` sobre cada caso da função e junta todas as diferenças.
/// Onde o site e o aplicativo divergem, vale a saída do site.
fn check(module: &str, function: &str, actual: impl Fn(&Value) -> Value) {
    let mut different = Vec::new();
    let cases = cases(module, function);
    for case in &cases {
        let input = &case["entrada"];
        let expected = expected(case);
        let got = actual(input);
        if got != *expected {
            different.push(format!(
                "{input}\n  esperado: {expected}\n  veio:     {got}"
            ));
        }
    }
    assert!(!cases.is_empty(), "{function} sem casos");
    assert!(
        different.is_empty(),
        "{function}:\n{}",
        different.join("\n")
    );
}

/// A saída nova, se o caso mudou de propósito, ou a do TypeScript.
fn expected(case: &Value) -> &Value {
    let before = case.get("saida").unwrap_or(&case["site"]);
    let Some(now) = case.get("esperado") else {
        return before;
    };
    assert_ne!(now, before, "marcado como mudança, mas igual ao TypeScript");
    now
}

/// Os avisos de um caso, vazio quando ele não marca nenhum.
fn warnings(case: &Value) -> Value {
    case.get("avisos").cloned().unwrap_or_else(|| json!([]))
}

fn cases(module: &str, function: &str) -> Vec<Value> {
    let path = format!(
        "{}/tests/referencias/{module}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let all: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    all[function].as_array().unwrap().clone()
}

fn limit(limit: CopyLimit) -> Value {
    match limit {
        CopyLimit::AtMost(n) => json!(n),
        CopyLimit::Unlimited => json!("sem limite"),
    }
}

fn colors(value: &Value) -> Vec<Color> {
    let letters = value.as_array().unwrap().iter();
    letters
        .filter_map(|l| Color::from_letter(l.as_str().unwrap().chars().next().unwrap()))
        .collect()
}

#[test]
fn text() {
    check("textNormalize", "normalizeName", |i| {
        json!(normalize_name(i.as_str().unwrap()))
    });
}

#[test]
fn card_meta() {
    let by_text = |function: &str, rule: &dyn Fn(Option<&str>) -> bool| {
        check("cardMeta", function, |i| json!(rule(i.as_str())));
    };
    let of_type = |i: &Value| Some(printing(&json!({"type_line": i}), 0.0));
    check("cardMeta", "isLand", |i| {
        json!(card_meta::is_land(of_type(i).as_ref()))
    });
    by_text("isBasicByTypeLine", &card_meta::is_basic_by_type_line);
    by_text("isBasicLandName", &card_meta::is_basic_land_name);
    by_text("isSingletonFormat", &card_meta::is_singleton_format);
    by_text("usesColorIdentity", &card_meta::uses_color_identity);

    let group_name = |group: TypeGroup| match group {
        TypeGroup::Other => "Outros".to_owned(),
        known => format!("{known:?}"),
    };
    check("cardMeta", "typeGroup", |i| {
        json!(group_name(TypeGroup::of(of_type(i).as_ref())))
    });
    check("cardMeta", "groupLabel", |i| {
        let mut all = TypeGroup::ALL.into_iter();
        json!(all.find(|g| i == &json!(group_name(*g))).unwrap().label())
    });
    check("cardMeta", "isSidewaysCard", |i| {
        json!(card_meta::is_sideways(i[0].as_str(), i[1].as_str()))
    });
    check("cardMeta", "cardColors", |i| {
        let found = card_colors(i[0].as_str(), i[1].as_str(), i[2].as_bool().unwrap());
        json!(found.into_iter().map(Color::letter).collect::<Vec<_>>())
    });
    check("cardMeta", "colorMatches", |i| {
        let selection = ColorSelection {
            colors: colors(&i[1]),
            colorless: i[1].as_array().unwrap().contains(&json!("C")),
        };
        let mode = match i[2].as_str().unwrap() {
            "subset" => ColorMode::Subset,
            "exact" => ColorMode::Exact,
            _ => ColorMode::Contains,
        };
        json!(color_matches(&colors(&i[0]), &selection, mode))
    });
}

#[test]
fn format_rules() {
    check("formatRules", "formatProfile", |i| {
        let profile = format_profile(i.as_str());
        json!({ "singleton": profile.singleton, "maxCopies": limit(profile.max_copies) })
    });
    check("formatRules", "anyNumberLimit", |i| {
        i.as_str()
            .and_then(limit_from_name)
            .map_or(Value::Null, limit)
    });
    check("formatRules", "copyLimit", |i| {
        let card = CopyRules {
            english_name: i[1].as_str(),
            oracle_text: None,
            is_basic: i[2].as_bool().unwrap(),
        };
        limit(copy_limit(i[0].as_str(), card))
    });
}

fn letters(value: &Value) -> Option<Vec<Color>> {
    let letters = value.as_str()?.chars();
    Some(letters.filter_map(Color::from_letter).collect())
}

/// A impressão com o nome, o tipo e o leiaute do caso.
fn printing(card: &Value, mana_value: f64) -> Printing {
    let text = |field: &str| card[field].as_str().unwrap_or_default().to_owned();
    Printing {
        id: String::new(),
        oracle_id: String::new(),
        set_code: String::new(),
        collector_number: String::new(),
        lang: String::new(),
        name: text("name"),
        printed_name: None,
        type_line: text("type_line"),
        oracle_text: String::new(),
        mana_cost: String::new(),
        mana_value,
        colors: Vec::new(),
        color_identity: Vec::new(),
        layout: text("layout"),
        has_back: false,
    }
}

/// Uma linha do deck com o tipo, o custo e a quantidade do caso.
fn deck_card(card: &Value) -> DeckCard {
    let mana_value = card["mana_value"].as_f64();
    DeckCard {
        id: DeckCardId(String::new()),
        deck_id: DeckId(String::new()),
        zone: CardZone::Main,
        name: card["name"].as_str().unwrap_or_default().to_owned(),
        quantity: u32::try_from(card["quantity"].as_u64().unwrap()).unwrap(),
        finish: CardFinish::Nonfoil,
        proxy: false,
        oracle_id: None,
        printing_id: None,
        printing: mana_value.map(|mana_value| printing(card, mana_value)),
        added_at: 0,
        tags: Vec::new(),
    }
}

fn deck_cards(list: &Value) -> Vec<DeckCard> {
    list.as_array().unwrap().iter().map(deck_card).collect()
}

#[test]
fn deck_numbers() {
    check("ManaCurve", "manaBucket", |i| {
        json!(mana_column(deck_card(i).printing.as_ref()))
    });
    // Cada coluna mostrada, com as cópias e o rótulo.
    check("ManaCurve", "default", |i| {
        let columns = deck_stats(&deck_cards(i)).curve.columns();
        let shown = columns.into_iter().map(|c| {
            let copies = if c.copies > 0 {
                c.copies.to_string()
            } else {
                String::new()
            };
            let plus = if c.is_last { "+" } else { "" };
            json!([copies, format!("{}{plus}", c.mana_value)])
        });
        shown.collect()
    });
    check("DeckStats", "default", |i| {
        let stats = deck_stats(&deck_cards(i));
        let average = stats.average_mana_value.filter(|value| *value > 0.0);
        let average = average.map_or("\u{2014}".to_owned(), |value| format!("{value:.2}"));
        json!([stats.lands.to_string(), average])
    });
}

/// Só o deck principal conta, e a pendente é dita à parte.
#[test]
fn deck_numbers_by_zone_and_type() {
    let card = |type_line: &str, mana_value, quantity| {
        deck_card(&json!({
            "name": "x", "type_line": type_line, "mana_value": mana_value, "quantity": quantity,
        }))
    };
    let mut side = card("Creature", Some(1.0), 9);
    side.zone = CardZone::Side;
    let mut commander = side.clone();
    commander.zone = CardZone::Commander;
    let deck = [
        card("Land Creature", Some(0.0), 1),
        card("Basic Land", Some(0.0), 20),
        card("Artifact Creature", Some(3.0), 4),
        card("Instant", Some(1.0), 4),
        card("Creature", Some(2.0), 2),
        card("", None, 3),
        side,
        commander,
    ];
    let stats = deck_stats(&deck);
    assert_eq!(stats.lands, 21);
    assert_eq!(stats.curve.copies[..4], [0, 4, 2, 4]);
    assert_eq!(stats.curve.left_out, 3);
    assert_eq!(stats.average_mana_value, Some(2.0));
    assert_eq!(
        stats.types,
        [
            (TypeGroup::Creature, 7),
            (TypeGroup::Instant, 4),
            (TypeGroup::Land, 20),
            (TypeGroup::Other, 3),
        ]
    );
    assert_eq!(deck_stats(&deck[5..]).curve.columns(), []);
    assert_eq!(deck_stats(&[]), DeckStats::default());
}

/// A carta de duas faces conta pela da frente, e a de duas metades pelas duas. O tipo, o leiaute
/// e o custo são os do Scryfall.
#[test]
fn two_faced_cards() {
    use TypeGroup::{Artifact, Battle, Creature, Enchantment, Instant, Land, Sorcery};
    let cases = [
        // Fable of the Mirror-Breaker, Westvale Abbey, Search for Azcanta, Bala Ged Recovery.
        (
            "transform",
            "Enchantment // Enchantment Creature",
            3,
            Enchantment,
            "curva",
        ),
        (
            "transform",
            "Land // Legendary Creature",
            0,
            Land,
            "terreno",
        ),
        (
            "transform",
            "Legendary Enchantment // Legendary Land",
            2,
            Enchantment,
            "verso",
        ),
        ("modal_dfc", "Sorcery // Land", 3, Sorcery, "verso"),
        // Riverglide Pathway, Dowsing Dagger, Invasion of Ikoria.
        ("modal_dfc", "Land // Land", 0, Land, "terreno"),
        ("transform", "Artifact // Land", 2, Artifact, "verso"),
        (
            "transform",
            "Battle // Legendary Creature",
            2,
            Battle,
            "curva",
        ),
        // Bonecrusher Giant, Akki Lavarunner.
        ("adventure", "Creature // Instant", 3, Creature, "curva"),
        (
            "flip",
            "Creature // Legendary Creature",
            4,
            Creature,
            "curva",
        ),
        // Fire // Ice, Consecrate // Consume e a mesma ao contrário, que não existe.
        ("split", "Instant // Instant", 4, Instant, "curva"),
        ("split", "Instant // Sorcery", 6, Instant, "curva"),
        ("split", "Sorcery // Instant", 6, Instant, "curva"),
    ];
    for (layout, type_line, mana_value, group, place) in cases {
        let card = deck_card(&json!({
            "type_line": type_line, "layout": layout, "mana_value": mana_value, "quantity": 4,
        }));
        let stats = deck_stats(&[card]);
        assert_eq!(stats.types, [(group, 4)], "{type_line}");
        let count = |is_it: bool| if is_it { 4 } else { 0 };
        let curve: u64 = stats.curve.copies.iter().sum();
        assert_eq!(stats.lands, count(place == "terreno"), "{type_line}");
        assert_eq!(stats.back_lands, count(place == "verso"), "{type_line}");
        assert_eq!(curve, count(place != "terreno"), "{type_line}");
    }
}

fn sortable<'a>(card: &'a Value, colors: Option<&'a [Color]>) -> SortableCard<'a> {
    SortableCard {
        name: card["name"].as_str().unwrap(),
        colors,
        is_land: card_meta::is_land(Some(&printing(card, 0.0))),
        mana_value: card["mana_value"].as_f64(),
        quantity: card["quantity"].as_i64().unwrap(),
        set_code: card["set_code"].as_str(),
        added_at: card["added_at"].as_i64().unwrap(),
    }
}

#[test]
fn card_sort() {
    check("cardSort", "colorRank", |i| {
        let colors = letters(&i["colors"]);
        let is_land = card_meta::is_land(Some(&printing(i, 0.0)));
        json!(color_rank(colors.as_deref(), is_land))
    });
    check("cardSort", "sortTitle", |i| {
        json!(SortMode::from_code(i.as_str().unwrap()).map(SortMode::title))
    });
    check("cardSort", "ordena", |i| {
        let cards = i[1].as_array().unwrap().iter();
        let mut cards: Vec<_> = cards
            .enumerate()
            .map(|(at, card)| (at, card, letters(&card["colors"])))
            .collect();
        let Some(mode) = SortMode::from_code(i[0].as_str().unwrap()) else {
            return Value::Null;
        };
        sort_cards(&mut cards, mode, |(_, card, colors)| {
            sortable(card, colors.as_deref())
        });
        json!(cards.iter().map(|(at, ..)| at).collect::<Vec<_>>())
    });
}

#[test]
fn alphabetical_order() {
    for case in cases("cardSort", "ordemAlfabetica") {
        let groups: Vec<Vec<&str>> = case["saida"]
            .as_array()
            .unwrap()
            .iter()
            .map(|g| {
                g.as_array()
                    .unwrap()
                    .iter()
                    .map(|n| n.as_str().unwrap())
                    .collect()
            })
            .collect();
        let mut wrong = Vec::new();
        for (at, group) in groups.iter().enumerate() {
            wrong.extend(
                group
                    .iter()
                    .filter(|n| compare_names(group[0], n).is_ne())
                    .map(|n| format!("{:?} != {n:?}", group[0])),
            );
            if let Some(next) = groups.get(at + 1)
                && compare_names(group[0], next[0]).is_ge()
            {
                wrong.push(format!("{:?} >= {:?}", group[0], next[0]));
            }
        }
        assert!(
            wrong.is_empty(),
            "{} fora de ordem:\n{}",
            wrong.len(),
            wrong.join("\n")
        );
    }
}

/// Cartas, edição, número e avisos de cada lista.
#[test]
fn deck_list() {
    for case in cases("deckImport", "parseDeckList") {
        let text = case["entrada"][0].as_str().unwrap();
        let list = parse_deck_list(text);

        let cards = list.entries.iter().map(|e| {
            let card = json!({ "quantity": e.quantity, "name": e.name, "zone": e.zone.code() });
            (card, e.raw.clone())
        });
        let (cards, raws): (Vec<_>, Vec<_>) = cards.unzip();
        let mut wanted = expected(&case).as_array().unwrap().clone();
        // A saída escrita à mão não repete a linha original.
        for (at, card) in wanted.iter_mut().enumerate() {
            if let Some(raw) = card.as_object_mut().unwrap().remove("raw") {
                assert_eq!(raws.get(at).map(String::as_str), raw.as_str(), "{text:?}");
            }
        }
        assert_eq!(cards, wanted, "{text:?}");
        assert!(raws.iter().all(|raw| text.contains(raw)), "{text:?}");

        let editions = list.entries.iter().map(|e| match &e.set_code {
            Some(set) => json!([set, e.collector_number]),
            None => Value::Null,
        });
        let editions: Vec<Value> = editions.collect();
        let wanted = match case.get("edicoes") {
            Some(list) => list.as_array().unwrap().clone(),
            None => vec![Value::Null; editions.len()],
        };
        assert_eq!(editions, wanted, "{text:?}");

        let finishes = list.entries.iter().map(|e| e.finish.code());
        let finishes: Vec<_> = finishes.collect();
        let wanted = match case.get("acabamentos") {
            Some(list) => list.as_array().unwrap().clone(),
            None => vec![json!("nonfoil"); finishes.len()],
        };
        assert_eq!(finishes, wanted, "{text:?}");

        let found = list.warnings.iter().map(|w| {
            assert_eq!(
                text.split('\n').nth(w.line - 1).unwrap().trim(),
                w.raw.trim()
            );
            json!([w.line, format!("{:?}", w.kind)])
        });
        assert_eq!(found.collect::<Value>(), warnings(&case), "{text:?}");
    }
}

/// O TypeScript lia como vazio o arquivo sem coluna de nome.
fn read_csv(text: &Value) -> ParsedCollection {
    match parse_collection_csv(text.as_str().unwrap()) {
        Err(CsvError::NoNames) => ParsedCollection::default(),
        parsed => parsed.unwrap(),
    }
}

/// Toda linha que não é vazia nem título de zona vira carta, aviso ou ignorada.
#[test]
fn no_line_of_a_deck_list_disappears() {
    let ignored = |text: &str| {
        let list = parse_deck_list(text);
        let lines = list.ignored.into_iter().map(|line| (line.line, line.raw));
        (list.entries.len(), lines.collect::<Vec<_>>())
    };
    let line = |number: usize, raw: &str| (number, raw.to_owned());
    assert_eq!(
        ignored("About\nName Prova\n1 Opt\n\nDeck\n1 Opt\nSideboard\n1 Negate"),
        (
            2,
            vec![line(1, "About"), line(2, "Name Prova"), line(3, "1 Opt")]
        )
    );
    assert_eq!(
        ignored("# minha lista\n// Creatures (1)\n1 Opt\n1 *F*"),
        (
            1,
            vec![
                line(1, "# minha lista"),
                line(2, "// Creatures (1)"),
                line(4, "1 *F*")
            ]
        )
    );
}

#[test]
fn a_blank_line_alone_does_not_say_the_zone() {
    for (text, is_loose) in [
        ("4 Opt\n\n2 Negate", true),
        ("\n4 Opt\n2 Negate\n\n", false),
        ("4 Opt\n\nSideboard\n2 Negate", false),
        ("4 Opt\n\nSB: 2 Negate", false),
        ("// Compra\n4 Opt\n\n// Resposta\n2 Negate", false),
        ("# Meu deck\n4 Opt\n\n2 Negate", true),
    ] {
        assert_eq!(parse_deck_list(text).has_loose_part, is_loose, "{text:?}");
    }
}

#[test]
fn a_list_without_a_title_after_about_says_so() {
    for (text, is_only_about) in [
        ("About\nName Prova\n\n4 Opt", true),
        ("About\nName Prova\n\nDeck\n4 Opt", false),
        ("4 Opt\nAbout\nName Prova", false),
        ("# só comentário", false),
    ] {
        assert_eq!(
            parse_deck_list(text).is_only_about,
            is_only_about,
            "{text:?}"
        );
    }
}

#[test]
fn the_quantity_may_come_after_the_sideboard_mark() {
    assert!(has_quantity("2 Opt") && has_quantity(" SB: 2x Opt"));
    assert!(!has_quantity("Opt") && !has_quantity("SB: Opt"));
}

#[test]
fn collection_csv() {
    check("csv", "parseCollectionCsv", |i| {
        let parsed = read_csv(i);
        let plain = parsed.rows.iter().map(|r| {
            // O antigo guardava o nome da coleção como se fosse a sigla.
            let set = r.set_code.as_ref().or(r.set_name.as_ref());
            json!({
                "name": r.name, "setCode": set, "collectorNumber": r.collector_number,
                "finish": r.finish.code(), "quantity": r.quantity, "condition": r.condition.code(),
                "scryfallId": r.scryfall_id, "proxy": r.proxy,
            })
        });
        plain.collect()
    });
    for case in cases("csv", "parseCollectionCsv") {
        let parsed = read_csv(&case["entrada"]);
        let out = parsed.skipped.iter().map(|s| json!(s.line));
        let expected = case.get("fora").cloned().unwrap_or_else(|| json!([]));
        assert_eq!(out.collect::<Value>(), expected, "{}", case["entrada"]);
        let found = parsed
            .unknown_conditions
            .iter()
            .map(|u| json!([u.row, u.text]));
        assert_eq!(
            found.collect::<Value>(),
            warnings(&case),
            "{}",
            case["entrada"]
        );
    }
}

#[test]
fn limit_from_rules_text() {
    let rule = |amount| format!("Flying\nA deck can have {amount} cards named Nazgûl.");
    assert_eq!(
        limit_from_text(&rule("any number of")),
        Some(CopyLimit::Unlimited)
    );
    assert_eq!(
        limit_from_text(&rule("up to seven")),
        Some(CopyLimit::AtMost(7))
    );
    assert_eq!(
        limit_from_text(&rule("up to 12")),
        Some(CopyLimit::AtMost(12))
    );
    assert_eq!(limit_from_text(&rule("up to umpteen")), None);
    assert_eq!(
        limit_from_text("Your deck can have any basic land cards."),
        None
    );

    let text = rule("up to nine");
    let new_card = CopyRules {
        english_name: Some("Carta Nova"),
        oracle_text: Some(&text),
        is_basic: false,
    };
    assert_eq!(
        copy_limit(Some("commander"), new_card),
        CopyLimit::AtMost(9)
    );
    // O texto manda: a lista só vale sem ele.
    let listed = CopyRules {
        english_name: Some("Rat Colony"),
        oracle_text: Some("Flying"),
        is_basic: false,
    };
    assert_eq!(copy_limit(Some("commander"), listed), CopyLimit::AtMost(1));
    let without_text = CopyRules {
        oracle_text: Some(""),
        ..listed
    };
    assert_eq!(
        copy_limit(Some("commander"), without_text),
        CopyLimit::Unlimited
    );
}

#[test]
fn codes_round_trip() {
    for code in ["main", "side", "maybe", "commander", "companion"] {
        assert_eq!(CardZone::from_code(code).unwrap().code(), code);
    }
    for code in ["nonfoil", "foil", "etched"] {
        assert_eq!(CardFinish::from_code(code).unwrap().code(), code);
    }
    for code in ["NM", "SP", "MP", "HP", "DMG"] {
        assert_eq!(CardCondition::from_code(code).unwrap().code(), code);
    }
    assert_eq!(CardZone::from_code("Main"), None);
    assert_eq!(CardFinish::from_code(""), None);
    assert_eq!(CardCondition::from_code("LP"), None);
}
