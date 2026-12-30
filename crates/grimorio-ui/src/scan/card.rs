//! Uma carta da leva como a tela a vê, com as impressões inteiras. O que vai ao banco é outra coisa,
//! e quem passa de uma para a outra é `batch/bank.rs`.

use grimorio_core::{
    batch::{AskWhat, BatchId, BatchReading, BatchSame},
    collection::LocationId,
    csv::{CardCondition, CardFinish},
    scan::{Print, ProxyClue, ProxyMark, ProxySign},
};

pub(super) use grimorio_core::batch::BatchDefaults as Defaults;

/// O que se grava de uma carta.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Entered {
    pub(super) print: Print,
    pub(super) finish: CardFinish,
    /// O idioma que se leu, o da leva ou o que a pessoa disse.
    pub(super) lang: Option<String>,
    pub(super) condition: CardCondition,
    pub(super) proxy: bool,
    /// Para onde a cópia vai ao entrar.
    pub(super) location: Option<LocationId>,
}

/// Uma pergunta sobre uma carta.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Question {
    pub(super) asked: AskWhat,
    /// As opções, a mais provável primeiro. Vazia se só o nome se leu.
    pub(super) prints: Vec<Print>,
    /// `None` se ainda não se sabe, e então se pergunta depois da edição e do acabamento.
    pub(super) lang: Option<String>,
    /// O acabamento, se já se sabe e ainda falta outra coisa.
    pub(super) finish: Option<CardFinish>,
}

/// Por que uma carta que passou não vai para a coleção. O banco não separa os dois.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Out {
    Token,
    /// A pessoa deixou de lado.
    Dropped,
}

/// Como está uma carta da leva.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum CardState {
    /// Nem o nome se leu.
    Unread,
    Ask(Question),
    /// Já se sabe qual é, e pode ser uma da leva outra vez: só entra com a resposta da pessoa.
    Twin(Box<Entered>),
    /// É a mesma carta de [`Card::same_as`]. Guarda como estava, para perguntar de novo se a
    /// outra não ficar na leva, ou mudar.
    Same(Box<CardState>),
    Out(Out),
    In(Box<Entered>),
}

/// O que se leu da carta além de qual ela é. Fica com ela mesmo sem o nome: a pessoa pode achá-la
/// pela busca.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct ReadMarks {
    /// O que o leitor disse, como vai ao banco. O que é da tela fica vazio aqui.
    pub(super) told: BatchReading,
    /// As impressões que ela pode ser, pelo que se leu. Corrigi-la não muda isto.
    pub(super) prints: Vec<Print>,
    /// A primeira da leva desde que a câmera ficou vazia. Daí até ela, uma carta pode ter voltado
    /// com outra no meio.
    pub(super) unbroken_from: Option<u32>,
}

impl ReadMarks {
    /// O sinal de proxy mais forte desta impressão.
    pub(super) fn proxy_sign(&self, print: &Print) -> Option<ProxySign> {
        let marks = self.told.proxies().into_iter();
        let marks = marks.filter(|mark| is_mark_of(mark, print));
        marks.map(|mark| mark.sign).max()
    }

    /// O que se viu pede para perguntar se esta impressão é proxy? O "Proxy" que se leu uma vez só se
    /// sugere.
    pub(super) fn has_proxy_doubt(&self, print: &Print) -> bool {
        let mut marks = self.told.proxies().into_iter();
        self.proxy_sign(print) == Some(ProxySign::Doubt)
            && marks.any(|mark| is_mark_of(&mark, print) && mark.clue == ProxyClue::ModernFooter)
    }

    /// Pode ser também outra, que não está entre as impressões.
    pub(super) fn has_more(&self) -> bool {
        self.told.has_more || self.prints.len() < self.told.options.len()
    }
}

pub(super) fn is_mark_of(mark: &ProxyMark, print: &Print) -> bool {
    (&mark.set, &mark.number) == (&print.set, &print.number)
}

