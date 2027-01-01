//! O arquivo do índice, montado de cartas inventadas.

#![allow(clippy::unwrap_used, reason = "teste")]

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::{env, fs, process};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use flate2::Compression;
use flate2::write::GzEncoder;
use grimorio_core::csv::CardFinish;
use grimorio_core::scan::{
    CardNo, CardReading, FrameText, Limits, ModernFooter, Moment, Outcome, Print, PrintBorder,
    PrintFrame, PrintKind, PrintLook, ScanIndex, ScanMode, TextLine,
};
use grimorio_core::search::IndexFile;
use grimorio_core::storage::StoreError;
use grimorio_index::{FORMAT, Index, IndexError, PRINTS_FORMAT, check, old_sets};
use grimorio_store::{CardFolder, PrintFile, PrintFolder, Store};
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
    let store = Store::new(Connection::open_in_memory().unwrap()).unwrap();
    let mut store = store.with_cards(CardFolder::new(folder.0.join("cartas")));
    store.begin_index(&announced(&bytes)).unwrap();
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

/// Esika e Westvale Abbey, com as faces do Scryfall.
fn two_faced_cards() -> [String; 2] {
    let two_faces = |card, name: &str, layout: &str, faces: Value| {
        let mut line: Value = serde_json::from_str(&printing(
            card,
            card,
            json!({"name": name, "layout": layout}),
        ))
        .unwrap();
        let fields = line.as_object_mut().unwrap();
        for of_the_face in [
            "colors",
            "mana_cost",
            "type_line",
            "oracle_text",
            "image_uris",
        ] {
            fields.remove(of_the_face);
        }
        fields.insert("card_faces".into(), faces);
        line.to_string()
    };
    let face = |name: &str, cost: &str, colors: &[&str], kind: &str| {
        json!({"name": name, "mana_cost": cost, "colors": colors, "type_line": kind,
               "oracle_text": "", "image_uris": {}})
    };
    let all = ["B", "G", "R", "U", "W"];
    [
        two_faces(
            1,
            "Esika, God of the Tree // The Prismatic Bridge",
            "modal_dfc",
            json!([
                face(
                    "Esika, God of the Tree",
                    "{1}{G}{G}",
                    &["G"],
                    "Legendary Creature"
                ),
                face(
                    "The Prismatic Bridge",
                    "{W}{U}{B}{R}{G}",
                    &all,
                    "Legendary Enchantment"
                ),
            ]),
        ),
        two_faces(
            2,
            "Westvale Abbey // Ormendahl, Profane Prince",
            "transform",
            json!([
                face("Westvale Abbey", "", &[], "Land"),
                face(
                    "Ormendahl, Profane Prince",
                    "",
                    &["B"],
                    "Legendary Creature"
                ),
            ]),
        ),
    ]
}

/// O custo que a migração 0006 lê é o que o leitor das cartas grava.
#[test]
fn the_migration_reads_the_cost_as_it_is_written() {
    let folder = Folder::new("cores");
    let index = Connection::open(build(&folder, "a.db", &two_faced_cards())).unwrap();
    // As fichas, do jeito que o leitor as faz, num banco da versão 5 com as cores somadas.
    let store = Store::new(Connection::open_in_memory().unwrap()).unwrap();
    let conn = store.into_connection();
    let mut select = index
        .prepare(
            "SELECT hex(p.scryfall_id), hex(c.oracle_id), c.name, c.type_line, c.mana_cost,
                    c.colors, p.layout
             FROM printings p JOIN cards c ON c.id = p.card ORDER BY c.name",
        )
        .unwrap();
    let mut rows = select.query([]).unwrap();
    let mut right = Vec::new();
    while let Some(row) = rows.next().unwrap() {
        let field = |at: usize| row.get::<_, String>(at).unwrap();
        right.push(field(5));
        let sum = if field(2).starts_with("Esika") {
            "WUBRG"
        } else {
            "B"
        };
        conn.execute(
            "INSERT INTO printings VALUES
               (?1, ?2, 'tst', '1', 'en', ?3, NULL, ?4, '', ?5, 0, ?6, 'WUBRG', ?7, 1, 0)",
            [
                field(0),
                field(1),
                field(2),
                field(3),
                field(4),
                sum.to_owned(),
                field(6),
            ],
        )
        .unwrap();
    }
    assert_eq!(right, ["G", ""]);
    // De volta à versão 5, sem o que as seguintes criaram.
    conn.execute_batch("DROP TABLE scan_cards; DROP TABLE scan_batches; PRAGMA user_version = 5;")
        .unwrap();
    let conn = Store::new(conn).unwrap().into_connection();
    let mut select = conn
        .prepare("SELECT colors FROM printings ORDER BY name")
        .unwrap();
    let after = select.query_map([], |row| row.get::<_, String>(0)).unwrap();
    assert_eq!(after.map(Result::unwrap).collect::<Vec<_>>(), right);
}

