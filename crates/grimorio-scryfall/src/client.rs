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
/// Quem pede atrás dos outros insiste menos: cada 429 faz todos esperarem.
const ATTEMPTS_BEHIND: u32 = 2;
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
    /// Até quando vale a vez do último pedido de trás. Quem está na frente não a espera: paga
    /// por ela no intervalo seguinte.
    lent: Cell<Duration>,
    /// Quando o próximo pedido de trás pode sair, depois de uma falha dele.
    rest: Cell<Duration>,
    /// Quantas buscas estão na frente agora, também entre um pedido e outro.
    ahead: Cell<u32>,
}

/// Uma busca de quem espera na tela. Enquanto ela existe, nada sai de trás.
pub(crate) struct Ahead<'a>(&'a Cell<u32>);

impl Drop for Ahead<'_> {
    fn drop(&mut self) {
        self.0.set(self.0.get().saturating_sub(1));
    }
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
            lent: Cell::default(),
            rest: Cell::default(),
            ahead: Cell::default(),
        }
    }

    /// Passa na frente dos pedidos de trás até largar o que volta.
    pub(crate) fn ahead(&self) -> Ahead<'_> {
        self.ahead.set(self.ahead.get() + 1);
        Ahead(&self.ahead)
    }

    pub(crate) async fn wait(&self, time: Duration) {
        self.web.wait(time).await;
    }

    /// `None` quando o Scryfall responde que não achou nada.
    pub(crate) async fn get(&self, path: &str) -> Result<Option<String>, Failure> {
        self.ask(path, None, None).await
    }

    pub(crate) async fn post(&self, path: &str, body: String) -> Result<String, Failure> {
        let answer = self.ask(path, Some(body), None).await?;
        answer.ok_or_else(|| SearchError::Failed(format!("{path}: 404")).into())
    }

    /// O mesmo, atrás de todos os outros. Quando a vez chega, só sai se `is_wanted` ainda diz
    /// que sim.
    pub(crate) async fn post_behind(
        &self,
        path: &str,
        body: String,
        is_wanted: &dyn Fn() -> bool,
    ) -> Result<String, Failure> {
        let answer = self.ask(path, Some(body), Some(is_wanted)).await?;
        answer.ok_or_else(|| SearchError::Failed(format!("{path}: 404")).into())
    }

    /// Como [`Self::get`], atrás de todos os outros.
    pub(crate) async fn get_behind(&self, path: &str) -> Result<Option<String>, Failure> {
        self.ask(path, None, Some(&|| true)).await
    }

    async fn ask(
        &self,
        path: &str,
        body: Option<String>,
        behind: Option<&dyn Fn() -> bool>,
    ) -> Result<Option<String>, Failure> {
        let request = Request {
            url: format!("{BASE}{path}"),
            body,
        };
        let attempts = behind.map_or(ATTEMPTS, |_| ATTEMPTS_BEHIND);
        // A falha de quem está atrás não atrasa a tela.
        let hold = |pause| {
            let of = behind.map_or(&self.next, |_| &self.rest);
            self.hold(of, pause);
        };
        let mut attempt = 1;
        loop {
            match behind {
                Some(is_wanted) => self.turn_behind(is_wanted).await?,
                None => self.turn().await?,
            }
            let error = match self.web.send(request.clone()).await {
                Ok(answer) if answer.status == 200 => return Ok(Some(answer.text)),
                Ok(answer) if answer.status == 404 => return Ok(None),
                Ok(answer) if answer.status == 429 => {
                    let pause = answer.retry_after.unwrap_or(AFTER_LIMIT * attempt);
                    // Este o Scryfall cobra de todos.
                    self.hold(&self.next, pause);
                    SearchError::Busy
                }
                Ok(answer) if answer.status >= 500 => {
                    hold(AFTER_FAILURE * attempt);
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
                    hold(AFTER_FAILURE * attempt);
                    SearchError::Offline
                }
            };
            if attempt == attempts {
                return Err(error.into());
            }
            attempt += 1;
        }
    }

    /// Nada sai antes de passar `pause`.
    fn hold(&self, until: &Cell<Duration>, pause: Duration) {
        until.set(until.get().max(self.web.now() + pause));
    }

    /// Espera a vez. Quem desiste enquanto espera não gasta a vez dos outros.
    async fn turn(&self) -> Result<(), SearchError> {
        loop {
            let now = self.web.now();
            let left = self.next.get().saturating_sub(now);
            if left.is_zero() {
                self.next.set(now.max(self.lent.get()) + INTERVAL);
                return Ok(());
            }
            if left > PATIENCE {
                return Err(SearchError::Busy);
            }
            self.web.wait(left).await;
        }
    }

    /// Espera não haver ninguém na frente. Entre este pedido e o anterior, de quem for, passam
    /// dois intervalos: sobra a vez de quem chegar logo depois, sem passar do limite.
    async fn turn_behind(&self, is_wanted: &dyn Fn() -> bool) -> Result<(), SearchError> {
        loop {
            if !is_wanted() {
                return Err(SearchError::Busy);
            }
            let now = self.web.now();
            let last = self.next.get().max(self.lent.get());
            let free = if last.is_zero() {
                last
            } else {
                last + INTERVAL
            };
            let left = free.max(self.rest.get()).saturating_sub(now);
            if left > PATIENCE {
                return Err(SearchError::Busy);
            }
            if left.is_zero() && self.ahead.get() == 0 {
                self.lent.set(now + INTERVAL);
                return Ok(());
            }
            self.web.wait(left.max(INTERVAL / 2)).await;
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
