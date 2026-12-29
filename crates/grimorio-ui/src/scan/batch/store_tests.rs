//! A leva contra o banco de verdade, vazio e em memória, com cartas inventadas. O que a tela mostra
//! tem de ser o que ficou na coleção.

use grimorio_core::{
    batch::{BatchAsk, BatchDefaults, BatchId, Kept},
    collection::{CollectionCard, CollectionEdit, LocationId, Place},
    csv::{CardCondition, CardFinish},
    scan::{Decision, Outcome, Print, PrintLang, ReadLang, Why},
    storage::StoreError,
};
use grimorio_store::Store;
use rusqlite::Connection;

use super::{Batch, Entry, Stuck, bank, first_defaults, tests::print};
use crate::scan::{CardState, Defaults, Out};

struct World {
    store: Store,
    batch: Batch,
    prints: Vec<Print>,
    dice: Dice,
}

/// Um sorteio que se repete.
struct Dice(u64);

impl Dice {
    fn below(&mut self, most: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % u64::try_from(most).expect("cabe")).expect("cabe")
    }

    fn has(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
}

fn prints() -> Vec<Print> {
    let mut prints = [
        ("Raposa", "146"),
        ("Raposa", "149"),
        ("Coruja", "12"),
        ("Lobo", "88"),
    ]
    .map(|(name, number)| print(name, number));
    // Os ids têm a forma dos do Scryfall, que o banco confere.
    let id = |at: usize| Some(format!("00000000-0000-4000-8000-{at:012}"));
    for (at, print) in prints.iter_mut().enumerate() {
        print.langs[0].id = id(at);
        // O Lobo só se conhece em inglês.
        if at < 3 {
            print.langs.push(PrintLang {
                lang: "pt".to_owned(),
                id: id(at + 100),
                finishes: print.finishes.clone(),
            });
        }
    }
    prints[3].finishes = vec![CardFinish::Foil];
    prints.to_vec()
}

impl World {
    fn new(seed: u64) -> Self {
        let conn = Connection::open_in_memory().expect("a memória");
        let mut world = Self {
            store: Store::new(conn).expect("o banco"),
            batch: Batch::default(),
            prints: prints(),
            dice: Dice(seed * 7919 + 1),
        };
        world.start(&first_defaults());
        world
    }

    fn start(&mut self, defaults: &BatchDefaults) {
        let id = BatchId(format!("leva {}", self.dice.below(1_000_000)));
        let started = self.store.start_batch(&id, defaults).expect("a leva");
        assert!(!started.is_other);
        self.open();
    }

    /// A página fecha e abre.
    fn open(&mut self) {
        let read = self.store.open_batch().expect("a leitura");
        let read = read.expect("a leva aberta");
        self.batch = Batch::default();
        self.batch.load(bank::batch(read, &self.prints));
        self.send();
    }

    /// Manda tudo o que mudou, como a tela.
    fn send(&mut self) {
        loop {
            let touched = self.batch.take_touched();
            if touched.is_empty() {
                return;
            }
            for no in touched {
                while let Some(ask) = self.batch.next_write(no) {
                    let id = self.batch.id().clone();
                    let kept = self.store.keep_batch_card(&id, &ask);
                    // Nada do que a tela monta é recusado como sem sentido.
                    let kept = kept.unwrap_or_else(|error| panic!("{error}: {ask:?}"));
                    // Às vezes a resposta se perde, com o pedido já gravado.
                    let is_lost = self.dice.has(10);
                    let answer = if is_lost {
                        Err(StoreError::Interrupted)
                    } else {
                        Ok(kept)
                    };
                    let has_more = self.batch.wrote(no, answer, &self.prints);
                    if is_lost {
                        self.batch.retry(no);
                    } else if !has_more {
                        break;
                    }
                }
            }
        }
    }

    fn lines(&self) -> Vec<CollectionCard> {
        let cards = self.store.collection_cards(&Place::Everywhere);
        cards.expect("a coleção")
    }

    /// Cada linha da coleção: a carta, o número, as cópias, e se é proxy.
    fn told(&self) -> Vec<(String, u32, bool)> {
        let lines = self.lines();
        let mut told: Vec<_> = lines
            .iter()
            .map(|line| {
                let mut prints = self.prints.iter();
                let print = prints.find(|print| print.langs[0].id == line.printing_id);
                let number = print.map_or("?", |print| &*print.number);
                let told = format!("{} {number}", line.name);
                (told, line.quantity, line.proxy)
            })
            .collect();
        told.sort();
        told
    }