fn build_prints(folder: &Folder, name: &str, lines: &[String]) -> PathBuf {
    let mut index = Index::new("2026-12-22T22:20:33+00:00").with_prints();
    for line in lines {
        index.read_line(line).unwrap();
    }
    let path = folder.0.join(name);
    index.write_prints(&path).unwrap();
    path
}

fn lines_with_shared_footers() -> Vec<String> {
    let set = |set: &str, number: &str, more: Value| {
        let mut all = json!({"set": set, "collector_number": number, "set_name": "Edição",
            "finishes": ["nonfoil"]});
        if let (Value::Object(all), Value::Object(more)) = (&mut all, more) {
            all.extend(more);
        }
        all
    };
    let promo = |code: &str, number: &str| set(code, number, json!({"set_type": "promo"}));
    vec![
        printing(
            1,
            1,
            set("neo", "10", json!({"finishes": ["nonfoil", "foil"]})),
        ),
        printing(
            1,
            2,
            set("neo", "10", json!({"lang": "pt", "printed_name": "Optar"})),
        ),
        printing(1, 3, set("neo", "10", json!({"lang": "ja"}))),
        printing(1, 4, promo("pneo", "10p")),
        printing(
            1,
            5,
            set("plst", "NEO-10", json!({"released_at": "2024-03-04"})),
        ),
        printing(1, 6, set("plst", "PNEO-10p", json!({}))),
        printing(1, 7, set("neo", "10★", json!({"lang": "ja"}))),
        // Reimpressão que não diz de qual é.
        printing(1, 12, set("ulst", "32", json!({}))),
        // Promo com o rodapé de outra edição, e uma que a outra não tem.
        printing(4, 13, set("bfz", "241", json!({"name": "Prairie Stream"}))),
        printing(4, 14, set("pss1", "241", json!({"name": "Prairie Stream"}))),
        printing(4, 15, set("pss1", "9", json!({"name": "Prairie Stream"}))),
        // A ficha com o nome e o número de uma carta, e outra em que só o nome é igual.
        printing(
            5,
            16,
            set(
                "tbfz",
                "241",
                json!({"name": "Prairie Stream", "layout": "token"}),
            ),
        ),
        printing(
            5,
            17,
            set("tneo", "11", json!({"name": "Opt", "layout": "token"})),
        ),
        // Promo sem edição mãe, e número que não é de rodapé.
        printing(1, 8, promo("pzzz", "3")),
        printing(2, 9, set("neo", "11", json!({"name": "Goblin King"}))),
        printing(3, 10, set("neo", "12", json!({"games": ["arena"]}))),
        printing(3, 11, set("neo", "13", json!({"layout": "token"}))),
    ]
}

