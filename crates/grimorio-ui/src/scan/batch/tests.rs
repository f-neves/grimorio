use grimorio_core::{
    batch::{
        AskWhat, Batch as BankBatch, BatchAsk, BatchCard, BatchId, BatchRead, BatchStep, Kept,
        LineSeen,
    },
    collection::{CollectionCard, CollectionCardId, LocationId},
    csv::{CardCondition, CardFinish},
    scan::{
        CardNo, Decision, ModernFooter, Outcome, Print, PrintKind, PrintLang, PrintLook, ProxyClue,
        ProxyMark, ProxySign, ReadLang, Why,
    },
    storage::StoreError,
};

use super::{Answer, Batch, Block, Card, Doubt, Stuck, Unsaved, bank, choices, first_defaults};
use crate::scan::{CardState, Defaults, Entered, KeepWhy, KeptBatch, Out, card::printed_name};

pub(super) fn print(name: &str, number: &str) -> Print {
    Print {
        card: CardNo(1),
        oracle_id: name.to_owned(),
        name: name.to_owned(),
        // Como no Scryfall, a edição e o número dizem uma carta só.
        set: name.split(' ').next().unwrap_or(name).to_lowercase(),
        number: number.to_owned(),
        set_name: "Edição".to_owned(),
        released_at: "2009-07-17".to_owned(),
        kind: PrintKind::Regular,
        printed_set: "abc".to_owned(),
        printed_number: number.to_owned(),
        printed_total: None,
        has_token: false,
        has_named_token: false,
        titles: Vec::new(),
        has_english_pt: false,
        langs: vec![PrintLang {
            lang: "en".to_owned(),
            id: Some(format!("{name}-{number}")),
            finishes: vec![CardFinish::Nonfoil, CardFinish::Foil],
        }],
        finishes: vec![CardFinish::Nonfoil, CardFinish::Foil],
        look: PrintLook::default(),
        modern_footer: ModernFooter::Yes,
    }
}

/// O que o leitor diz do idioma quando nem o nome nem o rodapé dizem: o único que ela tem ou, se são
/// dois, nenhum, com os dois.
pub(super) fn unsaid(outcome: &Outcome) -> (Option<ReadLang>, Vec<String>) {
    let (Outcome::Enter(print) | Outcome::AskProxy(print)) = outcome else {
        return (None, Vec::new());
    };
    let has = |lang: &&str| print.langs.iter().any(|known| known.lang == **lang);
    let langs: Vec<_> = ["en", "pt"].into_iter().filter(has).collect();
    match langs[..] {
        [lang] => {
            let (lang, is_known) = (lang.to_owned(), true);
            (Some(ReadLang { lang, is_known }), Vec::new())
        }
        _ => (None, langs.into_iter().map(str::to_owned).collect()),
    }
}

fn decision(outcome: Outcome) -> Decision {
    let (lang, maybe_langs) = unsaid(&outcome);
    Decision {
        outcome,
        why: Why::FooterAndName,
        is_final: true,
        by_choice: false,
        is_first_likely: false,
        lang,
        maybe_langs,
        title: None,
        maybe_foil: false,
        is_foil: false,
        maybe_token: false,
        name_distance: Some(0),
        card: None,
        proxies: Vec::new(),
    }
}

fn enter(name: &str, number: &str) -> Decision {
    decision(Outcome::Enter(Box::new(print(name, number))))
}

fn doubt(name: &str) -> Decision {
    decision(Outcome::AskPrint {
        prints: vec![print(name, "146"), print(name, "149")],
        has_more: false,
    })
}

fn opened() -> Batch {
    let mut batch = Batch::default();
    batch.load(KeptBatch {
        id: leaf("leva"),
        defaults: first_defaults(),
        is_place_lost: false,
        cards: Vec::new(),
        gone: Vec::new(),
    });
    batch
}

fn leaf(id: &str) -> BatchId {
    BatchId(id.to_owned())
}

/// A carta que o banco teria depois deste pedido.
fn banked(ask: &BatchAsk, rev: u32) -> BatchCard {
    BatchCard {
        no: ask.no,
        rev,
        step: ask.step,
        name: ask.name.clone(),
        reading: ask.reading.clone(),
        entry: ask.entry.clone(),
        copies: ask.copies,
        auto: None,
        was: None,
        told: None,
        checked_at: None,
    }
}

fn outdated(card: BatchCard) -> Kept {
    let card = Some(Box::new(card));
    Kept::Outdated { card }
}

fn bank_batch(id: &str, defaults: &Defaults) -> BankBatch {
    BankBatch {
        id: leaf(id),
        opened_at: 0,
        closed_at: None,
        defaults: defaults.clone(),
        is_place_lost: false,
    }
}

fn bank_read(cards: Vec<BatchCard>, gone: Vec<u32>) -> BatchRead {
    let batch = bank_batch("leva", &first_defaults());
    BatchRead { batch, cards, gone }
}

/// O pedido entrou. Da carta que volta só interessa a conta.
fn done(rev: u32) -> Kept {
    let card = bank::ask(
        &Card {
            name: None,
            state: CardState::Unread,
            read: super::ReadMarks::default(),
            is_proxy_chosen: false,
            copies: 0,
            against: Vec::new(),
            same_as: None,
            defaults: first_defaults(),
        },
        sending(0),
    );
    Kept::Done {
        card: Box::new(banked(&card, rev)),
        written: None,
    }
}

fn sending(no: u32) -> bank::Sending {
    bank::Sending {
        no,
        seen: None,
        is_auto: false,
        take_anyway: None,
        as_it_was: false,
    }
}

fn next(ask: &BatchAsk) -> u32 {
    ask.seen.unwrap_or(0) + 1
}

/// A linha foi mexida por fora, e tem estas cópias.
fn touched(quantity: u32) -> Kept {
    Kept::LineTouched {
        line: Box::new(CollectionCard {
            id: CollectionCardId("linha".to_owned()),
            location: None,
            name: "Raposa".to_owned(),
            quantity,
            finish: CardFinish::Nonfoil,
            condition: CardCondition::NearMint,
            proxy: false,
            for_trade: false,
            oracle_id: None,
            printing_id: None,
            printing: None,
            added_at: 0,
            tags: Vec::new(),
        }),
    }
}

/// O índice: todas as impressões que a leva conhece.
fn index(batch: &Batch) -> Vec<Print> {
    let entries = batch.entries().iter();
    entries
        .flat_map(|entry| entry.prints().cloned().collect::<Vec<_>>())
        .collect()
}

fn wrote(batch: &mut Batch, no: u32, answer: Result<Kept, StoreError>) -> bool {
    let prints = index(batch);
    batch.wrote(no, answer, &prints)
}

/// O "sim" a quem mexeu na linha, com o que a pergunta mostra.
fn say_yes(batch: &mut Batch, no: u32) {
    let block = batch.get(no).and_then(|entry| entry.block.as_ref());
    let seen = block.and_then(Block::seen);
    let seen = seen.unwrap_or(LineSeen::Gone);
    batch.unblock(no, Some(&seen));
}

/// Manda tudo o que falta desta carta, e o banco aceita. Devolve as cópias de cada pedido.
fn save(batch: &mut Batch, no: u32) -> Vec<u32> {
    let mut sent = Vec::new();
    while let Some(ask) = batch.next_write(no) {
        sent.push(ask.copies);
        wrote(batch, no, Ok(done(next(&ask))));
    }
    sent
}

/// As fichas se pedem uma vez, depois da última gravação, e também se a leva já terminou.
#[test]
fn the_sheets_are_asked_once_after_the_last_write() {
    let mut batch = opened();
    assert!(!batch.take_sheets(), "nada foi à coleção");
    batch.decide(1, enter("Raposa", "146"));
    let ask = batch.next_write(1).expect("a gravação");
    batch.owe_sheets();
    assert!(!batch.take_sheets(), "ainda grava");
    wrote(&mut batch, 1, Ok(done(next(&ask))));
    let mut after = batch.following();
    for batch in [&mut batch, &mut after] {
        assert!(batch.take_sheets());
        assert!(!batch.take_sheets(), "uma vez só");
    }
}

/// A primeira que espera resposta, na ordem da leva.
fn asking(batch: &Batch) -> Option<u32> {
    let mut entries = batch.entries().iter();
    Some(entries.find(|entry| entry.asks())?.no)
}

fn asked(batch: &Batch, no: u32) -> Option<&AskWhat> {
    Some(&batch.get(no)?.question()?.asked)
}

/// Quantas leituras se respondem com esta, se o que se pergunta são as cópias.
fn repeats(batch: &Batch, no: u32) -> Option<usize> {
    batch.copies_asked(no).map(|copies| copies.seen.len())
}

/// Responde à pergunta das cópias em que esta está.
fn count(batch: &mut Batch, no: u32, copies: u32) {
    let asked = batch.copies_asked(no).expect("a pergunta das cópias");
    batch.count_copies(&asked.seen, copies);
}

/// Se esta leitura mudou com isso.
fn moved(batch: &mut Batch, reading: u32, act: impl FnOnce(&mut Batch)) -> Option<u32> {
    batch.take_touched();
    act(batch);
    let no = batch.base + reading;
    batch.take_touched().contains(&no).then_some(no)
}

fn decide(batch: &mut Batch, reading: u32, decision: Decision) -> Option<u32> {
    moved(batch, reading, |batch| batch.decide(reading, decision))
}

fn named(batch: &mut Batch, reading: u32, name: String) -> Option<u32> {
    moved(batch, reading, |batch| batch.named(reading, name, None))
}

fn gone(batch: &mut Batch, reading: u32) -> Option<u32> {
    moved(batch, reading, |batch| batch.gone(reading))
}

/// De qual ela é a mesma, se a pessoa disse que é.
fn same(batch: &Batch, no: u32) -> Option<u32> {
    let entry = batch.get(no)?;
    let is_same = matches!(entry.state, Some(CardState::Same(_)));
    is_same.then(|| Some(entry.same_as.as_ref()?.no)).flatten()
}

fn is_in(batch: &Batch, no: u32) -> bool {
    batch.get(no).is_some_and(|entry| entry.entered().is_some())
}

/// "Misturadas": toda carta pergunta o acabamento.
fn mixed(defaults: &mut Defaults) {
    (defaults.finish, defaults.is_finish_auto) = (None, false);
}

fn pick(batch: &mut Batch, no: u32, at: usize) {
    let options = batch
        .get(no)
        .and_then(|entry| entry.question())
        .map(|question| choices(question, &first_defaults()));
    let chosen = options.and_then(|options| options.into_iter().nth(at));
    let is_finish = asked(batch, no) == Some(&AskWhat::Finish);
    batch.pick(no, chosen.expect("a opção"), is_finish);
}

#[test]
fn a_sure_card_enters_once() {
    let mut batch = opened();
    batch.named(1, "Raposa".to_owned(), None);
    assert_eq!(decide(&mut batch, 1, enter("Raposa", "146")), Some(1));
    assert_eq!(save(&mut batch, 1), [1]);
    // A mesma resposta de novo, ou outra, não mexe na que entrou.
    assert_eq!(decide(&mut batch, 1, enter("Coruja", "12")), None);
    assert_eq!(save(&mut batch, 1), [0_u32; 0]);
    assert_eq!(batch.count(), 1);
}

#[test]
fn an_answer_that_may_still_change_is_not_used() {
    let mut batch = opened();
    let mut early = enter("Raposa", "146");
    early.is_final = false;
    assert_eq!(decide(&mut batch, 1, early), None);
    let current = batch.current();
    assert!(current.is_some_and(|entry| entry.state.is_none() && entry.name.is_none()));
}

#[test]
fn a_late_answer_goes_to_its_own_card() {
    let mut batch = opened();
    batch.named(1, "Raposa".to_owned(), None);
    batch.named(2, "Coruja".to_owned(), None);
    assert_eq!(decide(&mut batch, 1, enter("Raposa", "146")), Some(1));
    let current = batch
        .current()
        .map(|entry| (entry.no, entry.state.is_none()));
    assert_eq!(current, Some((2, true)));
    assert!(is_in(&batch, 1));
    // Até a de uma carta de que ainda não se tinha ouvido falar.
    let mut batch = opened();
    batch.named(2, "Coruja".to_owned(), None);
    batch.named(1, "Raposa".to_owned(), None);
    assert_eq!(batch.current().map(|entry| entry.no), Some(2));
}

#[test]
fn a_card_that_left_becomes_a_question_until_the_answer_comes() {
    let mut batch = opened();
    batch.named(1, "Raposa".to_owned(), None);
    assert_eq!(gone(&mut batch, 1), Some(1));
    assert_eq!(asking(&batch), Some(1));
    assert_eq!(decide(&mut batch, 1, enter("Raposa", "146")), Some(1));
    assert_eq!(asking(&batch), None);
    assert!(is_in(&batch, 1));
    // Respondida pela pessoa, a resposta atrasada não vale mais.
    batch.named(2, "Coruja".to_owned(), None);
    batch.gone(2);
    batch.drop_card(2, Out::Dropped);
    assert_eq!(decide(&mut batch, 2, enter("Coruja", "12")), None);
}

#[test]
fn what_waits_is_grouped_by_kind_in_the_order_of_the_batch() {
    let mut batch = opened();
    batch.decide(2, doubt("Raposa"));
    batch.decide(4, enter("Ponte", "201"));
    batch.decide(3, decision(Outcome::NoAnswer));
    batch.decide(1, doubt("Lobo"));
    let waiting = [(Doubt::Edition, 1), (Doubt::Edition, 2), (Doubt::Unread, 3)];
    assert_eq!(batch.waiting(), waiting);
    assert_eq!(save(&mut batch, 4), [1]);
    pick(&mut batch, 2, 1);
    assert_eq!(batch.waiting().len(), 2);
    assert_eq!(batch.place(3), Some((3, Some("Raposa".to_owned()))));
}

#[test]
fn the_same_card_twice_in_a_row_is_one_question() {
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    // Uma leitura sem nome entre as duas, como a da mão na frente, não as separa.
    batch.decide(2, decision(Outcome::NoAnswer));
    batch.named(3, "Raposa".to_owned(), None);
    batch.decide(3, enter("Raposa", "146"));
    assert_eq!(repeats(&batch, 3), Some(1));
    // As vezes seguintes só contam.
    for reading in [4, 5] {
        batch.named(reading, "Raposa".to_owned(), None);
        batch.decide(reading, enter("Raposa", "146"));
        batch.gone(reading);
        batch.decide(reading, enter("Raposa", "146"));
    }
    assert_eq!(repeats(&batch, 3), Some(3));
    // A pergunta, e a que não se leu.
    assert_eq!(batch.waiting().len(), 2);
    count(&mut batch, 3, 2);
    // Cada leitura guarda a sua resposta.
    let saved = [3, 4, 5].map(|no| save(&mut batch, no));
    assert_eq!(saved, [[1], [1], [0]]);
    assert_eq!(same(&batch, 5), Some(4));
    // Com outra carta no meio, é cópia nova.
    batch.decide(6, enter("Coruja", "12"));
    batch.decide(7, enter("Raposa", "146"));
    assert_eq!(save(&mut batch, 7), [1]);
    // A que era a mesma não separa: a seguinte se compara com a que entrou.
    batch.decide(8, enter("Raposa", "146"));
    count(&mut batch, 8, 0);
    batch.decide(9, enter("Raposa", "146"));
    assert_eq!(repeats(&batch, 9), Some(1));
    // A resposta que chega fora de ordem também se compara com a de depois.
    let mut batch = opened();
    batch.decide(2, enter("Raposa", "146"));
    batch.decide(1, enter("Raposa", "146"));
    assert!(is_in(&batch, 1));
    assert_eq!(repeats(&batch, 2), Some(1));
    // Se a de depois já entrou, a pergunta é da que ainda não.
    let mut batch = opened();
    batch.decide(2, enter("Raposa", "146"));
    save(&mut batch, 2);
    batch.decide(1, enter("Raposa", "146"));
    assert!(is_in(&batch, 2));
    assert_eq!((repeats(&batch, 1), repeats(&batch, 2)), (Some(1), None));
}

#[test]
fn nothing_enters_beside_the_same_name_without_an_edition() {
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    // Da segunda só o nome chegou, até agora.
    batch.named(2, "Raposa".to_owned(), None);
    batch.decide(3, enter("Raposa", "146"));
    assert_eq!(repeats(&batch, 3), Some(1));
    batch.decide(2, enter("Raposa", "146"));
    assert_eq!(repeats(&batch, 2), Some(2));
    assert_eq!(
        batch
            .entries()
            .iter()
            .filter(|one| one.entered().is_some())
            .count(),
        1
    );
    // Sem outra antes, a que esperava é a primeira, e a de depois é que é a repetida.
    let mut batch = opened();
    batch.named(1, "Raposa".to_owned(), None);
    batch.decide(2, enter("Raposa", "146"));
    assert_eq!(repeats(&batch, 2), Some(1));
    batch.decide(1, enter("Raposa", "146"));
    assert!(is_in(&batch, 1));
    // Ao lado de uma dúvida, também.
    let mut batch = opened();
    batch.decide(1, doubt("Raposa"));
    batch.decide(2, enter("Raposa", "146"));
    assert_eq!(repeats(&batch, 2), Some(1));
}

