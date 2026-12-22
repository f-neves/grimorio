//! Varredura do que não pode entrar no repositório: termos proibidos,
//! travessão, chave de assinatura, ambiente local e banco de dados.
//!
//! Olha o conteúdo e o nome dos arquivos versionados, a mensagem, o autor e o
//! committer de cada commit, e o nome de todo arquivo que já entrou no
//! histórico: apagar uma chave num commit seguinte não a tira do repositório.
//!
//! Os termos são montados por partes (`concat!`) para que este arquivo não seja
//! ele mesmo um achado.

use std::collections::BTreeSet;
use std::fmt;
use std::io::ErrorKind;
use std::process::Command;

/// Termos procurados como trecho, em qualquer posição, sem diferença de caixa.
const SUBSTRINGS: &[&str] = &[
    concat!("cla", "ude"),
    concat!("anthro", "pic"),
    concat!("co", "dex"),
    concat!("open", "ai"),
    concat!("cha", "tgpt"),
    concat!("copi", "lot"),
    concat!("gem", "ini"),
    concat!("co-authored", "-by"),
    concat!("generated ", "with"),
    concat!("c2", "pa"),
    concat!("trained", "algorithmic", "media"),
];

/// Termos curtos, procurados só como palavra inteira.
const WORDS: &[&str] = &[concat!("g", "pt"), concat!("l", "lm")];

/// Termos procurados em arquivo binário (metadado de imagem, por exemplo).
const BINARY_MARKERS: &[&str] = &[
    concat!("cla", "ude"),
    concat!("anthro", "pic"),
    concat!("open", "ai"),
    concat!("cha", "tgpt"),
    concat!("trained", "algorithmic", "media"),
];

/// Cartas de Magic cujo nome contém um termo proibido, como nome e como trecho
/// de endereço do Scryfall. Passam só no conteúdo de arquivo.
const CARD_NAMES: &[&str] = &[
    "codex shredder",
    "codex-shredder",
    "barrin's codex",
    "barrins-codex",
    "jodah's codex",
    "jodahs-codex",
    "ravenous codex",
    "ravenous-codex",
    "vociferous codex",
    "vociferous-codex",
    "gemini engine",
    "gemini-engine",
];

const EM_DASH: char = '\u{2014}';

/// Um achado: onde e o quê.
#[derive(Debug, PartialEq, Eq)]
struct Finding {
    place: String,
    what: String,
}

impl Finding {
    fn new(place: &str, what: impl Into<String>) -> Self {
        Self {
            place: place.to_string(),
            what: what.into(),
        }
    }
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.place, self.what)
    }
}

/// Procura `word` em `text` sem letra colada antes nem depois.
fn has_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(start, found)| {
        let before = text[..start].chars().next_back();
        let after = text[start + found.len()..].chars().next();
        !before.is_some_and(char::is_alphabetic) && !after.is_some_and(char::is_alphabetic)
    })
}

/// Varre um texto qualquer: mensagem de commit, nome ou conteúdo de arquivo.
fn scan_text(place: &str, text: &str) -> Vec<Finding> {
    let lower = text.to_lowercase();
    let substrings = SUBSTRINGS.iter().filter(|t| lower.contains(**t));
    let words = WORDS.iter().filter(|t| has_word(&lower, t));
    let mut found: Vec<Finding> = substrings
        .chain(words)
        .map(|term| Finding::new(place, format!("termo proibido \"{term}\"")))
        .collect();
    if text.contains(EM_DASH) {
        found.push(Finding::new(place, "travessão"));
    }
    found
}

/// Diz por que um arquivo não pode ser versionado, olhando só o nome.
fn forbidden_file(path: &str) -> Option<&'static str> {
    let lower = path.to_lowercase();
    let name = lower.rsplit('/').next().unwrap_or(&lower);
    let ends = |suffixes: &[&str]| suffixes.iter().any(|s| name.ends_with(s));
    if ends(&[".jks", ".keystore"]) || name == "keystore.properties" {
        Some("arquivo de chave de assinatura")
    } else if name == ".env" || name.starts_with(".env.") {
        Some("arquivo de ambiente local")
    } else if ends(&[".db", ".db-wal", ".db-shm"]) {
        Some("banco de dados")
    } else if name == "agents.md" {
        Some("arquivo de instruções local")
    } else {
        None
    }
}

