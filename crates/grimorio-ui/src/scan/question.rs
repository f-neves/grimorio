//! A pergunta que está na tela. Ela fica parada até a pessoa responder, e a câmera segue lendo.

use grimorio_core::{
    batch::AskWhat,
    csv::CardFinish,
    scan::{Print, PrintKind},
};
use leptos::prelude::*;

use super::{
    Entered, Out, Question,
    batch::{
        Block, Copies, ENGLISH, Entry, Seen, copy_counts, every_finish, is_of, other_finishes,
    },
    card::printed_name,
    catalog::clock_note,
    hunt::hunt,
    steady::{Act, aim, moved, steady, steady_button},
    view::{Desk, alias, code, detail, failed, finish_name, lang_name, whose, year},
};
use crate::images::{SMALL, card_image};

/// Todas as edições de uma carta, pedidas ao índice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Wide {
    pub(super) no: u32,
    /// O nome em inglês.
    pub(super) name: String,
    /// `None` enquanto se procura. O erro já vem escrito.
    pub(super) found: Option<Result<Vec<Print>, String>>,
    /// A edição para a qual se corrige, se falta dizer o acabamento.
    pub(super) picked: Option<Box<Entered>>,
}

/// O que se pergunta agora.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Shown {
    pub(super) no: u32,
    name: Option<String>,
    what: What,
}

#[derive(Clone, Debug, PartialEq)]
enum What {
    /// Com as que ela pode ser outra vez, se pode.
    Ask(Question, Option<Seen>),
    Copies(Box<Copies>),
    /// Com as cópias que se querem. Com zero, o que se quer é tirar.
    Block(Block, u32),
    /// Com o idioma lido, que passa para a edição escolhida, e o que já entrou.
    Wide(Wide, Option<String>, Option<Box<Entered>>),
    /// A busca pelo nome.
    Hunt,
    /// A carta mudou com as edições ou a busca abertas: o que se escolhesse era para a de antes.
    Changed,
}

pub(super) fn shown(desk: Desk) -> Memo<Option<Shown>> {
    Memo::new(move |_| {
        let batch = desk.batch.read();
        if let Some(no) = desk.changed_under(&batch) {
            return Some(Shown {
                no,
                name: batch.get(no)?.name.clone(),
                what: What::Changed,
            });
        }
        if let Some(wide) = desk.wide.get() {
            let entry = batch.get(wide.no)?;
            // O da carta, e não o da edição de antes, que pode não existir nele.
            let lang = entry.likely_lang();
            return Some(Shown {
                no: wide.no,
                name: Some(wide.name.clone()),
                what: What::Wide(wide, lang, entry.entered().cloned().map(Box::new)),
            });
        }
        if let Some(no) = desk.hunting.get() {
            return Some(Shown {
                no,
                name: None,
                what: What::Hunt,
            });
        }
        let asking = desk.asked.get()?;
        if let Some(copies) = batch.copies_asked(asking) {
            // A primeira das que se respondem juntas dá o nome à pergunta.
            let entry = batch.get(copies.seen.first()?.no)?;
            return Some(Shown {
                no: entry.no,
                name: entry.name.clone(),
                what: What::Copies(Box::new(copies)),
            });
        }
        let entry = batch.get(asking)?;
        let what = match (&entry.block, entry.question()) {
            (Some(block), _) => What::Block(block.clone(), entry.copies),
            (None, question) => {
                let question = question?.clone();
                let repeated = batch.repeated(entry.no);
                What::Ask(question, repeated)
            }
        };
        Some(Shown {
            no: entry.no,
            name: entry.name.clone(),
            what,
        })
    })
}

/// Um botão da pergunta. Ele vive o que ela vive.
fn button(desk: Desk, no: u32, act: Act, label: Option<String>) -> AnyView {
    let offer = Memo::new(move |_| Some(aim(no, act.clone())));
    match label {
        Some(label) => steady(
            "button outline",
            offer,
            Signal::stored(None),
            desk.run(),
            label.into_any(),
        ),
        None => steady_button("button outline", offer, Signal::stored(None), desk.run()),
    }
}