#[test]
fn a_doubt_after_the_same_name_may_be_the_same_card() {
    let mut batch = opened();
    batch.decide(1, doubt("Raposa"));
    batch.decide(2, doubt("Raposa"));
    batch.decide(3, doubt("Coruja"));
    let marked = [1, 2, 3].map(|no| batch.repeated(no).is_some());
    assert_eq!(marked, [false, true, false]);
}

#[test]
fn the_reader_counts_from_one() {
    let mut batch = opened();
    // A última de antes ficou sem leitura: o zero cairia nela.
    batch.decide(1, decision(Outcome::NoAnswer));
    save(&mut batch, 1);
    batch.start_count();
    assert_eq!(named(&mut batch, 0, "Coruja".to_owned()), None);
    assert_eq!(decide(&mut batch, 0, enter("Coruja", "12")), None);
    assert_eq!(gone(&mut batch, 0), None);
    assert_eq!(batch.entries().len(), 1);
    assert_eq!(decide(&mut batch, 1, enter("Coruja", "12")), Some(2));
}

#[test]
fn what_changes_during_a_write_goes_in_the_next() {
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    assert_eq!(batch.next_write(1).map(|ask| ask.copies), Some(1));
    batch.add_one(1);
    batch.add_one(1);
    assert!(batch.next_write(1).is_none(), "um pedido por vez");
    assert!(wrote(&mut batch, 1, Ok(done(1))));
    assert_eq!(save(&mut batch, 1), [3]);
    batch.undo(1);
    assert_eq!(save(&mut batch, 1), [0]);
    batch.redo(1);
    assert_eq!(save(&mut batch, 1), [1]);
}

#[test]
fn a_failure_is_told_and_can_be_repeated() {
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    batch.next_write(1);
    assert!(!wrote(&mut batch, 1, Err(StoreError::NoSpace)));
    let trouble = |batch: &Batch| batch.get(1).map(super::Entry::trouble);
    assert_eq!(trouble(&batch).as_deref(), Some("Não foi gravada."));
    assert_eq!(batch.problem_count(), 1);
    // Caiu sem dizer: repetir manda o mesmo pedido.
    let ask = batch.next_write(1);
    wrote(&mut batch, 1, Err(StoreError::Interrupted));
    assert_eq!(trouble(&batch).as_deref(), Some("Não sei se foi gravada."));
    assert_eq!(batch.next_write(1), ask);
    wrote(&mut batch, 1, Ok(done(1)));
    assert_eq!(batch.problem_count(), 0);
    batch.add_one(1);
    batch.next_write(1);
    wrote(&mut batch, 1, Err(StoreError::NoSpace));
    assert_eq!(
        trouble(&batch).as_deref(),
        Some("Ficou com 1 cópia, e não com 2.")
    );
}

#[test]
fn undoing_after_a_lost_answer_still_takes_it_out() {
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    let sent = batch.next_write(1).expect("o pedido");
    wrote(&mut batch, 1, Err(StoreError::Interrupted));
    batch.undo(1);
    // A que se perdeu tinha entrado: o banco diz a `rev` nova, e o desfazer vai de novo.
    let undo = batch.next_write(1).expect("o desfazer");
    assert_eq!((undo.seen, undo.copies), (None, 0));
    assert!(wrote(&mut batch, 1, Ok(outdated(banked(&sent, 1)))));
    assert_eq!(batch.next_write(1).map(|ask| ask.seen), Some(Some(1)));
    wrote(&mut batch, 1, Ok(done(2)));
    assert_eq!(batch.count(), 0);
}

#[test]
fn a_card_that_changed_elsewhere_is_shown_as_it_is() {
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    save(&mut batch, 1);
    batch.add_one(1);
    batch.add_one(1);
    let kept = batch.next_write(1).expect("a soma");
    batch.undo(1);
    assert!(!wrote(&mut batch, 1, Ok(outdated(banked(&kept, 5)))));
    let entry = batch.get(1).expect("a carta");
    assert!(entry.was_outdated() && entry.is_settled());
    assert_eq!(entry.copies, 3);
}

#[test]
fn a_line_changed_by_hand_asks_before_taking() {
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    save(&mut batch, 1);
    batch.undo(1);
    batch.next_write(1);
    wrote(&mut batch, 1, Ok(touched(2)));
    assert_eq!(asking(&batch), Some(1));
    let block = |batch: &Batch| match batch.get(1)?.block.as_ref()? {
        Block::Touched(line) => Some(line.quantity),
        _ => None,
    };
    assert_eq!(block(&batch), Some(2));
    assert!(batch.next_write(1).is_none());
    // Deixar como está.
    batch.unblock(1, None);
    assert_eq!((asking(&batch), batch.count()), (None, 1));
    assert!(batch.next_write(1).is_none());
    // Tirar assim mesmo, e só desta vez.
    batch.undo(1);
    batch.next_write(1);
    wrote(&mut batch, 1, Ok(Kept::LineGone));
    say_yes(&mut batch, 1);
    let ask = batch.next_write(1).expect("o pedido");
    assert!(ask.take_anyway.is_some());
    wrote(&mut batch, 1, Ok(done(2)));
    batch.redo(1);
    assert!(
        batch
            .next_write(1)
            .is_some_and(|ask| ask.take_anyway.is_none())
    );
}

#[test]
fn a_correction_keeps_the_copies_and_what_was_read() {
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    batch.add_one(1);
    save(&mut batch, 1);
    let mut other = batch.get(1).and_then(|entry| entry.entered()).cloned();
    let other = other.take().map(|mut other| {
        other.print = print("Raposa", "149");
        other
    });
    batch.pick(1, other.expect("a edição"), false);
    let ask = batch.next_write(1).expect("o pedido");
    assert_eq!(ask.copies, 2);
    let number = ask.entry.and_then(|entry| Some(entry.print?.number));
    assert_eq!(number.as_deref(), Some("149"));
}

#[test]
fn the_star_and_the_token_are_never_guessed() {
    let step = |maybe_foil, maybe_token, finishes: &[CardFinish]| {
        let mut batch = opened();
        let mut print = print("Raposa", "146");
        print.finishes = finishes.to_vec();
        let mut decision = decision(Outcome::Enter(Box::new(print)));
        decision.maybe_foil = maybe_foil;
        decision.maybe_token = maybe_token;
        batch.decide(1, decision);
        let entry = batch.get(1).expect("a carta");
        let finish = entry.entered().map(|entered| entered.finish);
        (asked(&batch, 1).copied(), finish)
    };
    let both = [CardFinish::Nonfoil, CardFinish::Foil];
    assert_eq!(step(true, false, &both).0, Some(AskWhat::Finish));
    assert_eq!(step(false, true, &both).0, Some(AskWhat::Token));
    assert_eq!(step(false, false, &both).1, Some(CardFinish::Nonfoil));
    // A que só existe em foil não tem o que perguntar.
    let foil = [CardFinish::Foil];
    assert_eq!(step(false, false, &foil).1, Some(CardFinish::Foil));
    assert_eq!(step(true, false, &foil).1, Some(CardFinish::Foil));
    let shiny = [CardFinish::Foil, CardFinish::Etched];
    assert_eq!(step(false, false, &shiny).0, Some(AskWhat::Finish));
}

#[test]
fn a_language_the_index_lacks_is_never_saved_in_silence() {
    let read = |lang: &str| {
        let mut batch = opened();
        let mut print = print("Raposa", "146");
        for (lang, id) in [("pt", Some("id")), ("es", None)] {
            print.langs.push(PrintLang {
                lang: lang.to_owned(),
                id: id.map(str::to_owned),
                finishes: Vec::new(),
            });
        }
        let mut decision = decision(Outcome::Enter(Box::new(print)));
        decision.lang = Some(ReadLang {
            lang: lang.to_owned(),
            is_known: true,
        });
        batch.decide(1, decision);
        let has_asked = asked(&batch, 1).is_some();
        if has_asked {
            pick(&mut batch, 1, 0);
        }
        let entered = batch.get(1).and_then(|entry| entry.entered());
        (has_asked, entered.and_then(|entered| entered.lang.clone()))
    };
    assert_eq!(read("pt"), (false, Some("pt".to_owned())));
    // O índice sabe que existe em espanhol, e não tem o id.
    assert_eq!(read("es"), (true, Some("en".to_owned())));
    assert_eq!(read("en"), (false, Some("en".to_owned())));
}

#[test]
fn the_star_read_with_a_doubt_asks_the_finish_after_the_edition() {
    let mut batch = opened();
    let mut starred = doubt("Raposa");
    starred.maybe_foil = true;
    batch.decide(1, starred);
    pick(&mut batch, 1, 1);
    assert_eq!(asked(&batch, 1), Some(&AskWhat::Finish));
    assert_eq!(asking(&batch), Some(1));
    pick(&mut batch, 1, 1);
    let entered = batch.get(1).and_then(|entry| entry.entered());
    let entered = entered.map(|entered| (&*entered.print.number, entered.finish));
    assert_eq!(entered, Some(("149", CardFinish::Foil)));
}

#[test]
fn another_edition_asks_the_finish_again() {
    let mut batch = opened();
    let mut starred = enter("Raposa", "146");
    starred.maybe_foil = true;
    batch.decide(1, starred);
    let other = |finishes: &[CardFinish]| {
        let mut print = print("Raposa", "149");
        print.finishes = finishes.to_vec();
        let question = super::question(AskWhat::Edition, vec![print]);
        choices(&question, &first_defaults()).remove(0)
    };
    // A estrela lida vale para a edição que a pessoa escolheu.
    batch.pick(1, other(&[CardFinish::Nonfoil, CardFinish::Foil]), false);
    assert_eq!(asked(&batch, 1), Some(&AskWhat::Finish));
    pick(&mut batch, 1, 1);
    let finish = batch.get(1).and_then(|entry| entry.entered());
    assert_eq!(finish.map(|entered| entered.finish), Some(CardFinish::Foil));
    // Sem a comum, não há acabamento que se suponha.
    batch.decide(2, doubt("Coruja"));
    batch.pick(2, other(&[CardFinish::Foil, CardFinish::Etched]), false);
    assert_eq!(asked(&batch, 2), Some(&AskWhat::Finish));
}

#[test]
fn a_card_that_was_not_read_may_be_read_later() {
    let mut batch = opened();
    batch.decide(1, decision(Outcome::NoAnswer));
    let state = batch.current().and_then(|entry| entry.state.as_ref());
    assert_eq!(state, Some(&CardState::Unread));
    // A mesma resposta a cada quadro não se grava nem se diz de novo.
    assert_eq!(decide(&mut batch, 1, decision(Outcome::NoAnswer)), None);
    assert_eq!(decide(&mut batch, 1, enter("Raposa", "146")), Some(1));
    assert_eq!(save(&mut batch, 1), [1]);
}

#[test]
fn the_batch_comes_back_from_the_bank_and_counts_on() {
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    save(&mut batch, 1);
    batch.decide(5, doubt("Coruja"));
    save(&mut batch, 5);
    let mut batch = reopened(&batch);
    assert_eq!((batch.count(), asking(&batch)), (1, Some(5)));
    assert!(!batch.can_finish());
    // A primeira do leitor é a sexta da leva.
    batch.decide(1, enter("Lobo", "88"));
    assert_eq!(batch.next_write(6).map(|ask| ask.seen), Some(None));
}

#[test]
fn a_batch_ends_only_with_everything_answered_and_saved() {
    let mut batch = opened();
    assert!(!batch.can_finish());
    batch.decide(1, enter("Raposa", "146"));
    assert!(!batch.can_finish());
    save(&mut batch, 1);
    assert!(batch.can_finish());
    batch.named(2, "Coruja".to_owned(), None);
    assert!(!batch.can_finish());
    batch.take_touched();
    batch.leave();
    assert_eq!(batch.take_touched(), [2]);
    batch.drop_card(2, Out::Dropped);
    save(&mut batch, 2);
    assert!(batch.can_finish());
}

fn in_lang(mut decision: Decision, lang: &str) -> Decision {
    if let Outcome::Enter(print) = &mut decision.outcome {
        print.langs = ["en", "pt"]
            .map(|lang| PrintLang {
                lang: lang.to_owned(),
                id: Some(lang.to_owned()),
                finishes: Vec::new(),
            })
            .into();
    }
    decision.maybe_langs = Vec::new();
    decision.lang = Some(ReadLang {
        lang: lang.to_owned(),
        is_known: true,
    });
    decision
}

#[test]
fn a_repeat_in_another_language_is_its_own_question() {
    let mut batch = opened();
    batch.decide(1, in_lang(enter("Raposa", "146"), "en"));
    batch.decide(2, in_lang(enter("Raposa", "146"), "en"));
    assert_eq!(
        decide(&mut batch, 3, in_lang(enter("Raposa", "146"), "pt")),
        Some(3)
    );
    count(&mut batch, 2, 1);
    count(&mut batch, 3, 1);
    let lang = |no| batch.get(no)?.entered()?.lang.clone();
    assert_eq!(
        [lang(2), lang(3)],
        ["en", "pt"].map(|lang| Some(lang.to_owned()))
    );
    // Sem o idioma lido, vale o inglês, que é o que entraria.
    assert_eq!(decide(&mut batch, 5, enter("Coruja", "12")), Some(5));
    assert_eq!(
        decide(&mut batch, 6, in_lang(enter("Coruja", "12"), "en")),
        Some(6)
    );
    batch.decide(7, enter("Coruja", "12"));
    assert_eq!(repeats(&batch, 7), Some(2));
}

#[test]
fn nothing_is_settled_with_a_write_on_the_way() {
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    save(&mut batch, 1);
    batch.undo(1);
    let ask = batch.next_write(1).expect("a retirada");
    batch.redo(1);
    assert!(batch.get(1).is_some_and(|entry| !entry.is_settled()));
    assert!(!batch.can_finish());
    assert!(wrote(&mut batch, 1, Ok(done(next(&ask)))));
    assert_eq!(save(&mut batch, 1), [1]);
    assert!(batch.can_finish());
}

#[test]
fn the_permission_to_take_is_for_one_request() {
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    save(&mut batch, 1);
    let answers = [
        Ok(touched(5)),
        Ok(Kept::LineGone),
        Err(StoreError::Interrupted),
        Err(StoreError::NoSpace),
    ];
    for answer in answers {
        batch.undo(1);
        let ask = batch.next_write(1).expect("a retirada");
        assert!(ask.take_anyway.is_none());
        wrote(&mut batch, 1, Ok(touched(5)));
        say_yes(&mut batch, 1);
        assert!(
            batch
                .next_write(1)
                .is_some_and(|ask| ask.take_anyway.is_some())
        );
        wrote(&mut batch, 1, answer);
        batch.unblock(1, None);
        batch.redo(1);
        while let Some(ask) = batch.next_write(1) {
            assert!(ask.take_anyway.is_none());
            wrote(&mut batch, 1, Ok(done(next(&ask))));
        }
    }
    // A que acabou não precisando de pedido nenhum também a gasta.
    batch.undo(1);
    let _ = batch.next_write(1);
    wrote(&mut batch, 1, Ok(touched(5)));
    batch.redo(1);
    say_yes(&mut batch, 1);
    assert!(batch.next_write(1).is_none());
    batch.undo(1);
    assert!(
        batch
            .next_write(1)
            .is_some_and(|ask| ask.take_anyway.is_none())
    );
}

#[test]
fn an_old_end_does_not_touch_the_new_batch() {
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    save(&mut batch, 1);
    assert_eq!(batch.begin_end().as_ref(), Some(&leaf("leva")));
    // Um pedido só, e a falha deixa a leva como estava.
    assert_eq!(batch.begin_end(), None);
    assert!(!batch.ended(&leaf("leva"), Err(StoreError::NoSpace)));
    assert_eq!(batch.end_error(), Some(&StoreError::NoSpace));
    assert_eq!(batch.count(), 1);
    assert!(batch.begin_end().is_some());
    assert!(batch.ended(&leaf("leva"), Ok(())));
    batch.load(KeptBatch {
        id: leaf("outra"),
        defaults: first_defaults(),
        is_place_lost: false,
        cards: Vec::new(),
        gone: Vec::new(),
    });
    batch.decide(1, enter("Coruja", "12"));
    assert!(!batch.ended(&leaf("leva"), Ok(())));
    assert!(is_in(&batch, 1));
}

#[test]
fn the_same_edition_chosen_again_still_asks_the_finish() {
    let mut batch = opened();
    let mut read = enter("Raposa", "146");
    read.maybe_foil = true;
    batch.decide(1, read);
    assert_eq!(asked(&batch, 1), Some(&AskWhat::Finish));
    let same = batch
        .get(1)
        .and_then(|entry| Some(entry.choices(entry.question()?)));
    let same = same
        .and_then(|same| same.into_iter().next())
        .expect("a edição");
    batch.pick(1, same, false);
    assert_eq!(asked(&batch, 1), Some(&AskWhat::Finish));
    pick(&mut batch, 1, 1);
    let finish = batch
        .get(1)
        .and_then(|entry| entry.entered())
        .map(|one| one.finish);
    assert_eq!(finish, Some(CardFinish::Foil));
}

/// Uma leva com estes padrões.
fn with(change: impl FnOnce(&mut Defaults)) -> Batch {
    let mut batch = opened();
    let mut defaults = first_defaults();
    change(&mut defaults);
    batch.set_defaults(&defaults);
    batch
}

