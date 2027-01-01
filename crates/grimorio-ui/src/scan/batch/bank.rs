//! Da carta da tela para o pedido do banco, e de volta. O banco guarda de cada impressão só a edição
//! e o número, e a volta precisa delas inteiras, relidas do índice.

use grimorio_core::{
    batch::{
        AskWhat, BatchAsk, BatchAsking, BatchCard, BatchEntry, BatchPrint, BatchRead, BatchReading,
        BatchStep, LineSeen,
    },
    csv::CardFinish,
    scan::{CardNo, ModernFooter, Print, PrintKind, PrintLang, PrintLook},
};

use super::{choices, lang_id, lang_question, likely_lang, open_langs, proxy_question, question};
use crate::scan::{
    Card, CardState, Defaults, Entered, KeptBatch, KeptCard, Out, Question, ReadMarks,
};

/// A edição e o número de cada impressão que estas cartas citam, uma vez cada.
pub(in crate::scan) fn pairs(cards: &[BatchCard]) -> Vec<(String, String)> {
    let mut pairs = Vec::new();
    for card in cards {
        pairs.extend(card.reading.options.iter().cloned());
        let was = card.was.as_ref().map(|was| &was.entry);
        let entries = [card.entry.as_ref(), was].into_iter().flatten();
        let entered = entries.filter_map(|entry| entry.print.as_ref());
        pairs.extend(entered.map(|print| (print.set.clone(), print.number.clone())));
    }
    pairs.sort_unstable();
    pairs.dedup();
    pairs
}

/// A leva como o banco a tem.
pub(in crate::scan) fn batch(
    BatchRead { batch, cards, gone }: BatchRead,
    prints: &[Print],
) -> KeptBatch {
    let cards = cards.into_iter();
    KeptBatch {
        gone,
        cards: cards
            .map(|card| kept(card, &batch.defaults, prints))
            .collect(),
        id: batch.id,
        defaults: batch.defaults,
        is_place_lost: batch.is_place_lost,
    }
}

/// Uma carta como o banco a tem. `defaults` são os da leva, para a de antes de cada carta guardar
/// os seus.
pub(super) fn kept(card: BatchCard, defaults: &Defaults, prints: &[Print]) -> KeptCard {
    let BatchCard {
        no,
        rev,
        step,
        name,
        reading,
        entry,
        copies,
        was,
        ..
    } = card;
    let BatchReading {
        defaults: own,
        asking,
        against,
        unbroken_from,
        same_as,
        is_proxy_chosen,
        ..
    } = reading.clone();
    let options = reading.options.iter();
    let options = options.filter_map(|(set, number)| find(prints, set, number));
    let read = ReadMarks {
        prints: options.cloned().collect(),
        told: BatchReading {
            defaults: None,
            asking: None,
            against: Vec::new(),
            unbroken_from: None,
            same_as: None,
            is_proxy_chosen: false,
            ..reading
        },
        unbroken_from,
    };
    let defaults = own.unwrap_or_else(|| defaults.clone());
    let has_was = was.is_some();
    // A desfeita é como a linha estava, com o que a pessoa mudou na coleção.
    let is_marked_there = was.as_ref().zip(entry.as_ref());
    let is_marked_there = is_marked_there.is_some_and(|(was, own)| was.entry.proxy != own.proxy);
    let entry = was.map(|was| was.entry).or(entry);
    let entry = entry.map(|entry| Box::new(entered(entry, prints)));
    let open = |entry| {
        let asking = asking.unwrap_or_default();
        open_state(&asking, name.is_some(), &read, entry, &defaults)
    };
    let state = match (step, entry) {
        (BatchStep::Unread, _) => CardState::Unread,
        (BatchStep::In, Some(entry)) => CardState::In(entry),
        // Só a que se deixou de fora se guarda sem dizer que carta é.
        (BatchStep::In, None) => CardState::Out(Out::Dropped),
        (BatchStep::Same, entry) => CardState::Same(Box::new(open(entry))),
        (BatchStep::Ask | BatchStep::Twin, entry) => open(entry),
    };
    let card = Card {
        name,
        state,
        read,
        copies,
        against,
        same_as,
        is_proxy_chosen: is_proxy_chosen || is_marked_there,
        defaults,
    };
    let was = card.entered().filter(|_| has_was).cloned();
    KeptCard { no, rev, was, card }
}

