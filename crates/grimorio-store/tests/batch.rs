//! Bateria da leva da câmera, igual no aparelho e no navegador.
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "num teste, o erro inesperado deve parar tudo"
)]

#[expect(dead_code, reason = "serve também aos outros testes do banco")]
mod common;

use common::{File, arm, battery, dump, printing};
use grimorio_core::batch::{
    BatchAsk, BatchCard, BatchDefaults, BatchEntry, BatchId, BatchPrint, BatchReading, BatchStep,
    Kept,
};
use grimorio_core::collection::{
    CardRef, CollectionCard, CollectionCardId, CollectionEdit, CopiesEdit, LocationId,
    NewCollectionCard, Place, SomeCopies, Withdrawal,
};
use grimorio_core::csv::{CardCondition, CardFinish};
use grimorio_core::decks::Printing;
use grimorio_core::storage::StoreError;
use grimorio_core::tags::{TagEdit, TagKey};
use grimorio_store::Store;

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_dedicated_worker);

battery! {
    one_batch_at_a_time
    a_batch_survives_the_program
    the_text_in_the_file
    a_card_enters_once
    a_question_leaves_the_collection_alone
    a_lost_answer
    correcting_a_card
    a_correction_keeps_what_the_person_changed
    taking_a_card_back
    what_does_not_make_sense
    a_closed_batch
    a_lost_place
    every_way_out_marks_the_line
    putting_more_marks_nothing
    a_merge_marks_nothing
    a_mark_survives_a_merge
    taking_from_a_merged_line_marks_both
    undoing_brings_the_line_back_with_the_mark
    a_merge_undone_after_the_same_correction
    fewer_copies_than_the_batch_put
    the_line_is_gone
    a_failure_writes_nothing
    any_order_of_things_keeps_the_count
}

/// O id de uma impressão inventada, com a forma dos do Scryfall.
fn print_id(at: u32) -> String {
    format!("00000000-0000-4000-8000-{at:012}")
}

fn entry(at: u32) -> BatchEntry {
    BatchEntry {
        name: "Opt".to_owned(),
        print: Some(BatchPrint {
            id: print_id(at),
            oracle_id: "oracle-Opt".to_owned(),
            set: format!("s{at}"),
            number: "1".to_owned(),
        }),
        finish: CardFinish::Nonfoil,
        condition: CardCondition::NearMint,
        proxy: false,
        location: None,
    }
}

/// A carta `no`, resolvida, com estas cópias.
fn ask(no: u32, seen: Option<u32>, copies: u32, entry: BatchEntry) -> BatchAsk {
    BatchAsk {
        no,
        seen,
        step: BatchStep::In,
        name: Some(entry.name.clone()),
        reading: BatchReading {
            why: "FooterAndName".to_owned(),
            ..BatchReading::default()
        },
        entry: Some(entry),
        copies,
        is_auto: true,
        take_anyway: false,
    }
}

fn anyway(ask: BatchAsk) -> BatchAsk {
    BatchAsk {
        take_anyway: true,
        ..ask
    }
}

fn batch() -> BatchId {
    BatchId("leva".to_owned())
}

fn started(file: &File) -> Store {
    let mut store = file.store();
    store
        .start_batch(&batch(), &BatchDefaults::default())
        .unwrap();
    store
}

fn done(kept: Kept) -> BatchCard {
    match kept {
        Kept::Done { card, .. } => *card,
        other => panic!("{other:?}"),
    }
}

fn keep(store: &mut Store, ask: &BatchAsk) -> BatchCard {
    done(store.keep_batch_card(&batch(), ask).unwrap())
}

fn all(store: &Store) -> Vec<CollectionCard> {
    store.collection_cards(&Place::Everywhere).unwrap()
}

/// "2 s1", uma por linha da coleção, em ordem.
fn lines(store: &Store) -> Vec<String> {
    let of = |card: &CollectionCard| {
        let id = card.printing_id.as_deref().unwrap_or("0");
        let at: u32 = id.rsplit('-').next().unwrap().parse().unwrap();
        format!("{} s{at}", card.quantity)
    };
    let mut lines: Vec<_> = all(store).iter().map(of).collect();
    lines.sort_unstable();
    lines
}

fn known(at: u32) -> Printing {
    Printing {
        id: print_id(at),
        ..printing("Opt", &format!("s{at}"))
    }
}

/// Cópias que a pessoa pôs por outro caminho.
fn put(store: &mut Store, at: u32, quantity: u32) -> CollectionCardId {
    let card = NewCollectionCard {
        name: "Opt".to_owned(),
        location: None,
        quantity,
        finish: CardFinish::Nonfoil,
        condition: CardCondition::NearMint,
        proxy: false,
        for_trade: false,
        printing: Some(known(at)),
    };
    let written = store.add_to_collection(&card).unwrap();
    written.changed[0].id.clone()
}

/// A linha desta impressão.
fn line(store: &Store, at: u32) -> CollectionCard {
    let id = Some(print_id(at));
    let found = all(store).into_iter().find(|card| card.printing_id == id);
    found.unwrap()
}