    /// A impressão deste lugar passa, e entra.
    fn enter(&mut self, reading: u32, at: usize) {
        let print = self.prints[at].clone();
        self.batch.decide(reading, enter(print));
        self.send();
    }

    fn mark(&mut self, no: u32, is_proxy: bool) {
        self.batch.set_proxy(no, is_proxy);
        self.send();
    }

    /// Marca na tela da coleção a linha que há.
    fn mark_line(&mut self, is_proxy: bool) {
        let line = self.lines().remove(0);
        let written = self.store.set_collection_proxy(&[line.id], is_proxy);
        written.expect("a marca");
    }

    /// Quantas cópias de proxy a leva diz ter, e quantas há na coleção.
    fn proxies(&self) -> (u32, u32) {
        let entries = self.batch.entries().iter();
        let here = entries.filter(|entry| entry.is_proxy());
        let lines = self.lines();
        let there = lines.iter().filter(|line| line.proxy);
        (
            here.map(Entry::stored_copies).sum(),
            there.map(|line| line.quantity).sum(),
        )
    }

    fn total(&self) -> u32 {
        self.lines().iter().map(|line| line.quantity).sum()
    }

    /// Uma carta passa pela câmera.
    fn read(&mut self) {
        let last = self.batch.current().map_or(0, |entry| entry.no);
        let reading = last - self.batch.base + 1;
        let print = self.prints[self.dice.below(4)].clone();
        let outcome = match self.dice.below(10) {
            0 => Outcome::NoAnswer,
            1 | 2 => Outcome::AskPrint {
                prints: self.prints[..2].to_vec(),
                has_more: self.dice.has(30),
            },
            3 => Outcome::AskFinish {
                prints: Box::new([self.prints[0].clone(), self.prints[1].clone()]),
            },
            _ => Outcome::Enter(Box::new(print.clone())),
        };
        if self.dice.has(50) {
            self.batch.named(reading, print.name);
        }
        if self.dice.has(20) {
            self.batch
                .unbroken(reading, reading.saturating_sub(2).max(1));
        }
        let lang = self.dice.has(30).then(|| ReadLang {
            lang: "pt".to_owned(),
            is_known: true,
        });
        let decision = Decision {
            outcome,
            card: None,
            proxies: Vec::new(),
            why: Why::FooterAndName,
            is_final: true,
            by_choice: false,
            lang,
            maybe_foil: self.dice.has(15),
            maybe_token: self.dice.has(5),
            name_distance: Some(0),
        };
        self.batch.decide(reading, decision);
    }

    /// Um toque numa carta qualquer.
    fn touch(&mut self) {
        let count = self.batch.entries().len();
        if count == 0 {
            return;
        }
        let no = self.batch.entries()[self.dice.below(count)].no;
        if self.batch.get(no).is_some_and(Entry::asks) {
            return self.answer(no);
        }
        let entry = self.batch.get(no).expect("a carta");
        match entry.state {
            Some(CardState::In(_)) => match self.dice.below(5) {
                0 => self.batch.add_one(no),
                1 => self.batch.undo(no),
                2 => self.batch.redo(no),
                3 => self.batch.set_proxy(no, !entry.is_proxy()),
                _ => self.choose(no),
            },
            Some(CardState::Unread) if self.dice.has(50) => {
                self.batch.drop_card(no, Out::Dropped);
            }
            Some(CardState::Unread) => self.choose(no),
            _ => {}
        }
    }

    /// Escolhe uma edição entre todas, e o acabamento.
    fn choose(&mut self, no: u32) {
        let print = self.prints[self.dice.below(4)].clone();
        let entry = self.batch.get(no).expect("a carta");
        let question = super::question(super::AskWhat::Finish, vec![print]);
        let choices = entry.choices(&question);
        let at = self.dice.below(choices.len());
        self.batch.pick(no, choices[at].clone(), true);
    }

