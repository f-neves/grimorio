//! Busca de cartas: por nome, a partir de uma lista e as edições de uma carta.
//!
//! A resposta usa primeiro o que o aparelho já viu e depois a rede. "Não existe" e
//! "sem rede" nunca se confundem.

use std::error::Error;
use std::fmt;
use std::pin::Pin;

use serde::{Deserialize, Serialize};

use crate::csv::CardFinish;
use crate::deck_import::ParsedEntry;
use crate::decks::{NewDeckCard, Printing};
use crate::storage::Reply;

/// Resposta de uma busca. Não empresta nada de quem chamou. Largá-la cancela a
/// busca: nenhum pedido novo sai, e o que estava a caminho é abandonado.
pub type Search<T> = Pin<Box<dyn Future<Output = T>>>;

/// Por que não houve resposta. Com `Offline` e `Busy`, vale tentar de novo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchError {
    /// Sem internet, ou o Scryfall não respondeu a tempo.
    Offline,
    /// O Scryfall pediu para esperar, e as novas tentativas também não passaram.
    Busy,
    /// Pedido recusado, nome com cartas demais ou resposta que não se entende: tentar de
    /// novo dá o mesmo. O texto é para diagnóstico.
    Failed(String),
}

impl fmt::Display for SearchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Offline => write!(f, "sem conexão com o Scryfall"),
            Self::Busy => write!(f, "o Scryfall pediu para esperar"),
            Self::Failed(detail) => write!(f, "falha na busca: {detail}"),
        }
    }
}

impl Error for SearchError {}

/// Uma carta achada, numa das impressões dela.
#[derive(Debug, Clone, PartialEq)]
pub struct FoundCard {
    /// O nome a mostrar e a gravar: o impresso em português, o de sabor ("Golbez,
    /// Clad In Darkness") ou o inglês.
    pub name: String,
    pub printing: Printing,
}

/// De onde veio a resposta de uma busca.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Source {
    /// Só do que o aparelho já viu: a rede não respondeu ou não foi chamada.
    #[default]
    Device,
    /// Do índice de nomes, sem ir à rede. Carta que saiu depois de `updated_at` pode
    /// faltar.
    Index(IndexState),
    /// Do Scryfall.
    Web,
}

/// O que se achou enquanto o usuário digita.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FoundCards {
    /// Uma vez cada carta: primeiro as de nome igual ao digitado, depois as que
    /// começam com ele, depois as outras.
    pub cards: Vec<FoundCard>,
    pub source: Source,
    /// A rede não respondeu: `cards` só tem o que há no aparelho.
    pub error: Option<SearchError>,
    /// Há mais cartas do que as devolvidas. A tela pede para digitar mais.
    pub has_more: bool,
}

/// Uma edição de uma carta, para o usuário escolher.
#[derive(Debug, Clone, PartialEq)]
pub struct Edition {
    pub card: FoundCard,
    /// Nome da edição. `None` na que veio do aparelho.
    pub set_name: Option<String>,
    /// Data de lançamento, `AAAA-MM-DD`. `None` na que veio do aparelho.
    pub released_at: Option<String>,
    /// Acabamentos em que ela existe. Vazio na que veio do aparelho: não se sabe.
    pub finishes: Vec<CardFinish>,
}

/// As edições de uma carta, da mais nova para a mais antiga.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Editions {
    pub editions: Vec<Edition>,
    /// A rede não respondeu, ou parou no meio: a lista está incompleta.
    pub error: Option<SearchError>,
}

/// O que se achou para uma linha da lista.
#[derive(Debug, Clone, PartialEq)]
pub enum Resolution {
    /// Pronta para gravar, com a quantidade, a zona e o acabamento da linha. A
    /// edição é a que a lista pede ou, se ela não pede nenhuma, uma sugestão. Sem
    /// edição na carta que só existe nos jogos digitais: fica pendente.
    Found(Box<NewDeckCard>),
    /// Pronta para gravar, mas a edição que a lista pede não existe em papel ou é de
    /// outra carta: a que vem é uma sugestão. Sem edição, como em `Found`.
    OtherEdition(Box<NewDeckCard>),
    /// O nome é de mais de uma carta: o usuário escolhe. Vêm ao menos duas.
    Ambiguous(Vec<FoundCard>),
    /// O Scryfall respondeu que não há carta com este nome.
    NotFound,
    /// Não se sabe se existe. Com `Offline` e `Busy`, vale tentar de novo. Com
    /// `Failed`, o pedido foi recusado ou o nome tem cartas demais: daria o mesmo.
    Unreached(SearchError),
}

/// Uma linha da lista com a resposta dela.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedEntry {
    /// A linha como entrou, para mostrar e para tentar de novo só ela.
    pub entry: ParsedEntry,
    pub resolution: Resolution,
}

/// Andamento de uma lista, em linhas.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
}

/// Como ficou o pedido das fichas que faltam.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MissingCards {
    /// Quantas impressões continuam sem ficha e vale pedir de novo.
    pub left: usize,
    /// Por que parou antes do fim, ou por que alguma ficou sem resposta.
    pub error: Option<SearchError>,
}