/// O índice de impressões, lido pelo aparelho.
#[test]
fn the_camera_finds_every_print_with_the_same_footer() {
    let folder = Folder::new("impressoes");
    let lines = lines_with_shared_footers();
    let prints = build_prints(&folder, "impressoes.db", &lines);
    let index = PrintFile::open(&prints).unwrap();

    let label = |print: &Print| format!("{} {}", print.set, print.number);
    let at = |set: &str, number: &str| -> Vec<String> {
        let found = index.at(set, number).unwrap();
        found.iter().map(label).collect()
    };
    let twins = [
        "neo 10",
        "neo 10★",
        "plst NEO-10",
        "plst PNEO-10p",
        "pneo 10p",
    ];
    let with_unknown = [&twins[..], &["ulst 32"]].concat();
    assert_eq!(at("neo", "10"), with_unknown);
    assert_eq!(at("bfz", "241"), ["bfz 241", "pss1 241", "pss1 9"]);
    let marked = |set: &str, number: &str| -> Vec<bool> {
        let found = index.at(set, number).unwrap();
        found.iter().map(|print| print.has_token).collect()
    };
    assert_eq!(marked("bfz", "241"), [true, true, false]);
    assert!(!marked("neo", "10").contains(&true));
    assert_eq!(at("pzzz", "3"), ["pzzz 3", "ulst 32"]);
    assert_eq!(at("neo", "11"), ["neo 11"]);
    for (set, number) in [("neo", "12"), ("neo", "13"), ("plst", "10"), ("ulst", "32")] {
        assert!(at(set, number).is_empty(), "{set} {number}");
    }
    assert!(index.has_set("neo") && !index.has_set("xyz"));

    let card = *index.names().find("optar").exact.first().unwrap();
    let all = index.printings(card).unwrap();
    assert_eq!(all.len(), 7);
    let find = |label_: &str| all.iter().find(|print| label(print) == label_).unwrap();
    let print = find("neo 10");
    assert_eq!((&*print.name, &*print.set_name), ("Opt", "Edição"));
    assert_eq!(print.kind, PrintKind::Regular);
    assert_eq!(print.released_at, "2020-01-01");
    assert_eq!(print.finishes, [CardFinish::Nonfoil, CardFinish::Foil]);
    let langs = print.langs.iter();
    let langs: Vec<_> = langs
        .map(|lang| (&*lang.lang, lang.id.as_deref()))
        .collect();
    let id = |end: &str| format!("00000000-0000-0000-0000-0000000000{end}");
    let (en, pt) = (id("01"), id("02"));
    assert_eq!(
        langs,
        [("en", Some(&*en)), ("pt", Some(&*pt)), ("ja", None)]
    );
    assert_eq!(print.printed_total, Some(302));
    // O total é o do rodapé que a carta traz.
    assert_eq!(find("plst NEO-10").printed_total, Some(302));
    assert_eq!(find("pzzz 3").printed_total, None);
    assert_eq!(find("ulst 32").printed_total, None);
    assert_eq!(find("pneo 10p").kind, PrintKind::Promo);
    let list = find("plst PNEO-10p");
    assert_eq!(list.kind, PrintKind::Reprint);
    assert_eq!((&*list.printed_set, &*list.printed_number), ("neo", "10"));

    assert!(all.iter().all(|print| print.has_named_token));
}

/// Os pares de edição e número do Scryfall, como a leva os guarda.
#[test]
fn prints_come_by_their_pairs() {
    let folder = Folder::new("pares");
    let lines = lines_with_shared_footers();
    let prints = build_prints(&folder, "impressoes.db", &lines);
    let index = PrintFile::open(&prints).unwrap();
    let label = |print: &Print| format!("{} {}", print.set, print.number);
    // Pelo par do Scryfall: cada um no seu lugar, com o que falta e o que se repete.
    let pair = |set: &str, number: &str| (set.to_owned(), number.to_owned());
    let pairs = [
        pair("bfz", "241"),
        pair("neo", "999"),
        pair("plst", "NEO-10"),
        pair("xyz", "10"),
        pair("ulst", "32"),
        pair("neo", "10★"),
        pair("neo", "10"),
        pair("bfz", "241"),
    ];
    let found = index.prints(&pairs).unwrap();
    let found: Vec<_> = found.iter().map(|one| one.as_ref().map(label)).collect();
    let one = |label: &str| Some(label.to_owned());
    assert_eq!(
        found,
        [
            one("bfz 241"),
            None,
            one("plst NEO-10"),
            None,
            one("ulst 32"),
            one("neo 10★"),
            one("neo 10"),
            one("bfz 241"),
        ]
    );
    assert_eq!(index.prints(&[]), Ok(Vec::new()));
}

/// A carta do campeonato mundial traz o rodapé da original, e as antigas têm total.
#[test]
fn a_championship_card_repeats_the_footer_of_the_original() {
    let folder = Folder::new("campeonato");
    let old = |set: &str, number: &str, date: &str| json!({"set": set, "collector_number": number, "released_at": date, "finishes": ["nonfoil"]});
    let lines = [
        printing(1, 1, old("ody", "139", "2001-10-01")),
        printing(1, 2, old("wc02", "cr139sb", "2002-08-14")),
        // Saiu depois, com o mesmo número.
        printing(1, 3, old("10e", "139", "2007-07-13")),
        // A original não está no índice.
        printing(2, 4, old("wc97", "jk219", "1997-08-13")),
    ];
    let prints = build_prints(&folder, "impressoes.db", &lines);
    let index = PrintFile::open(&prints).unwrap();
    assert_eq!(index.updated_at(), "2026-12-22T22:20:33+00:00");
    let all = index.at("ody", "139").unwrap();
    let all: Vec<_> = all
        .iter()
        .map(|print| (&*print.set, print.kind, print.printed_total))
        .collect();
    let regular = PrintKind::Regular;
    assert_eq!(
        all,
        [("ody", regular, Some(350)), ("wc02", regular, Some(350))]
    );
    assert_eq!(index.at("10e", "139").unwrap().len(), 1);
    assert_eq!(index.at("wc97", "jk219").unwrap().len(), 1);
}