    /// Responde à pergunta desta carta.
    fn answer(&mut self, no: u32) {
        if self.dice.has(20) {
            let entry = self.batch.get(no).expect("a carta");
            let is_proxy = !entry.is_proxy();
            if entry.question().is_some() {
                self.batch.set_proxy(no, is_proxy);
            }
        }
        let entry = self.batch.get(no).expect("a carta");
        if let Some(block) = &entry.block {
            match block.seen() {
                Some(seen) => {
                    let yes = self.dice.has(70).then_some(&seen);
                    self.batch.unblock(no, yes);
                }
                None => self.defaults(None),
            }
        } else if let Some(copies) = self.batch.copies_asked(no) {
            let most = copies.seen.len() + 1;
            let copies_wanted = self.dice.below(most);
            let copies_wanted = u32::try_from(copies_wanted).expect("cabe");
            self.batch.count_copies(&copies.seen, copies_wanted);
        } else if self.dice.has(15) {
            self.batch.drop_card(no, Out::Dropped);
        } else {
            let question = entry.question().expect("a pergunta").clone();
            let choices = entry.choices(&question);
            if choices.is_empty() {
                return self.choose(no);
            }
            let at = self.dice.below(choices.len());
            let is_finish = question.asked == super::AskWhat::Finish;
            self.batch.pick(no, choices[at].clone(), is_finish);
        }
    }

    fn defaults(&mut self, location: Option<LocationId>) {
        let defaults = Defaults {
            location,
            finish: self.dice.has(70).then_some(CardFinish::Nonfoil),
            proxy: self.dice.has(20),
            ..first_defaults()
        };
        let id = self.batch.begin_defaults().expect("os padrões");
        let answer = self.store.set_batch_defaults(&id, &defaults).map(|_| ());
        self.batch.answered_defaults(&id, &defaults, &answer);
    }

    /// Mexe na coleção por fora da leva.
    fn meddle(&mut self) {
        let lines = self.lines();
        if lines.is_empty() {
            return;
        }
        let line = &lines[self.dice.below(lines.len())];
        let written = match self.dice.below(4) {
            0 => self
                .store
                .remove_from_collection(std::slice::from_ref(&line.id)),
            1 => self
                .store
                .set_collection_quantity(&line.id, line.quantity + 1),
            2 if line.quantity > 1 => self
                .store
                .set_collection_quantity(&line.id, line.quantity - 1),
            _ => self
                .store
                .set_collection_proxy(std::slice::from_ref(&line.id), !line.proxy),
        };
        written.expect("a mudança");
    }

    /// Responde a tudo, e a leva tem de poder terminar.
    fn finish(&mut self) {
        for _ in 0..2000 {
            self.send();
            if self.batch.entries().is_empty() || self.batch.can_finish() {
                return;
            }
            let entries = self.batch.entries().iter();
            let mut open = entries.filter(|entry| entry.needs_care());
            let no = open.next().expect("nada falta, e ela não termina").no;
            if self.batch.get(no).is_some_and(Entry::asks) {
                self.answer(no);
            } else if self
                .batch
                .get(no)
                .is_some_and(|entry| entry.error.is_some())
            {
                self.batch.retry(no);
            } else {
                self.batch.drop_card(no, Out::Dropped);
            }
        }
        panic!("a leva não chega ao fim");
    }
}

/// O que cada carta é, quantas cópias tem e com quem se compara. É o pedido que a tela faria dela: a
/// ficha volta como "de fora", e os acabamentos, como o índice os tem.
fn cards(batch: &Batch) -> Vec<(Option<BatchAsk>, Vec<u32>)> {
    let entries = batch.entries().iter();
    let card = |entry: &Entry| {
        let sending = bank::Sending {
            no: entry.no,
            seen: None,
            is_auto: false,
            take_anyway: None,
        };
        let ask = entry.wanted().map(|card| bank::ask(&card, sending));
        (ask, entry.doubt.clone())
    };
    entries.map(card).collect()
}

#[test]
fn the_screen_shows_what_is_in_the_collection() {
    for seed in 0..60 {
        let mut world = World::new(seed);
        for step in 0..60 {
            match world.dice.below(10) {
                0..5 => world.read(),
                5..9 => world.touch(),
                _ => world.defaults(None),
            }
            world.send();
            let at = format!("semente {seed}, passo {step}");
            assert_eq!(world.batch.count(), world.total(), "{at}");
            let (here, there) = world.proxies();
            assert_eq!(here, there, "{at}, as proxies");
            if world.dice.has(20) {
                let before = cards(&world.batch);
                world.open();
                for (now, old) in cards(&world.batch).into_iter().zip(before) {
                    assert_eq!(now, old, "{at}, ao reabrir");
                }
            }
        }
        world.finish();
        assert_eq!(world.batch.count(), world.total(), "semente {seed}, no fim");
        let (id, total) = (world.batch.id().clone(), world.total());
        world.store.close_batch(&id, false).expect("o fim");
        assert_eq!(world.total(), total);
        assert_eq!(world.store.open_batch(), Ok(None));
    }
}

