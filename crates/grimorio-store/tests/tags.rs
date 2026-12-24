//! As etiquetas, no aparelho e no navegador.
#![expect(
    clippy::unwrap_used,
    reason = "num teste, o erro inesperado deve parar tudo"
)]

#[expect(dead_code, reason = "serve também aos outros testes do banco")]
mod common;

use std::collections::BTreeMap;

use common::{File, arm, battery, card, dump, now_ms, printing, say};
use grimorio_core::collection::{
    CollectionCard, CollectionCardId, ImportId, NewCollectionCard, Place,
};
use grimorio_core::csv::{CardCondition, CardFinish};
use grimorio_core::decks::{DeckCardId, DeckId};
use grimorio_core::storage::StoreError;
use grimorio_core::tags::{
    GRAY, LONGEST_LABEL, MOST_TAGS, PALETTE, Tag, TagChange, TagEdit, TagKey, TagKind, fixed_tags,
};
use grimorio_store::Store;
use rusqlite::Connection;

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_dedicated_worker);

battery! {
    names
    names_that_change
    put_and_take
    bad_edits_change_nothing
    unknown_keys_are_shown
    numbered_keys_are_nobody_elses
    there_is_a_limit
    deleting
    lines_that_join
    random_edits
    failures_change_nothing
    #[ignore = "só mede e imprime tempos: rode com --include-ignored"]
    timings
}

fn key(text: &str) -> TagKey {
    TagKey(text.to_owned())
}

fn edit(put: &[&TagKey], take: &[&TagKey]) -> TagEdit {
    let owned = |keys: &[&TagKey]| keys.iter().map(|key| (*key).clone()).collect();
    TagEdit {
        put: owned(put),
        take: owned(take),
    }
}

fn create(store: &mut Store, label: &str) -> TagKey {
    let made = store.create_tag(label, None).unwrap();
    assert!(made.is_new, "{label}");
    made.tag.key
}

/// As que não são fixas.
fn others(store: &Store) -> Vec<Tag> {
    let mut all = store.list_tags().unwrap();
    all.retain(|tag| tag.kind != TagKind::Fixed);
    all
}

fn find(store: &Store, wanted: &TagKey) -> Tag {
    let mut all = store.list_tags().unwrap().into_iter();
    all.find(|tag| tag.key == *wanted).unwrap()
}

fn new(name: &str) -> NewCollectionCard {
    NewCollectionCard {
        name: name.to_owned(),
        location: None,
        quantity: 1,
        finish: CardFinish::Nonfoil,
        condition: CardCondition::NearMint,
        proxy: false,
        for_trade: false,
        printing: Some(printing(name, "a")),
    }
}

fn own(store: &mut Store, name: &str) -> CollectionCardId {
    let written = store.add_to_collection(&new(name)).unwrap();
    written.changed[0].id.clone()
}

fn play(store: &mut Store, deck: &DeckId, name: &str) -> DeckCardId {
    let written = store.add_card(deck, &card(printing(name, "a"))).unwrap();
    written.changed[0].id.clone()
}

fn all(store: &Store) -> Vec<CollectionCard> {
    store.collection_cards(&Place::Everywhere).unwrap()
}

/// Troca as etiquetas de todas as linhas da coleção, como uma importação faria.
fn force(store: Store, tags: &str) -> Store {
    let conn = store.into_connection();
    conn.execute("UPDATE collection SET tags = ?1", [tags])
        .unwrap();
    Store::new(conn).unwrap()
}