/// Muda a edição da linha inteira. Se já há outra igual, junta.
fn change_print(store: &mut Store, card: &CollectionCardId, to: u32) {
    let edit = CollectionEdit {
        card: card.clone(),
        printing: Some(known(to)),
        name: None,
        finish: None,
        condition: None,
    };
    store.edit_collection(&[edit]).unwrap();
}

fn some(card: &CollectionCardId, quantity: u32) -> SomeCopies {
    SomeCopies {
        card: card.clone(),
        quantity,
    }
}

/// Tirar a carta `no` faz perguntar?
fn is_doubted(store: &mut Store, no: u32, at: u32) -> bool {
    let read = store.open_batch().unwrap().unwrap();
    let card = read.cards.into_iter().find(|card| card.no == no).unwrap();
    let kept = store.keep_batch_card(&batch(), &ask(no, Some(card.rev), 0, entry(at)));
    match kept.unwrap() {
        Kept::LineTouched { .. } => true,
        Kept::Done { .. } => false,
        other => panic!("{other:?}"),
    }
}

fn one_batch_at_a_time(file: &File) {
    let mut store = file.store();
    assert_eq!(store.open_batch().unwrap(), None);
    let defaults = BatchDefaults {
        no_promos: true,
        ..BatchDefaults::default()
    };
    let first = store.start_batch(&batch(), &defaults).unwrap();
    assert!(!first.is_other && first.read.cards.is_empty());
    assert_eq!(first.read.batch.defaults, defaults);
    let again = store.start_batch(&batch(), &BatchDefaults::default());
    assert_eq!(again.unwrap(), first, "o mesmo id não muda nada");
    keep(&mut store, &ask(1, None, 1, entry(1)));

    let other = BatchId("outra".to_owned());
    let refused = store
        .start_batch(&other, &BatchDefaults::default())
        .unwrap();
    assert!(refused.is_other);
    assert_eq!(refused.read.batch.id, batch());
    assert_eq!(refused.read.cards.len(), 1);
    let missing = store.close_batch(&other, false);
    assert_eq!(missing, Err(StoreError::NotFound), "ela não foi criada");

    store.close_batch(&batch(), false).unwrap();
    assert_eq!(store.open_batch().unwrap(), None);
    let new = store
        .start_batch(&other, &BatchDefaults::default())
        .unwrap();
    assert!(!new.is_other && new.read.cards.is_empty());
    // A resposta que se perdeu: a fechada volta como está, e não reabre.
    let old = store
        .start_batch(&batch(), &BatchDefaults::default())
        .unwrap();
    assert!(!old.is_other && old.read.batch.closed_at.is_some());
    assert_eq!(store.open_batch().unwrap(), Some(new.read));
    let nameless = store.start_batch(&BatchId(" ".to_owned()), &defaults);
    assert!(matches!(nameless, Err(StoreError::Invalid(_))));
}

fn a_batch_survives_the_program(file: &File) {
    let mut store = started(file);
    let place = store.create_location("Caixa").unwrap().id;
    let defaults = BatchDefaults {
        location: Some(place.clone()),
        condition: CardCondition::SlightlyPlayed,
        finish: Some(CardFinish::Foil),
        lang: Some("pt".to_owned()),
        proxy: true,
        no_promos: true,
        set: Some("s1".to_owned()),
    };
    store.set_batch_defaults(&batch(), &defaults).unwrap();
    let card = BatchEntry {
        location: Some(place),
        ..entry(1)
    };
    // Fora de ordem: a lista vem pelo número.
    keep(&mut store, &ask(2, None, 1, card));
    let unread = BatchAsk {
        step: BatchStep::Unread,
        name: None,
        entry: None,
        ..ask(1, None, 0, entry(1))
    };
    keep(&mut store, &unread);
    let before = store.open_batch().unwrap();
    drop(store);
    let read = file.store().open_batch().unwrap();
    assert_eq!(read, before);
    let read = read.unwrap();
    assert_eq!(read.batch.defaults, defaults);
    let steps: Vec<_> = read.cards.iter().map(|card| (card.no, card.step)).collect();
    assert_eq!(steps, [(1, BatchStep::Unread), (2, BatchStep::In)]);
}

