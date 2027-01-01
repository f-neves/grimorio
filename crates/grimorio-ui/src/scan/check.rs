//! "Para conferir": as cartas que não entraram sozinhas, juntas pelo que falta dizer de cada uma.
//! Nada aqui entra sem um toque.

use grimorio_core::{batch::AskWhat, csv::CardFinish, scan::Print};
use leptos::prelude::*;

use super::{
    CardState, Entered, Out,
    batch::{Answer, Doubt, ENGLISH, Entry},
    question::{LIKELY, lang_note, options, picture},
    steady::{Act, aim, aim_at, moved, steady, steady_button},
    view::{
        Desk, alias, code, detail, failed, finish_name, header, lang_name, name_of, undo_button,
        year,
    },
};
use crate::collection_list::counted;

const DOUBTS: [Doubt; 7] = [
    Doubt::Lang,
    Doubt::Finish,
    Doubt::Proxy,
    Doubt::Edition,
    Doubt::Copies,
    Doubt::Line,
    Doubt::Unread,
];

/// Quantas opções cabem na linha. O resto está em "Ver todas".
const AT_HAND: usize = 3;

fn title(doubt: Doubt) -> &'static str {
    match doubt {
        Doubt::Lang => "Falta o idioma",
        Doubt::Finish => "Comum ou foil?",
        Doubt::Proxy => "Proxy ou original?",
        Doubt::Edition => "Falta a edição",
        Doubt::Copies => "Outra cópia ou a mesma?",
        Doubt::Line => "Mexidas na coleção",
        Doubt::Unread => "Não li o nome",
    }
}

/// Com a primeira letra maiúscula.
pub(super) fn capital(text: &str) -> String {
    let mut letters = text.chars();
    let first = letters.next().map(char::to_uppercase);
    first.into_iter().flatten().chain(letters).collect()
}

/// Um botão desta carta. O cheio é o palpite.
fn button(desk: Desk, entry: &Entry, label: String, act: Act, is_guess: bool) -> AnyView {
    let offer = Some(aim_at(entry, act));
    let offer = Memo::new(move |_| offer.clone());
    let spoken = Signal::stored(Some(format!("{label}, {}", name_of(entry))));
    let class = if is_guess {
        "button primary"
    } else {
        "button outline"
    };
    steady(class, offer, spoken, desk.run(), label.into_any())
}

/// As respostas que cabem na linha.
fn answers(desk: Desk, entry: &Entry, doubt: Doubt, choices: &[Entered]) -> Vec<AnyView> {
    let one = |label: String, act| button(desk, entry, label, act, false);
    let see = |label: &str| one(label.to_owned(), Act::Answer);
    let hunt = || one(Act::Hunt.label().to_owned(), Act::Hunt);
    match doubt {
        Doubt::Lang => {
            let langs = choices.iter().filter_map(|choice| choice.lang.clone());
            langs
                .map(|lang| one(capital(lang_name(&lang)), Act::IsLang(lang)))
                .collect()
        }
        Doubt::Finish => {
            let each = choices.iter().map(|choice| {
                let label = capital(finish_name(choice.finish));
                one(label, Act::PickFinish(Box::new(choice.clone())))
            });
            each.collect()
        }
        Doubt::Proxy => {
            let each = [Act::IsProxy(true), Act::IsProxy(false)].into_iter();
            each.map(|act| one(act.label().to_owned(), act)).collect()
        }
        Doubt::Edition => match choices {
            [] if entry.name.is_some() => vec![see("Ver as edições"), hunt()],
            [] => vec![hunt()],
            [only] => {
                let label = code(&only.print);
                let label = format!("{label} · {}", year(&only.print));
                let is_likely = entry.is_first_likely(choices);
                let label = if is_likely {
                    format!("{LIKELY}: {label}")
                } else {
                    label
                };
                let act = Act::Pick(Box::new(only.clone()));
                let pick = button(desk, entry, label, act, is_likely);
                vec![pick, see("Outra edição")]
            }
            _ => vec![see("Ver todas")],
        },
        Doubt::Copies => {
            let seen = desk.batch.read_untracked().copies_asked(entry.no);
            let Some(seen) = seen.map(|asked| asked.seen) else {
                return Vec::new();
            };
            let times = u32::try_from(seen.len()).unwrap_or(u32::MAX);
            if times == 1 {
                vec![
                    one("Outra cópia".to_owned(), Act::Copies(seen.clone(), 1)),
                    one("A mesma".to_owned(), Act::Copies(seen, 0)),
                ]
            } else {
                let label = format!("São {times} cópias");
                vec![one(label, Act::Copies(seen, times)), see("Outro número")]
            }
        }
        Doubt::Line => vec![see("Responder")],
        Doubt::Unread => vec![hunt(), one(Act::Cancel.label().to_owned(), Act::Cancel)],
    }
}