/// Em que impressões o rodapé moderno denuncia a proxy.
#[test]
fn only_some_prints_never_had_the_modern_footer() {
    let folder = Folder::new("rodape-moderno");
    let print = |id: u8, set: &str, number: &str, date: &str, frame: &str| {
        let change = json!({"set": set, "collector_number": number, "released_at": date,
            "frame": frame, "finishes": ["nonfoil"]});
        printing(id, id, change)
    };
    let lines = [
        print(1, "por", "195", "1997-05-01", "1997"),
        // Com cópia da The List, que não diz se traz o rodapé novo.
        print(2, "por", "8", "1997-05-01", "1997"),
        print(3, "plst", "POR-8", "2020-09-26", "1997"),
        // Uma carta nova com o código antigo põe a edição toda em dúvida.
        print(4, "ala", "10", "2008-10-03", "2003"),
        print(5, "ala", "250", "2022-04-29", "2003"),
        // Moldura nova dias antes do corte.
        print(6, "ps14", "1", "2014-06-30", "2015"),
        print(7, "neo", "10", "2022-02-18", "2015"),
        print(8, "eve", "3", "2008-07-25", "nunca vista"),
    ];
    let prints = build_prints(&folder, "impressoes.db", &lines);
    let index = PrintFile::open(&prints).unwrap();
    let modern = |set: &str, number: &str| {
        let pair = (set.to_owned(), number.to_owned());
        index.prints(&[pair]).unwrap()[0]
            .as_ref()
            .unwrap()
            .modern_footer
    };
    assert_eq!(modern("por", "195"), ModernFooter::Never);
    assert_eq!(modern("por", "8"), ModernFooter::Maybe);
    assert_eq!(modern("plst", "POR-8"), ModernFooter::Yes);
    assert_eq!(modern("ala", "10"), ModernFooter::Maybe);
    assert_eq!(modern("ala", "250"), ModernFooter::Yes);
    assert_eq!(modern("ps14", "1"), ModernFooter::Yes);
    assert_eq!(modern("neo", "10"), ModernFooter::Yes);
    assert_eq!(modern("eve", "3"), ModernFooter::Maybe);
    assert_eq!(old_sets(&prints).unwrap(), 1);
}

/// O arquivo de outro formato não abre. O de nomes, seja de que dia for, não faz falta.
#[test]
fn another_format_does_not_open() {
    let folder = Folder::new("formato");
    let prints = build_prints(&folder, "impressoes.db", &cards());
    PrintFile::open(&prints).unwrap();
    let conn = Connection::open(&prints).unwrap();
    for format in [PRINTS_FORMAT - 1, PRINTS_FORMAT + 1] {
        conn.pragma_update(None, "user_version", format).unwrap();
        let error = PrintFile::open(&prints).err();
        assert!(matches!(error, Some(StoreError::Failed(_))), "{format}");
    }
}

/// Cada nome por que a câmera acha a carta, sem o índice de nomes.
#[test]
fn the_prints_carry_their_names() {
    let folder = Folder::new("nomes-das-impressoes");
    let prints = build_prints(&folder, "impressoes.db", &cards());
    let index = PrintFile::open(&prints).unwrap();
    let shown = |name: &str| -> Vec<String> {
        let found = index.names().find(name).exact;
        let first = |card: &CardNo| index.printings(*card).unwrap()[0].name.clone();
        found.iter().map(first).collect()
    };
    for name in ["Opt", "Optar", "Escolha de Golbez"] {
        assert_eq!(shown(name), ["Opt"], "{name}");
    }
    for name in ["Fire // Ice", "Fire", "Ice", "Fogo // Gelo", "Fogo", "Gelo"] {
        assert_eq!(shown(name), ["Fire // Ice"], "{name}");
    }
    assert!(shown("Wahl").is_empty() && shown("Goblin").is_empty());
}