/// A pergunta em que a carta estava. O acabamento que a pessoa não disse volta sempre a ser
/// pergunta: o da impressão guardada é só o lugar dele.
fn open_state(
    asking: &BatchAsking,
    has_name: bool,
    read: &ReadMarks,
    entry: Option<Box<Entered>>,
    defaults: &Defaults,
) -> CardState {
    let ask = |asked, prints| {
        CardState::Ask(Question {
            lang: likely_lang(read, defaults),
            ..question(asked, prints)
        })
    };
    match (asking.what, asking.finish, entry) {
        (None, Some(_), Some(entry)) => CardState::Twin(entry),
        (None | Some(AskWhat::Finish), _, Some(entry)) => ask(AskWhat::Finish, vec![entry.print]),
        // Sem a impressão no índice, não há entre o que escolher: volta a ser a edição.
        (Some(AskWhat::Lang), _, Some(entry)) if open_langs(read, &entry.print).len() > 1 => {
            CardState::Ask(lang_question(*entry))
        }
        // O acabamento já se sabia.
        (Some(AskWhat::Proxy), _, Some(entry)) => CardState::Ask(proxy_question(*entry)),
        (Some(AskWhat::Finish), _, None) if !read.prints.is_empty() => {
            ask(AskWhat::Finish, finish_prints(&read.prints))
        }
        (None, _, None) if !has_name && read.prints.is_empty() => CardState::Unread,
        (what, ..) => {
            let what = what.filter(|what| !matches!(what, AskWhat::Finish | AskWhat::Lang));
            ask(what.unwrap_or(AskWhat::Edition), read.prints.clone())
        }
    }
}

/// As impressões de quando só falta o acabamento. Se são duas, a foil tem número à parte, e a comum
/// não pode oferecer "Foil" também.
pub(super) fn finish_prints(prints: &[Print]) -> Vec<Print> {
    let mut prints = prints.to_vec();
    if let [common, _] = &mut prints[..] {
        common.finishes = vec![CardFinish::Nonfoil];
    }
    prints
}

fn find<'a>(prints: &'a [Print], set: &str, number: &str) -> Option<&'a Print> {
    let mut prints = prints.iter();
    prints.find(|print| print.set == set && print.number == number)
}

/// A carta que o pedido levou, como o banco ficou com ela: a desfeita, como a linha estava, e a que
/// voltou, como voltou. `None` se é a mesma do pedido.
pub(super) fn returned(sent: &Card, card: &BatchCard, prints: &[Print]) -> Option<Entered> {
    let own = sent.entered()?;
    let now = card.was.as_ref().map(|was| &was.entry);
    let now = now.or(card.entry.as_ref())?;
    (entry(own).as_ref() != Some(now)).then(|| entered(now.clone(), prints))
}

fn entered(entry: BatchEntry, prints: &[Print]) -> Entered {
    let BatchEntry {
        name,
        print,
        finish,
        condition,
        proxy,
        location,
    } = entry;
    let known = print.as_ref();
    let known = known.and_then(|print| find(prints, &print.set, &print.number).cloned());
    let id = print.as_ref().map(|print| print.id.clone());
    let mut full = known.unwrap_or_else(|| bare(name, print, finish));
    let langs = full.langs.iter();
    let mut langs = langs.filter(|lang| lang.id.is_some() && lang.id == id);
    let lang = langs.next().map(|lang| lang.lang.clone());
    let lang = lang.unwrap_or_else(|| {
        // O índice já não diz de que idioma é este id, e ele continua valendo.
        let lang = String::new();
        full.langs.push(PrintLang {
            lang: lang.clone(),
            id,
            finishes: Vec::new(),
        });
        lang
    });
    Entered {
        print: full,
        finish,
        lang: Some(lang),
        condition,
        proxy,
        location,
    }
}

