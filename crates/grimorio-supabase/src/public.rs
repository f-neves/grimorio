//! O que pode sair publicado: a chave pública e o endereço da conta.
//!
//! Só com a biblioteca padrão: o `xtask`, que não tem dependências, inclui este arquivo e
//! confere os valores antes da montagem e o site depois dela, com a mesma regra.

/// A quem serve uma chave, pelo papel escrito nela.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Role {
    /// `anon`, a pública.
    Anon,
    /// Outro. A de serviço abre a conta de todos.
    Other,
    /// Não é um JWT, ou não diz papel nenhum.
    Unknown,
}

/// O papel de um JWT, pela segunda parte dele.
pub(crate) fn role(claims: &[u8]) -> Role {
    const NAME: &str = "\"role\":";
    let Some(claims) = decode(claims) else {
        return Role::Unknown;
    };
    let mut claims = String::from_utf8_lossy(&claims).into_owned();
    claims.retain(|c| !c.is_whitespace());
    if !claims.starts_with('{') {
        return Role::Unknown;
    }
    // Com escape, o nome do campo pode estar escrito de outro jeito.
    if claims.contains('\\') {
        return Role::Other;
    }
    let mut roles = claims.split(NAME).skip(1).peekable();
    if roles.peek().is_none() {
        Role::Unknown
    } else if roles.all(|rest| rest.starts_with("\"anon\"")) {
        Role::Anon
    } else {
        Role::Other
    }
}

/// Base64 de endereço, sem o `=` do fim.
pub(crate) fn decode(text: &[u8]) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let (mut bits, mut count) = (0_u32, 0);
    for byte in text {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'-' => 62,
            b'_' => 63,
            _ => return None,
        };
        bits = (bits << 6 | u32::from(value)) & 0xffff;
        count += 6;
        if count >= 8 {
            count -= 8;
            bytes.push(u8::try_from(bits >> count & 0xff).ok()?);
        }
    }
    Some(bytes)
}

/// A chave pública nova, ou a antiga, que é um JWT com o papel `anon`.
pub(crate) fn is_public(key: &str) -> bool {
    let is_plain = |text: &str| {
        let is_letter = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
        !text.is_empty() && text.chars().all(is_letter)
    };
    if let Some(rest) = key.strip_prefix("sb_publishable_") {
        return is_plain(rest);
    }
    let parts: Vec<&str> = key.split('.').collect();
    let [head, claims, signature] = parts[..] else {
        return false;
    };
    [head, claims, signature].into_iter().all(is_plain) && role(claims.as_bytes()) == Role::Anon
}

/// O endereço e a chave com que se monta o que vai publicado, conferidos. Sem nenhum dos dois,
/// `None`: monta-se sem a conta. O erro diz qual está errado, e nunca o valor.
pub(crate) fn published<'a>(
    url: Option<&'a str>,
    key: Option<&'a str>,
) -> Result<Option<(&'a str, &'a str)>, &'static str> {
    // O GitHub entrega vazia a variável que não existe.
    let given = |value: Option<&'a str>| value.filter(|value| !value.is_empty());
    match (given(url), given(key)) {
        (None, None) => Ok(None),
        (None, Some(_)) => Err("há chave da conta, mas falta o endereço"),
        (Some(_), None) => Err("há endereço da conta, mas falta a chave"),
        (Some(url), Some(_)) if !is_address(url) => {
            Err("o endereço da conta não é https:// mais o nome do servidor, sem barra no fim")
        }
        (Some(_), Some(key)) if !is_public(key) => Err("a chave da conta não é a pública"),
        (Some(url), Some(key)) => Ok(Some((url, key))),
    }
}

/// `https://` e o nome de um servidor, em minúsculas e mais nada: o mesmo texto entra na
/// política de segurança do aplicativo.
fn is_address(url: &str) -> bool {
    let Some(host) = url.strip_prefix("https://") else {
        return false;
    };
    let is_letter = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    let labels: Vec<&str> = host.split('.').collect();
    let is_label = |label: &&str| !label.is_empty() && label.chars().all(is_letter);
    // Terminado em número é um IP.
    let is_name = |last: &&str| last.starts_with(|c: char| c.is_ascii_lowercase());
    labels.len() > 1 && labels.iter().all(is_label) && labels.last().is_some_and(is_name)
}

#[cfg(test)]
mod tests {
    use super::{Role, decode, is_public, published, role};

