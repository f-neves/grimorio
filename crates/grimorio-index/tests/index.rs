//! O arquivo do índice, montado de cartas inventadas.

#![allow(clippy::unwrap_used, reason = "teste")]

use std::fmt::Write;
use std::path::PathBuf;
use std::{env, fs, process};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use grimorio_core::search::IndexFile;
use grimorio_index::{FORMAT, Index, IndexError, check};
use grimorio_store::{CardFolder, Store};
use rusqlite::Connection;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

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
        ("relampago", "avr 159 Thunderbolt"),
        ("lim-dul's vault", "c13 197 Lim-Dûl's Vault"),
        (
            "delver of secrets // insectile aberration",
            "inr 60 Delver of Secrets // Insectile Aberration",
        ),
    ] {
        assert_eq!(find(name), [expected], "{name}");
    }
    // Outro idioma, ficha, carta só digital, arte, emblema, cartão de tema e marcador.
    for name in [
        "goblins",
        "acorn stash",
        "monster // sorcerer",
        "sorcerer",
        "optionen",
        "goblin",
        "potential horizon",
        "porthos token",
        "giant",
    ] {
        assert!(find(name).is_empty(), "{name}");
    }
}

/// O arquivo que sai daqui é o que o aparelho sabe ler.
#[test]
fn the_device_reads_the_file() {
    let folder = Folder::new("aparelho");
    let lines: Vec<String> = include_str!("amostra.jsonl")
        .lines()
        .map(str::to_owned)
        .collect();
    let bytes = fs::read(build(&folder, "a.db", &lines)).unwrap();
    let mut sha256 = String::new();
    for byte in Sha256::digest(&bytes) {
        write!(sha256, "{byte:02x}").unwrap();
    }
    let store = Store::new(Connection::open_in_memory().unwrap()).unwrap();
    let mut store = store.with_cards(CardFolder::new(folder.0.join("cartas")));
    let opened_bytes = bytes.len().try_into().unwrap();
    store
        .begin_index(&IndexFile {
            sha256,
            opened_bytes,
        })
        .unwrap();
    store.append_index(&STANDARD.encode(&bytes)).unwrap();
    store.finish_index().unwrap();
    let found = store.index_containing("optar", 9).unwrap();
    assert_eq!(found.len(), 1);
    let card = &found[0];
    assert_eq!((&*card.name, &*card.lang), ("Opt", "pt"));
    assert_eq!(card.printed_name.as_deref(), Some("Optar"));
    assert_eq!((&*card.set_code, &*card.collector_number), ("woc", "101"));
    assert_eq!((card.id.len(), card.oracle_id.len()), (36, 36));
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

/// A carta comum também pode ter saído uma vez como teste de jogo, e continua comum.
#[test]
fn playtest_cards_are_marked() {
    let folder = Folder::new("teste-de-jogo");
    let playtest = json!({"set": "cmb2", "promo_types": ["playtest"]});
    let lines = [
        printing(1, 1, json!({})),
        printing(2, 2, playtest.clone()),
        printing(3, 3, playtest),
        printing(3, 4, json!({"name": "Counterspell"})),
        printing(4, 5, json!({"promo_types": ["boosterfun"]})),
    ];
    let conn = Connection::open(build(&folder, "a.db", &lines)).unwrap();
    let mut select = conn
        .prepare("SELECT hex(oracle_id) FROM cards WHERE id IN (SELECT card FROM playtest)")
        .unwrap();
    let marked = select.query_map([], |row| row.get(0)).unwrap();
    let marked: Vec<String> = marked.map(Result::unwrap).collect();
    assert_eq!(marked, ["00000000000000000000000000000102"]);
}

#[test]
fn accented_names_are_looked_up_at_the_end() {
    let folder = Folder::new("acentos");
    let lines: Vec<String> = include_str!("amostra.jsonl")
        .lines()
        .map(str::to_owned)
        .collect();
    check(&build(&folder, "a.db", &lines)).unwrap();
    let without = check(&build(&folder, "b.db", &cards()));
    assert!(
        matches!(without, Err(IndexError::Missing("relampago"))),
        "{without:?}"
    );
}

/// "æ" e "ae" são o mesmo nome, no índice e na busca.
#[test]
fn ligatures_are_written_as_the_search_asks() {
    let folder = Folder::new("ligaduras");
    let shown = |name: &str| json!({"name": "Aether Sting", "printed_name": name, "lang": "pt"});
    let lines = [
        printing(
            1,
            1,
            json!({"name": "Aether Sting", "flavor_name": "Æther Sting"}),
        ),
        printing(1, 2, shown("Ferroada do Æther")),
        printing(2, 3, shown("Tempestade do Æter")),
    ];
    let conn = Connection::open(build(&folder, "a.db", &lines)).unwrap();
    let mut select = conn.prepare("SELECT name FROM names ORDER BY 1").unwrap();
    let names = select.query_map([], |row| row.get(0)).unwrap();
    let names: Vec<String> = names.map(Result::unwrap).collect();
    for name in ["aether sting", "ferroada do aether", "tempestade do aeter"] {
        assert!(names.iter().any(|found| found == name), "{name}: {names:?}");
    }
    assert!(!names.iter().any(|name| name.contains('æ')), "{names:?}");
}

#[test]
fn a_cut_line_is_an_error() {
    let line = printing(1, 1, json!({}));
    let cut = &line[..line.len() / 2];
    Index::new("2026-12-22").read_line(cut).unwrap_err();
}
