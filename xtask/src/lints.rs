//! Confere que as crates seguem as regras de compilação do workspace, `forbid(unsafe_code)` à frente.
//! Só a passagem do quadro da câmera tem as próprias, e elas só mudam nesse ponto.

use std::fs;
use std::path::Path;

/// A única sem o `forbid`: exporta o nome que o Java procura (ADR 0002).
const PASSAGE: &str = "crates/grimorio-frame";

const FORBID: &str = "unsafe_code = \"forbid\"";
const DENY: &str = "unsafe_code = \"deny\"";

/// As linhas das seções que começam com `head`, com o nome de cada uma a partir de `lints`, sem
/// comentário nem linha vazia.
fn section(manifest: &str, head: &str) -> Vec<String> {
    let mut is_in = false;
    let mut lines = Vec::new();
    for line in manifest.lines().map(str::trim) {
        if line.starts_with('[') {
            is_in =
                line.starts_with(&format!("[{head}]")) || line.starts_with(&format!("[{head}."));
        }
        if is_in && !line.is_empty() && !line.starts_with('#') {
            lines.push(line.replacen("[workspace.", "[", 1));
        }
    }
    lines
}

/// O que há de errado nas regras de uma crate.
fn problem(path: &str, manifest: &str, shared: &[String]) -> Option<&'static str> {
    let own = section(manifest, "lints");
    if path != PASSAGE {
        let is_shared = own == ["[lints]", "workspace = true"];
        return (!is_shared).then_some("não segue as regras de compilação do workspace");
    }
    let wanted = shared.iter().map(|line| match line.as_str() {
        FORBID => DENY,
        line => line,
    });
    (!wanted.eq(own.iter()))
        .then_some("só o `unsafe_code` pode ser diferente do workspace, e `deny`")
}

/// As crates do workspace fora da regra. Sem workspace na raiz não há o que conferir.
pub(crate) fn check(root: &Path) -> Result<Vec<String>, String> {
    if !root.join("Cargo.toml").is_file() {
        return Ok(Vec::new());
    }
    let read = |path: &str| {
        let file = root.join(path).join("Cargo.toml");
        fs::read_to_string(&file).map_err(|error| format!("{}: {error}", file.display()))
    };
    let shared = section(&read("")?, "workspace.lints");
    let mut found = Vec::new();
    if !shared.iter().any(|line| line == FORBID) {
        found.push(format!("Cargo.toml: falta `{FORBID}`"));
    }
    let folder = fs::read_dir(root.join("crates")).map_err(|error| format!("crates: {error}"))?;
    let mut paths = vec!["xtask".to_owned()];
    for entry in folder {
        let entry = entry.map_err(|error| format!("crates: {error}"))?;
        // A pasta que sobrou de outro ramo não é crate.
        if entry.path().join("Cargo.toml").is_file() {
            paths.push(format!("crates/{}", entry.file_name().to_string_lossy()));
        }
    }
    paths.sort();
    for path in paths {
        let why = problem(&path, &read(&path)?, &shared);
        found.extend(why.map(|why| format!("{path}/Cargo.toml: {why}")));
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT: &str = "[workspace]\n[workspace.lints.rust]\nunsafe_code = \"forbid\"\nunreachable_pub = \"deny\"\n\n[workspace.lints.clippy]\ntodo = \"deny\"\n\n# Outra coisa\n[profile.dev]\ndebug = 1\n";
    const OWN: &str = "[package]\nname = \"a\"\n# Porquê\n[lints.rust]\nunsafe_code = \"deny\"\nunreachable_pub = \"deny\"\n[lints.clippy]\ntodo = \"deny\"\n";

    #[test]
    fn every_crate_but_one_follows_the_workspace() {
        let shared = section(ROOT, "workspace.lints");
        assert_eq!(shared.len(), 5);
        let follows = "[package]\nname = \"a\"\n\n[lints]\nworkspace = true\n";
        assert_eq!(problem("crates/a", follows, &shared), None);
        assert!(problem("crates/a", OWN, &shared).is_some());
        assert!(problem("crates/a", "[package]\nname = \"a\"\n", &shared).is_some());

        assert_eq!(problem(PASSAGE, OWN, &shared), None);
        assert!(problem(PASSAGE, follows, &shared).is_some());
        let allows = OWN.replace("unsafe_code = \"deny\"", "unsafe_code = \"allow\"");
        assert!(problem(PASSAGE, &allows, &shared).is_some());
        let loose = OWN.replace("todo = \"deny\"", "todo = \"allow\"");
        assert!(problem(PASSAGE, &loose, &shared).is_some());
    }

    #[test]
    fn this_repository_passes() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        assert_eq!(check(&root), Ok(Vec::new()));
    }
}