    // Inventados, sem assinatura: {"alg":"HS256"} e depois {"role":"..."}.
    const HEAD: &str = "eyJhbGciOiJIUzI1NiJ9";
    const ANON: &str = "eyJyb2xlIjoiYW5vbiJ9";
    const SERVICE: &str = "eyJyb2xlIjoic2VydmljZV9yb2xlIn0";
    /// `{"role":"service_role","a":{"role":"anon"}}`
    const BOTH: &str = "eyJyb2xlIjoic2VydmljZV9yb2xlIiwiYSI6eyJyb2xlIjoiYW5vbiJ9fQ";
    /// `{"r\u006fle":"service_role","role":"anon"}`
    const ESCAPED: &str = "eyJyXHUwMDZmbGUiOiJzZXJ2aWNlX3JvbGUiLCJyb2xlIjoiYW5vbiJ9";

    #[test]
    fn the_role_of_a_key() {
        let text = |part: &str| String::from_utf8(decode(part.as_bytes()).unwrap()).unwrap();
        assert_eq!(text(HEAD), r#"{"alg":"HS256"}"#);
        assert_eq!(text(BOTH), r#"{"role":"service_role","a":{"role":"anon"}}"#);
        assert_eq!(
            text(ESCAPED),
            r#"{"r\u006fle":"service_role","role":"anon"}"#
        );
        for (claims, expected) in [
            (ANON, Role::Anon),
            (SERVICE, Role::Other),
            (BOTH, Role::Other),
            (ESCAPED, Role::Other),
            (HEAD, Role::Unknown),
            ("%", Role::Unknown),
            ("", Role::Unknown),
        ] {
            assert_eq!(role(claims.as_bytes()), expected, "{claims}");
        }
    }

    #[test]
    fn only_the_public_key() {
        assert!(is_public("sb_publishable_Inventada-1_2"));
        assert!(is_public(&format!("{HEAD}.{ANON}.assina-tura_1")));
        for key in [
            String::new(),
            "senha-do-banco".to_owned(),
            "sb_secret_inventada".to_owned(),
            "sb_publishable_".to_owned(),
            "sb_publishable_a b".to_owned(),
            "sb_publishable_a'b".to_owned(),
            "sb_publishable_a\n".to_owned(),
            // Um segredo do JWT, em base64 comum, e um endereço do banco com a senha.
            "c2VncmVkbyBpbnZlbnRhZG8gZG8gand0/+==".to_owned(),
            "postgresql://postgres:senha@db.exemplo.invalid:5432/postgres".to_owned(),
            format!("{HEAD}.{SERVICE}.assinatura"),
            format!("{HEAD}.{BOTH}.assinatura"),
            format!("{HEAD}.{HEAD}.assinatura"),
            format!("{HEAD}.{ANON}."),
            format!("{HEAD}.{ANON}.assina+tura"),
            format!("{HEAD}.{ANON}.assinatura.mais"),
            format!("{HEAD}.{ANON}"),
            format!(".{ANON}.assinatura"),
        ] {
            assert!(!is_public(&key), "{key}");
        }
    }

    #[test]
    fn only_a_plain_address_is_published() {
        const KEY: &str = "sb_publishable_inventada";
        const URL: &str = "https://conta-1.exemplo.invalid";
        assert_eq!(published(Some(URL), Some(KEY)), Ok(Some((URL, KEY))));
        for nothing in [None, Some("")] {
            assert_eq!(published(nothing, nothing), Ok(None));
            assert!(published(Some(URL), nothing).is_err());
            assert!(published(nothing, Some(KEY)).is_err());
        }
        assert!(published(Some(URL), Some("senha-do-banco")).is_err());
        for url in [
            " ",
            "senha-do-banco",
            "https://",
            "https://exemplo",
            "http://exemplo.invalid",
            "http://localhost:54321",
            "https://127.0.0.1",
            "https://exemplo.invalid/",
            "https://exemplo.invalid/caminho",
            "https://exemplo.invalid:5432",
            "https://ana:senha@exemplo.invalid",
            "https://exemplo.invalid?a=b",
            "https://exemplo.invalid#a",
            "https://*.exemplo.invalid",
            "https://exemplo..invalid",
            "https://exemplo.invalid.",
            "https://Exemplo.invalid",
            "https://exemplo.invalid; script-src *",
            "https://exemplo.invalid https://outro.invalid",
            "https://exemplo.invalid\"",
            "https://exemplo.invalid'",
            "https://exemplo.invalid\n",
        ] {
            let error = published(Some(url), Some(KEY)).unwrap_err();
            assert!(url.trim().len() < 9 || !error.contains(url), "{url}");
        }
    }
}
