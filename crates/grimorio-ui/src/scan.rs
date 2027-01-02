//! A leitura de cartas pela câmera, que é só do aplicativo: o que a tela pede ao leitor e a quem
//! grava. A tela em si vem num pedaço à parte (`scan/view.rs`), pedido na primeira visita.
//!
//! O leitor diz que carta é e a tela diz o que fazer com ela. Imagem nenhuma passa por aqui.
#![allow(
    clippy::large_types_passed_by_value,
    reason = "na montagem de depuração cada sinal leva o lugar em que nasceu; na publicada, não"
)]

#[cfg(any(feature = "scan", debug_assertions))]
mod alerts;
#[cfg(any(feature = "scan", debug_assertions))]
mod batch;
#[cfg(any(feature = "scan", debug_assertions))]
mod card;
#[cfg(any(feature = "scan", debug_assertions))]
mod catalog;
#[cfg(any(feature = "scan", debug_assertions))]
mod check;
#[cfg(any(feature = "scan", debug_assertions))]
mod hunt;
#[cfg(any(feature = "scan", debug_assertions))]
mod images;
#[cfg(any(feature = "scan", debug_assertions))]
mod list;
#[cfg(any(feature = "scan", debug_assertions))]
mod more;
#[cfg(any(feature = "scan", debug_assertions))]
mod question;
#[cfg(any(feature = "scan", debug_assertions))]
pub(crate) mod screen;
#[cfg(any(feature = "scan", debug_assertions))]
mod send;
#[cfg(any(feature = "scan", debug_assertions))]
mod sight;
#[cfg(any(feature = "scan", debug_assertions))]
mod steady;
#[cfg(any(feature = "scan", debug_assertions))]
mod terms;
#[cfg(any(feature = "scan", debug_assertions))]
mod view;

use std::{pin::Pin, rc::Rc};

use grimorio_core::{
    batch::BatchStore,
    collection::LocationId,
    csv::CardFinish,
    print_index::PrintIndex,
    scan::{Decision, Limits, Print, ProxyMark},
    storage::Reply,
};

#[cfg(any(feature = "scan", debug_assertions))]
use self::card::{
    Card, CardState, Defaults, Entered, KeptBatch, KeptCard, Out, Question, ReadMarks,
};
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

/// O que a pessoa pode fazer para a câmera ler melhor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReaderHint {
    TooFar,
    /// Parece haver duas cartas. Não vir nunca quer dizer que há uma só.
    TwoCards,
    /// Falta luz, e a lanterna do aparelho está apagada.
    TooDark,
    /// A imagem sai tremida ou fora de foco.
    Unsteady,
}

/// O que o leitor conta. `reading` é o número da carta física: a primeira é 1, só cresce, e
/// recomeça do 1 a cada [`CardReader::open`]. Zero não é carta nenhuma.
#[derive(Clone, Debug, PartialEq)]
pub enum ReaderEvent {
    /// Já se sabe o nome, e a edição ainda não. `name` é o de sempre; `title`, o que está impresso na
    /// carta, quando é outro e se leu inteiro. Na dúvida, `None`.
    Name {
        reading: u32,
        name: String,
        title: Option<String>,
    },
    /// O número desta abertura da câmera, antes de qualquer leitura. Não se repete, nem com o aplicativo
    /// fechado. Guarde-o com cada carta lida: [`CardReader::keep_image`] o pede de volta. A câmera que
    /// parou sozinha e volta tem o mesmo.
    Opened(u64),
    /// A primeira leitura desde que a câmera ficou vazia. Vem antes da decisão desta.
    Unbroken { reading: u32, from: u32 },
    /// O que fazer com a carta. Só conta a que é a última palavra (`Decision::is_final`).
    Decision {
        reading: u32,
        decision: Box<Decision>,
    },
    /// Um sinal de proxy que não veio com a decisão, quase sempre depois dela. Só vale para a
    /// impressão que ele diz.
    Proxy { reading: u32, mark: ProxyMark },
    /// A carta saiu da câmera. A resposta dela ainda pode chegar.
    Gone { reading: u32 },
    /// Só quando muda. `None` apaga o aviso. Outra leitura também o apaga: se ele vale para a carta
    /// nova, vem de novo depois do primeiro evento dela. Não muda decisão nenhuma.
    Hint(Option<ReaderHint>),
    /// O leitor parou sozinho. A frase é para a tela, com ponto.
    Stopped(String),
    /// Cada vez que a câmera liga, antes ou depois da resposta de [`CardReader::open`], e cada vez que
    /// o zoom muda. Não é de leitura nenhuma.
    Zoom(Zoom),
    /// A lanterna está acesa? Vem cada vez que a câmera liga, antes ou depois da resposta de
    /// [`CardReader::open`], e cada vez que muda, também quando é o aparelho que a apaga. `None` se ele
    /// não tem lanterna. A pausa a apaga, e ela não acende sozinha na volta.
    Torch(Option<bool>),
}