/// O texto gravado é contrato: a versão seguinte tem de ler este.
fn the_text_in_the_file(file: &File) {
    let mut store = file.store();
    let place = store.create_location("Caixa").unwrap().id;
    let defaults = BatchDefaults {
        location: Some(place.clone()),
        set: Some("s1".to_owned()),
        ..BatchDefaults::default()
    };
    store.start_batch(&batch(), &defaults).unwrap();
    let mut asked = ask(
        1,
        None,
        1,
        BatchEntry {
            location: Some(place.clone()),
            ..entry(1)
        },
    );
    asked.reading = BatchReading {
        why: "NearPrinting".to_owned(),
        by_choice: true,
        lang: Some("pt".to_owned()),
        maybe_foil: true,
        maybe_token: false,
        options: vec![("s1".to_owned(), "1".to_owned())],
        has_more: true,
    };
    keep(&mut store, &asked);
    let conn = store.into_connection();
    let text = |sql: &str| -> String { conn.query_row(sql, [], |row| row.get(0)).unwrap() };
    assert_eq!(
        text("SELECT defaults FROM scan_batches"),
        r#"{"condition":"NearMint","finish":null,"lang":null,"proxy":false,"no_promos":false,"set":"s1"}"#
    );
    assert_eq!(
        text("SELECT reading FROM scan_cards"),
        r#"{"why":"NearPrinting","by_choice":true,"lang":"pt","maybe_foil":true,"maybe_token":false,"options":[["s1","1"]],"has_more":true}"#
    );
    let entry = r#"{"name":"Opt","print":{"id":"00000000-0000-4000-8000-000000000001","oracle_id":"oracle-Opt","set":"s1","number":"1"},"finish":"Nonfoil","condition":"NearMint","proxy":false}"#;
    assert_eq!(text("SELECT entry FROM scan_cards"), entry);
    assert_eq!(text("SELECT auto FROM scan_cards"), entry);
    assert_eq!(text("SELECT location_id FROM scan_cards"), place.0);
}

fn a_card_enters_once(file: &File) {
    let mut store = started(file);
    put(&mut store, 1, 2);
    let asked = ask(1, None, 1, entry(1));
    let Kept::Done { card, written } = store.keep_batch_card(&batch(), &asked).unwrap() else {
        panic!("não gravou");
    };
    let written = written.unwrap();
    assert_eq!(written.changed[0].quantity, 3);
    assert_eq!(written.shelves.all.copies, 3);
    assert!(written.undo.is_none());
    assert_eq!((card.rev, card.copies), (1, 1));
    assert_eq!(card.auto, Some(entry(1)));
    // A segunda carta igual soma na mesma linha.
    keep(&mut store, &ask(2, None, 1, entry(1)));
    assert_eq!(lines(&store), ["4 s1"]);
    // Em outro local, abre outra.
    let place = store.create_location("Caixa").unwrap().id;
    let away = BatchEntry {
        location: Some(place.clone()),
        ..entry(1)
    };
    keep(&mut store, &ask(3, None, 1, away));
    assert_eq!(lines(&store), ["1 s1", "4 s1"]);
    // Sem edição também entra.
    let loose = BatchEntry {
        print: None,
        ..entry(1)
    };
    keep(&mut store, &ask(4, None, 1, loose));
    assert_eq!(lines(&store), ["1 s0", "1 s1", "4 s1"]);
}

fn a_question_leaves_the_collection_alone(file: &File) {
    let mut store = started(file);
    for (no, step) in [
        BatchStep::Ask,
        BatchStep::Twin,
        BatchStep::Unread,
        BatchStep::Same,
    ]
    .into_iter()
    .enumerate()
    {
        let asked = BatchAsk {
            step,
            is_auto: false,
            ..ask(u32::try_from(no).unwrap(), None, 0, entry(1))
        };
        let kept = store.keep_batch_card(&batch(), &asked).unwrap();
        let Kept::Done { card, written } = kept else {
            panic!("{kept:?}");
        };
        assert!(written.is_none() && card.auto.is_none());
        assert_eq!(
            card.entry,
            Some(entry(1)),
            "a carta conhecida fica guardada"
        );
    }
    assert_eq!(all(&store), []);
    // A resposta da pessoa: entra, e não conta como do leitor.
    let card = keep(&mut store, &ask(0, Some(1), 1, entry(2)));
    assert_eq!((card.rev, card.auto), (2, None));
    assert_eq!(lines(&store), ["1 s2"]);
}

/// A gravação foi, e a tela não soube: ela pede de novo, com o que tinha visto.
fn a_lost_answer(file: &File) {
    let mut store = started(file);
    let steps = [
        ask(1, None, 1, entry(1)),
        ask(1, Some(1), 1, entry(2)),
        ask(1, Some(2), 3, entry(2)),
        ask(1, Some(3), 0, entry(2)),
    ];
    for asked in steps {
        let first = keep(&mut store, &asked);
        let conn = store.into_connection();
        let before = dump(&conn);
        store = Store::new(conn).unwrap();
        let kept = store.keep_batch_card(&batch(), &asked).unwrap();
        let Kept::Done { card, written } = kept else {
            panic!("{kept:?}");
        };
        assert!(written.is_none());
        assert_eq!(*card, first);
        let conn = store.into_connection();
        assert_eq!(dump(&conn), before);
        store = Store::new(conn).unwrap();
    }
    assert_eq!(all(&store), []);
    // Outro pedido com o número velho não grava, e traz a carta como está.
    for stale in [None, Some(1), Some(9)] {
        let kept = store.keep_batch_card(&batch(), &ask(1, stale, 1, entry(3)));
        let Kept::Outdated { card: Some(card) } = kept.unwrap() else {
            panic!("aceitou {stale:?}");
        };
        assert_eq!(card.rev, 4);
    }
    // A tela que recomeça do número 1 não escreve por cima da carta que há.
    let kept = store.keep_batch_card(&batch(), &ask(7, Some(1), 1, entry(1)));
    assert_eq!(kept.unwrap(), Kept::Outdated { card: None });
}

