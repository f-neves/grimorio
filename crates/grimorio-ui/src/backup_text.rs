//! O que a tela do backup diz: o que há no arquivo, a pergunta antes de gravar e o resumo.

use grimorio_core::{
    backup::BackupQuestion,
    import::{
        ImportChoice, ImportOverlap, ImportPlace, ImportSummary, ImportTotals, LeftOut,
        LeftOutReason, LostEdition,
    },
};

/// O número com ponto de milhar.
fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            text.push('.');
        }
        text.push(digit);
    }
    text
}

fn count(number: impl Into<u64>, one: &str, many: &str) -> String {
    let number = number.into();
    format!(
        "{} {}",
        grouped(number),
        if number == 1 { one } else { many }
    )
}

/// "a", "a e b".
fn join(parts: &[String]) -> String {
    parts.join(" e ")
}

/// Os decks e a coleção, só do que foi escolhido. Vazio se não há nada disso.
fn contents(decks: u32, deck_copies: Option<u64>, copies: u64, choice: ImportChoice) -> String {
    let mut parts = Vec::new();
    if choice.has_decks() && decks > 0 {
        let cards =
            deck_copies.map_or_default(|copies| format!(" ({})", count(copies, "carta", "cartas")));
        parts.push(count(decks, "deck", "decks") + &cards);
    }
    if choice.has_collection() && copies > 0 {
        parts.push(count(copies, "carta da coleção", "cartas da coleção"));
    }
    join(&parts)
}

fn totals_text(totals: &ImportTotals, choice: ImportChoice) -> String {
    let ImportTotals {
        decks,
        deck_copies,
        collection_copies,
        ..
    } = *totals;
    contents(decks, Some(deck_copies), collection_copies, choice)
}

/// O que deste arquivo já tinha vindo. O número da coleção é o de cópias neste arquivo, e não o
/// das que vieram antes.
fn came(before: &ImportOverlap, choice: ImportChoice) -> String {
    let mut parts = Vec::new();
    if choice.has_decks() && before.decks > 0 {
        parts.push(count(
            before.decks,
            "deck com nome igual ao de um deste arquivo",
            "decks com nomes iguais aos deste arquivo",
        ));
    }
    if choice.has_collection() && before.collection_copies > 0 {
        let copies = count(before.collection_copies, "cópia", "cópias");
        parts.push(format!(
            "cartas da coleção que, neste arquivo, somam {copies}"
        ));
    }
    join(&parts)
}

/// O que dá para escolher: o que o arquivo não tem é recusado.
pub(crate) fn choices(totals: &ImportTotals) -> Vec<(ImportChoice, &'static str)> {
    let mut choices = vec![(ImportChoice::Everything, "Tudo")];
    if totals.decks > 0 && totals.collection_lines > 0 {
        choices.push((ImportChoice::Decks, "Só os decks"));
        choices.push((ImportChoice::Collection, "Só a coleção"));
    }
    choices
}

/// O que há no arquivo.
pub(crate) fn found(totals: &ImportTotals) -> String {
    let text = totals_text(totals, ImportChoice::Everything);
    if text.is_empty() {
        "O arquivo não tem cartas, só outros dados, como locais e etiquetas.".to_owned()
    } else {
        format!("O arquivo tem {text}.")
    }
}

/// O botão que grava.
pub(crate) fn bring(totals: &ImportTotals, choice: ImportChoice) -> String {
    let text = contents(totals.decks, None, totals.collection_copies, choice);
    if text.is_empty() {
        "Trazer o que há no arquivo".to_owned()
    } else {
        format!("Trazer {text}")
    }
}

/// O que a pessoa precisa saber antes de somar o arquivo ao que já existe.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Question {
    /// O que vai se repetir.
    pub(crate) warnings: Vec<String>,
    /// O que se sabe do que já veio.
    pub(crate) facts: Vec<String>,
}

