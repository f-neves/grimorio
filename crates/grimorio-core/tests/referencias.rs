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
use grimorio_core::csv::{CardCondition, CardFinish, parse_collection_csv};
use grimorio_core::deck_import::{CardZone, parse_deck_list};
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
    by_text("isLand", &card_meta::is_land);
    by_text("isBasicByTypeLine", &card_meta::is_basic_by_type_line);
    by_text("isBasicLandName", &card_meta::is_basic_land_name);
    by_text("isSingletonFormat", &card_meta::is_singleton_format);
    by_text("usesColorIdentity", &card_meta::uses_color_identity);

    let group_name = |group: TypeGroup| match group {
        TypeGroup::Other => "Outros".to_owned(),
        known => format!("{known:?}"),
    };
    check("cardMeta", "typeGroup", |i| {
        json!(group_name(TypeGroup::of(i.as_str())))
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

fn sortable(card: &Value) -> SortableCard<'_> {
    SortableCard {
        name: card["name"].as_str().unwrap(),
        colors: card["colors"].as_str(),
        type_line: card["type_line"].as_str(),
        mana_value: card["mana_value"].as_f64(),
        quantity: card["quantity"].as_i64().unwrap(),
        set_code: card["set_code"].as_str(),
        added_at: card["added_at"].as_i64().unwrap(),
        price: card["price"].as_f64(),
    }
}

#[test]
fn card_sort() {
    check("cardSort", "colorRank", |i| {
        json!(color_rank(i["colors"].as_str(), i["type_line"].as_str()))
    });
    check("cardSort", "sortTitle", |i| {
        json!(SortMode::from_code(i.as_str().unwrap()).unwrap().title())
    });
    check("cardSort", "ordena", |i| {
        let mut cards: Vec<_> = i[1].as_array().unwrap().iter().enumerate().collect();
        let mode = SortMode::from_code(i[0].as_str().unwrap()).unwrap();
        sort_cards(&mut cards, mode, |(_, card)| sortable(card));
        json!(cards.iter().map(|(at, _)| at).collect::<Vec<_>>())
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

#[test]
fn collection_csv() {
    check("csv", "parseCollectionCsv", |i| {
        let parsed = parse_collection_csv(i.as_str().unwrap());
        let plain = parsed.rows.iter().map(|r| {
            json!({
                "name": r.name, "setCode": r.set_code, "collectorNumber": r.collector_number,
                "finish": r.finish.code(), "quantity": r.quantity, "condition": r.condition.code(),
                "scryfallId": r.scryfall_id, "proxy": r.proxy,
            })
        });
        plain.collect()
    });
    for case in cases("csv", "parseCollectionCsv") {
        let parsed = parse_collection_csv(case["entrada"].as_str().unwrap());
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