/// Dizer que é proxy, antes de responder. O resto da pergunta não sai do lugar.
fn proxy(desk: Desk, no: u32) -> AnyView {
    let offer = Memo::new(move |_| {
        let batch = desk.batch.read();
        let entry = batch.get(no)?;
        Some(aim(no, Act::Proxy(!entry.is_proxy())))
    });
    steady_button("button outline", offer, Signal::stored(None), desk.run())
}

/// "A 12ª desta leva, depois de Ponte Antiga."
fn place(desk: Desk, no: u32) -> impl IntoView {
    let text = move || {
        let batch = desk.batch.read();
        let (place, before) = batch.place(no)?;
        Some(match before {
            Some(before) => format!("A {place}ª desta leva, depois de {before}."),
            None => format!("A {place}ª desta leva."),
        })
    };
    // A pergunta que não ficou guardada some se o aplicativo fechar.
    let trouble = Memo::new(move |_| {
        let batch = desk.batch.read();
        let entry = batch.get(no)?;
        failed(entry, desk.access)
    });
    Effect::new(move |_| {
        // O aviso empurra os botões.
        trouble.track();
        moved();
    });
    view! {
        <p class="scan-place">{text}</p>
        <p>{trouble}</p>
    }
}

fn frame(
    desk: Desk,
    no: u32,
    title: String,
    text: AnyView,
    options: AnyView,
    buttons: Vec<AnyView>,
) -> AnyView {
    let batch = desk.batch.read_untracked();
    let entry = batch.get(no);
    let printed = entry.and_then(Entry::printed);
    let is_titled = printed.is_some_and(|printed| title.contains(printed));
    let other_name = entry.filter(|_| is_titled).and_then(alias);
    drop(batch);
    view! {
        <div class="scan-question">
            {whose(desk, Some(no))}
            <h2 class="scan-title" tabindex="-1" aria-describedby="scan-whose">
                {title}
            </h2>
            {other_name.map(|name| view! { <p class="scan-alias">{name}</p> })}
            {text}
            {options}
            <div class="scan-acts">{buttons}</div>
        </div>
    }
    .into_any()
}

pub(super) fn question(desk: Desk, shown: Shown) -> AnyView {
    let Shown { no, name, what } = shown;
    // Das edições todas, e na busca, vale o nome de sempre.
    let is_common = matches!(what, What::Wide(..) | What::Hunt);
    let batch = desk.batch.read_untracked();
    let printed = batch
        .get(no)
        .filter(|_| !is_common)
        .and_then(Entry::printed);
    let name = printed.map(str::to_owned).or(name);
    drop(batch);
    match what {
        What::Hunt => hunt(desk, no),
        What::Changed => changed(desk, no, name),
        What::Copies(copies) => again(desk, no, name, &copies),
        What::Block(block, copies) => blocked(desk, no, name, &block, copies),
        What::Wide(wide, lang, entered) => every_print(desk, name, wide, lang, entered.as_deref()),
        What::Ask(asked, repeated) => match asked.asked {
            AskWhat::Finish => finish(desk, no, name, &asked),
            AskWhat::Lang => which_lang(desk, no, name, &asked),
            AskWhat::Proxy => is_proxy(desk, no, name, &asked),
            AskWhat::Edition | AskWhat::Token => {
                edition(desk, no, name.as_deref(), &asked, repeated)
            }
        },
    }
}

fn named(name: Option<String>) -> String {
    name.unwrap_or_else(|| "Carta sem nome lido".to_owned())
}

