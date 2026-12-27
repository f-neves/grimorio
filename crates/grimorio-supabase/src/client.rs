use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde_json::json;

use crate::session::{Granted, Session};
use crate::{
    Config, Error, Method, Request, Response, Secret, Select, SessionStorage, Transport,
    Unanswered, User,
};

/// Quantas vezes uma leitura é pedida.
const ATTEMPTS: u32 = 3;
/// Espera depois de uma falha, vezes o número da tentativa.
const AFTER_FAILURE: Duration = Duration::from_secs(1);

/// Parte das linhas de uma tabela.
#[derive(Clone, PartialEq, Eq)]
pub struct Page<T> {
    pub rows: Vec<T>,
    /// Quantas linhas a tabela tinha no pedido, com as que não couberam na página.
    pub total: u64,
}

impl<T> fmt::Debug for Page<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Page")
            .field("rows", &self.rows.len())
            .field("total", &self.total)
            .finish()
    }
}

/// Um projeto do Supabase e a sessão deste aparelho nele.
#[derive(Clone)]
pub struct Supabase {
    config: Config,
    transport: Rc<dyn Transport>,
    storage: Rc<dyn SessionStorage>,
}

impl fmt::Debug for Supabase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Supabase")
            .field("config", &self.config)
            .finish_non_exhaustive()
    }
}

impl Supabase {
    pub fn new(
        config: Config,
        transport: Rc<dyn Transport>,
        storage: Rc<dyn SessionStorage>,
    ) -> Self {
        Self {
            config,
            transport,
            storage,
        }
    }

    /// De quem é a sessão guardada, sem perguntar ao servidor se ela ainda vale.
    pub fn user(&self) -> Option<User> {
        self.stored().map(|session| session.user)
    }

    /// Entra com e-mail e senha. A senha vai no pedido e não fica em lugar nenhum. Com uma
    /// sessão guardada, recusa: ela ficaria aberta no servidor, sem ninguém para encerrá-la.
    pub async fn sign_in(&self, email: &str, password: &Secret) -> Result<User, Error> {
        if self.stored().is_some() {
            return Err(Error::AlreadySignedIn);
        }
        let body = json!({ "email": email.trim(), "password": password.reveal() });
        let session = self.grant("password", &body).await?;
        let error = if self.stored().is_some() {
            // Outra aba entrou durante o pedido.
            Error::AlreadySignedIn
        } else if !self.save(&session) {
            Error::NotSaved
        } else {
            return Ok(session.user);
        };
        // O servidor abriu a sessão, e ninguém vai usá-la.
        let _ = self.close(&session.access).await;
        Err(error)
    }

