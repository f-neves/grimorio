//! Cartas e edições inventadas.

use super::*;

struct Fake {
    names: NameBook,
    prints: Vec<Print>,
}

impl ScanIndex for Fake {
    fn names(&self) -> &NameBook {
        &self.names
    }

    fn has_set(&self, set: &str) -> bool {
        self.prints.iter().any(|print| print.printed_set == set)
    }

    fn at(&self, set: &str, number: &str) -> Result<Vec<Print>, StoreError> {
        let is_there = |print: &&Print| print.printed_set == set && print.printed_number == number;
        Ok(self.prints.iter().filter(is_there).cloned().collect())
    }

    fn printings(&self, card: CardNo) -> Result<Vec<Print>, StoreError> {
        let all = self.prints.iter().filter(|print| print.card == card);
        Ok(all.cloned().collect())
    }
}

const NAMES: [(&str, u32); 10] = [
    ("Lantern Keeper", 1),
    ("Guardiã da Lanterna", 1),
    ("Quiet Harbor", 2),
    ("Porto Calmo", 2),
    ("Alarma", 3),
    ("Alarmar", 4),
    ("Twin Moons", 6),
    ("Twin Moons", 7),
    ("Endless Reprint", 8),
    ("Stone Tide", 5),
];

fn print(card: u32, set: &str, number: &str, year: u32) -> Print {
    let name = NAMES.iter().find(|(_, no)| *no == card);
    let lang = |lang: &str, id: Option<String>| PrintLang {
        lang: lang.to_owned(),
        id,
    };
    Print {
        card: CardNo(card),
        oracle_id: format!("oracle-{card}"),
        name: name.map_or_default(|(name, _)| (*name).to_owned()),
        set: set.to_owned(),
        number: number.to_owned(),
        set_name: set.to_uppercase(),
        released_at: format!("{year}-01-01"),
        kind: PrintKind::Regular,
        printed_set: set.to_owned(),
        printed_number: number.to_owned(),
        langs: vec![
            lang("en", Some(format!("{set}-{number}-en"))),
            lang("ja", None),
        ],
    }
}

fn index() -> Fake {
    let mut prints = vec![
        print(1, "soa", "71", 2026),
        print(2, "soa", "72", 2026),
        print(2, "neo", "123", 2022),
        print(3, "neo", "10", 2022),
        Print {
            kind: PrintKind::Promo,
            set: "pneo".to_owned(),
            number: "10p".to_owned(),
            ..print(3, "neo", "10", 2022)
        },
        Print {
            kind: PrintKind::Reprint,
            set: "plst".to_owned(),
            number: "NEO-10".to_owned(),
            ..print(3, "neo", "10", 2024)
        },
        print(4, "soa", "200", 2026),
        print(4, "soa", "201", 2026),
        print(5, "neo", "300", 2022),
        print(6, "soa", "90", 2026),
        print(7, "neo", "91", 2022),
    ];
    prints.extend((0..10).map(|at| print(8, &format!("e{at}x"), "5", 2000 + at)));
    Fake {
        names: NameBook::new(NAMES.map(|(name, card)| (name, CardNo(card)))),
        prints,
    }
}

fn line(text: &str, top: f32) -> TextLine {
    TextLine {
        text: text.to_owned(),
        area: [0.05, top, 0.5, top + 0.02],
        confidence: None,
    }
}

fn frame(seq: u64, name: &str, footer: &str) -> FrameText {
    let footer = footer.lines().zip([0.93, 0.95, 0.97]);
    // O leitor não promete a ordem das linhas.
    let mut footer: Vec<_> = footer.map(|(text, top)| line(text, top)).collect();
    footer.reverse();
    FrameText {
        seq,
        at_ms: 1_000 + seq * 100,
        name: vec![line(name, 0.05)],
        footers: vec![footer],
    }
}

fn limits() -> Limits {
    Limits {
        mode: ScanMode::Printing,
        set: None,
        no_promos: false,
        patience_ms: PATIENCE_MS,
    }
}

fn decide_with(frames: &[(&str, &str)], limits: &Limits, art: &[Print]) -> Decision {
    let index = index();
    let mut reading = CardReading::default();
    for (seq, (name, footer)) in (0..).zip(frames) {
        reading.push(&frame(seq, name, footer), &index);
    }
    reading.decide(1_500, &index, limits, art).unwrap()
}

fn decide(frames: &[(&str, &str)]) -> Decision {
    decide_with(frames, &limits(), &[])
}