/// A linha da coleção de onde tirar foi mexida por fora da leva.
fn blocked(desk: Desk, no: u32, name: Option<String>, block: &Block, copies: u32) -> AnyView {
    let is_fix = copies > 0;
    let name = named(name);
    let text = match block {
        Block::Touched(line) => format!(
            "Você mudou as cópias dela na coleção, e agora são {}. A desta leva pode já não estar entre elas.",
            line.quantity
        ),
        Block::Gone if is_fix => format!(
            "As cópias dela já não estão na coleção. Posso pôr {copies} como nova{}, do jeito que você pediu agora.",
            if copies == 1 { "" } else { "s" }
        ),
        Block::Gone => {
            "As cópias dela já não estão na coleção. Posso só acertar a leva.".to_owned()
        }
        Block::PlaceLost => {
            "O local desta leva foi excluído. Nenhuma carta entra até você escolher outro."
                .to_owned()
        }
    };
    let is_lost = *block == Block::PlaceLost;
    let mut buttons = Vec::new();
    if let Some(seen) = block.seen() {
        let label = match (block, is_fix) {
            (Block::Gone, true) => Some("Pôr de novo"),
            (Block::Gone, false) => Some("Acertar a leva"),
            (_, true) => Some("Corrigir assim mesmo"),
            _ => None,
        };
        let label = label.map(str::to_owned);
        buttons.push(button(desk, no, Act::TakeAnyway(seen), label));
        buttons.push(button(desk, no, Act::LeaveIt, None));
    } else {
        buttons.push(button(desk, no, Act::OpenTerms, None));
    }
    let title = if is_lost {
        format!("{name} está sem lugar")
    } else {
        format!("{name}: mexida na coleção")
    };
    frame(
        desk,
        no,
        title,
        view! { <p>{text}</p> }.into_any(),
        ().into_any(),
        buttons,
    )
}

fn changed(desk: Desk, no: u32, name: Option<String>) -> AnyView {
    let text = view! { <p>"O que se sabe dela mudou enquanto você escolhia. Volte e veja como ela está agora."</p> };
    let title = format!("{} mudou", named(name));
    let buttons = vec![button(desk, no, Act::Back, None)];
    frame(desk, no, title, text.into_any(), ().into_any(), buttons)
}

fn again(desk: Desk, no: u32, name: Option<String>, asked: &Copies) -> AnyView {
    let Copies {
        seen,
        entered,
        is_repeated,
        is_inside,
    } = asked;
    let times = u32::try_from(seen.len()).unwrap_or(u32::MAX);
    let name = named(name);
    if !is_repeated && times == 1 {
        return first(desk, no, &name, asked);
    }
    let (title, ask) = if !is_repeated {
        (format!("Vi {name} {times} vezes."), "Quantas cópias são?")
    } else if times == 1 {
        (format!("Vi {name} outra vez."), "É outra cópia?")
    } else {
        (
            format!("Vi {name} mais {times} vezes."),
            "Quantas são outra cópia?",
        )
    };
    let label = |copies| {
        let label = match copies {
            1 if times == 1 && *is_inside => "É outra cópia".to_owned(),
            _ if times == 1 => Act::Copies(seen.clone(), copies).label().to_owned(),
            0 => "Nenhuma".to_owned(),
            copies => format!("{copies}"),
        };
        // As que se somaram à mão saem com a leitura.
        Some(match (asked.taken(copies), copies) {
            (0 | 1, _) => label,
            (taken, 0) => format!("{label}: tirar as {taken}"),
            (taken, _) => format!("{label}, e tirar {taken}"),
        })
    };
    let counts = copy_counts(times).into_iter();
    let buttons =
        counts.map(|copies| button(desk, no, Act::Copies(seen.clone(), copies), label(copies)));
    let buttons = buttons.chain([back(desk, no)]).collect();
    let place_note = is_inside.then(|| {
        let note = match asked.taken(0) {
            0 | 1 => "Já está na coleção. Se for a mesma carta, eu a tiro.".to_owned(),
            copies => {
                format!("Já pus {copies} cópias na coleção. Se for a mesma carta, eu as tiro.")
            }
        };
        view! { <p>{note}</p> }
    });
    let text = view! {
        <p>{detail(entered)}</p>
        {place_note}
        <p>{ask}</p>
        {place(desk, no)}
    };
    with_note(
        desk,
        no,
        frame(desk, no, title, text.into_any(), ().into_any(), buttons),
    )
}