#[test]
fn the_defaults_fill_what_the_reader_does_not_know() {
    let mut batch = with(|defaults| {
        defaults.location = Some(LocationId("caixa".to_owned()));
        defaults.condition = CardCondition::HeavilyPlayed;
        defaults.finish = Some(CardFinish::Foil);
        defaults.proxy = true;
    });
    batch.decide(1, enter("Raposa", "146"));
    let entered = batch.get(1).and_then(|entry| entry.entered());
    let entered = entered.expect("a carta");
    assert_eq!(entered.finish, CardFinish::Foil);
    assert_eq!(entered.condition, CardCondition::HeavilyPlayed);
    assert!(entered.proxy);
    assert_eq!(entered.location, Some(LocationId("caixa".to_owned())));
    // Mudar vale das próximas em diante, e não para a pergunta que já esperava.
    batch.decide(2, doubt("Coruja"));
    batch.set_defaults(&first_defaults());
    let options = batch
        .get(2)
        .and_then(|entry| Some(entry.choices(entry.question()?)));
    batch.pick(2, options.expect("as opções").remove(0), false);
    batch.decide(3, enter("Lobo", "88"));
    let proxy = [1, 2, 3].map(|no| {
        let entered = batch.get(no).and_then(|entry| entry.entered());
        entered.is_some_and(|entered| entered.proxy)
    });
    assert_eq!(proxy, [true, true, false]);
}

#[test]
fn a_mixed_batch_asks_every_finish() {
    let mut batch = with(mixed);
    batch.decide(1, enter("Raposa", "146"));
    assert_eq!(asked(&batch, 1), Some(&AskWhat::Finish));
    batch.decide(2, doubt("Coruja"));
    pick(&mut batch, 2, 0);
    assert_eq!(asked(&batch, 2), Some(&AskWhat::Finish));
    // A que só existe de um jeito não tem o que perguntar.
    let mut only = print("Lobo", "88");
    only.finishes = vec![CardFinish::Nonfoil];
    batch.decide(3, decision(Outcome::Enter(Box::new(only))));
    assert!(is_in(&batch, 3));
}

#[test]
fn a_default_language_the_index_lacks_asks_too() {
    let mut batch = with(|defaults| defaults.lang = Some("es".to_owned()));
    batch.decide(1, either("Raposa", &["en", "pt"]));
    assert_eq!(asked(&batch, 1), Some(&AskWhat::Edition));
}

#[test]
fn a_lost_place_waits_for_another() {
    let mut batch = with(|defaults| defaults.location = Some(LocationId("velha".to_owned())));
    for (reading, name) in [(1, "Raposa"), (2, "Coruja")] {
        batch.decide(reading, enter(name, "146"));
        batch.next_write(reading);
        wrote(&mut batch, reading, Ok(Kept::PlaceLost));
    }
    assert_eq!((asking(&batch), batch.waiting().len()), (Some(1), 2));
    assert!(batch.next_write(1).is_none());
    let mut defaults = batch.defaults().clone();
    defaults.location = Some(LocationId("nova".to_owned()));
    batch.take_touched();
    batch.set_defaults(&defaults);
    assert_eq!(batch.take_touched(), [1, 2]);
    assert_eq!(asking(&batch), None);
    let ask = batch.next_write(1).expect("o pedido");
    assert_eq!((ask.step, ask.copies), (BatchStep::In, 1));
    assert_eq!(
        ask.entry.and_then(|entry| entry.location),
        defaults.location
    );
}

#[test]
fn the_promise_does_not_pass_to_the_next_batch() {
    let batch = with(|defaults| {
        defaults.no_promos = true;
        defaults.set = Some("abc".to_owned());
        defaults.proxy = true;
    });
    let next = batch.following();
    let defaults = next.defaults();
    assert!(!next.is_loaded() && !defaults.no_promos && defaults.set.is_none());
    assert!(defaults.proxy);
}

/// Quantas cópias a leva pede ao todo.
fn copies(batch: &Batch) -> u32 {
    batch.entries().iter().map(|entry| entry.copies).sum()
}

#[test]
fn among_equals_one_never_asks_if_it_is_the_same() {
    // Da primeira só o nome chegou, e a decisão dela vem depois da segunda, noutro idioma.
    let mut batch = opened();
    batch.named(1, "Raposa".to_owned(), None);
    batch.decide(2, in_lang(enter("Raposa", "146"), "pt"));
    assert_eq!(repeats(&batch, 2), Some(1));
    batch.decide(1, enter("Raposa", "146"));
    assert!(is_in(&batch, 1));
    count(&mut batch, 2, 0);
    assert_eq!(copies(&batch), 1);
    // A segunda ainda se lê quando a primeira se decide: é ela que se compara depois.
    let mut batch = opened();
    batch.named(1, "Raposa".to_owned(), None);
    batch.named(2, "Raposa".to_owned(), None);
    batch.decide(1, enter("Raposa", "146"));
    assert!(is_in(&batch, 1));
    batch.decide(2, enter("Raposa", "146"));
    assert_eq!(repeats(&batch, 2), Some(1));
    // Com a que entrou depois das duas, as duas podem ser ela.
    let mut batch = opened();
    batch.decide(3, enter("Raposa", "146"));
    batch.decide(2, in_lang(enter("Raposa", "146"), "pt"));
    batch.decide(1, enter("Raposa", "146"));
    assert!(is_in(&batch, 1));
    for no in [2, 3] {
        assert_eq!(repeats(&batch, no), Some(1), "{no}");
    }
}

#[test]
fn the_repeated_of_a_card_that_was_another_still_asks() {
    let mut batch = opened();
    batch.named(1, "Raposa".to_owned(), None);
    batch.decide(2, enter("Raposa", "146"));
    assert!(batch.repeated(2).is_some());
    batch.decide(1, enter("Coruja", "12"));
    assert_eq!((repeats(&batch, 2), copies(&batch)), (Some(1), 1));
    assert!(batch.repeated(2).is_none());
    // "Nenhuma", sem de quem ser a mesma, é deixar de fora.
    count(&mut batch, 2, 0);
    let state = batch.get(2).and_then(|entry| entry.state.as_ref());
    assert_eq!(state, Some(&CardState::Out(Out::Dropped)));
}

#[test]
fn an_edition_from_the_search_still_asks_the_copies() {
    let foil = |number: &str| {
        let question = super::question(AskWhat::Finish, vec![print("Raposa", number)]);
        choices(&question, &first_defaults()).remove(1)
    };
    let two = |second: Decision| {
        let mut batch = opened();
        batch.decide(1, enter("Raposa", "146"));
        batch.decide(2, second);
        batch
    };
    let mut batch = two(enter("Raposa", "146"));
    batch.decide(3, enter("Raposa", "146"));
    assert_eq!(repeats(&batch, 2), Some(2));
    // Na edição que só tem foil, o acabamento é certo.
    let mut only = foil("149");
    only.print.finishes = vec![CardFinish::Foil];
    batch.pick(2, only, false);
    // Só a que se escolheu muda de edição.
    assert_eq!(repeats(&batch, 2), Some(1));
    count(&mut batch, 2, 1);
    let entered = batch.get(2).and_then(|entry| entry.entered());
    let entered = entered.map(|entered| (&*entered.print.number, entered.finish));
    assert_eq!(entered, Some(("149", CardFinish::Foil)));
    assert_eq!((copies(&batch), repeats(&batch, 3)), (2, Some(1)));
    // O acabamento em dúvida se pergunta antes, e não cala a das cópias.
    let mut batch = two(doubt("Raposa"));
    let mut both = foil("149");
    both.print.finishes = vec![CardFinish::Foil, CardFinish::Etched];
    batch.pick(2, both, false);
    assert_eq!(asked(&batch, 2), Some(&AskWhat::Finish));
    pick(&mut batch, 2, 0);
    assert_eq!(repeats(&batch, 2), Some(1));
    // Dizer a edição não diz quantas são.
    let mut batch = two(doubt("Raposa"));
    assert!(batch.repeated(2).is_some());
    pick(&mut batch, 2, 1);
    assert_eq!(repeats(&batch, 2), Some(1));
}

#[test]
fn prints_of_different_cards_have_no_name() {
    let mut batch = opened();
    batch.named(1, "Raposa".to_owned(), None);
    let prints = vec![print("Raposa", "146"), print("Coruja", "12")];
    let has_more = false;
    batch.decide(1, decision(Outcome::AskPrint { prints, has_more }));
    assert_eq!(batch.get(1).map(|entry| entry.name.clone()), Some(None));
    pick(&mut batch, 1, 1);
    let name = batch.get(1).and_then(|entry| entry.name.as_deref());
    assert_eq!(name, Some("Coruja"));
}

#[test]
fn a_correction_asks_the_finish_the_edition_does_not_say() {
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    let to = |finishes: &[CardFinish]| {
        let mut print = print("Raposa", "149");
        print.finishes = finishes.to_vec();
        choices(
            &super::question(AskWhat::Edition, vec![print]),
            &first_defaults(),
        )
        .remove(0)
    };
    let (common, foil, etched) = (CardFinish::Nonfoil, CardFinish::Foil, CardFinish::Etched);
    assert!(batch.needs_finish(1, &to(&[foil, etched])));
    assert!(!batch.needs_finish(1, &to(&[foil])));
    assert!(!batch.needs_finish(1, &to(&[common, foil])));
    // A foil que só existia foil também não diz nada da que tem as duas.
    batch.pick(1, to(&[foil]), false);
    assert!(batch.needs_finish(1, &to(&[foil, etched])));
    assert!(batch.needs_finish(1, &to(&[common, etched])));
    let mut kept = to(&[common, foil]);
    kept.finish = foil;
    assert!(!batch.needs_finish(1, &kept));
}

#[test]
fn an_end_without_an_answer_stops_everything() {
    let ended = || {
        let mut batch = opened();
        batch.decide(1, enter("Raposa", "146"));
        save(&mut batch, 1);
        batch.begin_end().expect("o fim");
        batch
    };
    let mut batch = ended();
    assert!(batch.is_ending() && !batch.is_stuck());
    assert!(!batch.ended(&leaf("leva"), Err(StoreError::Interrupted)));
    assert!(batch.is_stuck() && batch.is_ending());
    // Perguntar de novo, e a recusa de agora não diz o que houve antes.
    assert_eq!(batch.begin_end().as_ref(), Some(&leaf("leva")));
    assert_eq!(batch.begin_end(), None);
    assert!(!batch.ended(&leaf("leva"), Err(StoreError::NoSpace)));
    assert!(batch.is_stuck());
    batch.begin_end().expect("de novo");
    assert!(batch.ended(&leaf("leva"), Ok(())));
    assert!(!batch.is_stuck() && !batch.is_loaded());
    // Recusada de primeira, segue aberta.
    let mut batch = ended();
    batch.ended(&leaf("leva"), Err(StoreError::NoSpace));
    assert!(!batch.is_ending() && batch.end_error().is_some());
}

#[test]
fn a_batch_ended_elsewhere_says_what_was_not_saved() {
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    save(&mut batch, 1);
    batch.decide(2, enter("Coruja", "12"));
    batch.next_write(2).expect("o pedido");
    wrote(&mut batch, 2, Ok(Kept::Closed));
    assert!(batch.is_over() && batch.is_stuck());
    let out = vec!["Coruja".to_owned()];
    assert_eq!(
        batch.unsaved(),
        Unsaved {
            out,
            ..Unsaved::default()
        }
    );
    assert_eq!(batch.begin_end(), None);
}

/// Outros padrões: caixa, SP e proxy.
fn worn(defaults: &mut Defaults) {
    defaults.location = Some(LocationId("caixa".to_owned()));
    defaults.condition = CardCondition::SlightlyPlayed;
    defaults.proxy = true;
}

/// Local, condição e proxy.
fn kept_in(entered: &Entered) -> (Option<&str>, CardCondition, bool) {
    let location = entered.location.as_ref();
    let location = location.map(|location| &*location.0);
    (location, entered.condition, entered.proxy)
}

/// Fecha e abre: a leva como o banco a tem, com os padrões de agora.
fn reopened(batch: &Batch) -> Batch {
    reloaded(batch).0
}

/// O mesmo, e as que mudaram com isso.
fn reloaded(batch: &Batch) -> (Batch, Vec<u32>) {
    let mut cards = Vec::new();
    for entry in batch.entries() {
        let card = entry.stored.as_ref().expect("gravada");
        let ask = bank::ask(card, sending(entry.no));
        // O que vai ao banco e volta é a mesma carta.
        let kept = banked(&ask, entry.seen.expect("gravada"));
        assert!(bank::is_kept(card, &kept));
        cards.push(kept);
    }
    let mut other = Batch::default();
    other.load(bank::batch(bank_read(cards, Vec::new()), &index(batch)));
    let changed = other.take_touched();
    (other, changed)
}

/// A primeira escolha da edição que se busca para esta carta.
fn chosen(batch: &Batch, no: u32, print: Print) -> Entered {
    let question = super::question(AskWhat::Edition, vec![print]);
    let entry = batch.get(no).expect("a carta");
    entry.choices(&question).remove(0)
}

#[test]
fn a_correction_changes_only_what_was_asked() {
    let worn_now = (Some("caixa"), CardCondition::SlightlyPlayed, true);
    let mut batch = with(worn);
    batch.decide(1, enter("Raposa", "146"));
    batch.decide(2, doubt("Coruja"));
    save(&mut batch, 1);
    save(&mut batch, 2);
    batch.set_defaults(&first_defaults());
    // Também a pergunta, depois de fechar e abrir.
    for mut batch in [batch.clone(), reopened(&batch)] {
        let other = chosen(&batch, 1, print("Raposa", "149"));
        assert_eq!(kept_in(&other), worn_now);
        batch.pick(1, other, false);
        let answer = chosen(&batch, 2, print("Coruja", "149"));
        assert_eq!(kept_in(&answer), worn_now);
    }
}

#[test]
fn new_defaults_are_for_the_next_cards() {
    let mut batch = opened();
    batch.named(1, "Raposa".to_owned(), None);
    let mut defaults = first_defaults();
    worn(&mut defaults);
    batch.set_defaults(&defaults);
    batch.decide(1, enter("Raposa", "146"));
    batch.decide(2, enter("Coruja", "12"));
    let proxy = [1, 2].map(|no| batch.get(no)?.entered().map(|entered| entered.proxy));
    assert_eq!(proxy, [Some(false), Some(true)]);
}

#[test]
fn the_card_found_by_name_asks_the_finish_too() {
    let unread = |mut batch: Batch| {
        batch.decide(1, decision(Outcome::NoAnswer));
        batch
    };
    let mut batch = unread(with(mixed));
    let found = chosen(&batch, 1, print("Raposa", "146"));
    batch.pick(1, found, false);
    assert_eq!(asked(&batch, 1), Some(&AskWhat::Finish));
    // Sem a comum, também com os padrões de sempre.
    let mut batch = unread(opened());
    let mut only = print("Raposa", "146");
    only.finishes = vec![CardFinish::Foil, CardFinish::Etched];
    let found = chosen(&batch, 1, only);
    batch.pick(1, found, false);
    assert_eq!(asked(&batch, 1), Some(&AskWhat::Finish));
    let mut batch = unread(opened());
    let found = chosen(&batch, 1, print("Raposa", "146"));
    batch.pick(1, found, false);
    assert!(is_in(&batch, 1));
}

#[test]
fn the_finish_of_the_old_card_says_nothing_of_another() {
    let mut batch = with(mixed);
    batch.decide(1, enter("Raposa", "146"));
    pick(&mut batch, 1, 1);
    let old = batch.get(1).and_then(|entry| entry.entered());
    let old = old.expect("a foil");
    assert!(super::is_of(old, Some("Raposa")) && !super::is_of(old, Some("Coruja")));
    let mut other = chosen(&batch, 1, print("Coruja", "12"));
    other.finish = CardFinish::Foil;
    assert!(batch.needs_finish(1, &other));
}

#[test]
fn a_correction_never_lets_the_repeated_in() {
    // A1: a correção pode ser recusada, e a primeira volta a ser a que era.
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    save(&mut batch, 1);
    batch.decide(2, enter("Raposa", "146"));
    let other = chosen(&batch, 1, print("Coruja", "12"));
    batch.pick(1, other, false);
    assert_eq!((repeats(&batch, 2), copies(&batch)), (Some(1), 1));
    // O leitor viu a Raposa ali: ainda pode ser ela outra vez.
    assert!(batch.repeated(2).is_some());
    batch.next_write(1).expect("a correção");
    wrote(&mut batch, 1, Ok(touched(3)));
    batch.unblock(1, None);
    assert_eq!((repeats(&batch, 2), copies(&batch)), (Some(1), 1));
}

#[test]
fn a_third_reading_never_enters_beside_an_open_question() {
    // A2: a primeira é a 149, e o leitor também tinha visto a 146.
    let start = || {
        let mut batch = opened();
        batch.decide(1, doubt("Raposa"));
        batch.decide(2, enter("Raposa", "146"));
        pick(&mut batch, 1, 1);
        batch
    };
    let mut batch = start();
    batch.decide(3, enter("Raposa", "146"));
    assert_eq!((repeats(&batch, 2), copies(&batch)), (Some(2), 1));
    // Noutro idioma, pergunta por si.
    let mut batch = start();
    batch.decide(3, in_lang(enter("Raposa", "146"), "pt"));
    assert_eq!((repeats(&batch, 3), copies(&batch)), (Some(1), 1));
    // E sem a do meio, compara-se com o que se leu da primeira.
    let mut batch = start();
    count(&mut batch, 2, 0);
    batch.decide(3, enter("Raposa", "146"));
    assert_eq!((repeats(&batch, 3), copies(&batch)), (Some(1), 1));
    // Duas edições certas e diferentes são duas cartas.
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    batch.decide(2, enter("Raposa", "149"));
    assert_eq!(copies(&batch), 2);
}

