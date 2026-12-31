//! A leva contra o banco de verdade, vazio e em memória, com cartas inventadas. O que a tela mostra
//! tem de ser o que ficou na coleção.

use std::mem;

use grimorio_core::{
    batch::{BatchAsk, BatchDefaults, BatchId, Kept},
    collection::{CollectionCard, CollectionEdit, LocationId, Place},
    csv::{CardCondition, CardFinish},
    decks::Printing,
    scan::{Decision, Outcome, Print, PrintLang, ProxyClue, ProxyMark, ProxySign, ReadLang, Why},
    storage::StoreError,
};
use grimorio_store::Store;
use rusqlite::Connection;

use super::{Batch, Entry, Stuck, bank, first_defaults, tests::print, tests::unsaid};
use crate::scan::{CardState, Defaults, Entered, Out};

struct World {
    store: Store,
    batch: Batch,
    prints: Vec<Print>,
    dice: Dice,
    /// De cem gravações, quantas o banco recusa.
    fails: usize,
    /// As cartas de que o leitor podia só sugerir a marca.
    only_told: Vec<u32>,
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

/// A foil em inglês, entre as escolhas.
fn foil(choices: Vec<Entered>) -> Entered {
    let mut choices = choices.into_iter();
    let foil =
        choices.find(|one| one.finish == CardFinish::Foil && one.lang.as_deref() == Some("en"));
    foil.expect("a foil")
}

/// Os padrões de uma leva em inglês: o idioma só se pergunta nos testes que falam dele.
fn in_english() -> Defaults {
    Defaults {
        lang: Some("en".to_owned()),
        ..first_defaults()
    }
}

impl World {
    fn new(seed: u64) -> Self {
        let conn = Connection::open_in_memory().expect("a memória");
        let mut world = Self {
            store: Store::new(conn).expect("o banco"),
            batch: Batch::default(),
            prints: prints(),
            dice: Dice(seed * 7919 + 1),
            fails: 0,
            only_told: Vec::new(),
        };
        world.start(&in_english());
        world
    }

    /// Em que o banco às vezes recusa.
    fn failing(seed: u64) -> Self {
        let mut world = Self::new(seed);
        world.fails = 10;
        world
    }

    fn start(&mut self, defaults: &BatchDefaults) {
        let id = BatchId(format!("leva {}", self.dice.below(1_000_000)));
        self.only_told.clear();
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
                    if self.fails > 0 && self.dice.has(self.fails) {
                        self.only_told.push(no);
                        let refused = Err(StoreError::NoSpace);
                        assert!(!self.batch.wrote(no, refused, &self.prints));
                        // Sem saber se a de antes entrou, a tela não tem como dizer o que há lá:
                        // insiste até saber.
                        if self.batch.get(no).is_some_and(|entry| entry.lost.is_some()) {
                            self.batch.retry(no);
                        }
                        break;
                    }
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
        let here = entries.filter(|entry| {
            let stored = entry.stored.as_ref();
            let entered = stored.and_then(|card| card.state.entered());
            entered.is_some_and(|entered| entered.proxy)
        });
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
        let (outcome, proxies) = self.signs(outcome);
        if self.dice.has(50) {
            self.batch.named(reading, print.name, None);
        }
        if self.dice.has(20) {
            self.batch
                .unbroken(reading, reading.saturating_sub(2).max(1));
        }
        let lang = self.dice.has(30).then(|| ReadLang {
            lang: "pt".to_owned(),
            is_known: true,
        });
        let (only, maybe_langs) = unsaid(&outcome);
        let maybe_langs = if lang.is_none() {
            maybe_langs
        } else {
            Vec::new()
        };
        let decision = Decision {
            outcome,
            card: None,
            proxies,
            why: Why::FooterAndName,
            is_final: true,
            by_choice: false,
            lang: lang.or(only),
            maybe_langs,
            title: None,
            maybe_foil: self.dice.has(15),
            maybe_token: self.dice.has(5),
            name_distance: Some(0),
        };
        self.batch.decide(reading, decision);
    }

    /// Às vezes a carta tem sinal de proxy.
    fn signs(&mut self, outcome: Outcome) -> (Outcome, Vec<ProxyMark>) {
        let prints = match &outcome {
            Outcome::Enter(print) => vec![(**print).clone()],
            Outcome::AskPrint { prints, .. } => prints.clone(),
            Outcome::AskFinish { prints } => prints.to_vec(),
            _ => Vec::new(),
        };
        let mut marks = Vec::new();
        for print in prints {
            match self.dice.below(8) {
                0 => marks.push(mark(&print, ProxySign::Certain, ProxyClue::ModernFooter)),
                1 => marks.push(mark(&print, ProxySign::Doubt, ProxyClue::ModernFooter)),
                _ => {}
            }
        }
        let is_doubt = marks.iter().any(|mark| mark.sign == ProxySign::Doubt);
        let outcome = match outcome {
            Outcome::Enter(print) if is_doubt => Outcome::AskProxy(print),
            outcome => outcome,
        };
        (outcome, marks)
    }