/// Perguntava se era a de antes, e a de antes não está mais na leva.
fn first(desk: Desk, no: u32, name: &str, asked: &Copies) -> AnyView {
    let label = |copies| match copies {
        0 => "Nenhuma".to_owned(),
        copies => format!("Somar {copies}"),
    };
    let counts = copy_counts(1).into_iter();
    let buttons = counts.map(|copies| {
        button(
            desk,
            no,
            Act::Copies(asked.seen.clone(), copies),
            Some(label(copies)),
        )
    });
    let buttons = buttons.chain([back(desk, no)]).collect();
    let text = view! {
        <p>"Esta ainda não foi gravada. Somo uma cópia? Se for a mesma carta de antes, toque em Nenhuma."</p>
        {place(desk, no)}
    };
    let title = format!("Vi {name}, {}.", code(&asked.entered.print));
    with_note(
        desk,
        no,
        frame(desk, no, title, text.into_any(), ().into_any(), buttons),
    )
}

/// Um botão para cada acabamento.
fn finish_buttons(desk: Desk, no: u32, choices: Vec<Entered>) -> Vec<AnyView> {
    let buttons = choices.into_iter().map(|entered| {
        let label = match entered.finish {
            CardFinish::Nonfoil => "Comum",
            CardFinish::Foil => "Foil",
            CardFinish::Etched => "Etched",
        };
        button(
            desk,
            no,
            Act::PickFinish(Box::new(entered)),
            Some(label.to_owned()),
        )
    });
    buttons.collect()
}

/// Corrigir para uma edição que não diz sozinha o acabamento. A carta fica como está até a resposta.
fn finish_of(desk: Desk, no: u32, name: Option<String>, picked: &Entered) -> AnyView {
    let printed = printed_name(&picked.print).map(str::to_owned);
    let title = format!("{}, {}", named(printed.or(name)), code(&picked.print));
    let mut buttons = finish_buttons(desk, no, every_finish(picked));
    buttons.push(button(desk, no, Act::Widen, None));
    buttons.push(button(desk, no, Act::Back, None));
    let text = view! { <p>"Esta edição tem mais de um acabamento. Qual é o seu?"</p> };
    frame(desk, no, title, text.into_any(), ().into_any(), buttons)
}

fn finish(desk: Desk, no: u32, name: Option<String>, asked: &Question) -> AnyView {
    let choices = desk.choices(no, asked);
    let print = choices.first().map(|entered| code(&entered.print));
    let title = format!("{}, {}", named(name), print.unwrap_or_default());
    // O que ainda não se sabe, pergunta-se depois.
    let lang = asked.lang.as_ref().and(choices.first());
    let lang = lang.and_then(|one| one.lang.as_deref());
    let lang = lang.map(|lang| format!("Idioma: {}.", lang_name(lang)));
    let lang = in_english(asked, &choices).or(lang);
    let lang = lang.map(|lang| view! { <p>{lang}</p> });
    let mut buttons = finish_buttons(desk, no, choices);
    buttons.push(proxy(desk, no));
    buttons.push(button(desk, no, Act::Widen, None));
    buttons.push(button(
        desk,
        no,
        Act::Hunt,
        Some("É outra carta".to_owned()),
    ));
    buttons.extend(postpone(desk, no));
    let text = view! {
        {lang}
        <p>"O número é o mesmo na comum e na foil. Qual é a sua?"</p>
        {place(desk, no)}
    };
    with_note(
        desk,
        no,
        frame(desk, no, title, text.into_any(), ().into_any(), buttons),
    )
}

/// "inglês ou português".
fn either(langs: &[String]) -> String {
    let langs: Vec<_> = langs.iter().map(|lang| lang_name(lang)).collect();
    langs.join(" ou ")
}