#[test]
fn the_batch_ends_even_when_the_collection_changes_under_it() {
    for seed in 0..60 {
        let mut world = World::new(seed);
        for step in 0..60 {
            match world.dice.below(12) {
                0..5 => world.read(),
                5..9 => world.touch(),
                9 | 10 => world.meddle(),
                _ => world.open(),
            }
            world.send();
            // A que a leva abre sabendo sem linha é a que o banco recusa.
            let read = world
                .store
                .open_batch()
                .expect("a leitura")
                .expect("a leva");
            for entry in world.batch.entries().iter().filter(|one| one.is_settled()) {
                if entry.has_no_line() {
                    let at = format!("semente {seed}, passo {step}, carta {}", entry.no);
                    assert!(read.gone.contains(&entry.no), "{at}");
                }
            }
        }
        world.finish();
    }
}

#[test]
fn a_line_removed_from_the_collection_is_told_when_the_batch_opens() {
    let mut world = World::new(1);
    let print = world.prints[0].clone();
    world.batch.decide(1, enter(print));
    world.send();
    let line = world.lines().remove(0);
    world
        .store
        .remove_from_collection(&[line.id])
        .expect("a retirada");
    world.open();
    assert!(world.batch.get(1).is_some_and(Entry::has_no_line));
    assert_eq!((world.batch.count(), world.batch.can_finish()), (0, true));
    // Querer mais uma pergunta, e o "sim" põe as duas como novas.
    world.batch.add_one(1);
    world.send();
    let block = world.batch.get(1).and_then(|entry| entry.block.clone());
    let seen = block.and_then(|block| block.seen()).expect("a pergunta");
    assert_eq!(world.total(), 0);
    world.batch.unblock(1, Some(&seen));
    world.send();
    assert_eq!((world.batch.count(), world.total()), (2, 2));
}

#[test]
fn a_damaged_batch_closes_and_the_collection_stays() {
    let mut world = World::new(1);
    for (reading, at) in [(1, 0), (2, 2)] {
        let print = world.prints[at].clone();
        world.batch.decide(reading, enter(print));
    }
    world.send();
    let id = world.batch.id().clone();
    let World { store, .. } = world;
    let conn = store.into_connection();
    conn.execute_batch("UPDATE scan_cards SET reading = '{}' WHERE no = 2")
        .expect("o estrago");
    let mut world = World {
        store: Store::new(conn).expect("o banco"),
        batch: Batch::default(),
        prints: prints(),
        dice: Dice(1),
    };
    let error = world.store.open_batch().expect_err("não se lê");
    let StoreError::UnreadableBatch(bad) = &error else {
        panic!("{error}");
    };
    assert_eq!(*bad, id);
    world.batch.found_unreadable(bad);
    assert_eq!(world.batch.stuck(), Some(Stuck::Unreadable));
    // Nada se fechou sozinho.
    assert_eq!(world.store.open_batch(), Err(error));
    let asked = world.batch.begin_end().expect("o fim");
    let answer = world.store.close_batch(&asked, false).map(|_| ());
    assert!(world.batch.ended(&asked, answer));
    assert_eq!(world.total(), 2);
    let defaults = world.batch.defaults().clone();
    world.start(&defaults);
    assert!(world.batch.entries().is_empty() && world.batch.stuck().is_none());
}

#[test]
fn a_card_left_out_without_a_name_stays_out() {
    let mut world = World::new(1);
    let unread = Decision {
        outcome: Outcome::NoAnswer,
        ..enter(world.prints[0].clone())
    };
    world.batch.decide(1, unread);
    world.batch.drop_card(1, Out::Dropped);
    let ask = world.batch.next_write(1).expect("o pedido");
    let id = world.batch.id().clone();
    let kept = world.store.keep_batch_card(&id, &ask).expect("a resposta");
    let Kept::Done { written, .. } = &kept else {
        panic!("{kept:?}");
    };
    assert!(written.is_none());
    world.batch.wrote(1, Ok(kept), &[]);
    world.open();
    let state = world.batch.get(1).and_then(|entry| entry.state.clone());
    assert_eq!(state, Some(CardState::Out(Out::Dropped)));
    assert!(world.batch.can_finish());
}