    /// O sinal que chega depois, de uma leitura desta abertura.
    fn mark_late(&mut self) {
        let last = self.batch.current().map_or(0, |entry| entry.no);
        if last <= self.batch.base {
            return;
        }
        let count = usize::try_from(last - self.batch.base).expect("cabe");
        let reading = u32::try_from(self.dice.below(count) + 1).expect("cabe");
        let print = self.prints[self.dice.below(4)].clone();
        let sign = if self.dice.has(60) {
            ProxySign::Certain
        } else {
            ProxySign::Doubt
        };
        let no = self.batch.base + reading;
        let entry = self.batch.get(no);
        if entry.is_some_and(|entry| entry.copies > 1 || !entry.is_quiet()) {
            self.only_told.push(no);
        }
        let before = self.total();
        self.batch
            .marked(reading, mark(&print, sign, ProxyClue::Printed));
        self.send();
        // Nenhuma cópia entra nem sai pelo sinal, nem a que ficou por gravar.
        assert_eq!(self.total(), before);
    }

    /// Nenhuma entra com sinal e sem marca, se a pessoa não mexeu, nem com a marca e sem motivo.
    fn check_marks(&self, at: &str) {
        for entry in self.batch.entries() {
            let Some(entered) = entry.entered().filter(|_| entry.copies > 0) else {
                continue;
            };
            if entry.is_proxy_chosen || entry.defaults.proxy {
                continue;
            }
            let is_certain = entry.read.proxy_sign(&entered.print) == Some(ProxySign::Certain);
            assert!(
                is_certain || !entered.proxy,
                "{at}, a carta {} sem sinal",
                entry.no
            );
            assert!(
                entered.proxy || !is_certain || self.only_told.contains(&entry.no),
                "{at}, a carta {} sem a marca",
                entry.no
            );
            assert_eq!(
                entry.proxy_note().is_some(),
                entry.read.proxy_sign(&entered.print).is_some(),
                "{at}, o motivo da carta {}",
                entry.no
            );
        }
    }

    /// Um toque numa carta qualquer, ou o "Desfazer" do último.
    fn touch(&mut self) {
        let count = self.batch.entries().len();
        if count == 0 {
            return;
        }
        if self.dice.has(15) {
            self.batch.undo_last();
            return;
        }
        let no = self.batch.entries()[self.dice.below(count)].no;
        let asked = self.batch.copies_asked(no);
        let nos = asked.map_or(vec![no], |asked| {
            asked.seen.iter().map(|one| one.no).collect()
        });
        let mut batch = mem::take(&mut self.batch);
        batch.gesture(&nos, |batch| {
            mem::swap(batch, &mut self.batch);
            self.touch_card(no);
            mem::swap(batch, &mut self.batch);
        });
        self.batch = batch;
    }

    fn touch_card(&mut self, no: u32) {
        if self.batch.get(no).is_some_and(Entry::asks) {
            return self.answer(no);
        }
        let entry = self.batch.get(no).expect("a carta");
        if entry.error.is_some() && self.dice.has(70) {
            return self.batch.retry(no);
        }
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
        if entry.copies > 1 {
            self.only_told.push(no);
        }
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
            if question.asked == super::AskWhat::Proxy {
                let is_proxy = self.dice.has(50);
                return self.batch.answer_proxy(no, is_proxy);
            }
            let choices = entry.choices(&question);
            if choices.is_empty() {
                return self.choose(no);
            }
            let at = self.dice.below(choices.len());
            if question.asked == super::AskWhat::Lang {
                let lang = choices[at].lang.clone().expect("o idioma");
                return self.batch.answer_lang(no, &lang);
            }
            let is_finish = question.asked == super::AskWhat::Finish;
            self.batch.pick(no, choices[at].clone(), is_finish);
        }
    }

    fn defaults(&mut self, location: Option<LocationId>) {
        let defaults = Defaults {
            location,
            finish: self.dice.has(70).then_some(CardFinish::Nonfoil),
            proxy: self.dice.has(20),
            lang: self.dice.has(50).then(|| "en".to_owned()),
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
            as_it_was: false,
        };
        let ask = entry.wanted().map(|card| bank::ask(&card, sending));
        (ask, entry.doubt.clone())
    };
    entries.map(card).collect()
}