/// A edição e o acabamento já se sabem, e nada na carta diz o idioma.
fn which_lang(desk: Desk, no: u32, name: Option<String>, asked: &Question) -> AnyView {
    let choices = desk.choices(no, asked);
    let langs = asked.prints.first().map_or_default(|print| {
        let batch = desk.batch.read_untracked();
        batch
            .get(no)
            .map_or_default(|entry| entry.open_langs(print))
    });
    let known = |lang: &str| choices.iter().any(|one| one.lang.as_deref() == Some(lang));
    let mut buttons: Vec<_> = langs
        .iter()
        .filter(|lang| known(lang))
        .map(|lang| {
            let mut letters = lang_name(lang).chars();
            let first = letters.next().map(char::to_uppercase);
            let label = first.into_iter().flatten().chain(letters).collect();
            button(desk, no, Act::IsLang(lang.clone()), Some(label))
        })
        .collect();
    let unknown: Vec<_> = langs.iter().filter(|lang| !known(lang)).cloned().collect();
    let unknown = (!unknown.is_empty()).then(|| {
        let text = format!(
            "Não a conheço em {}, e nele não há como gravar.",
            either(&unknown)
        );
        view! { <p>{text}</p> }
    });
    let what = choices.into_iter().next().map(|entered| {
        let entered = Entered {
            lang: None,
            ..entered
        };
        view! { <p>{detail(&entered)}</p> }
    });
    buttons.push(proxy(desk, no));
    buttons.push(button(desk, no, Act::Widen, None));
    buttons.push(button(
        desk,
        no,
        Act::Hunt,
        Some("É outra carta".to_owned()),
    ));
    buttons.extend(postpone(desk, no));
    let text = view! {
        {what}
        {unknown}
        {place(desk, no)}
    };
    let title = format!("{}: {}?", named(name), either(&langs));
    with_note(
        desk,
        no,
        frame(desk, no, title, text.into_any(), ().into_any(), buttons),
    )
}

/// A edição e o acabamento já se sabem.
fn is_proxy(desk: Desk, no: u32, name: Option<String>, asked: &Question) -> AnyView {
    let entered = desk.choices(no, asked).into_iter().next();
    let entered = entered.map(|entered| {
        let entered = Entered {
            proxy: false,
            ..entered
        };
        view! { <p>{detail(&entered)}</p> }
    });
    let mut buttons = vec![
        button(desk, no, Act::IsProxy(true), None),
        button(desk, no, Act::IsProxy(false), None),
        button(desk, no, Act::Widen, None),
        button(desk, no, Act::Hunt, Some("É outra carta".to_owned())),
    ];
    buttons.extend(postpone(desk, no));
    let text = view! {
        {entered}
        {place(desk, no)}
    };
    let title = format!("{}: proxy ou original?", named(name));
    with_note(
        desk,
        no,
        frame(desk, no, title, text.into_any(), ().into_any(), buttons),
    )
}

/// O que o leitor viu de proxy, por baixo de tudo: pode chegar com a pergunta aberta, e os botões
/// não andam.
fn with_note(desk: Desk, no: u32, question: AnyView) -> AnyView {
    view! {
        {question}
        <p class="scan-why">{move || desk.batch.read().get(no)?.proxy_note()}</p>
    }
    .into_any()
}

/// Volta para as outras. A pergunta continua esperando.
fn back(desk: Desk, no: u32) -> AnyView {
    button(desk, no, Act::Back, None)
}

/// Deixar a carta de fora, ou sem resposta.
fn postpone(desk: Desk, no: u32) -> [AnyView; 2] {
    [button(desk, no, Act::Cancel, None), back(desk, no)]
}

