//! Dados inventados e sempre iguais.

use crate::db::{NameRow, NewCard, NewDeck};

pub fn decks() -> Vec<NewDeck> {
    let card = |name: &str, quantity, zone: &str| NewCard {
        name: name.into(),
        quantity,
        zone: zone.into(),
    };
    vec![
        NewDeck {
            name: "Dragões de São João".into(),
            format: Some("commander".into()),
            created_at: 1_700_000_000_000,
            cards: vec![
                card("Dragão Inventado", 1, "commander"),
                card("Montanha", 35, "main"),
            ],
        },
        NewDeck {
            name: "Goblins".into(),
            format: None,
            created_at: 1_700_000_100_000,
            cards: vec![
                card("Goblin Inventado", 4, "main"),
                card("Pedra", 3, "side"),
            ],
        },
        NewDeck {
            name: "Vazio".into(),
            format: None,
            created_at: 1_700_000_200_000,
            cards: vec![],
        },
    ]
}

/// `n` nomes no formato do índice de hoje, fora de ordem alfabética.
pub fn names(n: usize) -> Vec<NameRow> {
    const SYLLABLES: [&str; 20] = [
        "ka", "são", "dra", "gol", "mi", "ra", "ten", "vor", "lu", "a", "shi", "be", "cor", "no",
        "el", "fi", "gu", "or", "pe", "tri",
    ];
    const LANGS: [&str; 6] = ["en", "pt", "es", "fr", "de", "it"];
    let mut seed: u64 = 42;
    let mut next = move || {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as usize
    };
    (0..n)
        .map(|i| {
            let mut norm = String::new();
            for word in 0..3 {
                if word > 0 {
                    norm.push(' ');
                }
                for _ in 0..(2 + next() % 2) {
                    norm.push_str(SYLLABLES[next() % SYLLABLES.len()]);
                }
            }
            NameRow {
                name_display: norm.to_uppercase(),
                name_norm: norm,
                lang: LANGS[i % LANGS.len()].into(),
                oracle_id: format!("{:08x}-0000-4000-8000-{:012x}", next() as u32, i),
            }
        })
        .collect()
}