fn names(file: &File) {
    let mut store = file.store();
    assert_eq!(store.list_tags().unwrap(), fixed_tags().collect::<Vec<_>>());
    let made = store.create_tag(" Meu \n Combo ", None).unwrap();
    assert!(made.is_new);
    assert_eq!(
        (&*made.tag.key.0, &*made.tag.label),
        ("u:meu-combo", "Meu Combo")
    );
    assert_eq!(
        (&*made.tag.color, made.tag.kind),
        (PALETTE[0], TagKind::User)
    );
    // Outra caixa ou acento: é a mesma, e a cor pedida não a muda.
    let again = store.create_tag("MEU cômbo", Some("#000000")).unwrap();
    assert_eq!((again.is_new, again.tag), (false, made.tag));
    // O coração colorido e o de uma cor só: fica o que foi escrito primeiro.
    let heart = store.create_tag("❤\u{fe0f}", None).unwrap().tag;
    let again = store.create_tag("❤", None).unwrap();
    assert_eq!((again.is_new, &*again.tag.label), (false, &*heart.label));
    let fixed = store.create_tag("remocao", None).unwrap();
    assert_eq!((fixed.is_new, &*fixed.tag.key.0), (false, "removal"));

    let html = "<img src=x onerror=\"alert(1)\">";
    let made = store.create_tag(html, Some("#ABCDEF")).unwrap();
    assert_eq!((&*made.tag.label, &*made.tag.color), (html, "#abcdef"));
    assert_eq!(
        create(&mut store, &"á".repeat(LONGEST_LABEL))
            .0
            .chars()
            .count(),
        LONGEST_LABEL + 2
    );
    let long = "a".repeat(LONGEST_LABEL + 1);
    for (label, color) in [
        (" \t ", None),
        ("\u{200b}\u{202e}", None),
        (&*long, None),
        ("Boa", Some("red;x")),
    ] {
        let error = store.create_tag(label, color).unwrap_err();
        assert!(matches!(error, StoreError::Invalid(_)), "{label}");
    }
    assert_eq!(others(&store).len(), 4);
}

fn names_that_change(file: &File) {
    let mut store = file.store();
    let line = own(&mut store, "Opt");
    let combo = create(&mut store, "Combo");
    let other = create(&mut store, "Outra");
    store
        .tag_collection(&[line], &edit(&[&combo], &[]))
        .unwrap();
    let label = |label: &str| TagChange::Label(label.to_owned());
    let tag = store.update_tag(&combo, &label("Combinação")).unwrap();
    assert_eq!(
        (&tag.key, &*tag.label, tag.lines),
        (&combo, "Combinação", 1)
    );
    // O mesmo nome, de outro jeito.
    let tag = store.update_tag(&combo, &label("COMBINAÇÃO")).unwrap();
    assert_eq!(&*tag.label, "COMBINAÇÃO");
    let color = TagChange::Color("#0A0B0C".to_owned());
    assert_eq!(store.update_tag(&combo, &color).unwrap().color, "#0a0b0c");
    // O nome antigo ficou livre, e a chave não.
    assert_eq!(create(&mut store, "Combo").0, "u:combo 2");
    // E "Combo 2" é outra.
    assert_eq!(create(&mut store, "Combo 2").0, "u:combo-2");
    for taken in ["outra", "Ramp"] {
        let error = store.update_tag(&combo, &label(taken)).unwrap_err();
        assert_eq!(error, StoreError::NameTaken);
    }
    let error = store.update_tag(&key("ramp"), &color).unwrap_err();
    assert!(matches!(error, StoreError::Invalid(_)));
    let error = store.update_tag(&key("u:nada"), &color).unwrap_err();
    assert_eq!(error, StoreError::NotFound);
    assert_eq!(find(&store, &other).label, "Outra");
}