#[test]
fn the_same_as_a_lost_card_asks_when_the_batch_comes_back() {
    // A3: a segunda chegou ao banco, e a primeira não.
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    batch.decide(2, enter("Raposa", "146"));
    count(&mut batch, 2, 0);
    save(&mut batch, 2);
    assert_eq!(same(&batch, 2), Some(1));
    let mut whole = batch.clone();
    save(&mut whole, 1);
    batch.entries.remove(0);
    let (mut batch, changed) = reloaded(&batch);
    assert_eq!((changed, asking(&batch)), (vec![2], Some(2)));
    count(&mut batch, 2, 1);
    assert_eq!(copies(&batch), 1);
    // Com a primeira, nada muda.
    let (whole, changed) = reloaded(&whole);
    assert_eq!(
        (changed.len(), asking(&whole), copies(&whole)),
        (0, None, 1)
    );
}

#[test]
fn a_card_found_by_name_beside_the_same_asks_the_copies() {
    // A4
    for is_starred in [false, true] {
        let mut batch = opened();
        batch.decide(1, enter("Raposa", "146"));
        let mut unread = decision(Outcome::NoAnswer);
        unread.maybe_foil = is_starred;
        batch.decide(2, unread);
        let found = chosen(&batch, 2, print("Raposa", "146"));
        batch.pick(2, found, false);
        if is_starred {
            assert_eq!(asked(&batch, 2), Some(&AskWhat::Finish));
            pick(&mut batch, 2, 0);
        }
        assert_eq!((repeats(&batch, 2), copies(&batch)), (Some(1), 1));
    }
}

#[test]
fn every_question_about_copies_takes_none() {
    // B1
    for times in 1..=4 {
        let counts = super::copy_counts(times);
        assert!(counts.contains(&0) && counts.contains(&times));
    }
}

#[test]
fn nothing_is_read_while_the_defaults_are_being_saved() {
    // A5
    let mut batch = opened();
    let id = batch.begin_defaults().expect("os padrões");
    assert!(batch.is_saving_defaults());
    let defaults = first_defaults();
    batch.answered_defaults(&leaf("outra"), &defaults, &Ok(()));
    assert!(batch.is_saving_defaults());
    batch.answered_defaults(&id, &defaults, &Err(StoreError::NoSpace));
    assert!(!batch.is_saving_defaults());
}

#[test]
fn an_end_in_doubt_may_turn_out_to_be_over() {
    // A6: a resposta atrasada dos padrões diz que ela terminou, e só resta recarregar.
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    save(&mut batch, 1);
    let id = batch.begin_defaults().expect("os padrões");
    batch.begin_end().expect("o fim");
    batch.ended(&leaf("leva"), Err(StoreError::Interrupted));
    assert_eq!(batch.stuck(), Some(Stuck::Unsure));
    let closed = Err(StoreError::Invalid("a leva está fechada".into()));
    batch.answered_defaults(&id, &first_defaults(), &closed);
    assert_eq!(batch.stuck(), Some(Stuck::Over));
    assert!(batch.begin_end().is_none());
}

#[test]
fn all_are_compared_while_the_camera_was_not_empty() {
    // A, B, A sem a câmera ficar vazia: a terceira pode ser a primeira outra vez.
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    batch.decide(2, enter("Coruja", "12"));
    batch.unbroken(3, 1);
    batch.decide(3, enter("Raposa", "146"));
    assert_eq!((repeats(&batch, 3), copies(&batch)), (Some(1), 2));
    assert!(batch.repeated(3).is_some());
    count(&mut batch, 3, 0);
    save_all(&mut batch);
    let (_, changed) = reloaded(&batch);
    assert_eq!(changed.len(), 0);
    // Por mais que haja no meio, mas só desde que ela ficou vazia.
    for (from, is_asked) in [(1, true), (2, false), (4, false)] {
        let mut batch = opened();
        batch.decide(1, enter("Raposa", "146"));
        batch.decide(2, enter("Lobo", "88"));
        batch.decide(3, enter("Ponte", "201"));
        batch.unbroken(4, from);
        batch.decide(4, enter("Raposa", "146"));
        assert_eq!(repeats(&batch, 4).is_some(), is_asked, "{from}");
    }
    // A que era a mesma não gasta a vez da primeira.
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    batch.decide(2, enter("Coruja", "12"));
    batch.decide(3, enter("Coruja", "12"));
    count(&mut batch, 3, 0);
    batch.unbroken(4, 1);
    batch.decide(4, enter("Raposa", "146"));
    assert_eq!((repeats(&batch, 4), copies(&batch)), (Some(1), 2));
    // A primeira que se decide depois também não entra calada.
    let mut batch = opened();
    batch.decide(2, enter("Coruja", "12"));
    batch.unbroken(3, 1);
    batch.decide(3, enter("Raposa", "146"));
    batch.decide(1, enter("Raposa", "146"));
    assert_eq!((repeats(&batch, 3), copies(&batch)), (Some(1), 2));
    // Outra visita à câmera conta do começo: a leva de antes não entra na conta.
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    batch.decide(2, enter("Coruja", "12"));
    batch.start_count();
    batch.unbroken(1, 1);
    batch.decide(1, enter("Raposa", "146"));
    assert!(is_in(&batch, 3));
}

#[test]
fn the_notice_names_the_card_the_bank_has() {
    // B2: a correção não entrou, e quem está na coleção é a de antes.
    let one = |text: &str| vec![text.to_owned()];
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    save(&mut batch, 1);
    let other = chosen(&batch, 1, print("Coruja", "12"));
    batch.pick(1, other.clone(), false);
    assert_eq!(batch.unsaved().unchanged, one("Raposa"));
    batch.next_write(1).expect("a correção");
    wrote(&mut batch, 1, Err(StoreError::Interrupted));
    assert_eq!(batch.unsaved().unsure, one("Raposa ou Coruja"));
    // A que se perdeu era a Raposa, e a Coruja nem saiu daqui.
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    batch.next_write(1).expect("o pedido");
    batch.pick(1, other, false);
    wrote(&mut batch, 1, Err(StoreError::Interrupted));
    assert_eq!(batch.unsaved().unsure, one("Raposa"));
    // B3: a pergunta gravada, sem resposta, não entrou.
    let mut batch = opened();
    batch.decide(1, doubt("Lobo"));
    batch.next_write(1).expect("o pedido");
    wrote(&mut batch, 1, Err(StoreError::Interrupted));
    pick(&mut batch, 1, 0);
    assert_eq!(batch.unsaved().out, one("Lobo"));
    let mut batch = opened();
    batch.decide(1, doubt("Lobo"));
    save(&mut batch, 1);
    assert_eq!(batch.unsaved().out, one("Lobo"));
    // A linha que sumiu não está na coleção.
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    save(&mut batch, 1);
    batch.undo(1);
    batch.next_write(1).expect("o desfazer");
    wrote(&mut batch, 1, Ok(Kept::LineGone));
    assert_eq!(batch.unsaved(), Unsaved::default());
}

#[test]
fn the_language_read_outlives_an_edition_without_it() {
    // B5
    let mut batch = opened();
    let mut read = in_lang(decision(Outcome::NoAnswer), "pt");
    read.maybe_foil = true;
    batch.decide(1, read);
    let found = |batch: &Batch, number: &str, langs: &[&str]| {
        let mut print = print("Raposa", number);
        let each = langs.iter().map(|lang| PrintLang {
            lang: (*lang).to_owned(),
            id: Some((*lang).to_owned()),
            finishes: Vec::new(),
        });
        print.langs = each.collect();
        let entry = batch.get(1).expect("a carta");
        let mut question = super::question(AskWhat::Edition, vec![print]);
        question.lang = entry.likely_lang();
        entry.choices(&question).remove(0)
    };
    let english = found(&batch, "146", &["en"]);
    assert_eq!(english.lang.as_deref(), Some("en"));
    batch.pick(1, english, false);
    let question = batch.get(1).and_then(|entry| entry.question());
    let lang = question.and_then(|question| question.lang.clone());
    assert_eq!(lang.as_deref(), Some("pt"));
    let both = found(&batch, "149", &["en", "pt"]);
    batch.pick(1, both, false);
    pick(&mut batch, 1, 1);
    let entered = batch.get(1).and_then(|entry| entry.entered());
    let entered = entered.map(|one| (&*one.print.number, one.lang.as_deref()));
    assert_eq!(entered, Some(("149", Some("pt"))));
}

#[test]
fn the_star_asks_which_shiny_finish_it_is() {
    // B6
    let mut batch = with(|defaults| defaults.finish = Some(CardFinish::Foil));
    let mut unread = decision(Outcome::NoAnswer);
    unread.maybe_foil = true;
    batch.decide(1, unread.clone());
    let mut shiny = print("Raposa", "146");
    shiny.finishes = vec![CardFinish::Foil, CardFinish::Etched];
    let found = chosen(&batch, 1, shiny);
    batch.pick(1, found, false);
    assert_eq!(asked(&batch, 1), Some(&AskWhat::Finish));
    // Com um só brilhante, a leva responde.
    batch.decide(2, unread);
    let found = chosen(&batch, 2, print("Coruja", "12"));
    batch.pick(2, found, false);
    assert!(is_in(&batch, 2));
}

#[test]
fn a_repeat_of_a_card_that_was_not_saved_is_the_first() {
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    batch.decide(2, enter("Raposa", "146"));
    save(&mut batch, 2);
    // A 1 não chegou ao banco, e a página recarregou.
    batch.entries.remove(0);
    let mut batch = reopened(&batch);
    assert!(repeats(&batch, 2) == Some(1) && batch.repeated(2).is_none());
    count(&mut batch, 2, 1);
    assert_eq!(copies(&batch), 1);
}

#[test]
fn nothing_enters_by_reopening_the_batch() {
    let mut batch = opened();
    batch.decide(1, doubt("Raposa"));
    batch.decide(2, enter("Raposa", "146"));
    // A primeira é a 149, e a segunda, que pode ser ela, leu-se 146.
    pick(&mut batch, 1, 1);
    for no in [1, 2] {
        save(&mut batch, no);
    }
    let (batch, changed) = reloaded(&batch);
    assert_eq!((repeats(&batch, 2), copies(&batch)), (Some(1), 1));
    assert!(batch.repeated(2).is_some());
    assert_eq!(changed, [0_u32; 0]);
}

#[test]
fn a_batch_ended_elsewhere_tells_the_lost_answer_apart() {
    let mut batch = opened();
    for (reading, name) in [(1, "Raposa"), (2, "Coruja"), (3, "Lobo"), (4, "Ponte")] {
        batch.decide(reading, enter(name, &reading.to_string()));
    }
    save(&mut batch, 4);
    // O pedido da 1 ficou sem resposta, e o de novo já achou a leva terminada.
    batch.next_write(1).expect("o pedido");
    wrote(&mut batch, 1, Err(StoreError::Interrupted));
    batch.next_write(1).expect("o de novo");
    // A 4 entrou, e a segunda cópia dela não.
    batch.add_one(4);
    batch.next_write(4).expect("a segunda cópia");
    batch.next_write(2).expect("o pedido");
    for no in [1, 2, 4] {
        wrote(&mut batch, no, Ok(Kept::Closed));
    }
    assert!(batch.is_over());
    assert_eq!(
        batch.unsaved(),
        Unsaved {
            out: vec!["Coruja".to_owned(), "Lobo".to_owned()],
            unsure: vec!["Raposa".to_owned()],
            unchanged: vec!["Ponte".to_owned()],
        }
    );
}

#[test]
fn the_screen_that_is_open_hears_that_the_batch_ended() {
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    save(&mut batch, 1);
    batch.begin_end().expect("o fim");
    batch.ended(&leaf("leva"), Err(StoreError::Interrupted));
    batch.begin_end().expect("de novo");
    // Quem pediu saiu, e outra tela abriu antes da resposta.
    batch.start_count();
    let seen = batch.turn();
    assert!(batch.is_stuck());
    batch.ended(&leaf("leva"), Ok(()));
    assert!(!batch.is_stuck());
    assert_ne!(batch.turn(), seen);
    // Uma falha não é outra leva.
    let mut batch = opened();
    let seen = batch.turn();
    batch.decide(1, enter("Raposa", "146"));
    save(&mut batch, 1);
    batch.begin_end().expect("o fim");
    batch.ended(&leaf("leva"), Err(StoreError::NoSpace));
    assert_eq!(batch.turn(), seen);
}

#[test]
fn old_defaults_do_not_touch_the_new_batch() {
    let closed = || Err(StoreError::Invalid("a leva está fechada".into()));
    let mut asked = first_defaults();
    worn(&mut asked);
    let mut batch = opened();
    for answer in [Ok(()), closed()] {
        batch.answered_defaults(&leaf("outra"), &asked, &answer);
        assert_eq!(batch.defaults(), &first_defaults());
        assert!(!batch.is_over());
    }
    // As desta valem.
    batch.answered_defaults(&leaf("leva"), &asked, &Ok(()));
    assert_eq!(batch.defaults(), &asked);
    batch.answered_defaults(&leaf("leva"), &asked, &closed());
    assert!(batch.is_over());
}

#[test]
fn what_was_read_of_an_unknown_card_stays_with_it() {
    let mut read = in_lang(decision(Outcome::NoAnswer), "pt");
    read.maybe_foil = true;
    let mut batch = opened();
    batch.decide(1, decision(Outcome::NoAnswer));
    // Leu-se mais dela, e isso se guarda. O mesmo de novo, não.
    assert_eq!(decide(&mut batch, 1, read.clone()), Some(1));
    assert_eq!(decide(&mut batch, 1, read.clone()), None);
    batch.named(2, "Raposa".to_owned(), None);
    batch.decide(2, read);
    for no in [1, 2] {
        save(&mut batch, no);
    }
    for mut batch in [batch.clone(), reopened(&batch)] {
        for no in [1, 2] {
            let lang = batch.get(no).and_then(super::Entry::likely_lang);
            assert_eq!(lang.as_deref(), Some("pt"), "{no}");
            let mut found = chosen(&batch, no, print("Raposa", "146"));
            found.lang = lang;
            batch.pick(no, found, false);
            assert_eq!(asked(&batch, no), Some(&AskWhat::Finish), "{no}");
        }
        pick(&mut batch, 1, 1);
        let entered = batch.get(1).and_then(|entry| entry.entered());
        assert_eq!(
            entered.map(|entered| entered.finish),
            Some(CardFinish::Foil)
        );
    }
}

#[test]
fn the_same_card_with_two_finish_questions_asks_the_copies() {
    let mut batch = with(mixed);
    for reading in [1, 2] {
        batch.decide(reading, enter("Raposa", "146"));
        assert_eq!(asked(&batch, reading), Some(&AskWhat::Finish));
    }
    pick(&mut batch, 1, 0);
    pick(&mut batch, 2, 0);
    assert_eq!(repeats(&batch, 2), Some(1));
    assert_eq!(copies(&batch), 1);
}

#[test]
fn only_the_name_read_still_has_the_language_of_the_batch() {
    let mut batch = opened();
    let lang = "pt".to_owned();
    batch.set_defaults(&Defaults {
        lang: Some(lang.clone()),
        ..first_defaults()
    });
    batch.named(1, "Raposa".to_owned(), None);
    batch.gone(1);
    batch.named(2, "Coruja".to_owned(), None);
    batch.decide(2, decision(Outcome::NoAnswer));
    for no in [1, 2] {
        let question = batch.get(no).and_then(|entry| entry.question());
        let read = question.map(|question| question.lang.clone());
        assert_eq!(read, Some(Some(lang.clone())), "{no}");
    }
}

#[test]
fn a_foil_with_its_own_number_is_the_one_saved() {
    let foil = Print {
        finishes: vec![CardFinish::Foil],
        ..print("Martelo", "283★")
    };
    // Em português a foil consta na comum, e `print` a traz com os dois acabamentos.
    let prints = Box::new([print("Martelo", "283"), foil]);
    for (at, number, finish) in [
        (0, "283", CardFinish::Nonfoil),
        (1, "283★", CardFinish::Foil),
    ] {
        let mut batch = opened();
        batch.decide(
            1,
            decision(Outcome::AskFinish {
                prints: prints.clone(),
            }),
        );
        let choices = batch
            .get(1)
            .and_then(|entry| Some(entry.choices(entry.question()?)));
        assert_eq!(choices.map(|choices| choices.len()), Some(2));
        pick(&mut batch, 1, at);
        let entered = batch.get(1).and_then(|entry| entry.entered());
        let entered = entered.map(|one| (&*one.print.number, one.finish));
        assert_eq!(entered, Some((number, finish)));
    }
}

/// Corrige a carta para esta edição, comum.
fn correct(batch: &mut Batch, no: u32, name: &str, number: &str) {
    let to = chosen(batch, no, print(name, number));
    batch.pick(no, to, true);
}

fn save_all(batch: &mut Batch) {
    let nos: Vec<_> = batch.entries().iter().map(|entry| entry.no).collect();
    for no in nos {
        save(batch, no);
    }
}

