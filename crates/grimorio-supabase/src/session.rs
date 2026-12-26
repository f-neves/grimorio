//! A sessão guardada no aparelho e as contas da validade dela.

use std::fmt;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::Secret;

/// Renova antes de vencer, para o pedido não chegar atrasado.
const MARGIN: Duration = Duration::from_secs(90);

/// Onde a sessão fica: um lugar só dela.
pub trait SessionStorage {
    fn get(&self) -> Option<String>;
    /// Se guardou.
    fn set(&self, text: &str) -> bool;
    fn remove(&self);
}

/// Quem entrou.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct User {
    pub id: String,
    pub email: Option<String>,
}

impl fmt::Debug for User {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("User(<oculto>)")
    }
}

/// O que a conta responde ao entrar e ao renovar.
#[derive(Deserialize)]
pub(crate) struct Granted {
    access_token: String,
    refresh_token: String,
    /// Em segundos. A resposta traz também a hora em que vence, mas ela é a do servidor, e a do
    /// aparelho pode ser outra: aqui só se conta o tempo desde a chegada.
    expires_in: u32,
    user: User,
}

/// O texto guardado.
#[derive(Serialize, Deserialize)]
struct Stored {
    /// O endereço de quem a deu. A sessão de outro projeto não vale neste.
    project: String,
    access: String,
    refresh: String,
    /// Em segundos.
    lasts: u32,
    /// Pelo relógio do aparelho, em milissegundos desde 1970.
    came_at: u64,
    user: User,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Session {
    pub(crate) access: Secret,
    pub(crate) refresh: Secret,
    pub(crate) user: User,
    lasts: Duration,
    came_at: Duration,
}

impl Session {
    pub(crate) fn new(granted: Granted, now: Duration) -> Option<Self> {
        let is_empty = granted.access_token.is_empty()
            || granted.refresh_token.is_empty()
            || granted.user.id.is_empty();
        (!is_empty).then(|| Self {
            access: Secret::new(granted.access_token),
            refresh: Secret::new(granted.refresh_token),
            user: granted.user,
            lasts: Duration::from_secs(granted.expires_in.into()),
            came_at: now,
        })
    }

    /// `None` também se ela é de outro projeto.
    pub(crate) fn from_text(text: &str, project: &str) -> Option<Self> {
        let stored: Stored = serde_json::from_str(text).ok()?;
        (stored.project == project).then(|| Self {
            access: Secret::new(stored.access),
            refresh: Secret::new(stored.refresh),
            user: stored.user,
            lasts: Duration::from_secs(stored.lasts.into()),
            came_at: Duration::from_millis(stored.came_at),
        })
    }

    pub(crate) fn to_text(&self, project: &str) -> Option<String> {
        let stored = Stored {
            project: project.to_owned(),
            access: self.access.reveal().to_owned(),
            refresh: self.refresh.reveal().to_owned(),
            lasts: u32::try_from(self.lasts.as_secs()).ok()?,
            came_at: u64::try_from(self.came_at.as_millis()).ok()?,
            user: self.user.clone(),
        };
        serde_json::to_string(&stored).ok()
    }

    /// Ainda vale, pelo que o aparelho sabe. Se o relógio dele voltou para antes da chegada,
    /// não dá para saber.
    pub(crate) fn is_alive(&self, now: Duration) -> bool {
        now.checked_sub(self.came_at)
            .is_some_and(|age| age < self.lasts)
    }

    /// Não está perto de vencer.
    pub(crate) fn is_fresh(&self, now: Duration) -> bool {
        self.is_alive(now + MARGIN.min(self.lasts / 2)) && now >= self.came_at
    }
}