/// `day` escreve uma data.
pub(crate) fn question(
    question: &BackupQuestion,
    choice: ImportChoice,
    day: impl Fn(i64) -> String,
) -> Question {
    let BackupQuestion {
        last_at,
        last,
        new,
        same_content,
        came_before,
        is_here,
        ..
    } = question;
    let mut warnings = Vec::new();
    let mut facts = Vec::new();
    let new_text = totals_text(new, choice);
    if !new_text.is_empty() {
        facts.push(format!("Este arquivo traz {new_text}."));
    }

    if choice.has_collection() && is_here.collection_copies > 0 {
        let is_same = u64::from(is_here.collection_lines) * 2 > u64::from(new.collection_lines);
        // O número é o do arquivo: quantas dessas cartas há aqui, ele não diz.
        let copies = count(is_here.collection_copies, "cópia", "cópias");
        let start = if is_same {
            "A coleção pode dobrar"
        } else {
            "Parte da coleção pode se repetir"
        };
        warnings.push(format!(
            "{start}: o arquivo soma {copies} a cartas que já estão na sua coleção."
        ));
    }
    if choice.has_decks() && is_here.decks > 0 {
        warnings.push(if is_here.decks == 1 {
            "1 deck do arquivo tem o nome de um que já está aqui, e entra repetido, com outro nome."
                .to_owned()
        } else {
            format!(
                "{} decks do arquivo têm o nome de outros que já estão aqui, e entram repetidos, com outro nome.",
                grouped(is_here.decks.into())
            )
        });
    }

    if let Some(same) = same_content {
        let day = day(same.at);
        let what = match same.entered {
            Some(ImportChoice::Everything) => {
                format!(
                    "Um arquivo com este mesmo conteúdo já entrou inteiro. A última vez foi em {day}."
                )
            }
            Some(ImportChoice::Decks) => {
                format!(
                    "De um arquivo com este mesmo conteúdo já entraram só os decks. A última vez foi em {day}."
                )
            }
            Some(ImportChoice::Collection) => {
                format!(
                    "De um arquivo com este mesmo conteúdo já entrou só a coleção. A última vez foi em {day}."
                )
            }
            None => format!(
                "Um arquivo com este mesmo conteúdo já veio, em {day}. Não se sabe o que entrou dele."
            ),
        };
        // Os nomes podem ter mudado aqui, e só o conteúdo diz que é o mesmo.
        let came = same.entered.unwrap_or(ImportChoice::Everything);
        let mut again = Vec::new();
        if choice.has_decks() && came.has_decks() && new.decks > 0 {
            again.push("os decks, mesmo os que mudaram de nome aqui".to_owned());
        }
        if choice.has_collection() && came.has_collection() && new.collection_copies > 0 {
            again.push("a coleção".to_owned());
        }
        if again.is_empty() {
            facts.push(what);
        } else {
            again.reverse();
            let again = join(&again);
            warnings.insert(0, format!("{what} Trazer de novo pode repetir {again}."));
        }
    }
    let Some(last_at) = last_at else {
        facts.push("Nenhum backup entrou aqui antes.".to_owned());
        return Question { warnings, facts };
    };
    let day = day(*last_at);
    let last = last.as_ref();
    let last = last.map(|last| totals_text(last, ImportChoice::Everything));
    facts.push(match last {
        Some(last) if !last.is_empty() => {
            format!("O último backup entrou em {day}, com {last}.")
        }
        Some(_) => format!("O último backup entrou em {day}, sem decks nem coleção."),
        None => format!("O último backup entrou em {day}. Não se sabe o que veio nele."),
    });
    match came_before {
        None => facts.push("Não se sabe quanto deste arquivo já tinha vindo em outros.".to_owned()),
        Some(before) => {
            let before = came(before, choice);
            if !before.is_empty() {
                facts.push(format!("De outros backups já tinham vindo: {before}."));
            }
        }
    }
    Question { warnings, facts }
}

/// O que se diz de um arquivo que entrou, quando não há resumo. `is_new` se foi agora, e só a
/// resposta se perdeu.
pub(crate) fn entered_before(totals: Option<&ImportTotals>, is_new: bool, day: &str) -> String {
    let text = totals.map(|totals| totals_text(totals, ImportChoice::Everything));
    let is_empty = text.as_ref().is_some_and(String::is_empty);
    let text = match text {
        Some(_) if is_empty => ", sem nenhum deck nem carta da coleção".to_owned(),
        Some(text) => format!(": {text}"),
        None => String::new(),
    };
    if is_new && is_empty {
        "O arquivo entrou, mas não trouxe nenhum deck nem carta da coleção. O resumo se perdeu no caminho.".to_owned()
    } else if is_new {
        format!("Seus dados entraram{text}. O resumo se perdeu no caminho.")
    } else {
        format!("Este backup já tinha entrado, em {day}{text}. Nada foi gravado agora.")
    }
}