/// Busca de cartas.
pub trait CardSearch {
    /// Cartas com todas as palavras de `text` no nome, em inglês ou em português. Para usar a cada tecla:
    /// a tela larga a resposta anterior ao pedir outra, e a rede só é chamada depois
    /// de uma pausa curta.
    ///
    /// Se o índice de nomes acha alguma carta, a rede não é chamada, e `source` conta isso.
    fn search(&self, text: String) -> Search<FoundCards>;
    /// O mesmo texto, também na rede, quando o usuário pede. Traz a carta que saiu depois
    /// do índice. Não é para usar a cada tecla. Se a rede falha, vem o que há no aparelho.
    fn search_web(&self, text: String) -> Search<FoundCards>;
    /// Acha as cartas de uma lista. Devolve uma resposta para cada linha, na mesma
    /// ordem. A rede que cai no meio não perde o que já foi achado.
    ///
    /// `progress` é chamado no começo, com zero, e a cada lote.
    fn resolve_list(
        &self,
        entries: Vec<ParsedEntry>,
        progress: Box<dyn Fn(Progress)>,
    ) -> Search<Vec<ResolvedEntry>>;
    /// Todas as edições físicas da carta com este `oracle_id`, em inglês e em
    /// português.
    fn editions(&self, oracle_id: String) -> Search<Editions>;
    /// Pede as fichas das cartas dos decks e da coleção que o aparelho não tem, atrás de toda
    /// outra busca. Cada lote é gravado ao chegar: largar a resposta não perde o que já veio.
    /// Sem nenhuma faltando, não vai à rede.
    ///
    /// `progress` conta impressões: é chamado no começo, com zero, e a cada lote. Uma chamada
    /// nova encerra a anterior.
    fn fetch_missing(&self, progress: Box<dyn Fn(Progress)>) -> Search<MissingCards>;
}

/// O arquivo do índice que vai chegar, como o manifesto o descreve.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexFile {
    /// Do arquivo descomprimido, em hexadecimal.
    pub sha256: String,
    /// O tamanho dele descomprimido.
    pub opened_bytes: u32,
}

/// O índice que está no aparelho.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexState {
    /// Quando o Scryfall gerou os dados.
    pub updated_at: String,
    /// Já passou da hora de trocar.
    pub is_old: bool,
}

/// Uma impressão achada no índice.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Listed {
    pub printing: Printing,
    /// A carta só saiu como teste de jogo (*playtest*): perde para a comum de mesmo nome.
    pub is_playtest: bool,
}

/// O índice de nomes: todas as cartas de papel, em inglês e em português, num arquivo à
/// parte. Carta que está nele não conta como carta que o aparelho já viu.
pub trait CardIndex {
    /// `None` se ainda não há índice neste aparelho.
    fn state(&self) -> Reply<Option<IndexState>>;
    /// Impressões com todas as palavras de `text` no nome, até `limit`. Vazio também
    /// quando não há índice.
    fn containing(&self, text: String, limit: u32) -> Reply<Vec<Printing>>;
    /// As impressões com este nome, inteiro ou numa face. Contam os sinais, e não o acento
    /// nem a caixa: é a pergunta de cada tecla, que não pode ler todos os nomes.
    fn named(&self, text: String) -> Reply<Vec<Printing>>;
    /// Para cada nome, na mesma ordem, as impressões que o têm, inteiro ou numa face. Não
    /// contam acento, caixa nem sinais. Tudo vazio também quando não há índice.
    fn by_names(&self, names: Vec<String>) -> Reply<Vec<Vec<Listed>>>;
    /// Começa a receber um arquivo novo.
    fn begin(&self, file: IndexFile) -> Reply<()>;
    /// O pedaço seguinte do arquivo, como foi baixado, em base64.
    fn append(&self, part: String) -> Reply<()>;
    /// Confere o que chegou e troca o arquivo velho por ele. Com qualquer erro, o velho
    /// continua valendo.
    fn finish(&self) -> Reply<()>;
}

/// Uma impressão em uso de que só se sabe o id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MissingPrinting {
    pub id: String,
    /// Os nomes que as linhas dão a ela.
    pub names: Vec<String>,
}

/// Uma ficha pedida pelo id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LearnedPrinting {
    pub printing: Printing,
    /// Só existe nos jogos digitais: não serve de resposta a uma busca.
    pub is_digital: bool,
}

/// Um id que não tem ficha a guardar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnknownPrinting {
    pub id: String,
    /// Só para diagnóstico: nenhuma regra o lê.
    pub reason: String,
}

/// As cartas que o aparelho já viu. Quem busca trata falha daqui como "nunca vi" e
/// vai à rede.
pub trait KnownCards {
    /// Para cada nome, as impressões que o têm: inteiro (inglês ou impresso) ou, se
    /// nenhuma, como face.
    fn by_names(&self, names: Vec<String>) -> Reply<Vec<Vec<Printing>>>;
    /// Impressões com todas as palavras de `text` no nome, em inglês ou impresso, até
    /// `limit`.
    fn containing(&self, text: String, limit: u32) -> Reply<Vec<Printing>>;
    /// As impressões da carta com este `oracle_id`.
    fn of_card(&self, oracle_id: String) -> Reply<Vec<Printing>>;
    /// Guarda impressões, para achá-las sem rede.
    fn remember(&self, printings: Vec<Printing>) -> Reply<()>;
    /// As impressões usadas nos decks e na coleção que não têm ficha, uma vez cada. Ficam de
    /// fora as que há pouco ficaram sem resposta que sirva.
    fn missing(&self) -> Reply<Vec<MissingPrinting>>;
    /// Os ids de até `limit` impressões que já têm ficha, dos que o Scryfall aceita: servem
    /// para saber se ele responde.
    fn with_data(&self, limit: u32) -> Reply<Vec<String>>;
    /// Guarda as fichas e anota as impressões que não têm uma.
    fn learn(&self, printings: Vec<LearnedPrinting>, unknown: Vec<UnknownPrinting>) -> Reply<()>;
}