/// As impressões da resposta, como `edição número`.
fn prints(decision: &Decision) -> Vec<String> {
    let label = |print: &Print| format!("{} {}", print.set, print.number);
    match &decision.outcome {
        Outcome::Enter(print) => vec![label(print)],
        Outcome::AskPrint { prints, .. } => prints.iter().map(label).collect(),
        _ => Vec::new(),
    }
}

fn lang(lang: &str, is_known: bool) -> ReadLang {
    ReadLang {
        lang: lang.to_owned(),
        is_known,
    }
}

fn has_entered(decision: &Decision) -> bool {
    matches!(decision.outcome, Outcome::Enter(_) | Outcome::EnterCard(_))
}

#[test]
fn footer_and_name_enter() {
    for (name, far) in [
        ("LANTERN KEEPER", 0),
        ("Guardia da Lanterna", 0),
        ("Lantem Keeper", 2),
    ] {
        let decision = decide(&[(name, "U 0071\nSOA • JP")]);
        assert!(has_entered(&decision), "{name}: {decision:?}");
        assert_eq!(prints(&decision), ["soa 71"], "{name}");
        assert_eq!(decision.why, Why::FooterAndName, "{name}");
        assert_eq!(decision.name_distance, Some(far), "{name}");
        assert_eq!(decision.lang, Some(lang("ja", true)));
        assert!(decision.is_final);
        assert!(!decision.by_choice && !decision.maybe_foil);
    }
    let decision = decide(&[("Lantern Keeper", "U 0071\nSOA ★ PT")]);
    assert!(has_entered(&decision) && decision.maybe_foil);
    assert_eq!(
        decision.lang,
        Some(lang("pt", false)),
        "o índice não tem em português"
    );
}

#[test]
fn twins_ask_unless_the_person_says_there_are_none() {
    let frames = [("Alarma", "0010/302 R\nNEO • EN")];
    let decision = decide(&frames);
    assert_eq!(decision.why, Why::TwinPrintings);
    assert!(decision.is_final);
    assert_eq!(prints(&decision), ["neo 10", "pneo 10p", "plst NEO-10"]);

    let limits = Limits {
        no_promos: true,
        ..limits()
    };
    let decision = decide_with(&frames, &limits, &[]);
    assert!(has_entered(&decision) && decision.by_choice);
    assert_eq!(prints(&decision), ["neo 10"]);
}

#[test]
fn a_number_one_sign_from_another_printing_needs_two_frames() {
    let one = ("Alarmar", "U 0200\nSOA • EN");
    let other = ("Alarmar", "U 0201\nSOA • EN");
    let decision = decide(&[one]);
    assert_eq!(decision.why, Why::NeedsAnotherFrame);
    assert!(!has_entered(&decision) && !decision.is_final);
    assert_eq!(prints(&decision), ["soa 200", "soa 201"]);

    let decision = decide(&[one, one]);
    assert!(has_entered(&decision));
    assert_eq!(prints(&decision), ["soa 200"]);

    let decision = decide(&[one, one, other]);
    assert_eq!(decision.why, Why::FramesDisagree);
    assert!(!has_entered(&decision));
}

#[test]
fn the_wait_ends() {
    let index = index();
    let mut reading = CardReading::default();
    let decide = |reading: &CardReading, now| reading.decide(now, &index, &limits(), &[]).unwrap();
    assert!(!decide(&reading, 9_000).is_final, "nenhum quadro ainda");
    reading.push(&frame(0, "Alarmar", "U 0200\nSOA • EN"), &index);
    assert!(!decide(&reading, 999 + PATIENCE_MS).is_final);
    assert!(decide(&reading, 1_000 + PATIENCE_MS).is_final);
    // Um quadro novo não recomeça a espera.
    reading.push(&frame(9, "", ""), &index);
    assert!(decide(&reading, 1_000 + PATIENCE_MS).is_final);
}

#[test]
fn what_asks_and_what_comes_first() {
    for (name, footer, why, first) in [
        (
            "Quiet Harbor",
            "U 0071\nSOA • EN",
            Why::FooterOfAnotherCard,
            "soa 72",
        ),
        ("静かな港", "U 0071\nSOA • JP", Why::NameNotRead, "soa 71"),
        (
            "Lantern Keeper",
            "U OO7I\nSOA • EN",
            Why::ApproximateFooter,
            "soa 71",
        ),
        (
            "Quiet Harbor",
            "U 0073\nSOA • EN",
            Why::FooterNotInIndex,
            "soa 72",
        ),
        ("Quiet Harbor", "123/302", Why::ApproximateFooter, "neo 123"),
        ("Quiet Harbor", "", Why::NoFooter, "soa 72"),
        (
            "Alarma",
            "P 0001 Promo\nPRM ★ EN",
            Why::PromoFooter,
            "pneo 10p",
        ),
        ("Twin Moons", "", Why::SeveralCards, "soa 90"),
    ] {
        let decision = decide(&[(name, footer)]);
        assert!(!has_entered(&decision), "{name}, {footer}");
        assert_eq!(decision.why, why, "{name}, {footer}");
        assert_eq!(
            prints(&decision).first().map(String::as_str),
            Some(first),
            "{name}, {footer}"
        );
    }
}