/// Varre um arquivo versionado: nome e conteúdo.
fn scan_file(path: &str, bytes: &[u8]) -> Vec<Finding> {
    let mut found = scan_text(&format!("{path} (nome)"), path);
    found.extend(forbidden_file(path).map(|why| Finding::new(path, why)));
    if let Ok(text) = std::str::from_utf8(bytes) {
        let text = CARD_NAMES
            .iter()
            .fold(text.to_lowercase(), |text, name| text.replace(name, " "));
        for finding in scan_text(path, &text) {
            found.push(finding);
        }
    } else {
        let lower = bytes.to_ascii_lowercase();
        let markers = BINARY_MARKERS
            .iter()
            .filter(|m| lower.windows(m.len()).any(|w| w == m.as_bytes()));
        found.extend(markers.map(|m| Finding::new(path, format!("termo proibido \"{m}\""))));
    }
    found
}

/// Varre um commit no formato `hash\nautor\ncommitter\nmensagem`.
fn scan_commit(entry: &str) -> Vec<Finding> {
    let (hash, rest) = entry.split_once('\n').unwrap_or((entry, ""));
    let short = hash.get(..10).unwrap_or(hash);
    scan_text(&format!("commit {short}"), rest)
}

/// Arquivos proibidos que entraram no histórico e já não estão na árvore.
fn scan_history(added: &[String], current: &[String]) -> Vec<Finding> {
    let current: BTreeSet<&String> = current.iter().collect();
    let gone: BTreeSet<&String> = added.iter().filter(|p| !current.contains(p)).collect();
    gone.into_iter()
        .filter_map(|p| forbidden_file(p).map(|why| Finding::new(&format!("{p} (histórico)"), why)))
        .collect()
}