fn put_and_take(file: &File) {
    let mut store = file.store();
    let combo = create(&mut store, "Combo");
    let ramp = key("ramp");
    let ids = ["Opt", "Negate", "Karn"].map(|name| own(&mut store, name));
    let deck = store.create_deck("Um", None).unwrap().id;
    let played = play(&mut store, &deck, "Opt");

    let first = store
        .tag_collection(&ids[..1], &edit(&[&ramp], &[]))
        .unwrap();
    assert_eq!(first.changed[0].tags, std::slice::from_ref(&ramp));
    // Só voltam as linhas que mudaram. A ordem é a de quem pôs.
    let both = edit(&[&ramp, &combo], &[]);
    let written = store.tag_collection(&ids, &both).unwrap();
    assert_eq!(written.changed.len(), 3);
    assert!(written.changed.iter().all(|line| line.tags == both.put));
    assert_eq!(store.tag_collection(&ids, &both).unwrap().changed, []);
    let written = store
        .tag_collection(&ids[1..], &edit(&[], &[&ramp]))
        .unwrap();
    assert_eq!(written.changed.len(), 2);
    assert!(
        written
            .changed
            .iter()
            .all(|line| line.tags == [combo.clone()])
    );

    let written = store.tag_cards(&[played], &both).unwrap();
    assert_eq!(written.changed[0].tags, both.put);
    assert_eq!(store.read_deck(&deck).unwrap().cards[0].tags, both.put);
    assert_eq!(
        (find(&store, &ramp).lines, find(&store, &combo).lines),
        (2, 4)
    );
}

fn bad_edits_change_nothing(file: &File) {
    let mut store = file.store();
    let ramp = key("ramp");
    let line = own(&mut store, "Opt");
    let deck = store.create_deck("Um", None).unwrap().id;
    let played = play(&mut store, &deck, "Opt");
    let gone = CollectionCardId("nada".to_owned());
    let conn = store.into_connection();
    let before = dump(&conn);
    store = Store::new(conn).unwrap();
    let nobody = key("u:nada");
    for wanted in [edit(&[&ramp, &nobody], &[]), edit(&[&ramp], &[&ramp])] {
        store
            .tag_collection(std::slice::from_ref(&line), &wanted)
            .unwrap_err();
        store
            .tag_cards(std::slice::from_ref(&played), &wanted)
            .unwrap_err();
    }
    let error = store.tag_collection(&[line, gone], &edit(&[&ramp], &[]));
    assert_eq!(error.unwrap_err(), StoreError::NotFound);
    let gone = DeckCardId("nada".to_owned());
    let error = store.tag_cards(&[played, gone], &edit(&[&ramp], &[]));
    assert_eq!(error.unwrap_err(), StoreError::NotFound);
    assert_eq!(dump(&store.into_connection()), before);
}

