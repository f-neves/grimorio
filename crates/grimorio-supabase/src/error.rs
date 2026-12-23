use std::fmt;

use serde::Deserialize;

use crate::Response;

/// Por que não deu. Nenhum caso leva texto que veio do servidor, a não ser o código do erro.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Nenhuma resposta: sem internet, conexão que caiu ou demora demais.
    Offline,
    /// Pedidos demais em pouco tempo.
    Busy,
    /// E-mail ou senha errados.
    WrongCredentials,
    EmailNotConfirmed,
    /// Não há sessão, ou ela acabou: é preciso entrar de novo.
    SignedOut,
    /// Já há uma sessão neste aparelho: é preciso sair dela antes de entrar.
    AlreadySignedIn,
    /// A sessão agora é de outro usuário.
    OtherUser,
    /// O aparelho não deixou guardar a sessão.
    NotSaved,
    /// O servidor não aceitou o pedido, ou falhou.
    Refused {
        status: u16,
        code: Option<String>,
    },
    /// A resposta passa do tamanho que se aceita.
    TooBig,
    /// A resposta não é o que se esperava. Diz o que faltou.
    Unreadable(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Offline => f.write_str("o servidor não respondeu"),
            Self::Busy => f.write_str("pedidos demais, é preciso esperar"),
            Self::WrongCredentials => f.write_str("e-mail ou senha errados"),
            Self::EmailNotConfirmed => f.write_str("o e-mail da conta não foi confirmado"),
            Self::SignedOut => f.write_str("não há sessão"),
            Self::AlreadySignedIn => f.write_str("já há uma sessão neste aparelho"),
            Self::OtherUser => f.write_str("a sessão é de outro usuário"),
            Self::NotSaved => f.write_str("não foi possível guardar a sessão"),
            Self::Refused { status, code } => {
                write!(f, "o servidor recusou: {status}")?;
                code.iter().try_for_each(|code| write!(f, " ({code})"))
            }
            Self::TooBig => f.write_str("a resposta é grande demais"),
            Self::Unreadable(what) => write!(f, "resposta que não se entende: {what}"),
        }
    }
}

impl std::error::Error for Error {}

impl Error {
    /// De uma resposta que não é de sucesso.
    pub(crate) fn of(response: &Response) -> Self {
        let code = code(&response.body);
        match (response.status, code.as_deref()) {
            (429, _) => Self::Busy,
            (_, Some(code)) if code.starts_with("over_") => Self::Busy,
            (_, Some("invalid_credentials")) => Self::WrongCredentials,
            (_, Some("email_not_confirmed")) => Self::EmailNotConfirmed,
            (status, _) => Self::Refused { status, code },
        }
    }

    /// O servidor disse que a sessão acabou. Outra recusa, como a página de um roteador no
    /// caminho, não prova isso.
    pub(crate) fn ends_session(&self) -> bool {
        self.has_code(&[
            "refresh_token_not_found",
            "refresh_token_already_used",
            "session_not_found",
            "session_expired",
            "user_banned",
            "user_not_found",
        ])
    }

    pub(crate) fn has_code(&self, codes: &[&str]) -> bool {
        let Self::Refused { code, .. } = self else {
            return false;
        };
        code.as_deref().is_some_and(|code| codes.contains(&code))
    }

    /// Outra tentativa pode dar certo.
    pub(crate) fn may_pass(&self) -> bool {
        matches!(self, Self::Offline | Self::Refused { status: 500.., .. })
    }
}

/// O código do erro. O da conta vem em `error_code`, e o do banco, em `code`, que na conta é
/// o número da situação.
#[derive(Deserialize)]
struct Codes {
    error_code: Option<serde_json::Value>,
    code: Option<serde_json::Value>,
}

fn code(body: &[u8]) -> Option<String> {
    let codes: Codes = serde_json::from_slice(body).ok()?;
    let code = [codes.error_code, codes.code];
    let code = code.iter().flatten().find_map(serde_json::Value::as_str)?;
    is_code(code).then(|| code.to_owned())
}

/// `invalid_credentials`, `42501` ou `PGRST301`. Outra coisa pode ser um texto com dados.
fn is_code(code: &str) -> bool {
    let is_word = |c: u8| c.is_ascii_lowercase() || c == b'_';
    let is_sql = |c: u8| c.is_ascii_uppercase() || c.is_ascii_digit();
    match code.strip_prefix("PGRST") {
        Some(number) => number.len() <= 3 && number.bytes().all(|c| c.is_ascii_alphanumeric()),
        None if code.len() == 5 && code.bytes().all(is_sql) => true,
        None => code.len() <= 48 && code.contains('_') && code.bytes().all(is_word),
    }
}
