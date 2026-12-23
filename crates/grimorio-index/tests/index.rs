//! O arquivo do índice, montado de cartas inventadas.

#![allow(clippy::unwrap_used, reason = "teste")]

use std::path::PathBuf;
use std::{env, fs, process};

use grimorio_index::{FORMAT, Index};
use rusqlite::Connection;
use serde_json::{Value, json};

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = env::temp_dir().join(format!("grimorio-indice-{name}-{}", process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Uma impressão. `number` a separa das outras, e `card` diz de que carta ela é.
fn printing(card: u8, number: u8, change: Value) -> String {
    let mut all = json!({
        "id": format!("00000000-0000-0000-0000-0000000000{number:02x}"),
        "oracle_id": format!("00000000-0000-0000-0000-0000000001{card:02x}"),
        "name": "Opt", "lang": "en", "layout": "normal", "set": "abc",
        "collector_number": number.to_string(), "released_at": "2020-01-01",
        "games": ["paper"], "color_identity": ["U"], "colors": ["U"], "cmc": 1.0,
        "set_type": "expansion", "frame": "2015", "border_color": "black",
        "type_line": "Instant", "oracle_text": "Scry 1.", "mana_cost": "{U}", "image_uris": {},
    });
    if let (Value::Object(all), Value::Object(change)) = (&mut all, change) {
        all.extend(change);
    }
    all.to_string()
}

fn cards() -> Vec<String> {
    let ice = json!({"name": "Fire // Ice", "layout": "split", "card_faces": [
        {"name": "Fire", "mana_cost": "{1}{R}"}, {"name": "Ice", "mana_cost": "{1}{U}"}]});
    let mut fogo = ice.clone();
    fogo["lang"] = "pt".into();
    fogo["card_faces"][0]["printed_name"] = "Fogo".into();
    fogo["card_faces"][1]["printed_name"] = "Gelo".into();
    vec![
        printing(1, 1, json!({})),
        printing(1, 2, json!({"released_at": "2024-01-01"})),
        printing(
            1,
            3,
            json!({"released_at": "2026-01-01", "games": ["mtgo"]}),
        ),
        printing(1, 4, json!({"lang": "pt", "printed_name": "Optar"})),
        printing(1, 5, json!({"lang": "de", "printed_name": "Wahl"})),
        printing(1, 6, json!({"flavor_name": "Escolha de Golbez"})),
        printing(2, 7, ice),
        printing(2, 8, fogo),
        printing(3, 9, json!({"name": "Goblin", "layout": "token"})),
    ]
}

fn build(folder: &Folder, name: &str, lines: &[String]) -> PathBuf {
    let mut index = Index::new("2026-12-22T22:20:33+00:00");
    for line in lines {
        index.read_line(line).unwrap();
    }
    let path = folder.0.join(name);
    index.write(&path).unwrap();
    path
}

#[test]
fn every_name_leads_to_the_printing_that_shows_it() {
    let folder = Folder::new("nomes");
    let conn = Connection::open(build(&folder, "a.db", &cards())).unwrap();
    let mut select = conn
        .prepare(
            "SELECT n.name || ' ' || n.is_face || ' ' || p.collector_number || ' ' || c.name
             FROM names n JOIN printings p ON p.id = n.printing JOIN cards c ON c.id = p.card
             ORDER BY 1",
        )
        .unwrap();
    let found: Vec<String> = select
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    for expected in [
        "opt 0 2 Opt",
        "optar 0 4 Opt",
        "escolha de golbez 0 6 Opt",
        "fire // ice 0 7 Fire // Ice",
        "fogo // gelo 0 8 Fire // Ice",
        "gelo 1 8 Fire // Ice",
        "ice 1 7 Fire // Ice",
    ] {
        assert!(
            found.iter().any(|name| name == expected),
            "{expected}: {found:?}"
        );
    }
    let is_there = |name: &str| found.iter().any(|found| found.starts_with(name));
    assert!(!is_there("wahl") && !is_there("goblin"), "{found:?}");
    let version: u32 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, FORMAT);
}

/// Cartas de verdade, só com os campos lidos.
#[test]
fn real_cards_are_read() {
    let folder = Folder::new("reais");
    let lines: Vec<String> = include_str!("amostra.jsonl")
        .lines()
        .map(str::to_owned)
        .collect();
    let conn = Connection::open(build(&folder, "a.db", &lines)).unwrap();
    let find = |name: &str| -> Vec<String> {
        let mut select = conn
            .prepare(
                "SELECT p.set_code || ' ' || p.collector_number || ' ' || c.name FROM names n
                 JOIN printings p ON p.id = n.printing JOIN cards c ON c.id = p.card
                 WHERE n.name = ?1",
            )
            .unwrap();
        let rows = select.query_map([name], |row| row.get(0)).unwrap();
        rows.map(Result::unwrap).collect()
    };
    for (name, expected) in [
        ("opt", "tdc 158 Opt"),
        ("optar", "woc 101 Opt"),
        ("fogo // gelo", "apc 128 Fire // Ice"),
        ("gelo", "apc 128 Fire // Ice"),
        // A reversível só diz de que carta é nas faces.
        ("the transporter", "sld 2747 Conjurer's Closet"),
        ("conjurer's closet", "drc 126 Conjurer's Closet"),
        ("the recycler", "sld 919 Loxodon Warhammer"),
        ("loxodon warhammer", "onc 135 Loxodon Warhammer"),
        (
            "delver of secrets // insectile aberration",
            "inr 60 Delver of Secrets // Insectile Aberration",
        ),
    ] {
        assert_eq!(find(name), [expected], "{name}");
    }
    // Outro idioma, ficha, carta só digital, arte e emblema.
    for name in [
        "optionen",
        "goblin",
        "potential horizon",
        "porthos token",
        "giant",
    ] {
        assert!(find(name).is_empty(), "{name}");
    }
}

#[test]
fn the_same_cards_give_the_same_file() {
    let folder = Folder::new("iguais");
    let mut lines = cards();
    let one = build(&folder, "a.db", &lines);
    lines.reverse();
    // Como lista JSON, com vírgulas e colchetes.
    let mut list: Vec<String> = lines.iter().map(|line| format!("{line},")).collect();
    list.insert(0, "[".into());
    list.push("]".into());
    let other = build(&folder, "b.db", &list);
    assert_eq!(fs::read(one).unwrap(), fs::read(other).unwrap());
}

/// Uma regra por vez: a segunda impressão perde para a primeira, mesmo mais nova.
#[test]
fn the_common_edition_is_suggested() {
    let folder = Folder::new("edicao");
    let newer = "2024-01-01";
    let worse = [
        json!({"released_at": newer, "set_type": "box"}),
        json!({"released_at": newer, "set_type": "promo"}),
        json!({"released_at": newer, "promo": true}),
        json!({"released_at": newer, "set": "plst", "set_type": "masters"}),
        json!({"released_at": newer, "games": ["arena"]}),
        json!({"released_at": newer, "image_uris": null}),
        json!({"released_at": "2027-04-02"}),
        json!({"released_at": "2019-12-31"}),
        json!({"released_at": newer, "border_color": "borderless"}),
        json!({"released_at": newer, "full_art": true}),
        json!({"released_at": newer, "textless": true}),
        json!({"released_at": newer, "frame": "1997"}),
        json!({"released_at": newer, "frame_effects": ["extendedart"]}),
        json!({"released_at": newer, "promo_types": ["boosterfun"]}),
    ];
    for (at, change) in worse.into_iter().enumerate() {
        let lines = [printing(1, 9, json!({})), printing(1, 1, change.clone())];
        let conn = Connection::open(build(&folder, &format!("{at}.db"), &lines)).unwrap();
        let chosen: String = conn
            .query_row("SELECT collector_number FROM printings", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(chosen, "9", "{change}");
    }
    // Sem a comum, a especial de coleção regular, e só depois as de fora.
    let special = json!({"border_color": "borderless"});
    let outside = |date: &str| json!({"set_type": "box", "released_at": date});
    let first = [printing(1, 9, special), printing(1, 1, outside(newer))];
    let second = [
        printing(1, 9, outside(newer)),
        printing(1, 1, outside("2020-01-01")),
    ];
    for (at, lines) in [first, second].iter().enumerate() {
        let conn = Connection::open(build(&folder, &format!("so-{at}.db"), lines)).unwrap();
        let chosen: String = conn
            .query_row("SELECT collector_number FROM printings", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(chosen, "9", "sem a comum, caso {at}");
    }
}

#[test]
fn a_cut_line_is_an_error() {
    let line = printing(1, 1, json!({}));
    let cut = &line[..line.len() / 2];
    Index::new("2026-12-22").read_line(cut).unwrap_err();
}