#[test]
fn a_correction_to_the_neighbour_asks_the_copies() {
    // A
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    batch.decide(2, enter("Raposa", "149"));
    save_all(&mut batch);
    correct(&mut batch, 2, "Raposa", "146");
    let asked = batch.copies_asked(2).expect("a pergunta");
    assert!(asked.is_repeated && asked.is_inside);
    assert!(!batch.can_finish());
    // A página fecha entre a gravação e a resposta: a pergunta volta.
    save_all(&mut batch);
    let (mut batch, _) = reloaded(&batch);
    assert_eq!((repeats(&batch, 2), copies(&batch)), (Some(1), 2));
    // "Nenhuma" tira a que já tinha entrado.
    count(&mut batch, 2, 0);
    assert_eq!((save(&mut batch, 2), copies(&batch)), (vec![0], 1));
    assert_eq!(same(&batch, 2), Some(1));
    assert!(batch.can_finish());
}

#[test]
fn a_refused_correction_asks_again() {
    // B
    let mut batch = opened();
    batch.decide(1, decision(Outcome::NoAnswer));
    correct(&mut batch, 1, "Raposa", "146");
    save(&mut batch, 1);
    let prints = Box::new([print("Raposa", "146"), print("Raposa", "146★")]);
    batch.decide(2, decision(Outcome::AskFinish { prints }));
    correct(&mut batch, 1, "Coruja", "12");
    batch.next_write(1).expect("a correção");
    wrote(&mut batch, 1, Ok(touched(3)));
    // Enquanto a primeira é a Coruja, a segunda entra sem mais perguntas, e se grava.
    pick(&mut batch, 2, 0);
    assert_eq!((repeats(&batch, 2), save(&mut batch, 2)), (None, vec![1]));
    // "Deixar como está": a primeira volta a ser a Raposa, e a pergunta é da segunda.
    batch.unblock(1, None);
    assert_eq!((repeats(&batch, 2), copies(&batch)), (Some(1), 2));
    assert!(!batch.can_finish());
    count(&mut batch, 2, 0);
    assert_eq!((save(&mut batch, 2), copies(&batch)), (vec![0], 1));
}

#[test]
fn a_late_answer_between_two_equals_asks_for_both() {
    // C
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    save(&mut batch, 1);
    batch.named(2, "Coruja".to_owned(), None);
    batch.decide(3, enter("Raposa", "146"));
    // A do meio ainda pode mudar: não separa as duas.
    assert_eq!(repeats(&batch, 3), Some(1));
    batch.decide(2, enter("Raposa", "146"));
    assert_eq!(repeats(&batch, 2), Some(2));
    count(&mut batch, 2, 0);
    assert_eq!(copies(&batch), 1);
    assert_eq!([same(&batch, 2), same(&batch, 3)], [Some(1); 2]);
}

#[test]
fn a_card_that_came_back_is_followed_to_the_first() {
    // D
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    batch.decide(2, enter("Coruja", "12"));
    batch.unbroken(3, 1);
    batch.decide(3, enter("Raposa", "146"));
    count(&mut batch, 3, 0);
    batch.decide(4, enter("Lobo", "88"));
    batch.unbroken(5, 1);
    batch.decide(5, enter("Raposa", "146"));
    assert_eq!((repeats(&batch, 5), copies(&batch)), (Some(1), 3));
    count(&mut batch, 5, 0);
    assert_eq!(same(&batch, 5), Some(1));
    // O que o leitor disse e a resposta sobrevivem à recarga.
    save_all(&mut batch);
    let (batch, changed) = reloaded(&batch);
    assert_eq!((changed.len(), asking(&batch)), (0, None));
}

#[test]
fn the_same_as_a_card_that_changed_asks_again() {
    // E
    let mut batch = opened();
    batch.named(1, "Raposa".to_owned(), None);
    batch.decide(2, enter("Raposa", "146"));
    count(&mut batch, 2, 0);
    assert_eq!((same(&batch, 2), asking(&batch)), (Some(1), None));
    batch.decide(1, enter("Coruja", "12"));
    save_all(&mut batch);
    assert_eq!((repeats(&batch, 2), batch.can_finish()), (Some(1), false));
    count(&mut batch, 2, 1);
    assert_eq!(copies(&batch), 2);
}

#[test]
fn undoing_a_card_asks_about_the_same_ones() {
    let two = || {
        let mut batch = opened();
        batch.decide(1, enter("Raposa", "146"));
        batch.decide(2, enter("Raposa", "146"));
        batch
    };
    // E, desfeita antes da resposta: não há de quem ser a mesma.
    let mut batch = two();
    batch.undo(1);
    assert!(batch.repeated(2).is_none());
    count(&mut batch, 2, 0);
    assert_eq!(same(&batch, 2), None);
    // E depois dela: a pergunta volta, e volta também ao reabrir.
    let mut batch = two();
    count(&mut batch, 2, 0);
    batch.undo(1);
    save_all(&mut batch);
    assert_eq!((repeats(&batch, 2), batch.can_finish()), (Some(1), false));
    let (mut batch, _) = reloaded(&batch);
    count(&mut batch, 2, 1);
    assert_eq!(copies(&batch), 1);
    // A edição corrigida também: a que a pessoa viu era a 146.
    let mut batch = two();
    count(&mut batch, 2, 0);
    correct(&mut batch, 1, "Raposa", "149");
    assert_eq!((repeats(&batch, 2), copies(&batch)), (Some(1), 1));
}

#[test]
fn the_same_never_goes_around() {
    let mut batch = opened();
    batch.named(1, "Raposa".to_owned(), None);
    batch.decide(2, enter("Raposa", "146"));
    count(&mut batch, 2, 0);
    // A primeira nunca se pergunta se é a segunda, que já é ela.
    batch.unbroken(3, 1);
    batch.decide(3, enter("Raposa", "146"));
    count(&mut batch, 3, 0);
    batch.decide(1, enter("Raposa", "146"));
    assert!(is_in(&batch, 1));
    assert_eq!([same(&batch, 2), same(&batch, 3)], [Some(1); 2]);
    // Nem com o banco a dizer que uma é a mesma da outra.
    for (at, of) in [(1, 3), (2, 2)] {
        let other = batch.get(of).map(super::Entry::identity);
        batch.entries[at].same_as = other;
    }
    batch.review();
    assert_eq!(copies(&batch), 1);
    assert!(asking(&batch).is_some());
}

#[test]
fn a_card_seen_only_in_passing_is_not_lost() {
    // F
    let mut early = enter("Raposa", "146");
    early.is_final = false;
    let mut batch = opened();
    batch.decide(1, early.clone());
    batch.gone(1);
    batch.decide(2, early);
    batch.leave();
    // Nem a de que não chegou nada.
    batch.gone(3);
    for no in [1, 2, 3] {
        let state = batch.get(no).and_then(|entry| entry.state.as_ref());
        assert_eq!(state, Some(&CardState::Unread), "{no}");
    }
    assert!(!batch.can_finish());
}

#[test]
fn an_open_search_sees_that_the_card_changed() {
    // G
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    batch.decide(2, decision(Outcome::NoAnswer));
    let mark = |batch: &Batch, no| batch.get(no).map(super::Entry::mark);
    let seen = mark(&batch, 2);
    batch.decide(2, enter("Coruja", "12"));
    assert_ne!(mark(&batch, 2), seen);
    // E se a escolha chegasse, as cópias se perguntariam.
    correct(&mut batch, 2, "Raposa", "146");
    assert_eq!((repeats(&batch, 2), copies(&batch)), (Some(1), 1));
    // I: a quantidade e a impressão também são o que se via.
    let seen = mark(&batch, 1);
    batch.add_one(1);
    assert_ne!(mark(&batch, 1), seen);
}

#[test]
fn an_edition_is_for_one_reading() {
    // H
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    batch.named(2, "Raposa".to_owned(), None);
    batch.decide(2, enter("Raposa", "146"));
    let seen = batch.copies_asked(2).expect("a pergunta").seen;
    batch.decide(3, enter("Raposa", "146"));
    // A resposta de quem só via a segunda não vale para a terceira.
    batch.count_copies(&seen, 1);
    assert_eq!((repeats(&batch, 2), copies(&batch)), (Some(2), 1));
    // Nem a de quem não via todas com que ela se compara.
    let mut other = opened();
    other.decide(1, enter("Raposa", "146"));
    other.decide(3, enter("Raposa", "146"));
    let seen = other.copies_asked(3).expect("a pergunta").seen;
    other.decide(2, doubt("Raposa"));
    other.count_copies(&seen, 1);
    assert_eq!((repeats(&other, 3), copies(&other)), (Some(1), 1));
    correct(&mut batch, 2, "Raposa", "149");
    count(&mut batch, 2, 1);
    count(&mut batch, 3, 1);
    let number = |no| Some(batch.get(no)?.entered()?.print.number.clone());
    let numbers = [1, 2, 3].map(number);
    assert_eq!(numbers, ["146", "149", "146"].map(|one| Some(one.into())));
}

#[test]
fn what_is_over_stays_over() {
    // J
    for late in [StoreError::NoSpace, StoreError::Interrupted] {
        let mut batch = opened();
        batch.decide(1, enter("Raposa", "146"));
        save(&mut batch, 1);
        let id = batch.begin_defaults().expect("os padrões");
        batch.begin_end().expect("o fim");
        let closed = Err(StoreError::Invalid("a leva está fechada".into()));
        batch.answered_defaults(&id, &first_defaults(), &closed);
        assert!(!batch.ended(&leaf("leva"), Err(late)));
        assert!(batch.is_over());
    }
}

#[test]
fn a_correction_asks_the_finish_as_the_search_does() {
    // L
    let mut batch = with(|defaults| defaults.finish = Some(CardFinish::Foil));
    let mut read = enter("Raposa", "146");
    read.maybe_foil = true;
    batch.decide(1, read);
    let mut other = print("Raposa", "149");
    other.finishes = vec![CardFinish::Nonfoil, CardFinish::Foil, CardFinish::Etched];
    if !is_in(&batch, 1) {
        pick(&mut batch, 1, 1);
    }
    let to = chosen(&batch, 1, other);
    assert!(batch.needs_finish(1, &to));
}

#[test]
fn a_line_that_is_gone_counts_nothing() {
    // M
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    save(&mut batch, 1);
    batch.undo(1);
    batch.next_write(1).expect("a retirada");
    wrote(&mut batch, 1, Ok(Kept::LineGone));
    batch.unblock(1, None);
    assert_eq!(batch.count(), 0);
    // E a de depois não tem como ser a mesma de uma que já não está lá.
    batch.decide(2, enter("Raposa", "146"));
    assert_eq!((repeats(&batch, 2), batch.repeated(2)), (Some(1), None));
}

#[test]
fn defaults_without_an_answer_are_read_again() {
    // N
    let mut asked = first_defaults();
    worn(&mut asked);
    let unsure = || {
        let mut batch = opened();
        let id = batch.begin_defaults().expect("os padrões");
        batch.answered_defaults(&id, &asked, &Err(StoreError::Interrupted));
        assert!(batch.is_unsure_of_defaults() && !batch.can_start());
        batch
    };
    let mut batch = unsure();
    batch.reread(Some(&bank_batch("leva", &asked)));
    assert!(batch.can_start());
    assert_eq!(batch.defaults(), &asked);
    // Se a leva aberta já é outra, esta terminou.
    let other = bank_batch("outra", &asked);
    for open in [Some(&other), None] {
        let mut batch = unsure();
        batch.reread(open);
        assert!(batch.is_over());
        assert_eq!(batch.defaults(), &first_defaults());
    }
}

#[test]
fn the_end_tells_what_entered_more_than_once() {
    let mut batch = opened();
    for (reading, name) in [(1, "Raposa"), (2, "Coruja"), (3, "Raposa"), (4, "Lobo")] {
        batch.decide(reading, enter(name, "146"));
    }
    batch.add_one(1);
    batch.add_one(4);
    let many: Vec<_> = batch.many().into_iter().collect();
    let many: Vec<_> = many
        .iter()
        .map(|(one, copies)| (&*one.name, *copies))
        .collect();
    // As cópias que a pessoa somou à mão numa leitura só não contam.
    assert_eq!(many, [("Raposa", 3)]);
}

#[test]
fn the_same_does_not_part_two_equals() {
    let mut batch = opened();
    batch.decide(1, doubt("Raposa"));
    pick(&mut batch, 1, 1);
    batch.decide(2, enter("Raposa", "149"));
    count(&mut batch, 2, 0);
    // Da primeira também se leu a 146.
    batch.decide(3, enter("Raposa", "146"));
    assert_eq!((repeats(&batch, 3), copies(&batch)), (Some(1), 1));
    // Corrigir a que era a mesma a põe de novo em dúvida.
    correct(&mut batch, 2, "Raposa", "149");
    assert_eq!((repeats(&batch, 2), copies(&batch)), (Some(1), 1));
}

#[test]
fn a_number_used_again_is_another_reading() {
    // 053, 1: a segunda não chegou ao banco, e a primeira guardou que não é ela.
    let mut batch = opened();
    let mut early = enter("Raposa", "146");
    early.is_final = false;
    batch.decide(1, early);
    batch.decide(2, enter("Raposa", "146"));
    batch.next_write(2).expect("o pedido que se perde");
    batch.decide(1, enter("Raposa", "146"));
    count(&mut batch, 1, 1);
    save(&mut batch, 1);
    batch.entries.remove(1);
    let (mut batch, changed) = reloaded(&batch);
    assert_eq!(changed, [1]);
    save_all(&mut batch);
    batch.decide(1, enter("Raposa", "146"));
    assert_eq!((repeats(&batch, 2), copies(&batch)), (Some(1), 1));
}

#[test]
fn the_same_holds_while_the_other_is_the_card_that_was_seen() {
    // 053, 3: só o nome da primeira se sabia quando a pessoa respondeu.
    for (number, is_asked) in [("146", false), ("149", true)] {
        let mut batch = opened();
        batch.named(1, "Raposa".to_owned(), None);
        batch.decide(2, enter("Raposa", "146"));
        count(&mut batch, 2, 0);
        batch.decide(1, enter("Raposa", number));
        save_all(&mut batch);
        assert_eq!(repeats(&batch, 2).is_some(), is_asked, "{number}");
        assert_eq!(batch.can_finish(), !is_asked);
    }
    // Da segunda também só o nome, sem outras edições possíveis ou com elas.
    for has_more in [false, true] {
        let mut batch = opened();
        batch.named(1, "Raposa".to_owned(), None);
        let outcome = Outcome::AskPrint {
            prints: vec![print("Raposa", "146")],
            has_more: true,
        };
        if has_more {
            batch.decide(2, decision(outcome));
        } else {
            batch.named(2, "Raposa".to_owned(), None);
            batch.gone(2);
        }
        let seen = batch.repeated(2).expect("a mesma");
        batch.count_copies(&seen, 0);
        batch.decide(1, enter("Raposa", "149"));
        assert_eq!(asked(&batch, 2).is_some(), has_more);
    }
}

#[test]
fn the_same_without_a_name_sees_the_other_change() {
    // 053, 4
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    let prints = vec![print("Raposa", "146"), print("Lobo", "88")];
    let has_more = false;
    batch.decide(2, decision(Outcome::AskPrint { prints, has_more }));
    let seen = batch.repeated(2).expect("a mesma");
    batch.count_copies(&seen, 0);
    assert_eq!(same(&batch, 2), Some(1));
    correct(&mut batch, 1, "Coruja", "12");
    assert_eq!(asked(&batch, 2), Some(&AskWhat::Edition));
    save_all(&mut batch);
    assert!(!batch.can_finish());
}

#[test]
fn an_answer_about_a_corrected_card_is_taken() {
    // 053, a pergunta que voltava sempre: a pessoa viu que a primeira era a Coruja.
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    batch.decide(2, enter("Raposa", "146"));
    correct(&mut batch, 1, "Coruja", "12");
    count(&mut batch, 2, 0);
    assert_eq!((same(&batch, 2), asking(&batch)), (Some(1), None));
    save_all(&mut batch);
    let (mut batch, changed) = reloaded(&batch);
    assert_eq!((changed.len(), batch.can_finish()), (0, true));
    // Noutro acabamento, é a mesma impressão.
    let to = chosen(&batch, 1, print("Coruja", "12"));
    let foil = super::other_finishes(&to).remove(0);
    batch.pick(1, foil, true);
    assert_eq!(same(&batch, 2), Some(1));
    // Um nome que o índice corrige depois também não a reabre.
    correct(&mut batch, 1, "Coruja do Lago", "12");
    assert_eq!(same(&batch, 2), Some(1));
}

#[test]
fn the_question_tells_how_many_copies_leave() {
    // 053, 5
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    batch.decide(2, enter("Raposa", "149"));
    batch.add_one(2);
    save_all(&mut batch);
    correct(&mut batch, 2, "Raposa", "146");
    let asked = batch.copies_asked(2).expect("a pergunta");
    assert_eq!([0, 1].map(|copies| asked.taken(copies)), [2, 0]);
    // No grupo, as das que ficam não saem.
    batch.decide(3, enter("Raposa", "150"));
    batch.add_one(3);
    batch.add_one(3);
    save_all(&mut batch);
    correct(&mut batch, 3, "Raposa", "146");
    let asked = batch.copies_asked(2).expect("a pergunta");
    assert_eq!([0, 1, 2].map(|copies| asked.taken(copies)), [5, 3, 0]);
}