/// O aviso de uma carta. Os dois desligados não fazem nada.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Signal {
    pub what: SignalKind,
    /// Cala no silencioso e no modo só vibrar.
    pub has_sound: bool,
    /// Só vibra se a resposta ao toque está ligada no Android.
    pub has_vibration: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignalKind {
    /// Entrou na leva.
    Entered,
    /// Ficou para conferir.
    ToCheck,
}

/// O zoom da câmera.
#[derive(Clone, Debug, PartialEq)]
pub struct Zoom {
    /// O que vale na câmera, que pode não ser bem o que se pediu.
    pub now: f64,
    /// O em que esta lente começa.
    pub start: f64,
    /// Os que se oferecem, do menor ao maior, com o do começo. Pode ser um só.
    pub choices: Vec<f64>,
}

/// Esquerda, topo, largura e altura do lugar da câmera na tela, em px da página, a contar do canto
/// do que se vê dela.
pub type Area = [f64; 4];

/// A resposta do leitor sobre o próprio estado.
pub type StatusReply = Pin<Box<dyn Future<Output = ReaderStatus>>>;

/// O que o leitor responde a [`CardReader::reread`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reread {
    /// A carta ainda está na câmera, e a leitura nova vem sozinha, com outro número. Se não, a pessoa
    /// precisa pô-la de novo.
    pub is_here: bool,
    /// O que se leu da recusada, quadro a quadro, a resposta e o motivo, para a pessoa copiar. Só
    /// texto. Vazio se o leitor já não guarda aquela leitura.
    pub report: String,
}

/// O que se conta de quem procura o código do computador ([`CardReader::find_computer`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SeekEvent {
    /// Leu-se um que não serve, e a procura continua. De novo, só se o motivo muda.
    Wrong(WrongCode),
    /// Achou, e a câmera já fechou. O código fica com o leitor: a tela nunca o recebe.
    Found,
    /// A câmera parou sozinha. A frase é para a tela, com ponto.
    Stopped(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WrongCode {
    /// Não é o do programa que recebe as imagens.
    NotOurs,
    /// O endereço não é de rede de casa.
    NotHome,
}

/// Se dá para mandar as imagens guardadas ao computador agora.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendGate {
    Ready,
    /// Do Android 17 em diante, falar com a rede de casa pede permissão, e ele ainda pode perguntar.
    Ask,
    /// Ele não pergunta mais: só pelas configurações.
    Denied,
    NoWifi,
    Vpn,
    /// Mais velho que o Android 10.
    TooOld,
    /// Não há imagem guardada.
    Nothing,
}

/// Por que o envio não deu. O celular nunca apaga nada por causa dele.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendFault {
    /// Ninguém respondeu naquele endereço, ou ele não está na mesma rede.
    NotFound,
    /// Quem respondeu não é o computador do código. Nada saiu.
    NotTheOne,
    Refused,
    /// O computador não conseguiu guardar.
    ComputerFull,
    /// Parou no meio: a rede caiu, ou a pessoa saiu do aplicativo.
    Dropped,
    /// A pessoa parou.
    Stopped,
    /// Saiu tudo, e a confirmação não veio: pode ter chegado.
    Unsure,
    /// O código já se usou, ou nunca se leu.
    NoCode,
    /// Uma imagem guardada não se leu. Nada saiu.
    Unreadable,
}