#[test]
fn each_language_has_its_finishes() {
    let folder = Folder::new("acabamentos");
    let of = |number: &str, lang: &str, finishes: &[&str]| json!({"set": "10e", "collector_number": number, "lang": lang, "finishes": finishes});
    let lines = [
        printing(1, 1, of("283", "en", &["nonfoil"])),
        printing(1, 2, of("283", "pt", &["nonfoil", "foil"])),
        printing(1, 3, of("283★", "en", &["foil"])),
    ];
    let index = PrintFile::open(&build_prints(&folder, "a.db", &lines)).unwrap();
    let card = *index.names().find("opt").exact.first().unwrap();
    let all = index.printings(card).unwrap();
    let common = all.iter().find(|print| print.number == "283").unwrap();
    let both = [CardFinish::Nonfoil, CardFinish::Foil];
    assert_eq!(common.finishes, both);
    let langs = common.langs.iter();
    let langs: Vec<_> = langs.map(|lang| (&*lang.lang, &*lang.finishes)).collect();
    assert_eq!(langs, [("en", &both[..1]), ("pt", &both[..])]);
    // A foil inglesa tem número próprio, e a portuguesa não.
    let foil = |lang: &str| {
        let found = common.in_finish(CardFinish::Foil, lang, &all);
        found.map(|print| &*print.number)
    };
    assert_eq!(foil("en"), Some("283★"));
    assert_eq!(foil("pt"), Some("283"));
    assert_eq!(foil("ja"), None);
}

#[test]
fn the_look_of_each_print() {
    let folder = Folder::new("aparencia");
    let lines = [
        printing(1, 1, json!({"frame": "1997", "border_color": "white"})),
        printing(
            1,
            2,
            json!({"border_color": "borderless", "full_art": true,
                "frame_effects": ["legendary", "showcase", "extendedart"],
                "promo_types": ["boosterfun", "prerelease"]}),
        ),
        printing(1, 3, json!({"frame": "2031", "border_color": "roxa"})),
    ];
    let mut index = Index::new("2026-12-22").with_prints();
    for line in &lines {
        index.read_line(line).unwrap();
    }
    // O que o programa não conhece não derruba a montagem, e ela avisa.
    let strange: Vec<_> = index.strange_looks().collect();
    assert_eq!(strange, [("borda \"roxa\"", 1), ("moldura \"2031\"", 1)]);
    let path = folder.0.join("a.db");
    index.write_prints(&path).unwrap();
    let index = PrintFile::open(&path).unwrap();
    let card = *index.names().find("opt").exact.first().unwrap();
    let all = index.printings(card).unwrap();
    let looks: Vec<_> = all.iter().map(|print| print.look.clone()).collect();
    assert_eq!(
        looks,
        [
            PrintLook {
                frame: PrintFrame::Y1997,
                border: PrintBorder::White,
                ..PrintLook::default()
            },
            PrintLook {
                frame: PrintFrame::Y2015,
                border: PrintBorder::Borderless,
                is_full_art: true,
                is_showcase: true,
                is_extended: true,
                promo: Some("prerelease".to_owned()),
            },
            PrintLook::default(),
        ]
    );
}

/// "Optar" só existe em algumas impressões da Opt.
#[test]
fn a_portuguese_name_is_only_of_the_portuguese_prints() {
    let folder = Folder::new("portugues");
    let lines: Vec<String> = include_str!("amostra.jsonl")
        .lines()
        .map(str::to_owned)
        .collect();
    let prints = build_prints(&folder, "impressoes.db", &lines);
    let index = PrintFile::open(&prints).unwrap();
    let limits = Limits {
        mode: ScanMode::Printing,
        set: None,
        finish: None,
        patience_ms: 0,
    };
    let entered = |name: &str, footer: [&str; 2]| {
        let line = |text: &str, top: f32| TextLine {
            text: text.to_owned(),
            area: [0.0, top, 0.5, top],
            confidence: None,
        };
        let mut reading = CardReading::default();
        for seq in 0..2 {
            let frame = FrameText {
                seq,
                at_ms: 0,
                name: vec![line(name, 0.0)],
                footers: vec![vec![line(footer[0], 0.9), line(footer[1], 0.95)]],
                only_denies: false,
            };
            reading.push(&frame, &index);
        }
        // Com o índice velho, só o rodapé decide.
        let now = Moment {
            ms: 0,
            today: "2027-12-01",
        };
        let decision = reading.decide(now, &index, &limits, &[]).unwrap();
        matches!(decision.outcome, Outcome::Enter(_))
    };
    let (english, portuguese) = (["U 0158", "TDC • EN"], ["C 0101", "WOC • PT"]);
    assert!(entered("Opt", english));
    // O rodapé em português pede o nome em português, se a carta tem um.
    assert!(!entered("Opt", portuguese));
    assert!(entered("Optar", portuguese));
    assert!(!entered("Optar", english));
}

