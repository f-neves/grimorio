//! Cartas e edições inventadas.

use super::*;
use crate::batch::BatchReading;

struct Fake {
    names: NameBook,
    prints: Vec<Print>,
    updated_at: &'static str,
}

/// O índice das cartas inventadas está velho: a carta de uma impressão só não entra pelo nome.
const TODAY: &str = "2026-12-27";

fn at(ms: u64) -> Moment<'static> {
    Moment { ms, today: TODAY }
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

    fn prints(&self, pairs: &[(String, String)]) -> Result<Vec<Option<Print>>, StoreError> {
        let find = |(set, number): &(String, String)| {
            let is_it = |print: &&Print| (&print.set, &print.number) == (set, number);
            self.prints.iter().find(is_it).cloned()
        };
        Ok(pairs.iter().map(find).collect())
    }

    fn updated_at(&self) -> &str {
        self.updated_at
    }
}

/// O índice com uma impressão antiga da "Quiet Harbor", a `old 195`.
fn with_old(modern_footer: ModernFooter) -> Fake {
    let mut index = index();
    index.prints.push(Print {
        modern_footer,
        printed_total: Some(215),
        ..print(2, "old", "195", 1997)
    });
    index
}

const OLD: &str = "195/215 C";
const MODERN: &str = "195/215 C\nOLD • EN";

fn look_for_proxy(index: &Fake, frames: &[(&str, &str)], ms: u64) -> (Decision, Vec<ProxySign>) {
    let reading = reading_of(index, frames);
    let decision = reading.decide(at(ms), index, &limits(), &[]).unwrap();
    let signs = decision.proxies.iter().map(|mark| {
        assert_eq!((&*mark.set, &*mark.number), ("old", "195"));
        assert_eq!(mark.clue, ProxyClue::ModernFooter);
        mark.sign
    });
    let signs = signs.collect();
    (decision, signs)
}

#[test]
fn a_modern_footer_on_an_old_card_is_a_proxy() {
    let name = "Quiet Harbor";
    let index = with_old(ModernFooter::Never);
    let (decision, signs) = look_for_proxy(&index, &[(name, MODERN)], 1_500);
    assert!(has_entered(&decision) && decision.is_final, "{decision:?}");
    assert_eq!(signs, [ProxySign::Certain]);
    // A original não tem sinal nenhum.
    let (decision, signs) = look_for_proxy(&index, &[(name, OLD)], 1_500);
    assert!(has_entered(&decision) && signs.is_empty(), "{decision:?}");
    // O idioma faz parte do sinal.
    let (_, signs) = look_for_proxy(&index, &[(name, "195/215 C\nOLD")], 1_500);
    assert_eq!(signs, []);
}

#[test]
fn a_print_that_may_have_the_modern_footer_asks() {
    let index = with_old(ModernFooter::Maybe);
    let frames = [("Quiet Harbor", MODERN)];
    let (decision, signs) = look_for_proxy(&index, &frames, 1_500);
    assert_eq!(signs, [ProxySign::Doubt]);
    assert!(matches!(decision.outcome, Outcome::AskProxy(_)));
    assert!(decision.is_final, "outro quadro não daria a certeza");
    let index = with_old(ModernFooter::Yes);
    let (decision, signs) = look_for_proxy(&index, &frames, 1_500);
    assert!(has_entered(&decision) && signs.is_empty());
}

/// O quadro que só desmente levanta a dúvida, e ela não some com os quadros limpos que vêm depois.
#[test]
fn the_doubt_of_one_frame_stays() {
    let index = with_old(ModernFooter::Never);
    let name = "Quiet Harbor";
    let mut reading = CardReading::default();
    let mut denying = frame(0, name, MODERN);
    denying.only_denies = true;
    reading.push(&denying, &index);
    for seq in 1..5 {
        reading.push(&frame(seq, name, OLD), &index);
    }
    let decide = |reading: &CardReading, ms| {
        let decision = reading.decide(at(ms), &index, &limits(), &[]).unwrap();
        let is_ask = matches!(
            decision.outcome,
            Outcome::AskProxy(_) | Outcome::AskPrint { .. }
        );
        assert!(is_ask, "{decision:?}");
        assert_eq!(decision.proxies[0].sign, ProxySign::Doubt);
        decision.is_final
    };
    decide(&reading, 1_500);
    assert!(decide(&reading, 9_000));
    // Nem com muitos quadros ele dá a certeza sozinho.
    for seq in 5..9 {
        let mut denying = frame(seq, name, MODERN);
        denying.only_denies = true;
        reading.push(&denying, &index);
    }
    decide(&reading, 1_500);
}

/// O código e o número de outra carta à vista, e outro número lido uma vez, tiram a certeza.
#[test]
fn another_card_in_sight_never_marks_the_original() {
    let index = with_old(ModernFooter::Never);
    let name = "Quiet Harbor";
    let beside = "195/215 C\n0071 U\nSOA • EN";
    for frames in [
        vec![(name, OLD), (name, beside), (name, beside)],
        vec![(name, OLD), (name, "195/215 C\nSOA • EN"), (name, OLD)],
        vec![
            (name, MODERN),
            (name, MODERN),
            (name, "0196/215 C\nOLD • EN"),
        ],
        vec![(name, MODERN), (name, MODERN), ("Stone Tide", MODERN)],
        // O número e o total de outra edição, com o código da vizinha.
        vec![(name, "195/280 C\nOLD • EN")],
        // Uma vez só, antes ou depois dos dois certos, e também sem o número.
        vec![
            (name, "195/280 C\nOLD • EN"),
            (name, MODERN),
            (name, MODERN),
        ],
        vec![(name, MODERN), (name, "195/280 C"), (name, MODERN)],
        vec![(name, "/280 C"), (name, MODERN), (name, MODERN)],
    ] {
        let (decision, signs) = look_for_proxy(&index, &frames, 9_000);
        assert!(
            !signs.contains(&ProxySign::Certain),
            "{frames:?}: {decision:?}"
        );
    }
}

/// O total de outra edição, no quadro que só desmente.
#[test]
fn another_total_that_only_denies_leaves_the_doubt() {
    let index = with_old(ModernFooter::Never);
    let name = "Quiet Harbor";
    for total in ["195/280 C\nOLD • EN", "195/280 C", "/280"] {
        let mut reading = reading_of(&index, &[(name, MODERN)]);
        let mut denying = frame(2, name, total);
        denying.only_denies = true;
        reading.push(&denying, &index);
        let decision = reading.decide(at(9_000), &index, &limits(), &[]).unwrap();
        let signs: Vec<_> = decision.proxies.iter().map(|mark| mark.sign).collect();
        assert_eq!(signs, [ProxySign::Doubt], "{total}: {decision:?}");
        assert!(!has_entered(&decision));
    }
}

/// Uma original moderna, com a mesma letra do código trocada em dois quadros, parece a antiga.
#[test]
fn a_print_to_choose_is_never_a_certain_proxy() {
    let mut index = with_old(ModernFooter::Never);
    // O mesmo número, e o código a uma letra.
    index.prints.push(print(2, "olb", "195", 2026));
    let frames = [("Quiet Harbor", "C 0195\nOLD • EN")];
    let (decision, signs) = look_for_proxy(&index, &frames, 1_500);
    assert_eq!(decision.why, Why::NearPrinting, "{decision:?}");
    assert!(matches!(decision.outcome, Outcome::AskPrint { .. }));
    assert_eq!(signs, [ProxySign::Doubt]);
}

const NAMES: [(&str, u32); 16] = [
    ("War Hammer", 13),
    ("The Recycler", 13),
    ("Salt Road", 12),
    ("Tidal Envoy", 10),
    ("Raio", 11),
    ("Forest Path", 9),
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
        finishes: vec![CardFinish::Nonfoil],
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
        printed_total: (set == "neo").then_some(302),
        has_token: false,
        has_named_token: false,
        titles: Vec::new(),
        has_english_pt: false,
        langs: vec![
            lang("en", Some(format!("{set}-{number}-en"))),
            lang("ja", None),
        ],
        finishes: vec![CardFinish::Nonfoil],
        look: PrintLook::default(),
        modern_footer: ModernFooter::Yes,
    }
}

fn in_portuguese(mut print: Print) -> Print {
    let id = Some(format!("{}-{}-pt", print.set, print.number));
    print.langs.push(PrintLang {
        lang: "pt".to_owned(),
        id,
        finishes: vec![CardFinish::Nonfoil],
    });
    print
}

fn index() -> Fake {
    let mut prints = vec![
        print(1, "soa", "71", 2026),
        print(2, "soa", "72", 2026),
        in_portuguese(print(2, "neo", "123", 2022)),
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
        Print {
            has_token: true,
            ..print(10, "neo", "1", 2022)
        },
        print(11, "soa", "150", 2026),
        print(9, "soa", "329", 2026),
        print(9, "soa", "39", 2026),
        print(13, "neo", "135", 2023),
        Print {
            titles: vec!["The Recycler".to_owned()],
            ..print(13, "e1x", "919", 2023)
        },
        print(12, "soa", "60", 2026),
        print(12, "sob", "60", 2025),
        print(6, "soa", "90", 2026),
        print(7, "neo", "91", 2022),
    ];
    prints.extend((0..10).map(|at| print(8, &format!("e{at}x"), "5", 2000 + at)));
    Fake {
        names: NameBook::new(NAMES.map(|(name, card)| {
            let is_translated = matches!(name, "Guardiã da Lanterna" | "Porto Calmo");
            let lang = if is_translated { "pt" } else { "en" };
            (name, CardNo(card), lang)
        })),
        prints,
        updated_at: "2026-01-01T10:00:00+00:00",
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
        only_denies: false,
    }
}

fn limits() -> Limits {
    Limits {
        mode: ScanMode::Printing,
        set: None,
        finish: None,
        patience_ms: PATIENCE_MS,
    }
}

/// Um quadro sozinho na lista vem duas vezes: uma só nunca faz entrar.
fn reading_of(index: &Fake, frames: &[(&str, &str)]) -> CardReading {
    let times = if frames.len() == 1 { 2 } else { 1 };
    let mut reading = CardReading::default();
    for (seq, (name, footer)) in (0..).zip(frames.iter().cycle().take(frames.len() * times)) {
        reading.push(&frame(seq, name, footer), index);
    }
    reading
}

fn decide_with(frames: &[(&str, &str)], limits: &Limits, art: &[Print]) -> Decision {
    let index = index();
    let reading = reading_of(&index, frames);
    reading.decide(at(1_500), &index, limits, art).unwrap()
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
    for (name, far) in [("LANTERN KEEPER", 0), ("Lantem Keeper", 2)] {
        let decision = decide(&[(name, "U 0071\nSOA • JP")]);
        assert!(has_entered(&decision), "{name}: {decision:?}");
        assert_eq!(prints(&decision), ["soa 71"], "{name}");
        assert_eq!(decision.why, Why::FooterAndName, "{name}");
        assert_eq!(decision.name_distance, Some(far), "{name}");
        assert_eq!(decision.lang, Some(lang("ja", true)));
        assert!(decision.is_final);
        assert!(!decision.by_choice && !decision.maybe_foil);
    }
    let decision = decide(&[("Lantern Keeper", "U 0071\nSOA ★ JP")]);
    assert!(has_entered(&decision) && decision.maybe_foil);
    let decision = decide(&[("Lantern Keeper", "U 0071\nSOA ★ PT")]);
    assert!(!has_entered(&decision) && decision.maybe_foil);
    assert_eq!(decision.why, Why::FooterNotInIndex);
    assert_eq!(
        decision.lang,
        Some(lang("pt", false)),
        "o índice não tem em português"
    );
}

#[test]
fn twins_always_ask_and_the_common_comes_first() {
    let frames = [("Alarma", "0010/302 R\nNEO • EN")];
    let decision = decide(&frames);
    assert_eq!(decision.why, Why::TwinPrintings);
    assert!(decision.is_final);
    assert_eq!(prints(&decision), ["neo 10", "pneo 10p", "plst NEO-10"]);
    assert!(!decision.is_first_likely, "só empata com as gêmeas");
}

#[test]
fn a_footer_one_sign_from_another_printing_always_asks() {
    for (kind, name, footer, expected) in [
        (
            "sinal trocado",
            "Alarmar",
            "U 0200\nSOA • EN",
            ["soa 200", "soa 201"],
        ),
        (
            "sinal perdido",
            "Forest Path",
            "C 039\nSOA • EN",
            ["soa 39", "soa 329"],
        ),
        (
            "código da edição",
            "Salt Road",
            "C 0060\nSOA • EN",
            ["soa 60", "sob 60"],
        ),
    ] {
        let frame = (name, footer);
        for frames in [&[frame][..], &[frame; 6]] {
            let decision = decide(frames);
            assert_eq!(decision.why, Why::NearPrinting, "{kind}");
            assert!(!has_entered(&decision) && decision.is_final, "{kind}");
            assert_eq!(prints(&decision), expected, "{kind}");
        }
    }
}

#[test]
fn frames_that_disagree_ask() {
    let one = ("Alarmar", "U 0200\nSOA • EN");
    let other = ("Alarmar", "U 0201\nSOA • EN");
    let decision = decide(&[one, one, other]);
    assert_eq!(decision.why, Why::FramesDisagree);
    assert!(!has_entered(&decision));
}

#[test]
fn the_wait_ends() {
    let index = index();
    let mut reading = CardReading::default();
    let decide =
        |reading: &CardReading, now| reading.decide(at(now), &index, &limits(), &[]).unwrap();
    assert!(!decide(&reading, 9_000).is_final, "nenhum quadro ainda");
    // O quadro em que nada se leu não começa a contar.
    reading.push(&frame(0, "", " "), &index);
    assert!(!decide(&reading, 9_000).is_final);
    let mut first = frame(1, "Quiet Harbor", "");
    first.at_ms = 1_000;
    reading.push(&first, &index);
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
        // Sem o nome, ou com o de outra carta, nada está provado.
        let is_card_doubtful = matches!(why, Why::NameNotRead | Why::FooterOfAnotherCard);
        assert!(!(is_card_doubtful && decision.is_first_likely), "{name}");
        assert_eq!(
            prints(&decision).first().map(String::as_str),
            Some(first),
            "{name}, {footer}"
        );
    }
}

