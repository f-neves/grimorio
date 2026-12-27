//! A leitura de cartas pela câmera, que é só do aplicativo: o que a tela pede ao leitor e a quem
//! grava. A tela em si vem num pedaço à parte (`scan/view.rs`), pedido na primeira visita.
//!
//! O leitor diz que carta é e a tela diz o que fazer com ela. Imagem nenhuma passa por aqui.

mod batch;
mod view;

use std::{pin::Pin, rc::Rc};

use grimorio_core::{
    csv::CardFinish,
    scan::{Decision, Limits, Print},
    storage::Reply,
};
use leptos::prelude::*;

use self::batch::Batch;
pub(crate) use self::view::scan_view;
use crate::{
    deck_code::{Code, ScanCode},
    part_window::MissingCode,
    parts::Loading,
    shell::ScreenHeader,
};

/// O endereço da tela. Não está no menu enquanto não houver leitor de verdade.
pub(crate) const PATH: &str = "/camera";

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

/// O que o leitor conta. `reading` é um número que só cresce, um por carta física, e recomeça a
/// cada [`CardReader::open`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReaderEvent {
    /// Já se sabe o nome, e a edição ainda não.
    Name { reading: u64, name: String },
    /// O que fazer com a carta. Só conta a que é a última palavra (`Decision::is_final`).
    Decision {
        reading: u64,
        decision: Box<Decision>,
    },
    /// A carta saiu da câmera.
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
    /// Quem ouve. Um por vez: o novo toma o lugar do anterior.
    fn listen(&self, heard: Box<dyn Fn(ReaderEvent)>);
}

/// Uma carta que a leva pôs na coleção.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BatchCard {
    pub batch: String,
    /// O número da carta na leva. Só cresce.
    pub no: u64,
    pub print: Print,
    /// O idioma lido no rodapé.
    pub lang: Option<String>,
    pub finish: CardFinish,
    /// Quantas cópias a carta passa a ter ao todo. Zero a tira.
    pub copies: u32,
}

/// Quem grava a leva.
pub trait BatchKeeper {
    /// Põe a carta como está escrita aqui. O número de cópias é o total, e não quanto somar:
    /// repetir o mesmo pedido, até depois de uma resposta perdida, não muda mais nada.
    fn keep(&self, card: BatchCard) -> Reply<()>;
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
}

/// A leva, que não acaba quando a pessoa sai da tela: o que faltou gravar continua lá.
pub(crate) type SharedBatch = RwSignal<Batch>;

/// A tela, ou a espera pelo pedaço dela.
pub(crate) fn scan_screen(code: ScanCode) -> AnyView {
    code.load();
    let wait = |inside: AnyView| {
        view! {
            <ScreenHeader title="Ler cartas" parent="/menus"/>
            <div class="content">{inside}</div>
        }
        .into_any()
    };
    (move || match code.get() {
        Code::Ready((view, stores)) => view(stores, code.batch),
        Code::Loading => wait(view! { <Loading/> }.into_any()),
        Code::Missing(error) => wait(
            view! {
                <MissingCode
                    error
                    what="a leitura de cartas"
                    is_writing=Signal::derive(move || code.batch.read().is_writing())
                    on_retry=move |()| code.load()
                />
            }
            .into_any(),
        ),
    })
    .into_any()
}
