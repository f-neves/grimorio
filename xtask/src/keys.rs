//! O que sai publicado é lido por qualquer um: nele só pode haver a chave pública da conta. A
//! chave de serviço abre a conta de todos.

use std::path::{Path, PathBuf};

use crate::public::{Role, decode, role};

/// O começo da chave secreta do Supabase.
const SECRET: &[u8] = b"sb_secret_";
/// O começo de um JWT: `{"` em base64.
const JWT: &[u8] = b"eyJ";

/// Confere todos os arquivos da pasta montada.
pub(crate) fn run(dist: &Path) -> Result<(), String> {
    let mut files = Vec::new();
    collect(dist, &mut files).map_err(|e| format!("{}: {e}", dist.display()))?;
    if files.is_empty() {
        return Err(format!("{}: pasta vazia", dist.display()));
    }
    let mut problems = Vec::new();
    for path in &files {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        if let Some(what) = check(&bytes) {
            // Sem mostrar a chave: a saída do CI é pública.
            problems.push(format!("{}: {what}", path.display()));
        }
    }
    if problems.is_empty() {
        println!("{} arquivos sem chave secreta", files.len());
        Ok(())
    } else {
        Err(problems.join("\nerro: "))
    }
}

fn collect(dir: &Path, files: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            collect(&entry.path(), files)?;
        } else {
            files.push(entry.path());
        }
    }
    Ok(())
}

fn check(bytes: &[u8]) -> Option<&'static str> {
    if bytes.windows(SECRET.len()).any(|part| part == SECRET) {
        return Some("chave secreta do Supabase");
    }
    let starts = bytes.windows(JWT.len()).enumerate();
    let mut starts = starts.filter(|(_, part)| *part == JWT);
    let is_wrong = starts.any(|(at, _)| is_wrong_jwt(bytes.get(at..).unwrap_or_default()));
    is_wrong.then_some("chave da conta com papel diferente de anon")
}

/// O texto que começa aqui é um JWT com um papel, e ele não é o público.
fn is_wrong_jwt(text: &[u8]) -> bool {
    let mut parts = text.splitn(3, |byte| *byte == b'.');
    let (Some(head), Some(claims), Some(_)) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    decode(head).is_some() && role(claims) == Role::Other
}

#[cfg(test)]
mod tests {
    use super::check;

    /// `{"alg":"HS256"}`, e depois `{"role":"..."}`. Inventados, sem assinatura.
    const HEAD: &str = "eyJhbGciOiJIUzI1NiJ9";
    const ANON: &str = "eyJyb2xlIjoiYW5vbiJ9";
    const SERVICE: &str = "eyJyb2xlIjoic2VydmljZV9yb2xlIn0";

    #[test]
    fn only_the_public_key_goes_out() {
        let found = |text: &str| check(text.as_bytes()).is_some();
        for text in [
            String::new(),
            "sb_publishable_abc".to_owned(),
            format!("{HEAD}.{ANON}.assinatura"),
            // Texto que só parece, e JWT que não é de conta.
            "eyJ".to_owned(),
            format!("{HEAD}.{SERVICE}"),
            format!("{HEAD}.{HEAD}.assinatura"),
        ] {
            assert!(!found(&text), "{text}");
        }
        for text in [
            "sb_secret_abc".to_owned(),
            format!("{HEAD}.{SERVICE}.assinatura"),
            // Colado a outros textos, como fica no WebAssembly, e depois de uma boa.
            format!("outro texto{HEAD}.{SERVICE}.assinaturamais texto"),
            format!("{HEAD}.{ANON}.assinatura {HEAD}.{SERVICE}.assinatura"),
        ] {
            assert!(found(&text), "{text}");
        }
    }
}