/// O que entrou.
pub(crate) fn entered(summary: &ImportSummary) -> Vec<String> {
    let mut lines = Vec::new();
    let text = totals_text(&summary.totals(), ImportChoice::Everything);
    lines.push(if text.is_empty() {
        "Nenhum deck e nenhuma carta da coleção entraram.".to_owned()
    } else {
        format!("Seus dados estão aqui: {text}.")
    });
    if summary.collection_copies > 0 {
        lines.push("A coleção está guardada, mas a tela dela ainda está em construção.".to_owned());
    }
    let mut add = |number: u32, one: &str, many: &str| {
        if number > 0 {
            lines.push(format!("{}.", count(number, one, many)));
        }
    };
    add(summary.new_locations, "local criado", "locais criados");
    add(
        summary.new_tags,
        "etiqueta sua criada",
        "etiquetas suas criadas",
    );
    add(
        summary.shared,
        "carta marcada como usada em vários decks",
        "cartas marcadas como usadas em vários decks",
    );
    lines
}

/// Os decks que entraram com outro nome.
pub(crate) fn renamed(summary: &ImportSummary) -> Vec<String> {
    let decks = summary.decks.iter().filter_map(|deck| {
        let before = deck.renamed_from.as_ref()?;
        Some(format!("\"{before}\" entrou como \"{}\".", deck.name))
    });
    decks.collect()
}

/// O que entrou mudado ou não tem lugar aqui. Cada coisa uma vez só.
pub(crate) fn notices(summary: &ImportSummary) -> Vec<String> {
    let notices = &summary.notices;
    let mut lines = Vec::new();
    if notices.finish_unknown > 0 {
        lines.push(
            "O Grimório atual não guarda o acabamento das cartas dos decks: elas entraram como comuns, sem foil."
                .to_owned(),
        );
    }
    let mut add = |number: u32, one: &str, many: &str| {
        if number > 0 {
            lines.push(format!("{}.", count(number, one, many)));
        }
    };
    add(
        notices.automatic_tags,
        "linha tinha etiquetas automáticas, que não vieram: só vêm as que você pôs à mão",
        "linhas tinham etiquetas automáticas, que não vieram: só vêm as que você pôs à mão",
    );
    add(
        notices.without_edition,
        "linha está sem edição, para você escolher depois",
        "linhas estão sem edição, para você escolher depois",
    );
    add(
        notices.without_card,
        "linha espera a internet para se saber de que carta ela é",
        "linhas esperam a internet para se saber de que carta elas são",
    );
    add(
        notices.covers,
        "capa de deck ou de local não veio",
        "capas de decks ou de locais não vieram",
    );
    add(
        notices.notes,
        "deck tinha anotações, que não vieram",
        "decks tinham anotações, que não vieram",
    );
    add(
        notices.tags,
        "linha tinha etiquetas que não se entendem, e veio sem elas",
        "linhas tinham etiquetas que não se entendem, e vieram sem elas",
    );
    add(
        summary.loose_tags,
        "etiqueta sua não tinha o nome no arquivo: ficou com um parecido, sem acentos",
        "etiquetas suas não tinham o nome no arquivo: ficaram com um parecido, sem acentos",
    );
    add(
        notices.lost_places,
        "linha da coleção estava num local que não existe mais, e entrou sem local",
        "linhas da coleção estavam num local que não existe mais, e entraram sem local",
    );
    add(
        notices.joined_places,
        "local se juntou a outro de mesmo nome",
        "locais se juntaram a outros de mesmo nome",
    );
    add(
        notices.nameless_places,
        "local sem nome não veio, e as cartas dele entraram sem local",
        "locais sem nome não vieram, e as cartas deles entraram sem local",
    );
    add(
        notices.keyless_tags,
        "etiqueta sua estava incompleta e não veio",
        "etiquetas suas estavam incompletas e não vieram",
    );
    add(
        notices.wishlist,
        "carta da lista de desejos não veio",
        "cartas da lista de desejos não vieram",
    );
    add(
        notices.missing,
        "faltante anotado à mão não veio",
        "faltantes anotados à mão não vieram",
    );
    add(
        notices.value_days,
        "dia do histórico de valor não veio",
        "dias do histórico de valor não vieram",
    );
    lines
}