#[test]
fn what_only_one_printing_has() {
    let folder = Folder::new("titulos");
    let lines = [
        printing(1, 1, json!({"set": "neo", "collector_number": "10"})),
        printing(
            1,
            2,
            json!({"set": "sld", "collector_number": "9", "flavor_name": "Escolha"}),
        ),
        printing(
            1,
            3,
            json!({"set": "sld", "collector_number": "9", "lang": "he"}),
        ),
        printing(
            2,
            4,
            json!({"name": "Fire", "set": "sld", "collector_number": "8",
            "lang": "qya"}),
        ),
    ];
    let prints = build_prints(&folder, "impressoes.db", &lines);
    let index = PrintFile::open(&prints).unwrap();
    let card = *index.names().find("escolha").exact.first().unwrap();
    let all = index.printings(card).unwrap();
    let titles: Vec<_> = all.iter().map(|print| print.titles.join(", ")).collect();
    assert_eq!(titles, ["", "Escolha"]);
    assert!(all.iter().all(|print| !print.has_named_token));
    let langs = all[1].langs.iter().map(|lang| &*lang.lang);
    assert_eq!(langs.collect::<Vec<_>>(), ["en", "he"]);

    // Idioma novo no Scryfall não some calado.
    let mut index = Index::new("2026-12-22").with_prints();
    let line = printing(1, 1, json!({"lang": "xx"}));
    index.read_line(&line).unwrap();
    let error = index.write_prints(&folder.0.join("xx.db"));
    assert!(matches!(error, Err(IndexError::Lang(lang)) if lang == "xx"));
}

/// O nome alternativo da portuguesa que também tem nome impresso, e o da segunda face da carta de duas
/// faces iguais.
#[test]
fn every_title_finds_its_card() {
    let folder = Folder::new("nomes-alternativos");
    let twice = json!({"name": "Opt // Opt", "layout": "reversible_card", "card_faces": [
        {"name": "Opt", "flavor_name": "Um Lado",
         "oracle_id": "00000000-0000-0000-0000-000000000101"},
        {"name": "Opt", "flavor_name": "Outro Lado",
         "oracle_id": "00000000-0000-0000-0000-000000000101"}]});
    let lines = [
        printing(1, 1, twice),
        printing(
            2,
            2,
            json!({"name": "Fire", "lang": "pt", "printed_name": "Fogo", "flavor_name": "Mothra"}),
        ),
    ];
    let path = build_prints(&folder, "a.db", &lines);
    let index = PrintFile::open(&path).unwrap();
    for (name, card) in [
        ("Um Lado", "Opt"),
        ("Outro Lado", "Opt"),
        ("Mothra", "Fire"),
        ("Fogo", "Fire"),
    ] {
        let found = index.names().find(name).exact;
        let shown = |card: &CardNo| index.printings(*card).unwrap()[0].name.clone();
        assert_eq!(
            found.iter().map(shown).collect::<Vec<_>>(),
            [card],
            "{name}"
        );
    }
    let conn = Connection::open(&path).unwrap();
    let select = "SELECT COUNT(*) FROM names WHERE name LIKE '%//%'";
    let joined: u32 = conn.query_row(select, [], |row| row.get(0)).unwrap();
    assert_eq!(joined, 0);
}

/// O nome de uma impressão antiga, igual noutro idioma.
#[test]
fn an_old_print_says_which_languages_share_its_name() {
    let folder = Folder::new("nomes-iguais");
    let of = |id: u8, number: &str, lang: &str, name: &str, date: &str| {
        let mut change = json!({"collector_number": number, "lang": lang, "released_at": date});
        if lang != "en" {
            change["printed_name"] = name.into();
        }
        printing(1, id, change)
    };
    let (old, new) = ("2010-01-01", "2014-07-18");
    let lines = [
        of(1, "1", "en", "", old),
        of(2, "1", "pt", "Opt", old),
        of(3, "1", "de", "Opt", old),
        of(4, "2", "en", "", old),
        of(5, "2", "pt", "Optar", old),
        of(6, "2", "es", "Optar", old),
        of(7, "2", "it", "Scelta", old),
        // Esta traz o idioma no rodapé.
        of(8, "3", "en", "", new),
        of(9, "3", "pt", "Opt", new),
    ];
    let path = build_prints(&folder, "a.db", &lines);
    let conn = Connection::open(&path).unwrap();
    let rows = |sql: &str| -> Vec<(String, i64, i64)> {
        let mut select = conn.prepare(sql).unwrap();
        let rows = select.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)));
        rows.unwrap().map(Result::unwrap).collect()
    };
    let found = rows("SELECT number, is_pt, langs FROM name_langs ORDER BY number, is_pt");
    // Português é o bit 1, espanhol o 2 e alemão o 4.
    assert_eq!(
        found,
        [("1".to_owned(), 0, 0b1_0010), ("2".to_owned(), 1, 0b100)]
    );
    let format: u32 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(format, PRINTS_FORMAT);

    let shared = || -> Vec<bool> {
        let index = PrintFile::open(&path).unwrap();
        let card = *index.names().find("opt").exact.first().unwrap();
        let all = index.printings(card).unwrap();
        all.iter().map(|print| print.has_english_pt).collect()
    };
    assert_eq!(shared(), [true, false, false]);
    // O arquivo publicado antes da tabela abre, e fica como era.
    conn.execute_batch("DROP TABLE name_langs").unwrap();
    assert_eq!(shared(), [false; 3]);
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
    let one = build_prints(&folder, "c.db", &lines);
    let other = build_prints(&folder, "d.db", &list);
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