/// A chave que veio de um backup sem o nome dela não some.
fn unknown_keys_are_shown(file: &File) {
    let mut store = file.store();
    let line = own(&mut store, "Opt");
    let mut store = force(store, r#"["velha","u:minha-antiga","draw"]"#);
    let shown = |store: &Store| -> Vec<_> {
        let tags = others(store).into_iter();
        tags.map(|tag| (tag.key.0, tag.label, tag.kind, tag.lines))
            .collect()
    };
    let text = |text: &str| text.to_owned();
    assert_eq!(
        shown(&store),
        [
            (
                text("u:minha-antiga"),
                text("minha-antiga"),
                TagKind::Unknown,
                1
            ),
            (text("velha"), text("velha"), TagKind::Unknown, 1),
        ]
    );
    assert_eq!(find(&store, &key("velha")).color, GRAY);
    // Vale como as outras: pôr, dar nome e criar com o nome dela.
    let other = own(&mut store, "Negate");
    let velha = edit(&[&key("velha")], &[]);
    store.tag_collection(&[other], &velha).unwrap();
    let change = TagChange::Label("Nova".to_owned());
    let tag = store.update_tag(&key("velha"), &change).unwrap();
    assert_eq!(
        (&*tag.label, tag.kind, tag.lines),
        ("Nova", TagKind::User, 2)
    );
    let made = store.create_tag("Minha-Antiga", None).unwrap();
    assert_eq!((made.is_new, &*made.tag.key.0), (true, "u:minha-antiga"));
    assert_eq!(made.tag.lines, 1);
    // Tirada da última linha, some a que ninguém nomeou.
    let mut store = force(store, r#"["sem-nome"]"#);
    let all: Vec<_> = all(&store).into_iter().map(|card| card.id).collect();
    assert!(all.contains(&line));
    let gone = edit(&[], &[&key("sem-nome")]);
    store.tag_collection(&all, &gone).unwrap();
    assert!(others(&store).iter().all(|tag| tag.kind == TagKind::User));
}

/// A chave com número pode ter ficado numa linha sem o nome dela: a etiqueta nova não a toma.
fn numbered_keys_are_nobody_elses(file: &File) {
    let mut store = file.store();
    own(&mut store, "Opt");
    let combo = create(&mut store, "Combo");
    let label = |label: &str| TagChange::Label(label.to_owned());
    store.update_tag(&combo, &label("Final")).unwrap();
    let mut store = force(store, r#"["u:combo 2","u:ramp"]"#);
    let made = create(&mut store, "Combo");
    assert_eq!((&*made.0, find(&store, &made).lines), ("u:combo 3", 0));
    // Mudar só a cor também dá nome à desconhecida, e este já tem dona.
    let color = TagChange::Color("#0a0b0c".to_owned());
    let error = store.update_tag(&key("u:ramp"), &color).unwrap_err();
    assert_eq!(error, StoreError::NameTaken);
    let tag = store.update_tag(&key("u:combo 2"), &color).unwrap();
    assert_eq!((&*tag.label, &*tag.color), ("combo 2", "#0a0b0c"));
}

fn there_is_a_limit(file: &File) {
    let mut store = file.store();
    own(&mut store, "Opt");
    let first = create(&mut store, "Primeira");
    let store = force(store, r#"["solta"]"#);
    let conn = store.into_connection();
    conn.execute(
        "WITH RECURSIVE n (i) AS (SELECT 2 UNION ALL SELECT i + 1 FROM n WHERE i < ?1)
         INSERT INTO custom_tags (id, tag_key, label, color, created_at)
         SELECT 'x' || i, 'u:x' || i, 'x' || i, '#111111', 0 FROM n",
        [u32::try_from(MOST_TAGS).unwrap()],
    )
    .unwrap();
    let mut store = Store::new(conn).unwrap();
    let error = store.create_tag("Mais uma", None).unwrap_err();
    assert_eq!(error, StoreError::TooManyTags);
    let label = TagChange::Label("Nova".to_owned());
    let error = store.update_tag(&key("solta"), &label).unwrap_err();
    assert_eq!(error, StoreError::TooManyTags);
    // As que já há continuam mudando, e apagar uma abre lugar.
    assert!(!store.create_tag("primeira", None).unwrap().is_new);
    store.update_tag(&first, &label).unwrap();
    store.delete_tag(&first).unwrap();
    create(&mut store, "Mais uma");
}

fn deleting(file: &File) {
    let mut store = file.store();
    let combo = create(&mut store, "Combo");
    let other = create(&mut store, "Outra");
    let every = edit(&[&other, &combo, &key("ramp")], &[]);
    let line = own(&mut store, "Opt");
    store.tag_collection(&[line], &every).unwrap();
    let decks = ["Um", "Apagado"].map(|name| store.create_deck(name, None).unwrap().id);
    for deck in &decks {
        let played = play(&mut store, deck, "Opt");
        store.tag_cards(&[played], &every).unwrap();
    }
    store.delete_deck(&decks[1]).unwrap();
    // A do deck apagado não se conta, e também a perde.
    assert_eq!(find(&store, &combo).lines, 2);
    assert_eq!(store.delete_tag(&combo), Ok(2));
    let left = [other.clone(), key("ramp")];
    assert_eq!(all(&store)[0].tags, left);
    assert_eq!(store.read_deck(&decks[0]).unwrap().cards[0].tags, left);
    assert_eq!(others(&store).len(), 1);
    assert_eq!(store.delete_tag(&combo), Err(StoreError::NotFound));
    let fixed = store.delete_tag(&key("ramp")).unwrap_err();
    assert!(matches!(fixed, StoreError::Invalid(_)));
    let conn = store.into_connection();
    let sql = "SELECT COUNT(*) FROM deck_cards WHERE tags LIKE '%combo%'";
    let count: u32 = conn.query_row(sql, [], |row| row.get(0)).unwrap();
    assert_eq!(count, 0);
    // Com o mesmo nome, começa do zero.
    let mut store = Store::new(conn).unwrap();
    assert_eq!(create(&mut store, "Combo"), combo);
    assert_eq!(find(&store, &combo).lines, 0);
}

/// A etiqueta não separa linhas: quando duas se juntam, ficam as das duas.
fn lines_that_join(file: &File) {
    let mut store = file.store();
    let place = store.create_location("Um").unwrap().id;
    let loose = own(&mut store, "Opt");
    let placed = NewCollectionCard {
        location: Some(place.clone()),
        ..new("Opt")
    };
    let placed = store.add_to_collection(&placed).unwrap().changed[0]
        .id
        .clone();
    let (ramp, draw) = (key("ramp"), key("draw"));
    store
        .tag_collection(&[placed], &edit(&[&ramp], &[]))
        .unwrap();
    store
        .tag_collection(std::slice::from_ref(&loose), &edit(&[&draw, &ramp], &[]))
        .unwrap();
    // Somar cópias não mexe nas etiquetas.
    let added = store.add_to_collection(&new("Opt")).unwrap();
    assert_eq!(added.changed[0].tags, [draw.clone(), ramp.clone()]);
    store.move_collection(&[loose], Some(&place)).unwrap();
    let cards = all(&store);
    assert_eq!((cards.len(), cards[0].quantity), (1, 3));
    // Primeiro as da linha que ficou, a que já estava no local.
    assert_eq!(cards[0].tags, [ramp, draw]);
}

/// Um sorteio de pôr, tirar, criar, renomear e apagar, ao lado de um modelo simples.
fn random_edits(_: &File) {
    for seed in 1..=20_u64 {
        let mut state = seed * 0x9E37_79B9;
        let mut roll = move |sides: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            usize::try_from(state % sides as u64).unwrap()
        };
        let mut store = Store::new(Connection::open_in_memory().unwrap()).unwrap();
        let ids: Vec<_> = (0..6)
            .map(|n| own(&mut store, &format!("Carta {n}")))
            .collect();
        let mut model: BTreeMap<_, Vec<TagKey>> =
            ids.iter().map(|id| (id.clone(), Vec::new())).collect();
        let mut keys = vec![key("ramp"), key("draw")];
        for step in 0..60 {
            match roll(8) {
                0 => keys.push(create(&mut store, &format!("Nova {step}"))),
                1 if keys.len() > 2 => {
                    let gone = keys.remove(2 + roll(keys.len() - 2));
                    let had = model.values().filter(|tags| tags.contains(&gone)).count();
                    assert_eq!(store.delete_tag(&gone), Ok(had as u64));
                    for tags in model.values_mut() {
                        tags.retain(|tag| *tag != gone);
                    }
                }
                2 if keys.len() > 2 => {
                    let at = 2 + roll(keys.len() - 2);
                    let change = TagChange::Label(format!("Outra {step}"));
                    store.update_tag(&keys[at], &change).unwrap();
                }
                _ => {
                    let (put, take) = (roll(keys.len()), roll(keys.len()));
                    let take: Vec<_> = (take != put).then(|| &keys[take]).into_iter().collect();
                    let wanted = edit(&[&keys[put]], &take);
                    let some: Vec<_> = ids.iter().filter(|_| roll(2) == 0).cloned().collect();
                    let mut changed = 0;
                    for id in &some {
                        let tags = model.get_mut(id).unwrap();
                        let before = tags.clone();
                        tags.retain(|tag| !wanted.take.contains(tag));
                        if !tags.contains(&wanted.put[0]) {
                            tags.push(wanted.put[0].clone());
                        }
                        changed += usize::from(*tags != before);
                    }
                    let written = store.tag_collection(&some, &wanted).unwrap();
                    assert_eq!(written.changed.len(), changed, "sorteio {seed}");
                }
            }
            for card in all(&store) {
                assert_eq!(card.tags, model[&card.id], "sorteio {seed}, passo {step}");
            }
            for tag in store.list_tags().unwrap() {
                let lines = model.values().filter(|tags| tags.contains(&tag.key));
                assert_eq!(tag.lines, lines.count() as u64, "sorteio {seed}");
            }
        }
    }
}

type Step = fn(&mut Store) -> Result<(), StoreError>;

fn failures_change_nothing(file: &File) {
    let mut store = file.store();
    for name in ["Opt", "Negate", "Karn"] {
        own(&mut store, name);
    }
    let deck = store.create_deck("Um", None).unwrap().id;
    play(&mut store, &deck, "Opt");
    let writes: [(&str, u32, Step); 5] = [
        ("criar", 1, |store| {
            store.create_tag("Combo", None).map(drop)
        }),
        ("pôr na coleção", 3, |store| {
            let ids: Vec<_> = all(store).into_iter().map(|card| card.id).collect();
            let combo = edit(&[&key("u:combo")], &[]);
            store.tag_collection(&ids, &combo).map(drop)
        }),
        ("pôr no deck", 1, |store| {
            let deck = store.list_decks()?.remove(0).id;
            let id = store.read_deck(&deck)?.cards.remove(0).id;
            store
                .tag_cards(&[id], &edit(&[&key("u:combo")], &[]))
                .map(drop)
        }),
        ("renomear", 1, |store| {
            let change = TagChange::Label("Nova".to_owned());
            store.update_tag(&key("u:combo"), &change).map(drop)
        }),
        ("apagar", 5, |store| {
            store.delete_tag(&key("u:combo")).map(drop)
        }),
    ];
    for (name, at_least, write) in writes {
        let mut failures = 0;
        loop {
            let conn = store.into_connection();
            arm(&conn, failures + 1);
            let before = dump(&conn);
            store = Store::new(conn).unwrap();
            let result = write(&mut store);
            let conn = store.into_connection();
            let after = dump(&conn);
            store = Store::new(conn).unwrap();
            if result.is_ok() {
                assert!(before != after, "{name}: não gravou nada");
                break;
            }
            assert!(before == after, "{name}: sobrou algo");
            failures += 1;
        }
        assert!(failures >= at_least, "{name}: só {failures} passos");
    }
}

/// 20 mil linhas, com três etiquetas cada uma. Só mede.
fn timings(file: &File) {
    let mut store = file.store();
    let list: Vec<_> = (0..20_000).map(|n| new(&format!("Carta {n}"))).collect();
    store
        .import_collection(&ImportId("um".to_owned()), &list)
        .unwrap();
    let keys: Vec<_> = (0..30)
        .map(|n| create(&mut store, &format!("Etiqueta {n}")))
        .collect();
    let ids: Vec<_> = all(&store).into_iter().map(|card| card.id).collect();
    let three = edit(&[&keys[0], &keys[1], &key("ramp")], &[]);
    let mut clock = |name: &str, work: &mut dyn FnMut(&mut Store)| {
        let start = now_ms();
        work(&mut store);
        say(&format!("etiquetas, {name}: {:.0} ms", now_ms() - start));
    };
    clock("pôr em 20 mil linhas", &mut |store| {
        assert_eq!(
            store.tag_collection(&ids, &three).unwrap().changed.len(),
            20_000
        );
    });
    clock("pôr em uma", &mut |store| {
        store
            .tag_collection(&ids[..1], &edit(&[&keys[2]], &[]))
            .unwrap();
    });
    clock("listar", &mut |store| {
        assert_eq!(find(store, &keys[0]).lines, 20_000);
    });
    clock("abrir tudo", &mut |store| {
        assert_eq!(all(store).len(), 20_000);
    });
    clock("apagar", &mut |store| {
        assert_eq!(store.delete_tag(&keys[0]), Ok(20_000));
    });
}
