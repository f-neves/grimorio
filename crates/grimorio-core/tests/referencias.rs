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
use grimorio_core::csv::parse_collection_csv;
use grimorio_core::deck_import::parse_deck_list;
use grimorio_core::format_rules::{CopyLimit, any_number_limit, copy_limit, format_profile};
use grimorio_core::text::normalize_name;
use serde_json::{Value, json};

/// Roda `actual` sobre cada caso da função e junta todas as diferenças.
/// Onde o site e o aplicativo divergem, vale a saída do site.
fn check(module: &str, function: &str, actual: impl Fn(&Value) -> Value) {
    let mut different = Vec::new();
    let cases = cases(module, function);
    for case in &cases {
        let expected = case.get("saida").unwrap_or(&case["site"]);
        let input = &case["entrada"];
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
        any_number_limit(i.as_str()).map_or(Value::Null, limit)
    });
    check("formatRules", "copyLimit", |i| {
        limit(copy_limit(
            i[0].as_str(),
            i[1].as_str(),
            i[2].as_bool().unwrap(),
        ))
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

#[test]
fn deck_list() {
    check("deckImport", "parseDeckList", |i| {
        let entries = parse_deck_list(i[0].as_str().unwrap());
        let plain = entries.iter().map(|e| {
            json!({ "quantity": e.quantity, "name": e.name, "zone": e.zone.code(), "raw": e.raw })
        });
        plain.collect()
    });
}

/// Mudança pedida: o TypeScript lê a edição e o número só para tirar do nome.
#[test]
fn deck_list_keeps_edition() {
    let mut kept = 0;
    for case in cases("deckImport", "parseDeckList") {
        let entries = parse_deck_list(case["entrada"][0].as_str().unwrap());
        let found = entries.iter().map(|e| match &e.set_code {
            Some(set) => json!([set, e.collector_number]),
            None => Value::Null,
        });
        let found: Vec<Value> = found.collect();
        kept += found.iter().filter(|e| !e.is_null()).count();
        let expected = match case.get("edicoes") {
            Some(list) => list.as_array().unwrap().clone(),
            None => vec![Value::Null; found.len()],
        };
        assert_eq!(found, expected, "{}", case["entrada"][0]);
    }
    assert!(kept > 20, "só {kept} edições");
}

#[test]
fn collection_csv() {
    check("csv", "parseCollectionCsv", |i| {
        let rows = parse_collection_csv(i.as_str().unwrap());
        let plain = rows.iter().map(|r| {
            json!({
                "name": r.name, "setCode": r.set_code, "collectorNumber": r.collector_number,
                "finish": r.finish.code(), "quantity": r.quantity, "condition": r.condition.code(),
                "scryfallId": r.scryfall_id, "proxy": r.proxy,
            })
        });
        plain.collect()
    });
}