#[test]
fn an_answer_is_for_the_copies_and_the_cards_that_were_seen() {
    // 053, 6: outra janela pôs três cópias, e a resposta do banco chega com a pergunta aberta.
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "149"));
    batch.decide(2, enter("Raposa", "146"));
    save_all(&mut batch);
    batch.add_one(2);
    let sent = batch.next_write(2).expect("a soma");
    correct(&mut batch, 1, "Raposa", "146");
    let seen = batch.copies_asked(2).expect("a pergunta").seen;
    let mut card = banked(&sent, 9);
    card.copies = 3;
    wrote(&mut batch, 2, Ok(outdated(card)));
    batch.count_copies(&seen, 0);
    assert_eq!((same(&batch, 2), copies(&batch)), (None, 4));
    // Nem se a outra já não é a carta que se via.
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    batch.decide(2, enter("Raposa", "146"));
    let seen = batch.copies_asked(2).expect("a pergunta").seen;
    correct(&mut batch, 1, "Raposa", "149");
    batch.count_copies(&seen, 0);
    assert_eq!((same(&batch, 2), repeats(&batch, 2)), (None, Some(1)));
}

#[test]
fn the_mark_tells_two_questions_apart_by_the_name() {
    // 053, 7: a mesma pergunta, sem opções, de duas cartas.
    let named = |name: &str| {
        let mut batch = opened();
        batch.named(1, name.to_owned(), None);
        batch.gone(1);
        batch
    };
    let mark = |batch: &Batch| batch.get(1).map(super::Entry::mark);
    let mut batch = named("Raposa");
    let seen = mark(&batch);
    batch.next_write(1).expect("a pergunta");
    let mut other = named("Coruja");
    let ask = other.next_write(1).expect("a pergunta");
    wrote(&mut batch, 1, Ok(outdated(banked(&ask, 9))));
    assert_ne!(mark(&batch), seen);
}

#[test]
fn defaults_wait_for_the_batch_to_be_read_again() {
    // 053, N
    let mut batch = opened();
    let id = batch.begin_defaults().expect("os padrões");
    let defaults = first_defaults();
    batch.answered_defaults(&id, &defaults, &Err(StoreError::Interrupted));
    assert_eq!(batch.begin_defaults(), None);
    assert!(batch.is_unsure_of_defaults() && !batch.can_start());
}

#[test]
fn a_question_never_puts_a_copy_in_the_collection() {
    // 054: a edição já se sabe, e o acabamento não. O do pedido é só um lugar.
    let mut starred = doubt("Raposa");
    starred.maybe_foil = true;
    let mut batch = opened();
    batch.decide(1, starred);
    pick(&mut batch, 1, 1);
    let ask = batch.next_write(1).expect("a pergunta");
    assert_eq!((ask.step, ask.copies), (BatchStep::Ask, 0));
    assert_eq!(
        ask.entry.map(|entry| entry.finish),
        Some(CardFinish::Nonfoil)
    );
    assert_eq!(ask.reading.asking.and_then(|asking| asking.finish), None);
    wrote(&mut batch, 1, Ok(done(1)));
    // Ao abrir de novo, ela pergunta outra vez, e só a resposta põe a cópia.
    let mut batch = reopened(&batch);
    assert_eq!(asked(&batch, 1), Some(&AskWhat::Finish));
    let edition = batch.get(1).and_then(|entry| entry.question());
    assert_eq!(edition.map(|asked| &*asked.prints[0].number), Some("149"));
    pick(&mut batch, 1, 1);
    let ask = batch.next_write(1).expect("a resposta");
    assert_eq!((ask.step, ask.copies), (BatchStep::In, 1));
    assert_eq!(ask.entry.map(|entry| entry.finish), Some(CardFinish::Foil));
    assert_eq!(ask.reading.asking, None);
}

#[test]
fn a_repeated_without_the_finish_asks_it() {
    // A gravada por outra versão, ou estragada: sem o acabamento dito, não é pergunta das cópias.
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    batch.decide(2, enter("Raposa", "146"));
    let ask = batch.next_write(2).expect("a repetida");
    assert_eq!((ask.step, ask.copies), (BatchStep::Twin, 0));
    let mut card = banked(&ask, 1);
    let asking = card.reading.asking.as_mut().expect("a pergunta");
    assert_eq!(asking.finish.take(), Some(CardFinish::Nonfoil));
    let kept = bank::kept(card, &first_defaults(), &index(&batch));
    let CardState::Ask(question) = kept.card.state else {
        panic!("era para perguntar");
    };
    assert_eq!(question.asked, AskWhat::Finish);
}

#[test]
fn every_state_comes_back_from_the_bank() {
    let foil_apart = Outcome::AskFinish {
        prints: Box::new([print("Garça", "7"), print("Garça", "7a")]),
    };
    let mut token = enter("Sapo", "3");
    token.maybe_token = true;
    let mut starred = doubt("Lince");
    starred.maybe_foil = true;
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    batch.decide(2, enter("Raposa", "146"));
    count(&mut batch, 2, 0);
    batch.decide(3, enter("Raposa", "146"));
    batch.decide(4, doubt("Coruja"));
    batch.decide(5, decision(foil_apart));
    batch.decide(6, token);
    batch.decide(7, decision(Outcome::NoAnswer));
    batch.decide(8, in_lang(enter("Lobo", "88"), "pt"));
    batch.decide(9, starred);
    pick(&mut batch, 9, 0);
    batch.named(10, "Ponte".to_owned(), None);
    batch.gone(10);
    batch.decide(11, enter("Corvo", "5"));
    batch.undo(11);
    batch.decide(12, doubt("Javali"));
    batch.drop_card(12, Out::Dropped);
    batch.unbroken(13, 12);
    batch.decide(13, enter("Texugo", "9"));
    save_all(&mut batch);
    let (other, changed) = reloaded(&batch);
    assert_eq!(changed, [0_u32; 0]);
    for (old, new) in batch.entries().iter().zip(other.entries()) {
        assert_eq!(old.wanted(), new.wanted(), "{}", old.no);
        assert_eq!(old.doubt, new.doubt, "{}", old.no);
    }
}

#[test]
fn a_print_the_index_lost_is_still_the_same_card() {
    let mut batch = opened();
    batch.decide(1, in_lang(enter("Raposa", "146"), "pt"));
    batch.decide(2, doubt("Coruja"));
    let asks = [1, 2].map(|no| batch.next_write(no).expect("o pedido"));
    let cards = asks.iter().map(|ask| banked(ask, 1)).collect();
    let mut batch = Batch::default();
    batch.load(bank::batch(bank_read(cards, Vec::new()), &[]));
    // A pergunta sem as opções leva à busca, e não esquece quais eram.
    assert_eq!(asked(&batch, 2), Some(&AskWhat::Edition));
    batch.add_one(1);
    let ask = batch.next_write(1).expect("a soma");
    assert_eq!((ask.entry, ask.copies), (asks[0].entry.clone(), 2));
    batch.drop_card(2, Out::Dropped);
    let ask = batch.next_write(2).expect("de fora");
    assert_eq!(ask.reading.options, asks[1].reading.options);
}

#[test]
fn a_print_without_an_id_is_never_offered() {
    // O índice só tem o id em inglês e em português.
    let mut only = print("Raposa", "146");
    only.langs = vec![PrintLang {
        lang: "ja".to_owned(),
        id: None,
        finishes: Vec::new(),
    }];
    let mut batch = opened();
    batch.decide(1, decision(Outcome::Enter(Box::new(only))));
    assert_eq!(asked(&batch, 1), Some(&AskWhat::Edition));
    let entry = batch.get(1).expect("a carta");
    let question = entry.question().expect("a pergunta");
    assert_eq!(entry.choices(question), []);
}

#[test]
fn a_card_the_bank_no_longer_has_is_sent_as_new() {
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    save(&mut batch, 1);
    batch.add_one(1);
    batch.next_write(1).expect("a soma");
    assert!(!wrote(&mut batch, 1, Ok(Kept::Outdated { card: None })));
    let entry = batch.get(1).expect("a carta");
    assert!(entry.is_missing() && entry.error.is_some());
    assert_eq!((batch.count(), batch.can_finish()), (0, false));
    batch.retry(1);
    let ask = batch.next_write(1).expect("de novo");
    assert_eq!((ask.seen, ask.copies), (None, 2));
    wrote(&mut batch, 1, Ok(done(1)));
    assert_eq!(batch.count(), 2);
}

#[test]
fn a_correction_without_the_line_leaves_first_and_then_enters() {
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    batch.add_one(1);
    save(&mut batch, 1);
    correct(&mut batch, 1, "Raposa", "149");
    batch.next_write(1).expect("a correção");
    wrote(&mut batch, 1, Ok(Kept::LineGone));
    say_yes(&mut batch, 1);
    let first = batch.next_write(1).expect("a leva sem elas");
    assert_eq!((first.copies, first.take_anyway), (0, Some(LineSeen::Gone)));
    assert!(wrote(&mut batch, 1, Ok(done(2))));
    let then = batch.next_write(1).expect("as novas");
    assert_eq!((then.copies, then.take_anyway), (2, None));
    let number = then.entry.and_then(|entry| Some(entry.print?.number));
    assert_eq!(number.as_deref(), Some("149"));
}

#[test]
fn the_yes_is_for_the_line_that_was_seen() {
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    save(&mut batch, 1);
    batch.undo(1);
    let block = |batch: &Batch| batch.get(1)?.block.clone();
    batch.next_write(1).expect("a retirada");
    wrote(&mut batch, 1, Ok(touched(5)));
    let old = block(&batch)
        .and_then(|block| block.seen())
        .expect("a linha");
    // Ela mudou outra vez, e a pergunta se refez.
    batch.unblock(1, Some(&old));
    let ask = batch.next_write(1).expect("a retirada");
    assert_eq!(ask.take_anyway.as_ref(), Some(&old));
    wrote(&mut batch, 1, Ok(touched(4)));
    for stale in [&old, &LineSeen::Gone] {
        batch.unblock(1, Some(stale));
        assert!(block(&batch).is_some() && batch.next_write(1).is_none());
    }
}

#[test]
fn the_bank_never_hears_copies_of_a_question() {
    let mut batch = opened();
    batch.decide(1, doubt("Raposa"));
    let mut card = batch
        .get(1)
        .and_then(super::Entry::wanted)
        .expect("a pergunta");
    card.copies = 2;
    assert_eq!(bank::ask(&card, sending(1)).copies, 0);
}

#[test]
fn a_lost_request_is_not_mistaken_for_another_change() {
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    save(&mut batch, 1);
    batch.add_one(1);
    let sent = batch.next_write(1).expect("a soma");
    wrote(&mut batch, 1, Err(StoreError::Interrupted));
    batch.retry(1);
    batch.next_write(1).expect("a soma de novo");
    // Entretanto, outra janela pôs três.
    let mut card = banked(&sent, 5);
    card.copies = 3;
    assert!(!wrote(&mut batch, 1, Ok(outdated(card))));
    let entry = batch.get(1).expect("a carta");
    assert!(entry.was_outdated() && entry.is_settled());
    assert_eq!(entry.copies, 3);
}

/// Duas cartas guardadas, e a linha da primeira já não existe.
fn without_a_line() -> Batch {
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    batch.decide(2, enter("Coruja", "12"));
    let asks = [1, 2].map(|no| batch.next_write(no).expect("o pedido"));
    let cards = asks.iter().map(|ask| banked(ask, 1)).collect();
    let prints = index(&batch);
    let mut batch = Batch::default();
    batch.load(bank::batch(bank_read(cards, vec![1]), &prints));
    batch
}

#[test]
fn a_line_that_is_gone_is_known_when_the_batch_opens() {
    let mut batch = without_a_line();
    let has_no_line = |batch: &Batch| batch.get(1).is_some_and(super::Entry::has_no_line);
    assert!(has_no_line(&batch) && batch.get(2).is_some_and(super::Entry::has_copy));
    // Não conta, não pede nada e não segura o fim da leva.
    assert_eq!((batch.count(), asking(&batch)), (1, None));
    assert!(batch.can_finish() && batch.unsaved() == Unsaved::default());
    // Somar uma pergunta antes, e "Deixar como está" não a traz de volta.
    batch.add_one(1);
    batch.next_write(1).expect("a soma");
    wrote(&mut batch, 1, Ok(Kept::LineGone));
    batch.unblock(1, None);
    assert!(has_no_line(&batch) && batch.can_finish());
    // A linha voltou, com o "Desfazer" da coleção: o banco aceita.
    batch.add_one(1);
    save(&mut batch, 1);
    assert_eq!((has_no_line(&batch), batch.count()), (false, 3));
}

#[test]
fn a_change_that_does_not_look_for_the_line_does_not_bring_it_back() {
    let mut batch = without_a_line();
    // Só o que se disse das outras muda.
    batch.entries[0].against.push(2);
    save(&mut batch, 1);
    assert!(batch.get(1).is_some_and(super::Entry::has_no_line));
    assert_eq!(batch.count(), 1);
}

#[test]
fn a_batch_that_cannot_be_read_only_closes_by_hand() {
    let bad = || StoreError::UnreadableBatch(leaf("leva"));
    // Ao abrir, ao gravar uma carta e ao gravar os padrões.
    let mut fresh = Batch::default();
    fresh.found_unreadable(&leaf("leva"));
    let mut wrote_one = opened();
    wrote_one.decide(1, enter("Raposa", "146"));
    save(&mut wrote_one, 1);
    wrote_one.decide(2, enter("Coruja", "12"));
    wrote_one.next_write(2).expect("a carta");
    wrote(&mut wrote_one, 2, Err(bad()));
    let mut changed = opened();
    let id = changed.begin_defaults().expect("os padrões");
    changed.answered_defaults(&id, &first_defaults(), &Err(bad()));
    assert_eq!(wrote_one.unsaved().out, ["Coruja"]);
    for mut batch in [fresh, wrote_one, changed] {
        assert_eq!(batch.stuck(), Some(Stuck::Unreadable));
        assert_eq!(batch.id(), &leaf("leva"));
        // A falha ao fechar deixa tentar de novo, e não solta a leva.
        for error in [StoreError::NoSpace, StoreError::Interrupted] {
            assert_eq!(batch.begin_end(), Some(leaf("leva")));
            assert_eq!(batch.begin_end(), None);
            assert!(!batch.ended(&leaf("leva"), Err(error.clone())));
            assert_eq!(batch.stuck(), Some(Stuck::Unreadable));
            assert_eq!(batch.end_error(), Some(&error));
        }
        batch.begin_end().expect("de novo");
        assert!(batch.ended(&leaf("leva"), Ok(())));
        assert!(batch.stuck().is_none() && !batch.is_loaded());
    }
}

#[test]
fn the_unreadable_answer_of_another_batch_does_not_stop_this_one() {
    let mut batch = opened();
    batch.found_unreadable(&leaf("outra"));
    assert_eq!(batch.stuck(), None);
    // Nem desfaz o que já se sabe.
    batch.found_over();
    batch.found_unreadable(&leaf("leva"));
    assert_eq!(batch.stuck(), Some(Stuck::Over));
}

/// A marca não separa duas leituras da mesma carta, de nenhum dos lados.
#[test]
fn a_proxy_read_again_still_asks() {
    for (is_first, is_second) in [(true, false), (false, true)] {
        let mut batch = opened();
        let set = |batch: &mut Batch, proxy| {
            let defaults = Defaults {
                proxy,
                ..first_defaults()
            };
            batch.set_defaults(&defaults);
        };
        batch.decide(1, enter("Raposa", "146"));
        save(&mut batch, 1);
        batch.set_proxy(1, is_first);
        save(&mut batch, 1);
        set(&mut batch, is_second);
        batch.decide(2, enter("Raposa", "146"));
        let copies = batch.copies_asked(2).expect("a pergunta");
        assert!(copies.is_repeated);
        // A que é a mesma continua a ser, com a marca da outra trocada.
        batch.count_copies(&copies.seen, 0);
        batch.set_proxy(1, !is_first);
        let state = batch.get(2).and_then(|entry| entry.state.clone());
        assert!(matches!(state, Some(CardState::Same(_))), "{state:?}");
    }
}

/// A pergunta marcada continua a perguntar se é a mesma, e a resposta do leitor que chega depois
/// entra com a marca.
#[test]
fn a_marked_question_is_still_the_same_card() {
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    save(&mut batch, 1);
    batch.decide(2, doubt("Raposa"));
    assert!(batch.repeated(2).is_some());
    batch.set_proxy(2, true);
    assert!(batch.repeated(2).is_some());
    batch.named(3, "Coruja".to_owned(), None);
    batch.gone(3);
    batch.set_proxy(3, true);
    batch.decide(3, enter("Coruja", "12"));
    let entered = batch.get(3).and_then(|entry| entry.entered());
    assert!(entered.is_some_and(|entered| entered.proxy));
}

/// A marcada antes de se gravar pela primeira vez já não é só o que o leitor deu.
#[test]
fn a_marked_card_counts_as_corrected() {
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    let sent = batch.next_write(1).expect("o pedido");
    assert!(sent.is_auto);
    wrote(&mut batch, 1, Err(StoreError::NoSpace));
    batch.set_proxy(1, true);
    let sent = batch.next_write(1).expect("o pedido");
    assert!(!sent.is_auto);
    assert!(sent.entry.is_some_and(|entry| entry.proxy));
}

