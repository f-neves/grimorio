use crate::Secret;

/// O endereço do projeto e a chave pública. Chegam de quem monta o programa, nunca do código.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    url: String,
    pub(crate) key: Secret,
}

impl Config {
    /// `None` se falta uma das partes ou se o endereço não serve: a senha vai para ele, e por
    /// isso só vale `https`. `http` é aceito para um servidor no próprio computador.
    pub fn new(url: Option<&str>, key: Option<&str>) -> Option<Self> {
        let url = url?.trim().trim_end_matches('/');
        let key = key?.trim();
        let (is_open, host) = match url.strip_prefix("https://") {
            Some(host) => (false, host),
            None => (true, url.strip_prefix("http://")?),
        };
        // Sem usuário, caminho nem consulta: o endereço seria outro do que parece.
        let is_plain = |c: char| c.is_ascii_alphanumeric() || "-.:".contains(c);
        if host.is_empty() || key.is_empty() || !host.chars().all(is_plain) {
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
    use super::Config;

    #[test]
    fn only_a_safe_address_with_a_key() {
        for url in [
            "https://exemplo.invalid",
            " https://exemplo.invalid/ ",
            "http://localhost:54321",
            "http://127.0.0.1",
        ] {
            assert!(Config::new(Some(url), Some("chave")).is_some(), "{url}");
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
            assert!(Config::new(Some(url), Some("chave")).is_none(), "{url}");
        }
        assert!(Config::new(None, Some("chave")).is_none());
    }

    #[test]
    fn the_address_is_joined_without_a_double_slash() {
        let config = Config::new(Some("https://exemplo.invalid/"), Some("chave"));
        let url = config.map(|config| config.at("/rest"));
        assert_eq!(url.as_deref(), Some("https://exemplo.invalid/rest"));
    }
}