fn place(place: &ImportPlace) -> String {
    match place {
        ImportPlace::Deck(name) => format!("no deck \"{name}\""),
        ImportPlace::LostDeck => "num deck que não está no arquivo".to_owned(),
        ImportPlace::Collection => "na sua coleção".to_owned(),
        ImportPlace::Shared => "nas usadas em vários decks".to_owned(),
    }
}

/// Uma linha que não entrou, e por quê.
pub(crate) fn left_out(line: &LeftOut) -> String {
    let LeftOut {
        place: at,
        name,
        quantity,
        reason,
    } = line;
    let reason = match reason {
        LeftOutReason::NoName => "sem nome".to_owned(),
        LeftOutReason::BadQuantity => match quantity {
            Some(quantity) => format!("a quantidade {quantity} não serve"),
            None => "a quantidade não é um número".to_owned(),
        },
        LeftOutReason::NoDeck => "não se sabe de que deck é".to_owned(),
        LeftOutReason::UnknownZone(zone) => format!("a parte do deck \"{zone}\" não existe aqui"),
        LeftOutReason::UnknownFinish(finish) => {
            format!("o acabamento \"{finish}\" não existe aqui")
        }
        LeftOutReason::UnknownCondition(condition) => {
            format!("o estado de conservação \"{condition}\" não existe aqui")
        }
        LeftOutReason::AlreadyShared => {
            "já tem aqui o número de cópias reais, e vale o daqui".to_owned()
        }
        LeftOutReason::UnknownCard => "o arquivo não diz que carta é".to_owned(),
    };
    let name = if name.is_empty() { "Carta" } else { name };
    let copies = match quantity {
        Some(quantity) if *quantity > 0 => format!("{quantity} "),
        _ => String::new(),
    };
    format!("{copies}{name}, {}: {reason}.", place(at))
}

/// Uma linha que perdeu a edição, com a que ela tinha.
pub(crate) fn lost_edition(line: &LostEdition) -> String {
    let LostEdition {
        place: at,
        name,
        set_code,
        number,
        quantity,
    } = line;
    let number = number
        .as_ref()
        .map_or_default(|number| format!(", número {number}"));
    let set = set_code.to_uppercase();
    format!(
        "{quantity} {name}, {}: era da edição {set}{number}.",
        place(at)
    )
}

#[cfg(test)]
mod tests {
    use grimorio_core::{
        backup::{BackupQuestion, SameContent},
        decks::DeckId,
        import::{
            ImportChoice, ImportConfirmation, ImportNotices, ImportOverlap, ImportPlace,
            ImportSummary, ImportTotals, ImportedDeck, LeftOut, LeftOutReason, LostEdition,
        },
    };

    use super::{
        Question, bring, choices, entered, entered_before, found, grouped, left_out, lost_edition,
        notices, question, renamed,
    };

    const NEW: ImportTotals = ImportTotals {
        decks: 12,
        deck_copies: 1_200,
        collection_lines: 2_000,
        collection_copies: 3_400,
    };

    fn asked() -> BackupQuestion {
        BackupQuestion {
            last_at: None,
            last: None,
            new: NEW,
            same_content: None,
            came_before: Some(ImportOverlap::default()),
            is_here: ImportOverlap::default(),
            confirmation: ImportConfirmation::new("a", "b"),
        }
    }

    fn day(at: i64) -> String {
        format!("dia {at}")
    }

    fn overlap(decks: u32, lines: u32, copies: u64) -> ImportOverlap {
        ImportOverlap {
            decks,
            collection_lines: lines,
            collection_copies: copies,
        }
    }

    #[test]
    fn thousands_have_a_dot() {
        let texts = [0, 12, 999, 1_000, 34_567, 1_234_567].map(grouped);
        assert_eq!(texts, ["0", "12", "999", "1.000", "34.567", "1.234.567"]);
    }

    #[test]
    fn the_button_says_what_comes_in() {
        assert_eq!(
            found(&NEW),
            "O arquivo tem 12 decks (1.200 cartas) e 3.400 cartas da coleção."
        );
        let texts = choices(&NEW)
            .into_iter()
            .map(|(choice, _)| bring(&NEW, choice));
        assert_eq!(
            texts.collect::<Vec<_>>(),
            [
                "Trazer 12 decks e 3.400 cartas da coleção",
                "Trazer 12 decks",
                "Trazer 3.400 cartas da coleção"
            ]
        );
    }

