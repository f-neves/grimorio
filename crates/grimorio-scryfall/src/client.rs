//! A ligação com o Scryfall: a vez de cada pedido e o que fazer quando falha.

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use grimorio_core::search::{Search, SearchError};

const BASE: &str = "https://api.scryfall.com";

/// Entre o começo de um pedido e o do seguinte. O Scryfall aceita 2 por segundo
/// nas buscas e nas listas, que são tudo o que se usa daqui.
pub const INTERVAL: Duration = Duration::from_millis(500);

const ATTEMPTS: u32 = 3;
/// Espera depois de uma falha, vezes o número da tentativa.
const AFTER_FAILURE: Duration = Duration::from_millis(300);
/// O mesmo depois de um 429 que não diz quanto esperar.
const AFTER_LIMIT: Duration = Duration::from_secs(2);
/// Espera maior que esta volta logo como `Busy`, para a tela contar ao usuário.
const PATIENCE: Duration = Duration::from_secs(30);

/// Um pedido. Com corpo, é um `POST` de JSON.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub url: String,
    pub body: Option<String>,
}

/// O que o servidor respondeu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub status: u16,
    /// Do cabeçalho `Retry-After`. O navegador só o mostra se o servidor deixar.
    pub retry_after: Option<Duration>,
    pub text: String,
}

/// Nenhuma resposta: sem internet, conexão que caiu ou demora demais.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unreachable;

/// A rede e o relógio. Largar a resposta de `send` abandona o pedido.
pub trait Web {
    fn send(&self, request: Request) -> Search<Result<Answer, Unreachable>>;
    fn wait(&self, time: Duration) -> Search<()>;
    /// Tempo desde um começo qualquer, que nunca volta atrás.
    fn now(&self) -> Duration;
}

/// Por que um pedido não teve resposta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Failure {
    /// O Scryfall não aceita este pedido. Os outros podem passar.
    Refused(SearchError),
    /// Os outros pedidos também não vão passar agora.
    Down(SearchError),
}

impl From<SearchError> for Failure {
    fn from(error: SearchError) -> Self {
        Self::Down(error)
    }
}

impl From<Failure> for SearchError {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Refused(error) | Failure::Down(error) => error,
        }
    }
}

pub(crate) struct Client {
    web: Rc<dyn Web>,
    /// Quando o próximo pedido pode sair.
    next: Cell<Duration>,
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field("next", &self.next)
            .finish_non_exhaustive()
    }
}

impl Client {
    pub(crate) fn new(web: Rc<dyn Web>) -> Self {
        Self {
            web,
            next: Cell::default(),
        }
    }

    pub(crate) async fn wait(&self, time: Duration) {
        self.web.wait(time).await;
    }

    /// `None` quando o Scryfall responde que não achou nada.
    pub(crate) async fn get(&self, path: &str) -> Result<Option<String>, Failure> {
        self.ask(path, None).await
    }

    pub(crate) async fn post(&self, path: &str, body: String) -> Result<String, Failure> {
        let answer = self.ask(path, Some(body)).await?;
        answer.ok_or_else(|| SearchError::Failed(format!("{path}: 404")).into())
    }

    async fn ask(&self, path: &str, body: Option<String>) -> Result<Option<String>, Failure> {
        let request = Request {
            url: format!("{BASE}{path}"),
            body,
        };
        let mut attempt = 1;
        loop {
            self.turn().await?;
            let error = match self.web.send(request.clone()).await {
                Ok(answer) if answer.status == 200 => return Ok(Some(answer.text)),
                Ok(answer) if answer.status == 404 => return Ok(None),
                Ok(answer) if answer.status == 429 => {
                    let pause = answer.retry_after.unwrap_or(AFTER_LIMIT * attempt);
                    self.hold(pause);
                    SearchError::Busy
                }
                Ok(answer) if answer.status >= 500 => {
                    self.hold(AFTER_FAILURE * attempt);
                    SearchError::Failed(format!("{path}: {}", answer.status))
                }
                Ok(answer) => {
                    let error = SearchError::Failed(format!("{path}: {}", answer.status));
                    // Pedido malfeito ou grande demais. O resto, como um bloqueio, vale
                    // para todos.
                    let is_refusal = matches!(answer.status, 400 | 413 | 414 | 422);
                    return Err(if is_refusal {
                        Failure::Refused(error)
                    } else {
                        Failure::Down(error)
                    });
                }
                Err(Unreachable) => {
                    self.hold(AFTER_FAILURE * attempt);
                    SearchError::Offline
                }
            };
            if attempt == ATTEMPTS {
                return Err(error.into());
            }
            attempt += 1;
        }
    }

    /// Ninguém pede nada antes de passar `pause`.
    fn hold(&self, pause: Duration) {
        self.next.set(self.next.get().max(self.web.now() + pause));
    }

    /// Espera a vez. Quem desiste enquanto espera não gasta a vez dos outros.
    async fn turn(&self) -> Result<(), SearchError> {
        loop {
            let now = self.web.now();
            let left = self.next.get().saturating_sub(now);
            if left.is_zero() {
                self.next.set(now + INTERVAL);
                return Ok(());
            }
            if left > PATIENCE {
                return Err(SearchError::Busy);
            }
            self.web.wait(left).await;
        }
    }
}

/// Texto para dentro de um endereço.
pub(crate) fn encode(text: &str) -> String {
    use fmt::Write as _;
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            // Escrever num texto não falha.
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}