fn edition(
    desk: Desk,
    no: u32,
    name: Option<&str>,
    asked: &Question,
    repeated: Option<Seen>,
) -> AnyView {
    let choices = desk.choices(no, asked);
    // As opções vêm só do rodapé, que pode ser mal lido.
    let batch = desk.batch.read_untracked();
    let entry = batch.get(no);
    let is_unread = entry.is_some_and(Entry::is_name_unread);
    let is_likely = entry.is_some_and(|entry| entry.is_first_likely(&choices));
    let has_more = entry.is_some_and(Entry::has_more);
    let note = entry.and_then(|entry| lang_note(entry, &choices));
    drop(batch);
    let is_known = name.is_some() && !is_unread;
    let title = match (name, choices.is_empty()) {
        (_, true) if is_unread => "Não li o nome".to_owned(),
        (_, false) if is_unread && choices.len() == 1 => "Não li o nome. É esta?".to_owned(),
        (_, false) if is_unread => "Não li o nome. É uma destas?".to_owned(),
        (Some(name), false) if choices.len() == 1 => format!("{name}: é esta?"),
        (Some(name), false) => format!("{name}: qual destas?"),
        (Some(name), true) => format!("{name}: de que edição?"),
        (None, false) => "Não sei que carta é. É uma destas?".to_owned(),
        (None, true) => "Não sei que carta é".to_owned(),
    };
    let mut buttons = Vec::new();
    let hunt = button(desk, no, Act::Hunt, Some("É outra carta".to_owned()));
    // Sem o nome certo, pode não ser nenhuma das opções: a saída vem antes delas.
    let (hunt, way_out) = if is_known {
        (Some(hunt), None)
    } else {
        (None, Some(view! { <div class="scan-acts">{hunt}</div> }))
    };
    // Sem nome nenhum, não há de que carta procurar as edições.
    if name.is_some() {
        buttons.push(button(
            desk,
            no,
            Act::Widen,
            choices.is_empty().then(|| "Ver as edições".to_owned()),
        ));
    }
    buttons.extend(hunt);
    if asked.asked == AskWhat::Token {
        buttons.push(button(desk, no, Act::Drop(Out::Token), None));
    }
    if let Some(seen) = repeated {
        let label = Some("É a mesma carta".to_owned());
        buttons.push(button(desk, no, Act::Copies(seen, 0), label));
    }
    buttons.extend(postpone(desk, no));
    let note = note.map(|note| view! { <p>{note}</p> });
    // O botão vem depois da lista, que com oito não cabe na tela.
    let more = has_more && is_known && !choices.is_empty();
    let more = more.then(|| view! { <p>"Há outras: depois destas, em \"Outra edição\"."</p> });
    let text = view! { {note} {more} {way_out} };
    // De uma só, o motivo está por baixo da pergunta.
    let has_notes = asked.prints.len() > 1;
    // As opções vêm antes: com a letra grande, pouco se vê sem rolar.
    let options = view! {
        {options(desk, no, choices, !is_known, is_likely, has_notes)}
        <div class="scan-acts">{proxy(desk, no)}</div>
        {place(desk, no)}
        {move || clock_note(desk).map(|note| view! { <p class="scan-place">{note}</p> })}
    };
    with_note(
        desk,
        no,
        frame(
            desk,
            no,
            title,
            text.into_any(),
            options.into_any(),
            buttons,
        ),
    )
}