/// Vale o que a última resposta disse da primeira opção, e não o da que ela trocou.
#[test]
fn the_last_answer_says_if_the_first_is_likely() {
    for is_first_likely in [true, false] {
        let mut batch = opened();
        for is_first_likely in [!is_first_likely, is_first_likely] {
            batch.decide(
                1,
                Decision {
                    is_first_likely,
                    ..doubt("Opt")
                },
            );
        }
        let told = &batch.entries[0].read.told;
        assert_eq!(told.is_first_likely, is_first_likely);
    }
}

/// A de duas faces com dois títulos: em ordem alfabética, o do verso vem antes.
#[test]
fn the_printed_name_is_the_one_in_front() {
    let titled = |titles: &[&str]| Print {
        titles: titles.iter().map(|title| (*title).to_owned()).collect(),
        ..print("Raposa // Lobo", "146")
    };
    let back = "Amigo Fiel";
    let whole = "Cavaleiro do Vale // Amigo Fiel";
    let both = titled(&[back, whole]);
    assert_eq!(printed_name(&both), Some("Cavaleiro do Vale"));
    assert_eq!(printed_name(&titled(&[back])), Some(back));
    assert_eq!(printed_name(&titled(&[])), None);
}

/// O impresso aparece assim que se lê, e some com a decisão de outra carta.
#[test]
fn the_title_read_shows_before_the_edition_is_known() {
    let with = |title: Option<&str>, name: &str| {
        let mut batch = opened();
        batch.named(1, "Raposa".to_owned(), Some("Cavaleiro do Vale"));
        assert_eq!(
            batch.get(1).and_then(|entry| entry.printed()),
            Some("Cavaleiro do Vale")
        );
        let title = title.map(str::to_owned);
        batch.decide(
            1,
            Decision {
                title,
                ..doubt(name)
            },
        );
        batch
            .get(1)
            .and_then(|entry| entry.printed())
            .map(str::to_owned)
    };
    assert_eq!(with(None, "Raposa").as_deref(), Some("Cavaleiro do Vale"));
    assert_eq!(
        with(Some("Amigo Fiel"), "Raposa").as_deref(),
        Some("Amigo Fiel")
    );
    assert_eq!(with(None, "Coruja"), None);

    let mut batch = opened();
    batch.named(1, "Raposa // Lobo".to_owned(), Some("Raposa"));
    assert_eq!(batch.get(1).and_then(|entry| entry.printed()), None);
}

/// A de um idioma só entre os dois que o leitor deixou em aberto, ou a que tem os dois.
fn either(name: &str, langs: &[&str]) -> Decision {
    let mut outcome = in_lang(enter(name, "146"), "en").outcome;
    if let Outcome::Enter(print) = &mut outcome {
        print.langs.retain(|known| langs.contains(&&*known.lang));
    }
    decision(outcome)
}

fn some_prints(numbers: &[&str]) -> Decision {
    decision(Outcome::AskPrint {
        prints: numbers.iter().map(|one| print("Raposa", one)).collect(),
        has_more: false,
    })
}

#[test]
fn a_better_answer_replaces_the_question_nobody_answered() {
    let options = |batch: &Batch| {
        batch
            .get(1)
            .and_then(|one| Some(one.question()?.prints.len()))
    };
    let mut batch = opened();
    batch.decide(1, decision(Outcome::NoAnswer));
    batch.decide(1, some_prints(&["146", "149", "152"]));
    assert_eq!(options(&batch), Some(3));
    // Outra que não diz mais não troca nada.
    for worse in [
        decision(Outcome::NoAnswer),
        some_prints(&["146", "149", "152"]),
        some_prints(&["146", "301"]),
    ] {
        assert_eq!(decide(&mut batch, 1, worse), None);
    }
    assert_eq!(decide(&mut batch, 1, some_prints(&["146", "149"])), Some(1));
    assert_eq!(options(&batch), Some(2));
    // Com a pergunta aberta, ela não muda debaixo do dedo.
    batch.hold(Some(1));
    assert_eq!(decide(&mut batch, 1, enter("Raposa", "146")), None);
    batch.hold(None);
    batch.decide(1, enter("Raposa", "146"));
    batch.decide(1, enter("Raposa", "146"));
    assert_eq!(save(&mut batch, 1), [1]);
    assert_eq!(batch.waiting().len(), 0);
    // Do "nada" com o nome lido também se sai.
    batch.named(2, "Coruja".to_owned(), None);
    batch.decide(2, decision(Outcome::NoAnswer));
    assert_eq!(batch.waiting(), [(Doubt::Edition, 2)]);
    batch.decide(2, enter("Coruja", "12"));
    assert!(is_in(&batch, 2));
    // Nem enquanto se busca o nome da que não se leu.
    batch.decide(4, decision(Outcome::NoAnswer));
    batch.hold(Some(4));
    assert_eq!(decide(&mut batch, 4, enter("Lobo", "88")), None);
    batch.hold(None);
    // O que a pessoa respondeu vale.
    batch.decide(3, some_prints(&["200", "201"]));
    batch.cancel(3);
    assert_eq!(decide(&mut batch, 3, enter("Raposa", "200")), None);
}

#[test]
fn the_language_is_asked_only_when_nobody_knows_it() {
    let mut batch = opened();
    batch.decide(1, either("Raposa", &["en", "pt"]));
    batch.decide(2, either("Coruja", &["pt"]));
    batch.decide(3, in_lang(enter("Lobo", "88"), "pt"));
    assert_eq!(batch.waiting(), [(Doubt::Lang, 1)]);
    let lang = |batch: &Batch, no| batch.get(no)?.entered()?.lang.clone();
    assert_eq!(lang(&batch, 2).as_deref(), Some("pt"));
    batch.answer_lang(1, "pt");
    assert_eq!(lang(&batch, 1).as_deref(), Some("pt"));
    assert_eq!(save(&mut batch, 1), [1]);
    // O da leva responde, e o que se leu na carta vale mais que ele.
    let mut batch = opened();
    batch.set_defaults(&Defaults {
        lang: Some("en".to_owned()),
        ..first_defaults()
    });
    batch.decide(1, either("Raposa", &["en", "pt"]));
    batch.decide(2, in_lang(enter("Lobo", "88"), "pt"));
    assert_eq!(lang(&batch, 1).as_deref(), Some("en"));
    assert_eq!(lang(&batch, 2).as_deref(), Some("pt"));
}

/// O nome, ou o rodapé, em português numa edição que só consta em inglês.
#[test]
fn a_card_that_says_another_language_does_not_enter() {
    for lang in [None, Some("en")] {
        for maybe in [vec![], vec!["en", "pt"]] {
            let mut batch = opened();
            batch.set_defaults(&Defaults {
                lang: lang.map(str::to_owned),
                ..first_defaults()
            });
            let mut other = either("Raposa", &["en"]);
            other.lang = None;
            other.maybe_langs = maybe.into_iter().map(str::to_owned).collect();
            batch.decide(1, other);
            assert_eq!(batch.waiting(), [(Doubt::Edition, 1)]);
            assert!(!is_likely(&batch));
            pick(&mut batch, 1, 0);
            let lang = batch.get(1).and_then(|entry| entry.entered()?.lang.clone());
            assert_eq!(lang.as_deref(), Some("en"));
        }
    }
}

/// A primeira das opções da pergunta se destaca?
fn is_likely(batch: &Batch) -> bool {
    let entry = batch.get(1).expect("a carta");
    let choices = entry.question().map(|asked| entry.choices(asked));
    entry.is_first_likely(&choices.unwrap_or_default())
}

#[test]
fn the_first_edition_stands_out_only_if_the_reader_says_so() {
    let likely = |numbers: &[&str], is_first_likely| Decision {
        is_first_likely,
        lang: Some(ReadLang {
            lang: "en".to_owned(),
            is_known: false,
        }),
        ..some_prints(numbers)
    };
    for numbers in [&["146"][..], &["146", "149"]] {
        for is_first_likely in [true, false] {
            let mut batch = opened();
            batch.decide(1, likely(numbers, is_first_likely));
            assert_eq!(is_likely(&batch), is_first_likely);
            save(&mut batch, 1);
            assert_eq!(is_likely(&reopened(&batch)), is_first_likely);
        }
    }
    // A resposta nova não troca a lista, e tira o destaque.
    let mut batch = opened();
    batch.decide(1, likely(&["146", "149"], true));
    batch.decide(1, likely(&["146", "149"], false));
    assert!(!is_likely(&batch));
    save(&mut batch, 1);
    assert!(!is_likely(&reopened(&batch)));
    // Noutra ordem, ou sem a primeira, a que se vê não é a que o leitor apontou.
    batch.decide(1, likely(&["146", "149"], true));
    let entry = batch.get(1).expect("a carta");
    let mut choices = entry.choices(entry.question().expect("a pergunta"));
    assert!(entry.is_first_likely(&choices));
    choices.reverse();
    assert!(!entry.is_first_likely(&choices));
    assert!(!entry.is_first_likely(&choices[..1]));
    assert!(!entry.is_first_likely(&[]));
    // Em inglês ou português, a que só saiu em inglês serve. Em português, não.
    let in_english = |maybe: &[&str]| Decision {
        lang: None,
        maybe_langs: maybe.iter().map(|lang| (*lang).to_owned()).collect(),
        ..likely(&["146", "149"], true)
    };
    for (maybe, is_kept) in [(&["en", "pt"][..], true), (&["ja"], false), (&[], false)] {
        let mut batch = opened();
        batch.decide(1, in_english(maybe));
        assert_eq!(is_likely(&batch), is_kept, "{maybe:?}");
    }
    // Sem o nome, pode não ser nenhuma.
    let mut batch = opened();
    let why = Why::NameNotRead;
    batch.decide(
        1,
        Decision {
            why,
            ..likely(&["146"], true)
        },
    );
    assert!(!is_likely(&batch));
}

#[test]
fn the_picture_is_of_the_only_print_there_can_be() {
    let shown = |decision: Decision| {
        let mut batch = opened();
        batch.decide(1, decision);
        let entry = batch.get(1)?;
        entry.only_print().map(|print| print.number.clone())
    };
    assert_eq!(shown(some_prints(&["146"])).as_deref(), Some("146"));
    assert_eq!(shown(some_prints(&["146", "149"])), None);
    let mut unread = some_prints(&["146"]);
    unread.why = Why::NameNotRead;
    assert_eq!(shown(unread), None);
}

#[test]
fn the_same_answer_for_many_is_undone_at_once() {
    let mut batch = opened();
    for (reading, name) in [(1, "Raposa"), (2, "Coruja"), (3, "Lobo")] {
        batch.decide(reading, either(name, &["en", "pt"]));
    }
    let nos = [1, 2, 3];
    let answer = Answer::Lang("pt".to_owned());
    assert_eq!(batch.that_accept(&nos, &answer), nos);
    let none = batch.that_accept(&nos, &Answer::Lang("ja".to_owned()));
    assert_eq!(none.len(), 0);
    batch.gesture(|batch| batch.answer_all(&nos, &answer));
    assert!(nos.iter().all(|no| is_in(&batch, *no)));
    for no in nos {
        assert_eq!(save(&mut batch, no), [1]);
    }
    assert_eq!(batch.undo_last(), 3);
    assert_eq!(batch.waiting().len(), 3);
    for no in nos {
        assert_eq!(save(&mut batch, no), [0]);
    }
    assert_eq!(batch.count(), 0);
    assert!(!batch.can_undo());
}

#[test]
fn a_canceled_reading_comes_back_as_it_was() {
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    batch.decide(2, doubt("Coruja"));
    batch.named(3, "Lobo".to_owned(), None);
    for no in [1, 2] {
        batch.add_one(no);
        let before = (batch.get(no).cloned(), batch.waiting());
        batch.gesture(|batch| batch.cancel(no));
        assert!(!is_in(&batch, no) || batch.get(no).is_some_and(|one| one.copies == 0));
        assert_eq!(batch.undo_last(), 1);
        assert_eq!((batch.get(no).cloned(), batch.waiting()), before);
    }
    // A que ainda se lia: a resposta que chega depois de cancelar não a põe na leva.
    batch.gesture(|batch| batch.cancel(3));
    assert_eq!(decide(&mut batch, 3, enter("Lobo", "88")), None);
    batch.undo_last();
    assert_eq!(batch.waiting().last(), Some(&(Doubt::Edition, 3)));
    // O que mudou depois do gesto já não se desfaz.
    batch.gesture(|batch| batch.add_one(1));
    batch.undo(1);
    assert_eq!((batch.can_undo(), batch.undo_last()), (false, 0));
}

#[test]
fn a_canceled_reading_comes_back_as_the_line_was() {
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    save(&mut batch, 1);
    batch.gesture(|batch| batch.cancel(1));
    let mut ask = batch.next_write(1).expect("tira");
    // Marcaram a linha como proxy na coleção.
    ask.entry.as_mut().expect("a que sai").proxy = true;
    let card = Box::new(banked(&ask, next(&ask)));
    let written = None;
    wrote(&mut batch, 1, Ok(Kept::Done { card, written }));
    assert_eq!(batch.undo_last(), 1);
    let entry = batch.get(1).expect("a carta");
    let now = entry.entered().map(|now| now.proxy);
    assert_eq!((entry.copies, now), (1, Some(true)));
}

#[test]
fn a_refused_reading_is_not_the_new_one_again() {
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    assert!(batch.can_reread(1));
    batch.gesture(|batch| batch.refuse(1));
    assert!(!batch.can_reread(1));
    batch.decide(2, enter("Raposa", "146"));
    assert!(is_in(&batch, 2));
    assert_eq!(batch.waiting().len(), 0);
    // Só cancelada, a mesma carta de novo pergunta.
    batch.cancel(2);
    batch.decide(3, enter("Raposa", "146"));
    assert_eq!(batch.waiting(), [(Doubt::Copies, 3)]);
    // De outra abertura da câmera, o leitor já não a conhece.
    batch.decide(4, enter("Coruja", "12"));
    batch.start_count();
    assert!(!batch.can_reread(4));
}

#[test]
fn a_batch_ends_without_what_nobody_checked() {
    let mut batch = opened();
    batch.decide(1, enter("Ponte", "201"));
    batch.decide(2, doubt("Raposa"));
    batch.decide(3, decision(Outcome::NoAnswer));
    batch.decide(4, enter("Coruja", "12"));
    batch.decide(5, enter("Coruja", "12"));
    for no in 1..=5 {
        save(&mut batch, no);
    }
    assert!(!batch.can_finish());
    batch.leave_waiting();
    for no in 1..=5 {
        save(&mut batch, no);
    }
    assert!(batch.can_finish());
    assert_eq!(batch.count(), 2);
}

#[test]
fn the_last_copy_only_leaves_by_canceling() {
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    batch.add_one(1);
    batch.remove_one(1);
    batch.remove_one(1);
    batch.set_condition(1, CardCondition::Damaged);
    let entry = batch.get(1).expect("a carta");
    let condition = entry.entered().map(|entered| entered.condition);
    assert_eq!((entry.copies, condition), (1, Some(CardCondition::Damaged)));
}

#[test]
fn undoing_all_other_copies_brings_back_the_whole_group() {
    let mut batch = opened();
    for reading in 1..=3 {
        batch.decide(reading, enter("Raposa", "146"));
    }
    for reading in 4..=5 {
        batch.decide(reading, enter("Coruja", "12"));
    }
    save_all(&mut batch);
    let before = (batch.waiting(), copies(&batch));
    let nos: Vec<_> = batch.waiting().into_iter().map(|(_, no)| no).collect();
    assert_eq!((&*nos, before.1), (&[2, 5][..], 2));
    batch.gesture(|batch| batch.answer_all(&nos, &Answer::Copies));
    save_all(&mut batch);
    assert_eq!(copies(&batch), 5);
    assert!(batch.undo_last() > 0);
    save_all(&mut batch);
    assert_eq!((batch.waiting(), copies(&batch)), before);
}

#[test]
fn the_new_reading_closes_the_undo_of_the_refused_one() {
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    batch.gesture(|batch| batch.refuse(1));
    assert!(batch.can_undo());
    // Basta a leitura nova começar: ela ainda pode entrar.
    batch.named(2, "Raposa".to_owned(), None);
    assert!(!batch.can_undo());
    batch.decide(2, enter("Raposa", "149"));
    assert_eq!((batch.undo_last(), copies(&batch)), (0, 1));
    // Um gesto comum continua a valer com outra carta na câmera.
    batch.gesture(|batch| batch.cancel(2));
    batch.decide(3, enter("Coruja", "12"));
    assert!(batch.can_undo());
}

#[test]
fn a_batch_ends_without_the_same_as_what_nobody_checked() {
    let mut batch = opened();
    batch.decide(1, doubt("Raposa"));
    batch.decide(2, enter("Raposa", "146"));
    count(&mut batch, 2, 0);
    save_all(&mut batch);
    assert_eq!((same(&batch, 2), batch.waiting().len()), (Some(1), 1));
    batch.leave_waiting();
    save_all(&mut batch);
    assert!(batch.can_finish());
    assert_eq!(batch.count(), 0);
}

#[test]
fn undoing_a_canceled_card_brings_back_the_ones_that_were_the_same() {
    let mut batch = opened();
    batch.decide(1, enter("Raposa", "146"));
    batch.decide(2, enter("Raposa", "146"));
    count(&mut batch, 2, 0);
    batch.gesture(|batch| batch.cancel(1));
    save_all(&mut batch);
    assert_eq!(batch.waiting().len(), 1);
    assert!(batch.undo_last() > 0);
    save_all(&mut batch);
    assert_eq!((same(&batch, 2), copies(&batch)), (Some(1), 1));
    assert!(batch.can_finish());
}