/// O que se sabe de uma impressão que o índice já não tem.
fn bare(name: String, print: Option<BatchPrint>, finish: CardFinish) -> Print {
    let (oracle_id, set, number) = print.map_or_default(|print| {
        let BatchPrint {
            oracle_id,
            set,
            number,
            ..
        } = print;
        (oracle_id, set, number)
    });
    Print {
        card: CardNo(0),
        oracle_id,
        name,
        printed_set: set.clone(),
        printed_number: number.clone(),
        set,
        number,
        set_name: String::new(),
        released_at: String::new(),
        kind: PrintKind::Regular,
        printed_total: None,
        has_token: false,
        has_named_token: false,
        titles: Vec::new(),
        has_english_pt: false,
        langs: Vec::new(),
        finishes: vec![finish],
        look: PrintLook::default(),
        modern_footer: ModernFooter::Yes,
    }
}

/// `None` se o índice não tem o id da impressão no idioma: sem ele nada se grava, e o banco recusa.
fn entry(entered: &Entered) -> Option<BatchEntry> {
    let print = &entered.print;
    let lang = entered.lang.as_deref().unwrap_or(super::ENGLISH);
    Some(BatchEntry {
        name: print.name.clone(),
        print: Some(BatchPrint {
            id: lang_id(print, lang)?.to_owned(),
            oracle_id: print.oracle_id.clone(),
            set: print.set.clone(),
            number: print.number.clone(),
        }),
        finish: entered.finish,
        condition: entered.condition,
        proxy: entered.proxy,
        location: entered.location.clone(),
    })
}

/// Como o estado se escreve.
fn step(card: &Card, state: &CardState) -> (BatchStep, Option<BatchAsking>, Option<BatchEntry>) {
    let asking = |what, finish| Some(BatchAsking { what, finish });
    match state {
        CardState::Unread => (BatchStep::Unread, None, None),
        CardState::Out(_) => (BatchStep::In, None, None),
        CardState::In(entered) => (BatchStep::In, None, entry(entered)),
        CardState::Twin(entered) => (
            BatchStep::Twin,
            asking(None, Some(entered.finish)),
            entry(entered),
        ),
        CardState::Ask(question) => {
            // A edição que a pessoa já escolheu não está entre as que se leram.
            let is_picked = matches!(question.asked, AskWhat::Lang | AskWhat::Proxy)
                || question.asked == AskWhat::Finish
                    && question.prints != finish_prints(&card.read.prints);
            let picked = choices(question, &card.defaults);
            let picked = picked.first().filter(|_| is_picked);
            let asking = asking(Some(question.asked), question.finish);
            (BatchStep::Ask, asking, picked.and_then(entry))
        }
        CardState::Same(before) => {
            let (_, asking, entry) = step(card, before);
            (BatchStep::Same, asking, entry)
        }
    }
}

/// O que vai com o pedido e não é da carta.
pub(super) struct Sending {
    pub(super) no: u32,
    pub(super) seen: Option<u32>,
    pub(super) is_auto: bool,
    pub(super) take_anyway: Option<LineSeen>,
    /// A pessoa não mudou nada na carta desfeita.
    pub(super) as_it_was: bool,
}

pub(super) fn ask(card: &Card, sending: Sending) -> BatchAsk {
    let Sending {
        no,
        seen,
        is_auto,
        take_anyway,
        as_it_was,
    } = sending;
    let (step, asking, entry) = step(card, &card.state);
    let is_same = step == BatchStep::Same;
    BatchAsk {
        no,
        seen,
        step,
        name: card.name.clone(),
        reading: BatchReading {
            defaults: Some(card.defaults.clone()),
            asking,
            against: card.against.clone(),
            unbroken_from: card.read.unbroken_from,
            same_as: card.same_as.clone().filter(|_| is_same),
            is_proxy_chosen: card.is_proxy_chosen,
            ..card.read.told.clone()
        },
        entry,
        // Uma pergunta nunca põe cópia na coleção.
        copies: if step == BatchStep::In {
            card.copies
        } else {
            0
        },
        is_auto,
        take_anyway,
        as_it_was,
    }
}

/// O banco tem dela o que esta carta pedia?
pub(super) fn is_kept(card: &Card, kept: &BatchCard) -> bool {
    let ask = ask(
        card,
        Sending {
            no: kept.no,
            seen: None,
            is_auto: false,
            take_anyway: None,
            as_it_was: false,
        },
    );
    let was = kept.was.as_ref().map(|was| &was.entry);
    ask.step == kept.step
        && ask.name == kept.name
        && ask.reading == kept.reading
        && (ask.entry == kept.entry || was.is_some() && ask.entry.as_ref() == was)
        && ask.copies == kept.copies
}