    /// Sai só deste aparelho. A sessão some daqui de qualquer jeito: o erro diz que o servidor
    /// não confirmou, e que lá ela pode continuar aberta.
    pub async fn sign_out(&self) -> Result<(), Error> {
        let stored = self.stored();
        self.storage.remove();
        let Some(session) = stored else {
            return Ok(());
        };
        // O servidor só encerra com um acesso que ainda valha, e pode achar que venceu antes do
        // que o aparelho contava.
        if session.is_fresh(self.transport.now()) {
            match self.close(&session.access).await {
                Err(error) if error.has_code(&["bad_jwt"]) => {}
                closed => return closed,
            }
        }
        match self.renewed(&session).await {
            Ok(session) => self.close(&session.access).await,
            Err(error) if error.ends_session() => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// Lê uma página, com a sessão deste usuário. A tabela que não deixa ler volta vazia, sem
    /// erro. Se ele saiu ou outro entrou enquanto a resposta vinha, ela é largada.
    pub async fn read<T: DeserializeOwned>(
        &self,
        user: &User,
        select: &Select,
    ) -> Result<Page<T>, Error> {
        let mut session = self.session(user).await?;
        let mut has_renewed = false;
        let mut attempt = 1;
        let response = loop {
            let error = match self.send(self.select(&session, select)).await {
                Ok(response) if response.is_ok() => break response,
                // O servidor diz que venceu antes do que o aparelho contava.
                Ok(response) if response.status == 401 && !has_renewed => {
                    has_renewed = true;
                    session = self.renew(&session, user).await?;
                    continue;
                }
                Ok(response) => Error::of(&response),
                Err(error) => error,
            };
            if attempt == ATTEMPTS || !error.may_pass() {
                return Err(error);
            }
            self.transport.wait(AFTER_FAILURE * attempt).await;
            attempt += 1;
        };
        self.stored_of(user)?;
        let rows = serde_json::from_slice(&response.body);
        let rows = rows.map_err(|_| Error::Unreadable("as linhas"))?;
        let total = response.content_range.as_deref().and_then(total);
        let total = total.ok_or(Error::Unreadable("a contagem"))?;
        Ok(Page { rows, total })
    }

    fn stored(&self) -> Option<Session> {
        Session::from_text(&self.storage.get()?, &self.config.url)
    }

    fn save(&self, session: &Session) -> bool {
        let text = session.to_text(&self.config.url);
        text.is_some_and(|text| self.storage.set(&text))
    }

    /// A sessão guardada, se for deste usuário.
    fn stored_of(&self, user: &User) -> Result<Session, Error> {
        let session = self.stored().ok_or(Error::SignedOut)?;
        if session.user.id == user.id {
            Ok(session)
        } else {
            Err(Error::OtherUser)
        }
    }

    /// A sessão guardada, renovada se estiver para vencer.
    async fn session(&self, user: &User) -> Result<Session, Error> {
        let session = self.stored_of(user)?;
        if session.is_fresh(self.transport.now()) {
            return Ok(session);
        }
        match self.renew(&session, user).await {
            Err(Error::SignedOut) => Err(Error::SignedOut),
            Err(Error::OtherUser) => Err(Error::OtherUser),
            Err(_) if session.is_alive(self.transport.now()) => Ok(session),
            renewed => renewed,
        }
    }

    /// Troca a sessão por uma nova. Outra aba pode ter mexido nela durante o pedido: vale o
    /// que ela deixou.
    async fn renew(&self, old: &Session, user: &User) -> Result<Session, Error> {
        let now = self.stored_of(user)?;
        if now.refresh != old.refresh {
            return Ok(now);
        }
        let renewed = self.renewed(old).await;
        let now = self.stored_of(user)?;
        if now.refresh != old.refresh {
            return Ok(now);
        }
        match renewed {
            Ok(session) => {
                // Sem poder guardar, serve agora. Na próxima vez o servidor ainda aceita a
                // anterior.
                self.save(&session);
                Ok(session)
            }
            Err(error) if error.ends_session() => {
                self.storage.remove();
                Err(Error::SignedOut)
            }
            Err(error) => Err(error),
        }
    }

    /// Uma sessão nova no lugar desta, sem mexer na guardada.
    async fn renewed(&self, old: &Session) -> Result<Session, Error> {
        let body = json!({ "refresh_token": old.refresh.reveal() });
        let session = self.grant("refresh_token", &body).await?;
        if session.user.id == old.user.id {
            Ok(session)
        } else {
            Err(Error::OtherUser)
        }
    }

    async fn grant(&self, how: &str, body: &serde_json::Value) -> Result<Session, Error> {
        let path = format!("/auth/v1/token?grant_type={how}");
        let mut request = self.request(Method::Post, &path, &self.config.key);
        request
            .headers
            .push(("Content-Type", "application/json".to_owned()));
        request.body = Some(body.to_string());
        let response = self.send(request).await?;
        if !response.is_ok() {
            return Err(Error::of(&response));
        }
        let granted: Option<Granted> = serde_json::from_slice(&response.body).ok();
        granted
            .and_then(|granted| Session::new(granted, self.transport.now()))
            .ok_or(Error::Unreadable("a sessão"))
    }

    /// Encerra no servidor só a sessão deste acesso. As de outros aparelhos ficam.
    async fn close(&self, access: &Secret) -> Result<(), Error> {
        let request = self.request(Method::Post, "/auth/v1/logout?scope=local", access);
        let response = self.send(request).await?;
        if response.is_ok() {
            return Ok(());
        }
        let error = Error::of(&response);
        // A sessão já não existe lá. Outra recusa não prova isso.
        if error.has_code(&["session_not_found", "user_not_found"]) {
            Ok(())
        } else {
            Err(error)
        }
    }

    fn select(&self, session: &Session, select: &Select) -> Request {
        let mut request = self.request(Method::Get, &select.path(), &session.access);
        request.headers.push(("Prefer", "count=exact".to_owned()));
        request
    }

    fn request(&self, method: Method, path: &str, access: &Secret) -> Request {
        Request {
            method,
            url: self.config.at(path),
            headers: vec![
                ("apikey", self.config.key.reveal().to_owned()),
                ("Authorization", format!("Bearer {}", access.reveal())),
            ],
            body: None,
        }
    }

    async fn send(&self, request: Request) -> Result<Response, Error> {
        let response = self.transport.send(request).await;
        response.map_err(|why| match why {
            Unanswered::Offline => Error::Offline,
            Unanswered::TooBig => Error::TooBig,
        })
    }
}

/// O total de um `Content-Range`, como `0-24/25` ou `*/0`.
fn total(range: &str) -> Option<u64> {
    range.rsplit_once('/')?.1.parse().ok()
}