/// O mesmo erro em muitos quadros continua sendo um erro.
#[test]
fn repeating_proves_nothing() {
    let decision = decide(&[("Lantern Keeper", "U OO7I\nSOA • EN"); 6]);
    assert_eq!(decision.why, Why::ApproximateFooter);
    let decision = decide(&[("Quiet Harbor", "U 0071\nSOA • EN"); 6]);
    assert_eq!(decision.why, Why::FooterOfAnotherCard);
}

#[test]
fn the_locked_set() {
    let locked = Limits {
        set: Some("neo".to_owned()),
        ..limits()
    };
    let decision = decide_with(&[("Quiet Harbor", "")], &locked, &[]);
    assert_eq!(prints(&decision), ["neo 123"]);
    assert!(!has_entered(&decision), "a trava não substitui o rodapé");
    let decision = decide_with(&[("Quiet Harbor", "U 0072\nSOA • EN")], &locked, &[]);
    assert_eq!(decision.why, Why::AgainstLimits);
    assert_eq!(prints(&decision), ["soa 72", "neo 123"]);
    let decision = decide_with(&[("Lantern Keeper", "")], &locked, &[]);
    assert_eq!(
        prints(&decision),
        ["soa 71"],
        "a lista nunca some por causa da trava"
    );
}

#[test]
fn art_stands_for_the_name() {
    let art = [print(1, "soa", "71", 2026)];
    let decision = decide_with(&[("静かな港", "U 0071\nSOA • JP")], &limits(), &art);
    assert!(has_entered(&decision));
    assert_eq!(decision.why, Why::FooterAndArt);
}

#[test]
fn a_long_list_is_cut() {
    let decision = decide(&[("Endless Reprint", "")]);
    assert!(matches!(
        decision.outcome,
        Outcome::AskPrint { has_more: true, .. }
    ));
    let prints = prints(&decision);
    assert_eq!(prints.len(), 8);
    assert_eq!(
        prints.first().map(String::as_str),
        Some("e9x 5"),
        "a mais nova"
    );
}

#[test]
fn only_the_name() {
    let limits = Limits {
        mode: ScanMode::Name,
        ..limits()
    };
    let decide = |name: &str| decide_with(&[(name, "U 0071\nSOA • JP")], &limits, &[]);
    for (name, why, is_final) in [
        ("Lantern Keeper", Why::ExactName, true),
        ("Lantern Keepr", Why::NearName, false),
    ] {
        let decision = decide(name);
        let Outcome::EnterCard(card) = &decision.outcome else {
            panic!("{name}: {decision:?}");
        };
        assert_eq!((card.card, &*card.name), (CardNo(1), "Lantern Keeper"));
        assert_eq!(card.picture.as_deref(), Some("soa-71-en"));
        assert_eq!((decision.why, decision.is_final), (why, is_final), "{name}");
    }
    for (name, why, expected) in [
        ("Alarma", Why::NearNames, vec![3, 4]),
        ("Twin Moons", Why::SeveralCards, vec![6, 7]),
        ("Lantem Keeper", Why::NearNames, vec![1]),
    ] {
        let decision = decide(name);
        let Outcome::AskCard { cards, .. } = &decision.outcome else {
            panic!("{name}: {decision:?}");
        };
        let cards: Vec<_> = cards.iter().map(|card| card.card.0).collect();
        assert_eq!((decision.why, cards), (why, expected), "{name}");
    }
}

#[test]
fn nothing_to_say() {
    for mode in [ScanMode::Name, ScanMode::Printing] {
        let limits = Limits { mode, ..limits() };
        for (name, why) in [("", Why::NothingRead), ("Zzyzx qqq", Why::UnknownText)] {
            let decision = decide_with(&[(name, "")], &limits, &[]);
            assert_eq!(decision.outcome, Outcome::NoAnswer);
            assert_eq!((decision.why, decision.is_final), (why, false));
        }
    }
}