fn correcting_a_card(file: &File) {
    let mut store = started(file);
    // Sozinha na linha, a linha muda e guarda o id.
    keep(&mut store, &ask(1, None, 1, entry(1)));
    let id = line(&store, 1).id;
    let card = keep(&mut store, &ask(1, Some(1), 1, entry(2)));
    assert_eq!(line(&store, 2).id, id);
    assert_eq!(card.auto, Some(entry(1)), "o que o leitor disse fica");
    // Com cópias que não são dela, só as dela mudam.
    put(&mut store, 2, 4);
    keep(&mut store, &ask(1, Some(2), 1, entry(3)));
    assert_eq!(lines(&store), ["1 s3", "4 s2"]);
    // Com as de outra carta da leva, também.
    keep(&mut store, &ask(2, None, 2, entry(3)));
    keep(&mut store, &ask(1, Some(3), 1, entry(1)));
    assert_eq!(lines(&store), ["1 s1", "2 s3", "4 s2"]);
    // Para a linha de outra: soma.
    keep(&mut store, &ask(2, Some(1), 2, entry(2)));
    assert_eq!(lines(&store), ["1 s1", "6 s2"]);
    // Corrige e muda a quantidade no mesmo pedido.
    keep(&mut store, &ask(2, Some(2), 3, entry(1)));
    assert_eq!(lines(&store), ["4 s1", "4 s2"]);
    keep(&mut store, &ask(2, Some(3), 1, entry(3)));
    assert_eq!(lines(&store), ["1 s1", "1 s3", "4 s2"]);
    for no in [1, 2] {
        assert!(!is_doubted(&mut store, no, if no == 1 { 1 } else { 3 }));
    }
    assert_eq!(lines(&store), ["4 s2"], "as que não são da leva ficam");
}

/// A pessoa mudou a linha de lugar e pôs etiqueta: a correção da edição não desfaz isso.
fn a_correction_keeps_what_the_person_changed(file: &File) {
    let mut store = started(file);
    let place = store.create_location("Caixa").unwrap().id;
    keep(&mut store, &ask(1, None, 1, entry(1)));
    let id = line(&store, 1).id;
    store
        .move_collection(std::slice::from_ref(&id), Some(&place))
        .unwrap();
    let ramp = TagKey("ramp".to_owned());
    let edit = TagEdit {
        put: vec![ramp.clone()],
        take: Vec::new(),
    };
    store
        .tag_collection(std::slice::from_ref(&id), &edit)
        .unwrap();
    store
        .set_for_trade(std::slice::from_ref(&id), true)
        .unwrap();
    keep(&mut store, &ask(1, Some(1), 1, entry(2)));
    let card = line(&store, 2);
    assert_eq!((card.id, card.location), (id, Some(place)));
    assert!(card.for_trade);
    assert_eq!(card.tags, [ramp]);
}

fn taking_a_card_back(file: &File) {
    let mut store = started(file);
    put(&mut store, 1, 2);
    keep(&mut store, &ask(1, None, 3, entry(1)));
    assert_eq!(lines(&store), ["5 s1"]);
    keep(&mut store, &ask(1, Some(1), 1, entry(1)));
    assert_eq!(lines(&store), ["3 s1"]);
    let card = keep(&mut store, &ask(1, Some(2), 0, entry(1)));
    assert_eq!((card.copies, card.step), (0, BatchStep::In));
    assert_eq!(lines(&store), ["2 s1"]);
    // Volta a pôr.
    keep(&mut store, &ask(1, Some(3), 1, entry(1)));
    assert_eq!(lines(&store), ["3 s1"]);
    // De volta a pergunta: as cópias saem.
    let back = BatchAsk {
        step: BatchStep::Ask,
        ..ask(1, Some(4), 0, entry(1))
    };
    keep(&mut store, &back);
    assert_eq!(lines(&store), ["2 s1"]);
}

fn what_does_not_make_sense(file: &File) {
    let mut store = started(file);
    let with = |change: &dyn Fn(&mut BatchAsk)| {
        let mut asked = ask(1, None, 1, entry(1));
        change(&mut asked);
        asked
    };
    let print = |change: &dyn Fn(&mut BatchPrint)| {
        with(&|asked| change(asked.entry.as_mut().unwrap().print.as_mut().unwrap()))
    };
    for (why, asked) in [
        ("cópias de uma pergunta", with(&|a| a.step = BatchStep::Ask)),
        ("resolvida sem carta", with(&|a| a.entry = None)),
        (
            "vizinha sem carta",
            with(&|a| (a.step, a.copies, a.entry) = (BatchStep::Twin, 0, None)),
        ),
        (
            "sem nome",
            with(&|a| a.entry.as_mut().unwrap().name = String::new()),
        ),
        ("sem id", print(&|print| print.id = String::new())),
        (
            "id que não é",
            print(&|print| print.id = String::from("s1-1")),
        ),
        (
            "sem a carta",
            print(&|print| print.oracle_id = String::new()),
        ),
    ] {
        let kept = store.keep_batch_card(&batch(), &asked);
        assert!(matches!(kept, Err(StoreError::Invalid(_))), "{why}");
    }
    let nowhere = BatchId("nenhuma".to_owned());
    let kept = store.keep_batch_card(&nowhere, &ask(1, None, 1, entry(1)));
    assert_eq!(kept, Err(StoreError::NotFound));
    // A soma que não cabe é erro, e não some com cópias.
    let id = put(&mut store, 1, 1);
    store.set_collection_quantity(&id, u32::MAX).unwrap();
    let kept = store.keep_batch_card(&batch(), &ask(1, None, 1, entry(1)));
    assert!(matches!(kept, Err(StoreError::Invalid(_))));
    keep(&mut store, &ask(1, None, 1, entry(2)));
    let kept = store.keep_batch_card(&batch(), &ask(1, Some(1), 1, entry(1)));
    assert!(matches!(kept, Err(StoreError::Invalid(_))));
    assert_eq!(lines(&store), ["1 s2", "4294967295 s1"]);
}

