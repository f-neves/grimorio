//! As cartas que o aparelho já viu, no aparelho e no navegador.
#![expect(
    clippy::unwrap_used,
    reason = "num teste, o erro inesperado deve parar tudo"
)]

#[expect(dead_code, reason = "serve também aos outros testes do banco")]
mod common;

use common::{File, battery, printing};
use grimorio_core::decks::Printing;
use grimorio_core::storage::StoreError;
use grimorio_store::Store;

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_dedicated_worker);

battery! {
    by_name
    by_part_of_the_name
    editions_of_a_card
    bad_data_changes_nothing
}

fn printed(name: &str, edition: &str, printed: &str) -> Printing {
    Printing {
        printed_name: Some(printed.to_owned()),
        ..printing(name, edition)
    }
}

fn filled(file: &File) -> Store {
    let mut store = file.store();
    let all = [
        printing("Opt", "a"),
        printed("Opt", "pt", "Optar"),
        printed("Fire // Ice", "pt", "Fogo // Gelo"),
        printing("Ice", "a"),
        printed("Counterspell", "pt", "Contramágica"),
        printing("Kodama's Reach", "a"),
        printing("Reach of Branches", "a"),
        printed("Aether Sting", "pt", "Ferroada do Æther"),
        printing("Aether Sting", "a"),
    ];
    store.remember(&all).unwrap();
    // De novo, com um dado que mudou.
    let newer = Printing {
        oracle_text: "Compre um card.".to_owned(),
        ..printing("Opt", "a")
    };
    store.remember(&[newer]).unwrap();
    store
}

fn ids(found: &[Printing]) -> Vec<&str> {
    found.iter().map(|printing| &*printing.id).collect()
}

fn by_name(file: &File) {
    let store = filled(file);
    let names = ["OPT", "optar", "Gelo", "Ice", "Kodama’s  Reach", "Nada"];
    let found = store.known_by_names(&names.map(str::to_owned)).unwrap();
    let found: Vec<_> = found.iter().map(|found| ids(found)).collect();
    assert_eq!(
        found,
        [
            vec!["Opt-a", "Opt-pt"],
            vec!["Opt-pt"],
            vec!["Fire // Ice-pt"],
            // O nome inteiro ganha da face.
            vec!["Ice-a"],
            vec!["Kodama's Reach-a"],
            vec![],
        ]
    );
    // "æ" e "ae" são o mesmo nome, dos dois lados.
    for (name, id) in [
        ("Ferroada do Aether", "Aether Sting-pt"),
        ("Ferroada do Æther", "Aether Sting-pt"),
    ] {
        let found = store.known_by_names(&[name.to_owned()]).unwrap();
        assert_eq!(ids(&found[0]), [id], "{name}");
    }
    let found = store.known_by_names(&["Æther Sting".to_owned()]).unwrap();
    assert_eq!(ids(&found[0]), ["Aether Sting-a", "Aether Sting-pt"]);
}

fn by_part_of_the_name(file: &File) {
    let store = filled(file);
    let find = |text: &str, limit| {
        let found = store.known_containing(text, limit).unwrap();
        found.into_iter().map(|p| p.id).collect::<Vec<_>>()
    };
    assert_eq!(find("opt", 9), ["Opt-a", "Opt-pt"]);
    assert_eq!(find("reach kodama's", 9), ["Kodama's Reach-a"]);
    assert_eq!(find("Contramag", 9), ["Counterspell-pt"]);
    assert_eq!(find("ice", 9), ["Ice-a", "Fire // Ice-pt"]);
    assert_eq!(find("reach", 1), ["Kodama's Reach-a"]);
    assert_eq!(find("%", 9), Vec::<String>::new());
    for text in ["ferroada aeth", "ferroada æth"] {
        assert_eq!(find(text, 9), ["Aether Sting-pt"], "{text}");
    }
}

fn editions_of_a_card(file: &File) {
    let store = filled(file);
    let found = store.known_of_card("oracle-Opt").unwrap();
    assert_eq!(ids(&found), ["Opt-a", "Opt-pt"]);
    assert_eq!(found[0].oracle_text, "Compre um card.");
    assert_eq!(store.known_of_card("outra").unwrap(), []);
}

fn bad_data_changes_nothing(file: &File) {
    let mut store = file.store();
    let bad = Printing {
        oracle_id: String::new(),
        ..printing("Opt", "b")
    };
    let error = store.remember(&[printing("Opt", "a"), bad]).unwrap_err();
    assert!(matches!(error, StoreError::Invalid(_)));
    assert_eq!(store.known_of_card("oracle-Opt").unwrap(), []);
}