/// A lista cortada entre duas cartas tem todas as linhas boas.
#[test]
fn a_list_has_to_close() {
    let card = printing(1, 1, json!({}));
    let read = |lines: &[&str]| -> Result<(), IndexError> {
        let mut index = Index::new("2026-12-22");
        for line in lines {
            index.read_line(line)?;
        }
        index.finish()
    };
    for whole in [&[&*card][..], &["[", &card, "]"], &["[", &card, "]", ""]] {
        read(whole).unwrap();
    }
    for cut in [&["[", &*card][..], &["[", &card, "]", &card], &[&card, "]"]] {
        assert!(matches!(read(cut), Err(IndexError::Cut)), "{cut:?}");
    }
}

/// O arquivo das impressões só se grava se elas foram juntadas.
#[test]
fn prints_are_kept_only_when_asked() {
    let folder = Folder::new("so-nomes");
    let mut index = Index::new("2026-12-22");
    index.read_line(&printing(1, 1, json!({}))).unwrap();
    assert_eq!(index.prints(), [0; 3]);
    let error = index.write_prints(&folder.0.join("a.db"));
    assert!(matches!(error, Err(IndexError::NoPrints)));
}

/// "Monster // Sorcerer" tem três nomes, e é uma ficha só.
#[test]
fn a_token_with_two_faces_counts_once() {
    let mut index = Index::new("2026-12-22").with_prints();
    for line in include_str!("amostra.jsonl").lines() {
        index.read_line(line).unwrap();
    }
    assert_eq!(index.prints()[2], 3);
}

/// O índice com estes dados, aberto e como se publica.
fn prints_of(folder: &Folder, updated_at: &str) -> (IndexFile, Vec<u8>) {
    let mut index = Index::new(updated_at).with_prints();
    for line in lines_with_shared_footers() {
        index.read_line(&line).unwrap();
    }
    let path = folder.0.join("montado.db");
    index.write_prints(&path).unwrap();
    let bytes = fs::read(&path).unwrap();
    fs::remove_file(path).unwrap();
    let file = announced(&bytes);
    let mut zip = GzEncoder::new(Vec::new(), Compression::fast());
    zip.write_all(&bytes).unwrap();
    (file, zip.finish().unwrap())
}

fn announced(bytes: &[u8]) -> IndexFile {
    let mut sha256 = String::new();
    for byte in Sha256::digest(bytes) {
        write!(sha256, "{byte:02x}").unwrap();
    }
    IndexFile {
        sha256,
        opened_bytes: bytes.len().try_into().unwrap(),
    }
}

fn send_prints(store: &mut Store, file: &IndexFile, body: &[u8]) -> Result<(), StoreError> {
    store.begin_prints(file)?;
    for part in body.chunks(1000) {
        store.append_prints(&STANDARD.encode(part))?;
    }
    store.finish_prints()
}