/// O que se diz da imagem: nada, "apaga", ou por que fica e o número que a pessoa disse.
fn image(batch: &mut Batch, no: u32) -> String {
    let Some(ask) = batch.image_ask(no) else {
        return String::new();
    };
    let Some((why, right)) = ask.keep else {
        return "apaga".to_owned();
    };
    let number = right
        .and_then(|right| right.print)
        .map(|(_, number)| number);
    format!("{why:?} {}", number.unwrap_or_default())
}

fn edition(batch: &Batch, no: u32, number: &str) -> Entered {
    let name = batch.get(no).and_then(|entry| entry.name.clone());
    let mut entered = batch.get(no).and_then(|entry| entry.entered().cloned());
    let entered = entered.get_or_insert_with(|| {
        let question = batch.get(no).and_then(|entry| entry.question().cloned());
        let all = batch
            .get(no)
            .expect("a carta")
            .choices(&question.expect("a pergunta"));
        all.into_iter().next().expect("uma opção")
    });
    entered.print = print(&name.expect("o nome"), number);
    entered.clone()
}

#[test]
fn only_doubts_and_corrections_keep_the_image() {
    let mut batch = opened();
    batch.opened(7);
    batch.decide(1, enter("Raposa", "146"));
    assert_eq!(image(&mut batch, 1), "", "a que entrou certa");
    let to = edition(&batch, 1, "149");
    batch.gesture(|batch| batch.pick(1, to, true));
    let fixed = "Corrected 149";
    assert_eq!(image(&mut batch, 1), fixed);
    assert_eq!(image(&mut batch, 1), "", "só quando muda");
    batch.undo_last();
    assert_eq!(image(&mut batch, 1), "apaga", "desfeita, apaga");
    // O estado de conservação, as cópias e sair da leva não são correção da leitura.
    batch.gesture(|batch| batch.set_condition(1, CardCondition::Damaged));
    batch.add_one(1);
    assert_eq!(image(&mut batch, 1), "");
    batch.gesture(|batch| batch.cancel(1));
    assert_eq!(image(&mut batch, 1), "");
}

#[test]
fn a_doubt_keeps_the_image_until_the_reader_answers_it_by_itself() {
    let mut batch = opened();
    batch.opened(7);
    let asked = "Doubt ";
    batch.decide(1, doubt("Raposa"));
    assert_eq!(image(&mut batch, 1), asked);
    let to = edition(&batch, 1, "149");
    batch.gesture(|batch| batch.pick(1, to, true));
    let told = "Doubt 149";
    assert_eq!(image(&mut batch, 1), told);
    batch.undo_last();
    assert_eq!(image(&mut batch, 1), asked, "a pergunta volta");
    batch.gesture(|batch| batch.cancel(1));
    assert_eq!(image(&mut batch, 1), "", "cancelada, fica");
    batch.decide(2, doubt("Coruja"));
    assert_eq!(image(&mut batch, 2), asked);
    batch.decide(2, enter("Coruja", "146"));
    assert_eq!(image(&mut batch, 2), "apaga", "resolvida sem ninguém");
}

#[test]
fn a_copy_doubt_keeps_no_image_and_a_reread_does() {
    let mut batch = opened();
    batch.opened(7);
    batch.decide(1, enter("Raposa", "146"));
    batch.decide(2, enter("Raposa", "146"));
    assert_eq!(batch.waiting().len(), 1);
    assert_eq!(image(&mut batch, 2), "");
    count(&mut batch, 2, 2);
    assert_eq!(image(&mut batch, 2), "", "é outra cópia");
    batch.gesture(|batch| batch.refuse(1));
    let keep = batch.image_reread(1).and_then(|ask| ask.keep);
    assert_eq!(keep, Some((KeepWhy::Reread, None)));
    assert_eq!(image(&mut batch, 1), "");
    batch.undo_last();
    assert_eq!(image(&mut batch, 1), "apaga", "desfeita, apaga");
}

#[test]
fn a_card_of_another_opening_keeps_its_own_number() {
    let mut batch = opened();
    batch.decide(1, doubt("Raposa"));
    assert_eq!(batch.image_ask(1), None, "sem a abertura");
    batch.start_count();
    batch.opened(8);
    batch.decide(1, doubt("Coruja"));
    assert!(batch.image_ask(2).is_some());
    batch.start_count();
    batch.opened(9);
    let to = edition(&batch, 2, "149");
    batch.gesture(|batch| batch.pick(2, to, true));
    assert_eq!(batch.image_ask(2), None, "de antes");
}

#[test]
fn a_second_answer_to_a_doubt_is_a_correction() {
    let mut batch = opened();
    batch.opened(7);
    batch.decide(1, doubt("Raposa"));
    assert_eq!(image(&mut batch, 1), "Doubt ");
    for (number, told) in [("149", "Doubt 149"), ("150", "Corrected 150")] {
        let to = edition(&batch, 1, number);
        batch.gesture(|batch| batch.pick(1, to, true));
        assert_eq!(image(&mut batch, 1), told);
    }
    batch.undo_last();
    assert_eq!(image(&mut batch, 1), "Doubt 149");
}

#[test]
fn an_image_that_was_not_kept_is_told_again_at_the_next_change() {
    let mut batch = opened();
    batch.opened(7);
    batch.decide(1, doubt("Raposa"));
    assert_eq!(image(&mut batch, 1), "Doubt ");
    batch.image_failed(1, 6);
    assert_eq!(image(&mut batch, 1), "", "a falha é de outra abertura");
    batch.image_failed(1, 7);
    assert_eq!(image(&mut batch, 1), "Doubt ");
    assert_eq!(image(&mut batch, 1), "");
}

#[test]
fn a_language_read_later_reaches_the_question_of_one_option() {
    let mut batch = opened();
    batch.decide(1, some_prints(&["146"]));
    let asked = |batch: &Batch| {
        let entry = batch.get(1).expect("a carta");
        let lang = entry.read.told.lang.clone();
        (entry.question().and_then(|one| one.lang.clone()), lang)
    };
    assert_eq!(asked(&batch), (None, None));
    // A mesma impressão, num idioma que o índice não tem nela.
    let mut read = enter("Raposa", "146");
    read.lang = Some(ReadLang {
        lang: "ja".to_owned(),
        is_known: false,
    });
    batch.decide(1, read);
    let japanese = Some("ja".to_owned());
    assert_eq!(asked(&batch), (japanese.clone(), japanese.clone()));
    // Quem não leu idioma nenhum não o apaga, e a pergunta aberta não muda.
    batch.decide(1, some_prints(&["146"]));
    assert_eq!(asked(&batch).0, japanese);
    batch.hold(Some(1));
    let mut other = enter("Raposa", "146");
    other.lang = Some(ReadLang {
        lang: "de".to_owned(),
        is_known: false,
    });
    batch.decide(1, other);
    assert_eq!(asked(&batch).0, japanese);
}

/// A que o leitor provou foil pela estrela, com estes acabamentos.
fn starred(name: &str, finishes: &[CardFinish]) -> Decision {
    let mut decision = in_lang(enter(name, "146"), "en");
    if let Outcome::Enter(print) = &mut decision.outcome {
        print.finishes = finishes.to_vec();
    }
    Decision {
        is_foil: true,
        maybe_foil: true,
        ..decision
    }
}

const BOTH: [CardFinish; 2] = [CardFinish::Nonfoil, CardFinish::Foil];

/// Uma leva com este acabamento, e a estrela lida na primeira.
fn with_star(finish: Option<CardFinish>, finishes: &[CardFinish]) -> Batch {
    let mut batch = opened();
    batch.set_defaults(&Defaults {
        finish,
        is_finish_auto: false,
        ..first_defaults()
    });
    batch.decide(1, starred("Raposa", finishes));
    batch
}

fn finish_in(batch: &Batch, no: u32) -> Option<CardFinish> {
    Some(batch.get(no)?.entered()?.finish)
}

fn sign_of(batch: &Batch, no: u32, sign: ProxySign) -> ProxyMark {
    let read = &batch.get(no).expect("a carta").read;
    ProxyMark {
        set: read.prints[0].set.clone(),
        number: read.prints[0].number.clone(),
        clue: ProxyClue::Printed,
        sign,
    }
}

#[test]
fn the_star_enters_with_the_only_shiny_finish() {
    use CardFinish::{Etched, Foil, Nonfoil};
    for (batch_finish, finishes, expected) in [
        (None, &[Nonfoil, Foil][..], Some(Foil)),
        (None, &[Nonfoil, Etched], Some(Etched)),
        // Vale mais que o da leva.
        (Some(Foil), &[Nonfoil, Etched], Some(Etched)),
        (Some(Etched), &[Nonfoil, Foil], Some(Foil)),
        // "Comuns" é a pessoa que diz, e entre dois brilhantes não se sabe.
        (Some(Nonfoil), &[Nonfoil, Foil], None),
        (None, &[Nonfoil, Foil, Etched], None),
    ] {
        let mut batch = with_star(batch_finish, finishes);
        assert_eq!(
            finish_in(&batch, 1),
            expected,
            "{batch_finish:?} {finishes:?}"
        );
        let sent = save(&mut batch, 1);
        assert_eq!(sent, [u32::from(expected.is_some())]);
        assert_eq!(finish_in(&reopened(&batch), 1), expected);
    }
    // Sem a prova, a estrela continua perguntando.
    let mut batch = opened();
    batch.set_defaults(&Defaults {
        finish: None,
        is_finish_auto: false,
        ..first_defaults()
    });
    let is_foil = false;
    batch.decide(
        1,
        Decision {
            is_foil,
            ..starred("Raposa", &BOTH)
        },
    );
    assert_eq!(batch.waiting(), [(Doubt::Finish, 1)]);
    // E a resposta seguinte, com ela, responde à pergunta.
    batch.decide(1, starred("Raposa", &BOTH));
    assert_eq!(finish_in(&batch, 1), Some(Foil));
}

#[test]
fn the_star_says_nothing_in_a_batch_of_proxies() {
    let mut batch = opened();
    batch.set_defaults(&Defaults {
        finish: None,
        is_finish_auto: false,
        proxy: true,
        ..first_defaults()
    });
    batch.decide(1, starred("Raposa", &BOTH));
    assert_eq!(batch.waiting(), [(Doubt::Finish, 1)]);
}

/// A pessoa diz o acabamento, e nem outra resposta, nem um sinal, nem reabrir a leva o mudam.
#[test]
fn what_the_person_says_beats_the_star() {
    for finish in BOTH {
        let mut batch = with_star(None, &BOTH);
        save(&mut batch, 1);
        let entered = batch.get(1).and_then(|entry| entry.entered().cloned());
        let entered = entered.expect("entrou");
        batch.pick(1, Entered { finish, ..entered }, true);
        save(&mut batch, 1);
        for mut batch in [reopened(&batch), batch] {
            batch.decide(1, starred("Raposa", &BOTH));
            assert_eq!(finish_in(&batch, 1), Some(finish));
            batch.marked(1, sign_of(&batch, 1, ProxySign::Doubt));
            assert_eq!(finish_in(&batch, 1), Some(finish));
        }
    }
}

#[test]
fn a_sign_of_proxy_takes_the_star_back() {
    for sign in [ProxySign::Doubt, ProxySign::Certain] {
        let mut batch = with_star(None, &BOTH);
        batch.set_condition(1, CardCondition::SlightlyPlayed);
        batch.add_one(1);
        assert_eq!(save(&mut batch, 1), [2]);
        batch.marked(1, sign_of(&batch, 1, sign));
        // Sai da coleção, e pergunta.
        assert_eq!(batch.waiting(), [(Doubt::Finish, 1)]);
        assert_eq!(save(&mut batch, 1), [0]);
        assert_eq!(reopened(&batch).waiting(), [(Doubt::Finish, 1)]);
        let common = batch.finish_choice(1, CardFinish::Nonfoil);
        batch.pick(1, common.expect("a comum"), true);
        let entered = batch
            .get(1)
            .and_then(super::Entry::entered)
            .expect("entrou");
        assert_eq!(entered.finish, CardFinish::Nonfoil);
        assert_eq!(entered.condition, CardCondition::SlightlyPlayed);
        assert_eq!(batch.get(1).map(|entry| entry.copies), Some(2));
    }
    // Com a leva de foils, ela seria foil do mesmo jeito. Antes da resposta, nem chega a valer.
    let mut batch = with_star(Some(CardFinish::Foil), &BOTH);
    batch.marked(1, sign_of(&batch, 1, ProxySign::Doubt));
    assert_eq!(finish_in(&batch, 1), Some(CardFinish::Foil));
    let mark = sign_of(&batch, 1, ProxySign::Doubt);
    let mut batch = opened();
    batch.set_defaults(&Defaults {
        finish: None,
        is_finish_auto: false,
        ..first_defaults()
    });
    batch.marked(1, mark);
    batch.decide(1, starred("Raposa", &BOTH));
    assert_eq!(batch.waiting(), [(Doubt::Finish, 1)]);
}

/// Com o pedido falho, a carta não muda debaixo do "Tentar". Gravada, muda.
#[test]
fn the_star_waits_for_what_failed() {
    let mut batch = with_star(None, &BOTH);
    batch.next_write(1).expect("o pedido");
    wrote(&mut batch, 1, Err(StoreError::NoSpace));
    batch.marked(1, sign_of(&batch, 1, ProxySign::Doubt));
    assert_eq!(finish_in(&batch, 1), Some(CardFinish::Foil));
    batch.retry(1);
    assert_eq!(save(&mut batch, 1), [1, 0]);
    assert_eq!(batch.waiting(), [(Doubt::Finish, 1)]);
}

/// A cancelada não vira pergunta: só se voltar à leva. O "Desfazer" não esconde o sinal.
#[test]
fn the_sign_counts_after_cancel_and_undo() {
    let mut batch = with_star(None, &BOTH);
    save(&mut batch, 1);
    batch.undo(1);
    batch.marked(1, sign_of(&batch, 1, ProxySign::Doubt));
    assert_eq!(batch.waiting(), []);
    batch.redo(1);
    assert_eq!(batch.waiting(), [(Doubt::Finish, 1)]);
    let mut batch = with_star(None, &BOTH);
    let entered = batch.get(1).and_then(|entry| entry.entered().cloned());
    let finish = CardFinish::Nonfoil;
    let common = Entered {
        finish,
        ..entered.expect("entrou")
    };
    batch.gesture(|batch| batch.pick(1, common, true));
    batch.marked(1, sign_of(&batch, 1, ProxySign::Doubt));
    assert_eq!(finish_in(&batch, 1), Some(finish));
    assert_eq!(batch.undo_last(), 1);
    assert_eq!(batch.waiting(), [(Doubt::Finish, 1)]);
}

/// O padrão de quem nunca escolheu: só a dúvida pergunta.
#[test]
fn the_automatic_finish_asks_only_in_doubt() {
    for (is_foil, maybe_foil, expected) in [
        (true, true, Some(CardFinish::Foil)),
        (false, true, None),
        (false, false, Some(CardFinish::Nonfoil)),
    ] {
        let mut batch = opened();
        assert!(batch.defaults().is_finish_auto && batch.defaults().finish.is_none());
        let decision = Decision {
            is_foil,
            maybe_foil,
            ..starred("Raposa", &BOTH)
        };
        batch.decide(1, decision);
        assert_eq!(finish_in(&batch, 1), expected, "{is_foil} {maybe_foil}");
        save(&mut batch, 1);
        assert_eq!(finish_in(&reopened(&batch), 1), expected);
    }
}

/// O "Comuns" de uma leva não passa para a seguinte. O resto passa.
#[test]
fn the_next_batch_is_automatic_again() {
    for (finish, is_finish_auto, expected) in [
        (None, true, (None, true)),
        (Some(CardFinish::Nonfoil), false, (None, true)),
        (
            Some(CardFinish::Foil),
            false,
            (Some(CardFinish::Foil), false),
        ),
        (None, false, (None, false)),
    ] {
        let mut batch = opened();
        batch.set_defaults(&Defaults {
            finish,
            is_finish_auto,
            ..first_defaults()
        });
        let next = batch.following();
        let next = next.defaults();
        assert_eq!((next.finish, next.is_finish_auto), expected);
    }
}

/// Depois de o sinal a tirar, responder e desfazer volta à pergunta, e a outra linha não muda.
#[test]
fn undo_after_the_sign_brings_the_question_back() {
    let mut batch = with_star(None, &BOTH);
    batch.decide(2, starred("Coruja", &BOTH));
    batch.add_one(2);
    save(&mut batch, 1);
    save(&mut batch, 2);
    let other = batch.get(2).cloned();
    batch.marked(1, sign_of(&batch, 1, ProxySign::Doubt));
    let asked = batch.get(1).and_then(super::Entry::wanted);
    batch.gesture(|batch| pick(batch, 1, 0));
    assert_eq!(finish_in(&batch, 1), Some(CardFinish::Nonfoil));
    assert_eq!(batch.undo_last(), 1);
    assert_eq!(batch.get(1).and_then(super::Entry::wanted), asked);
    assert_eq!(batch.waiting(), [(Doubt::Finish, 1)]);
    assert_eq!(save(&mut batch, 1), [0]);
    assert_eq!(batch.get(2).cloned(), other);
    assert_eq!(save(&mut batch, 2), [0; 0]);
}
