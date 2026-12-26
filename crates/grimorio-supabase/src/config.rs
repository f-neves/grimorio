use crate::Secret;
use crate::public::{is_public, published};

/// O endereço do projeto e a chave pública. Chegam de quem monta o programa, nunca do código.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub(crate) url: String,
    pub(crate) key: Secret,
}

impl Config {
    /// O que entrou na montagem, em `GRIMORIO_ACCOUNT_URL` e `GRIMORIO_ACCOUNT_KEY`. `None` se
    /// ela foi feita sem a conta. O `cargo xtask account` já recusou antes o que não serve.
    pub fn built_in() -> Option<Self> {
        let url = option_env!("GRIMORIO_ACCOUNT_URL");
        let (url, key) = published(url, option_env!("GRIMORIO_ACCOUNT_KEY")).ok()??;
        Self::new(Some(url), Some(key))
    }

    /// `None` se falta uma das partes ou se o endereço não serve: a senha vai para ele, e por
    /// isso só vale `https`. `http` é aceito para um servidor no próprio computador. `None`
    /// também se a chave não é a pública: a de serviço abre a conta de todos, e aqui sairia
    /// dentro da página.
    pub fn new(url: Option<&str>, key: Option<&str>) -> Option<Self> {
        let url = url?.trim().trim_end_matches('/');
        let key = key?.trim();
        let (is_open, host) = match url.strip_prefix("https://") {
            Some(host) => (false, host),
            None => (true, url.strip_prefix("http://")?),
        };
        // Sem usuário, caminho nem consulta: o endereço seria outro do que parece.
        let is_plain = |c: char| c.is_ascii_alphanumeric() || "-.:".contains(c);
        if host.is_empty() || !is_public(key) || !host.chars().all(is_plain) {
            return None;
        }
        let name = host.split(':').next().unwrap_or_default();
        if is_open && !["localhost", "127.0.0.1"].contains(&name) {
            return None;
        }
        Some(Self {
            url: url.to_owned(),
            key: Secret::new(key),
        })
    }

    pub(crate) fn at(&self, path: &str) -> String {
        format!("{}{path}", self.url)
    }
}

#[cfg(test)]
mod tests {
    use base64::Engine as _;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;

    use super::Config;

    const KEY: &str = "sb_publishable_inventada";

    #[test]
    fn only_the_public_key() {
        let jwt = |claims: &str| format!("e30.{}.assinatura", URL_SAFE_NO_PAD.encode(claims));
        let is_accepted = |key: &str| Config::new(Some("https://a.invalid"), Some(key)).is_some();
        assert!(is_accepted(KEY));
        assert!(is_accepted(&jwt(r#"{"iss":"supabase","role":"anon"}"#)));
        for key in [
            "sb_secret_inventada".to_owned(),
            "sb_publishable_".to_owned(),
            "outra".to_owned(),
            jwt(r#"{"role":"service_role"}"#),
            jwt(r#"{"role":"authenticated"}"#),
            jwt(r#"{"iss":"supabase"}"#),
            jwt("anon"),
            format!("{}.mais", jwt(r#"{"role":"anon"}"#)),
            "e30.%.assinatura".to_owned(),
        ] {
            assert!(!is_accepted(&key), "{key}");
        }
    }

    #[test]
    fn only_a_safe_address_with_a_key() {
        for url in [
            "https://exemplo.invalid",
            " https://exemplo.invalid/ ",
            "http://localhost:54321",
            "http://127.0.0.1",
        ] {
            assert!(Config::new(Some(url), Some(KEY)).is_some(), "{url}");
            assert!(Config::new(Some(url), Some(" ")).is_none(), "{url}");
            assert!(Config::new(Some(url), None).is_none(), "{url}");
        }
        for url in [
            "",
            "https://",
            "exemplo.invalid",
            "ftp://exemplo.invalid",
            "http://exemplo.invalid",
            "http://localhost.exemplo.invalid",
            "http://localhost@exemplo.invalid",
            "http://127.0.0.10",
            "https://exemplo.invalid@outro.invalid",
            "https://exemplo.invalid/caminho",
            "https://exemplo.invalid?a=b",
        ] {
            assert!(Config::new(Some(url), Some(KEY)).is_none(), "{url}");
        }
        assert!(Config::new(None, Some(KEY)).is_none());
    }

    #[test]
    fn the_address_is_joined_without_a_double_slash() {
        let config = Config::new(Some("https://exemplo.invalid/"), Some(KEY));
        let url = config.map(|config| config.at("/rest"));
        assert_eq!(url.as_deref(), Some("https://exemplo.invalid/rest"));
    }
}