fn line(told: &str, quantity: u32, is_proxy: bool) -> (String, u32, bool) {
    (told.to_owned(), quantity, is_proxy)
}

#[test]
fn a_card_becomes_a_proxy_and_back() {
    let mut world = World::new(1);
    world.enter(1, 0);
    let before = world.lines();
    world.mark(1, true);
    assert_eq!(world.told(), [line("Raposa 146", 1, true)]);
    assert_eq!(world.lines()[0].id, before[0].id);
    // O que o leitor deu não muda.
    let read = world.store.open_batch().expect("a leitura");
    let auto = read.expect("a leva").cards.remove(0).auto;
    assert!(auto.is_some_and(|auto| !auto.proxy));
    world.open();
    assert!(world.batch.get(1).is_some_and(Entry::is_proxy));
    world.mark(1, false);
    assert_eq!(world.lines(), before);
    // Todas as cópias dela.
    world.batch.add_one(1);
    world.mark(1, true);
    assert_eq!(world.told(), [line("Raposa 146", 2, true)]);
    world.mark(1, false);
    assert_eq!(world.told(), [line("Raposa 146", 2, false)]);
}

#[test]
fn only_the_copies_of_the_card_become_proxies() {
    let mut world = World::new(1);
    for (reading, at) in [(1, 0), (2, 2), (3, 0)] {
        world.enter(reading, at);
    }
    // Uma já estava na coleção antes de a leva pôr as dela.
    let lines = world.lines();
    let fox = lines.iter().find(|one| one.name == "Raposa");
    let fox = fox.expect("a linha").id.clone();
    let more = world.store.set_collection_quantity(&fox, 3);
    more.expect("a de antes");
    let owl = line("Coruja 12", 1, false);
    world.mark(3, true);
    let split = [
        owl.clone(),
        line("Raposa 146", 1, true),
        line("Raposa 146", 2, false),
    ];
    assert_eq!(world.told(), split);
    // A outra se junta à que já é proxy, e cada uma volta sozinha.
    world.mark(1, true);
    let joined = [
        owl.clone(),
        line("Raposa 146", 1, false),
        line("Raposa 146", 2, true),
    ];
    assert_eq!(world.told(), joined);
    world.mark(3, false);
    assert_eq!(world.told(), split);
    // "Desfazer" tira da linha de agora, e "Pôr de volta" repõe com a marca.
    world.batch.undo(1);
    world.send();
    assert_eq!(world.told(), [owl.clone(), line("Raposa 146", 2, false)]);
    world.batch.redo(1);
    world.send();
    assert_eq!(world.told(), split);
    world.mark(1, false);
    assert_eq!(world.told(), [owl, line("Raposa 146", 3, false)]);
    assert!(world.batch.can_finish());
}

#[test]
fn a_card_whose_line_was_joined_becomes_a_proxy_alone() {
    let mut world = World::new(1);
    world.enter(1, 0);
    let worn = Defaults {
        condition: CardCondition::SlightlyPlayed,
        ..first_defaults()
    };
    world.batch.set_defaults(&worn);
    world.enter(2, 2);
    world.enter(3, 0);
    world.batch.add_one(3);
    world.send();
    // Na coleção, a gasta passa a nova, e a linha se junta à da primeira.
    let lines = world.lines();
    let mut worn = lines.iter().filter(|one| one.name == "Raposa");
    let worn = worn.find(|one| one.condition == CardCondition::SlightlyPlayed);
    let edit = CollectionEdit {
        card: worn.expect("a linha").id.clone(),
        printing: None,
        name: None,
        finish: None,
        condition: Some(CardCondition::NearMint),
    };
    world.store.edit_collection(&[edit]).expect("a junção");
    let owl = line("Coruja 12", 1, false);
    let joined = [owl.clone(), line("Raposa 146", 3, false)];
    assert_eq!(world.told(), joined);
    world.mark(3, true);
    let split = [
        owl,
        line("Raposa 146", 1, false),
        line("Raposa 146", 2, true),
    ];
    assert_eq!(world.told(), split);
    world.mark(3, false);
    assert_eq!(world.told(), joined);
}