/// Uma carta da leva, sem o que é só da conversa com o banco.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Card {
    pub(super) name: Option<String>,
    pub(super) state: CardState,
    pub(super) read: ReadMarks,
    /// Quantas cópias ela põe na coleção ao todo.
    pub(super) copies: u32,
    /// As leituras de que a pessoa disse que ela é outra cópia, pelo número.
    pub(super) against: Vec<u32>,
    /// Só com o estado [`CardState::Same`].
    pub(super) same_as: Option<BatchSame>,
    /// A pessoa já mexeu na marca de proxy: o leitor não a muda mais.
    pub(super) is_proxy_chosen: bool,
    /// Os padrões de quando ela passou. É com eles que se responde e se corrige depois.
    pub(super) defaults: Defaults,
}

impl CardState {
    /// A carta, se já se sabe qual é, também na que é a mesma de outra.
    pub(super) fn entered(&self) -> Option<&Entered> {
        match self {
            Self::In(entered) | Self::Twin(entered) => Some(entered),
            Self::Same(before) => before.entered(),
            _ => None,
        }
    }

    pub(super) fn entered_mut(&mut self) -> Option<&mut Entered> {
        match self {
            Self::In(entered) | Self::Twin(entered) => Some(entered),
            Self::Same(before) => before.entered_mut(),
            _ => None,
        }
    }
}

impl Card {
    pub(super) fn entered(&self) -> Option<&Entered> {
        self.state.entered()
    }
}

impl Entered {
    /// Passa a ser `now`, menos no que já é diferente de `before`. A edição, o idioma e o acabamento
    /// vão juntos: a outra edição pode não ter este.
    pub(super) fn follow(&mut self, before: &Self, now: &Self) {
        let print = |one: &Self| (one.print.clone(), one.lang.clone(), one.finish);
        if print(self) == print(before) {
            (self.print, self.lang, self.finish) = print(now);
        }
        if self.condition == before.condition {
            self.condition = now.condition;
        }
        if self.proxy == before.proxy {
            self.proxy = now.proxy;
        }
        if self.location == before.location {
            self.location.clone_from(&now.location);
        }
    }
}

/// Uma carta guardada.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct KeptCard {
    /// O lugar dela na leva. Só cresce.
    pub(super) no: u32,
    /// Quantas vezes ela mudou no banco.
    pub(super) rev: u32,
    /// Como a linha da coleção estava, na que perdeu as cópias. É assim que `card` a mostra.
    pub(super) was: Option<Entered>,
    pub(super) card: Card,
}

/// A leva aberta, com as cartas em ordem de número.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct KeptBatch {
    pub(super) id: BatchId,
    pub(super) defaults: Defaults,
    /// O local foi excluído: nenhuma carta nova entra até a pessoa dizer outro.
    pub(super) is_place_lost: bool,
    pub(super) cards: Vec<KeptCard>,
    /// As que têm cópias, e a linha delas já não está na coleção.
    pub(super) gone: Vec<u32>,
}

/// O nome que só esta impressão traz: "Golbez, Clad in Darkness" é a Syr Konrad, the Grim. Na de duas
/// faces, o da frente: os títulos vêm em ordem alfabética, e só o das duas juntas diz qual é ela. Nada,
/// se é o de sempre.
pub(super) fn printed_name(print: &Print) -> Option<&str> {
    let mut titles = print.titles.iter();
    let whole = titles.find(|title| title.contains(" // "));
    let title = front(whole.or(print.titles.first())?);
    (front(&print.name) != title).then_some(title)
}

/// O nome que se leu, `title`, se não é o de sempre, `name`.
pub(super) fn front_name(title: &str, name: &str) -> Option<String> {
    let title = front(title);
    (front(name) != title).then(|| title.to_owned())
}

/// O nome da face da frente.
fn front(name: &str) -> &str {
    name.split_once(" // ").map_or(name, |(front, _)| front)
}