/// O que já se sabe dela, sem o que falta.
fn known(entry: &Entry, doubt: Doubt, choices: &[Entered]) -> String {
    let own = entry.state.as_ref().and_then(CardState::entered);
    let Some(entered) = own.or(choices.first()) else {
        return String::new();
    };
    if own.is_none() && choices.iter().any(|one| one.print != entered.print) {
        let more = if entry.has_more() { "mais de " } else { "" };
        return capital(&format!("{more}{} edições possíveis", choices.len()));
    }
    match doubt {
        Doubt::Lang => detail(&Entered {
            lang: None,
            ..entered.clone()
        }),
        Doubt::Finish => {
            let langs = choices.iter().map(|one| one.lang.as_deref());
            let lang = langs.flatten().next().unwrap_or(ENGLISH);
            let lang = entry.likely_lang().map(|_| lang_name(lang));
            let print = &entered.print;
            let parts = [
                Some(code(print)),
                Some(year(print).to_owned()),
                lang.map(str::to_owned),
            ];
            parts.into_iter().flatten().collect::<Vec<_>>().join(" · ")
        }
        _ => detail(entered),
    }
}

fn line(desk: Desk, doubt: Doubt, entry: &Entry) -> AnyView {
    let no = entry.no;
    let choices = entry
        .question()
        .map_or_default(|question| entry.choices(question));
    let own = entry.state.as_ref().and_then(CardState::entered);
    let prints: Vec<&Print> = choices.iter().map(|one| &one.print).collect();
    let is_many = doubt == Doubt::Edition && choices.len() > 1;
    let print = own.map(|own| &own.print).or(prints.first().copied());
    let print = print.filter(|_| !is_many);
    let image = view! { <span class="scan-thumb">{print.and_then(picture)}</span> };
    // A imagem abre a pergunta inteira, com as edições grandes. Sem o que abrir, é só imagem.
    let image = if entry.asks() && !is_many {
        let offer = Some(aim_at(entry, Act::Answer));
        let offer = Memo::new(move |_| offer.clone());
        let spoken = Signal::stored(Some(format!("Ver {} de perto", name_of(entry))));
        steady("scan-open-one", offer, spoken, desk.run(), image.into_any())
    } else if is_many {
        ().into_any()
    } else {
        image.into_any()
    };
    let is_token = entry
        .question()
        .is_some_and(|question| question.asked == AskWhat::Token);
    let token = is_token.then(|| {
        let act = Act::Drop(Out::Token);
        button(desk, entry, act.label().to_owned(), act, false)
    });
    let is_inside = doubt == Doubt::Copies && entry.has_copy();
    let inside = is_inside.then(|| view! { <p>"Já entrou. Se for a mesma carta, eu a tiro."</p> });
    let answers = answers(desk, entry, doubt, &choices);
    let known = known(entry, doubt, &choices);
    let other = (doubt == Doubt::Edition).then(|| lang_note(entry, &choices));
    let other = other.flatten().map(|note| view! { <p>{note}</p> });
    let failed = failed(entry, desk.access).map(|text| view! { <p>{text}</p> });
    let is_likely = entry.is_first_likely(&choices);
    let first: Vec<_> = choices.into_iter().take(AT_HAND).collect();
    let tiles = is_many.then(|| {
        options(
            desk,
            no,
            first,
            entry.is_name_unread() || entry.name.is_none(),
            is_likely,
            true,
        )
    });
    view! {
        <div class="scan-check">
            {image}
            <div>
                <h3>{name_of(entry)}</h3>
                {alias(entry).map(|alias| view! { <p>{alias}</p> })}
                <p>{known}</p>
                {inside}
                {other}
                {entry.proxy_note().map(|note| view! { <p>{note}</p> })}
                {failed}
                {tiles}
                <div class="scan-pair">{answers} {token}</div>
            </div>
        </div>
    }
    .into_any()
}