fn names(folder: &Path) -> Vec<String> {
    let files = fs::read_dir(folder).unwrap();
    let mut names: Vec<_> = files
        .map(|file| file.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

const OLD: &str = "2020-01-01T00:00:00+00:00";
/// No futuro, para o teste não envelhecer.
const NEW: &str = "2999-01-01T00:00:00+00:00";

#[test]
fn the_app_receives_the_prints_and_swaps_them() {
    let folder = Folder::new("recebe");
    let path = folder.0.join("impressoes");
    let prints = PrintFolder::new(&path);
    let open = || {
        let store = Store::new(Connection::open_in_memory().unwrap()).unwrap();
        store.with_prints(prints.clone())
    };
    let here = |store: &mut Store| {
        let here = store.prints_here().unwrap();
        here.map(|here| (here.updated_at, here.is_due))
    };
    let mut store = open();
    assert_eq!(here(&mut store), None);
    assert!(prints.open().unwrap().is_none());

    let (old, old_body) = prints_of(&folder, OLD);
    let (new, new_body) = prints_of(&folder, NEW);
    send_prints(&mut store, &old, &old_body).unwrap();
    assert_eq!(here(&mut store), Some((OLD.to_owned(), true)));
    // Procurou-se agora: a próxima vez é amanhã, também depois de fechar o aplicativo.
    store.checking_prints().unwrap();
    let mut store = open();
    assert_eq!(here(&mut store), Some((OLD.to_owned(), false)));
    // Um dia depois, ou com o relógio acertado para trás.
    for at in ["1000", "99999999999", "x"] {
        fs::write(path.join("conferido"), at).unwrap();
        assert_eq!(here(&mut store), Some((OLD.to_owned(), true)));
    }

    // A leva em curso continua com o que abriu.
    let in_use = prints.open().unwrap().unwrap();
    send_prints(&mut store, &new, &new_body).unwrap();
    assert_eq!(here(&mut store), Some((NEW.to_owned(), false)));
    assert_eq!(in_use.at("neo", "10").unwrap().len(), 6);
    assert_eq!(in_use.updated_at(), OLD);
    let opened = prints.open().unwrap().unwrap();
    assert_eq!(opened.updated_at(), NEW);
    drop((in_use, opened));
    // O que o Windows não deixou apagar sai quando o banco abre.
    let mut store = open();
    let name = format!("impressoes-{}.db", &new.sha256[..16]);
    assert_eq!(names(&path), ["conferido", &name]);
    // O mesmo arquivo outra vez não muda nada.
    send_prints(&mut store, &new, &new_body).unwrap();
    assert_eq!(names(&path), ["conferido", &name]);
}

#[test]
fn prints_that_do_not_check_leave_the_old() {
    let folder = Folder::new("nao-confere");
    let path = folder.0.join("impressoes");
    let prints = PrintFolder::new(&path);
    let store = Store::new(Connection::open_in_memory().unwrap()).unwrap();
    let mut store = store.with_prints(prints.clone());
    let (old, body) = prints_of(&folder, OLD);
    send_prints(&mut store, &old, &body).unwrap();
    let kept = names(&path);

    let (new, new_body) = prints_of(&folder, NEW);
    let smaller = IndexFile {
        opened_bytes: new.opened_bytes - 1,
        ..new.clone()
    };
    let other_sum = IndexFile {
        sha256: "0".repeat(64),
        ..new.clone()
    };
    // Com a soma certa, e que a câmera não abre: de outro formato, e o de nomes.
    fs::copy(path.join(&kept[0]), folder.0.join("outro.db")).unwrap();
    let conn = Connection::open(folder.0.join("outro.db")).unwrap();
    conn.pragma_update(None, "user_version", PRINTS_FORMAT + 1)
        .unwrap();
    drop(conn);
    let other_format = fs::read(folder.0.join("outro.db")).unwrap();
    let names_index = fs::read(build(&folder, "nomes.db", &cards())).unwrap();
    for (file, body) in [
        (smaller, new_body.clone()),
        (other_sum, new_body.clone()),
        (new.clone(), new_body[..new_body.len() / 2].to_vec()),
        (new, Vec::new()),
        (announced(&other_format), other_format),
        (announced(&names_index), names_index),
    ] {
        let error = send_prints(&mut store, &file, &body).unwrap_err();
        assert!(matches!(error, StoreError::Invalid(_)), "{error:?}");
        assert_eq!(names(&path), kept);
    }
    assert_eq!(prints.open().unwrap().unwrap().updated_at(), OLD);

    // Uma queda no meio deixa um pedaço, que sai na abertura seguinte.
    fs::write(path.join("impressoes-0000.db.parte"), "x").unwrap();
    let store = Store::new(Connection::open_in_memory().unwrap()).unwrap();
    let mut store = store.with_prints(prints.clone());
    assert_eq!(names(&path), kept);

    // O que se estraga depois é apagado quando a câmera o abre, e o aplicativo pede outro.
    let file = path.join(&kept[0]);
    let mut bytes = fs::read(&file).unwrap();
    bytes[4096..].fill(0xff);
    fs::write(&file, bytes).unwrap();
    assert!(prints.open().unwrap().is_none());
    assert_eq!(store.prints_here(), Ok(None));
}

#[test]
fn the_app_reads_the_format_that_is_published() {
    assert_eq!(PRINTS_FORMAT, grimorio_core::print_index::PRINTS_FORMAT);
}
