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
    let Some(claims) = text_of(claims) else {
        return Role::Unknown;
    };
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

/// Os campos de um JWT, sem espaços.
fn text_of(claims: &[u8]) -> Option<String> {
    let mut claims = String::from_utf8_lossy(&decode(claims)?).into_owned();
    claims.retain(|c| !c.is_whitespace());
    claims.starts_with('{').then_some(claims)
}

/// Se a chave é deste projeto. O JWT diz o dele em `ref`; a chave nova não diz de quem é.
fn is_of(key: &str, project: &str) -> bool {
    let Some(claims) = key.split('.').nth(1) else {
        return true;
    };
    let claims = text_of(claims.as_bytes()).unwrap_or_default();
    let project = format!("\"{project}\"");
    let mut projects = claims.split("\"ref\":").skip(1).peekable();
    projects.peek().is_some() && projects.all(|rest| rest.starts_with(&project))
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
        (Some(url), Some(key)) => {
            let project = project(url).ok_or(
                "o endereço da conta não é https://, as 20 letras do projeto e .supabase.co",
            )?;
            if !is_public(key) {
                return Err("a chave da conta não é a pública");
            }
            if !is_of(key, project) {
                return Err("a chave da conta não é do projeto do endereço");
            }
            Ok(Some((url, key)))
        }
    }
}

/// O projeto do endereço, que não pode ter mais nada: é para ele que a senha vai, e o mesmo
/// texto entra na política de segurança do aplicativo.
fn project(url: &str) -> Option<&str> {
    let project = url.strip_prefix("https://")?.strip_suffix(".supabase.co")?;
    let is_project = project.len() == 20 && project.chars().all(|c| c.is_ascii_lowercase());
    is_project.then_some(project)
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

    const KEY: &str = "sb_publishable_inventada";
    const URL: &str = "https://projetoinventadoabcd.supabase.co";

    #[test]
    fn only_the_address_of_a_project_is_published() {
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
            "https://supabase.co",
            "https://.supabase.co",
            "http://projetoinventadoabcd.supabase.co",
            "http://localhost:54321",
            "https://127.0.0.1",
            // Letra a menos, a mais, trocada de caixa, número e sinal.
            "https://projetoinventadoabc.supabase.co",
            "https://projetoinventadoabcde.supabase.co",
            "https://Projetoinventadoabcd.supabase.co",
            "https://projetoinventadoabc1.supabase.co",
            "https://projetoinventado-abc.supabase.co",
            "https://*.supabase.co",
            // Outro servidor.
            "https://projetoinventadoabcd.supabase.com",
            "https://projetoinventadoabcd.supabase.co.exemplo.invalid",
            "https://projetoinventadoabcd.supabasee.co",
            "https://projetoinventadoabcd-supabase.co",
            "https://a.projetoinventadoabcd.supabase.co",
            "https://exemplo.invalid/projetoinventadoabcd.supabase.co",
            "https://exemplo.invalid#.supabase.co",
            "https://ana:senha@projetoinventadoabcd.supabase.co",
            "https://projetoinventadoabcd.supabase.co/",
            "https://projetoinventadoabcd.supabase.co/rest",
            "https://projetoinventadoabcd.supabase.co:5432",
            "https://projetoinventadoabcd.supabase.co?a=b",
            "https://projetoinventadoabcd.supabase.co#a",
            "https://projetoinventadoabcd.supabase.co.",
            "https://projetoinventadoabcd.supabase.co; script-src *",
            "https://projetoinventadoabcd.supabase.co https://outro.invalid",
            "https://projetoinventadoabcd.supabase.co\"",
            "https://projetoinventadoabcd.supabase.co\n",
        ] {
            let error = published(Some(url), Some(KEY)).unwrap_err();
            assert!(url.trim().len() < 9 || !error.contains(url), "{url}");
        }
    }

    #[test]
    fn the_key_is_of_the_project_of_the_address() {
        let is_published = |claims: &str| {
            let key = format!("{HEAD}.{claims}.assinatura");
            assert!(is_public(&key), "{claims}");
            published(Some(URL), Some(&key)).is_ok()
        };
        // {"ref":"projetoinventadoabcd","role":"anon"}
        assert!(is_published(
            "eyJyZWYiOiJwcm9qZXRvaW52ZW50YWRvYWJjZCIsInJvbGUiOiJhbm9uIn0"
        ));
        for claims in [
            // {"ref":"outroprojetoinventad","role":"anon"}
            "eyJyZWYiOiJvdXRyb3Byb2pldG9pbnZlbnRhZCIsInJvbGUiOiJhbm9uIn0",
            // {"ref":"outroprojetoinventad","a":{"ref":"projetoinventadoabcd"},"role":"anon"}
            "eyJyZWYiOiJvdXRyb3Byb2pldG9pbnZlbnRhZCIsImEiOnsicmVmIjoicHJvamV0b2ludmVudGFkb2FiY2QifSwicm9sZSI6ImFub24ifQ",
            // Não diz de que projeto é.
            ANON,
        ] {
            assert!(!is_published(claims), "{claims}");
        }
    }
}
