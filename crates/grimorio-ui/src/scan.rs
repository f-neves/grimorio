//! A leitura de cartas pela câmera, que é só do aplicativo: o que a tela pede ao leitor e a quem
//! grava. A tela em si vem num pedaço à parte (`scan/view.rs`), pedido na primeira visita.
//!
//! O leitor diz que carta é e a tela diz o que fazer com ela. Imagem nenhuma passa por aqui.
#![allow(
    clippy::large_types_passed_by_value,
    reason = "na montagem de depuração cada sinal leva o lugar em que nasceu; na publicada, não"
)]

#[cfg(any(feature = "scan", debug_assertions))]
mod batch;
#[cfg(any(feature = "scan", debug_assertions))]
mod hunt;
#[cfg(any(feature = "scan", debug_assertions))]
mod list;
#[cfg(any(feature = "scan", debug_assertions))]
mod question;
#[cfg(any(feature = "scan", debug_assertions))]
pub(crate) mod screen;
#[cfg(any(feature = "scan", debug_assertions))]
mod steady;
#[cfg(any(feature = "scan", debug_assertions))]
mod terms;
#[cfg(any(feature = "scan", debug_assertions))]
mod view;

use std::{pin::Pin, rc::Rc};

use grimorio_core::{
    collection::LocationId,
    csv::{CardCondition, CardFinish},
    scan::{Decision, Limits, Print},
    storage::Reply,
};
use serde::{Deserialize, Serialize};

use crate::deck_code::LoadCards;

/// Se dá para ler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReaderStatus {
    Ready,
    /// O Android ainda pode perguntar à pessoa se ela deixa usar a câmera.
    NeedsPermission,
    /// Ele não pergunta mais: só pelas configurações.
    Denied,
    NoCamera,
    /// Outro aplicativo está com ela.
    Busy,
}

/// O que o leitor conta. `reading` é o número da carta física: a primeira é 1, só cresce, e
/// recomeça do 1 a cada [`CardReader::open`]. Zero não é carta nenhuma.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReaderEvent {
    /// Já se sabe o nome, e a edição ainda não.
    Name { reading: u64, name: String },
    /// A primeira leitura desde que a câmera ficou vazia. Vem antes da decisão desta.
    Unbroken { reading: u64, from: u64 },
    /// O que fazer com a carta. Só conta a que é a última palavra (`Decision::is_final`).
    Decision {
        reading: u64,
        decision: Box<Decision>,
    },
    /// A carta saiu da câmera. A resposta dela ainda pode chegar.
    Gone { reading: u64 },
    /// O leitor parou sozinho. A frase é para a tela, com ponto.
    Stopped(String),
}

/// Esquerda, topo, largura e altura do lugar da câmera na tela, em px da página.
pub type Area = [f64; 4];

/// A resposta do leitor sobre o próprio estado.
pub type StatusReply = Pin<Box<dyn Future<Output = ReaderStatus>>>;

/// Quem lê as cartas.
pub trait CardReader {
    fn status(&self) -> StatusReply;
    /// Pergunta à pessoa, e diz como ficou.
    fn ask_permission(&self) -> StatusReply;
    fn open_settings(&self);
    /// Mostra a câmera neste lugar, sem ler ainda.
    fn open(&self, area: Area) -> StatusReply;
    /// O lugar mudou: a pessoa girou o aparelho, por exemplo.
    fn set_area(&self, area: Area);
    fn start(&self, limits: Limits);
    fn pause(&self);
    /// Larga a câmera. Depois disto nada mais chega a quem ouvia.
    fn close(&self);
    /// Todas as edições da carta com este nome em inglês, pelo índice do aparelho.
    fn printings(&self, name: &str) -> Reply<Vec<Print>>;
    /// Quem ouve. Um por vez: o novo toma o lugar do anterior.
    fn listen(&self, heard: Box<dyn Fn(ReaderEvent)>);
}

/// O que se grava de uma carta.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entered {
    pub print: Print,
    pub finish: CardFinish,
    /// O idioma lido no rodapé ou, sem ele, o da leva.
    pub lang: Option<String>,
    pub condition: CardCondition,
    pub proxy: bool,
    /// Para onde a cópia vai ao entrar.
    pub location: Option<LocationId>,
}

/// O que vale para as próximas cartas da leva.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Defaults {
    /// `None` é sem local.
    pub location: Option<LocationId>,
    pub condition: CardCondition,
    /// `None` na leva misturada, em que se pergunta.
    pub finish: Option<CardFinish>,
    /// O idioma de quando não deu para ler.
    pub lang: String,
    pub proxy: bool,
    /// A pessoa garante que não há promo nem carta da The List.
    pub no_promos: bool,
    /// A edição travada, pelo código impresso, em minúsculas.
    pub set: Option<String>,
}

impl Default for Defaults {
    fn default() -> Self {
        Self {
            location: None,
            condition: CardCondition::NearMint,
            finish: Some(CardFinish::Nonfoil),
            lang: "en".to_owned(),
            proxy: false,
            no_promos: false,
            set: None,
        }
    }
}

/// O que falta a pessoa dizer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Asked {
    /// Qual é a edição.
    Edition,
    /// Comum ou foil.
    Finish,
    /// É uma ficha, ou uma destas?
    Token,
}

