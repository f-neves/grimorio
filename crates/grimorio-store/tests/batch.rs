//! Bateria da leva da câmera, igual no aparelho e no navegador.
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "num teste, o erro inesperado deve parar tudo"
)]

#[expect(dead_code, reason = "serve também aos outros testes do banco")]
mod common;

use std::collections::{BTreeMap, BTreeSet};

use common::{File, arm, battery, dump, printing};
use grimorio_core::batch::{
    AskWhat, BatchAsk, BatchAsking, BatchCard, BatchDefaults, BatchEntry, BatchId, BatchPrint,
    BatchReading, BatchSame, BatchStep, Kept, LineSeen,
};
use grimorio_core::collection::{
    CardRef, CollectionCard, CollectionCardId, CollectionEdit, CollectionWritten, CopiesEdit,
    LocationId, NewCollectionCard, Place, SomeCopies, Withdrawal,
};
use grimorio_core::csv::{CardCondition, CardFinish};
use grimorio_core::decks::Printing;
use grimorio_core::scan::{ProxyClue, ProxyMark, ProxySign};
use grimorio_core::search::LearnedPrinting;
use grimorio_core::storage::StoreError;
use grimorio_core::tags::{TagEdit, TagKey};
use grimorio_core::undo::CollectionUndo;
use grimorio_store::Store;
use rusqlite::Connection;
use rusqlite::limits::Limit;

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_dedicated_worker);