fn git(args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .args(args)
        .output()
        .map_err(|e| format!("git não rodou: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(format!(
            "git {} falhou: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

fn git_paths(args: &[&str]) -> Result<Vec<String>, String> {
    let out = git(args)?;
    let paths = out.split('\0').map(|p| p.trim_start_matches('\n'));
    Ok(paths.filter(|p| !p.is_empty()).map(String::from).collect())
}

/// `cargo xtask scan`, no repositório inteiro e em todos os commits do ramo.
pub(crate) fn run() -> Result<(), String> {
    let root = git(&["rev-parse", "--show-toplevel"])?;
    std::env::set_current_dir(root.trim_end())
        .map_err(|e| format!("não entrou na raiz do repositório: {e}"))?;
    if git(&["rev-parse", "--is-shallow-repository"])?.trim() == "true" {
        return Err("clone raso: a varredura precisa do histórico inteiro".to_string());
    }

    let files = git_paths(&["ls-files", "-z"])?;
    let mut found = Vec::new();
    for path in &files {
        match std::fs::read(path) {
            Ok(bytes) => found.extend(scan_file(path, &bytes)),
            // Apagado na árvore e ainda no índice: não há conteúdo a ler.
            Err(e) if e.kind() == ErrorKind::NotFound => found.extend(scan_file(path, &[])),
            Err(e) => return Err(format!("{path}: não foi lido: {e}")),
        }
    }

    let log = git(&["log", "--format=%H%n%an <%ae>%n%cn <%ce>%n%B%x00"])?;
    let commits: Vec<&str> = log
        .split('\0')
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .collect();
    found.extend(commits.iter().flat_map(|c| scan_commit(c)));

    let added = git_paths(&[
        "log",
        "--format=",
        "--name-only",
        "--no-renames",
        "--diff-filter=A",
        "-z",
    ])?;
    found.extend(scan_history(&added, &files));

    for finding in &found {
        eprintln!("{finding}");
    }
    if found.is_empty() {
        println!(
            "varredura limpa: {} arquivos, {} commits",
            files.len(),
            commits.len()
        );
        Ok(())
    } else {
        Err(format!("{} achado(s) na varredura", found.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn whats(found: &[Finding]) -> Vec<&str> {
        found.iter().map(|f| f.what.as_str()).collect()
    }

    #[test]
    fn clean_file_and_commit_pass() {
        let text = "Regras do Grimório: coleção, decks e cartas.\n";
        assert_eq!(scan_file("docs/regras.md", text.as_bytes()), []);
        let commit = "0123456789abcdef\nFulana <f@exemplo.com>\nFulana <f@exemplo.com>\nBanco: consulta de decks";
        assert_eq!(scan_commit(commit), []);
    }

    #[test]
    fn every_term_is_caught_in_content_ignoring_case() {
        for term in SUBSTRINGS.iter().chain(WORDS) {
            let text = format!("feito por {} ontem", term.to_uppercase());
            let found = scan_file("a.md", text.as_bytes());
            assert!(!found.is_empty(), "{term}");
        }
    }

    #[test]
    fn short_words_need_boundaries() {
        assert_eq!(scan_text("m", concat!("modelo G", "PT-4")).len(), 1);
        assert_eq!(scan_text("m", concat!("abg", "ptcd")), []);
        assert_eq!(scan_text("m", concat!("ág", "ptá")), []);
    }

    #[test]
    fn term_is_caught_in_file_name() {
        let path = concat!("docs/CLA", "UDE.md");
        assert_eq!(scan_file(path, b"").len(), 1);
    }

    #[test]
    fn card_names_pass_only_whole_and_only_in_content() {
        for name in CARD_NAMES {
            let upper = name.to_uppercase();
            assert_eq!(scan_file("a.json", upper.as_bytes()), [], "{name}");
            assert_eq!(scan_text("commit", name).len(), 1, "{name}");
        }
        assert_eq!(
            scan_file("a.json", concat!("co", "dex").as_bytes()).len(),
            1
        );
    }

    #[test]
    fn em_dash_is_caught_and_other_dashes_pass() {
        assert_eq!(
            whats(&scan_file("a.md", "a \u{2014} b".as_bytes())),
            ["travessão"]
        );
        assert_eq!(whats(&scan_text("commit", "a \u{2014} b")), ["travessão"]);
        assert_eq!(scan_file("a.md", "a - b \u{2013} c · d".as_bytes()), []);
    }

    #[test]
    fn forbidden_files_are_caught_by_name() {
        for path in [
            "app/release.jks",
            "app/Release.KEYSTORE",
            "keystore.properties",
            ".env",
            "crates/x/.env.local",
            "grimorio.db",
            "dados/grimorio.db-wal",
            "dados/grimorio.db-shm",
            "AGENTS.md",
        ] {
            assert_eq!(scan_file(path, b"").len(), 1, "{path}");
        }
        for path in [
            "src/env.rs",
            "src/db.rs",
            "docs/keystore.md",
            "a.environment",
        ] {
            assert_eq!(scan_file(path, b""), [], "{path}");
        }
    }

    #[test]
    fn commit_message_author_and_committer_are_scanned() {
        let bad = concat!("Cla", "ude <x@exemplo.com>");
        let ok = "Fulana <f@exemplo.com>";
        for entry in [
            format!("0123456789abcdef\n{bad}\n{ok}\nAjuste"),
            format!("0123456789abcdef\n{ok}\n{bad}\nAjuste"),
            format!("0123456789abcdef\n{ok}\n{ok}\nAjuste\n\n{bad}"),
        ] {
            let found = scan_commit(&entry);
            assert_eq!(found.len(), 1);
            assert_eq!(found[0].place, "commit 0123456789");
        }
    }

    #[test]
    fn binary_is_scanned_by_markers() {
        let mut bytes = vec![0xff, 0xfe, 0x00];
        assert_eq!(scan_file("a.png", &bytes), []);
        bytes.extend(concat!("Open", "AI").as_bytes());
        assert_eq!(scan_file("a.png", &bytes).len(), 1);
    }

    #[test]
    fn removed_secret_is_still_caught_in_history() {
        let added = ["src/a.rs", ".env", ".env", "atual.db"].map(String::from);
        let current = ["src/a.rs", "atual.db"].map(String::from);
        let found = scan_history(&added, &current);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].place, ".env (histórico)");
    }
}