fn a_closed_batch(file: &File) {
    let mut store = started(file);
    keep(&mut store, &ask(1, None, 1, entry(1)));
    let by_hand = BatchAsk {
        is_auto: false,
        ..ask(2, None, 1, entry(2))
    };
    keep(&mut store, &by_hand);
    let closed = store.close_batch(&batch(), false).unwrap();
    assert!(closed.closed_at.is_some());
    // Fechar de novo não muda a hora, e pode dizer que conferiu.
    let again = store.close_batch(&batch(), true).unwrap();
    assert_eq!(again, closed);
    let read = store
        .start_batch(&batch(), &BatchDefaults::default())
        .unwrap()
        .read;
    let checked: Vec<_> = read
        .cards
        .iter()
        .map(|card| card.checked_at.is_some())
        .collect();
    assert_eq!(checked, [true, false], "só as que entraram sozinhas");

    let kept = store.keep_batch_card(&batch(), &ask(3, None, 1, entry(1)));
    assert_eq!(kept.unwrap(), Kept::Closed);
    let defaults = store.set_batch_defaults(&batch(), &BatchDefaults::default());
    assert!(matches!(defaults, Err(StoreError::Invalid(_))));
    // Corrigir e tirar ainda pode.
    let card = keep(&mut store, &ask(1, Some(1), 1, entry(3)));
    assert!(card.checked_at.is_some());
    keep(&mut store, &ask(2, Some(1), 0, entry(2)));
    assert_eq!(lines(&store), ["1 s3"]);
}

fn a_lost_place(file: &File) {
    let mut store = started(file);
    let (old, new) = (
        store.create_location("Caixa").unwrap().id,
        store.create_location("Pasta").unwrap().id,
    );
    let defaults = |place: &LocationId| BatchDefaults {
        location: Some(place.clone()),
        ..BatchDefaults::default()
    };
    let at = |place: &LocationId, print| BatchEntry {
        location: Some(place.clone()),
        ..entry(print)
    };
    store.set_batch_defaults(&batch(), &defaults(&old)).unwrap();
    keep(&mut store, &ask(1, None, 1, at(&old, 1)));
    store.delete_location(&old).unwrap();
    assert!(store.open_batch().unwrap().unwrap().batch.is_place_lost);
    // Nem para onde era, nem para outro lugar, até a pessoa dizer.
    for entry in [at(&old, 2), at(&new, 2), entry(2)] {
        let kept = store.keep_batch_card(&batch(), &ask(2, None, 1, entry));
        assert_eq!(kept.unwrap(), Kept::PlaceLost);
    }
    // A pergunta se guarda, e a que já entrou se corrige onde está.
    let question = BatchAsk {
        step: BatchStep::Ask,
        ..ask(3, None, 0, at(&old, 2))
    };
    keep(&mut store, &question);
    keep(&mut store, &ask(1, Some(1), 1, at(&old, 3)));
    assert_eq!(lines(&store), ["1 s3"]);
    let refused = store.set_batch_defaults(&batch(), &defaults(&old));
    assert_eq!(refused, Err(StoreError::NotFound));
    let batch_now = store.set_batch_defaults(&batch(), &defaults(&new)).unwrap();
    assert!(!batch_now.is_place_lost);
    // O destino novo não basta se a carta ainda diz o velho.
    let kept = store.keep_batch_card(&batch(), &ask(2, None, 1, at(&old, 2)));
    assert_eq!(kept.unwrap(), Kept::PlaceLost);
    keep(&mut store, &ask(2, None, 1, at(&new, 2)));
    assert_eq!(line(&store, 2).location, Some(new));
}

