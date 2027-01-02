//! O que a casca conta à página enquanto a câmera lê. Vai em texto, e nunca leva imagem.

use std::collections::BTreeMap;

use grimorio_core::csv::CardFinish;
use grimorio_core::scan::{Decision, ProxyMark};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Heard {
    /// Já se sabe a carta, e a edição ainda não. `name` é o de sempre; `title`, o que está impresso na
    /// carta, quando é outro e se leu inteiro. Na dúvida, `None`.
    Name {
        reading: u32,
        name: String,
        title: Option<String>,
    },
    /// O número desta abertura, antes de qualquer leitura. A câmera que parou sozinha e volta tem o mesmo.
    Opened(u64),
    /// A primeira leitura desde que a câmera ficou vazia. Vem antes da decisão desta.
    Unbroken { reading: u32, from: u32 },
    /// A última palavra sobre a carta.
    Decision {
        reading: u32,
        decision: Box<Decision>,
    },
    /// A carta saiu da câmera. Nada mais vem dela.
    Gone { reading: u32 },
    /// Só quando muda, e de novo a cada leitura. `None` apaga o aviso. A carta que sai o apaga sem ele.
    Hint(Option<Hint>),
    /// Um sinal de proxy que não veio na última palavra, sempre depois dela.
    Proxy { reading: u32, mark: ProxyMark },
    /// O leitor parou sozinho. A frase é para a tela.
    Stopped(String),
    /// Cada vez que a câmera liga, e cada vez que o zoom muda.
    Zoom(Zoom),
    /// A lanterna está acesa? Cada vez que a câmera liga, e cada vez que muda. `None` se não há.
    Torch(Option<bool>),
    // Estes dois são da tela de medida, que é outra página: o código que os lê não vai na do aplicativo.
    /// Quantos milissegundos se passaram da chegada do primeiro quadro da carta à última palavra sobre
    /// ela, só na tela de medida.
    #[cfg(not(target_arch = "wasm32"))]
    Took { reading: u32, time: f32 },
    /// Os números de um quadro, só na tela de medida.
    #[cfg(not(target_arch = "wasm32"))]
    Measure(Measure),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Hint {
    TooFar,
    TwoCards,
    TooDark,
    Unsteady,
}

/// O que se conta de quem procura o código do computador. O código mesmo nunca vai para a página.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Sought {
    /// Leu-se um que não serve, e a procura continua. De novo, só se o motivo muda.
    Wrong(WrongCode),
    /// Achou, e a câmera já fechou.
    Found,
    /// A câmera parou sozinha, e por quê.
    Stopped(String),
    Zoom(Zoom),
    Torch(Option<bool>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WrongCode {
    /// Não é o do programa que recebe as imagens.
    NotOurs,
    /// O endereço não é de rede de casa.
    NotHome,
}

/// Se dá para mandar as imagens guardadas ao computador agora.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Sent {
    /// Quantas imagens o computador guardou.
    Done(u32),
    /// A rede ou a permissão mudaram desde o código. Nada saiu.
    Blocked(SendGate),
    Failed(SendFault),
}

/// Quantos bytes já saíram, e de quantos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub sent: u64,
    pub total: u64,
}

/// De que carta se avisa com som ou vibração.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SignalKind {
    Entered,
    ToCheck,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Zoom {
    /// O que vale na câmera.
    pub now: f64,
    /// O em que esta lente começa.
    pub start: f64,
    /// Os que se oferecem, do menor ao maior, com o do começo.
    pub choices: Vec<f64>,
}

/// Por que se guarda a imagem de uma leitura.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeepWhy {
    /// A pessoa disse que era outra coisa.
    Corrected,
    /// A pessoa a mandou ler de novo.
    Reread,
    /// Foi para "Para conferir", respondida ou não.
    Doubt,
}

/// O que a pessoa disse que a carta é. O que ela não disse fica vazio.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RightCard {
    /// O nome em inglês.
    pub name: String,
    /// A edição e o número no Scryfall.
    pub print: Option<(String, String)>,
    pub lang: Option<String>,
    pub finish: Option<CardFinish>,
    pub is_proxy: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImageKept {
    Saved,
    /// O quadro já não está na memória.
    NoFrame,
    /// O limite encheu só com corrigidas e relidas.
    Full,
    /// O aparelho está com pouco espaço livre.
    NoSpace,
}