/// Como o envio acabou.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sent {
    /// Quantas imagens o computador guardou.
    Done(u32),
    /// A rede ou a permissão mudaram desde o código. Nada saiu.
    Blocked(SendGate),
    Failed(SendFault),
}

/// O que se conta do envio em curso ([`CardReader::send_images`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendEvent {
    /// Quantos bytes já saíram, e de quantos. Iguais, falta o computador conferir.
    Progress { sent: u64, total: u64 },
}

/// Por que se guarda a imagem de uma leitura.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeepWhy {
    /// A pessoa disse que era outra coisa.
    Corrected,
    /// A pessoa a mandou ler de novo.
    Reread,
    /// Foi para "Para conferir", respondida ou não.
    Doubt,
}

/// O que a pessoa disse que a carta é. O que ela não disse fica vazio.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RightCard {
    /// O nome em inglês.
    pub name: String,
    /// A edição e o número no Scryfall.
    pub print: Option<(String, String)>,
    pub lang: Option<String>,
    pub finish: Option<CardFinish>,
    pub is_proxy: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageKept {
    Saved,
    /// O leitor já não tem o quadro. Não é defeito, e a tela não precisa dizer.
    NoFrame,
    /// O limite encheu só com corrigidas e relidas: nada se guarda até a pessoa apagar.
    Full,
    /// O aparelho está com pouco espaço livre.
    NoSpace,
}

/// As imagens guardadas no aparelho.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeptImages {
    /// As corrigidas e as relidas.
    pub corrected: u32,
    pub doubts: u32,
    pub bytes: u64,
    pub limit: u64,
}