fn every_print(
    desk: Desk,
    name: Option<String>,
    wide: Wide,
    lang: Option<String>,
    entered: Option<&Entered>,
) -> AnyView {
    let Wide {
        no, found, picked, ..
    } = wide;
    if let Some(picked) = picked {
        return finish_of(desk, no, name, &picked);
    }
    // A do título pode ser outra carta, e aí nada da de antes serve.
    let entered = entered.filter(|entered| is_of(entered, name.as_deref()));
    let title = format!("{}: todas as edições", named(name));
    let mut buttons = vec![button(desk, no, Act::Back, None)];
    let finish = entered.map(|entered| entered.finish);
    // A edição está certa, e o acabamento não.
    let others = entered.map_or_default(other_finishes);
    buttons.extend(others.into_iter().map(|other| {
        let label = format!("É {}", finish_name(other.finish));
        button(desk, no, Act::PickFinish(Box::new(other)), Some(label))
    }));
    buttons.push(button(
        desk,
        no,
        Act::Hunt,
        Some("É outra carta".to_owned()),
    ));
    let (text, options) = match found {
        None => ("Procurando…".to_owned(), ().into_any()),
        Some(Err(why)) => {
            buttons.insert(
                0,
                button(desk, no, Act::Widen, Some("Tentar de novo".to_owned())),
            );
            (format!("Não consegui ler as edições. {why}"), ().into_any())
        }
        Some(Ok(prints)) if prints.is_empty() => (
            "Não achei nenhuma edição dela na lista deste aparelho.".to_owned(),
            ().into_any(),
        ),
        Some(Ok(prints)) => {
            let asked = Question {
                asked: AskWhat::Edition,
                prints,
                lang,
                finish: None,
            };
            let mut choices = desk.choices(no, &asked);
            // Trocar a edição não troca o acabamento, se a outra também saiu nele.
            for choice in &mut choices {
                if let Some(finish) = finish
                    && choice.print.finishes.contains(&finish)
                {
                    choice.finish = finish;
                }
            }
            let note = if choices.is_empty() {
                Some(
                    "Ela existe na lista deste aparelho, mas sem o que preciso para gravar."
                        .to_owned(),
                )
            } else {
                in_english(&asked, &choices)
            };
            (
                note.unwrap_or_else(|| "Toque na sua.".to_owned()),
                options(desk, no, choices, false, false, true),
            )
        }
    };
    // "Voltar" vem antes: a lista pode ter centenas.
    let text = view! {
        <div class="scan-acts">{buttons}</div>
        <p role="status">{text}</p>
    };
    frame(desk, no, title, text.into_any(), options, Vec::new())
}

/// O aviso da edição que não consta no idioma que se leu na carta.
pub(super) fn lang_note(entry: &Entry, choices: &[Entered]) -> Option<String> {
    if let [only] = choices
        && entry.is_unnamed_lang(&only.print)
    {
        let other = lang_name(only.lang.as_deref().unwrap_or(ENGLISH));
        let why = if entry.has_open_langs() {
            "Não sei ao certo o idioma dela"
        } else {
            "O que li nela é de outro idioma"
        };
        return Some(format!("{why}. Se escolher, ela entra como {other}."));
    }
    in_english(entry.question()?, choices)
}

/// O aviso, se alguma opção não se conhece no idioma que se leu.
fn in_english(asked: &Question, choices: &[Entered]) -> Option<String> {
    let read = asked.lang.as_deref()?;
    let is_other = |entered: &&Entered| entered.lang.as_deref() != Some(read);
    let count = choices.iter().filter(is_other).count();
    if count == 0 {
        return None;
    }
    let lang = lang_name(read);
    Some(if count == choices.len() {
        let other = lang_name(choices[0].lang.as_deref().unwrap_or(ENGLISH));
        format!("Idioma: {lang}. Não a conheço nele. Se escolher, ela entra como {other}.")
    } else {
        format!("Idioma: {lang}. As que dizem \"inglês\" não conheço nele.")
    })
}

/// O que separa esta impressão das outras, em palavras.
fn kind(print: &Print) -> Option<&'static str> {
    match print.kind {
        PrintKind::Regular => None,
        PrintKind::Promo => Some("Promocional"),
        PrintKind::Reprint => Some("Reimpressão marcada"),
    }
}

/// O que se vê de cada opção: o que se repete em duas não ajuda a escolher.
fn face(entered: &Entered) -> (String, &str, Option<&'static str>, &str, Option<&str>) {
    let print = &entered.print;
    let lang = entered.lang.as_deref();
    (code(print), year(print), kind(print), &print.set_name, lang)
}

/// O que o leitor viu de proxy nesta edição, por cima da imagem: pode chegar com as opções à vista, e
/// nada anda.
fn option_note(desk: Desk, no: u32, print: Print) -> AnyView {
    let note = Memo::new(move |_| desk.batch.read().get(no)?.proxy_note_if(&print));
    (move || {
        let note = note.get();
        note.map(|note| view! { <span class="scan-sign">{note}</span> })
    })
    .into_any()
}

/// A imagem da edição, em inglês se houver.
pub(super) fn picture(print: &Print) -> Option<AnyView> {
    let src = picture_at(print)?;
    let image = view! { <img src=src alt="" loading="lazy" width="146" height="204"/> };
    Some(image.into_any())
}