/// Cada caminho da coleção que tira, separa ou apaga cópias.
fn every_way_out_marks_the_line(file: &File) {
    type Way = (&'static str, fn(&mut Store, &CollectionCardId));
    let ways: [Way; 6] = [
        ("menos cópias", |store, id| {
            store.set_collection_quantity(id, 4).unwrap();
        }),
        ("mover algumas", |store, id| {
            let place = store.create_location("Caixa").unwrap().id;
            store
                .move_collection_copies(&[some(id, 1)], Some(&place))
                .unwrap();
        }),
        ("editar algumas", |store, id| {
            let edit = CopiesEdit {
                copies: some(id, 1),
                printing: None,
                finish: Some(CardFinish::Foil),
                condition: None,
                proxy: None,
                for_trade: None,
                tags: TagEdit {
                    put: Vec::new(),
                    take: Vec::new(),
                },
            };
            store.edit_collection_copies(&edit).unwrap();
        }),
        ("retirar para um deck", |store, _| {
            let card = CardRef {
                name: "Opt".to_owned(),
                oracle_id: None,
            };
            let asked = Withdrawal {
                card,
                printing_id: None,
                quantity: 1,
            };
            store.withdraw(&[asked], &Place::Everywhere, false).unwrap();
        }),
        ("excluir", |store, id| {
            store
                .remove_from_collection(std::slice::from_ref(id))
                .unwrap();
        }),
        ("esvaziar", |store, _| {
            store.clear_collection(&Place::Everywhere).unwrap();
        }),
    ];
    let mut store = started(file);
    for (no, (way, take)) in (1..).zip(ways) {
        store.clear_collection(&Place::Everywhere).unwrap();
        put(&mut store, 1, 4);
        keep(&mut store, &ask(no, None, 1, entry(1)));
        let id = line(&store, 1).id;
        take(&mut store, &id);
        // A linha que saiu inteira volta com o mesmo conteúdo, e não é a mesma.
        if matches!(way, "excluir" | "esvaziar") {
            put(&mut store, 1, 9);
            let kept = store.keep_batch_card(&batch(), &ask(no, Some(1), 0, entry(1)));
            assert_eq!(kept.unwrap(), Kept::LineGone, "{way}");
        } else {
            assert!(is_doubted(&mut store, no, 1), "{way}");
        }
        let is_marked = |store: Store| -> (Store, bool) {
            let conn = store.into_connection();
            let sql = "SELECT is_disturbed FROM scan_cards WHERE no = ?1";
            let marked = conn.query_row(sql, [no], |row| row.get(0)).unwrap();
            (Store::new(conn).unwrap(), marked)
        };
        let (back, marked) = is_marked(store);
        store = back;
        assert!(marked, "{way}");
        // O "sim" vale só para aquele pedido, e só tira o que é dela.
        let before: u32 = all(&store).iter().map(|card| card.quantity).sum();
        keep(&mut store, &anyway(ask(no, Some(1), 0, entry(1))));
        let after: u32 = all(&store).iter().map(|card| card.quantity).sum();
        let gone = u32::from(!matches!(way, "excluir" | "esvaziar"));
        assert_eq!(before - after, gone, "{way}");
    }
}

fn putting_more_marks_nothing(file: &File) {
    let mut store = started(file);
    keep(&mut store, &ask(1, None, 1, entry(1)));
    put(&mut store, 1, 3);
    let id = line(&store, 1).id;
    store.set_collection_quantity(&id, 6).unwrap();
    let place = store.create_location("Caixa").unwrap().id;
    store
        .move_collection_copies(&[some(&id, 6)], Some(&place))
        .unwrap();
    store
        .set_for_trade(std::slice::from_ref(&id), true)
        .unwrap();
    store.delete_location(&place).unwrap();
    assert!(!is_doubted(&mut store, 1, 1));
    assert_eq!(lines(&store), ["5 s1"]);
}

/// Junta a linha da impressão 1 na da 2, e essa na da 3.
fn merge_twice(store: &mut Store) {
    for (from, to) in [(1, 2), (2, 3)] {
        let id = line(store, from).id;
        change_print(store, &id, to);
    }
}

fn a_merge_marks_nothing(file: &File) {
    let mut store = started(file);
    keep(&mut store, &ask(1, None, 1, entry(1)));
    put(&mut store, 2, 2);
    keep(&mut store, &ask(2, None, 1, entry(3)));
    put(&mut store, 3, 4);
    merge_twice(&mut store);
    assert_eq!(lines(&store), ["8 s3"]);
    // A cópia sai da linha que ficou.
    assert!(!is_doubted(&mut store, 1, 1));
    assert_eq!(lines(&store), ["7 s3"]);
    assert!(!is_doubted(&mut store, 2, 3));
    assert_eq!(lines(&store), ["6 s3"]);
}

fn a_mark_survives_a_merge(file: &File) {
    let mut store = started(file);
    put(&mut store, 1, 2);
    keep(&mut store, &ask(1, None, 1, entry(1)));
    let id = line(&store, 1).id;
    store.set_collection_quantity(&id, 2).unwrap();
    put(&mut store, 2, 2);
    put(&mut store, 3, 2);
    keep(&mut store, &ask(2, None, 1, entry(3)));
    merge_twice(&mut store);
    assert!(is_doubted(&mut store, 1, 1));
    assert!(!is_doubted(&mut store, 2, 3), "a da outra origem não tinha");
}

fn taking_from_a_merged_line_marks_both(file: &File) {
    let mut store = started(file);
    for (no, is_split) in [(0, false), (10, true)] {
        store.clear_collection(&Place::Everywhere).unwrap();
        keep(&mut store, &ask(no + 1, None, 1, entry(1)));
        put(&mut store, 2, 2);
        keep(&mut store, &ask(no + 2, None, 1, entry(3)));
        merge_twice(&mut store);
        let id = line(&store, 3).id;
        if is_split {
            let place = store.create_location("Caixa").unwrap().id;
            store
                .move_collection_copies(&[some(&id, 1)], Some(&place))
                .unwrap();
        } else {
            store.set_collection_quantity(&id, 3).unwrap();
        }
        assert!(is_doubted(&mut store, no + 1, 1));
        assert!(is_doubted(&mut store, no + 2, 3));
    }
}

fn undoing_brings_the_line_back_with_the_mark(file: &File) {
    let mut store = started(file);
    put(&mut store, 1, 1);
    keep(&mut store, &ask(1, None, 1, entry(1)));
    // Desfazer a junção devolve a linha, e a carta continua sendo dela.
    let id = line(&store, 1).id;
    put(&mut store, 2, 1);
    let edit = CollectionEdit {
        card: id.clone(),
        printing: Some(known(2)),
        name: None,
        finish: None,
        condition: None,
    };
    let undo = store.edit_collection(&[edit]).unwrap().undo.unwrap();
    store.restore_collection(&undo).unwrap();
    assert_eq!(lines(&store), ["1 s2", "2 s1"]);
    // Desfazer a exclusão devolve as mesmas cópias, mas a marca fica: pergunta à toa, e não erra.
    let removed = store.remove_from_collection(&[id]).unwrap();
    store.restore_collection(&removed.undo.unwrap()).unwrap();
    assert!(is_doubted(&mut store, 1, 1));
    assert_eq!(lines(&store), ["1 s2", "2 s1"]);
}

/// A pessoa corrige na coleção, depois diz o mesmo na leva, e desfaz a primeira correção.
fn a_merge_undone_after_the_same_correction(file: &File) {
    let mut store = started(file);
    keep(&mut store, &ask(1, None, 1, entry(1)));
    put(&mut store, 2, 2);
    let edit = CollectionEdit {
        card: line(&store, 1).id,
        printing: Some(known(2)),
        name: None,
        finish: None,
        condition: None,
    };
    let undo = store.edit_collection(&[edit]).unwrap().undo.unwrap();
    let kept = store.keep_batch_card(&batch(), &ask(1, Some(1), 1, entry(2)));
    let Kept::Done { written: None, .. } = kept.unwrap() else {
        panic!("a coleção já estava assim");
    };
    store.restore_collection(&undo).unwrap();
    assert_eq!(lines(&store), ["1 s1", "2 s2"]);
    keep(&mut store, &ask(1, Some(2), 0, entry(2)));
    assert_eq!(lines(&store), ["2 s2"], "sai a da leva, e não a outra");
}

fn fewer_copies_than_the_batch_put(file: &File) {
    let mut store = started(file);
    for no in [1, 2] {
        keep(&mut store, &ask(no, None, 1, entry(1)));
    }
    let id = line(&store, 1).id;
    store.set_collection_quantity(&id, 1).unwrap();
    // A que sobrou vai com a carta 1. A 2 não a segue.
    keep(&mut store, &anyway(ask(1, Some(1), 1, entry(2))));
    let kept = store.keep_batch_card(&batch(), &ask(2, Some(1), 0, entry(1)));
    assert_eq!(kept.unwrap(), Kept::LineGone);
    // Ainda que nada tenha marcado, a conta que não fecha faz perguntar.
    for no in [3, 4] {
        keep(&mut store, &ask(no, None, 1, entry(3)));
    }
    let conn = store.into_connection();
    conn.execute(
        "UPDATE collection SET quantity = 1 WHERE quantity = 2 AND deleted_at IS NULL",
        [],
    )
    .unwrap();
    let mut store = Store::new(conn).unwrap();
    assert!(is_doubted(&mut store, 3, 3));
}

fn the_line_is_gone(file: &File) {
    let mut store = started(file);
    keep(&mut store, &ask(1, None, 2, entry(1)));
    let id = line(&store, 1).id;
    store.remove_from_collection(&[id]).unwrap();
    // A de mesmo conteúdo é de outra pessoa da casa: não se mexe nela.
    put(&mut store, 1, 5);
    for asked in [
        ask(1, Some(1), 0, entry(1)),
        ask(1, Some(1), 1, entry(1)),
        ask(1, Some(1), 2, entry(2)),
    ] {
        let kept = store.keep_batch_card(&batch(), &asked).unwrap();
        assert_eq!(kept, Kept::LineGone);
    }
    // Mesmo com o "sim", a correção não cria cópia. Só a mais que se pediu.
    let card = keep(&mut store, &anyway(ask(1, Some(1), 2, entry(2))));
    assert_eq!(card.copies, 0);
    assert_eq!(lines(&store), ["5 s1"]);
    let card = keep(&mut store, &ask(1, Some(2), 1, entry(2)));
    assert_eq!(card.copies, 1);
    assert_eq!(lines(&store), ["1 s2", "5 s1"]);
    // A linha com menos cópias do que a leva pôs: tira o que há.
    keep(&mut store, &ask(2, None, 3, entry(3)));
    let id = line(&store, 3).id;
    store.set_collection_quantity(&id, 1).unwrap();
    let card = keep(&mut store, &anyway(ask(2, Some(1), 3, entry(4))));
    assert_eq!(card.copies, 1);
    assert_eq!(lines(&store), ["1 s2", "1 s4", "5 s1"]);
}

fn a_failure_writes_nothing(file: &File) {
    let mut store = started(file);
    put(&mut store, 1, 2);
    keep(&mut store, &ask(1, None, 2, entry(1)));
    let mut failures = 0;
    for at in 1.. {
        let conn = store.into_connection();
        let before = dump(&conn);
        arm(&conn, at);
        store = Store::new(conn).unwrap();
        let kept = store.keep_batch_card(&batch(), &ask(1, Some(1), 1, entry(2)));
        let conn = store.into_connection();
        arm(&conn, 1_000);
        let after = dump(&conn);
        store = Store::new(conn).unwrap();
        if kept.is_ok() {
            break;
        }
        assert_eq!(after, before, "falha {at}");
        failures += 1;
    }
    assert!(failures >= 3, "{failures}");
    assert_eq!(lines(&store), ["1 s2", "2 s1"]);
}

/// Números sorteados sempre iguais.
struct Dice(u64);

impl Dice {
    fn below(&mut self, end: u32) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        u32::try_from((self.0 >> 33) % u64::from(end)).unwrap()
    }
}