/// Quem lê as cartas.
pub trait CardReader {
    fn status(&self) -> StatusReply;
    /// Pergunta à pessoa, e diz como ficou.
    fn ask_permission(&self) -> StatusReply;
    fn open_settings(&self);
    /// Mostra a câmera atrás da página, neste lugar, sem ler ainda. A página só é transparente ali
    /// enquanto o leitor lê, e daí em diante sempre há algo pintado: a imagem ou uma cor lisa.
    fn open(&self, area: Area) -> StatusReply;
    /// Mostra a câmera neste lugar, como em [`Self::open`], e procura nela o código que o computador
    /// mostra, sem ler carta. Acaba a leitura em curso: a última palavra dela ainda chega a quem ouve,
    /// e as imagens das cartas lidas continuam valendo. Não chame [`Self::close`] antes, nem
    /// [`Self::open`] depois: o [`Self::start`] volta a ler na mesma abertura. Zoom e lanterna vão a
    /// quem ouve, em [`Self::listen`].
    fn find_computer(&self, area: Area, heard: Box<dyn Fn(SeekEvent)>) -> StatusReply;
    /// Desiste: fecha a câmera e esquece o código. [`Self::close`] também o esquece.
    fn stop_finding(&self);
    /// O lugar mudou, ou a pessoa girou o aparelho, ainda que o lugar seja o mesmo.
    fn set_area(&self, area: Area);
    /// Foca neste ponto, da esquerda e do topo, contado como em [`Area`]. Fora da imagem não faz nada.
    /// Uns segundos depois, a câmera volta a medir o centro.
    fn focus(&self, at: [f64; 2]);
    /// Muda o zoom sem parar a leitura. O que valeu vem em [`ReaderEvent::Zoom`]. O leitor guarda a
    /// escolha para a próxima abertura. Com a câmera solta não faz nada.
    fn set_zoom(&self, zoom: f64);
    /// Acende ou apaga a lanterna. O que valeu vem em [`ReaderEvent::Torch`]. Com a câmera solta não
    /// faz nada.
    fn set_torch(&self, is_on: bool);
    /// Avisa de uma carta com som, vibração ou os dois. Uma vez por carta: quem chama conta.
    fn signal(&self, signal: Signal);
    fn start(&self, limits: Limits);
    /// A pessoa recusou o que saiu desta leitura, tenha a carta entrado ou virado pergunta. O leitor a
    /// esquece: depois da resposta não vem mais nada dela, nem `Gone`. A impressão que tinha entrado
    /// não entra mais sozinha: se sair de novo, é pergunta. Tirar a carta da leva é de quem chama.
    /// Pedir de novo a mesma leitura dá a mesma resposta e não mexe na nova.
    fn reread(&self, reading: u32) -> Reply<Reread>;
    /// Guarda no aparelho a imagem desta leitura, a do melhor quadro. A mesma leitura outra vez troca o
    /// porquê e a resposta: diga sempre como a carta ficou, também depois de um Desfazer. `opening` é
    /// a de quando a carta foi lida ([`ReaderEvent::Opened`]): se não é a de agora, a resposta é
    /// `NoFrame`, e nada muda. Não atrapalha a leitura, nem quando falha.
    fn keep_image(
        &self,
        opening: u64,
        reading: u32,
        why: KeepWhy,
        right: Option<RightCard>,
    ) -> Reply<ImageKept>;
    /// Apaga do aparelho a imagem desta leitura: a dúvida se resolveu sozinha, ou a correção se desfez.
    fn forget_image(&self, opening: u64, reading: u32) -> Reply<()>;
    fn kept_images(&self) -> Reply<KeptImages>;
    /// Apaga todas, e diz o que sobrou. Quem confirma com a pessoa é a tela.
    fn delete_images(&self) -> Reply<KeptImages>;
    /// Se dá para mandar as imagens guardadas ao computador. Não pergunta nada à pessoa.
    fn send_gate(&self) -> Reply<SendGate>;
    /// A pergunta do Android sobre a rede de casa, se é caso dela. Diz como ficou.
    fn ask_network(&self) -> Reply<SendGate>;
    /// Manda todas ao computador do código que [`Self::find_computer`] achou, que só serve uma vez:
    /// depois de qualquer resposta, aponta-se de novo. Não apaga nenhuma. Responde sempre, também
    /// depois de [`Self::stop_sending`] ou [`Self::close`]. A tela do aparelho fica acesa até lá.
    fn send_images(&self, heard: Box<dyn Fn(SendEvent)>) -> Reply<Sent>;
    fn stop_sending(&self);
    fn pause(&self);
    /// Larga a câmera. Depois disto nada mais chega a quem ouvia.
    fn close(&self);
    /// Todas as edições da carta com este nome em inglês, pelo índice do aparelho.
    fn printings(&self, name: &str) -> Reply<Vec<Print>>;
    /// As impressões destes pares de edição e número no Scryfall, na mesma ordem. `None` na que o
    /// índice não tem.
    fn prints(&self, pairs: Vec<(String, String)>) -> Reply<Vec<Option<Print>>>;
    /// Quem ouve. Um por vez: o novo toma o lugar do anterior.
    fn listen(&self, heard: Box<dyn Fn(ReaderEvent)>);
}

/// Os locais da coleção, na ordem da pessoa.
pub type LoadPlaces = Rc<dyn Fn() -> Reply<Vec<(LocationId, String)>>>;

/// O que a tela da câmera precisa.
#[derive(Clone)]
#[expect(
    missing_debug_implementations,
    reason = "as interfaces não se escrevem"
)]
pub struct ScanStores {
    pub reader: Rc<dyn CardReader>,
    /// Quem guarda a leva, e com ela a coleção. No ensaio, um banco vazio que some ao fechar.
    pub batches: Rc<dyn BatchStore>,
    /// Os locais do mesmo banco.
    pub places: LoadPlaces,
    /// Nada do que se lê vai para a coleção, e a tela o diz o tempo todo.
    pub is_rehearsal: bool,
    /// O índice que o leitor consulta. `None` se ele não precisa baixar nenhum.
    pub prints: Option<Rc<dyn PrintIndex>>,
    /// A busca pelo nome, para a carta que o leitor não soube ou errou.
    pub cards: LoadCards,
}