#[test]
fn the_screen_shows_what_is_in_the_collection() {
    for seed in 0..60 {
        let mut world = World::failing(seed);
        for step in 0..60 {
            match world.dice.below(12) {
                0..5 => world.read(),
                5..9 => world.touch(),
                9 | 10 => world.mark_late(),
                _ => world.defaults(None),
            }
            world.send();
            let at = format!("semente {seed}, passo {step}");
            world.check_marks(&at);
            assert_eq!(world.batch.count(), world.total(), "{at}");
            let (here, there) = world.proxies();
            assert_eq!(here, there, "{at}, as proxies");
            if world.dice.has(20) {
                let has_failed = |entry: &Entry| entry.error.is_some();
                if world.batch.entries().iter().any(has_failed) {
                    // O que não se gravou se perde ao fechar.
                    world.open();
                    continue;
                }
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
        let mut world = World::failing(seed);
        for step in 0..60 {
            match world.dice.below(13) {
                0..5 => world.read(),
                5..9 => world.touch(),
                9 | 10 => world.meddle(),
                11 => world.mark_late(),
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
        fails: 0,
        only_told: Vec::new(),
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

/// A pergunta do idioma leva um provisório ao banco, e ele não fica em lugar nenhum.
#[test]
fn the_language_of_the_question_is_not_the_answer() {
    let mut world = World::new(1);
    world.batch.set_defaults(&first_defaults());
    let print = &mut world.prints[0];
    let id = "00000000-0000-4000-8000-0000000000aa".to_owned();
    print.langs.retain(|known| known.lang == "en");
    print.langs.push(PrintLang {
        lang: "pt".to_owned(),
        id: Some(id.clone()),
        finishes: Vec::new(),
    });
    let print = print.clone();
    world.batch.decide(1, enter(print));
    world.send();
    assert_eq!(world.lines().len(), 0);
    world.open();
    assert_eq!(world.batch.waiting(), [(super::Doubt::Lang, 1)]);
    world.batch.answer_lang(1, "pt");
    world.send();
    let lines = world.lines();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].printing_id.as_ref(), Some(&id));
    let read = world.store.open_batch().expect("a leitura");
    assert!(read.expect("a leva").cards.remove(0).auto.is_none());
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
        ..in_english()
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
        ..in_english()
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
    let outcome = Outcome::Enter(Box::new(print));
    let (lang, maybe_langs) = unsaid(&outcome);
    Decision {
        outcome,
        card: None,
        proxies: Vec::new(),
        why: Why::FooterAndName,
        is_final: true,
        by_choice: false,
        lang,
        maybe_langs,
        title: None,
        maybe_foil: false,
        maybe_token: false,
        name_distance: Some(0),
    }
}

fn mark(print: &Print, sign: ProxySign, clue: ProxyClue) -> ProxyMark {
    ProxyMark {
        set: print.set.clone(),
        number: print.number.clone(),
        sign,
        clue,
    }
}

fn footer(print: &Print, sign: ProxySign) -> ProxyMark {
    mark(print, sign, ProxyClue::ModernFooter)
}

fn printed(print: &Print) -> ProxyMark {
    mark(print, ProxySign::Certain, ProxyClue::Printed)
}

impl World {
    fn choice(&self, no: u32, at: usize) -> Entered {
        let entry = self.batch.get(no).expect("a carta");
        let question = entry.question().expect("a pergunta");
        entry.choices(question).remove(at)
    }

    fn asked(&self, no: u32) -> Option<super::AskWhat> {
        let question = self.batch.get(no)?.question()?;
        Some(question.asked)
    }

    fn note(&self, no: u32) -> Option<String> {
        self.batch.get(no)?.proxy_note()
    }
}

const FOOTER_NOTE: &str = "Proxy: rodapé moderno em carta antiga.";

/// Cada caminho até a entrada, com a certeza: entra marcada, e diz por quê.
#[test]
fn no_card_with_a_certain_sign_enters_without_the_mark() {
    let raposa = prints()[0].clone();
    let sure = || Decision {
        proxies: vec![footer(&raposa, ProxySign::Certain)],
        ..enter(raposa.clone())
    };
    let ends = |world: &World, told: &str| {
        assert_eq!(world.told(), [line(told, 1, true)]);
        assert_eq!(world.note(1).as_deref(), Some(FOOTER_NOTE));
    };
    let mut world = World::new(1);
    world.batch.decide(1, sure());
    world.send();
    ends(&world, "Raposa 146");
    // Pela ficha, com o aplicativo fechado no meio.
    let mut world = World::new(1);
    let token = Decision {
        maybe_token: true,
        ..sure()
    };
    world.batch.decide(1, token);
    world.send();
    world.open();
    assert_eq!(world.asked(1), Some(super::AskWhat::Token));
    assert!(world.batch.get(1).is_some_and(Entry::is_proxy));
    world.batch.pick(1, world.choice(1, 0), false);
    world.send();
    ends(&world, "Raposa 146");
    // Pelo acabamento.
    let mut world = World::new(1);
    let foil = Decision {
        maybe_foil: true,
        ..sure()
    };
    world.batch.decide(1, foil);
    world.send();
    world.open();
    assert_eq!(world.asked(1), Some(super::AskWhat::Finish));
    world.batch.pick(1, world.choice(1, 1), true);
    world.send();
    ends(&world, "Raposa 146");
    // Pela edição: só a que tem o sinal.
    for (at, is_proxy) in [(0, true), (1, false)] {
        let mut world = World::new(1);
        let outcome = Outcome::AskPrint {
            prints: world.prints[..2].to_vec(),
            has_more: false,
        };
        world.batch.decide(1, Decision { outcome, ..sure() });
        world.send();
        world.open();
        assert!(!world.batch.get(1).is_some_and(Entry::is_proxy));
        world.batch.pick(1, world.choice(1, at), false);
        world.send();
        let told = ["Raposa 146", "Raposa 149"][at];
        assert_eq!(world.told(), [line(told, 1, is_proxy)]);
    }
}

#[test]
fn a_doubt_asks_last_and_keeps_the_finish() {
    let doubt = |world: &World| Decision {
        outcome: Outcome::AskProxy(Box::new(world.prints[0].clone())),
        proxies: vec![footer(&world.prints[0], ProxySign::Doubt)],
        maybe_foil: true,
        ..enter(world.prints[0].clone())
    };
    for is_proxy in [true, false] {
        let mut world = World::new(1);
        world.batch.decide(1, doubt(&world));
        world.send();
        assert_eq!(world.asked(1), Some(super::AskWhat::Finish));
        world.batch.pick(1, world.choice(1, 1), true);
        world.send();
        world.open();
        assert_eq!(world.asked(1), Some(super::AskWhat::Proxy));
        assert_eq!(world.told(), []);
        assert_eq!(
            world.note(1).as_deref(),
            Some("Pode ser proxy: rodapé moderno em carta antiga.")
        );
        world.batch.answer_proxy(1, is_proxy);
        world.send();
        assert_eq!(world.told(), [line("Raposa 146", 1, is_proxy)]);
        let entry = world.batch.get(1).expect("a carta");
        let entered = entry.entered().expect("entrou");
        assert_eq!(entered.finish, CardFinish::Foil);
        // Corrigir o acabamento continua possível.
        assert_eq!(entered.print.finishes.len(), 2);
        // Foi a pessoa que disse: a certeza que chega depois não muda nada.
        world.open();
        let base = world.batch.base;
        world.batch.base = 0;
        world.batch.marked(1, printed(&world.prints[0]));
        world.batch.base = base;
        world.send();
        assert_eq!(world.told(), [line("Raposa 146", 1, is_proxy)]);
    }
    // Uma leva de proxies não pergunta.
    let mut world = World::new(1);
    let defaults = Defaults {
        proxy: true,
        ..in_english()
    };
    world.batch.defaults = defaults;
    let plain = Decision {
        maybe_foil: false,
        ..doubt(&world)
    };
    world.batch.decide(1, plain);
    world.send();
    assert_eq!(world.told(), [line("Raposa 146", 1, true)]);
}

#[test]
fn a_late_sign_marks_only_the_copy_that_was_read() {
    let mut world = World::new(1);
    let raposa = world.prints[0].clone();
    world.enter(1, 0);
    world.enter(2, 2);
    world.enter(3, 0);
    // Só a que entrou por essa leitura sai da linha das comuns.
    world.batch.marked(3, printed(&raposa));
    world.send();
    let plain = [
        line("Coruja 12", 1, false),
        line("Raposa 146", 1, false),
        line("Raposa 146", 1, true),
    ];
    assert_eq!(world.told(), plain);
    assert_eq!(world.note(3).as_deref(), Some("Proxy: escrito na carta."));
    assert_eq!(world.note(1), None);
    // A de outra impressão, a que se viu uma vez e a repetida não mudam nada.
    let coruja = world.prints[2].clone();
    world.batch.marked(1, printed(&coruja));
    let once = mark(&raposa, ProxySign::Doubt, ProxyClue::Printed);
    world.batch.marked(1, once);
    world.batch.marked(3, printed(&raposa));
    world.send();
    assert_eq!(world.told(), plain);
    let suggested = "Pode ser proxy: escrito na carta.";
    assert_eq!(world.note(1).as_deref(), Some(suggested));
    // A desfeita não volta.
    world.batch.undo(1);
    world.send();
    world.batch.marked(1, printed(&raposa));
    world.send();
    assert_eq!(world.told(), [plain[0].clone(), plain[2].clone()]);
}

#[test]
fn a_mark_the_person_touched_stays_as_the_person_left_it() {
    let raposa = prints()[0].clone();
    // Marcou e desmarcou depois de entrar.
    let mut world = World::new(1);
    world.enter(1, 0);
    world.mark(1, true);
    world.mark(1, false);
    world.batch.marked(1, printed(&raposa));
    world.send();
    assert_eq!(world.told(), [line("Raposa 146", 1, false)]);
    // Tirou a marca do leitor, e outro sinal chegou.
    let mut world = World::new(1);
    let sure = Decision {
        proxies: vec![footer(&raposa, ProxySign::Certain)],
        ..enter(raposa.clone())
    };
    world.batch.decide(1, sure);
    world.send();
    world.mark(1, false);
    world.batch.marked(1, printed(&raposa));
    world.send();
    assert_eq!(world.told(), [line("Raposa 146", 1, false)]);
    assert_eq!(world.note(1), None);
    // Marcou e desmarcou na pergunta, e o aplicativo fechou antes da resposta.
    for (is_touched, is_proxy) in [(true, false), (false, true)] {
        let mut world = World::new(1);
        let asked = Decision {
            outcome: Outcome::AskPrint {
                prints: world.prints[..2].to_vec(),
                has_more: false,
            },
            proxies: vec![footer(&raposa, ProxySign::Certain)],
            ..enter(raposa.clone())
        };
        world.batch.decide(1, asked);
        world.send();
        if is_touched {
            world.mark(1, true);
            world.mark(1, false);
        }
        world.open();
        let entry = world.batch.get(1).expect("a carta");
        assert_eq!(entry.is_proxy_chosen, is_touched);
        world.batch.pick(1, world.choice(1, 0), false);
        world.send();
        assert_eq!(world.told(), [line("Raposa 146", 1, is_proxy)]);
    }
}

#[test]
fn a_correction_takes_only_the_sign_of_its_own_edition() {
    let all = prints();
    let to = |world: &mut World, at: usize| {
        let question = super::question(super::AskWhat::Edition, vec![all[at].clone()]);
        let entry = world.batch.get(1).expect("a carta");
        let picked = entry.choices(&question).remove(0);
        world.batch.pick(1, picked, false);
        world.send();
    };
    let sure = Decision {
        proxies: vec![footer(&all[0], ProxySign::Certain)],
        ..enter(all[0].clone())
    };
    let mut world = World::new(1);
    world.batch.decide(1, sure.clone());
    world.send();
    to(&mut world, 1);
    assert_eq!(world.told(), [line("Raposa 149", 1, false)]);
    to(&mut world, 0);
    assert_eq!(world.told(), [line("Raposa 146", 1, true)]);
    // A que a pessoa pôs vai junto.
    world.mark(1, false);
    world.mark(1, true);
    to(&mut world, 1);
    assert_eq!(world.told(), [line("Raposa 149", 1, true)]);
}

#[test]
fn a_late_sign_does_not_touch_a_line_that_changed() {
    let mut world = World::new(1);
    let raposa = world.prints[0].clone();
    world.enter(1, 0);
    world.enter(2, 2);
    world.enter(3, 0);
    // A pessoa tirou uma das duas, na coleção: não se sabe qual.
    let mut lines = world.lines().into_iter();
    let two = lines.find(|line| line.quantity == 2).expect("as duas");
    let written = world.store.set_collection_quantity(&two.id, 1);
    written.expect("a quantidade");
    world.batch.marked(3, printed(&raposa));
    world.send();
    let plain = [line("Coruja 12", 1, false), line("Raposa 146", 1, false)];
    // Nem pergunta, nem marca: só sugere, também com a leva reaberta.
    for _ in 0..2 {
        assert_eq!(world.told(), plain);
        assert!(world.batch.get(3).is_some_and(|entry| !entry.asks()));
        assert!(world.batch.get(3).is_some_and(Entry::is_settled));
        let suggested = "Pode ser proxy: escrito na carta.";
        assert_eq!(world.note(3).as_deref(), Some(suggested));
        world.open();
    }
}

/// A pessoa muda na coleção a linha que há.
#[derive(Clone, Copy, Debug)]
enum There {
    Proxy,
    Condition,
    Place,
    Edition,
}

const THERE: [There; 4] = [There::Proxy, There::Condition, There::Place, There::Edition];

/// O que a pessoa vê de uma carta.
type Seen = (String, CardCondition, bool, Option<LocationId>);

fn printing(print: &Print) -> Printing {
    let id = print.langs[0].id.clone().expect("o id");
    Printing {
        id,
        oracle_id: print.oracle_id.clone(),
        set_code: print.set.clone(),
        collector_number: print.number.clone(),
        lang: "en".to_owned(),
        name: print.name.clone(),
        printed_name: None,
        type_line: String::new(),
        oracle_text: String::new(),
        mana_cost: String::new(),
        mana_value: 0.0,
        colors: Vec::new(),
        color_identity: Vec::new(),
        layout: "normal".to_owned(),
        has_back: false,
    }
}

impl World {
    fn change_there(&mut self, what: There, place: &LocationId) {
        let line = self.lines().remove(0);
        let ids = [line.id.clone()];
        let mut edit = CollectionEdit {
            card: line.id.clone(),
            printing: None,
            name: None,
            finish: None,
            condition: None,
        };
        let written = match what {
            There::Proxy => self.store.set_collection_proxy(&ids, !line.proxy),
            There::Place => {
                let to = line.location.is_none().then_some(place);
                self.store.move_collection(&ids, to)
            }
            There::Condition => {
                let is_new = line.condition == CardCondition::NearMint;
                edit.condition = Some(if is_new {
                    CardCondition::SlightlyPlayed
                } else {
                    CardCondition::NearMint
                });
                self.store.edit_collection(&[edit])
            }
            There::Edition => {
                let is_first = line.printing_id == self.prints[0].langs[0].id;
                edit.printing = Some(printing(&self.prints[usize::from(is_first)]));
                self.store.edit_collection(&[edit])
            }
        };
        written.expect("a mudança");
    }

    fn line_seen(&self) -> Option<Seen> {
        let lines = self.lines();
        assert!(lines.len() < 2 && lines.iter().all(|line| line.quantity == 1));
        let line = lines.into_iter().next()?;
        let mut prints = self.prints.iter();
        let print = prints.find(|print| print.langs[0].id == line.printing_id);
        let number = print.expect("a impressão").number.clone();
        Some((number, line.condition, line.proxy, line.location))
    }

    fn card_seen(&self) -> Seen {
        let entered = self.batch.get(1).and_then(Entry::entered);
        let entered = entered.expect("a carta").clone();
        let number = entered.print.number;
        (number, entered.condition, entered.proxy, entered.location)
    }
}

#[test]
fn a_card_comes_back_as_the_line_was() {
    for what in THERE {
        for is_reopened in [false, true] {
            let mut world = World::new(1);
            let place = world.store.create_location("Caixa").expect("o local").id;
            world.enter(1, 0);
            world.change_there(what, &place);
            let line = world.lines().remove(0);
            let trade = world.store.set_for_trade(&[line.id], true);
            trade.expect("a troca");
            let before = world.line_seen();
            world.batch.undo(1);
            world.send();
            assert_eq!(world.lines(), [], "{what:?}");
            // Já desfeita, ela se mostra como vai voltar.
            assert_eq!(Some(world.card_seen()), before, "{what:?}");
            if is_reopened {
                world.open();
                assert_eq!(Some(world.card_seen()), before, "{what:?}, ao reabrir");
            }
            world.batch.redo(1);
            world.send();
            assert_eq!(world.line_seen(), before, "{what:?}");
            assert!(world.lines()[0].for_trade);
            assert_eq!(Some(world.card_seen()), before, "{what:?}, de volta");
        }
    }
}

#[test]
fn what_is_chosen_while_it_comes_back_wins() {
    let mut world = World::new(1);
    let place = world.store.create_location("Caixa").expect("o local").id;
    world.enter(1, 0);
    world.change_there(There::Proxy, &place);
    world.change_there(There::Condition, &place);
    // O pedido de desfazer sai, e antes da resposta a pessoa a põe de volta e tira a marca.
    world.batch.undo(1);
    let ask = world.batch.next_write(1).expect("o pedido");
    let id = world.batch.id().clone();
    let kept = world.store.keep_batch_card(&id, &ask);
    world.batch.redo(1);
    assert!(world.batch.wrote(1, kept, &world.prints));
    assert!(world.batch.get(1).is_some_and(Entry::is_proxy));
    world.mark(1, false);
    let worn = CardCondition::SlightlyPlayed;
    let number = world.prints[0].number.clone();
    let expected = (number, worn, false, None);
    assert_eq!(world.line_seen().as_ref(), Some(&expected));
    assert_eq!(world.card_seen(), expected);
}

/// A marca que a pessoa tirou na coleção é dela: o leitor não a põe de volta.
#[test]
fn a_mark_taken_in_the_collection_stays_taken() {
    let mut world = World::new(1);
    let raposa = world.prints[0].clone();
    let sure = Decision {
        proxies: vec![footer(&raposa, ProxySign::Certain)],
        ..enter(raposa.clone())
    };
    world.batch.decide(1, sure);
    world.send();
    world.mark_line(false);
    world.batch.undo(1);
    world.send();
    world.batch.redo(1);
    world.send();
    world.batch.marked(1, printed(&raposa));
    world.send();
    assert_eq!(world.told(), [line("Raposa 146", 1, false)]);
    assert_eq!(world.note(1), None);
    let entry = world.batch.get(1).expect("a carta");
    let question = super::question(super::AskWhat::Finish, vec![raposa]);
    assert!(entry.choices(&question).iter().all(|one| !one.proxy));
}

/// Toques na leva e na coleção, em qualquer ordem, com respostas perdidas e a leva reaberta: a linha
/// é sempre a última coisa que a pessoa disse dela.
#[test]
fn the_last_word_on_a_card_wins_wherever_it_was_said() {
    for seed in 0..200 {
        let mut world = World::new(seed);
        let place = world.store.create_location("Caixa").expect("o local").id;
        world.enter(1, 0);
        let mut last = world.line_seen().expect("a linha");
        let mut is_in = true;
        for step in 0..40 {
            let at = format!("semente {seed}, passo {step}");
            match world.dice.below(8) {
                0..2 if is_in => {
                    let what = THERE[world.dice.below(4)];
                    world.change_there(what, &place);
                    last = world.line_seen().expect("a linha");
                }
                2 if is_in => {
                    let entry = world.batch.get(1).expect("a carta");
                    let next = !entry.is_proxy();
                    world.mark(1, next);
                    last.2 = next;
                }
                3 if is_in => {
                    let entry = world.batch.get(1).expect("a carta");
                    let is_first = entry
                        .entered()
                        .is_some_and(|one| one.print == world.prints[0]);
                    let print = world.prints[usize::from(is_first)].clone();
                    last.0.clone_from(&print.number);
                    let question = super::question(super::AskWhat::Edition, vec![print]);
                    let picked = entry.choices(&question).remove(0);
                    world.batch.pick(1, picked, false);
                    world.send();
                }
                4 => world.open(),
                5 | 6 if is_in => {
                    world.batch.undo(1);
                    world.send();
                    is_in = false;
                    assert_eq!(world.card_seen(), last, "{at}, desfeita");
                }
                _ => {
                    // A que está na coleção não muda com isto.
                    world.batch.redo(1);
                    world.send();
                    is_in = true;
                }
            }
            let expected = is_in.then_some(&last);
            assert_eq!(world.line_seen().as_ref(), expected, "{at}");
        }
    }
}

#[test]
fn a_late_sign_never_marks_a_second_copy() {
    let mut world = World::new(1);
    let raposa = world.prints[0].clone();
    world.enter(1, 0);
    world.batch.add_one(1);
    world.send();
    world.batch.marked(1, printed(&raposa));
    world.send();
    let plain = [line("Raposa 146", 2, false)];
    assert_eq!(world.told(), plain);
    let suggested = "Pode ser proxy: escrito na carta.";
    assert_eq!(world.note(1).as_deref(), Some(suggested));
    // Corrigir o acabamento, ou reabrir, não a põe por outro caminho.
    world.open();
    let question = super::question(super::AskWhat::Finish, vec![raposa]);
    let entry = world.batch.get(1).expect("a carta");
    let foil = foil(entry.choices(&question));
    world.batch.pick(1, foil, true);
    world.send();
    assert_eq!(world.told(), plain);
}

#[test]
fn a_late_sign_sends_nothing_that_failed() {
    let mut world = World::new(1);
    let raposa = world.prints[0].clone();
    world.enter(1, 0);
    for (sign, answer) in [
        (ProxySign::Doubt, StoreError::NoSpace),
        (ProxySign::Certain, StoreError::Interrupted),
    ] {
        world.batch.add_one(1);
        world.batch.next_write(1).expect("o pedido");
        world.batch.wrote(1, Err(answer), &world.prints);
        world.batch.take_touched();
        world
            .batch
            .marked(1, mark(&raposa, sign, ProxyClue::Printed));
        assert_eq!(world.batch.take_touched(), Vec::<u32>::new());
        assert!(world.batch.get(1).is_some_and(|one| one.error.is_some()));
        assert_eq!(world.told(), [line("Raposa 146", 1, false)]);
        // Desiste da cópia a mais.
        world.batch.get_mut(1).expect("a carta").copies = 1;
    }
    let suggested = "Pode ser proxy: escrito na carta.";
    assert_eq!(world.note(1).as_deref(), Some(suggested));
    world.batch.retry(1);
    world.send();
    assert_eq!(world.told(), [line("Raposa 146", 1, false)]);
    assert!(world.batch.get(1).is_some_and(Entry::is_settled));
}

/// A marca que já ia quando a correção foi recusada, e a que chega com a pergunta aberta.
#[test]
fn a_yes_to_a_correction_carries_no_mark() {
    for is_late in [false, true] {
        for is_yes in [false, true] {
            let mut world = World::new(1);
            let raposa = world.prints[0].clone();
            world.enter(1, 0);
            world.enter(2, 2);
            world.enter(3, 0);
            let mut lines = world.lines().into_iter();
            let two = lines.find(|line| line.quantity == 2).expect("as duas");
            let written = world.store.set_collection_quantity(&two.id, 1);
            written.expect("a quantidade");
            let entry = world.batch.get(3).expect("a carta");
            let question = super::question(super::AskWhat::Finish, vec![raposa.clone()]);
            let foil = foil(entry.choices(&question));
            world.batch.pick(3, foil, true);
            if !is_late {
                world.batch.marked(3, printed(&raposa));
            }
            world.send();
            let entry = world.batch.get(3).expect("a carta");
            let seen = entry.block.as_ref().expect("a pergunta").seen();
            if is_late {
                world.batch.marked(3, printed(&raposa));
                world.send();
            }
            world.batch.unblock(3, seen.as_ref().filter(|_| is_yes));
            world.send();
            let lines = world.lines();
            assert!(lines.iter().all(|line| !line.proxy), "{is_late} {is_yes}");
            let foils = lines.iter().filter(|line| line.finish == CardFinish::Foil);
            assert_eq!(foils.count(), usize::from(is_yes));
            let suggested = "Pode ser proxy: escrito na carta.";
            assert_eq!(world.note(3).as_deref(), Some(suggested));
        }
    }
}

/// Outra tela mudou a carta, e a escolha desta se perdeu: não se guarda que a pessoa quis o que ficou.
#[test]
fn a_lost_choice_is_not_kept_as_the_opposite() {
    for (there, is_chosen) in [(false, false), (true, true)] {
        let mut world = World::new(1);
        let raposa = world.prints[0].clone();
        world.enter(1, 0);
        // A outra tela: soma uma, e às vezes também marca.
        let mut other = Batch::default();
        let read = world.store.open_batch().expect("a leitura");
        other.load(bank::batch(read.expect("a leva"), &world.prints));
        other.add_one(1);
        if there {
            other.set_proxy(1, true);
        }
        let ask = other.next_write(1).expect("o pedido");
        let id = world.batch.id().clone();
        world.store.keep_batch_card(&id, &ask).expect("a outra");
        world.mark(1, true);
        let entry = world.batch.get(1).expect("a carta");
        assert_eq!(
            (entry.is_proxy(), entry.is_proxy_chosen),
            (there, is_chosen)
        );
        world.open();
        let entry = world.batch.get(1).expect("a carta");
        assert_eq!(
            (entry.is_proxy(), entry.is_proxy_chosen),
            (there, is_chosen)
        );
        assert_eq!(world.told(), [line(&raposa_told(&raposa), 2, there)]);
    }
}

fn raposa_told(print: &Print) -> String {
    format!("{} {}", print.name, print.number)
}

#[test]
fn a_sign_reaches_the_one_that_was_the_same_card() {
    for is_reopened in [false, true] {
        let mut world = World::new(1);
        let raposa = world.prints[0].clone();
        world.enter(1, 0);
        world.enter(2, 0);
        let copies = world.batch.copies_asked(2).expect("a pergunta");
        world.batch.count_copies(&copies.seen, 0);
        world.send();
        world.batch.marked(2, printed(&raposa));
        world.send();
        assert_eq!(world.told(), [line("Raposa 146", 1, false)]);
        if is_reopened {
            world.open();
        }
        world.batch.undo(1);
        world.send();
        // Volta a ser pergunta, já com a marca e o motivo.
        assert_eq!(world.note(2).as_deref(), Some("Proxy: escrito na carta."));
        let copies = world.batch.copies_asked(2).expect("a pergunta");
        world.batch.count_copies(&copies.seen, 1);
        world.send();
        assert_eq!(world.told(), [line("Raposa 146", 1, true)]);
        assert_eq!(world.note(2).as_deref(), Some("Proxy: escrito na carta."));
    }
}

/// "Proxy" lido uma vez só sugere, chegue antes ou depois da resposta.
#[test]
fn a_word_seen_once_never_asks() {
    let once = |world: &World| mark(&world.prints[0], ProxySign::Doubt, ProxyClue::Printed);
    let ends = |world: &World| {
        assert_eq!(world.told(), [line("Raposa 146", 1, false)]);
        let suggested = "Pode ser proxy: escrito na carta.";
        assert_eq!(world.note(1).as_deref(), Some(suggested));
    };
    let mut world = World::new(1);
    world.batch.marked(1, once(&world));
    world.enter(1, 0);
    ends(&world);
    // Com a pergunta da edição, e a do acabamento.
    let mut world = World::new(1);
    let asked = Decision {
        outcome: Outcome::AskPrint {
            prints: world.prints[..2].to_vec(),
            has_more: false,
        },
        maybe_foil: true,
        ..enter(world.prints[0].clone())
    };
    world.batch.decide(1, asked);
    world.batch.marked(1, once(&world));
    world.batch.pick(1, world.choice(1, 0), false);
    world.batch.pick(1, world.choice(1, 0), true);
    world.send();
    ends(&world);
}