fn copies(store: &Store) -> i64 {
    all(store).iter().map(|card| i64::from(card.quantity)).sum()
}

/// O que a pessoa faz na coleção no meio da leva. Devolve quantas cópias entraram.
fn disturb(store: &mut Store, dice: &mut Dice) -> i64 {
    let before = copies(store);
    let cards = all(store);
    let way = dice.below(7);
    if way == 0 || cards.is_empty() {
        let at = 1 + dice.below(4);
        put(store, at, 1 + dice.below(3));
        return copies(store) - before;
    }
    let card = &cards[usize::try_from(dice.below(u32::try_from(cards.len()).unwrap())).unwrap()];
    let part = 1 + dice.below(card.quantity);
    match way {
        1 => drop(store.set_collection_quantity(&card.id, part).unwrap()),
        2 => drop(
            store
                .remove_from_collection(std::slice::from_ref(&card.id))
                .unwrap(),
        ),
        3 | 4 => change_print(store, &card.id, 1 + dice.below(4)),
        5 => {
            let places = store.shelves().unwrap().locations;
            let to = places.first().map(|place| place.id.clone());
            let to = to.filter(|_| dice.below(2) == 0);
            store
                .move_collection_copies(&[some(&card.id, part)], to.as_ref())
                .unwrap();
        }
        _ => {
            let written = store.remove_from_collection(std::slice::from_ref(&card.id));
            store
                .restore_collection(&written.unwrap().undo.unwrap())
                .unwrap();
        }
    }
    copies(store) - before
}