/// As imagens guardadas no aparelho.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptImages {
    /// As corrigidas e as relidas.
    pub corrected: u32,
    pub doubts: u32,
    pub bytes: u64,
    pub limit: u64,
}

/// O que o leitor responde a "ler de novo".
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reread {
    /// A carta ainda está na câmera, e a leitura nova vem sozinha.
    pub is_here: bool,
    /// O que se leu da recusada, só em texto. Vazio se já não se guarda.
    pub report: String,
}

/// Quanto custou cada parte de um quadro, em milissegundos, e como a carta estava nele. O nome e o
/// rodapé andam ao mesmo tempo: a soma das partes passa do total.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Measure {
    pub reading: u32,
    /// A cópia do quadro, na thread da câmera. Fica fora do total.
    pub copying: f32,
    /// Do quadro da câmera à imagem.
    pub color: f32,
    pub outline: f32,
    pub name: f32,
    pub foot: f32,
    /// A linha da direita, nos quadros em que se leu.
    pub maker: Option<f32>,
    /// O acompanhamento e as regras, com o índice.
    pub decide: f32,
    /// Do quadro na mão do leitor até ele ficar livre.
    pub whole: f32,
    pub has_outline: bool,
    /// Quanto da altura do quadro a carta ocupa, de 0 a 1.
    pub height: f32,
    pub sharpness: Option<f32>,
    /// O rodapé deu algum texto.
    pub has_foot: bool,
}

/// Põe em ordem o que vem pelo canal do Tauri, que numera as mensagens de cada abertura e pode
/// trocar uma grande de lugar com as seguintes.
#[derive(Debug)]
pub struct InOrder<T> {
    next: u32,
    early: BTreeMap<u32, T>,
}

impl<T> Default for InOrder<T> {
    fn default() -> Self {
        Self {
            next: 0,
            early: BTreeMap::new(),
        }
    }
}

impl<T> InOrder<T> {
    /// O que já se pode ouvir com a chegada desta.
    pub fn push(&mut self, index: u32, message: T) -> Vec<T> {
        self.early.insert(index, message);
        let mut ready = Vec::new();
        while let Some(message) = self.early.remove(&self.next) {
            self.next += 1;
            ready.push(message);
        }
        ready
    }
}

/// O número das leituras para a tela. A câmera que parou sozinha e abre de novo recomeça do 1, e a
/// tela não sabe disso: para ela, a conta segue.
#[derive(Debug, Clone, Copy, Default)]
pub struct Count {
    before: u32,
    last: u32,
}

impl Count {
    pub fn number(&mut self, reading: u32) -> u32 {
        let number = self.before.saturating_add(reading);
        self.last = self.last.max(number);
        number
    }

    /// O número que o leitor deu a esta leitura. `None` se ela é de antes de a câmera abrir de novo.
    #[must_use]
    pub fn own(self, number: u32) -> Option<u32> {
        number.checked_sub(self.before).filter(|own| *own > 0)
    }

    /// Quantas leituras vieram antes desta abertura.
    #[must_use]
    pub const fn before(self) -> u32 {
        self.before
    }

    /// A câmera abriu de novo.
    #[must_use]
    pub fn again(self) -> Self {
        Self {
            before: self.last,
            last: self.last,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_message_holds_the_next_ones() {
        let mut order = InOrder::default();
        assert_eq!(order.push(1, "b"), [""; 0]);
        assert_eq!(order.push(2, "c"), [""; 0]);
        assert_eq!(order.push(0, "a"), ["a", "b", "c"]);
        assert_eq!(order.push(3, "d"), ["d"]);
    }

    #[test]
    fn a_camera_that_opens_again_goes_on_counting() {
        let mut count = Count::default();
        assert_eq!(
            [count.number(1), count.number(2), count.number(1)],
            [1, 2, 1]
        );
        let mut count = count.again();
        assert_eq!([count.number(1), count.number(2)], [3, 4]);
        assert_eq!([count.own(4), count.own(2)], [Some(2), None]);
        // Sem carta nenhuma entre uma abertura e outra.
        let mut count = count.again().again();
        assert_eq!(count.number(1), 5);
    }
}