/// O endereço dela. `None` se nenhuma versão diz qual é.
pub(super) fn picture_at(print: &Print) -> Option<String> {
    let langs = &print.langs;
    let english = langs.iter().find(|lang| lang.lang == ENGLISH);
    let id = english.and_then(|lang| lang.id.as_deref());
    let id = id.or_else(|| langs.iter().find_map(|lang| lang.id.as_deref()));
    card_image(id?, SMALL, false)
}

/// O que se diz da primeira opção quando o que se leu a aponta mais do que as outras.
pub(super) const LIKELY: &str = "Mais provável";

/// As edições, cada uma um botão inteiro. Com `is_likely`, a primeira é a mais provável. Com
/// `has_notes`, cada uma diz o seu sinal de proxy.
pub(super) fn options(
    desk: Desk,
    no: u32,
    choices: Vec<Entered>,
    has_names: bool,
    is_likely: bool,
    has_notes: bool,
) -> AnyView {
    if choices.is_empty() {
        return ().into_any();
    }
    let first_name = printed_name(&choices[0].print).map(str::to_owned);
    let is_shared = choices
        .iter()
        .all(|one| printed_name(&one.print) == first_name.as_deref());
    let has_equals = choices.iter().enumerate().any(|(at, one)| {
        let mut rest = choices[at + 1..].iter();
        !has_names && rest.any(|other| face(one) == face(other))
    });
    // Ao corrigir, cada idioma já é uma opção. Na pergunta, a edição vem antes dele.
    let open = |print: &Print| {
        let batch = desk.batch.read_untracked();
        let entry = batch.get(no).filter(|entry| entry.entered().is_none());
        entry.map_or_default(|entry| entry.open_langs(print))
    };
    let option = |(at, entered): (usize, Entered)| {
        let print = &entered.print;
        let is_first = is_likely && at == 0;
        let open = open(print);
        let lang = if open.is_empty() {
            lang_name(entered.lang.as_deref().unwrap_or(ENGLISH)).to_owned()
        } else {
            either(&open)
        };
        let picture = picture(print);
        let words = [
            // O nome impresso, se as outras não o trazem também: com todas, ele está no título.
            printed_name(print)
                .filter(|_| has_names || !is_shared)
                .map(str::to_owned),
            has_names.then(|| print.name.clone()),
            Some(format!("{} · {lang}", year(print))),
            Some(print.set_name.clone()),
        ];
        let words = words.into_iter().flatten().filter(|word| !word.is_empty());
        let words: Vec<_> = words.map(|word| view! { <span>{word}</span> }).collect();
        let inside = view! {
            <span class="scan-picture">
                {picture}
                {has_notes.then(|| option_note(desk, no, print.clone()))}
            </span>
            <span class="scan-face">
                <b>{code(print)}</b>
                // Com o mesmo código e o mesmo número, é o que separa a promocional da comum.
                {kind(print).map(|kind| view! { <b>{kind}</b> })}
                {words}
                {is_first.then(|| view! { <span class="scan-likely">{LIKELY}</span> })}
            </span>
        };
        let class = if is_first {
            "scan-option likely"
        } else {
            "scan-option"
        };
        let offer = Memo::new(move |_| {
            // O sinal pode chegar com as opções à vista: o toque que já vinha não vale.
            let batch = desk.batch.read();
            let entered = Entered {
                proxy: batch.get(no)?.proxy_if(&entered.print),
                ..entered.clone()
            };
            Some(aim(no, Act::Pick(Box::new(entered))))
        });
        view! { <li>{steady(class, offer, Signal::stored(None), desk.run(), inside.into_any())}</li> }
    };
    view! {
        <ul class="scan-options">
            {choices.into_iter().enumerate().map(option).collect_view()}
        </ul>
        {has_equals
            .then(|| view! { <p>"Não achei diferença impressa entre algumas destas."</p> })}
    }
    .into_any()
}
