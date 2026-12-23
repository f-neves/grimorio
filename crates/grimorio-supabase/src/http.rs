//! O pedido e a resposta como dados. Quem os leva é o [`Transport`].

use std::fmt;
use std::pin::Pin;
use std::time::Duration;

pub type Pending<T> = Pin<Box<dyn Future<Output = T>>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Request {
    pub method: Method,
    pub url: String,
    pub headers: Vec<(&'static str, String)>,
    /// JSON.
    pub body: Option<String>,
}

/// Sem a consulta, que pode ter nome de carta, sem valor de cabeçalho e sem corpo.
impl fmt::Debug for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<_> = self.headers.iter().map(|(name, _)| name).collect();
        f.debug_struct("Request")
            .field("method", &self.method)
            .field("url", &self.url.split('?').next())
            .field("headers", &names)
            .field("body_bytes", &self.body.as_ref().map(String::len))
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    /// O cabeçalho `Content-Range`, que traz a contagem.
    pub content_range: Option<String>,
    pub body: Vec<u8>,
}

impl Response {
    pub(crate) fn is_ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

/// O corpo da entrada tem a sessão: só o tamanho.
impl fmt::Debug for Response {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Response")
            .field("status", &self.status)
            .field("content_range", &self.content_range)
            .field("body_bytes", &self.body.len())
            .finish()
    }
}

/// Por que um pedido ficou sem resposta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unanswered {
    /// Sem internet, conexão que caiu ou demora demais.
    Offline,
    /// A resposta passou do tamanho que se aceita, e foi largada.
    TooBig,
}

/// A rede e o relógio. Largar a resposta de `send` abandona o pedido.
pub trait Transport {
    fn send(&self, request: Request) -> Pending<Result<Response, Unanswered>>;
    fn wait(&self, time: Duration) -> Pending<()>;
    /// A hora do aparelho, desde 1970. Pode estar errada.
    fn now(&self) -> Duration;
}
