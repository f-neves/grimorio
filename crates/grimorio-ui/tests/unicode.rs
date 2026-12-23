//! A chave de busca e a de ordem têm de ser as mesmas na página, que usa as tabelas
//! do Unicode do navegador, e no banco, que usa as do crate.
#![cfg(target_arch = "wasm32")]

use grimorio_core::{collation::CollationKey, text::normalize_name};
use grimorio_ui::browser::use_browser_unicode;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

const NAMES: [&str; 16] = [
    "Lightning Bolt",
    "Âncora do Éter",
    "Lim-Dûl's Vault",
    "Jötun Grunt",
    "Ætherling",
    "Œuvre ﬁnale",
    "Þórr, Straße",
    "Eiﬀel ﬂ ﬃ",
    "E = mc²",
    "Grimório™ ½ № ①",
    "稲妻",
    "ガイアの揺籃の地",
    "ｶﾞｲｱ ＡＢＣ",
    "번개",
    "Молния йё",
    // Dois acentos fora de ordem, e um já separado.
    "a\u{301}\u{323} e\u{302} ệ",
];

/// Os blocos de onde saem os nomes e os sinais das cartas. Ficam de fora U+209D a
/// U+209F, letras subscritas que o Unicode ganhou há pouco: o navegador que ainda
/// não as conhece as põe no fim da ordem. A chave de busca delas é a mesma.
const BLOCKS: [std::ops::RangeInclusive<char>; 8] = [
    '\u{a0}'..='\u{24f}',
    '\u{300}'..='\u{4ff}',
    '\u{1e00}'..='\u{1fff}',
    '\u{2000}'..='\u{209c}',
    '\u{20a0}'..='\u{2bff}',
    '\u{3000}'..='\u{33ff}',
    '\u{ac00}'..='\u{ad00}',
    '\u{f900}'..='\u{ffef}',
];

fn keys() -> Vec<(String, String, CollationKey)> {
    let letters = BLOCKS.into_iter().flatten().map(String::from);
    let names = NAMES.into_iter().map(str::to_owned).chain(letters);
    names
        .map(|name| {
            let search = normalize_name(&name);
            let order = CollationKey::new(&name);
            (name, search, order)
        })
        .collect()
}

#[wasm_bindgen_test]
fn the_browser_gives_the_same_keys_as_the_store() {
    let from_tables = keys();
    use_browser_unicode();
    let from_browser = keys();
    let pairs = from_tables.iter().zip(&from_browser);
    let different: Vec<_> = pairs.filter(|(one, other)| one != other).collect();
    assert!(different.is_empty(), "{different:?}");
    // Prova que as chaves saíram mesmo separadas.
    assert_eq!(normalize_name("Âncora do ÉTER"), "ancora do eter");
}