/// Uma pergunta sobre uma carta.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    pub asked: Asked,
    /// As opções, a mais provável primeiro. Vazia se só o nome se leu.
    pub prints: Vec<Print>,
    pub lang: Option<String>,
}

/// Por que uma carta que passou não vai para a coleção.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Out {
    Token,
    /// A pessoa deixou de lado.
    Dropped,
}

/// Como está uma carta da leva.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CardState {
    /// Nem o nome se leu.
    Unread,
    Ask(Question),
    /// Já se sabe qual é, e pode ser uma da leva outra vez: só entra com a resposta da pessoa.
    Twin(Box<Entered>),
    /// É a mesma carta de [`BatchCard::same_as`]. Guarda como estava, para perguntar de novo se a
    /// outra não ficar na leva, ou mudar.
    Same(Box<CardState>),
    Out(Out),
    In(Box<Entered>),
}

/// O que se leu da carta além de qual ela é. Fica com ela mesmo sem o nome: a pessoa pode achá-la
/// pela busca.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadMarks {
    pub lang: Option<String>,
    /// Leu-se a estrela de foil.
    pub maybe_foil: bool,
    /// As impressões que ela pode ser, pelo que se leu. Corrigi-la não muda isto.
    #[serde(default)]
    pub prints: Vec<Print>,
    /// Pode ser também outra, que não está entre elas.
    #[serde(default)]
    pub has_more: bool,
    /// A primeira da leva desde que a câmera ficou vazia. Daí até ela, uma carta pode ter voltado
    /// com outra no meio.
    #[serde(default)]
    pub unbroken_from: Option<u64>,
}

/// A leitura de que uma é a mesma, e que carta aquela era quando a pessoa o disse.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SameAs {
    pub no: u64,
    pub name: Option<String>,
    /// A coleção e o número, se já se sabiam.
    pub print: Option<(String, String)>,
}

/// Uma carta da leva, como se guarda.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchCard {
    pub name: Option<String>,
    pub state: CardState,
    #[serde(default)]
    pub read: ReadMarks,
    /// O que entrou sem perguntar. Não muda depois, nem quando a pessoa corrige.
    pub auto: Option<Box<Entered>>,
    /// Quantas cópias ela põe na coleção ao todo.
    pub copies: u32,
    /// As leituras de que a pessoa disse que ela é outra cópia, pelo número.
    #[serde(default)]
    pub against: Vec<u64>,
    /// Só com o estado [`CardState::Same`].
    #[serde(default)]
    pub same_as: Option<SameAs>,
    /// Os padrões de quando ela passou. É com eles que se responde e se corrige depois.
    pub defaults: Defaults,
}

/// Uma carta guardada.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptCard {
    /// O lugar dela na leva. Só cresce.
    pub no: u64,
    /// Quantas vezes ela mudou no banco. Zero é a que nunca foi para lá.
    pub rev: u64,
    pub card: BatchCard,
}

/// A leva aberta, com as cartas em ordem de número.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptBatch {
    pub id: String,
    pub defaults: Defaults,
    /// O local foi excluído: nenhuma carta nova entra até a pessoa dizer outro.
    pub is_place_lost: bool,
    pub cards: Vec<KeptCard>,
}

/// O pedido de guardar uma carta.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keep {
    pub batch: String,
    pub no: u64,
    /// A que a tela viu.
    pub rev: u64,
    /// Como a carta deve ficar, e não o que somar.
    pub card: BatchCard,
    /// A pessoa mandou tirar as cópias mesmo com a linha mexida.
    pub take_anyway: bool,
}

/// O que houve com o pedido. Só o primeiro muda algo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kept {
    /// Está como se pediu, agora ou de antes.
    Done { rev: u64 },
    /// A carta mudou desde que a tela a viu.
    Outdated(Box<KeptCard>),
    /// A linha da coleção de onde tirar foi mexida por fora, e tem estas cópias.
    LineTouched { copies: u32 },
    /// Essa linha já não existe.
    LineGone,
    /// O local da carta foi excluído. Falta dizer outro, com [`BatchKeeper::set_defaults`].
    PlaceLost,
    /// A leva já terminou, e não aceita carta nova.
    Closed,
}

/// Quem guarda a leva.
pub trait BatchKeeper {
    /// A leva aberta. Se não há, começa uma com este id e estes padrões.
    fn open(&self, id: String, defaults: Defaults) -> Reply<KeptBatch>;
    /// Vale das próximas cartas em diante. `NotFound` se o local foi excluído, e `Invalid` se
    /// a leva já terminou.
    fn set_defaults(&self, id: String, defaults: Defaults) -> Reply<()>;
    /// Os locais da coleção, na ordem da pessoa.
    fn places(&self) -> Reply<Vec<(LocationId, String)>>;
    /// Repetir o mesmo pedido, até depois de uma resposta perdida, não muda mais nada.
    fn keep(&self, ask: Keep) -> Reply<Kept>;
    /// Termina a leva. As cartas ficam na coleção.
    fn close(&self, id: String) -> Reply<()>;
}

/// O que a tela da câmera precisa.
#[derive(Clone)]
#[expect(
    missing_debug_implementations,
    reason = "as interfaces não se escrevem"
)]
pub struct ScanStores {
    pub reader: Rc<dyn CardReader>,
    pub keeper: Rc<dyn BatchKeeper>,
    /// A busca pelo nome, para a carta que o leitor não soube ou errou.
    pub cards: LoadCards,
}