/// Uma leitura só pode ser a errada, e nada mostra que é.
#[test]
fn one_frame_never_enters() {
    let index = index();
    for mode in [ScanMode::Printing, ScanMode::Name] {
        let limits = Limits { mode, ..limits() };
        let mut reading = CardReading::default();
        for (seq, enters) in [(0, false), (1, true)] {
            reading.push(&frame(seq, "Lantern Keeper", "U 0071\nSOA • EN"), &index);
            let decision = reading.decide(at(1_500), &index, &limits, &[]).unwrap();
            assert_eq!(has_entered(&decision), enters, "{decision:?}");
            assert_eq!(decision.is_final, enters);
            assert!(enters || decision.why == Why::NeedsAnotherFrame);
        }
    }
    // O código que só veio uma vez: os outros dois trazem o número e um total que o índice não sabe.
    let once = ("Quiet Harbor", "R 0072\nSOA • EN");
    let total = ("Quiet Harbor", "072/280");
    let decision = decide(&[("Quiet Harbor", ""), once, total, total]);
    assert!(!has_entered(&decision), "{decision:?}");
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

/// Ela diz que carta mostrar, e sem o nome nenhuma entra.
#[test]
fn art_only_suggests() {
    let art = [print(1, "soa", "71", 2026)];
    let decision = decide_with(&[("静かな港", "U 0071\nSOA • JP")], &limits(), &art);
    assert_eq!(decision.why, Why::NeedsAnotherFrame);
    assert_eq!(prints(&decision), ["soa 71"]);
}

/// O custo que veio na linha do nome não o torna parecido.
#[test]
fn the_cost_glued_to_the_name_is_dropped() {
    let by_name = Limits {
        mode: ScanMode::Name,
        ..limits()
    };
    for (name, footer, limits) in [
        ("Lantern Keeper 3", "U 0071\nSOA • EN", limits()),
        ("Guardiã da Lanterna 3", "", by_name.clone()),
        ("Lantern Keeper 12", "", by_name),
    ] {
        let decision = decide_with(&[(name, footer)], &limits, &[]);
        assert!(has_entered(&decision), "{name}: {decision:?}");
        assert_eq!(decision.name_distance, Some(0), "{name}");
    }
    // No quadro que só desmente, o nome de outra carta também conta com o custo.
    let index = index();
    let mut reading = reading_of(&index, &[("Lantern Keeper", "U 0071\nSOA • EN")]);
    let doubt = FrameText {
        only_denies: true,
        ..frame(2, "Quiet Harbor 2", "")
    };
    reading.push(&doubt, &index);
    let decision = reading.decide(at(1_500), &index, &limits(), &[]).unwrap();
    assert!(!has_entered(&decision), "{decision:?}");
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

/// "/302" sem o número não decide nada, e diz de que edição a carta pode ser.
#[test]
fn the_total_alone_only_orders_the_list() {
    let mut index = index();
    index.prints.push(print(8, "neo", "250", 1999));
    let answer = |footer: &str| {
        let reading = reading_of(&index, &[("Endless Reprint", footer)]);
        reading.decide(at(1_500), &index, &limits(), &[]).unwrap()
    };
    let without = answer("");
    assert!(!prints(&without).contains(&"neo 250".to_owned()));
    let with = answer("/302");
    assert_eq!(prints(&with)[..2], ["neo 250", "e9x 5"]);
    assert_eq!(prints(&with).len(), prints(&without).len());
    assert!(!has_entered(&with));
    assert_eq!((with.why, with.is_final), (without.why, without.is_final));
    assert_eq!(prints(&answer("/303")), prints(&without));
}

/// Um terreno tem dezenas de impressões na mesma edição: a do número lido vem na frente.
#[test]
fn the_number_goes_before_the_others_of_the_same_total() {
    let mut index = index();
    let many = (250..262).map(|number| print(8, "neo", &number.to_string(), 2022));
    index.prints.extend(many);
    // Com o código a dizer outra edição, só o número e o total apontam a impressão.
    let reading = reading_of(&index, &[("Endless Reprint", "261/302 L\nZZZ • EN")]);
    let decision = reading.decide(at(1_500), &index, &limits(), &[]).unwrap();
    assert!(!has_entered(&decision));
    assert_eq!(prints(&decision)[0], "neo 261");
}

/// O número lido de uma edição antiga, sem total no índice, não some atrás das que têm o total.
#[test]
fn the_others_of_the_total_do_not_push_the_number_out() {
    let mut index = index();
    let many = (250..262).map(|number| print(8, "neo", &number.to_string(), 2022));
    index.prints.extend(many);
    index.prints.push(print(8, "old", "149", 1993));
    let reading = reading_of(&index, &[("Endless Reprint", "149/302 L")]);
    let decision = reading.decide(at(1_500), &index, &limits(), &[]).unwrap();
    assert!(!has_entered(&decision));
    assert_eq!(prints(&decision)[0], "old 149");
}

/// O total de um quadro sem o nome pode ser de outra carta: não mexe na lista.
#[test]
fn the_total_of_a_nameless_frame_orders_nothing() {
    let mut index = index();
    index.prints.push(print(8, "neo", "250", 1999));
    let answer = |footer: &str| {
        let frames = [("Endless Reprint", ""), ("", footer)];
        let reading = reading_of(&index, &frames);
        prints(&reading.decide(at(1_500), &index, &limits(), &[]).unwrap())
    };
    assert_eq!(answer("/302"), answer(""));
}

#[test]
fn only_the_name() {
    let limits = Limits {
        mode: ScanMode::Name,
        ..limits()
    };
    let decide = |name: &str, footer| decide_with(&[(name, footer)], &limits, &[]);
    for (name, why) in [
        ("Lantern Keeper", Why::ExactName),
        ("Lantern Keepr", Why::NearName),
    ] {
        let decision = decide(name, "U 0071\nSOA • JP");
        let Outcome::EnterCard(card) = &decision.outcome else {
            panic!("{name}: {decision:?}");
        };
        assert_eq!((card.card, &*card.name), (CardNo(1), "Lantern Keeper"));
        assert_eq!(card.picture.as_deref(), Some("soa-71-en"));
        assert_eq!((decision.why, decision.is_final), (why, true), "{name}");
    }
    for (name, why, expected) in [
        ("Alarma", Why::NearNames, vec![3, 4]),
        ("Twin Moons", Why::SeveralCards, vec![6, 7]),
        ("Lantem Keeper", Why::NearNames, vec![1]),
        ("Lantern Keepr", Why::NearNames, vec![1]),
    ] {
        let decision = decide(name, "");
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

/// A leva guarda as impressões da resposta, para a tela a refazer.
#[test]
fn a_batch_keeps_the_prints_of_the_answer() {
    let entered = decide(&[("Lantern Keeper", "U 0071\nSOA • EN")]);
    let pair = |set: &str, number: &str| (set.to_owned(), number.to_owned());
    assert_eq!(BatchReading::of(&entered).options, [pair("soa", "71")]);
    let decision = Decision {
        outcome: Outcome::AskFinish {
            prints: Box::new([
                print(13, "8ed", "283", 2003),
                print(13, "8ed", "283★", 2003),
            ]),
        },
        ..entered
    };
    let reading = BatchReading::of(&decision);
    assert_eq!(reading.options, [pair("8ed", "283"), pair("8ed", "283★")]);
    assert!(!reading.has_more);
    let asked = decide(&[("Alarma", "0010/302 R\nNEO • EN")]);
    assert_eq!(BatchReading::of(&asked).options.len(), 3);
}

/// O idioma e a estrela servem à tela também quando nada se reconheceu.
#[test]
fn no_answer_still_says_the_language_and_the_star() {
    for mode in [ScanMode::Name, ScanMode::Printing] {
        let limits = Limits { mode, ..limits() };
        let decision = decide_with(&[("静かな港", "U 0999\nSOA ★ JP")], &limits, &[]);
        assert_eq!(decision.outcome, Outcome::NoAnswer);
        assert_eq!(decision.lang, Some(lang("ja", false)));
        assert!(decision.maybe_foil);
    }
}

/// Os achados da primeira leitura das regras: cada um entrava, ou respondia outra coisa.
mod review {
    use super::*;

    /// A ficha tem o nome, o código e o número da carta: nada no rodapé prova que não é ela.
    #[test]
    fn the_print_with_a_token_twin_always_asks() {
        let by_name = Limits {
            mode: ScanMode::Name,
            ..limits()
        };
        for footer in [
            "001/025 T\nNEO • EN",
            "001\nNEO • EN",
            "001/302 R\nNEO • EN",
        ] {
            let frames = [("Tidal Envoy", footer); 3];
            let decision = decide_with(&frames, &limits(), &[]);
            assert_eq!(decision.why, Why::TokenFooter, "{footer}");
            assert!(!has_entered(&decision) && decision.maybe_token && decision.is_final);
            assert_eq!(prints(&decision), ["neo 1"], "{footer}");
            let decision = decide_with(&frames, &by_name, &[]);
            assert_eq!(decision.why, Why::TokenFooter, "{footer}");
            assert!(!has_entered(&decision) && decision.maybe_token && decision.is_final);
        }
    }

    /// Nas outras, o T é leitura ruim daquele quadro.
    #[test]
    fn a_token_footer_waits_for_a_good_one() {
        let right = ("Lantern Keeper", "U 0071\nSOA • EN");
        for bad in ["001/025 T\nNEO • EN", "071 T\nSOA • EN", "2 T", "1/2 T"] {
            let bad = ("Lantern Keeper", bad);
            assert!(!has_entered(&decide(&[bad])), "{bad:?}");
            assert!(has_entered(&decide(&[bad, right, right])), "{bad:?}");
            assert!(has_entered(&decide(&[right, bad, right])), "{bad:?}");
        }
        for mode in [ScanMode::Printing, ScanMode::Name] {
            let limits = Limits { mode, ..limits() };
            let token = ("Lantern Keeper", "001/025 T\nNEO • EN");
            let decision = decide_with(&[token], &limits, &[]);
            assert_eq!(decision.why, Why::TokenFooter, "{mode:?}");
            assert!(decision.maybe_token && !decision.is_final, "{mode:?}");
            assert!(
                has_entered(&decide_with(&[token, right, right], &limits, &[])),
                "{mode:?}"
            );
        }
        // A que não tem nome de carta também diz que é ficha.
        let decision = decide(&[("Zzyzx qqq", "001/025 T\nNEO • EN")]);
        assert_eq!(decision.why, Why::TokenFooter);
    }

    #[test]
    fn two_right_totals_undo_a_wrong_one() {
        let (right, cut) = ("0123/302 R\nNEO • EN", "0123/30 R\nNEO • EN");
        let (right, cut) = (("Quiet Harbor", right), ("Quiet Harbor", cut));
        for mode in [ScanMode::Printing, ScanMode::Name] {
            let limits = Limits { mode, ..limits() };
            for frames in [&[cut][..], &[cut, right], &[cut, cut]] {
                let decision = decide_with(frames, &limits, &[]);
                assert_eq!(decision.why, Why::TotalDiffers, "{mode:?}");
                assert!(!has_entered(&decision) && !decision.is_final, "{mode:?}");
            }
            assert!(has_entered(&decide_with(
                &[cut, right, right],
                &limits,
                &[]
            )));
        }
    }

    /// A edição travada não esconde a impressão que se leu.
    #[test]
    fn a_doubt_shows_what_was_read() {
        let locked = Limits {
            set: Some("soa".to_owned()),
            ..limits()
        };
        let cut = ("Quiet Harbor", "0123/30 R\nNEO • EN");
        let decision = decide_with(&[cut], &locked, &[]);
        assert_eq!(decision.why, Why::TotalDiffers);
        assert_eq!(prints(&decision), ["neo 123", "soa 72"]);
        let token = ("Tidal Envoy", "001/025 T\nNEO • EN");
        assert_eq!(prints(&decide_with(&[token], &locked, &[])), ["neo 1"]);
    }

    #[test]
    fn a_footer_confirms_a_short_name() {
        let frames = [("Ralo", "U 0150\nSOA • EN")];
        let decision = decide(&frames);
        assert!(has_entered(&decision));
        assert_eq!(
            (decision.why, decision.name_distance),
            (Why::FooterAndName, Some(1))
        );
        let by_name = Limits {
            mode: ScanMode::Name,
            ..limits()
        };
        assert!(!has_entered(&decide_with(&frames, &by_name, &[])));
        // O rodapé adivinhado não confirma.
        assert!(!has_entered(&decide(&[("Ralo", "U O150\nSOA • EN")])));
    }

    /// Num quadro só, o rodapé que não é de impressão nenhuma da carta não prova nem desmente. Em
    /// dois, pode ser o de uma que o índice não tem, por mais quadros que leiam outro.
    #[test]
    fn a_repeated_footer_of_no_printing_asks() {
        let name = "Lantern Keeper";
        let right = (name, "U 0071\nSOA • EN");
        for (wrong, why) in [
            ("U 0171\nSOA • EN", Why::FooterNotInIndex),
            ("U 0071\nXYZ • EN", Why::FooterNotInIndex),
            ("R 0072\nSOA • EN", Why::FooterOfAnotherCard),
        ] {
            let wrong = (name, wrong);
            let decision = decide(&[wrong, right]);
            assert_eq!(decision.why, Why::NeedsAnotherFrame);
            assert!(!has_entered(&decision) && !decision.is_final);
            assert!(has_entered(&decide(&[wrong, right, right])));
            let frames = [right, wrong, right, wrong, right, right];
            let decision = decide_with(&frames, &limits(), &[]);
            assert_eq!((decision.why, decision.is_final), (why, true));
            assert_eq!(prints(&decision)[0], "soa 71");
        }
        // O número sem o código não diz de que edição é.
        let wrong = (name, "U 0171");
        assert!(has_entered(&decide(&[wrong, wrong, wrong, right, right])));
    }

    #[test]
    fn a_promo_footer_without_a_name_says_so() {
        let decision = decide(&[("Zzyzx qqq", "P 0001 Promo\nPRM ★ EN")]);
        assert_eq!(decision.why, Why::PromoFooter);
        assert_eq!(decision.outcome, Outcome::NoAnswer);
    }

    #[test]
    fn art_says_the_card_and_not_the_edition() {
        let art = [print(3, "neo", "10", 2022)];
        let frames = [("静かな港", "0010/302 R\nNEO • JP")];
        let decision = decide_with(&frames, &limits(), &art);
        assert_eq!(decision.why, Why::TwinPrintings);
        assert_eq!(prints(&decision), ["neo 10", "pneo 10p", "plst NEO-10"]);
    }

    #[test]
    fn an_exact_name_is_never_ignored() {
        let art = [print(1, "soa", "71", 2026)];
        let frames = [("Quiet Harbor", "U 0071\nSOA • EN")];
        let decision = decide_with(&frames, &limits(), &art);
        assert_eq!(decision.why, Why::FooterOfAnotherCard);
        assert!(!has_entered(&decision));
    }

    #[test]
    fn a_promo_footer_shows_the_promos() {
        let frames = [("Alarma", "P 0001 Promo\nPRM ★ EN")];
        let decision = decide_with(&frames, &limits(), &[]);
        assert_eq!(decision.why, Why::PromoFooter);
        assert_eq!(
            prints(&decision).first().map(String::as_str),
            Some("pneo 10p")
        );
    }

    #[test]
    fn a_lost_sign_is_as_bad_as_a_changed_one() {
        let one = |number: &str| print(9, "soa", number, 2026);
        for (a, b) in [("29", "1029"), ("71", "171"), ("1", "10"), ("71", "72")] {
            assert!(is_one_sign_away(&one(a), &one(b)), "{a} {b}");
            assert!(is_one_sign_away(&one(b), &one(a)), "{b} {a}");
        }
        for (a, b) in [("71", "71"), ("71", "85"), ("12", "345")] {
            assert!(!is_one_sign_away(&one(a), &one(b)), "{a} {b}");
        }
        assert!(is_one_sign_away(&one("7"), &print(9, "so", "7", 2026)));
    }

    /// Mesmo que o outro rodapé não seja de carta nenhuma.
    #[test]
    fn another_reading_asks_for_a_second_frame() {
        let right = ("Lantern Keeper", "U 0071\nSOA • EN");
        for other in ["U 0555\nSOA • EN", "U 0555", "U 0071\nXYZ • EN"] {
            let other = ("Lantern Keeper", other);
            let decision = decide(&[right, other]);
            assert_eq!(decision.why, Why::NeedsAnotherFrame, "{other:?}");
            assert_eq!(prints(&decision), ["soa 71"]);
            assert!(has_entered(&decide(&[right, other, right])), "{other:?}");
        }
    }

    /// "Alarme" só parece "Alarma", e a carta é "Alarmar".
    #[test]
    fn the_neighbour_of_a_near_name_asks() {
        let by_name = Limits {
            mode: ScanMode::Name,
            ..limits()
        };
        let cards = |frames: &[(&str, &str)]| {
            let decision = decide_with(frames, &by_name, &[]);
            let cards = match &decision.outcome {
                Outcome::EnterCard(card) => vec![card.card.0],
                Outcome::AskCard { cards, .. } => cards.iter().map(|card| card.card.0).collect(),
                _ => Vec::new(),
            };
            (decision.why, cards)
        };
        let near = (Why::NearNames, vec![3, 4]);
        assert_eq!(cards(&[("Alarme", "")]), near);
        // "Alarma" pode ser "Alarmar" sem o fim, e o rodapé é dela.
        let other = (Why::FooterOfAnotherCard, vec![4, 3]);
        assert_eq!(cards(&[("Alarme", "U 0200\nSOA • EN")]), other);
        // O nome exato também, até que mais quadros leiam o rodapé dela.
        let wrong = ("Quiet Harbor", "U 0071\nSOA • EN");
        let right = ("Quiet Harbor", "U 0072\nSOA • EN");
        let other = (Why::FooterOfAnotherCard, vec![2, 1]);
        assert_eq!(cards(&[wrong]), other);
        assert_eq!(cards(&[wrong, right]), other);
        let entered = (Why::ExactName, vec![2]);
        assert_eq!(cards(&[wrong, right, right]), entered);
    }

    /// Num recorte só, como em dois.
    #[test]
    fn no_footer_of_the_crop_is_lost() {
        let token = "0071\nT 0071\nSOA • EN";
        let right = ("Lantern Keeper", "U 0071\nSOA • EN");
        for mode in [ScanMode::Printing, ScanMode::Name] {
            let limits = Limits { mode, ..limits() };
            let token = ("Lantern Keeper", token);
            let decision = decide_with(&[token], &limits, &[]);
            assert_eq!(decision.why, Why::TokenFooter, "{mode:?}");
            assert!(!decision.is_final && !has_entered(&decision), "{mode:?}");
            assert!(has_entered(&decide_with(&[token, right], &limits, &[])));
        }
    }

    /// Nem a trava de edição esconde uma das duas.
    #[test]
    fn two_footers_of_one_frame_show_both() {
        let mut two = frame(0, "Quiet Harbor", "U 0072\nSOA • EN");
        let other = frame(0, "", "0123/302 R\nNEO • EN");
        two.footers.extend(other.footers);
        let index = index();
        let mut reading = CardReading::default();
        reading.push(&two, &index);
        for set in [None, Some("neo"), Some("soa")] {
            let limits = Limits {
                set: set.map(str::to_owned),
                ..limits()
            };
            let decision = reading.decide(at(1_500), &index, &limits, &[]).unwrap();
            assert_eq!(decision.why, Why::FootersDisagree, "{set:?}");
            assert_eq!(prints(&decision), ["neo 123", "soa 72"], "{set:?}");
        }
    }

    /// As muitas impressões do nome não empurram a do rodapé para fora da lista.
    #[test]
    fn the_footer_read_stays_near_the_top() {
        let frames = [("Endless Reprint", "U 0071\nSOA • EN")];
        let locked = Limits {
            set: Some("e9x".to_owned()),
            ..limits()
        };
        let decision = decide(&frames);
        assert_eq!(decision.why, Why::FooterOfAnotherCard);
        assert_eq!(prints(&decision)[..3], ["e9x 5", "e8x 5", "soa 71"]);
        let decision = decide_with(&frames, &locked, &[]);
        assert_eq!(prints(&decision), ["e9x 5", "soa 71"]);
    }

    #[test]
    fn a_footer_the_index_lacks_says_so_without_a_name() {
        let decision = decide(&[("静かな港", "U 0555\nSOA • JP")]);
        assert_eq!(decision.why, Why::FooterNotInIndex);
        assert_eq!(decision.outcome, Outcome::NoAnswer);
    }

    /// O quadro que leu dois rodapés não vale por nenhum. Repetido, o que não é da carta já pode ser
    /// o de uma que o índice não tem: no modo da edição não entra mais.
    #[test]
    fn a_frame_that_contradicts_itself_is_no_vote() {
        let index = index();
        let limits = [ScanMode::Printing, ScanMode::Name].map(|mode| Limits { mode, ..limits() });
        for wrong in ["U 0171\nSOA • EN", "R 0072\nSOA • EN"] {
            for (count, by_print) in [(1, true), (3, false)] {
                let mut reading = CardReading::default();
                for seq in 0..count + 2 {
                    let mut frame = frame(seq, "Lantern Keeper", "U 0071\nSOA • EN");
                    if seq < count {
                        frame.footers.extend(super::frame(0, "", wrong).footers);
                    }
                    reading.push(&frame, &index);
                    let is_last = seq == count + 1;
                    for (limits, enters) in limits.iter().zip([by_print, true]) {
                        let decision = reading.decide(at(1_500), &index, limits, &[]).unwrap();
                        let enters = enters && is_last;
                        assert_eq!(has_entered(&decision), enters, "{wrong}: {decision:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_total_never_enters_as_the_number() {
        // O 300 é de outra carta deste nome.
        for footer in [
            "123/300R\nNEO • EN",
            "123 300 R\nNEO • EN",
            "l23x/300R\nNEO • EN",
        ] {
            let decision = decide(&[("Stone Tide", footer)]);
            assert!(!has_entered(&decision), "{footer}: {decision:?}");
        }
        let decision = decide(&[("Lantern Keeper", "U 0071 T 0071\nSOA • EN")]);
        assert_eq!(decision.why, Why::TokenFooter);
    }

    #[test]
    fn name_and_footer_come_from_the_same_frame() {
        let (name, footer) = (("Lantern Keeper", ""), ("", "U 0071\nSOA • EN"));
        let decision = decide(&[name, footer, footer]);
        assert_eq!(decision.why, Why::NeedsAnotherFrame);
        assert_eq!(prints(&decision), ["soa 71"]);
        let both = ("Lantern Keeper", "U 0071\nSOA • EN");
        assert!(!has_entered(&decide(&[name, footer, both])));
        assert!(has_entered(&decide(&[name, footer, both, both])));
    }

    /// "The Recycler" é uma impressão só da carta.
    #[test]
    fn a_title_is_only_of_the_prints_that_show_it() {
        for (name, footer, expected) in [
            ("The Recycler", "R 0919\nE1X • EN", Some("e1x 919")),
            ("War Hammer", "R 0919\nE1X • EN", Some("e1x 919")),
            ("War Hammer", "135/302 R\nNEO • EN", Some("neo 135")),
            ("The Recycler", "135/302 R\nNEO • EN", None),
        ] {
            let decision = decide(&[(name, footer)]);
            if let Some(expected) = expected {
                assert!(has_entered(&decision), "{name}, {footer}: {decision:?}");
                assert_eq!(prints(&decision), [expected]);
            } else {
                assert_eq!(decision.why, Why::NeedsAnotherFrame);
                assert_eq!(prints(&decision), ["neo 135", "e1x 919"]);
            }
        }
    }

    /// Só o nome, e há ficha que se chama assim.
    #[test]
    fn a_name_that_is_also_of_a_token_needs_a_footer() {
        let by_name = Limits {
            mode: ScanMode::Name,
            ..limits()
        };
        let decision = decide_with(&[("Tidal Envoy", "")], &by_name, &[]);
        assert_eq!(decision.why, Why::TokenFooter);
        assert!(!has_entered(&decision) && decision.maybe_token);
        // A ficha de outra edição, com outro número.
        let mut index = index();
        for print in &mut index.prints {
            print.has_named_token = print.card == CardNo(1);
        }
        for (footer, enters) in [("", false), ("U 0071\nSOA • EN", true)] {
            let reading = reading_of(&index, &[("Lantern Keeper", footer)]);
            let decision = reading.decide(at(1_500), &index, &by_name, &[]).unwrap();
            assert_eq!(has_entered(&decision), enters, "{footer}");
        }
    }

    /// A mais velha de dez, com o código colado ao idioma.
    #[test]
    fn a_glued_set_is_among_the_first() {
        let decision = decide(&[("Endless Reprint", "U 0005\nE0XEN")]);
        assert_eq!(decision.why, Why::ApproximateFooter);
        assert_eq!(prints(&decision).first().unwrap(), "e0x 5");
    }

    /// Um 171 que o índice não tem também desmente o 71 do mesmo quadro.
    #[test]
    fn an_unknown_footer_also_contradicts_in_name_mode() {
        let by_name = Limits {
            mode: ScanMode::Name,
            ..limits()
        };
        let index = index();
        let right = frame(1, "Lantern Keeper", "U 0071\nSOA • EN");
        let mut both = right.clone();
        both.footers
            .extend(frame(1, "", "U 0171\nSOA • EN").footers);
        let mut reading = CardReading::default();
        reading.push(&frame(0, "Lantern Keeper", "U 0072\nSOA • EN"), &index);
        reading.push(&both, &index);
        reading.push(
            &FrameText {
                seq: 2,
                ..right.clone()
            },
            &index,
        );
        let decide =
            |reading: &CardReading| reading.decide(at(1_500), &index, &by_name, &[]).unwrap();
        assert_eq!(decide(&reading).why, Why::FooterOfAnotherCard);
        for seq in 3..5 {
            reading.push(
                &FrameText {
                    seq,
                    ..right.clone()
                },
                &index,
            );
        }
        assert!(has_entered(&decide(&reading)));
    }

    #[test]
    fn a_cut_fraction_gives_no_number() {
        for footer in ["/300 R\nNEO • EN", " / 300R\nNEO • EN", "|300 R\nNEO • EN"] {
            let decision = decide(&[("Stone Tide", footer)]);
            assert!(!has_entered(&decision), "{footer}: {decision:?}");
        }
    }

    /// Só o ano sai da linha.
    #[test]
    fn the_year_does_not_erase_the_line() {
        for footer in ["U 0071 2026", "2026 U 0071", "2026 0071 U", "U 0071 © 2026"] {
            let footer = format!("{footer}\nSOA • EN");
            assert!(
                has_entered(&decide(&[("Lantern Keeper", &footer)])),
                "{footer}"
            );
        }
        let index = index();
        let mut both = frame(0, "Lantern Keeper", "T 0071 2026\nSOA • EN");
        both.footers
            .extend(frame(0, "", "U 0071\nSOA • EN").footers);
        let mut reading = CardReading::default();
        reading.push(&both, &index);
        let decision = reading.decide(at(1_500), &index, &limits(), &[]).unwrap();
        assert_eq!(decision.why, Why::TokenFooter);
    }

    /// O número num recorte e o código colado em outro.
    #[test]
    fn a_guess_joins_the_crops_of_a_frame() {
        let index = index();
        let mut two = frame(0, "Endless Reprint", "U 0005");
        two.footers.extend(frame(0, "", "E0XEN").footers);
        let mut reading = CardReading::default();
        reading.push(&two, &index);
        let decision = reading.decide(at(1_500), &index, &limits(), &[]).unwrap();
        assert_eq!(prints(&decision).first().unwrap(), "e0x 5");
    }

    /// O nome é o mesmo nos dois idiomas, e a impressão do rodapé lido não saiu naquele.
    #[test]
    fn a_footer_in_a_language_the_print_lacks_is_not_clean() {
        let name = "Lantern Keeper";
        let own = (name, "U 0071\nSOA • EN");
        let foreign = (name, "U 0071\nSOA • PT");
        for (frames, enters) in [
            (&[foreign, own][..], false),
            (&[foreign, own, own], true),
            (&[foreign, foreign], false),
            (&[own, foreign, foreign, own, own], false),
            (&[foreign, (name, "U 0071\nSOA • FR"), own, own], true),
        ] {
            let decision = decide_with(frames, &limits(), &[]);
            assert_eq!(has_entered(&decision), enters, "{frames:?}: {decision:?}");
            assert_eq!(prints(&decision)[0], "soa 71");
        }
        let decision = decide_with(&[foreign, foreign, own, own], &limits(), &[]);
        assert_eq!(decision.why, Why::FooterNotInIndex);
        assert!(decision.is_final);
    }

    /// O nome em português só é das impressões que saíram em português.
    #[test]
    fn a_translated_name_is_only_of_the_translated_prints() {
        for (name, footer, enters) in [
            ("Porto Cálmo", "0123/302 R\nNEO • PT", true),
            // Em português ela se chama Porto Calmo: o nome e o rodapé são de duas cartas.
            ("Quiet Harbor", "0123/302 R\nNEO • PT", false),
            ("Porto Calmo", "0123/302 R\nNEO • EN", false),
            ("Quiet Harbor", "U 0072\nSOA • EN", true),
            ("Porto Calmo", "U 0072\nSOA • EN", false),
            ("Porto Calno", "U 0072\nSOA • EN", false),
        ] {
            let decision = decide(&[(name, footer)]);
            assert_eq!(has_entered(&decision), enters, "{name}, {footer}");
            if !enters {
                assert_eq!(decision.why, Why::NeedsAnotherFrame);
                let mut shown = prints(&decision);
                shown.sort_unstable();
                assert_eq!(shown, ["neo 123", "soa 72"]);
            }
        }
    }
}

/// A carta sem o código da edição, e a de uma impressão só.
mod codeless {
    use super::*;

    const FRESH: &str = "2026-12-20T10:00:00+00:00";

    fn old(card: u32, set: &str, number: &str, date: &str, total: Option<u32>) -> Print {
        Print {
            released_at: date.to_owned(),
            printed_total: total,
            ..print(card, set, number, 2000)
        }
    }

    /// Só a War Hammer (13), com estas impressões.
    fn with(prints: Vec<Print>, updated_at: &'static str) -> Fake {
        Fake {
            names: NameBook::new([("War Hammer", CardNo(13), "en"), ("Raio", CardNo(11), "en")]),
            prints,
            updated_at,
        }
    }

    fn read(index: &Fake, frames: &[(&str, &str)], limits: &Limits) -> Decision {
        let reading = reading_of(index, frames);
        reading.decide(at(1_500), index, limits, &[]).unwrap()
    }

    /// Três edições antigas e uma nova, com o índice velho.
    fn several() -> Fake {
        let prints = vec![
            old(13, "ona", "149", "2001-10-01", Some(350)),
            old(13, "onb", "27", "2013-05-03", Some(156)),
            old(13, "onc", "60", "2005-07-29", None),
            old(13, "neo", "135", "2022-02-18", Some(302)),
        ];
        with(prints, "2026-01-01")
    }

    const LINE: &str = "& 1993-2001 Wizards of the Coast, Inc. 149/350";

    #[test]
    fn number_and_total_enter() {
        let decision = read(&several(), &[("War Hammer", LINE)], &limits());
        assert_eq!(prints(&decision), ["ona 149"]);
        assert!(has_entered(&decision) && decision.is_final && !decision.by_choice);
        assert_eq!(decision.why, Why::NumberAndName);
    }

    #[test]
    fn what_does_not_prove_the_number() {
        for (why, footer) in [
            ("sem total", "Coast, Inc. 149"),
            ("sem a barra", "Coast, Inc. 149 350"),
            ("total de outra", "Coast, Inc. 149/156"),
            ("número de nenhuma", "Coast, Inc. 148/350"),
            ("o índice não sabe o total", "Coast, Inc. 60/359"),
            ("partido", "Coast, Inc. 1-49/350"),
            ("a nova traz o código", "135/302"),
            ("leu-se código e idioma", "149/350\nXYZ EN"),
        ] {
            let decision = read(&several(), &[("War Hammer", footer)], &limits());
            assert!(!has_entered(&decision), "{why}: {decision:?}");
        }
        let decision = read(&several(), &[("Zzyzx qqq", LINE)], &limits());
        assert!(!has_entered(&decision), "sem o nome");
        let apart = [("War Hammer", ""), ("", LINE)];
        let decision = read(&several(), &apart, &limits());
        assert!(!has_entered(&decision), "o número é de outro quadro");
    }

    #[test]
    fn the_most_read_number_wins_here_too() {
        let right = ("War Hammer", LINE);
        for (wrong, is_total) in [
            ("Coast, Inc. 148/350", false),
            ("Coast, Inc. 149/150", true),
        ] {
            let wrong = ("War Hammer", wrong);
            assert!(!has_entered(&read(&several(), &[right, wrong], &limits())));
            let decision = read(&several(), &[right, wrong, right], &limits());
            assert!(has_entered(&decision), "{is_total}");
        }
    }

    #[test]
    fn the_neighbour_of_another_set_with_the_same_total_asks() {
        for (total, is_near) in [(Some(350), true), (None, true), (Some(249), false)] {
            let index = with(
                vec![
                    old(13, "ona", "149", "2001-10-01", Some(350)),
                    old(13, "onb", "119", "1999-10-04", total),
                ],
                "2026-01-01",
            );
            let decision = read(&index, &[("War Hammer", LINE)], &limits());
            assert_eq!(has_entered(&decision), !is_near, "{total:?}");
            if is_near {
                assert_eq!(decision.why, Why::NearPrinting);
                assert_eq!(prints(&decision), ["ona 149", "onb 119"]);
            }
        }
    }

    /// A foil "149★" é da mesma edição, e a lista não pode deixá-la de fora.
    #[test]
    fn the_foil_of_the_same_place_comes_before_the_neighbours() {
        let mut prints_of = vec![
            old(13, "ona", "149", "2001-10-01", Some(350)),
            Print {
                number: "149★".to_owned(),
                ..old(13, "ona", "149", "2001-10-01", Some(350))
            },
        ];
        let sets = ["onb", "onc", "ond", "one", "onf", "ong", "onh", "oni"];
        prints_of.extend(sets.map(|set| old(13, set, "119", "1999-10-04", Some(350))));
        // Um número igual noutra edição também; se o total dela é outro, não.
        prints_of.push(old(13, "onj", "149", "1999-10-04", Some(350)));
        prints_of.push(old(13, "onk", "149", "1999-10-04", Some(249)));
        let index = with(prints_of, "2026-01-01");
        let decision = read(&index, &[("War Hammer", LINE)], &limits());
        assert_eq!(decision.why, Why::NearPrinting);
        let first = ["ona 149", "ona 149★", "onj 149", "onb 119"];
        assert_eq!(prints(&decision)[..4], first);
    }

    #[test]
    fn a_promo_of_unknown_total_is_a_neighbour() {
        let promo = Print {
            kind: PrintKind::Promo,
            ..old(13, "f15", "119", "2015-10-04", None)
        };
        let original = old(13, "ona", "149", "2001-10-01", Some(350));
        let index = with(vec![original, promo], "2026-01-01");
        let frames = [("War Hammer", LINE)];
        let decision = read(&index, &frames, &limits());
        assert_eq!(decision.why, Why::NearPrinting);
        assert_eq!(prints(&decision), ["ona 149", "f15 119"]);
        assert!(!decision.is_first_likely, "a vizinha a um sinal é dúvida");
    }

    #[test]
    fn who_repeats_the_footer_asks() {
        let original = || old(13, "ona", "149", "2001-10-01", Some(350));
        let promo = |date| Print {
            kind: PrintKind::Promo,
            ..old(13, "f05", "3", date, None)
        };
        let list = Print {
            kind: PrintKind::Reprint,
            set: "plst".to_owned(),
            number: "ONA-149".to_owned(),
            released_at: "2020-09-26".to_owned(),
            ..original()
        };
        let championship = Print {
            set: "wc02".to_owned(),
            number: "cr149sb".to_owned(),
            ..original()
        };
        let unknown = Print {
            kind: PrintKind::Reprint,
            ..old(13, "ulst", "1", "2020-09-26", None)
        };
        // O que mais há, e se pergunta.
        for (other, asks) in [
            (list, true),
            (unknown, true),
            (promo("2005-01-01"), true),
            // O índice a liga à edição, mas o número pode ser só dela.
            (
                Print {
                    printed_set: "ona".to_owned(),
                    ..promo("2005-01-01")
                },
                true,
            ),
            (promo("2019-01-01"), false),
            (championship, true),
            (old(13, "onb", "149", "2003-01-01", Some(145)), true),
        ] {
            let label = other.set.clone();
            let index = with(vec![original(), other], "2026-01-01");
            let decision = read(&index, &[("War Hammer", LINE)], &limits());
            assert_eq!(has_entered(&decision), !asks, "{label}");
            if asks {
                assert_eq!(decision.why, Why::TwinPrintings, "{label}");
                assert_eq!(prints(&decision)[0], "ona 149", "{label}");
                assert!(!decision.is_first_likely, "{label}");
            }
        }
    }

    #[test]
    fn only_the_finish_is_left() {
        let foil = Print {
            number: "283★".to_owned(),
            finishes: vec![CardFinish::Foil],
            ..old(13, "9xd", "283", "2005-07-29", Some(350))
        };
        // Em português a foil consta na comum.
        let common = Print {
            finishes: vec![CardFinish::Nonfoil, CardFinish::Foil],
            ..in_portuguese(old(13, "9xd", "283", "2005-07-29", Some(350)))
        };
        let mut index = with(vec![foil, common], "2026-01-01");
        index.names = NameBook::new([
            ("War Hammer", CardNo(13), "en"),
            ("Martelo de Guerra", CardNo(13), "pt"),
        ]);
        let frames = [("War Hammer", "Coast, Inc. 283/350")];
        let decision = read(&index, &frames, &limits());
        let Outcome::AskFinish { prints: both } = &decision.outcome else {
            panic!("{decision:?}");
        };
        assert_eq!([&*both[0].number, &*both[1].number], ["283", "283★"]);
        assert!(decision.is_final && decision.why == Why::TwinFinishes);
        let mut once = CardReading::default();
        once.push(&frame(0, frames[0].0, frames[0].1), &index);
        let decision = once.decide(at(1_500), &index, &limits(), &[]).unwrap();
        assert_eq!(decision.why, Why::NeedsAnotherFrame);
        assert!(!decision.is_final && matches!(decision.outcome, Outcome::AskPrint { .. }));
        let translated = [("Martelo de Guerra", "Coast, Inc. 283/350")];
        let decision = read(&index, &translated, &limits());
        assert!(has_entered(&decision));
        assert_eq!(prints(&decision), ["9xd 283"]);
        for (finish, expected) in [
            (CardFinish::Nonfoil, Some("9xd 283")),
            (CardFinish::Foil, Some("9xd 283★")),
            (CardFinish::Etched, None),
        ] {
            let limits = Limits {
                finish: Some(finish),
                ..limits()
            };
            let decision = read(&index, &frames, &limits);
            let entered = has_entered(&decision).then(|| prints(&decision).concat());
            assert_eq!(entered.as_deref(), expected, "{finish:?}");
        }
    }

    #[test]
    fn a_card_of_one_printing_enters_by_name() {
        let index = |updated_at| {
            let print = old(13, "ona", "149", "2001-10-01", Some(350));
            with(vec![print], updated_at)
        };
        for footer in ["", "Coast, Inc.", "Coast, Inc. 1491350"] {
            let decision = read(&index(FRESH), &[("War Hammer", footer)], &limits());
            assert_eq!(prints(&decision), ["ona 149"], "{footer}");
            assert_eq!(decision.why, Why::OnlyPrinting, "{footer}");
            assert!(has_entered(&decision) && !decision.is_final, "{footer}");
        }
        for footer in [
            "U 0071\nSOA • EN",
            "XYZ • EN",
            "XYZ EN",
            "XYZEN",
            "294\nXYZ • EN",
            "148/350",
            "149/156",
            "U 0071",
            "P 0001 Promo\nPRM ★ EN",
            "001/025 T",
        ] {
            let decision = read(&index(FRESH), &[("War Hammer", footer)], &limits());
            assert!(!has_entered(&decision), "{footer}: {decision:?}");
        }
        // O rodapé dela, num quadro só, não a faz perguntar.
        let frames = [("War Hammer", ""), ("War Hammer", "149/350")];
        let decision = read(&index(FRESH), &frames, &limits());
        assert_eq!(decision.why, Why::OnlyPrinting);
        assert!(has_entered(&decision) && !decision.is_final);
        // Só com o nome exato.
        assert!(!has_entered(&read(
            &index(FRESH),
            &[("War Hamer", "")],
            &limits()
        )));
        // Trinta dias de índice. Data que não se entende não vale.
        for (updated_at, enters) in [
            ("2026-12-13", true),
            ("2026-12-12", false),
            ("2026-12-28", true),
            ("2027-02-01", false),
            ("", false),
        ] {
            let decision = read(&index(updated_at), &[("War Hammer", "")], &limits());
            assert_eq!(has_entered(&decision), enters, "{updated_at}");
        }
    }

    #[test]
    fn a_later_footer_undoes_the_only_printing() {
        let print = old(13, "ona", "149", "2001-10-01", Some(350));
        let index = with(vec![print], FRESH);
        let frames = [("War Hammer", ""), ("War Hammer", "U 0071\nXYZ • EN")];
        assert!(!has_entered(&read(&index, &frames, &limits())));
    }

    #[test]
    fn what_counts_as_another_printing() {
        let one = || old(13, "ona", "149", "2001-10-01", Some(350));
        let promo = Print {
            kind: PrintKind::Promo,
            ..old(13, "f05", "3", "2005-01-01", None)
        };
        let index = with(vec![one(), promo], FRESH);
        let frames = [("War Hammer", "")];
        assert!(!has_entered(&read(&index, &frames, &limits())));
        // Com o rodapé dela, a promo ainda pode trazer o mesmo.
        let own = [("War Hammer", "149/350")];
        let decision = read(&index, &own, &limits());
        assert_eq!(decision.why, Why::TwinPrintings);
        for token in [
            Print {
                has_token: true,
                ..one()
            },
            Print {
                has_named_token: true,
                ..one()
            },
        ] {
            assert!(!has_entered(&read(
                &with(vec![token], FRESH),
                &frames,
                &limits()
            )));
        }
        let locked = Limits {
            set: Some("neo".to_owned()),
            ..limits()
        };
        assert!(!has_entered(&read(
            &with(vec![one()], FRESH),
            &frames,
            &locked
        )));
    }

    #[test]
    fn three_digits_alone_enter() {
        let index = || {
            let total = |number, total| old(13, "neo", number, "2022-02-18", total);
            with(
                vec![total("294", None), total("302", Some(302))],
                "2026-01-01",
            )
        };
        let decision = read(&index(), &[("War Hammer", "NEO·EN\n294")], &limits());
        assert!(has_entered(&decision), "{decision:?}");
        assert_eq!(prints(&decision), ["neo 294"]);
        // O 302 pode ser o que sobrou de "294/302".
        let decision = read(&index(), &[("War Hammer", "NEO·EN\n302")], &limits());
        assert!(!has_entered(&decision));
        let decision = read(&index(), &[("War Hammer", "302/302 R\nNEO·EN")], &limits());
        assert!(has_entered(&decision));
    }

    /// Uma impressão de cada edição, com o índice do dia.
    fn both(one: Print, other: Print) -> Fake {
        with(vec![one, other], FRESH)
    }

    /// A pilha tem as duas: o rodapé de uma, ainda que sem o nome, não se perde na votação.
    #[test]
    fn a_footer_of_another_printing_is_never_outvoted() {
        let index = both(
            old(13, "ona", "149", "2001-10-01", Some(350)),
            old(13, "onb", "27", "2013-05-03", Some(156)),
        );
        let other = ("Zzyzx qqq", "Coast, Inc. 27/156");
        let own = ("War Hammer", LINE);
        for frames in [[other, own, own], [own, other, own], [own, own, other]] {
            let decision = read(&index, &frames, &limits());
            assert_eq!(decision.why, Why::FramesDisagree, "{decision:?}");
            assert_eq!(prints(&decision), ["ona 149", "onb 27"]);
            assert!(decision.is_final);
        }
        // O total desfaz a dúvida: 27/350 não é de nenhuma, e a maioria decide.
        let noise = ("War Hammer", "Coast, Inc. 27/350");
        assert!(has_entered(&read(&index, &[noise, own, own], &limits())));
        let same = ("War Hammer", "Coast, Inc. 149/350 27/156");
        let mut reading = CardReading::default();
        reading.push(&frame(0, same.0, same.1), &index);
        let decision = reading.decide(at(1_500), &index, &limits(), &[]).unwrap();
        assert_eq!(decision.why, Why::FootersDisagree);
    }

    /// Com o código, também: o número e o total sem ele, ou o código sem o número.
    #[test]
    fn a_piece_of_another_printing_is_never_outvoted_either() {
        let index = both(
            old(13, "neo", "271", "2019-10-04", Some(269)),
            old(13, "ona", "149", "2001-10-01", Some(350)),
        );
        let own = ("War Hammer", "271/269 R\nNEO • EN");
        assert!(has_entered(&read(&index, &[own], &limits())));
        for piece in ["Coast, Inc. 149/350", "149", "149\nCoast, Inc.", "ONA • EN"] {
            for frames in [[("", piece), own, own], [own, own, ("", piece)]] {
                let decision = read(&index, &frames, &limits());
                assert_eq!(decision.why, Why::FramesDisagree, "{piece}: {decision:?}");
                assert_eq!(prints(&decision), ["neo 271", "ona 149"], "{piece}");
            }
        }
        // O que não é de nenhuma impressão da carta não desfaz a certa.
        for piece in ["148", "Coast, Inc. 149/249"] {
            let decision = read(&index, &[("", piece), own, own], &limits());
            assert!(has_entered(&decision), "{piece}: {decision:?}");
        }
    }

    /// "220/27" é o 220/277 sem o fim, e não a promo de total desconhecido.
    #[test]
    fn a_cut_total_is_not_of_another_printing() {
        let promo = |total| Print {
            kind: PrintKind::Promo,
            ..old(13, "onb", "220", "2021-09-24", total)
        };
        let own = ("War Hammer", "220/277 U\nNEO • EN");
        for (total, enters) in [(None, true), (Some(27), false)] {
            let index = both(old(13, "neo", "220", "2021-09-24", Some(277)), promo(total));
            let decision = read(&index, &[("", "220/27"), own, own, own], &limits());
            assert_eq!(has_entered(&decision), enters, "{total:?}: {decision:?}");
        }
    }

    #[test]
    fn three_digits_alone_deny_another_number() {
        let index = both(
            old(13, "neo", "197", "2019-10-04", None),
            old(13, "neo", "271", "2019-10-04", None),
        );
        let own = ("War Hammer", "271\nNEO • EN");
        assert!(has_entered(&read(&index, &[own], &limits())));
        for frames in [
            [("War Hammer", "197"), own, own],
            [own, own, ("", "Fulana\n197")],
        ] {
            let decision = read(&index, &frames, &limits());
            assert_eq!(decision.why, Why::FramesDisagree, "{decision:?}");
            assert_eq!(prints(&decision), ["neo 271", "neo 197"]);
        }
    }

    /// O que se responde depois de cada quadro, na ordem em que vieram.
    fn steps(index: &Fake, frames: &[(&str, &str)]) -> Vec<Decision> {
        let mut reading = CardReading::default();
        let mut all = Vec::new();
        for (seq, (name, footer)) in (0..).zip(frames) {
            let frame = frame(seq, name, footer);
            reading.push(&frame, index);
            all.push(
                reading
                    .decide(at(frame.at_ms), index, &limits(), &[])
                    .unwrap(),
            );
        }
        all
    }

    /// Cada quadro faz perguntar, e a pergunta traz as duas.
    fn always_asks(index: &Fake, frames: &[(&str, &str)], expected: [&str; 2]) {
        let steps = steps(index, frames);
        for decision in &steps {
            assert!(
                matches!(decision.outcome, Outcome::AskPrint { .. }),
                "{frames:?}: {decision:?}"
            );
            let prints = prints(decision);
            assert!(
                expected
                    .iter()
                    .all(|one| prints.iter().any(|print| print == one))
            );
        }
        let last = steps.last().unwrap();
        assert_eq!(last.why, Why::FramesDisagree, "{frames:?}");
        assert!(last.is_final);
    }

    #[test]
    fn a_number_without_its_total_denies_another() {
        let index = both(
            old(13, "neo", "197", "2019-10-04", Some(269)),
            old(13, "neo", "271", "2019-10-04", Some(269)),
        );
        let own = ("War Hamme", "271/269 M\nNEO • EN");
        assert!(has_entered(&read(&index, &[own], &limits())));
        for lost in ["197/", "197 269 M", "197/2x9 M", "Coast, Inc. 197/"] {
            let frames = [("War Hammer", lost), own, own];
            always_asks(&index, &frames, ["neo 271", "neo 197"]);
        }
        // Só desmente: sozinho, não entra.
        for lost in ["197/\nNEO • EN", "197 269 M\nNEO • EN"] {
            let decision = read(&index, &[("War Hammer", lost)], &limits());
            assert!(!has_entered(&decision), "{lost}: {decision:?}");
        }
        // Com o total de outra, não é leitura exata de nenhuma.
        let decision = read(&index, &[("", "197 350 M"), own, own], &limits());
        assert!(has_entered(&decision), "{decision:?}");
    }

    #[test]
    fn a_cut_total_denies_another_number() {
        let index = both(
            old(13, "ona", "153", "2007-05-04", Some(180)),
            old(13, "onb", "166", "2013-06-07", Some(229)),
        );
        let own = ("War Hammer", "153/180");
        for cut in ["166/22", "166/29", "166 22"] {
            let frames = [("War Hammer", cut), own, own];
            always_asks(&index, &frames, ["ona 153", "onb 166"]);
        }
        let decision = read(&index, &[("War Hammer", "166/22")], &limits());
        assert!(!has_entered(&decision), "só desmente: {decision:?}");
        let noise = read(&index, &[("War Hammer", "166/31"), own, own], &limits());
        assert!(has_entered(&noise), "{noise:?}");
    }

    /// Quatro algarismos sozinhos, o número com cara de ano e o total só com os zeros.
    #[test]
    fn what_is_left_of_a_number_denies_another() {
        for (number, total, left) in [
            ("2227", None, "2227"),
            ("20240218", None, "20240218"),
            ("2005", None, "2005"),
            ("2005", None, "2005/"),
            ("5", Some(8), "005/00"),
        ] {
            let index = both(
                old(13, "ona", "153", "2007-05-04", Some(180)),
                old(13, "sld", number, "2024-06-07", total),
            );
            let own = ("War Hammer", "153/180");
            let left = ("War Hammer", left);
            let other = format!("sld {number}");
            always_asks(&index, &[left, own, own], ["ona 153", &other]);
            let decision = read(&index, &[left], &limits());
            assert!(!has_entered(&decision), "só desmente: {decision:?}");
            // De número que não é da carta, não.
            let noise = [("War Hammer", "2228"), ("War Hammer", "2006/"), own, own];
            assert!(has_entered(&read(&index, &noise, &limits())));
        }
    }

    /// O ano sozinho na linha não é o número de outra. Quatro algarismos quaisquer podem ser.
    #[test]
    fn the_year_does_not_undo_the_only_printing() {
        let index = with(vec![old(13, "ona", "149", "2001-10-01", Some(350))], FRESH);
        for (footer, enters) in [("2001", true), ("2001/", true), ("2227", false)] {
            let decision = read(&index, &[("War Hammer", footer)], &limits());
            assert_eq!(has_entered(&decision), enters, "{footer}: {decision:?}");
        }
    }

    /// "045" pode ser o que sobrou de "012/045".
    #[test]
    fn a_total_with_a_zero_is_no_number() {
        let print = old(13, "neo", "45", "2015-10-02", Some(45));
        let index = with(vec![print], "2026-01-01");
        let decision = read(&index, &[("War Hammer", "045\nNEO • EN")], &limits());
        assert!(!has_entered(&decision), "{decision:?}");
        for (footer, enters) in [("045/045 M\nNEO • EN", true), ("045 M\nNEO • EN", false)] {
            let decision = read(&index, &[("War Hammer", footer)], &limits());
            assert_eq!(has_entered(&decision), enters, "{footer}: {decision:?}");
        }
    }

    #[test]
    fn what_undoes_the_only_printing() {
        let index = |total| with(vec![old(13, "neo", "76", "2016-06-10", total)], FRESH);
        let enters =
            |total, frames: &[(&str, &str)]| has_entered(&read(&index(total), frames, &limits()));
        let own = ("War Hammer", "NEO EN");
        assert!(enters(None, &[own]));
        assert!(enters(Some(350), &[("War Hammer", "76/350")]));
        assert!(
            !enters(None, &[("War Hammer", "76/350")]),
            "o índice não sabe o total"
        );
        for strange in ["XYZ EN", "XYZEN"] {
            for frames in [[("War Hammer", strange), own], [own, ("", strange)]] {
                assert!(!enters(None, &frames), "{strange}");
            }
        }
        // O artista que acaba como um idioma, no recorte do código certo.
        assert!(enters(None, &[("War Hammer", "NEO EN\nWARREN")]));
        for (number, is_its) in [("294", false), ("076", true), ("350", true)] {
            let frames = [own, ("War Hammer", number)];
            assert_eq!(enters(Some(350), &frames), is_its, "{number}");
        }
    }

    /// "Wildwood Elemental" sem o começo é "Wood Elemental", carta de verdade.
    #[test]
    fn a_name_that_ends_another_asks() {
        for (other, enters) in [
            ("Big War Hammer", false),
            ("War Hammers", false),
            ("Hammer", true),
        ] {
            let mut index = with(vec![old(13, "ona", "149", "2001-10-01", Some(350))], FRESH);
            index.names =
                NameBook::new([("War Hammer", CardNo(13), "en"), (other, CardNo(11), "en")]);
            let decision = read(&index, &[("War Hammer", "")], &limits());
            assert_eq!(has_entered(&decision), enters, "{other}");
            // Nem o número com o total basta: falta o código.
            let decision = read(&index, &[("War Hammer", LINE)], &limits());
            assert_eq!(has_entered(&decision), enters, "{other}");
        }
    }
}

/// O nome cortado pelo reflexo é o de outra carta, e a leitura não mostra o corte.
mod parts {
    use super::*;

    const EMBER: u32 = 20;
    const WARDEN: u32 = 21;
    const ROAD: u32 = 22;
    const WATCH: u32 = 23;
    const EMBERWING: u32 = 24;

    /// "Ember" é pedaço de quatro nomes, um deles só pelas primeiras letras.
    fn cut() -> Fake {
        let names = [
            ("Ember", EMBER, "en"),
            ("Brasa", EMBER, "pt"),
            ("Ember Warden", WARDEN, "en"),
            ("Guarda da Brasa", WARDEN, "pt"),
            ("Old Ember Road", ROAD, "en"),
            ("Emberwing", EMBERWING, "en"),
            ("Night-Watch", WATCH, "en"),
            ("Wing", 25, "en"),
        ];
        let old = |card, number: &str| Print {
            released_at: "2003-01-01".to_owned(),
            printed_total: Some(350),
            ..print(card, "8ed", number, 2003)
        };
        Fake {
            names: NameBook::new(names.map(|(name, card, lang)| (name, CardNo(card), lang))),
            prints: vec![
                in_portuguese(old(EMBER, "149")),
                in_portuguese(print(WARDEN, "soa", "71", 2026)),
                print(WARDEN, "neo", "12", 2022),
                print(ROAD, "soa", "80", 2026),
                print(EMBERWING, "soa", "90", 2026),
                print(25, "neo", "91", 2022),
                print(WATCH, "soa", "95", 2026),
            ],
            updated_at: "2026-12-20T10:00:00+00:00",
        }
    }

    fn ways() -> [Limits; 3] {
        let by_name = Limits {
            mode: ScanMode::Name,
            ..limits()
        };
        // Só a carta lida saiu na edição travada.
        let locked = Limits {
            set: Some("8ed".to_owned()),
            ..limits()
        };
        [by_name, limits(), locked]
    }

    fn read(index: &Fake, frames: &[(&str, &str)], limits: &Limits) -> Decision {
        let reading = reading_of(index, frames);
        reading.decide(at(1_500), index, limits, &[]).unwrap()
    }

    fn options(decision: &Decision) -> Vec<u32> {
        match &decision.outcome {
            Outcome::AskCard { cards, .. } => cards.iter().map(|card| card.card.0).collect(),
            Outcome::AskPrint { prints, .. } => prints.iter().map(|print| print.card.0).collect(),
            _ => Vec::new(),
        }
    }

    #[test]
    fn a_piece_of_another_name_asks() {
        let index = cut();
        // O começo, o fim em português, o parecido, e o mesmo reflexo em cinco quadros.
        for name in ["Ember", "Brasa", "Embar", "EMBER"] {
            for frames in [&[(name, "")][..], &[(name, ""); 5]] {
                for limits in ways() {
                    let decision = read(&index, frames, &limits);
                    assert!(!has_entered(&decision), "{name}: {decision:?}");
                    let expected = match name {
                        "Brasa" => vec![EMBER, WARDEN],
                        _ => vec![EMBER, EMBERWING, WARDEN, ROAD],
                    };
                    assert_eq!(options(&decision), expected, "{name}");
                    let why = match limits.mode {
                        ScanMode::Name => Why::NearNames,
                        ScanMode::Printing => Why::NoFooter,
                    };
                    assert_eq!(decision.why, why, "{name}");
                    assert!(!decision.is_final, "o rodapé ainda pode provar");
                }
            }
        }
        let [by_name, ..] = ways();
        for name in ["Emberwing", "Ember Warden", "Night-Watch"] {
            assert!(
                has_entered(&read(&index, &[(name, "")], &by_name)),
                "{name}"
            );
        }
    }

    /// Sem o custo, ele continua a ser pedaço dos outros.
    #[test]
    fn a_piece_with_the_cost_still_asks() {
        let index = cut();
        for name in ["Ember 1", "Brasa 1"] {
            for limits in ways() {
                let decision = read(&index, &[(name, ""); 5], &limits);
                assert!(!has_entered(&decision), "{name}: {decision:?}");
                assert!(options(&decision).contains(&WARDEN), "{name}");
            }
        }
    }

    #[test]
    fn only_code_and_number_prove_the_short_name() {
        let index = cut();
        for footer in ["149/350 C", "C 149", "8ED • EN", "/350", "2003", "149/350"] {
            for limits in ways() {
                let decision = read(&index, &[("Ember", footer); 3], &limits);
                assert!(!has_entered(&decision), "{footer}: {decision:?}");
                assert!(options(&decision).contains(&WARDEN), "{footer}");
            }
        }
        for limits in ways() {
            let decision = read(&index, &[("Ember", "C 149/350\n8ED • EN")], &limits);
            assert!(has_entered(&decision), "{decision:?}");
        }
    }

    /// O reflexo não respeita o espaço nem o apóstrofo.
    #[test]
    fn a_cut_inside_a_word_asks() {
        let names = [
            ("War Hammer", 40, "en"),
            ("War Hammerfall", 41, "en"),
            ("Lantern Keeper", 42, "en"),
            ("Lantern Keeper’s Dawn", 43, "en"),
            ("Dawn-Bell", 44, "en"),
            ("Bell", 45, "en"),
            ("S Dawn", 46, "en"),
            ("Hammerfall", 47, "en"),
            ("Fall", 48, "en"),
            ("Nerfall", 49, "en"),
        ];
        let index = Fake {
            names: NameBook::new(names.map(|(name, card, lang)| (name, CardNo(card), lang))),
            prints: (40..50)
                .map(|card| print(card, "soa", &card.to_string(), 2026))
                .collect(),
            updated_at: "2026-12-20T10:00:00+00:00",
        };
        // O lido a uma letra da curta também pode ser o começo da maior.
        for (name, short, whole) in [
            ("War Hammer", 40, 41),
            ("War Hammerf", 40, 41),
            ("War Hamner", 40, 41),
            ("Lantern Keeper", 42, 43),
            ("Lantern Keepers", 42, 43),
            ("Bell", 45, 44),
            ("’s Dawn", 46, 43),
            ("Hammerfall", 47, 41),
            ("Fall", 48, 41),
            // A uma letra da curta, e é o fim da maior.
            ("Merfall", 49, 41),
        ] {
            for limits in ways().into_iter().take(2) {
                let decision = read(&index, &[(name, "")], &limits);
                assert!(!has_entered(&decision), "{name}: {decision:?}");
                let options = options(&decision);
                assert!(
                    options.contains(&short) && options.contains(&whole),
                    "{name}: {options:?}"
                );
            }
        }
    }

    /// O que sobra sem as pontas, e sem o meio.
    #[test]
    fn a_piece_of_the_middle_asks() {
        for (short, whole) in [
            ("Ember", "Old Emberwing"),
            ("War Hammer", "War Great Hammer"),
            ("War Hammer", "Warm Hammer"),
        ] {
            let print = |card, number: &str| Print {
                released_at: "2001-10-01".to_owned(),
                printed_total: Some(350),
                ..print(card, "ona", number, 2001)
            };
            let mut index = Fake {
                names: NameBook::new([(short, CardNo(1), "en"), (whole, CardNo(2), "en")]),
                prints: vec![print(1, "149"), print(2, "27")],
                updated_at: "2026-12-20T10:00:00+00:00",
            };
            for limits in ways().into_iter().take(2) {
                for footer in ["", "149/350"] {
                    let decision = read(&index, &[(short, footer)], &limits);
                    assert!(!has_entered(&decision), "{whole}: {decision:?}");
                    assert!(options(&decision).contains(&2), "{whole}");
                }
            }
            index.names = NameBook::new([(short, CardNo(1), "en")]);
            assert!(has_entered(&read(&index, &[(short, "")], &limits())));
        }
    }

    /// O corte com uma letra errada pode dar o nome exato de outra carta. A de uma impressão só
    /// entraria sem nada do rodapé.
    #[test]
    fn a_piece_with_a_wrong_letter_is_not_the_only_printing() {
        for (whole, enters) in [
            ("Tempest Harvester", false),
            ("Tempest Hrat", true),
            ("Tempest Hxrtstone", false),
            ("Tempest Harrtstone", false),
            ("Tempest Hatstone", false),
            ("Old Tempast Hart", false),
            ("The Tempast Harts", false),
            ("Tempast Great Hart", false),
            ("Tempest Great Hbrt", false),
            ("Tempast Hbrtstone", true),
            ("Heart of Tempests", true),
        ] {
            let print = |card, number: &str| Print {
                released_at: "2001-10-01".to_owned(),
                printed_total: Some(350),
                ..print(card, "ona", number, 2001)
            };
            let index = Fake {
                names: NameBook::new([("Tempest Hart", CardNo(1), "en"), (whole, CardNo(2), "en")]),
                prints: vec![print(1, "149"), print(2, "27")],
                updated_at: "2026-12-20T10:00:00+00:00",
            };
            let decision = read(&index, &[("Tempest Hart", "")], &limits());
            assert_eq!(has_entered(&decision), enters, "{whole}: {decision:?}");
            let decision = read(&index, &[("Tempest Hart", "149/350")], &limits());
            assert!(has_entered(&decision), "{whole}: {decision:?}");
        }
    }

    /// Em português também, seja qual for o idioma do nome maior.
    #[test]
    fn a_translated_piece_with_a_wrong_letter_asks() {
        for (whole, enters) in [
            ("Barreira de Água", false),
            ("Barreira de Artilharia", false),
            ("Old Barreira de Ur", false),
            ("Muralha de Água", true),
        ] {
            let mut own = in_portuguese(print(1, "ona", "149", 2001));
            own.released_at = "2001-10-01".to_owned();
            let index = Fake {
                names: NameBook::new([
                    ("Wall of Air", CardNo(1), "en"),
                    ("Barreira de Ar", CardNo(1), "pt"),
                    (whole, CardNo(2), "pt"),
                ]),
                prints: vec![own, print(2, "ona", "27", 2001)],
                updated_at: "2026-12-20T10:00:00+00:00",
            };
            let decision = read(&index, &[("Barreira de Ar", "")], &limits());
            assert_eq!(has_entered(&decision), enters, "{whole}: {decision:?}");
        }
    }

    /// Um algarismo errado leva o da carta de nome maior ao da lida, e se repete em todos.
    #[test]
    fn a_footer_one_sign_from_the_whole_name_proves_nothing() {
        for (set, number, enters) in [
            ("soa", "11", false),
            ("soo", "71", false),
            ("soa", "22", true),
        ] {
            let mut index = cut();
            index.prints.push(print(EMBER, set, number, 2026));
            let footer = format!("U 00{number}\n{} • EN", set.to_uppercase());
            for limits in ways().into_iter().take(2) {
                let decision = read(&index, &[("Ember", &*footer); 4], &limits);
                assert_eq!(has_entered(&decision), enters, "{footer}: {decision:?}");
            }
        }
    }

    /// O rodapé que não é de carta nenhuma, em dois quadros, tira a prova do nome curto.
    #[test]
    fn a_repeated_unknown_footer_leaves_the_piece_unproven() {
        let mut index = cut();
        index.prints.push(print(EMBER, "soa", "22", 2026));
        let right = ("Ember", "U 0022\nSOA • EN");
        let wrong = ("Ember", "U 0022\nXYZ • EN");
        for limits in ways().into_iter().take(2) {
            for (frames, enters) in [
                (&[wrong, right, right][..], true),
                (&[wrong, wrong, right, right], false),
            ] {
                let decision = read(&index, frames, &limits);
                assert_eq!(has_entered(&decision), enters, "{decision:?}");
            }
        }
    }

    /// "Brasa" só é o nome da impressão que saiu em português.
    #[test]
    fn the_name_is_in_a_language_of_the_print() {
        let mut index = cut();
        index.prints.push(print(EMBER, "soa", "22", 2026));
        for (name, enters) in [("Brasa", false), ("Ember", true)] {
            for limits in ways().into_iter().take(2) {
                let decision = read(&index, &[(name, "U 0022\nSOA • EN")], &limits);
                assert_eq!(has_entered(&decision), enters, "{name}: {decision:?}");
            }
        }
    }

    /// O "&" pode ser o que se leu de uma palavra.
    #[test]
    fn a_sign_the_name_lacks_is_not_ignored() {
        let names = [
            ("War Hammer", 1, "en"),
            ("Fire // Ice", 2, "en"),
            ("Salt & Bone", 3, "en"),
        ];
        let index = Fake {
            names: NameBook::new(names.map(|(name, card, lang)| (name, CardNo(card), lang))),
            prints: (1..4)
                .map(|card| print(card, "soa", &(card * 11).to_string(), 2026))
                .collect(),
            updated_at: "2026-01-01",
        };
        let [by_name, by_print, ..] = ways();
        for (name, card, enters) in [
            ("War Hammer", 1, true),
            ("War & Hammer", 1, false),
            ("War // Hammer", 1, false),
            ("Fire // Ice", 2, true),
            ("Fire & Ice", 2, false),
            ("Salt & Bone", 3, true),
            ("Salt Bone", 3, true),
        ] {
            let decision = read(&index, &[(name, "")], &by_name);
            assert_eq!(has_entered(&decision), enters, "{name}: {decision:?}");
            let footer = format!("U 00{}\nSOA • EN", card * 11);
            assert!(
                has_entered(&read(&index, &[(name, &footer)], &by_print)),
                "{name}"
            );
        }
    }

    #[test]
    fn the_whole_names_of_a_near_name_beside_an_exact_one() {
        let index = cut();
        let mut lines = frame(0, "Wing", "");
        lines.name.extend(frame(0, "Embar", "").name);
        let mut reading = CardReading::default();
        reading.push(&lines, &index);
        for limits in ways().into_iter().take(2) {
            let options = options(&reading.decide(at(1_500), &index, &limits, &[]).unwrap());
            for card in [25, WARDEN, EMBERWING] {
                assert!(options.contains(&card), "{card}: {options:?}");
            }
        }
    }

    /// O reflexo que erra o número erra igual em todos os quadros: o rodapé certo vale lido uma vez.
    #[test]
    fn the_footer_of_the_whole_name_is_not_outvoted() {
        let mut index = cut();
        index.prints.push(print(EMBER, "soa", "22", 2026));
        let right = ("Ember", "U 0071\nSOA • EN");
        let wrong = ("Ember", "U 0022\nSOA • EN");
        for limits in ways().into_iter().take(2) {
            assert!(has_entered(&read(&index, &[wrong; 3], &limits)));
            for frames in [
                &[right, wrong, wrong][..],
                &[wrong, wrong, wrong, wrong, right],
            ] {
                let decision = read(&index, frames, &limits);
                assert!(!has_entered(&decision), "{decision:?}");
                assert_eq!(options(&decision)[..2], [WARDEN, EMBER]);
            }
        }
    }

    #[test]
    fn the_name_and_its_footer_come_in_one_frame() {
        let index = cut();
        let footer = "C 149/350\n8ED • EN";
        for limits in ways() {
            let decision = read(&index, &[("", footer), ("Ember", "")], &limits);
            assert!(!has_entered(&decision), "{decision:?}");
            let both = ("Ember", footer);
            let decision = read(&index, &[("", footer), both], &limits);
            assert!(!has_entered(&decision), "{decision:?}");
            let decision = read(&index, &[("", footer), both, both], &limits);
            assert!(has_entered(&decision), "{decision:?}");
        }
    }

    #[test]
    fn the_total_of_the_set_proves_nothing() {
        let mut index = cut();
        index.prints.push(Print {
            printed_total: Some(302),
            ..print(EMBER, "neo", "302", 2022)
        });
        for limits in ways().into_iter().take(2) {
            let decision = read(&index, &[("Ember", "302\nNEO • EN"); 3], &limits);
            assert!(!has_entered(&decision), "{decision:?}");
            // A raridade sobrevive ao mesmo corte.
            let decision = read(&index, &[("Ember", "302 R\nNEO • EN"); 3], &limits);
            assert!(!has_entered(&decision), "{decision:?}");
            let decision = read(&index, &[("Ember", "302/302 R\nNEO • EN")], &limits);
            assert!(has_entered(&decision), "{decision:?}");
        }
    }

    #[test]
    fn the_whole_names_of_every_name_read() {
        let index = cut();
        for limits in ways().into_iter().take(2) {
            let two = |one: &str, other: &str| {
                let mut lines = frame(0, one, "");
                lines.name.extend(frame(0, other, "").name);
                let mut reading = CardReading::default();
                reading.push(&lines, &index);
                options(&reading.decide(at(1_500), &index, &limits, &[]).unwrap())
            };
            for card in [EMBER, 25, WARDEN, ROAD] {
                assert!(two("Ember", "Wing").contains(&card), "{card}");
            }
            for card in [EMBER, WARDEN, ROAD] {
                assert!(two("Ember", "Old Ember Road").contains(&card), "{card}");
            }
        }
    }

    /// Sete rodapés de outras cartas não tiram do alto o da carta de nome maior.
    #[test]
    fn the_first_option_is_chosen_before_the_list_is_cut() {
        let mut index = cut();
        let numbers: Vec<_> = (1..=7).map(|card| format!("{}", 200 + card)).collect();
        for (card, number) in (1..).zip(&numbers) {
            index.prints.push(print(card, "soa", number, 2026));
        }
        let mut footers: Vec<_> = numbers
            .iter()
            .map(|number| format!("U 0{number}\nSOA • EN"))
            .collect();
        footers.push("U 0071\nSOA • EN".to_owned());
        let frames: Vec<_> = footers.iter().map(|footer| ("Ember", &**footer)).collect();
        for limits in ways().into_iter().take(2) {
            let options = options(&read(&index, &frames, &limits));
            assert_eq!(options[0], WARDEN, "{options:?}");
            assert!(options.contains(&EMBER), "{options:?}");
        }
    }

    /// A leitura que juntou lixo demais já não sabe que pedaços leu: pergunta, com rodapé e tudo.
    #[test]
    fn too_many_texts_only_ask() {
        let names = [("Lantern Keeper", CardNo(42), "en")];
        let index = Fake {
            names: NameBook::new(names),
            prints: vec![print(42, "soa", "7", 2026)],
            updated_at: "2026-12-20T10:00:00+00:00",
        };
        let letters = || 'a'..='z';
        let trash = letters().flat_map(|one| letters().map(move |two| format!("{one}{two}")));
        let trash: Vec<_> = trash.map(|end| format!("Lantern Keeper{end}")).collect();
        let good = ("Lantern Keeper", "U 0007\nSOA • EN");
        for limits in ways().into_iter().take(2) {
            for (count, enters) in [(100, true), (300, false)] {
                let trash = trash[..count].iter().map(|name| (&**name, ""));
                let frames: Vec<_> = [good, good].into_iter().chain(trash).collect();
                let decision = read(&index, &frames, &limits);
                assert_eq!(has_entered(&decision), enters, "{count}: {decision:?}");
            }
        }
    }

    /// Poucos rodapés são de mais de uma carta. O nome as separa, se nenhuma é a de nome maior.
    #[test]
    fn a_footer_shared_with_a_whole_name_proves_nothing() {
        for (other, enters) in [(25, true), (WARDEN, false)] {
            let mut index = cut();
            index.prints.push(print(EMBER, "soa", "33", 2026));
            index.prints.push(print(other, "soa", "33", 2026));
            for limits in ways().into_iter().take(2) {
                let decision = read(&index, &[("Ember", "U 0033\nSOA • EN")], &limits);
                assert_eq!(has_entered(&decision), enters, "{other}: {decision:?}");
            }
        }
    }

    #[test]
    fn the_footer_of_the_whole_name_is_the_first_option() {
        let index = cut();
        for limits in ways() {
            let decision = read(&index, &[("Ember", "U 0080\nSOA • EN")], &limits);
            assert_eq!(decision.why, Why::FooterOfAnotherCard);
            assert_eq!(options(&decision)[..2], [ROAD, EMBER]);
        }
    }

    /// Continua perguntando, com a inteira na frente.
    #[test]
    fn the_whole_name_read_once_comes_first() {
        let index = cut();
        for limits in ways() {
            let frames = [("Ember", ""), ("Ember", ""), ("Old Ember Road", "")];
            let decision = read(&index, &frames, &limits);
            assert!(!has_entered(&decision), "{decision:?}");
            assert_eq!(options(&decision)[..2], [ROAD, EMBER]);
        }
    }
}

/// Os casos da revisão de 28/12/2026.
mod fifth_review {
    use super::*;

    /// O índice de sempre, com mais estas.
    pub(super) fn with(more: impl IntoIterator<Item = Print>) -> Fake {
        let mut index = index();
        index.prints.extend(more);
        index
    }

    /// Uma decisão por quadro.
    pub(super) fn steps(index: &Fake, frames: &[FrameText]) -> Vec<Decision> {
        let mut all = Vec::new();
        let mut reading = CardReading::default();
        for frame in frames {
            reading.push(frame, index);
            all.push(reading.decide(at(1_500), index, &limits(), &[]).unwrap());
        }
        all
    }

    pub(super) fn frames(texts: &[(&str, &str)]) -> Vec<FrameText> {
        let all = (0..).zip(texts);
        all.map(|(seq, (name, footer))| frame(seq, name, footer))
            .collect()
    }

    pub(super) fn never_enters(index: &Fake, frames: &[FrameText]) -> Decision {
        let mut steps = steps(index, frames);
        for decision in &steps {
            assert!(!has_entered(decision), "{decision:?}");
        }
        steps.pop().unwrap()
    }

    pub(super) fn enters(index: &Fake, frames: &[FrameText]) -> bool {
        has_entered(steps(index, frames).last().unwrap())
    }

    /// 2: o que se repetiu é o número com o total, e a vizinha tem o mesmo total.
    #[test]
    fn a_code_read_once_does_not_part_the_neighbour() {
        let name = "Quiet Harbor";
        let (coded, bare) = ((name, "123/302 R\nNEO • EN"), (name, "123/302 R"));
        let other = |number: &str, total| Print {
            printed_total: Some(total),
            ..print(2, "c19", number, 2019)
        };
        for number in ["128", "123"] {
            let index = with([other(number, 302)]);
            let decision = never_enters(&index, &frames(&[coded, bare]));
            assert_eq!(decision.why, Why::NearPrinting);
            assert!(prints(&decision).contains(&format!("c19 {number}")));
            assert!(enters(&index, &frames(&[coded, bare, coded])));
        }
        assert!(enters(&with([other("128", 277)]), &frames(&[coded, bare])));
    }

    /// 4: o código que o índice não tem, sem o ponto.
    #[test]
    fn an_unknown_code_without_the_dot_asks() {
        let name = "Quiet Harbor";
        let own = (name, "R 0072\nSOA • EN");
        for strange in ["U 0099\nXYZ EN", "U 0099\nXYZEN", "099\nXYZ EN"] {
            let strange = (name, strange);
            let decision = never_enters(&index(), &frames(&[strange, strange, own, own]));
            assert_eq!(decision.why, Why::FooterNotInIndex, "{strange:?}");
            assert!(decision.is_final);
            assert!(enters(&index(), &frames(&[strange, own, own])));
        }
        let apart = [(name, "U 0099\nXYZ EN"), (name, "U 0098\nXYZ EN"), own, own];
        assert!(enters(&index(), &frames(&apart)));
    }

    /// 8: a ficha de mesmo nome tem outro número.
    #[test]
    fn a_token_of_the_same_name_is_not_forgotten() {
        let mut index = index();
        let bad = ("Lantern Keeper", "T 0072\nSOA • EN");
        let own = ("Lantern Keeper", "071\nSOA • EN");
        assert!(enters(&index, &frames(&[bad, own, own])));
        index.prints[0].has_named_token = true;
        let decision = never_enters(&index, &frames(&[bad, own, own]));
        assert_eq!(decision.why, Why::TokenFooter);
        assert!(decision.maybe_token && decision.is_final);
        assert!(enters(&index, &frames(&[own, own])));
    }

    /// 5: o nome exato é o da carta do fundo, e o da frente saiu com um erro.
    #[test]
    fn two_names_in_a_frame_are_not_clean() {
        let own = frame(0, "Lantern Keeper", "U 0071\nSOA • EN");
        let mut two = own.clone();
        two.name.push(line("Quiet Harhor", 0.08));
        let numbered = |frames: &[&FrameText]| -> Vec<FrameText> {
            let all = (0..).zip(frames);
            all.map(|(seq, frame)| FrameText {
                seq,
                ..(*frame).clone()
            })
            .collect()
        };
        let decision = never_enters(&index(), &numbered(&[&two, &two, &own, &own]));
        assert_eq!(decision.why, Why::SeveralCards);
        let shown = prints(&decision);
        assert_eq!(shown[0], "soa 71");
        assert!(shown.iter().any(|print| print == "soa 72"), "{shown:?}");
        never_enters(&index(), &numbered(&[&two, &own]));
        assert!(enters(&index(), &numbered(&[&two, &own, &own])));
    }

    /// 5, na carta de uma impressão só.
    #[test]
    fn two_names_do_not_enter_the_only_printing() {
        let only = |card, number: &str| Print {
            released_at: "2001-10-01".to_owned(),
            printed_total: Some(350),
            ..print(card, "ona", number, 2001)
        };
        let index = Fake {
            names: NameBook::new([
                ("War Hammer", CardNo(13), "en"),
                ("Quiet Harbor", CardNo(2), "en"),
            ]),
            prints: vec![only(13, "149"), only(2, "20")],
            updated_at: "2026-12-20",
        };
        for footer in ["", "149/350"] {
            let own = frame(0, "War Hammer", footer);
            let mut two = own.clone();
            two.name.push(line("Quiet Harhor", 0.08));
            let twice = [two.clone(), FrameText { seq: 1, ..two }];
            let decision = never_enters(&index, &twice);
            assert_eq!(decision.why, Why::SeveralCards, "{footer}");
            assert_eq!(prints(&decision), ["ona 149", "ona 20"], "{footer}");
            assert!(enters(&index, &[own.clone(), FrameText { seq: 1, ..own }]));
        }
    }

    /// 15: a impressão existe nos dois idiomas, mas cada carta está num só.
    #[test]
    fn the_name_and_the_footer_speak_the_same_language() {
        let mixed = ("Porto Calmo", "123/302 R\nNEO • EN");
        let own = ("Porto Calmo", "123/302 R\nNEO • PT");
        let decision = never_enters(&index(), &frames(&[mixed, mixed, own]));
        assert_eq!(decision.why, Why::NeedsAnotherFrame);
        assert!(enters(&index(), &frames(&[mixed, own, own])));
    }

    /// 1: o quadro em dúvida traz o rodapé certo.
    #[test]
    fn a_doubtful_footer_denies_and_never_proves() {
        let name = "Quiet Harbor";
        let own = (name, "R 0072\nSOA • EN");
        let mut doubt = frames(&[own, ("", "R 0123\nNEO • EN"), own]);
        doubt[1].only_denies = true;
        let decision = never_enters(&index(), &doubt);
        assert_eq!(decision.why, Why::FramesDisagree);
        assert_eq!(prints(&decision), ["soa 72", "neo 123"]);

        let mut same = frames(&[own, own, own, own]);
        same[1].only_denies = true;
        same[2].only_denies = true;
        never_enters(&index(), &same[..3]);
        assert!(enters(&index(), &same));
    }

    /// 3: a leitura nova recebe o nome da anterior, que tinha o mesmo rodapé.
    #[test]
    fn a_doubtful_name_denies_and_never_proves() {
        let index = with([print(1, "neo", "50", 2022), print(13, "neo", "50", 2022)]);
        let own = ("War Hammer", "R 0050\nNEO • EN");
        assert!(enters(&index, &frames(&[own, own])));
        for (name, does_enter) in [
            ("Lantern Keeper", false),
            // O parecido não desmente, e o da própria carta também não.
            ("Lantern Keeqer", true),
            ("War Hammer", true),
            ("", true),
        ] {
            let mut all = frames(&[(name, ""), own, own]);
            all[0].only_denies = true;
            assert_eq!(enters(&index, &all), does_enter, "{name}");
        }
        // Só com quadros assim, a espera acaba em pergunta ou em nada.
        let mut reading = CardReading::default();
        let mut doubt = frame(0, "War Hammer", "R 0050\nNEO • EN");
        doubt.only_denies = true;
        for seq in 0..3 {
            reading.push(
                &FrameText {
                    seq,
                    ..doubt.clone()
                },
                &index,
            );
        }
        let late = Moment {
            ms: 1_000 + PATIENCE_MS,
            today: TODAY,
        };
        let decision = reading.decide(late, &index, &limits(), &[]).unwrap();
        assert!(!has_entered(&decision) && decision.is_final, "{decision:?}");
    }
}

/// Os casos da revisão de 29/12/2026.
mod sixth_review {
    use super::fifth_review::{enters, frames, never_enters, with};
    use super::*;

    fn doubt(mut frame: FrameText) -> FrameText {
        frame.only_denies = true;
        frame
    }

    /// As duas Twin Moons têm o mesmo total, e a leitura trocou um algarismo.
    fn moons() -> Fake {
        let mut index = index();
        index.prints.retain(|print| print.card != CardNo(6));
        index.prints.push(Print {
            printed_total: Some(302),
            ..print(6, "c19", "90", 2019)
        });
        index
    }

    /// A1: o código do quadro em dúvida escolhia entre duas cartas de mesmo nome.
    #[test]
    fn a_doubtful_code_does_not_choose_the_card() {
        let own = ("Twin Moons", "091/302 R");
        let mut all = frames(&[("", "091/302 R\nNEO EN"), own, own]);
        never_enters(&moons(), &all[1..]);
        all[0] = doubt(all[0].clone());
        never_enters(&moons(), &all);
    }

    /// A2: o nome do quadro em dúvida escolhia entre duas cartas de nome vizinho.
    #[test]
    fn a_doubtful_name_does_not_choose_the_card() {
        let index = seekers();
        let own = ("Lantern Keeker", "R 0050\nNEO EN");
        let mut all = frames(&[("Lantern Keeper", ""), own, own]);
        never_enters(&index, &all[1..]);
        all[0] = doubt(all[0].clone());
        never_enters(&index, &all);
    }

    /// Lantern Keeper e Lantern Seeker, a duas letras, com o mesmo rodapé.
    fn seekers() -> Fake {
        let mut index = with([print(1, "neo", "50", 2022), print(77, "neo", "50", 2022)]);
        let mut names: Vec<_> = NAMES.map(|(name, card)| (name, CardNo(card), "en")).into();
        names.push(("Lantern Seeker", CardNo(77), "en"));
        index.names = NameBook::new(names);
        index
    }

    /// A2, no mesmo quadro: a segunda linha serve às duas cartas.
    #[test]
    fn a_line_that_fits_two_cards_still_crowds() {
        let mut one = frame(0, "Lantern Keeper", "R 0050\nNEO EN");
        let alone = [
            one.clone(),
            FrameText {
                seq: 1,
                ..one.clone()
            },
        ];
        assert!(enters(&seekers(), &alone));
        one.name.push(line("Lantern Keeker", 0.08));
        let decision = never_enters(
            &seekers(),
            &[
                one.clone(),
                FrameText {
                    seq: 1,
                    ..one.clone()
                },
            ],
        );
        assert_eq!(decision.why, Why::SeveralCards);
        // Sem outra carta a que ela sirva, a linha é só a mesma lida pior.
        assert!(enters(&index(), &{
            one.footers = frame(0, "", "U 0071\nSOA • EN").footers;
            [one.clone(), FrameText { seq: 1, ..one }]
        }));
    }

    /// A6: a mesma edição desconhecida, com o ponto num quadro e sem ele no outro.
    #[test]
    fn the_dot_does_not_split_an_unknown_footer() {
        let name = "Quiet Harbor";
        let own = (name, "R 0072\nSOA EN");
        let (dotted, plain) = ((name, "U 0099\nXYZ • EN"), (name, "U 0099\nXYZ EN"));
        for strange in [[dotted, plain], [plain, dotted]] {
            let all = frames(&[strange[0], strange[1], own, own]);
            let decision = never_enters(&index(), &all);
            assert_eq!(decision.why, Why::FooterNotInIndex);
        }
        assert!(enters(&index(), &frames(&[plain, own, own])));
        let apart = (name, "U 0098\nXYZ • EN");
        assert!(enters(&index(), &frames(&[plain, apart, own, own])));
    }

    /// A9: o T da ficha saiu sem o número.
    #[test]
    fn a_lone_token_mark_asks() {
        let name = "Lantern Keeper";
        let own = (name, "071\nSOA EN");
        let mut index = index();
        for lone in ["T\nSOA EN", "SOA • EN\nT"] {
            index.prints[0].has_named_token = false;
            assert!(enters(&index, &frames(&[(name, lone), own, own])));
            index.prints[0].has_named_token = true;
            let decision = never_enters(&index, &frames(&[(name, lone), own, own]));
            assert_eq!(decision.why, Why::TokenFooter, "{lone}");
            assert!(decision.maybe_token);
        }
        // Sem a linha do código, é sujeira.
        assert!(enters(&index, &frames(&[(name, "T"), own, own])));
    }

    /// O quadro que só desmente não faz a impressão única entrar antes do prazo dela.
    #[test]
    fn a_doubt_does_not_shorten_the_wait() {
        let index = Fake {
            names: NameBook::new([("War Hammer", CardNo(13), "en")]),
            prints: vec![Print {
                released_at: "2001-10-01".to_owned(),
                printed_total: Some(350),
                ..print(13, "ona", "149", 2001)
            }],
            updated_at: "2026-12-20",
        };
        let mut reading = CardReading::default();
        let mut early = doubt(frame(0, "War Hammer", ""));
        early.at_ms = 0;
        reading.push(&early, &index);
        for seq in [10, 11] {
            reading.push(&frame(seq, "War Hammer", ""), &index);
        }
        let at_time = |ms| {
            let now = Moment { ms, today: TODAY };
            reading.decide(now, &index, &limits(), &[]).unwrap()
        };
        let decision = at_time(PATIENCE_MS);
        assert!(has_entered(&decision) && !decision.is_final);
        assert!(at_time(2_000 + PATIENCE_MS).is_final);
    }

    /// A lei: com quadros que só desmentem no meio, em qualquer lugar, o que entra é o que entraria
    /// sem eles, e não antes. O resto é pergunta.
    #[test]
    fn a_doubt_only_vetoes() {
        let names = [
            "Lantern Keeper",
            "Lantern Keeker",
            "Lantern Seeker",
            "Quiet Harbor",
            "Porto Calmo",
            "Twin Moons",
            "War Hammer",
            "",
        ];
        let footers = [
            "R 0050\nNEO EN",
            "U 0071\nSOA • EN",
            "T 0071\nSOA • EN",
            "R 0072\nSOA • EN",
            "123/302 R\nNEO • PT",
            "123/302 R",
            "091/302 R\nNEO EN",
            "091/302 R",
            "U 0099\nXYZ EN",
            "",
        ];
        let (mut seed, mut entered, mut vetoed) = (7_u32, 0, 0);
        let mut pick = |many: usize| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) as usize % many
        };
        let mut mixed = seekers();
        mixed.prints.extend(moons().prints.pop());
        for index in [index(), seekers(), moons(), mixed] {
            for _ in 0..400 {
                // Dois textos por leitura: repetidos, eles entram muito mais.
                let texts = [0, 1].map(|_| (names[pick(8)], footers[pick(10)]));
                let (mut plain, mut doubted) = (CardReading::default(), CardReading::default());
                for seq in 0..6 {
                    if pick(3) == 0 {
                        let text = frame(seq, names[pick(8)], footers[pick(10)]);
                        doubted.push(&doubt(text), &index);
                    } else {
                        let (name, footer) = texts[usize::from(pick(4) == 0)];
                        let text = frame(seq, name, footer);
                        plain.push(&text, &index);
                        doubted.push(&text, &index);
                    }
                    for mode in [ScanMode::Printing, ScanMode::Name] {
                        let limits = Limits { mode, ..limits() };
                        let decide = |reading: &CardReading| {
                            let now = at(1_100 + seq * 100);
                            reading.decide(now, &index, &limits, &[]).unwrap()
                        };
                        let (without, with) = (decide(&plain), decide(&doubted));
                        let is_settled = |decision: &Decision| {
                            has_entered(decision)
                                || matches!(decision.outcome, Outcome::AskFinish { .. })
                        };
                        if is_settled(&with) {
                            assert_eq!(with, without, "{doubted:?}");
                            entered += 1;
                        } else if is_settled(&without) {
                            vetoed += 1;
                        }
                    }
                }
            }
        }
        assert!(entered > 500 && vetoed > 500, "{entered} {vetoed}");
    }
}

/// "Eles Foram Por Ali": a carta saiu em português, e o Scryfall não a tem nesse idioma.
#[test]
fn a_name_the_index_lacks_asks_at_once() {
    let name = "Eles Foram Por Ali";
    let footer = "U 0071\nSOA • PT";
    let is_final = |frames: &[(&str, &str)]| {
        let decision = decide(frames);
        assert!(!has_entered(&decision), "{frames:?}");
        decision.is_final
    };
    assert!(is_final(&[(name, footer), (name, footer)]));
    let decision = decide(&[(name, footer), (name, footer)]);
    assert_eq!(decision.why, Why::NameNotRead);
    assert_eq!(prints(&decision), ["soa 71"]);
    let lang = decision.lang.unwrap();
    assert_eq!((&*lang.lang, lang.is_known), ("pt", false));
    // Outro quadro ainda pode ler o nome ou o rodapé.
    for frames in [
        &[(name, footer), ("", "")][..],
        &[("", footer), ("", footer)],
        &[(name, footer), ("", footer)],
        &[(name, footer), ("Eles Foram", footer)],
        &[(name, footer), (name, "")],
        &[(name, footer), (name, "U 0072\nSOA • PT")],
        &[(name, "U 0071"), (name, "U 0071")],
        // Em inglês o índice conhece o nome da carta: o texto está mal lido.
        &[(name, "U 0071\nSOA • EN"), (name, "U 0071\nSOA • EN")],
        &[("ab", footer), ("ab", footer)],
    ] {
        assert!(!is_final(frames), "{frames:?}");
    }
    // Dois recortes do mesmo quadro são um quadro só.
    let index = index();
    let mut twice = frame(1, name, footer);
    twice.footers.extend(twice.footers.clone());
    let mut reading = CardReading::default();
    reading.push(&twice, &index);
    let now = Moment {
        ms: 0,
        today: "2026-12-29",
    };
    let decision = reading.decide(now, &index, &limits(), &[]).unwrap();
    assert!(!decision.is_final);
}

#[test]
fn the_card_is_known_before_the_print() {
    let card = |frames: &[(&str, &str)]| decide(frames).card.map(|card| card.name);
    let harbor = Some("Quiet Harbor".to_owned());
    assert_eq!(card(&[("Quiet Harbor", "")]), harbor);
    assert_eq!(card(&[("Quiet Harbour", "")]), harbor);
    assert_eq!(card(&[("Porto Calmo", "")]), harbor);
    // Duas cartas com o mesmo nome, dois nomes, e nome nenhum.
    assert_eq!(card(&[("Twin Moons", "")]), None);
    assert_eq!(card(&[("Quiet Harbor", ""), ("Lantern Keeper", "")]), None);
    assert_eq!(card(&[("", "U 0071\nSOA • EN")]), None);
    // O quadro que só desmente não a dá.
    let index = index();
    let mut doubt = frame(1, "Quiet Harbor", "");
    doubt.only_denies = true;
    let mut reading = CardReading::default();
    reading.push(&doubt, &index);
    let now = Moment {
        ms: 0,
        today: "2026-12-29",
    };
    let decision = reading.decide(now, &index, &limits(), &[]).unwrap();
    assert_eq!(decision.card, None);
}

#[test]
fn the_print_in_another_finish() {
    let with = |number: &str, finish| {
        let mut print = print(1, "10e", number, 2007);
        print.printed_number = "283".to_owned();
        for lang in &mut print.langs {
            lang.finishes = vec![finish];
        }
        print
    };
    let common = with("283", CardFinish::Nonfoil);
    let foil = with("283★", CardFinish::Foil);
    let find = |all: &[Print], finish, lang: &str| {
        let found = common.in_finish(finish, lang, all);
        found.map(|print| print.number.clone())
    };
    let all = [common.clone(), foil.clone()];
    assert_eq!(find(&all, CardFinish::Nonfoil, "en").unwrap(), "283");
    assert_eq!(find(&all, CardFinish::Foil, "en").unwrap(), "283★");
    assert_eq!(find(&all, CardFinish::Etched, "en"), None);
    assert_eq!(find(&all, CardFinish::Foil, "pt"), None);
    // A de outra edição, de outra tiragem ou de outro rodapé não serve, e com duas não se escolhe.
    let change = |change: fn(&mut Print)| {
        let mut other = foil.clone();
        change(&mut other);
        [common.clone(), other]
    };
    for all in [
        change(|print| print.set = "p10e".to_owned()),
        change(|print| print.kind = PrintKind::Promo),
        change(|print| print.printed_number = "284".to_owned()),
    ] {
        assert_eq!(find(&all, CardFinish::Foil, "en"), None);
    }
    let mut third = foil.clone();
    third.number = "283†".to_owned();
    let all = [common.clone(), foil.clone(), third];
    assert_eq!(find(&all, CardFinish::Foil, "en"), None);
}

#[test]
fn the_look_goes_to_the_file_and_back() {
    for name in ["1993", "1997", "2003", "2015", "future"] {
        let frame = PrintFrame::from_name(name);
        assert_ne!(frame, PrintFrame::Other, "{name}");
        assert_eq!(PrintFrame::from_code(frame.code()), frame);
    }
    for name in ["black", "white", "borderless", "silver", "gold", "yellow"] {
        let border = PrintBorder::from_name(name);
        assert_ne!(border, PrintBorder::Other, "{name}");
        assert_eq!(PrintBorder::from_code(border.code()), border);
    }
    assert_eq!(PrintFrame::from_name("2031"), PrintFrame::Other);
    assert_eq!(PrintFrame::Other.code(), 0);
    assert_eq!(PrintBorder::from_code(7), PrintBorder::Other);
}

/// Os quatro algarismos sozinhos na linha, com a linha do código no mesmo recorte (059).
mod four_digits_alone {
    use super::fifth_review::{enters, frames, never_enters};
    use super::*;

    /// Só a War Hammer, e só na SLD, que não imprime total.
    fn sld(numbers: &[&str]) -> Fake {
        with_total(numbers, None)
    }

    fn with_total(numbers: &[&str], total: Option<u32>) -> Fake {
        let one = |number: &&str| Print {
            printed_total: total,
            ..print(13, "sld", number, 2022)
        };
        Fake {
            names: NameBook::new([("War Hammer", CardNo(13), "en")]),
            prints: numbers.iter().map(one).collect(),
            updated_at: "2026-01-01",
        }
    }

    /// Três quadros com o mesmo rodapé.
    fn thrice(footer: &str) -> Vec<FrameText> {
        frames(&[("War Hammer", footer); 3])
    }

    #[test]
    fn they_enter_on_the_second_frame() {
        let index = sld(&["1101", "77"]);
        for footer in ["SLD·EN\n1101", "1101\nSLD·EN", "SLD·EN\n1101\n2024"] {
            let frames = thrice(footer);
            assert!(!enters(&index, &frames[..1]), "{footer}");
            assert!(enters(&index, &frames[..2]), "{footer}");
        }
        for footer in [
            "1101",
            "SLD\n1101",
            "SLD·EN\n1101\n077",
            "SLD·EN\n1101\n1102",
        ] {
            never_enters(&index, &thrice(footer));
        }
        // Outra impressão da carta, lida uma vez, desmente.
        let mut all = thrice("SLD·EN\n1101");
        all.push(frame(3, "", "077"));
        assert!(!enters(&index, &all));
    }

    #[test]
    fn a_year_is_never_the_number() {
        for number in ["1993", "2005", "2024", "2099"] {
            let index = sld(&[number]);
            for footer in [
                format!("SLD·EN\n{number}"),
                format!("{number}\nSLD·EN"),
                format!("SLD·EN\n© {number}"),
                format!("SLD·EN\n{number} Wizards"),
            ] {
                never_enters(&index, &thrice(&footer));
            }
        }
    }

    /// Um algarismo trocado, perdido ou a mais, e dois, nos dois sentidos.
    #[test]
    fn a_near_number_asks() {
        for (one, other) in [
            ("1130", "1190"),
            ("2540", "254"),
            ("1101", "110"),
            ("1101", "101"),
            ("1358", "1385"),
            ("7122", "7185"),
            ("2540", "542"),
        ] {
            let index = sld(&[one, other]);
            for number in [one, other].into_iter().filter(|number| number.len() == 4) {
                let decision = never_enters(&index, &thrice(&format!("SLD·EN\n{number}")));
                assert_eq!(decision.why, Why::NearPrinting, "{number}");
                assert_eq!(prints(&decision).len(), 2, "{number}");
            }
        }
        for near in ["254", "0254"] {
            never_enters(&sld(&["2540", "254"]), &thrice(&format!("SLD·EN\n{near}")));
        }
        // Com a raridade é número com certeza, e só a vizinha de um sinal faz perguntar.
        assert!(enters(&sld(&["1358", "1385"]), &thrice("R 1358\nSLD·EN")));
        assert!(enters(&sld(&["1101", "1467"]), &thrice("SLD·EN\n1101")));
    }

    /// O que sobrou de "123/302", ainda que a carta tenha uma impressão com esse número.
    #[test]
    fn a_glued_total_is_not_a_number() {
        for left in ["3021", "3302", "1233", "2330", "1302"] {
            let index = with_total(&["123", left], Some(302));
            for footer in [
                format!("SLD·EN\n{left}"),
                format!("{left} R\nSLD·EN"),
                format!("R {left}\nSLD·EN"),
                format!("SLD·EN\n{left}R"),
            ] {
                never_enters(&index, &thrice(&footer));
            }
        }
        for footer in ["SLD·EN\n123302", "123302 R\nSLD·EN"] {
            never_enters(&with_total(&["123"], Some(302)), &thrice(footer));
        }
    }
}

/// O idioma da carta que não o traz no rodapé.
mod spoken {
    use super::*;

    const HARBOR: u32 = 2;
    const TERROR: u32 = 40;
    const LONE: u32 = 41;
    const JUSTICE: u32 = 42;

    /// Cartas de 1997, com número e total, em inglês e em português.
    fn old() -> Fake {
        let names = [
            ("Quiet Harbor", HARBOR, "en"),
            ("Porto Calmo", HARBOR, "pt"),
            // O mesmo nome nos dois idiomas: o índice só guarda o inglês.
            ("Terror", TERROR, "en"),
            ("Lonely Road", LONE, "en"),
            ("Justice", JUSTICE, "en"),
            ("Justica", JUSTICE, "pt"),
            ("The Kind Judge", JUSTICE, "en"),
        ];
        let print = |card, number| Print {
            printed_total: Some(215),
            modern_footer: ModernFooter::Never,
            ..print(card, "old", number, 1997)
        };
        Fake {
            names: NameBook::new(names.map(|(name, card, lang)| (name, CardNo(card), lang))),
            prints: vec![
                in_portuguese(print(HARBOR, "195")),
                in_portuguese(print(TERROR, "80")),
                print(LONE, "31"),
                in_portuguese(print(JUSTICE, "12")),
                Print {
                    titles: vec!["The Kind Judge".to_owned()],
                    ..in_portuguese(print(JUSTICE, "99"))
                },
            ],
            updated_at: "2026-01-01",
        }
    }

    fn read(frames: &[(&str, &str)], mode: ScanMode) -> Decision {
        let index = old();
        let limits = Limits { mode, ..limits() };
        let reading = reading_of(&index, frames);
        reading.decide(at(1_500), &index, &limits, &[]).unwrap()
    }

    /// Entrou, e o idioma ou os que a tela pergunta.
    fn entered(frames: &[(&str, &str)]) -> (Option<String>, Vec<String>) {
        let decision = read(frames, ScanMode::Printing);
        assert!(has_entered(&decision), "{frames:?}: {decision:?}");
        let lang = decision.lang.map(|lang| {
            assert!(lang.is_known, "{frames:?}");
            lang.lang
        });
        (lang, decision.maybe_langs)
    }

    fn sure(lang: &str) -> (Option<String>, Vec<String>) {
        (Some(lang.to_owned()), Vec::new())
    }

    fn unsure() -> (Option<String>, Vec<String>) {
        (None, vec!["en".to_owned(), "pt".to_owned()])
    }

    #[test]
    fn the_name_says_the_language_the_old_footer_lacks() {
        assert_eq!(entered(&[("Porto Calmo", "195/215 C")]), sure("pt"));
        assert_eq!(entered(&[("Quiet Harbor", "195/215 C")]), sure("en"));
        // Só saiu num dos dois.
        assert_eq!(entered(&[("Lonely Road", "31/215 C")]), sure("en"));
    }

    #[test]
    fn a_name_of_both_languages_says_nothing() {
        assert_eq!(entered(&[("Terror", "80/215 C")]), unsure());
        for (name, langs) in [("Terror", unsure()), ("Porto Calmo", sure("pt"))] {
            let decision = read(&[(name, "")], ScanMode::Name);
            assert!(matches!(decision.outcome, Outcome::EnterCard(_)));
            let lang = decision.lang.map(|lang| lang.lang);
            assert_eq!((lang, decision.maybe_langs), langs, "{name}");
        }
    }

    #[test]
    fn frames_that_disagree_say_nothing() {
        let own = ("Porto Calmo", "195/215 C");
        let other = ("Quiet Harbor", "195/215 C");
        assert_eq!(entered(&[own, own, other]), unsure());
        // O parecido desmente o inteiro, se é do outro idioma.
        let own = ("Justice", "12/215 C");
        assert_eq!(entered(&[own]), sure("en"));
        assert_eq!(entered(&[own, own, ("Justicaa", "12/215 C")]), unsure());
    }

    /// O nome alternativo é o mesmo na portuguesa.
    #[test]
    fn a_title_says_nothing() {
        assert_eq!(entered(&[("The Kind Judge", "99/215 C")]), unsure());
    }

    /// Uma portuguesa saiu com o nome em inglês, e a carta tem outro nome em português.
    #[test]
    fn the_english_name_of_a_portuguese_print_says_nothing() {
        let mut index = old();
        index.prints[0].has_english_pt = true;
        let of = |index: &Fake, name: &str, footer: &str| {
            let reading = reading_of(index, &[(name, footer)]);
            let decision = reading.decide(at(1_500), index, &limits(), &[]).unwrap();
            let has_entered = has_entered(&decision);
            let lang = decision.lang.map(|lang| lang.lang);
            (has_entered, (lang, decision.maybe_langs))
        };
        assert_eq!(of(&index, "Quiet Harbor", "195/215 C"), (true, unsure()));
        assert_eq!(of(&index, "Porto Calmo", "195/215 C"), (true, sure("pt")));
        // Outra impressão da carta não é dúvida, se o rodapé a prova.
        index.prints.push(Print {
            printed_total: Some(300),
            modern_footer: ModernFooter::Never,
            ..in_portuguese(print(HARBOR, "abc", "7", 1998))
        });
        assert_eq!(of(&index, "Quiet Harbor", "7/300 C"), (true, sure("en")));
        // Na pergunta ela pode ser a certa, mesmo fora da lista.
        assert_eq!(of(&index, "Quiet Harbor", ""), (false, unsure()));
        index.prints.extend((0..10).map(|at| {
            let set = format!("q{at}x");
            in_portuguese(print(HARBOR, &set, "5", 2000 + at))
        }));
        assert_eq!(of(&index, "Quiet Harbor", ""), (false, unsure()));
    }

    /// O nome só parecido não dá certeza.
    #[test]
    fn a_near_name_says_nothing() {
        let decision = read(&[("Porto Colmo", "195/215 C")], ScanMode::Printing);
        assert_eq!(decision.name_distance, Some(1));
        assert_eq!((decision.lang, decision.maybe_langs), (None, unsure().1));
    }

    #[test]
    fn the_question_says_the_language_too() {
        let decision = read(&[("Porto Calmo", "")], ScanMode::Printing);
        assert!(matches!(decision.outcome, Outcome::AskPrint { .. }));
        assert_eq!(decision.lang, Some(lang("pt", false)));
        assert_eq!(decision.maybe_langs, Vec::<String>::new());
    }

    /// A lista da pergunta pode não trazer a impressão certa, que é a que saiu em português.
    #[test]
    fn a_list_without_the_language_does_not_hide_it() {
        let mut index = old();
        index.prints.remove(0);
        index.prints.extend((0..10).map(|at| {
            let set = format!("q{at}x");
            print(HARBOR, &set, "5", 1990 + at)
        }));
        let reading = reading_of(&index, &[("Porto Calmo", "")]);
        let decision = reading.decide(at(1_500), &index, &limits(), &[]).unwrap();
        assert!(
            matches!(decision.outcome, Outcome::AskPrint { .. }),
            "{decision:?}"
        );
        assert_eq!(decision.lang, Some(lang("pt", false)));
    }

    /// "Porto Calmo" com "EN" são duas cartas à vista.
    #[test]
    fn a_footer_the_name_denies_asks() {
        let mixed = ("Porto Calmo", "123/302 R\nNEO • EN");
        let own = ("Porto Calmo", "123/302 R\nNEO • PT");
        let decision = decide(&[mixed, mixed]);
        assert!(!has_entered(&decision), "{decision:?}");
        assert_eq!((decision.lang, decision.maybe_langs), (None, unsure().1));
        // Dois quadros provam a carta, e os outros três não a fazem inglesa.
        let decision = decide(&[mixed, mixed, mixed, own, own]);
        assert!(has_entered(&decision), "{decision:?}");
        assert_eq!((decision.lang, decision.maybe_langs), (None, unsure().1));
        let decision = decide(&[own, own]);
        assert_eq!(decision.lang, Some(lang("pt", true)));
    }

    /// As duas dúvidas numa resposta só: a impressão é certa, e falta saber se é proxy e o idioma.
    #[test]
    fn a_doubtful_proxy_keeps_the_languages_to_ask() {
        let mut index = old();
        for print in &mut index.prints {
            print.modern_footer = ModernFooter::Maybe;
        }
        let mixed = ("Porto Calmo", "195/215 C\nOLD • EN");
        let own = ("Porto Calmo", "195/215 C\nOLD • PT");
        let reading = reading_of(&index, &[mixed, mixed, mixed, own, own]);
        let decision = reading.decide(at(9_000), &index, &limits(), &[]).unwrap();
        assert!(
            matches!(&decision.outcome, Outcome::AskProxy(print) if print.set == "old"),
            "{decision:?}"
        );
        assert_eq!((decision.lang, decision.maybe_langs), (None, unsure().1));
        assert_eq!(decision.proxies[0].sign, ProxySign::Doubt);
    }

    #[test]
    fn the_batch_keeps_the_languages_to_ask() {
        let reading = BatchReading::of(&read(&[("Terror", "80/215 C")], ScanMode::Printing));
        assert_eq!((reading.lang, reading.maybe_langs), unsure());
    }
}

/// "The Recycler" é a Loxodon Warhammer de uma edição só.
#[test]
fn the_decision_says_the_other_name_that_was_read() {
    let title = |frames: &[(&str, &str)], mode| {
        let decision = decide_with(frames, &Limits { mode, ..limits() }, &[]);
        assert_ne!(decision.outcome, Outcome::NoAnswer, "{frames:?}");
        decision.title
    };
    let own = Some("The Recycler".to_owned());
    let footer = "919/302 R\nE1X • EN";
    for mode in [ScanMode::Printing, ScanMode::Name] {
        assert_eq!(title(&[("THE RECYCLER", footer)], mode), own);
        assert_eq!(title(&[("The Recycler", "")], mode), own);
        // O nome de sempre, um só parecido, ou os dois.
        assert_eq!(title(&[("War Hammer", "")], mode), None);
        assert_eq!(title(&[("The Recycier", "")], mode), None);
        let both = [("The Recycler", ""), ("War Hammer", "")];
        assert_eq!(title(&both, mode), None);
    }
    // A tela já o mostra antes de a resposta fechar.
    let mut reading = CardReading::default();
    reading.push(&frame(0, "The Recycler", ""), &index());
    let early = reading.decide(at(1_100), &index(), &limits(), &[]).unwrap();
    assert!(!early.is_final && early.card.is_some(), "{early:?}");
    assert_eq!(early.title, own);
    // O português também é nome de sempre.
    assert_eq!(title(&[("Porto Calmo", "")], ScanMode::Name), None);
}

/// A ordem da lista, e se a primeira está provada como a mais provável.
mod order {
    use super::*;

    const ALARM: &str = "0010/302 R\nNEO • EN";

    fn read(index: &Fake, frames: &[(&str, &str)], limits: &Limits) -> (Vec<String>, bool, Why) {
        let decision = reading_of(index, frames).decide(at(9_000), index, limits, &[]);
        let decision = decision.unwrap();
        assert!(
            matches!(decision.outcome, Outcome::AskPrint { .. }),
            "{decision:?}"
        );
        (prints(&decision), decision.is_first_likely, decision.why)
    }

    /// Seja qual for a ordem do índice.
    #[test]
    fn the_common_comes_before_its_twins() {
        let mut index = index();
        index.prints.reverse();
        let (list, is_likely, why) = read(&index, &[("Alarma", ALARM)], &limits());
        assert_eq!(list, ["neo 10", "pneo 10p", "plst NEO-10"]);
        assert_eq!((is_likely, why), (false, Why::TwinPrintings));
    }

    /// Dez comuns da "War Hammer", de 2011 a 2020, a The List da `n13 3` e uma promo de 2014.
    fn many() -> Fake {
        let mut index = index();
        index.prints.retain(|print| print.card != CardNo(13));
        for at in 1..=10 {
            index.prints.push(print(
                13,
                &format!("n{}", at + 10),
                &at.to_string(),
                2010 + at,
            ));
        }
        index.prints.push(Print {
            kind: PrintKind::Reprint,
            set: "plst".to_owned(),
            number: "N13-3".to_owned(),
            ..print(13, "n13", "3", 2024)
        });
        index.prints.push(Print {
            kind: PrintKind::Promo,
            ..print(13, "pro", "9", 2014)
        });
        index
    }

    fn asked(frames: &[(&str, &str)]) -> Vec<String> {
        let (list, is_likely, why) = read(&many(), frames, &limits());
        assert_eq!((is_likely, why), (false, Why::NoFooter), "{frames:?}");
        assert_eq!(list.len(), MOST);
        list
    }

    #[test]
    fn a_code_alone_comes_first() {
        let name = "War Hammer";
        assert_eq!(asked(&[(name, "")])[..2], ["n20 10", "n19 9"]);
        // A The List traz o código da original.
        let list = asked(&[(name, "N13"), (name, "")]);
        assert_eq!(list[..3], ["n13 3", "plst N13-3", "n20 10"]);
        // Um código que não é da carta, e o do quadro sem o nome dela.
        assert_eq!(asked(&[(name, "SOA")])[0], "n20 10");
        assert_eq!(asked(&[(name, ""), ("", "N13")])[0], "n20 10");
    }

    #[test]
    fn a_year_comes_before_the_rest() {
        let name = "War Hammer";
        let year = "© 1993-2014 Wizards of the Coast";
        let list = asked(&[(name, year), (name, year)]);
        assert_eq!(list[..3], ["n14 4", "pro 9", "n20 10"]);
        // A The List traz o ano da original, e não o de 2024.
        let old = "© 1993-2013 Wizards of the Coast";
        let list = asked(&[(name, old), (name, old)]);
        assert_eq!(list[..3], ["n13 3", "plst N13-3", "n20 10"]);
        let new = "© 2024 Wizards of the Coast";
        assert_eq!(asked(&[(name, new), (name, new)])[0], "n20 10");
        // Um quadro serve, e dois iguais valem mais que ele.
        assert_eq!(asked(&[(name, year), (name, "")])[0], "n14 4");
        let list = asked(&[(name, year), (name, old), (name, old)]);
        assert_eq!(list[..4], ["n13 3", "plst N13-3", "n14 4", "pro 9"]);
        // O do quadro sem o nome pode ser de outra carta.
        assert_eq!(asked(&[(name, ""), ("", year)])[0], "n20 10");
        // Os dois se contradizem: o código vem antes.
        let both = format!("N12\n{year}");
        let list = asked(&[(name, &both), (name, &both)]);
        assert_eq!(list[..4], ["n12 2", "n14 4", "pro 9", "n20 10"]);
    }

    #[test]
    fn a_number_alone_comes_after_the_code() {
        let name = "War Hammer";
        let mut index = many();
        index.prints.push(print(13, "n14", "128", 2014));
        let read = |footer| read(&index, &[(name, footer)], &limits()).0;
        assert_eq!(read("128")[..2], ["n14 128", "n20 10"]);
        assert_eq!(read("N14\n128")[..3], ["n14 128", "n14 4", "n20 10"]);
        assert_eq!(read("N13\n128")[..3], ["n13 3", "plst N13-3", "n14 128"]);
    }

    /// "NEOEN" pode ser o que sobrou de "MEN • EN".
    #[test]
    fn a_guessed_code_does_not_make_the_first_likely() {
        let name = "War Hammer";
        for (footer, expected) in [("NEO • EN", true), ("NEOEN", false)] {
            let (list, is_likely, _) = read(&index(), &[(name, footer)], &limits());
            assert_eq!((&*list[0], is_likely), ("neo 135", expected), "{footer}");
        }
        let (list, is_likely, _) = read(&index(), &[(name, "0135/302 R\nNEOEN")], &limits());
        assert_eq!((&*list[0], is_likely), ("neo 135", true));
    }

    /// O que o rodapé lido aponta continua na frente.
    #[test]
    fn a_read_number_comes_before_the_clues() {
        let footer = "0005 R\nN13";
        let (list, ..) = read(&many(), &[("War Hammer", footer); 2], &limits());
        assert_eq!(list[..3], ["n15 5", "n13 3", "plst N13-3"]);
    }

    /// Um quadro basta, e a lista muda sem que nada entre.
    #[test]
    fn the_text_of_an_event_puts_the_promo_first() {
        for text in ["Prerelease", "GAME DAY", "FNM", "Friday Night Magic"] {
            let event = format!("{ALARM}\n{text}");
            let frames = [("Alarma", ALARM), ("Alarma", &*event), ("Alarma", ALARM)];
            let (list, is_likely, why) = read(&index(), &frames, &limits());
            assert_eq!(list, ["pneo 10p", "neo 10", "plst NEO-10"], "{text}");
            assert_eq!((is_likely, why), (true, Why::TwinPrintings), "{text}");
        }
        let (list, ..) = read(&index(), &[("Alarma", "Promotora\nFNMX")], &limits());
        assert_eq!(list[0], "neo 10", "não é o texto de promo");
        // Duas promos: a ordem ajuda, e nenhuma se destaca.
        let mut index = index();
        index.prints.push(Print {
            kind: PrintKind::Promo,
            set: "sneo".to_owned(),
            number: "10s".to_owned(),
            ..print(3, "neo", "10", 2022)
        });
        let event = format!("{ALARM}\nPrerelease");
        let (list, is_likely, _) = read(&index, &[("Alarma", &event)], &limits());
        assert_eq!(list, ["pneo 10p", "sneo 10s", "neo 10", "plst NEO-10"]);
        assert!(!is_likely);
    }

    /// O rodapé da promo, lido num quadro só.
    #[test]
    fn the_common_never_passes_what_the_footer_points_to() {
        let mut index = index();
        index.prints.push(Print {
            kind: PrintKind::Promo,
            ..print(13, "pxx", "77", 2015)
        });
        let frames = [("War Hammer", "U 0077\nPXX • EN"), ("", "")];
        let (list, is_likely, why) = read(&index, &frames, &limits());
        assert_eq!(list, ["pxx 77", "neo 135", "e1x 919"]);
        assert_eq!((is_likely, why), (true, Why::NeedsAnotherFrame));
    }

    #[test]
    fn only_what_was_read_makes_the_first_likely() {
        let name = "War Hammer";
        let (_, is_likely, why) = read(&index(), &[(name, "")], &limits());
        assert_eq!((is_likely, why), (false, Why::NoFooter));
        // O total é de uma só.
        let total = [(name, "/302")];
        let (list, is_likely, _) = read(&index(), &total, &limits());
        assert_eq!((&*list[0], is_likely), ("neo 135", true));
        // Outro quadro leu o número, ou o código, de outra impressão da carta: podem ser duas. O total
        // sem a barra e o algarismo só são pedaços de um rodapé cortado.
        for other in ["0919", "E1X • EN", "302 R", "7 R"] {
            let frames = [(name, "/302"), (name, other)];
            let (_, is_likely, _) = read(&index(), &frames, &limits());
            assert!(!is_likely, "{other}");
        }
        // O total veio num quadro sem o nome: pode ser de outra carta.
        let apart = [(name, ""), ("", "/302")];
        let (list, is_likely, _) = read(&index(), &apart, &limits());
        assert_eq!((&*list[0], is_likely), ("neo 135", false));
        // O nome é o português, e a que o código aponta não saiu em português.
        let foreign = [("Porto Calmo", "SOA")];
        let (list, is_likely, _) = read(&index(), &foreign, &limits());
        assert_eq!((&*list[0], is_likely), ("soa 72", false), "{list:?}");
        // A edição travada tira a que o total aponta.
        let locked = Limits {
            set: Some("e1x".to_owned()),
            ..limits()
        };
        let (list, is_likely, _) = read(&index(), &total, &locked);
        assert_eq!((list, is_likely), (vec!["e1x 919".to_owned()], false));
        // Dois rodapés da mesma carta.
        let two = [(name, "0135/302 R\nNEO • EN"), (name, "0919 R\nE1X • EN")];
        let (_, is_likely, why) = read(&index(), &two, &limits());
        assert_eq!((is_likely, why), (false, Why::FramesDisagree));
    }

    /// A The List repete o rodapé da antiga com o código: pergunta-se a edição, e não se é proxy.
    #[test]
    fn a_marked_reprint_asks_the_edition() {
        let mut index = with_old(ModernFooter::Maybe);
        index.prints.push(Print {
            kind: PrintKind::Reprint,
            set: "plst".to_owned(),
            number: "OLD-195".to_owned(),
            released_at: "2020-09-26".to_owned(),
            modern_footer: ModernFooter::Yes,
            printed_total: Some(215),
            ..print(2, "old", "195", 1997)
        });
        let (list, is_likely, why) = read(&index, &[("Quiet Harbor", MODERN)], &limits());
        assert_eq!(list[..2], ["old 195", "plst OLD-195"]);
        assert_eq!((is_likely, why), (false, Why::TwinPrintings));
    }
}

/// A estrela que basta para dizer que a carta é foil.
mod foil {
    use super::*;

    const NAME: &str = "Quiet Harbor";
    const STAR: &str = "U 0034\nSOA ★ EN";
    const DOT: &str = "U 0034\nSOA • EN";

    /// A `soa 34` com estes acabamentos, os mesmos em cada idioma, e a `clb 77`, também foil.
    fn with(finishes: &[CardFinish]) -> Fake {
        let shiny = |mut print: Print, finishes: &[CardFinish]| {
            for lang in &mut print.langs {
                lang.finishes = finishes.to_vec();
            }
            print.finishes = finishes.to_vec();
            print
        };
        let mut index = index();
        let other = in_portuguese(print(2, "clb", "77", 2025));
        let both = [CardFinish::Nonfoil, CardFinish::Foil];
        index.prints.extend([
            shiny(print(2, "soa", "34", 2026), finishes),
            shiny(other, &both),
        ]);
        index
    }

    fn usual() -> Fake {
        with(&[CardFinish::Nonfoil, CardFinish::Foil])
    }

    fn read(index: &Fake, footers: &[&str], limits: &Limits) -> Decision {
        let frames: Vec<_> = footers.iter().map(|footer| (NAME, *footer)).collect();
        let reading = reading_of(index, &frames);
        reading.decide(at(1_500), index, limits, &[]).unwrap()
    }

    /// Entrou como a `soa 34`, e é foil?
    fn is_foil(index: &Fake, footers: &[&str]) -> bool {
        let decision = read(index, footers, &limits());
        assert!(has_entered(&decision), "{footers:?}: {decision:?}");
        assert_eq!(prints(&decision), ["soa 34"]);
        decision.is_foil
    }

    #[test]
    fn two_stars_are_foil() {
        let decision = read(&usual(), &[STAR, STAR], &limits());
        assert!(decision.is_foil && decision.maybe_foil);
        let mut reading = BatchReading::of(&decision);
        assert!(reading.is_foil);
        // A linha da direita disse depois que é proxy.
        reading.add_proxy(ProxyMark {
            set: "soa".to_owned(),
            number: "34".to_owned(),
            clue: ProxyClue::Printed,
            sign: ProxySign::Doubt,
        });
        assert!(!reading.is_foil);
    }

    #[test]
    fn one_star_is_not_enough() {
        assert!(!is_foil(&usual(), &[STAR, "U 0034\nSOA EN"]));
        assert!(!is_foil(&usual(), &["U 0034\nSOA EN"; 2]));
        assert!(!is_foil(&usual(), &[DOT, DOT]));
    }

    /// O sinal mal lido pode ser a estrela ou o ponto: não prova a foil nem a desmente.
    #[test]
    fn a_misread_sign_says_nothing() {
        for sign in ['+', '±', '≠', '='] {
            let misread = &*format!("U 0034\nSOA{sign}EN");
            assert!(!is_foil(&usual(), &[misread, misread]));
            assert!(!is_foil(&usual(), &[STAR, misread]));
            assert!(is_foil(&usual(), &[STAR, misread, STAR]));
            assert!(!is_foil(&usual(), &[STAR, misread, STAR, DOT]));
        }
    }

    #[test]
    fn any_dot_denies() {
        assert!(!is_foil(&usual(), &[STAR, STAR, STAR, DOT]));
        // Sem o número também.
        assert!(!is_foil(&usual(), &[STAR, STAR, "SOA • EN"]));
        let index = usual();
        let mut reading = reading_of(&index, &[(NAME, STAR)]);
        let denied = FrameText {
            only_denies: true,
            ..frame(5, NAME, DOT)
        };
        reading.push(&denied, &index);
        let decision = reading.decide(at(1_500), &index, &limits(), &[]).unwrap();
        assert!(has_entered(&decision) && !decision.is_foil);
    }

    /// A foil de baixo, na pilha, mostra a estrela dela.
    #[test]
    fn the_star_of_another_print_is_not_its() {
        let decision = read(&usual(), &[DOT, DOT, "R 0077\nCLB ★ PT"], &limits());
        assert!(!decision.is_foil, "{decision:?}");
        let no_sign = "U 0034\nSOA EN";
        let under = [no_sign, no_sign, "R 0077\nCLB ★ PT", "R 0077\nCLB ★ PT"];
        let decision = read(&usual(), &under, &limits());
        assert!(!decision.is_foil, "{decision:?}");
    }

    #[test]
    fn the_print_has_one_shiny_finish() {
        use CardFinish::{Etched, Foil, Nonfoil};
        for (finishes, expected) in [
            (&[Nonfoil, Foil][..], true),
            (&[Foil], true),
            (&[Nonfoil, Etched], true),
            (&[Nonfoil, Foil, Etched], false),
            (&[Nonfoil], false),
            (&[], false),
        ] {
            assert_eq!(
                is_foil(&with(finishes), &[STAR; 2]),
                expected,
                "{finishes:?}"
            );
        }
        // Saiu em foil, mas não neste idioma.
        let mut index = usual();
        for print in &mut index.prints {
            if print.number == "34" {
                print.langs[0].finishes = vec![Nonfoil];
            }
        }
        assert!(!is_foil(&index, &[STAR; 2]));
    }

    #[test]
    fn the_language_is_read_and_sure() {
        // Sem o idioma no rodapé, ele sai do nome.
        let decision = read(&usual(), &["U 0034\nSOA ★ "; 2], &limits());
        assert!(!decision.is_foil, "{decision:?}");
        let decision = read(&usual(), &[STAR, STAR, "U 0034\nSOA ★ JP"], &limits());
        assert!(!decision.is_foil, "{decision:?}");
    }

    #[test]
    fn a_batch_of_nonfoils_keeps_its_choice() {
        for (finish, expected) in [
            (Some(CardFinish::Nonfoil), false),
            (Some(CardFinish::Foil), true),
            (None, true),
        ] {
            let limits = Limits { finish, ..limits() };
            let decision = read(&usual(), &[STAR; 2], &limits);
            assert_eq!(decision.is_foil, expected, "{finish:?}");
        }
    }

    #[test]
    fn a_proxy_is_never_foil() {
        for footer in [ModernFooter::Never, ModernFooter::Maybe, ModernFooter::Yes] {
            let mut index = usual();
            for print in &mut index.prints {
                if print.number == "34" {
                    print.modern_footer = footer;
                }
            }
            let decision = read(&index, &[STAR; 2], &limits());
            assert_eq!(prints_of(&decision), Some("34"));
            assert_eq!(decision.is_foil, decision.proxies.is_empty());
            assert_eq!(decision.is_foil, footer == ModernFooter::Yes);
        }
    }

    fn prints_of(decision: &Decision) -> Option<&str> {
        match &decision.outcome {
            Outcome::Enter(print) | Outcome::AskProxy(print) => Some(&print.number),
            _ => None,
        }
    }
}