    #[test]
    fn what_the_file_lacks_is_not_offered() {
        let only_decks = ImportTotals {
            decks: 1,
            deck_copies: 1,
            ..ImportTotals::default()
        };
        assert_eq!(choices(&only_decks).len(), 1);
        assert_eq!(found(&only_decks), "O arquivo tem 1 deck (1 carta).");
        let nothing = ImportTotals::default();
        assert_eq!(choices(&nothing).len(), 1);
        assert_eq!(
            bring(&nothing, ImportChoice::Everything),
            "Trazer o que há no arquivo"
        );
    }

    #[test]
    fn the_same_collection_doubles() {
        let asked = BackupQuestion {
            is_here: overlap(1, 1_900, 3_300),
            ..asked()
        };
        let all = question(&asked, ImportChoice::Everything, day).warnings;
        assert!(
            all[0].starts_with("A coleção pode dobrar: o arquivo soma 3.300 cópias"),
            "{all:?}"
        );
        assert!(all[1].starts_with("1 deck do arquivo"), "{all:?}");
        // Só vale o que foi escolhido.
        assert_eq!(
            question(&asked, ImportChoice::Decks, day).warnings,
            all[1..]
        );
        assert_eq!(
            question(&asked, ImportChoice::Collection, day).warnings,
            all[..1]
        );
        let part = BackupQuestion {
            is_here: overlap(0, 10, 12),
            ..asked
        };
        let part = question(&part, ImportChoice::Everything, day).warnings;
        assert!(
            part[0].starts_with("Parte da coleção pode se repetir: o arquivo soma 12 cópias"),
            "{part:?}"
        );
    }

    #[test]
    fn the_first_backup_says_so() {
        let text = question(&asked(), ImportChoice::Everything, day);
        assert_eq!(text.warnings, Vec::<String>::new());
        assert_eq!(
            text.facts.last().map(String::as_str),
            Some("Nenhum backup entrou aqui antes.")
        );
    }

    #[test]
    fn unknown_is_never_zero() {
        let unknown = BackupQuestion {
            last_at: Some(7),
            came_before: None,
            same_content: Some(SameContent {
                at: 5,
                entered: None,
            }),
            ..asked()
        };
        let Question { warnings, facts } = question(&unknown, ImportChoice::Everything, day);
        assert_eq!(
            warnings,
            [
                "Um arquivo com este mesmo conteúdo já veio, em dia 5. Não se sabe o que entrou dele. Trazer de novo pode repetir a coleção e os decks, mesmo os que mudaram de nome aqui."
            ]
        );
        assert_eq!(
            facts[1..],
            [
                "O último backup entrou em dia 7. Não se sabe o que veio nele.",
                "Não se sabe quanto deste arquivo já tinha vindo em outros.",
            ]
        );
        assert!(facts.iter().all(|fact| !fact.contains(" 0 ")), "{facts:?}");
    }

    #[test]
    fn the_same_content_may_repeat_even_with_other_names() {
        // Nenhum nome se repete: os decks mudaram de nome aqui, ou foram apagados.
        let of = |entered, choice| {
            let same = BackupQuestion {
                last_at: Some(7),
                came_before: Some(overlap(12, 2_000, 3_400)),
                same_content: Some(SameContent {
                    at: 5,
                    entered: Some(entered),
                }),
                ..asked()
            };
            question(&same, choice, day)
        };
        let all = of(ImportChoice::Everything, ImportChoice::Everything);
        assert_eq!(
            all.warnings,
            [
                "Um arquivo com este mesmo conteúdo já entrou inteiro. A última vez foi em dia 5. Trazer de novo pode repetir a coleção e os decks, mesmo os que mudaram de nome aqui."
            ]
        );
        assert_eq!(
            all.facts.last().map(String::as_str),
            Some(
                "De outros backups já tinham vindo: 12 decks com nomes iguais aos deste arquivo e cartas da coleção que, neste arquivo, somam 3.400 cópias."
            )
        );
        let decks = of(ImportChoice::Decks, ImportChoice::Everything).warnings;
        assert!(
            decks[0].contains("já entraram só os decks") && !decks[0].contains("a coleção"),
            "{decks:?}"
        );
        // O que vem agora não é o que entrou.
        let other = of(ImportChoice::Collection, ImportChoice::Decks);
        assert_eq!(other.warnings, Vec::<String>::new());
        assert!(
            other.facts[1].contains("já entrou só a coleção"),
            "{:?}",
            other.facts
        );
    }

