//! O lado nativo da mesma biblioteca.

use prova_banco_web::{db, sample};
use rusqlite::Connection;

#[test]
fn battery_runs_native() {
    let mut conn = Connection::open_in_memory().unwrap();
    let text = db::battery(&mut conn).unwrap();
    assert!(text.contains("integridade: ok"), "{text}");
    assert!(text.contains("nomes depois da falha: 0"), "{text}");
    assert!(!text.contains("igual ao LIKE: false"), "{text}");
}

#[test]
fn counts_and_cascade() {
    let mut conn = Connection::open_in_memory().unwrap();
    db::create_schema(&conn).unwrap();
    db::save_decks(&mut conn, &sample::decks()).unwrap();
    let counts: Vec<_> = db::decks_with_counts(&conn)
        .unwrap()
        .into_iter()
        .map(|d| (d.name, d.card_count))
        .collect();
    assert_eq!(
        counts,
        [
            ("Vazio".into(), 0),
            ("Goblins".into(), 7),
            ("Dragões de São João".to_string(), 36)
        ]
    );
    db::delete_deck(&conn, 2).unwrap();
    assert_eq!(db::count(&conn, "deck_cards").unwrap(), 2);
}