battery! {
    one_batch_at_a_time
    a_batch_survives_the_program
    the_text_in_the_file
    a_card_enters_once
    a_question_leaves_the_collection_alone
    the_same_card_keeps_its_question
    a_lost_answer
    the_reader_marks_a_proxy_later
    correcting_a_card
    a_correction_keeps_what_the_person_changed
    taking_a_card_back
    a_card_comes_back_as_the_line_was
    a_card_comes_back_once
    the_last_choice_wins_over_the_line
    a_card_comes_back_from_a_shared_line
    a_card_comes_back_without_what_is_gone
    proxies_are_never_lost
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
    a_merge_undone_after_the_copies_changed
    a_yes_that_takes_the_copies_of_another_card
    a_yes_for_a_line_that_changed
    more_copies_on_a_touched_line
    correcting_only_the_name
    the_print_asked_for_always_counts
    another_name_of_the_same_card_keeps_the_edition
    a_new_index_keeps_the_edition
    the_name_shown_is_of_the_card
    capitals_do_not_make_a_new_name
    a_raise_undone_after_the_copies_changed
    an_old_yes_when_the_doubt_is_over
    a_new_name_leaves_the_other_copies_alone
    a_yes_for_a_line_that_became_foil
    correcting_and_taking_keeps_the_tags
    a_question_solved_after_the_batch_lost_its_place
    a_failure_writes_nothing
    the_lines_that_are_gone
    a_batch_that_cannot_be_read
    a_failure_that_passes_is_not_unreadable
    left_out_without_knowing_the_card
    every_copy_that_leaves_is_of_the_batch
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
        take_anyway: None,
        as_it_was: false,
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

/// O que esta pergunta mostrou.
fn seen(kept: &Kept) -> LineSeen {
    match kept {
        Kept::LineTouched { line } => LineSeen::Here { line: line.clone() },
        Kept::LineGone => LineSeen::Gone,
        other => panic!("{other:?}"),
    }
}

/// A leva pergunta, e a pessoa diz sim ao que viu.
fn insist(store: &mut Store, ask: BatchAsk) -> BatchCard {
    let kept = store.keep_batch_card(&batch(), &ask).unwrap();
    let ask = BatchAsk {
        take_anyway: Some(seen(&kept)),
        ..ask
    };
    keep(store, &ask)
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
fn change_print(store: &mut Store, card: &CollectionCardId, to: u32) -> CollectionWritten {
    let edit = CollectionEdit {
        card: card.clone(),
        printing: Some(known(to)),
        name: None,
        finish: None,
        condition: None,
    };
    store.edit_collection(&[edit]).unwrap()
}

fn some(card: &CollectionCardId, quantity: u32) -> SomeCopies {
    SomeCopies {
        card: card.clone(),
        quantity,
    }
}

/// Tirar a carta `no` faz perguntar?
fn is_doubted(store: &mut Store, no: u32, at: u32) -> bool {
    is_doubted_with(store, no, entry(at))
}

fn is_doubted_with(store: &mut Store, no: u32, entry: BatchEntry) -> bool {
    let read = store.open_batch().unwrap().unwrap();
    let card = read.cards.into_iter().find(|card| card.no == no).unwrap();
    let kept = store.keep_batch_card(&batch(), &ask(no, Some(card.rev), 0, entry));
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
        is_finish_auto: false,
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
        maybe_langs: vec!["en".to_owned(), "pt".to_owned()],
        is_first_likely: true,
        maybe_foil: true,
        is_foil: true,
        maybe_token: false,
        options: vec![("s1".to_owned(), "1".to_owned())],
        has_more: true,
        proxy: None,
        is_proxy_chosen: true,
        defaults: Some(BatchDefaults::default()),
        asking: Some(BatchAsking {
            what: Some(AskWhat::Finish),
            finish: Some(CardFinish::Foil),
        }),
        against: vec![3, 5],
        unbroken_from: Some(2),
        same_as: Some(BatchSame {
            no: 4,
            name: Some("Opt".to_owned()),
            print: Some(("s1".to_owned(), "1".to_owned())),
        }),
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
        r#"{"why":"NearPrinting","by_choice":true,"lang":"pt","maybe_langs":["en","pt"],"is_first_likely":true,"maybe_foil":true,"is_foil":true,"maybe_token":false,"options":[["s1","1"]],"has_more":true,"is_proxy_chosen":true,"defaults":{"condition":"NearMint","finish":null,"lang":null,"proxy":false,"no_promos":false,"set":null},"asking":{"what":"Finish","finish":"Foil"},"against":[3,5],"unbroken_from":2,"same_as":{"no":4,"name":"Opt","print":["s1","1"]}}"#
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

/// "É a mesma" pode voltar a ser pergunta: a carta reabre como estava, e uma leitura que a versão
/// anterior gravou não a faz parecer mudada.
fn the_same_card_keeps_its_question(file: &File) {
    let mut store = started(file);
    let mut asked = BatchAsk {
        step: BatchStep::Same,
        is_auto: false,
        ..ask(2, None, 0, entry(1))
    };
    asked.reading = BatchReading {
        why: "TwinPrintings".to_owned(),
        asking: Some(BatchAsking {
            what: Some(AskWhat::Edition),
            finish: None,
        }),
        same_as: Some(BatchSame {
            no: 1,
            name: Some("Opt".to_owned()),
            print: None,
        }),
        ..BatchReading::default()
    };
    let kept = keep(&mut store, &asked);
    assert_eq!((kept.step, &kept.entry), (BatchStep::Same, &asked.entry));
    drop(store);
    let store = file.store();
    let read = store.open_batch().unwrap().unwrap().cards.remove(0);
    assert_eq!(read, kept);
    assert_eq!(read.reading, asked.reading);

    // O mesmo pedido não grava de novo, também sobre o texto da versão anterior.
    asked.seen = Some(1);
    let conn = store.into_connection();
    let changed = conn
        .execute(
            r#"UPDATE scan_cards SET reading = replace(reading, '"finish":null', '"finish":null,"repeats":2')"#,
            [],
        )
        .unwrap();
    assert_eq!(changed, 1);
    let old: String = conn
        .query_row("SELECT reading FROM scan_cards", [], |row| row.get(0))
        .unwrap();
    assert!(old.contains("repeats"), "{old}");
    let mut store = Store::new(conn).unwrap();
    assert_eq!(keep(&mut store, &asked), kept);

    // Volta a ser pergunta, com a resposta de antes desfeita.
    let again = BatchAsk {
        step: BatchStep::Ask,
        reading: BatchReading {
            same_as: None,
            against: vec![1],
            ..asked.reading.clone()
        },
        ..asked
    };
    let card = keep(&mut store, &again);
    assert_eq!((card.rev, card.step), (2, BatchStep::Ask));
    assert_eq!(card.reading, again.reading);
    assert_eq!(all(&store), []);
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

/// A marca que o leitor dá depois de a carta entrar é dele. A que a pessoa põe ou tira é correção.
fn the_reader_marks_a_proxy_later(file: &File) {
    let mut store = started(file);
    let marked = |no, seen, sign| {
        let mut asked = ask(no, seen, 1, entry(1));
        asked.entry.as_mut().unwrap().proxy = true;
        asked.reading.add_proxy(ProxyMark {
            set: "s1".to_owned(),
            number: "1".to_owned(),
            sign,
            clue: ProxyClue::Printed,
        });
        asked
    };
    let proxy = |entry: &Option<BatchEntry>| entry.as_ref().unwrap().proxy;
    keep(&mut store, &ask(1, None, 1, entry(1)));
    let asked = marked(1, Some(1), ProxySign::Certain);
    let card = keep(&mut store, &asked);
    assert!(proxy(&card.auto) && proxy(&card.entry));
    assert!(line(&store, 1).proxy);
    // O pedido repetido não grava de novo.
    let again = store.keep_batch_card(&batch(), &asked).unwrap();
    let Kept::Done { card, written } = again else {
        panic!("{again:?}");
    };
    assert_eq!((card.rev, written), (2, None));
    // A pessoa tira a marca: o erro é do leitor.
    let mut asked = marked(1, Some(2), ProxySign::Certain);
    asked.entry.as_mut().unwrap().proxy = false;
    let card = keep(&mut store, &asked);
    assert!(proxy(&card.auto) && !proxy(&card.entry));
    // E a põe de volta: já não há sinal novo.
    let card = keep(&mut store, &marked(1, Some(3), ProxySign::Certain));
    assert!(proxy(&card.auto) && proxy(&card.entry));
    // Só com a dúvida, quem marcou foi a pessoa.
    keep(&mut store, &ask(2, None, 1, entry(1)));
    let card = keep(&mut store, &marked(2, Some(1), ProxySign::Doubt));
    assert!(!proxy(&card.auto) && proxy(&card.entry));
    // O sinal certo que chega depois da mão dela não muda de quem é a marca.
    let card = keep(&mut store, &marked(2, Some(2), ProxySign::Certain));
    assert!(!proxy(&card.auto) && proxy(&card.entry));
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

/// O "Pôr de volta" como a tela o manda: com a carta que ela tinha.
fn back(no: u32, seen: u32, entry: BatchEntry) -> BatchAsk {
    BatchAsk {
        as_it_was: true,
        ..ask(no, Some(seen), 1, entry)
    }
}

fn only(store: &Store) -> CollectionCard {
    let [line] = &all(store)[..] else {
        panic!("{:?}", all(store));
    };
    line.clone()
}

/// A pessoa muda uma coisa da linha na coleção, desfaz a carta na leva e a põe de volta.
fn a_card_comes_back_as_the_line_was(file: &File) {
    type Change = fn(&mut Store, &CollectionCardId);
    let changes: [(&str, Change); 7] = [
        ("proxy", |store, id| {
            let ids = std::slice::from_ref(id);
            store.set_collection_proxy(ids, true).unwrap();
        }),
        ("condição", |store, id| {
            let edit = CollectionEdit {
                card: id.clone(),
                printing: None,
                name: None,
                finish: None,
                condition: Some(CardCondition::Damaged),
            };
            store.edit_collection(&[edit]).unwrap();
        }),
        ("local", |store, id| {
            let place = store.create_location("Pasta").unwrap().id;
            let copies = [some(id, 1)];
            store.move_collection_copies(&copies, Some(&place)).unwrap();
        }),
        ("acabamento", |store, id| {
            become_foil(store, id);
        }),
        ("edição", |store, id| {
            change_print(store, id, 2);
        }),
        ("troca", |store, id| {
            let ids = std::slice::from_ref(id);
            store.set_for_trade(ids, true).unwrap();
        }),
        ("etiquetas", |store, id| {
            tag(store, id, "ramp");
        }),
    ];
    let mut store = started(file);
    for (no, (what, change)) in (1..).zip(changes) {
        keep(&mut store, &ask(no, None, 1, entry(1)));
        let id = only(&store).id;
        change(&mut store, &id);
        let before = only(&store);
        let card = keep(&mut store, &ask(no, Some(1), 0, entry(1)));
        assert_eq!(all(&store), [], "{what}");
        assert_eq!(card.entry, Some(entry(1)), "{what}: a da leva não muda");
        // A leva reaberta no meio.
        store = Store::new(store.into_connection()).unwrap();
        let read = store.open_batch().unwrap().unwrap();
        assert_eq!(read.cards.last(), Some(&card), "{what}");

        let card = keep(&mut store, &back(no, 2, entry(1)));
        let after = CollectionCard {
            id: before.id.clone(),
            added_at: before.added_at,
            ..only(&store)
        };
        assert_eq!(after, before, "{what}");
        assert_eq!(card.was, None, "{what}");
        // O que veio da coleção não conta como correção do que o leitor deu.
        assert_eq!(card.auto, Some(entry(1)), "{what}");
        assert_eq!(card.told(), Some(&entry(1)), "{what}");
        assert_eq!(card.copies, 1, "{what}");
        // O que a pessoa corrige depois, na leva, conta.
        let mut fixed = card.entry.clone().unwrap();
        fixed.condition = CardCondition::HeavilyPlayed;
        let card = keep(&mut store, &ask(no, Some(3), 1, fixed));
        let told = BatchEntry {
            condition: CardCondition::HeavilyPlayed,
            ..entry(1)
        };
        assert_eq!(card.told(), Some(&told), "{what}");
        store.clear_collection(&Place::Everywhere).unwrap();
    }
}

/// A resposta de cada pedido se perde, e ele vem de novo.
fn a_card_comes_back_once(file: &File) {
    let mut store = started(file);
    keep(&mut store, &ask(1, None, 1, entry(1)));
    let id = only(&store).id;
    store.set_collection_proxy(&[id], true).unwrap();
    for asked in [ask(1, Some(1), 0, entry(1)), back(1, 2, entry(1))] {
        let first = keep(&mut store, &asked);
        let before = all(&store);
        let again = store.keep_batch_card(&batch(), &asked).unwrap();
        let Kept::Done { card, written } = again else {
            panic!("{again:?}");
        };
        assert_eq!((*card, written), (first, None));
        assert_eq!(all(&store), before);
    }
    assert!(only(&store).proxy);
    // A tela que já sabe que ela voltou, e manda a carta antiga, não a troca.
    let card = keep(&mut store, &back(1, 3, entry(1)));
    assert!(card.entry.unwrap().proxy && only(&store).proxy);
    assert_eq!(only(&store).quantity, 1);
    // O pedido velho, com a carta já noutro ponto, não vale.
    let kept = store.keep_batch_card(&batch(), &back(1, 2, entry(1)));
    assert!(matches!(kept, Ok(Kept::Outdated { .. })));
    // Sem nada guardado, vale a do pedido.
    let kept = keep(
        &mut store,
        &BatchAsk {
            seen: None,
            ..back(2, 0, entry(3))
        },
    );
    assert_eq!((kept.entry, kept.told), (Some(entry(3)), None));
}

/// O que a pessoa escolhe na leva depois de desfazer vale mais que a linha.
fn the_last_choice_wins_over_the_line(file: &File) {
    let mut store = started(file);
    keep(&mut store, &ask(1, None, 1, entry(1)));
    let id = only(&store).id;
    store
        .set_collection_proxy(std::slice::from_ref(&id), true)
        .unwrap();
    tag(&mut store, &id, "ramp");
    let card = keep(&mut store, &ask(1, Some(1), 0, entry(1)));
    let was = card.was.unwrap();
    assert!(was.entry.proxy);
    // Ela tira a marca com a carta ainda fora.
    let original = BatchEntry {
        proxy: false,
        ..was.entry
    };
    let card = keep(&mut store, &ask(1, Some(2), 0, original.clone()));
    // O mesmo pedido, com outra leitura, não perde a linha.
    let mut asked = ask(1, Some(3), 0, original.clone());
    asked.reading.against = vec![7];
    asked.as_it_was = true;
    assert_eq!(keep(&mut store, &asked).was, card.was);
    assert!(!card.was.as_ref().unwrap().entry.proxy);
    keep(&mut store, &back(1, 4, original.clone()));
    let line = only(&store);
    assert!(!line.proxy);
    assert_eq!(line.tags, [TagKey("ramp".to_owned())]);
    // A de outra carta entra sem o que era desta.
    keep(&mut store, &ask(1, Some(5), 0, original));
    let shock = BatchEntry {
        finish: CardFinish::Foil,
        ..named("Shock")
    };
    keep(&mut store, &ask(1, Some(6), 1, shock));
    assert_eq!(only(&store).tags, []);
}

fn a_card_comes_back_from_a_shared_line(file: &File) {
    let mut store = started(file);
    // A linha juntada: vale aquela em que as cópias estão.
    keep(&mut store, &ask(1, None, 1, entry(1)));
    let id = put(&mut store, 2, 3);
    store.set_for_trade(&[id], true).unwrap();
    let own = line(&store, 1).id;
    store
        .set_for_trade(std::slice::from_ref(&own), true)
        .unwrap();
    change_print(&mut store, &own, 2);
    assert_eq!(lines(&store), ["4 s2"]);
    keep(&mut store, &ask(1, Some(1), 0, entry(1)));
    assert_eq!(lines(&store), ["3 s2"]);
    keep(&mut store, &back(1, 2, entry(1)));
    assert_eq!(lines(&store), ["4 s2"]);
    assert!(only(&store).for_trade);
    // Com cópias de outra leitura, só as desta saem e voltam.
    keep(&mut store, &ask(2, None, 1, entry(3)));
    keep(&mut store, &ask(3, None, 1, entry(3)));
    let shared = line(&store, 3).id;
    store.set_collection_proxy(&[shared], true).unwrap();
    keep(&mut store, &ask(3, Some(1), 0, entry(3)));
    assert_eq!((line(&store, 3).quantity, line(&store, 3).proxy), (1, true));
    keep(&mut store, &back(3, 2, entry(3)));
    assert_eq!((line(&store, 3).quantity, line(&store, 3).proxy), (2, true));
}

fn a_card_comes_back_without_what_is_gone(file: &File) {
    let mut store = started(file);
    keep(&mut store, &ask(1, None, 1, entry(1)));
    let id = only(&store).id;
    let place = store.create_location("Pasta").unwrap().id;
    let key = store.create_tag("Combo", None).unwrap().tag.key;
    tag(&mut store, &id, &key.0);
    tag(&mut store, &id, "ramp");
    store
        .move_collection_copies(&[some(&id, 1)], Some(&place))
        .unwrap();
    keep(&mut store, &ask(1, Some(1), 0, entry(1)));
    store.delete_tag(&key).unwrap();
    store.delete_location(&place).unwrap();
    // Nunca um local inventado: a pessoa diz outro.
    let asked = back(1, 2, entry(1));
    let kept = store.keep_batch_card(&batch(), &asked).unwrap();
    assert_eq!(kept, Kept::PlaceLost);
    assert_eq!(all(&store), []);
    keep(&mut store, &ask(1, Some(2), 1, entry(1)));
    let line = only(&store);
    assert_eq!(
        (line.location, line.tags),
        (None, vec![TagKey("ramp".to_owned())])
    );
}

/// Toques sorteados em três cartas, cada uma numa linha: a marca de proxy é sempre a última que a
/// pessoa pôs, na coleção ou na leva.
fn proxies_are_never_lost(file: &File) {
    let mut store = started(file);
    let mut dice = Dice(61);
    // A marca, as cópias, e a carta que a tela tem.
    let mut cards = Vec::new();
    for no in 1..4 {
        let card = keep(&mut store, &ask(no, None, 1, entry(no)));
        cards.push((false, 1, card));
    }
    for step in 0..600 {
        let at = usize::try_from(dice.below(3)).unwrap();
        let (is_proxy, copies, card) = &mut cards[at];
        let no = card.no;
        let own = card.entry.clone().unwrap();
        let asked = match dice.below(4) {
            0 if *copies > 0 => {
                *is_proxy = !*is_proxy;
                let id = line(&store, no).id;
                store.set_collection_proxy(&[id], *is_proxy).unwrap();
                continue;
            }
            // Na leva, a partir do que a tela mostra.
            1 => {
                let shown = card.was.as_ref().map_or(own, |was| was.entry.clone());
                let is_shown_proxy = shown.proxy;
                let to = BatchEntry {
                    proxy: !is_shown_proxy,
                    ..shown
                };
                *is_proxy = to.proxy;
                ask(no, Some(card.rev), *copies, to)
            }
            _ if *copies > 0 => {
                *copies = 0;
                ask(no, Some(card.rev), 0, own)
            }
            _ => {
                *copies = 1;
                back(no, card.rev, own)
            }
        };
        *card = keep(&mut store, &asked);
        if dice.below(3) == 0 {
            assert_eq!(keep(&mut store, &asked), *card, "passo {step}");
        }
        if dice.below(5) == 0 {
            store = Store::new(store.into_connection()).unwrap();
        }
        let found = all(&store).into_iter();
        let found: Vec<_> = found
            .map(|line| (line.printing_id, line.quantity, line.proxy))
            .collect();
        for (at, (is_proxy, copies, card)) in (1..).zip(&cards) {
            let own = (Some(print_id(at)), 1, *is_proxy);
            assert_eq!(found.contains(&own), *copies > 0, "passo {step}: {card:?}");
            assert!(!card.auto.as_ref().unwrap().proxy);
        }
        let there = cards.iter().filter(|(_, copies, _)| *copies > 0);
        assert_eq!(found.len(), there.count());
    }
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
    assert!(closed > 0);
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
    // Nem para onde era, nem sem dizer onde. A que diz outro lugar não usa o padrão.
    for entry in [at(&old, 2), entry(2)] {
        let kept = store.keep_batch_card(&batch(), &ask(2, None, 1, entry));
        assert_eq!(kept.unwrap(), Kept::PlaceLost);
    }
    keep(&mut store, &ask(4, None, 1, at(&new, 4)));
    // A pergunta se guarda, e a que já entrou se corrige onde está.
    let question = BatchAsk {
        step: BatchStep::Ask,
        ..ask(3, None, 0, at(&old, 2))
    };
    keep(&mut store, &question);
    keep(&mut store, &ask(1, Some(1), 1, at(&old, 3)));
    assert_eq!(lines(&store), ["1 s3", "1 s4"]);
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
        insist(&mut store, ask(no, Some(1), 0, entry(1)));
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
    // Desfazer a junção devolve a linha, e a carta continua sendo dela. Pergunta, porque a leva
    // podia ter mexido na linha no meio.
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
    assert!(is_doubted(&mut store, 1, 1));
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
    insist(&mut store, ask(1, Some(2), 0, entry(2)));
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
    insist(&mut store, ask(1, Some(1), 1, entry(2)));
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
    // Mesmo com o "sim", a correção não cria cópia, e a carta fica como se pediu.
    let card = insist(&mut store, ask(1, Some(1), 2, entry(2)));
    assert_eq!(card.copies, 2);
    assert_eq!(lines(&store), ["5 s1"]);
    // Só a mais que se pede entra.
    let card = insist(&mut store, ask(1, Some(2), 3, entry(2)));
    assert_eq!(card.copies, 3);
    assert_eq!(lines(&store), ["1 s2", "5 s1"]);
    // Tirar tudo e pôr de novo põe todas.
    insist(&mut store, ask(1, Some(3), 0, entry(2)));
    assert_eq!(lines(&store), ["5 s1"]);
    let card = keep(&mut store, &ask(1, Some(4), 1, entry(2)));
    assert_eq!(card.copies, 1);
    assert_eq!(lines(&store), ["1 s2", "5 s1"]);
    // A linha com menos cópias do que a leva pôs: muda as que há.
    keep(&mut store, &ask(2, None, 3, entry(3)));
    let id = line(&store, 3).id;
    store.set_collection_quantity(&id, 1).unwrap();
    let card = insist(&mut store, ask(2, Some(1), 3, entry(4)));
    assert_eq!(card.copies, 3);
    assert_eq!(lines(&store), ["1 s2", "1 s4", "5 s1"]);
    // Ainda que a conta feche com cópias de fora.
    let added = put(&mut store, 4, 2);
    assert!(is_doubted(&mut store, 2, 4));
    store.set_collection_quantity(&added, 1).unwrap();
    // Já tem menos do que o pedido: não sai nenhuma.
    insist(&mut store, ask(2, Some(2), 2, entry(4)));
    assert_eq!(lines(&store), ["1 s2", "1 s4", "5 s1"]);
    insist(&mut store, ask(2, Some(3), 0, entry(4)));
    assert_eq!(lines(&store), ["1 s2", "5 s1"]);
}

/// A junção desfeita devolve uma cópia a cada linha, e a da leva pode ter ido para a outra.
fn a_merge_undone_after_the_copies_changed(file: &File) {
    let mut store = started(file);
    keep(&mut store, &ask(1, None, 1, entry(1)));
    put(&mut store, 2, 1);
    let id = line(&store, 1).id;
    let undo = change_print(&mut store, &id, 2).undo.unwrap();
    keep(&mut store, &ask(1, Some(1), 0, entry(1)));
    keep(&mut store, &ask(2, None, 1, entry(2)));
    store.restore_collection(&undo).unwrap();
    assert_eq!(lines(&store), ["1 s1", "1 s2"]);
    assert!(is_doubted(&mut store, 2, 2), "a de s2 é a antiga");
    assert_eq!(lines(&store), ["1 s1", "1 s2"]);
}

fn a_yes_that_takes_the_copies_of_another_card(file: &File) {
    let mut store = started(file);
    keep(&mut store, &ask(1, None, 2, entry(1)));
    let id = line(&store, 1).id;
    store.set_collection_quantity(&id, 1).unwrap();
    keep(&mut store, &ask(2, None, 2, entry(1)));
    insist(&mut store, ask(1, Some(1), 0, entry(1)));
    assert_eq!(lines(&store), ["1 s1"]);
    // A que chega depois faz a conta fechar, e não é da leva.
    put(&mut store, 1, 1);
    assert!(is_doubted(&mut store, 2, 1));
    assert_eq!(lines(&store), ["2 s1"]);
}

/// O "sim" vale para a linha e a quantidade que a pergunta mostrou.
fn a_yes_for_a_line_that_changed(file: &File) {
    let mut store = started(file);
    keep(&mut store, &ask(1, None, 2, entry(1)));
    let id = line(&store, 1).id;
    store.set_collection_quantity(&id, 1).unwrap();
    let asked = ask(1, Some(1), 0, entry(1));
    let shown = store.keep_batch_card(&batch(), &asked).unwrap();
    let yes = |shown: &Kept| BatchAsk {
        take_anyway: Some(seen(shown)),
        ..asked.clone()
    };
    // Mudou a quantidade.
    put(&mut store, 1, 2);
    let again = store.keep_batch_card(&batch(), &yes(&shown)).unwrap();
    assert!(matches!(&again, Kept::LineTouched { line } if line.quantity == 3));
    // Mudou a linha, com a mesma quantidade.
    let other = put(&mut store, 2, 1);
    store.set_collection_quantity(&id, 2).unwrap();
    change_print(&mut store, &id, 2);
    let merged = store.keep_batch_card(&batch(), &yes(&again)).unwrap();
    assert!(matches!(&merged, Kept::LineTouched { line } if line.id == other));
    assert_eq!(lines(&store), ["3 s2"]);
    // A linha sumiu, e depois voltou.
    let removed = store.remove_from_collection(&[other]).unwrap();
    let gone = store.keep_batch_card(&batch(), &yes(&merged)).unwrap();
    assert_eq!(gone, Kept::LineGone);
    store.restore_collection(&removed.undo.unwrap()).unwrap();
    let back = store.keep_batch_card(&batch(), &yes(&gone)).unwrap();
    assert_eq!(back, merged);
    assert_eq!(lines(&store), ["3 s2"]);
    done(store.keep_batch_card(&batch(), &yes(&back)).unwrap());
    assert_eq!(lines(&store), ["1 s2"]);
}

fn more_copies_on_a_touched_line(file: &File) {
    let mut store = started(file);
    keep(&mut store, &ask(1, None, 3, entry(1)));
    let id = line(&store, 1).id;
    store.set_collection_quantity(&id, 1).unwrap();
    let asked = ask(1, Some(1), 4, entry(1));
    let card = keep(&mut store, &asked);
    assert_eq!((card.copies, lines(&store)), (4, vec!["2 s1".to_owned()]));
    // Repetido, o pedido já está feito.
    assert_eq!(keep(&mut store, &asked), card);
    assert!(is_doubted(&mut store, 1, 1));
}

/// A carta sem edição.
fn named(name: &str) -> BatchEntry {
    BatchEntry {
        name: name.to_owned(),
        print: None,
        ..entry(1)
    }
}

fn foil(at: u32) -> BatchEntry {
    BatchEntry {
        finish: CardFinish::Foil,
        ..entry(at)
    }
}

fn become_foil(store: &mut Store, card: &CollectionCardId) -> CollectionWritten {
    let edit = CollectionEdit {
        card: card.clone(),
        printing: None,
        name: None,
        finish: Some(CardFinish::Foil),
        condition: None,
    };
    store.edit_collection(&[edit]).unwrap()
}

fn tag(store: &mut Store, card: &CollectionCardId, name: &str) -> CollectionWritten {
    let edit = TagEdit {
        put: vec![TagKey(name.to_owned())],
        take: Vec::new(),
    };
    store
        .tag_collection(std::slice::from_ref(card), &edit)
        .unwrap()
}

fn correcting_only_the_name(file: &File) {
    let mut store = started(file);
    // A edição que a pessoa escolheu era da carta errada.
    keep(&mut store, &ask(1, None, 1, named("Otp")));
    let id = all(&store)[0].id.clone();
    change_print(&mut store, &id, 7);
    keep(&mut store, &ask(1, Some(1), 1, named("Opt")));
    let card = &all(&store)[0];
    assert_eq!((&*card.name, &card.printing_id), ("Opt", &None));
    // Se ela já corrigiu também o nome, fica a edição que escolheu.
    keep(&mut store, &ask(2, None, 1, named("Shokc")));
    let cards = all(&store).into_iter();
    let id = cards
        .map(|card| (card.name, card.id))
        .find(|card| card.0 == "Shokc");
    let edit = CollectionEdit {
        card: id.unwrap().1,
        printing: Some(known(8)),
        name: Some("Shock".to_owned()),
        finish: None,
        condition: None,
    };
    store.edit_collection(&[edit]).unwrap();
    keep(&mut store, &ask(2, Some(1), 1, named("Shock")));
    let card = line(&store, 8);
    assert_eq!((&*card.name, card.quantity), ("Shock", 1));
}

/// A pessoa corrigiu o nome e a edição na coleção, e depois os dois na leva: vale a última.
fn the_print_asked_for_always_counts(file: &File) {
    let mut store = started(file);
    keep(&mut store, &ask(1, None, 1, entry(1)));
    let edit = CollectionEdit {
        card: line(&store, 1).id,
        printing: Some(known(8)),
        name: Some("Shock".to_owned()),
        finish: None,
        condition: None,
    };
    store.edit_collection(&[edit]).unwrap();
    let shock = BatchEntry {
        name: "Shock".to_owned(),
        ..entry(9)
    };
    keep(&mut store, &ask(1, Some(1), 1, shock));
    assert_eq!(lines(&store), ["1 s9"]);
    assert_eq!(&*line(&store, 9).name, "Shock");
}

/// A pessoa trocou a edição na coleção, e a correção da leva só muda o nome: "Golbez" e Syr Konrad são
/// a mesma carta.
fn another_name_of_the_same_card_keeps_the_edition(file: &File) {
    let mut store = started(file);
    let other = |name: &str, at: u32, oracle_id: &str| {
        let own = entry(at);
        BatchEntry {
            name: name.to_owned(),
            print: own.print.map(|print| BatchPrint {
                oracle_id: oracle_id.to_owned(),
                ..print
            }),
            ..own
        }
    };
    let shown = |store: &Store| {
        let card = only(store);
        let print = card.printing_id.unwrap();
        (card.name, print)
    };
    keep(&mut store, &ask(1, None, 1, entry(1)));
    let id = only(&store).id;
    change_print(&mut store, &id, 5);
    keep(
        &mut store,
        &ask(1, Some(1), 1, other("Optar", 1, "oracle-Opt")),
    );
    assert_eq!(shown(&store), ("Optar".to_owned(), print_id(5)));
    // O nome que ela escreveu também fica.
    let edit = CollectionEdit {
        card: id,
        printing: None,
        name: Some("Minha Opt".to_owned()),
        finish: None,
        condition: None,
    };
    store.edit_collection(&[edit]).unwrap();
    keep(&mut store, &ask(1, Some(2), 1, entry(1)));
    assert_eq!(shown(&store), ("Minha Opt".to_owned(), print_id(5)));
    // Com outra carta, a edição de lá era da errada.
    keep(
        &mut store,
        &ask(1, Some(3), 1, other("Shock", 9, "oracle-Shock")),
    );
    assert_eq!(shown(&store), ("Shock".to_owned(), print_id(9)));
    // Sem o id de um dos lados, só o nome diz.
    let id = only(&store).id;
    change_print(&mut store, &id, 5);
    keep(&mut store, &ask(1, Some(4), 1, named("Choque")));
    assert_eq!(only(&store).printing_id, None);
}

/// O índice novo trouxe outro `oracle_id`, outro código e outro número para a mesma impressão. A edição
/// que a pessoa escolheu na coleção fica.
fn a_new_index_keeps_the_edition(file: &File) {
    let mut store = started(file);
    let renewed = BatchEntry {
        print: Some(BatchPrint {
            id: print_id(1),
            oracle_id: "oracle-novo".to_owned(),
            set: "novo".to_owned(),
            number: "1a".to_owned(),
        }),
        ..entry(1)
    };
    keep(&mut store, &ask(1, None, 1, entry(1)));
    let id = only(&store).id;
    change_print(&mut store, &id, 5);
    keep(&mut store, &ask(1, Some(1), 2, renewed.clone()));
    assert_eq!(lines(&store), ["2 s5"]);
    // Ao tirar e pôr de volta, também.
    keep(&mut store, &ask(1, Some(2), 0, entry(1)));
    keep(&mut store, &back(1, 3, renewed));
    assert_eq!(lines(&store), ["1 s5"]);
}

/// A câmera grava o nome em inglês, e a linha mostra o da carta quando a ficha chega. O gravado não muda.
fn the_name_shown_is_of_the_card(file: &File) {
    let mut store = started(file);
    let sheet = || Printing {
        lang: "pt".to_owned(),
        printed_name: Some("Optar".to_owned()),
        ..known(1)
    };
    let names = |card: &CollectionCard| (card.name.clone(), card.shown_name().to_owned());
    let both = |saved: &str, shown: &str| (saved.to_owned(), shown.to_owned());
    keep(&mut store, &ask(1, None, 1, entry(1)));
    let id = only(&store).id;
    let before = names(&only(&store));
    assert_eq!(before, both("Opt", "Opt"));
    let more = store.set_collection_quantity(&id, 3).unwrap();
    let learned = LearnedPrinting {
        is_digital: false,
        printing: sheet(),
    };
    store.learn(&[learned], &[]).unwrap();
    assert_eq!(names(&only(&store)), both("Opt", "Optar"));
    // A ficha no meio não impede o desfazer.
    store.restore_collection(&more.undo.unwrap()).unwrap();
    let card = only(&store);
    assert_eq!((names(&card), card.quantity), (both("Opt", "Optar"), 1));
    store.clear_collection(&Place::Everywhere).unwrap();
    // A da busca já tem o nome impresso. Corrigida na leva para a inglesa, a cópia fica com o dela.
    let card = NewCollectionCard {
        name: "Optar".to_owned(),
        location: None,
        quantity: 1,
        finish: CardFinish::Nonfoil,
        condition: CardCondition::NearMint,
        proxy: false,
        for_trade: false,
        printing: Some(sheet()),
    };
    store.add_to_collection(&card).unwrap();
    keep(&mut store, &ask(2, None, 1, entry(1)));
    assert_eq!(names(&only(&store)), both("Optar", "Optar"));
    keep(&mut store, &ask(2, Some(1), 1, entry(5)));
    assert_eq!(names(&line(&store, 1)), both("Optar", "Optar"));
    assert_eq!(names(&line(&store, 5)), both("Opt", "Opt"));
}

fn capitals_do_not_make_a_new_name(file: &File) {
    let mut store = started(file);
    keep(&mut store, &ask(1, None, 1, named("opt")));
    let id = all(&store)[0].id.clone();
    change_print(&mut store, &id, 7);
    keep(&mut store, &ask(1, Some(1), 1, named("Opt")));
    keep(&mut store, &ask(1, Some(2), 1, named(" OPT ")));
    assert_eq!(lines(&store), ["1 s7"]);
}

/// Põe duas, sobra uma. Aumenta para três, tira a carta 1 e põe a 2. Desfaz o aumento.
fn undone_raise(store: &mut Store) {
    keep(store, &ask(1, None, 2, entry(1)));
    let id = line(store, 1).id;
    store.set_collection_quantity(&id, 1).unwrap();
    let raised = store.set_collection_quantity(&id, 3).unwrap();
    insist(store, ask(1, Some(1), 0, entry(1)));
    keep(store, &ask(2, None, 2, entry(1)));
    store.restore_collection(&raised.undo.unwrap()).unwrap();
    assert_eq!(lines(store), ["1 s1"]);
}

fn a_raise_undone_after_the_copies_changed(file: &File) {
    let mut store = started(file);
    undone_raise(&mut store);
    put(&mut store, 1, 1);
    assert!(is_doubted(&mut store, 2, 1));
    assert_eq!(lines(&store), ["2 s1"]);
}

/// A que chega com a pergunta aberta faz a conta fechar, e o "sim" era para uma cópia só.
fn an_old_yes_when_the_doubt_is_over(file: &File) {
    let mut store = started(file);
    undone_raise(&mut store);
    let asked = ask(2, Some(1), 0, entry(1));
    let shown = store.keep_batch_card(&batch(), &asked).unwrap();
    put(&mut store, 1, 1);
    // Ainda que nada estivesse marcado.
    let conn = store.into_connection();
    conn.execute("UPDATE scan_cards SET is_disturbed = 0", [])
        .unwrap();
    let mut store = Store::new(conn).unwrap();
    let yes = BatchAsk {
        take_anyway: Some(seen(&shown)),
        ..asked.clone()
    };
    let again = store.keep_batch_card(&batch(), &yes).unwrap();
    assert!(matches!(&again, Kept::LineTouched { line } if line.quantity == 2));
    assert_eq!(lines(&store), ["2 s1"]);
    // Nem para pôr mais, nem com a linha que se disse sumida.
    let more = BatchAsk {
        copies: 3,
        ..yes.clone()
    };
    assert_eq!(store.keep_batch_card(&batch(), &more).unwrap(), again);
    let gone = BatchAsk {
        take_anyway: Some(LineSeen::Gone),
        ..asked
    };
    assert_eq!(store.keep_batch_card(&batch(), &gone).unwrap(), again);
}

fn a_new_name_leaves_the_other_copies_alone(file: &File) {
    let mut store = started(file);
    put(&mut store, 1, 1);
    let old = line(&store, 1);
    keep(&mut store, &ask(1, None, 1, named("Opt")));
    let id = all(&store).into_iter().find(|card| card.id != old.id);
    change_print(&mut store, &id.unwrap().id, 1);
    assert_eq!(lines(&store), ["2 s1"]);
    keep(&mut store, &ask(1, Some(1), 1, named("Shock")));
    assert_eq!(line(&store, 1), old);
    let shock = all(&store).into_iter().find(|card| card.id != old.id);
    let shock = shock.unwrap();
    assert_eq!((&*shock.name, shock.printing_id), ("Shock", None));
    // Sem edição, "OPT" e "Opt" são a mesma linha, e a grafia dos outros não muda.
    keep(&mut store, &ask(1, Some(2), 0, named("Shock")));
    let theirs = NewCollectionCard {
        name: "Bolt".to_owned(),
        location: None,
        quantity: 1,
        finish: CardFinish::Nonfoil,
        condition: CardCondition::NearMint,
        proxy: false,
        for_trade: false,
        printing: None,
    };
    store.add_to_collection(&theirs).unwrap();
    keep(&mut store, &ask(2, None, 1, named("Bolt")));
    let before = all(&store);
    keep(&mut store, &ask(2, Some(1), 1, named("BOLT")));
    assert_eq!(all(&store), before);
}

fn a_yes_for_a_line_that_became_foil(file: &File) {
    let mut store = started(file);
    keep(&mut store, &ask(1, None, 2, entry(1)));
    let id = line(&store, 1).id;
    store.set_collection_quantity(&id, 1).unwrap();
    let asked = ask(1, Some(1), 0, entry(1));
    let mut shown = store.keep_batch_card(&batch(), &asked).unwrap();
    // O id e a quantidade são os mesmos.
    let place = store.create_location("Caixa").unwrap().id;
    for turn in 0..3 {
        match turn {
            0 => drop(become_foil(&mut store, &id)),
            1 => drop(tag(&mut store, &id, "ramp")),
            _ => drop(
                store
                    .move_collection(std::slice::from_ref(&id), Some(&place))
                    .unwrap(),
            ),
        }
        let yes = BatchAsk {
            take_anyway: Some(seen(&shown)),
            ..asked.clone()
        };
        let again = store.keep_batch_card(&batch(), &yes).unwrap();
        assert!(matches!(&again, Kept::LineTouched { line } if line.id == id));
        assert_ne!(again, shown);
        assert_eq!(lines(&store), ["1 s1"]);
        shown = again;
    }
}

fn correcting_and_taking_keeps_the_tags(file: &File) {
    let mut store = started(file);
    let theirs = put(&mut store, 1, 1);
    become_foil(&mut store, &theirs);
    tag(&mut store, &theirs, "draw");
    keep(&mut store, &ask(1, None, 2, entry(1)));
    let own = all(&store).into_iter().find(|card| card.id != theirs);
    let own = own.unwrap().id;
    tag(&mut store, &own, "ramp");
    keep(&mut store, &ask(1, Some(1), 1, foil(1)));
    let cards = all(&store);
    assert_eq!((cards.len(), cards[0].quantity), (1, 2));
    let mut tags = cards[0].tags.clone();
    tags.sort_unstable();
    assert_eq!(tags, [TagKey("draw".into()), TagKey("ramp".into())]);
    assert!(!is_doubted_with(&mut store, 1, foil(1)));
}

fn a_question_solved_after_the_batch_lost_its_place(file: &File) {
    let mut store = file.store();
    let (old, new) = (
        store.create_location("Caixa").unwrap().id,
        store.create_location("Pasta").unwrap().id,
    );
    let defaults = BatchDefaults {
        location: Some(old.clone()),
        ..BatchDefaults::default()
    };
    store.start_batch(&batch(), &defaults).unwrap();
    let at = |place: Option<&LocationId>| BatchEntry {
        location: place.cloned(),
        ..entry(1)
    };
    for no in [1, 2] {
        let question = BatchAsk {
            step: BatchStep::Ask,
            ..ask(no, None, 0, at(Some(&old)))
        };
        keep(&mut store, &question);
    }
    store.close_batch(&batch(), false).unwrap();
    store.delete_location(&old).unwrap();
    let kept = store.keep_batch_card(&batch(), &ask(1, Some(1), 1, at(Some(&old))));
    assert_eq!(kept.unwrap(), Kept::PlaceLost);
    keep(&mut store, &ask(1, Some(1), 1, at(Some(&new))));
    keep(&mut store, &ask(2, Some(1), 1, at(None)));
    let mut places: Vec<_> = all(&store).into_iter().map(|card| card.location).collect();
    places.sort_unstable();
    assert_eq!(places, [None, Some(new)]);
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

/// Ao abrir se sabe quais `keep` recusaria com `LineGone`, e só essas.
fn the_lines_that_are_gone(file: &File) {
    let mut store = started(file);
    for no in 1..=5 {
        keep(&mut store, &ask(no, None, 2, entry(no)));
    }
    let question = BatchAsk {
        step: BatchStep::Ask,
        ..ask(6, None, 0, entry(6))
    };
    keep(&mut store, &question);
    assert_eq!(store.open_batch().unwrap().unwrap().gone, [0; 0]);
    // A 1 saiu, a 2 se juntou à 3, a 4 perdeu uma cópia, e a 5 se juntou a uma que saiu.
    let gone = line(&store, 1).id;
    store.remove_from_collection(&[gone]).unwrap();
    let joined = line(&store, 2).id;
    change_print(&mut store, &joined, 3);
    let fewer = line(&store, 4).id;
    store.set_collection_quantity(&fewer, 1).unwrap();
    let last = put(&mut store, 7, 1);
    let joined = line(&store, 5).id;
    change_print(&mut store, &joined, 7);
    let left: Vec<_> = all(&store).into_iter().map(|card| card.id).collect();
    let last = if left.contains(&last) { last } else { joined };
    store.remove_from_collection(&[last]).unwrap();

    let read = store.open_batch().unwrap().unwrap();
    assert_eq!(read.gone, [1, 5]);
    for card in read.cards.iter().filter(|card| card.copies > 0) {
        let asked = ask(card.no, Some(card.rev), 0, entry(card.no));
        let kept = store.keep_batch_card(&batch(), &asked).unwrap();
        let is_gone = kept == Kept::LineGone;
        assert_eq!(
            is_gone,
            read.gone.contains(&card.no),
            "{}: {kept:?}",
            card.no
        );
    }
    // Vale também na que `start` devolve, e o "sim" que tira as cópias a tira da lista.
    let again = store.start_batch(&batch(), &BatchDefaults::default());
    assert_eq!(again.unwrap().read.gone, [1, 5]);
    insist(&mut store, ask(1, Some(1), 0, entry(1)));
    assert_eq!(store.open_batch().unwrap().unwrap().gone, [5]);
}

/// Uma carta estragada no meio, ou os padrões: a leva existe, não se lê e só fecha.
fn a_batch_that_cannot_be_read(file: &File) {
    let mut store = started(file);
    for no in 1..=3 {
        keep(&mut store, &ask(no, None, 1, entry(no)));
    }
    let lines_before = lines(&store);
    let mut conn = store.into_connection();
    let unreadable = StoreError::UnreadableBatch(batch());
    let other = BatchId("outra".to_owned());
    for (table, column, bad) in [
        ("scan_cards", "reading", "'{}'"),
        ("scan_cards", "entry", "'[1]'"),
        ("scan_cards", "auto", "'{\"name\":3}'"),
        ("scan_cards", "rev", "-1"),
        ("scan_cards", "no", "4294967296"),
        ("scan_batches", "defaults", "'{}'"),
    ] {
        let only = if table == "scan_cards" {
            "WHERE no = 2"
        } else {
            ""
        };
        conn.execute_batch(&format!("UPDATE {table} SET {column} = {bad} {only}"))
            .unwrap();
        let before = dump(&conn);
        let mut store = Store::new(conn).unwrap();
        assert_eq!(store.open_batch(), Err(unreadable.clone()), "{column}");
        // Começar não a fecha nem abre outra ao lado, com o id dela ou com um novo.
        for id in [&batch(), &other] {
            let started = store.start_batch(id, &BatchDefaults::default());
            assert_eq!(started, Err(unreadable.clone()), "{column}");
        }
        if column == "defaults" {
            let kept = store.keep_batch_card(&batch(), &ask(4, None, 1, entry(4)));
            assert_eq!(kept, Err(unreadable.clone()));
        } else if column != "no" {
            let kept = store.keep_batch_card(&batch(), &ask(2, Some(1), 0, entry(2)));
            assert_eq!(kept, Err(unreadable.clone()), "{column}");
        }
        conn = store.into_connection();
        assert_eq!(dump(&conn), before, "{column}: nada se gravou");

        let cards = |conn: &Connection| -> String {
            let all =
                "SELECT group_concat(no || reading || coalesce(entry, '') || coalesce(auto, '')
                         || rev || copies || line_id, char(10)) FROM scan_cards";
            conn.query_row(all, [], |row| row.get(0)).unwrap()
        };
        let kept = cards(&conn);
        let mut store = Store::new(conn).unwrap();
        let closed = store.close_batch(&batch(), false).unwrap();
        assert!(closed > 0);
        assert_eq!(
            store.close_batch(&batch(), false),
            Ok(closed),
            "a mesma hora"
        );
        assert_eq!(store.open_batch(), Ok(None));
        assert_eq!(lines(&store), lines_before, "{column}");
        let new = store.start_batch(&other, &BatchDefaults::default());
        assert!(!new.unwrap().is_other, "{column}");
        conn = store.into_connection();
        assert_eq!(cards(&conn), kept, "{column}: as cartas ficam");
        restore(&conn, table, column);
    }
}

/// Desfaz o estrago e reabre a leva, para o seguinte.
fn restore(conn: &Connection, table: &str, column: &str) {
    conn.execute_batch("DELETE FROM scan_batches WHERE id = 'outra'")
        .unwrap();
    let from = if table == "scan_cards" {
        "(SELECT {column} FROM scan_cards WHERE no = 1)"
    } else {
        ""
    };
    let good = match column {
        "no" => "2".to_owned(),
        "defaults" => {
            let text = serde_json::to_string(&BatchDefaults::default()).unwrap();
            format!("'{text}'")
        }
        _ => from.replace("{column}", column),
    };
    let only = if table == "scan_cards" {
        "WHERE no NOT IN (1, 3)"
    } else {
        ""
    };
    conn.execute_batch(&format!(
        "UPDATE {table} SET {column} = {good} {only};
         UPDATE scan_batches SET closed_at = NULL"
    ))
    .unwrap();
}

/// O SQLite falha de verdade no meio da leitura, por um limite dele, e depois volta a ler.
fn a_failure_that_passes_is_not_unreadable(file: &File) {
    let mut store = started(file);
    let mut long = ask(2, None, 1, entry(2));
    long.name = Some("Opt".repeat(2_000));
    keep(&mut store, &ask(1, None, 1, entry(1)));
    keep(&mut store, &long);
    let whole = store.open_batch().unwrap();
    let conn = store.into_connection();
    let most = conn.limit(Limit::SQLITE_LIMIT_LENGTH).unwrap();
    conn.set_limit(Limit::SQLITE_LIMIT_LENGTH, 5_000).unwrap();
    let mut store = Store::new(conn).unwrap();
    let is_passing = |error: Option<StoreError>| matches!(error, Some(StoreError::Failed(_)));
    assert!(is_passing(store.open_batch().err()));
    let started = store.start_batch(&BatchId("outra".to_owned()), &BatchDefaults::default());
    assert!(is_passing(started.err()));
    let conn = store.into_connection();
    conn.set_limit(Limit::SQLITE_LIMIT_LENGTH, most).unwrap();
    let store = Store::new(conn).unwrap();
    assert_eq!(store.open_batch().unwrap(), whole);
}

/// A ilegível que a pessoa deixa de fora, sem dizer que carta era.
fn left_out_without_knowing_the_card(file: &File) {
    let mut store = started(file);
    let unread = |seen, step| BatchAsk {
        step,
        name: None,
        entry: None,
        ..ask(1, seen, 0, entry(1))
    };
    keep(&mut store, &unread(None, BatchStep::Unread));
    let card = keep(&mut store, &unread(Some(1), BatchStep::In));
    assert_eq!(
        (card.step, card.copies, card.entry),
        (BatchStep::In, 0, None)
    );
    let read = store.open_batch().unwrap().unwrap();
    assert_eq!(read.cards.len(), 1);
    assert!(read.gone.is_empty() && lines(&store).is_empty());
    let with_copies = BatchAsk {
        copies: 1,
        ..unread(Some(2), BatchStep::In)
    };
    let kept = store.keep_batch_card(&batch(), &with_copies);
    assert!(matches!(kept, Err(StoreError::Invalid(_))));
    // A pessoa muda de ideia e diz a carta; depois a tira, sem a carta no pedido.
    keep(&mut store, &ask(1, Some(2), 2, entry(1)));
    assert_eq!(lines(&store), ["2 s1"]);
    keep(&mut store, &unread(Some(3), BatchStep::In));
    assert_eq!(all(&store).len(), 0);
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

/// De onde veio cada cópia: a carta da leva que a pôs, ou `None`. O número a distingue das outras.
type Origin = (Option<u32>, u32);
type Lines = BTreeMap<CollectionCardId, CollectionCard>;

fn numbers(store: &Store) -> Lines {
    let cards = all(store).into_iter();
    cards.map(|card| (card.id.clone(), card)).collect()
}

/// Uma gravação da pessoa, e as cópias das linhas dela antes.
struct Undoable {
    undo: CollectionUndo,
    was: BTreeMap<CollectionCardId, Vec<Origin>>,
    /// O número da primeira cópia que nasceu nela ou depois.
    first_new: u32,
}

/// As cópias de cada linha, seguidas uma a uma por fora do banco.
struct Shadow {
    lines: BTreeMap<CollectionCardId, Vec<Origin>>,
    next: u32,
    dice: Dice,
}

impl Shadow {
    fn born(&mut self, no: Option<u32>) -> Origin {
        self.next += 1;
        (no, self.next)
    }

    /// Os ids que mudaram de quantidade, e as quantidades de agora.
    fn changes(before: &Lines, after: &Lines) -> Vec<(CollectionCardId, u32, u32)> {
        let ids: BTreeSet<_> = before.keys().chain(after.keys()).collect();
        let count = |lines: &Lines, id| lines.get(id).map_or(0, |line| line.quantity);
        let all = ids
            .into_iter()
            .map(|id| (id.clone(), count(before, id), count(after, id)));
        all.filter(|(_, was, now)| was != now).collect()
    }

    /// Leva as cópias de uma linha a outra. `rank` diz quais saem antes, e `no`, de quem são as
    /// que faltarem. Devolve as que saíram.
    fn carry(
        &mut self,
        before: &Lines,
        after: &Lines,
        no: Option<u32>,
        rank: impl Fn(&mut Dice, Origin) -> u32,
    ) -> Vec<Origin> {
        let changes = Self::changes(before, after);
        let mut out = Vec::new();
        for (id, was, now) in &changes {
            let less = usize::try_from(was.saturating_sub(*now)).unwrap();
            let line = self.lines.entry(id.clone()).or_default();
            let mut ranked: Vec<_> = line
                .iter()
                .map(|copy| (rank(&mut self.dice, *copy), *copy))
                .collect();
            ranked.sort_unstable();
            out.extend(ranked.iter().take(less).map(|(_, copy)| *copy));
            *line = ranked.iter().skip(less).map(|(_, copy)| *copy).collect();
        }
        let mut moving = out.clone().into_iter();
        for (id, was, now) in &changes {
            for _ in *was..*now {
                let copy = moving.next().unwrap_or_else(|| self.born(no));
                self.lines.entry(id.clone()).or_default().push(copy);
            }
        }
        out
    }

    /// Desfazer devolve a cada linha as cópias que ela tinha. As que já não há dão lugar às que
    /// entraram depois.
    fn restore(&mut self, write: &Undoable, after: &Lines) {
        let mut pool: Vec<(CollectionCardId, Origin)> = Vec::new();
        for id in write.was.keys() {
            let here = self.lines.remove(id).unwrap_or_default();
            pool.extend(here.into_iter().map(|copy| (id.clone(), copy)));
        }
        // As que nasceram na gravação saem por último.
        pool.sort_by_key(|(_, copy)| copy.1 >= write.first_new && copy.0.is_none());
        let room = |id: &CollectionCardId| {
            usize::try_from(after.get(id).map_or(0, |line| line.quantity)).unwrap()
        };
        let mut back: BTreeMap<CollectionCardId, Vec<Origin>> = BTreeMap::new();
        for turn in 0..3 {
            for (id, was) in &write.was {
                let line = back.entry(id.clone()).or_default();
                while line.len() < room(id) {
                    let found = pool.iter().position(|(at, copy)| match turn {
                        0 => was.contains(copy),
                        1 => at == id,
                        _ => true,
                    });
                    let Some(found) = found else { break };
                    line.push(pool.remove(found).1);
                }
            }
        }
        for (id, was) in &write.was {
            let is_out = |copy: &Origin| !self.lines.values().flatten().any(|other| other == copy);
            let mut gone: Vec<_> = was.iter().copied().filter(is_out).collect();
            gone.retain(|copy| !back.values().flatten().any(|other| other == copy));
            let line = back.get_mut(id).unwrap();
            while line.len() < room(id) {
                line.push(gone.pop().unwrap());
            }
        }
        self.lines.append(&mut back);
    }

    fn check(&self, after: &Lines) {
        for (id, copies) in &self.lines {
            let count = after.get(id).map_or(0, |line| line.quantity);
            assert_eq!(copies.len(), usize::try_from(count).unwrap());
        }
        let count = |lines: &Lines| lines.values().map(|line| line.quantity).sum::<u32>();
        let all: usize = self.lines.values().map(Vec::len).sum();
        assert_eq!(all, usize::try_from(count(after)).unwrap());
    }

    /// Uma mudança da pessoa por fora da leva. As cópias que ela tira são sorteadas.
    fn person(&mut self, store: &mut Store, writes: &mut Vec<Undoable>, act: Option<Act>) {
        let before = numbers(store);
        let is_undoing = act.map_or_else(|| self.dice.below(2) == 0, |act| act == Act::Undo);
        if is_undoing && let Some(write) = writes.pop() {
            // Se algo mudou no meio, não se desfaz.
            if store.restore_collection(&write.undo).is_ok() {
                let after = numbers(store);
                self.restore(&write, &after);
                self.check(&after);
            }
            return;
        }
        let first_new = self.next + 1;
        let was = self.lines.clone();
        let written = change(store, &mut self.dice, act);
        let after = numbers(store);
        self.carry(&before, &after, None, |dice, _| dice.below(1_000));
        self.check(&after);
        let ids = Self::changes(&before, &after).into_iter();
        let was = ids.map(|(id, ..)| (id.clone(), was.get(&id).cloned().unwrap_or_default()));
        let was = was.collect();
        writes.extend(written.undo.map(|undo| Undoable {
            undo,
            was,
            first_new,
        }));
        if writes.len() > 3 {
            writes.remove(0);
        }
    }

    /// O que a leva gravou. Sem o "sim", só saem ou mudam cópias que a própria carta pôs. Com ele,
    /// só saem da linha que a pessoa viu.
    fn batch(&mut self, before: &Lines, after: &Lines, asked: &BatchAsk) {
        let no = asked.no;
        // Com o "sim", saem primeiro as dela, depois as da pessoa.
        let out = self.carry(before, after, Some(no), |_, copy| match copy.0 {
            Some(own) if own == no => 0,
            None => 1,
            Some(_) => 2,
        });
        self.check(after);
        let changes = Self::changes(before, after);
        let lost: Vec<_> = changes.iter().filter(|(_, was, now)| now < was).collect();
        // A linha que sumiu inteira, junto com outra que cresceu, levou as etiquetas.
        for (from, ..) in lost.iter().filter(|(.., now)| *now == 0) {
            let grown = changes.iter().find(|(_, was, now)| now > was);
            if let Some((to, ..)) = grown {
                let tags = &after[to].tags;
                assert!(before[from].tags.iter().all(|tag| tags.contains(tag)));
            }
        }
        let is_own = |copy: &Origin| copy.0 == Some(no);
        let print = asked.entry.as_ref().unwrap().print.as_ref();
        for (id, line) in after {
            let Some(old) = before.get(id) else { continue };
            let copies = self.lines.get_mut(id).unwrap();
            let is_kept = old.printing_id == line.printing_id
                && old.finish == line.finish
                && old.location == line.location
                && old.tags.iter().all(|tag| line.tags.contains(tag));
            // O nome da mesma impressão muda para todas.
            let is_named = old.name == line.name
                || print.is_some_and(|print| Some(&print.id) == line.printing_id.as_ref());
            if is_kept && is_named {
                continue;
            }
            match &asked.take_anyway {
                Some(LineSeen::Here { line: seen }) if seen.id == *id => {
                    for copy in copies {
                        copy.0 = Some(no);
                    }
                }
                _ => assert!(copies.iter().all(is_own), "carta {no}: {copies:?}"),
            }
        }
        if let Some(LineSeen::Here { line: seen }) = &asked.take_anyway {
            assert_eq!(before.get(&seen.id), Some(&**seen));
            assert!(lost.iter().all(|(id, ..)| *id == seen.id));
            // A pessoa disse que são desta carta as cópias que mudaram com ela.
            for copy in self.lines.values_mut().flatten() {
                if out.contains(copy) {
                    copy.0 = Some(no);
                }
            }
        } else {
            assert!(out.iter().all(is_own), "carta {no}: {out:?}");
        }
    }
}

/// Um passo já escolhido.
#[derive(Clone, Copy, PartialEq)]
enum Act {
    /// Mais uma cópia desta impressão.
    Put(u32),
    /// A linha da impressão 1 fica com uma cópia.
    Lower,
    /// A linha da impressão 1 se junta à da 2.
    Merge,
    /// Mais uma cópia foil dela.
    PutFoil,
    /// Ela fica com três cópias.
    Raise,
    /// Ela ganha uma etiqueta.
    Tag,
    /// A linha sem edição ganha a impressão 1.
    Choose,
    /// Desfaz a última mudança.
    Undo,
    /// A carta da leva, as cópias e qual é, por [`kind`]. A pessoa insiste, se a leva pergunta.
    Card(u32, u32, u32),
    /// O mesmo, e a linha vira foil com a pergunta na tela.
    CardThenFoil(u32, u32, u32),
}

/// As cartas do sorteio: duas impressões, a primeira também em foil, e duas sem edição.
fn kind(at: u32) -> BatchEntry {
    match at {
        3 => foil(1),
        4 => named("Opt"),
        5 => named("Shock"),
        print => entry(print),
    }
}

/// Caminhos em que já saiu cópia que não era da leva. O sorteio põe outros passos no meio.
const PATHS: [&[Act]; 8] = [
    &[],
    &[
        Act::Card(0, 1, 1),
        Act::Put(2),
        Act::Merge,
        Act::Card(0, 0, 1),
        Act::Card(1, 1, 2),
        Act::Undo,
        Act::Card(1, 0, 2),
    ],
    &[
        Act::Card(0, 2, 1),
        Act::Lower,
        Act::Card(1, 2, 1),
        Act::Card(0, 0, 1),
        Act::Put(1),
        Act::Card(1, 0, 1),
    ],
    &[
        Act::Card(0, 2, 1),
        Act::Lower,
        Act::Card(0, 2, 2),
        Act::Put(2),
        Act::Card(0, 0, 2),
    ],
    &[
        Act::Card(0, 2, 1),
        Act::Lower,
        Act::Raise,
        Act::Card(0, 0, 1),
        Act::Card(1, 2, 1),
        Act::Undo,
        Act::Put(1),
        Act::Card(1, 0, 1),
    ],
    &[
        Act::Put(1),
        Act::Card(0, 1, 4),
        Act::Choose,
        Act::Card(0, 1, 5),
    ],
    &[Act::Card(0, 2, 1), Act::Lower, Act::CardThenFoil(0, 0, 1)],
    &[
        Act::PutFoil,
        Act::Card(0, 2, 1),
        Act::Tag,
        Act::Card(0, 1, 3),
    ],
];

/// Poucas, para que as linhas se cruzem.
const PRINTS: u32 = 2;

/// O que a pessoa faz na coleção no meio da leva.
fn change(store: &mut Store, dice: &mut Dice, act: Option<Act>) -> CollectionWritten {
    let cards = all(store);
    let way = match act {
        Some(Act::Put(_) | Act::PutFoil) => 0,
        Some(Act::Lower) => 2,
        Some(Act::Merge) => 4,
        Some(Act::Choose) => 5,
        Some(Act::Raise) => 8,
        Some(Act::Tag) => 9,
        Some(Act::CardThenFoil(..)) => 10,
        _ => dice.below(11),
    };
    if way < 2 || cards.is_empty() {
        let print = match act {
            Some(Act::Put(print)) => print,
            Some(_) => 1,
            None => 1 + dice.below(PRINTS),
        };
        let is_foil = act.map_or_else(|| dice.below(4) == 0, |act| act == Act::PutFoil);
        let card = NewCollectionCard {
            name: "Opt".to_owned(),
            location: None,
            quantity: 1,
            finish: if is_foil {
                CardFinish::Foil
            } else {
                CardFinish::Nonfoil
            },
            condition: CardCondition::NearMint,
            proxy: false,
            for_trade: false,
            printing: Some(known(print)),
        };
        return store.add_to_collection(&card).unwrap();
    }
    // Os atos com nome são na impressão 1, comum. Escolher a edição é na que não tem.
    let wanted = (act != Some(Act::Choose)).then(|| print_id(1));
    let is_named = |card: &&CollectionCard| {
        act.is_some() && card.printing_id == wanted && card.finish == CardFinish::Nonfoil
    };
    let named = cards.iter().find(is_named);
    let any = usize::try_from(dice.below(u32::try_from(cards.len()).unwrap())).unwrap();
    let card = named.unwrap_or(&cards[any]);
    let part = if act.is_some() {
        1
    } else {
        1 + dice.below(card.quantity)
    };
    match way {
        2 => store.set_collection_quantity(&card.id, part).unwrap(),
        3 => store
            .remove_from_collection(std::slice::from_ref(&card.id))
            .unwrap(),
        4 => change_print(store, &card.id, 2),
        5 => change_print(store, &card.id, 1),
        8 => store.set_collection_quantity(&card.id, 3).unwrap(),
        9 => tag(store, &card.id, ["ramp", "draw"][any % 2]),
        10 => become_foil(store, &card.id),
        _ => {
            let places = store.shelves().unwrap().locations;
            let to = places.first().map(|place| place.id.clone());
            let to = to.filter(|_| dice.below(2) == 0);
            store
                .move_collection_copies(&[some(&card.id, part)], to.as_ref())
                .unwrap()
        }
    }
}

/// Quanto o total da coleção muda, quando a carta diz mudar tanto.
fn expected(asked: &BatchAsk, said: i64) -> i64 {
    match &asked.take_anyway {
        None => said,
        // O que a pessoa tirou por outro caminho não sai de novo, nem o que a carta continua tendo.
        Some(LineSeen::Here { line }) => {
            said.max(i64::from(asked.copies.min(line.quantity)) - i64::from(line.quantity))
        }
        Some(LineSeen::Gone) => said.max(0),
    }
}

/// Em qualquer sequência, a leva só tira ou muda sem perguntar as cópias que ela mesma pôs, e o
/// total muda exatamente o que a carta diz.
fn every_copy_that_leaves_is_of_the_batch(file: &File) {
    let mut store = started(file);
    store.create_location("Caixa").unwrap();
    let mut shadow = Shadow {
        lines: BTreeMap::new(),
        next: 0,
        dice: Dice(46),
    };
    let mut writes = Vec::new();
    let (mut refused, mut kept_any, mut insisted) = (0, 0, 0);
    let steps = if cfg!(target_arch = "wasm32") {
        900
    } else {
        3_000
    };
    let mut id = batch();
    let mut path = PATHS[0].iter().copied();
    for step in 0..steps {
        // Recomeça sempre: com poucas cópias os casos se cruzam, e nem tudo está marcado.
        if step % 15 == 0 {
            store.close_batch(&id, false).unwrap();
            store.clear_collection(&Place::Everywhere).unwrap();
            id = BatchId(format!("leva {step}"));
            store.start_batch(&id, &BatchDefaults::default()).unwrap();
            shadow.lines.clear();
            writes.clear();
            path = PATHS[step / 15 % PATHS.len()].iter().copied();
        }
        let act = (shadow.dice.below(5) > 0).then(|| path.next()).flatten();
        let planned = match act {
            Some(Act::Card(no, copies, at) | Act::CardThenFoil(no, copies, at)) => {
                Some((no, copies, at))
            }
            None if shadow.dice.below(2) == 0 => None,
            _ => {
                shadow.person(&mut store, &mut writes, act);
                continue;
            }
        };
        let no = planned.map_or_else(|| shadow.dice.below(3), |card| card.0);
        let read = store.open_batch().unwrap().unwrap();
        let old = read.cards.into_iter().find(|card| card.no == no);
        let had = old.as_ref().map_or(0, |card| card.copies);
        // A metade das vezes, sem corrigir a edição.
        let print = old.as_ref().and_then(|card| card.entry.clone());
        let print = print.filter(|_| shadow.dice.below(2) == 0);
        let mut asked = ask(
            no,
            old.as_ref().map(|card| card.rev),
            shadow.dice.below(3),
            print.unwrap_or_else(|| kind(1 + shadow.dice.below(5))),
        );
        if let Some((_, copies, print)) = planned {
            asked.copies = copies;
            asked.entry = Some(kind(print));
        }
        let mut before = numbers(&store);
        let mut kept = store.keep_batch_card(&id, &asked).unwrap();
        if !matches!(kept, Kept::Done { .. }) {
            refused += 1;
            assert_eq!(numbers(&store), before);
            if planned.is_none() && shadow.dice.below(2) == 0 {
                continue;
            }
            asked.take_anyway = Some(seen(&kept));
            // Às vezes a coleção muda com a pergunta na tela.
            let foil = act.filter(|act| matches!(act, Act::CardThenFoil(..)));
            if foil.is_some() || shadow.dice.below(4) == 0 {
                shadow.person(&mut store, &mut writes, foil);
            }
            before = numbers(&store);
            let shown = kept;
            kept = store.keep_batch_card(&id, &asked).unwrap();
            if !matches!(kept, Kept::Done { .. }) {
                assert_ne!(seen(&kept), seen(&shown), "o mesmo que se aceitou");
                assert_eq!(numbers(&store), before);
                continue;
            }
            insisted += 1;
        }
        kept_any += 1;
        assert_eq!(done(kept).copies, asked.copies);
        let after = numbers(&store);
        let count = |lines: &Lines| {
            lines
                .values()
                .map(|line| i64::from(line.quantity))
                .sum::<i64>()
        };
        let moved = count(&after) - count(&before);
        let said = i64::from(asked.copies) - i64::from(had);
        assert_eq!(moved, expected(&asked, said));
        shadow.batch(&before, &after, &asked);
    }
    assert!(
        refused > steps / 30 && kept_any > steps / 10 && insisted > steps / 60,
        "{refused} {kept_any} {insisted}"
    );
}