    #[test]
    fn what_entered_without_a_summary() {
        assert_eq!(
            entered_before(Some(&NEW), false, "dia 5"),
            "Este backup já tinha entrado, em dia 5: 12 decks (1.200 cartas) e 3.400 cartas da coleção. Nada foi gravado agora."
        );
        assert_eq!(
            entered_before(None, true, "dia 5"),
            "Seus dados entraram. O resumo se perdeu no caminho."
        );
        let nothing = ImportTotals::default();
        assert_eq!(
            entered_before(Some(&nothing), true, "dia 5"),
            "O arquivo entrou, mas não trouxe nenhum deck nem carta da coleção. O resumo se perdeu no caminho."
        );
        assert_eq!(
            entered_before(Some(&nothing), false, "dia 5"),
            "Este backup já tinha entrado, em dia 5, sem nenhum deck nem carta da coleção. Nada foi gravado agora."
        );
    }

    #[test]
    fn the_summary_says_what_changed() {
        let deck = |name: &str, from: Option<&str>| ImportedDeck {
            deck: DeckId(name.to_owned()),
            name: name.to_owned(),
            renamed_from: from.map(str::to_owned),
            lines: 1,
            copies: 60,
        };
        let summary = ImportSummary {
            decks: vec![deck("Burn (2)", Some("Burn")), deck("Elfos", None)],
            new_locations: 1,
            loose_tags: 1,
            notices: ImportNotices {
                finish_unknown: 9,
                automatic_tags: 1,
                wishlist: 2,
                ..ImportNotices::default()
            },
            ..ImportSummary::default()
        };
        assert_eq!(
            entered(&summary),
            [
                "Seus dados estão aqui: 2 decks (120 cartas).",
                "1 local criado."
            ]
        );
        assert_eq!(renamed(&summary), ["\"Burn\" entrou como \"Burn (2)\"."]);
        let notices = notices(&summary);
        assert_eq!(notices.len(), 4);
        assert_eq!(
            notices[1],
            "1 linha tinha etiquetas automáticas, que não vieram: só vêm as que você pôs à mão."
        );
        assert_eq!(
            notices[2],
            "1 etiqueta sua não tinha o nome no arquivo: ficou com um parecido, sem acentos."
        );
        assert_eq!(notices[3], "2 cartas da lista de desejos não vieram.");
        // Sem nada disso no arquivo, nada a dizer.
        let nothing = ImportSummary::default();
        assert_eq!(super::notices(&nothing), Vec::<String>::new());
    }

    #[test]
    fn each_line_left_out_has_its_reason() {
        let line = |name: &str, quantity, reason| {
            left_out(&LeftOut {
                place: ImportPlace::Deck("Burn".to_owned()),
                name: name.to_owned(),
                quantity,
                reason,
            })
        };
        assert_eq!(
            line("", Some(2), LeftOutReason::NoName),
            "2 Carta, no deck \"Burn\": sem nome."
        );
        assert_eq!(
            line("Opt", Some(-1), LeftOutReason::BadQuantity),
            "Opt, no deck \"Burn\": a quantidade -1 não serve."
        );
        assert_eq!(
            line("Opt", None, LeftOutReason::BadQuantity),
            "Opt, no deck \"Burn\": a quantidade não é um número."
        );
        assert_eq!(
            line(
                "Opt",
                Some(1),
                LeftOutReason::UnknownZone("banco".to_owned())
            ),
            "1 Opt, no deck \"Burn\": a parte do deck \"banco\" não existe aqui."
        );
    }

    #[test]
    fn a_lost_edition_keeps_set_and_number() {
        let mut line = LostEdition {
            place: ImportPlace::Collection,
            name: "Opt".to_owned(),
            set_code: "xln".to_owned(),
            number: Some("65".to_owned()),
            quantity: 3,
        };
        assert_eq!(
            lost_edition(&line),
            "3 Opt, na sua coleção: era da edição XLN, número 65."
        );
        line.number = None;
        assert_eq!(
            lost_edition(&line),
            "3 Opt, na sua coleção: era da edição XLN."
        );
    }
}