/// Sem o "sim", o total muda exatamente o que a carta diz. Com ele, nunca sobe além disso.
fn any_order_of_things_keeps_the_count(file: &File) {
    let mut store = started(file);
    store.create_location("Caixa").unwrap();
    let mut dice = Dice(46);
    let (mut refused, mut kept_any) = (0, 0);
    for _ in 0..600 {
        if dice.below(3) == 0 {
            disturb(&mut store, &mut dice);
            continue;
        }
        let no = dice.below(6);
        let read = store.open_batch().unwrap().unwrap();
        let old = read.cards.into_iter().find(|card| card.no == no);
        let had = old.as_ref().map_or(0, |card| card.copies);
        let mut asked = ask(
            no,
            old.as_ref().map(|card| card.rev),
            dice.below(4),
            entry(1 + dice.below(4)),
        );
        asked.take_anyway = dice.below(4) == 0;
        let before = (copies(&store), lines(&store));
        let kept = store.keep_batch_card(&batch(), &asked).unwrap();
        let after = copies(&store);
        match kept {
            Kept::Done { card, .. } => {
                kept_any += 1;
                let moved = after - before.0;
                let said = i64::from(card.copies) - i64::from(had);
                assert!(card.copies <= asked.copies);
                if asked.take_anyway {
                    // A que já tinha saído por outro caminho não sai de novo.
                    assert!(moved >= said, "{moved} {said}");
                    assert!(moved <= i64::from(asked.copies.saturating_sub(had)));
                } else {
                    assert_eq!((moved, card.copies), (said, asked.copies));
                }
            }
            Kept::LineTouched { .. } | Kept::LineGone => {
                refused += 1;
                assert!(!asked.take_anyway);
                assert_eq!((after, lines(&store)), before);
            }
            other => panic!("{other:?}"),
        }
    }
    assert!(refused > 20 && kept_any > 100, "{refused} {kept_any}");
}
