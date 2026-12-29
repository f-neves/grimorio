//! O endereço e a chave da conta que entram na montagem, conferidos antes dela: o que é montado
//! sai publicado. Nenhum valor é mostrado, porque a saída do CI é pública.

use std::path::Path;

use crate::public::published;

const URL: &str = "GRIMORIO_ACCOUNT_URL";
const KEY: &str = "GRIMORIO_ACCOUNT_KEY";

/// Só confere.
pub(crate) fn check() -> Result<(), String> {
    address().map(|_| ())
}

/// Confere e escreve em `out` o que a montagem do aplicativo junta à configuração `tauri`: o
/// mesmo endereço, no fim do `connect-src`. Sem a conta, nada.
pub(crate) fn policy(tauri: &Path, out: &Path) -> Result<(), String> {
    let config = std::fs::read_to_string(tauri).map_err(|e| format!("{}: {e}", tauri.display()))?;
    let text = change(&config, address()?.as_deref())?;
    std::fs::write(out, text).map_err(|e| format!("{}: {e}", out.display()))
}

fn address() -> Result<Option<String>, String> {
    let read = |name: &str| match std::env::var(name) {
        Ok(value) => Ok(Some(value)),
        Err(std::env::VarError::NotPresent) => Ok(None),
        Err(std::env::VarError::NotUnicode(_)) => Err(format!("{name} não é texto")),
    };
    let (url, key) = (read(URL)?, read(KEY)?);
    let account = published(url.as_deref(), key.as_deref());
    let account = account.map_err(|what| format!("{URL} e {KEY}: {what}"))?;
    let with = if account.is_some() { "com" } else { "sem" };
    println!("montagem {with} a conta");
    Ok(account.map(|(url, _)| url.to_owned()))
}

/// Só a chave `connect-src`, com o texto inteiro: a montagem troca o valor, e não o completa.
fn change(config: &str, url: Option<&str>) -> Result<String, String> {
    let parts: Vec<&str> = config.split("\"connect-src\"").collect();
    let [_, rest] = parts[..] else {
        return Err("a configuração do aplicativo não tem um connect-src só".to_owned());
    };
    let policy = rest.trim_start().strip_prefix(':').map(str::trim_start);
    let policy = policy.and_then(|rest| rest.strip_prefix('"')?.split_once('"'));
    let Some((policy, _)) = policy.filter(|(policy, _)| !policy.contains('\\')) else {
        return Err("não se lê o connect-src do aplicativo".to_owned());
    };
    Ok(match url {
        None => "{}\n".to_owned(),
        Some(url) => format!(
            "{{\"app\":{{\"security\":{{\"csp\":{{\"connect-src\":\"{policy} {url}\"}}}}}}}}\n"
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::change;

    const CONFIG: &str = include_str!("../../crates/grimorio-app/tauri.conf.json");

    #[test]
    fn only_the_address_is_added() {
        let url = Some("https://exemplo.invalid");
        // O texto inteiro: o que se perdesse dele tiraria a busca ou o banco do aplicativo.
        let expected = concat!(
            r#"{"app":{"security":{"csp":{"connect-src":"'self' ipc: http://ipc.localhost "#,
            r#"https://api.scryfall.com https://grimorio-previa.grimorio-mtg.workers.dev "#,
            r#"https://exemplo.invalid"}}}}"#,
            "\n"
        );
        assert_eq!(change(CONFIG, url).unwrap(), expected);
        assert_eq!(change(CONFIG, None).unwrap(), "{}\n");
    }

    #[test]
    fn a_config_that_cannot_be_read() {
        for config in [
            "{}",
            r#"{"connect-src": null}"#,
            r#"{"connect-src": ["'self'"]}"#,
            r#"{"connect-src": "a\"b"}"#,
            r#"{"connect-src": "a", "b": {"connect-src": "c"}}"#,
        ] {
            assert!(change(config, None).is_err(), "{config}");
        }
    }
}