/// As respostas que servem ao grupo inteiro.
fn for_all(desk: Desk, doubt: Doubt, nos: Memo<Vec<u32>>) -> impl IntoView {
    let each: Vec<(String, Answer)> = match doubt {
        Doubt::Lang => ["en", "pt"]
            .map(|lang| {
                (
                    format!("Todas em {}", lang_name(lang)),
                    Answer::Lang(lang.to_owned()),
                )
            })
            .into(),
        Doubt::Finish => vec![
            (
                "Todas comuns".to_owned(),
                Answer::Finish(CardFinish::Nonfoil),
            ),
            ("Todas foil".to_owned(), Answer::Finish(CardFinish::Foil)),
        ],
        Doubt::Copies => vec![("Todas são outras cópias".to_owned(), Answer::Copies)],
        _ => Vec::new(),
    };
    let is_here = Memo::new(move |_| nos.read().len() > 1);
    let buttons = move || {
        let each = each.iter().cloned().map(|(label, answer)| {
            let offer = Memo::new(move |_| {
                let those = desk.batch.read().that_accept(&nos.read(), &answer);
                (!those.is_empty()).then(|| aim(0, Act::AnswerAll(those, answer.clone())))
            });
            let count = move || match &offer.read().as_ref()?.act {
                Act::AnswerAll(those, _) => Some(format!("{label} ({})", those.len())),
                _ => None,
            };
            let none = Signal::stored(None);
            steady("button outline", offer, none, desk.run(), count.into_any())
        });
        each.collect_view()
    };
    move || {
        let buttons = is_here.get().then(&buttons);
        buttons.map(|buttons| view! { <div class="scan-pair">{buttons}</div> })
    }
}

fn section(desk: Desk, doubt: Doubt) -> AnyView {
    let nos = Memo::new(move |_| {
        let waiting = desk.batch.read().waiting();
        let own = waiting.into_iter().filter(|(one, _)| *one == doubt);
        own.map(|(_, no)| no).collect::<Vec<_>>()
    });
    Effect::new(move |_| {
        // O que se respondeu sai, e o de baixo sobe.
        nos.track();
        moved();
    });
    let is_empty = Memo::new(move |_| nos.read().is_empty());
    let row = move |no: u32| {
        let entry = Memo::new(move |_| desk.batch.read().get(no).cloned());
        // As que se respondem com ela mudam sem ela mudar.
        let seen = Memo::new(move |_| desk.batch.read().seen(no));
        view! {
            <li>
                {move || {
                    seen.track();
                    let entry = entry.read();
                    let entry = entry.as_ref().filter(|entry| entry.missing() == Some(doubt))?;
                    Some(line(desk, doubt, entry))
                }}
            </li>
        }
    };
    let inside = move || {
        (!is_empty.get()).then(|| {
            view! {
                <section>
                    <h2>{title(doubt)} " · " {move || nos.read().len()}</h2>
                    {for_all(desk, doubt, nos)}
                    <ul class="scan-lines">
                        <For each=move || nos.get() key=|no| *no children=row/>
                    </ul>
                </section>
            }
        })
    };
    // Sem o tipo inteiro: ele se repetiria por dentro de cada tela.
    inside.into_any()
}

pub(super) fn check(desk: Desk) -> impl IntoView {
    let count = Memo::new(move |_| desk.batch.read().waiting().len());
    let title = Signal::derive(move || format!("Para conferir · {}", count.get()));
    let text = move || {
        if let Some(text) = desk.answered.get() {
            return text;
        }
        if count.get() == 0 {
            "Nada para conferir."
        } else if desk.is_rehearsal() {
            "Um toque responde. O que falta aqui não conta na leva."
        } else {
            "Um toque responde. O que falta aqui não vai para a coleção."
        }
        .to_owned()
    };
    let resume = Memo::new(move |_| {
        let is_open = desk.batch.read().can_start() && !desk.batch.read().is_ending();
        is_open.then(|| aim(0, Act::Resume))
    });
    view! {
        {header(title)}
        <div class="scan-list">
            <p class="unseen scan-title" tabindex="-1">
                {title}
            </p>
            <p class="scan-place" role="status">
                {text}
            </p>
            {DOUBTS.map(|doubt| section(desk, doubt)).into_iter().collect_view()}
        </div>
        <div class="scan-foot">
            {undo_button(desk)}
            {steady_button("button primary", resume, Signal::stored(None), desk.run())}
        </div>
    }
}

/// "2 cartas respondidas."
pub(super) fn answered(count: usize) -> String {
    let count = u64::try_from(count).unwrap_or_default();
    let cards = counted(count, "carta respondida", "cartas respondidas");
    format!("{cards}. Desfazer volta todas.")
}