#[test]
fn a_touched_line_asks_before_the_mark() {
    let mut world = World::new(1);
    world.enter(1, 0);
    world.batch.add_one(1);
    world.send();
    let id = world.lines().remove(0).id;
    world
        .store
        .set_collection_quantity(&id, 1)
        .expect("uma a menos");
    let seen = |world: &World| {
        let block = world.batch.get(1).and_then(|entry| entry.block.clone());
        block.and_then(|block| block.seen()).expect("a pergunta")
    };
    world.mark(1, true);
    seen(&world);
    assert_eq!(world.told(), [line("Raposa 146", 1, false)]);
    // Deixar como está devolve a marca de antes.
    world.batch.unblock(1, None);
    world.send();
    assert!(world.batch.get(1).is_some_and(|entry| !entry.is_proxy()));
    world.mark(1, true);
    let yes = seen(&world);
    world.batch.unblock(1, Some(&yes));
    world.send();
    assert_eq!(world.told(), [line("Raposa 146", 1, true)]);
}

#[test]
fn a_mark_on_a_line_that_is_gone_goes_with_the_new_copies() {
    let mut world = World::new(1);
    world.enter(1, 0);
    let id = world.lines().remove(0).id;
    world
        .store
        .remove_from_collection(&[id])
        .expect("a retirada");
    world.mark(1, true);
    let block = world.batch.get(1).and_then(|entry| entry.block.clone());
    let yes = block.and_then(|block| block.seen()).expect("a pergunta");
    assert_eq!(world.total(), 0);
    world.batch.unblock(1, Some(&yes));
    world.send();
    assert_eq!(world.told(), [line("Raposa 146", 1, true)]);
}

#[test]
fn a_question_keeps_its_mark_until_the_answer() {
    for is_finish in [false, true] {
        let mut world = World::new(1);
        let outcome = if is_finish {
            Outcome::AskFinish {
                prints: Box::new([world.prints[0].clone(), world.prints[1].clone()]),
            }
        } else {
            Outcome::AskPrint {
                prints: world.prints[..2].to_vec(),
                has_more: false,
            }
        };
        let asked = Decision {
            outcome,
            ..enter(world.prints[0].clone())
        };
        world.batch.decide(1, asked);
        world.send();
        // As opções que a tela já mostrava quando a marca mudou.
        let entry = world.batch.get(1).expect("a carta");
        let shown = entry.choices(entry.question().expect("a pergunta"));
        world.mark(1, true);
        assert_eq!(world.total(), 0);
        world.open();
        assert!(world.batch.get(1).is_some_and(Entry::is_proxy));
        assert!(!world.batch.defaults().proxy);
        world.batch.pick(1, shown[0].clone(), true);
        world.send();
        assert_eq!(world.told(), [line("Raposa 146", 1, true)]);
        // A seguinte segue a leva.
        world.enter(1, 2);
        assert!(world.batch.get(2).is_some_and(|entry| !entry.is_proxy()));
    }
}

#[test]
fn a_card_leaves_a_batch_of_proxies_alone() {
    let mut world = World::new(1);
    let defaults = Defaults {
        proxy: true,
        ..first_defaults()
    };
    world.batch.set_defaults(&defaults);
    world.enter(1, 0);
    world.enter(2, 2);
    world.mark(1, false);
    world.enter(3, 1);
    let told = [
        line("Coruja 12", 1, true),
        line("Raposa 146", 1, false),
        line("Raposa 149", 1, true),
    ];
    assert_eq!(world.told(), told);
}

/// A marca posta na tela da coleção, que a leva não conhece, fica quando a leva mexe na carta.
#[test]
fn a_mark_from_the_collection_stays() {
    let marked = || {
        let mut world = World::new(1);
        world.enter(1, 0);
        world.mark_line(true);
        world
    };
    let mut world = marked();
    world.batch.add_one(1);
    world.send();
    assert_eq!(world.told(), [line("Raposa 146", 2, true)]);
    world.batch.undo(1);
    world.send();
    assert_eq!(world.told(), []);
    let mut world = marked();
    let entry = world.batch.get(1).expect("a carta");
    let question = super::question(super::AskWhat::Edition, vec![world.prints[1].clone()]);
    let picked = entry.choices(&question).remove(0);
    world.batch.pick(1, picked, false);
    world.send();
    assert_eq!(world.told(), [line("Raposa 149", 1, true)]);
}

fn enter(print: Print) -> Decision {
    Decision {
        outcome: Outcome::Enter(Box::new(print)),
        card: None,
        proxies: Vec::new(),
        why: Why::FooterAndName,
        is_final: true,
        by_choice: false,
        lang: None,
        maybe_foil: false,
        maybe_token: false,
        name_distance: Some(0),
    }
}
