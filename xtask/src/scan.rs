//! Varredura do que não pode entrar no repositório: termos proibidos,
//! travessão, chave de assinatura, ambiente local e banco de dados.
//!
//! Olha o conteúdo e o nome dos arquivos versionados, a mensagem, o autor e o
//! committer de cada commit, e também o nome e o conteúdo do que já saiu da
//! árvore: apagar uma chave num commit seguinte não a tira do repositório. Do
//! conteúdo antigo só contam os termos, não o travessão.
//!
//! Os termos são montados por partes (`concat!`) para que este arquivo não seja
//! ele mesmo um achado.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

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

/// Cartas de Magic cujo nome contém um termo proibido, como nome (em inglês e
/// impresso em português) e como trecho de endereço do Scryfall. Passam só no
/// conteúdo de arquivo.
const CARD_NAMES: &[&str] = &[
    "codex shredder",
    "codex-shredder",
    "barrin's codex",
    "barrins-codex",
    "codex de barrin",
    "jodah's codex",
    "jodahs-codex",
    "ravenous codex",
    "ravenous-codex",
    "vociferous codex",
    "vociferous-codex",
    "gemini engine",
    "gemini-engine",
    "misanthropic guide",
    "misanthropic-guide",
];

/// O código de Guildpact é um termo proibido. Passa só esta linha da lista de
/// totais das coleções, escrita exatamente assim, e só no conteúdo deste
/// arquivo, de agora ou do histórico.
const GUILDPACT: (&str, &str) = (
    "crates/grimorio-index/src/totals.rs",
    concat!("(\"g", "pt\", 165)"),
);

const EM_DASH: char = '\u{2014}';

/// Um achado: onde e o quê.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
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

    fn term(place: &str, term: &str) -> Self {
        Self::new(place, format!("termo proibido \"{term}\""))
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

/// Termos proibidos num texto.
fn scan_terms(place: &str, text: &str) -> Vec<Finding> {
    let lower = text.to_lowercase();
    let substrings = SUBSTRINGS.iter().filter(|t| lower.contains(**t));
    let words = WORDS.iter().filter(|t| has_word(&lower, t));
    substrings
        .chain(words)
        .map(|term| Finding::term(place, term))
        .collect()
}

/// Termos proibidos e travessão, em mensagem de commit e nome de arquivo.
fn scan_text(place: &str, text: &str) -> Vec<Finding> {
    let mut found = scan_terms(place, text);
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
    if ends(&[".jks", ".keystore", ".p12", ".pfx", ".pem"]) || name == "keystore.properties" {
        Some("arquivo de chave ou certificado")
    } else if ends(&[".env"]) || name.starts_with(".env.") {
        Some("arquivo de ambiente local")
    } else if ends(&[
        ".db",
        ".db-wal",
        ".db-shm",
        ".db-journal",
        ".sqlite",
        ".sqlite3",
    ]) {
        Some("banco de dados")
    } else if name == "agents.md" {
        Some("arquivo de instruções local")
    } else {
        None
    }
}

/// O conteúdo de um arquivo, pelo que dá para ler dele.
enum Content {
    Text(String),
    /// Texto (sem byte NUL) que não é UTF-8, lido com perda.
    OtherEncoding(String),
    /// Começa com a marca do UTF-16, mas pode ser um binário com os mesmos bytes.
    Utf16(String),
    Binary,
}

fn decode(bytes: &[u8]) -> Content {
    let little_endian = match bytes {
        [0xff, 0xfe, ..] => true,
        [0xfe, 0xff, ..] => false,
        _ => {
            return match std::str::from_utf8(bytes) {
                Ok(text) => Content::Text(text.to_string()),
                Err(_) if bytes.contains(&0) => Content::Binary,
                Err(_) => Content::OtherEncoding(String::from_utf8_lossy(bytes).into_owned()),
            };
        }
    };
    let units = bytes[2..].as_chunks::<2>().0.iter().map(|pair| {
        if little_endian {
            u16::from_le_bytes(*pair)
        } else {
            u16::from_be_bytes(*pair)
        }
    });
    let chars = char::decode_utf16(units).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER));
    Content::Utf16(chars.collect())
}

/// Prepara o conteúdo do arquivo `path` para a busca: minúsculas e sem o que
/// passa, os nomes de carta e a linha de Guildpact. Sem os NUL, o UTF-16 sem BOM
/// também vira texto procurável.
fn searchable(path: &str, text: &str) -> String {
    let mut text = text.replace('\0', "");
    let (file, line) = GUILDPACT;
    if path == file {
        text = text.replace(line, " ");
    }
    CARD_NAMES
        .iter()
        .fold(text.to_lowercase(), |text, name| text.replace(name, " "))
}

/// Marcadores procurados direto nos bytes.
fn binary_terms(place: &str, path: &str, bytes: &[u8]) -> Vec<Finding> {
    let text = searchable(path, &String::from_utf8_lossy(bytes));
    BINARY_MARKERS
        .iter()
        .filter(|m| text.contains(**m))
        .map(|m| Finding::term(place, m))
        .collect()
}

/// Termos proibidos no conteúdo do arquivo `path`, em qualquer codificação.
fn content_terms(place: &str, path: &str, bytes: &[u8]) -> Vec<Finding> {
    match decode(bytes) {
        Content::Text(text) | Content::OtherEncoding(text) => {
            scan_terms(place, &searchable(path, &text))
        }
        Content::Utf16(text) => {
            let mut found = scan_terms(place, &searchable(path, &text));
            for finding in binary_terms(place, path, bytes) {
                if !found.contains(&finding) {
                    found.push(finding);
                }
            }
            found
        }
        Content::Binary => binary_terms(place, path, bytes),
    }
}

/// Varre um arquivo versionado: nome e conteúdo.
fn scan_file(path: &str, bytes: &[u8]) -> Vec<Finding> {
    let mut found = scan_text(&format!("{path} (nome)"), path);
    found.extend(forbidden_file(path).map(|why| Finding::new(path, why)));
    found.extend(content_terms(path, path, bytes));
    match decode(bytes) {
        Content::Text(text) | Content::Utf16(text) if text.contains(EM_DASH) => {
            found.push(Finding::new(path, "travessão"));
        }
        Content::OtherEncoding(_) => found.push(Finding::new(path, "texto fora de UTF-8")),
        Content::Text(_) | Content::Utf16(_) | Content::Binary => {}
    }
    found
}

/// Varre um commit no formato `hash\nautor\ncommitter\nmensagem`.
fn scan_commit(entry: &str) -> Vec<Finding> {
    let (hash, rest) = entry.split_once('\n').unwrap_or((entry, ""));
    let short = hash.get(..10).unwrap_or(hash);
    scan_text(&format!("commit {short}"), rest)
}

/// Varre o nome de um arquivo que entrou no histórico e já não está na árvore.
fn scan_past_name(path: &str) -> Vec<Finding> {
    let mut found = scan_terms(&format!("{path} (nome, histórico)"), path);
    let place = format!("{path} (histórico)");
    found.extend(forbidden_file(path).map(|why| Finding::new(&place, why)));
    found
}

fn git_command(root: &Path, args: &[&str]) -> Command {
    let mut command = Command::new("git");
    command.arg("-C").arg(root).args(args);
    command
}

fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let out = git_command(root, args)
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

/// Lê objetos do git, na ordem pedida, e entrega o tipo e o conteúdo de cada
/// um. Objeto ausente é erro: nada fica sem leitura em silêncio.
fn each_object(
    root: &Path,
    ids: &[&str],
    mut visit: impl FnMut(&str, &str, &[u8]),
) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("git cat-file: {e}");
    let mut child = git_command(root, &["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(fail)?;
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        return Err("git cat-file sem entrada ou saída".to_string());
    };
    let read = std::thread::scope(|scope| {
        // Escreve em paralelo: com a saída cheia, o git para de ler a entrada.
        // Se a escrita falhar, a leitura acusa a resposta que faltou.
        scope.spawn(move || ids.iter().try_for_each(|id| writeln!(stdin, "{id}")));
        let mut stdout = BufReader::new(stdout);
        for id in ids {
            let mut header = String::new();
            stdout.read_line(&mut header).map_err(fail)?;
            let fields: Vec<&str> = header.split_whitespace().collect();
            let [_, kind, size] = fields.as_slice() else {
                return Err(format!("objeto {id} não foi lido: {}", header.trim()));
            };
            let size: usize = size
                .parse()
                .map_err(|e| format!("objeto {id}: tamanho inválido: {e}"))?;
            // O conteúdo vem seguido de uma quebra de linha.
            let mut bytes = vec![0; size + 1];
            stdout.read_exact(&mut bytes).map_err(fail)?;
            visit(id, kind, &bytes[..size]);
        }
        Ok(())
    });
    child.wait().map_err(fail)?;
    read
}

/// O que a varredura leu e achou.
struct Report {
    files: usize,
    commits: usize,
    past_blobs: usize,
    found: Vec<Finding>,
}

fn scan_repo(root: &Path) -> Result<Report, String> {
    if git(root, &["rev-parse", "--is-shallow-repository"])?.trim() == "true" {
        return Err("clone raso: a varredura precisa do histórico inteiro".to_string());
    }
    let mut found = Vec::new();

    // Arquivos versionados. O conteúdo vem do git, não da árvore: é o que será
    // publicado, inclusive o destino de um link simbólico.
    let index = git(root, &["ls-files", "--stage", "-z"])?;
    let mut paths = BTreeSet::new();
    let mut by_id: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for entry in index.split('\0').filter(|e| !e.is_empty()) {
        let (meta, path) = entry
            .split_once('\t')
            .ok_or_else(|| format!("git ls-files: linha inesperada: {entry}"))?;
        let mut meta = meta.split(' ');
        let (Some(mode), Some(id)) = (meta.next(), meta.next()) else {
            return Err(format!("git ls-files: linha inesperada: {entry}"));
        };
        if mode == "160000" {
            return Err(format!("{path}: a varredura não lê submódulo"));
        }
        paths.insert(path);
        by_id.entry(id).or_default().push(path);
    }
    let ids: Vec<&str> = by_id.keys().copied().collect();
    each_object(root, &ids, |id, _, bytes| {
        for path in &by_id[id] {
            found.extend(scan_file(path, bytes));
        }
    })?;

    let log = git(root, &["log", "--format=%H%n%an <%ae>%n%cn <%ce>%n%B%x00"])?;
    let commits: Vec<&str> = log
        .split('\0')
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .collect();
    found.extend(commits.iter().flat_map(|c| scan_commit(c)));

    // Nomes que já passaram pelo histórico. O `-m` inclui o que entrou num
    // commit de merge.
    let added = git(
        root,
        &[
            "log",
            "-m",
            "--format=",
            "--name-only",
            "--no-renames",
            "--diff-filter=A",
            "-z",
        ],
    )?;
    let past_names: BTreeSet<&str> = added
        .split('\0')
        .map(|p| p.trim_start_matches('\n'))
        .filter(|p| !p.is_empty() && !paths.contains(p))
        .collect();
    found.extend(past_names.into_iter().flat_map(scan_past_name));

    // Conteúdo que já passou pelo histórico: só os termos. A lista traz um nome
    // por conteúdo, que serve para achar o arquivo.
    let objects = git(
        root,
        &["rev-list", "--objects", "--filter=object:type=blob", "HEAD"],
    )?;
    let past: BTreeMap<&str, &str> = objects
        .lines()
        .map(|line| line.split_once(' ').unwrap_or((line, "")))
        .filter(|(id, _)| !by_id.contains_key(id))
        .collect();
    let ids: Vec<&str> = past.keys().copied().collect();
    let mut past_blobs = 0;
    each_object(root, &ids, |id, kind, bytes| {
        if kind == "blob" {
            let short = id.get(..10).unwrap_or(id);
            let place = format!("{} (histórico, objeto {short})", past[id]);
            found.extend(content_terms(&place, past[id], bytes));
            past_blobs += 1;
        }
    })?;

    found.sort();
    Ok(Report {
        files: paths.len(),
        commits: commits.len(),
        past_blobs,
        found,
    })
}

/// `cargo xtask scan`, no repositório inteiro e em todos os commits do ramo.
pub(crate) fn run() -> Result<(), String> {
    let root = git(Path::new("."), &["rev-parse", "--show-toplevel"])?;
    let root = Path::new(root.trim_end());
    let lints = crate::lints::check(root)?;
    for line in &lints {
        eprintln!("{line}");
    }
    if !lints.is_empty() {
        return Err(format!("{} crate(s) fora das regras", lints.len()));
    }
    let report = scan_repo(root)?;
    for finding in &report.found {
        eprintln!("{finding}");
    }
    if report.found.is_empty() {
        println!(
            "varredura limpa: {} arquivos, {} commits, {} conteúdos antigos",
            report.files, report.commits, report.past_blobs
        );
        Ok(())
    } else {
        Err(format!("{} achado(s) na varredura", report.found.len()))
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

    /// Escrita à parte das constantes: tirar um termo de lá quebra este teste.
    #[test]
    fn every_term_is_caught_in_content_ignoring_case() {
        let expected = [
            concat!("CLA", "UDE"),
            concat!("Anthro", "pic"),
            concat!("Co", "dex"),
            concat!("Open", "AI"),
            concat!("Cha", "tGPT"),
            concat!("Copi", "lot"),
            concat!("Gem", "ini"),
            concat!("Co-Authored", "-By"),
            concat!("Generated ", "with"),
            concat!("C2", "PA"),
            concat!("trained", "Algorithmic", "Media"),
            concat!("G", "PT"),
            concat!("L", "LM"),
        ];
        assert_eq!(expected.len(), SUBSTRINGS.len() + WORDS.len());
        for term in expected {
            let text = format!("feito por {term} ontem");
            let what = format!("termo proibido \"{}\"", term.to_lowercase());
            assert_eq!(whats(&scan_file("a.md", text.as_bytes())), [what], "{term}");
        }
    }

    #[test]
    fn binary_that_looks_like_utf16_is_scanned_by_markers() {
        for mark in [[0xff, 0xfe], [0xfe, 0xff]] {
            let bytes = [&mark[..], concat!("x Open", "AI").as_bytes(), &[0]].concat();
            assert_eq!(scan_file("a.bin", &bytes).len(), 1);
        }
        // Um byte a mais desalinha o UTF-16: só os bytes sem os NUL mostram o termo.
        let wide = |text: &str| -> Vec<u8> { text.bytes().flat_map(|b| [b, 0]).collect() };
        let shifted = [&[0xff, 0xfe, 1][..], &wide(concat!("Open", "AI"))].concat();
        assert_eq!(scan_file("a.bin", &shifted).len(), 1);
        // Em UTF-16 de verdade, o termo é um achado só e o nome de carta passa.
        let text = [&[0xff, 0xfe][..], &wide(concat!("Open", "AI"))].concat();
        assert_eq!(scan_file("a.txt", &text).len(), 1);
        let card = [&[0xff, 0xfe][..], &wide("Winter, Misanthropic Guide")].concat();
        assert_eq!(scan_file("a.txt", &card), []);
    }

    #[test]
    fn every_binary_marker_is_caught() {
        let expected = [
            concat!("Cla", "ude"),
            concat!("Anthro", "pic"),
            concat!("Open", "AI"),
            concat!("Cha", "tGPT"),
            concat!("trained", "Algorithmic", "Media"),
        ];
        assert_eq!(expected.len(), BINARY_MARKERS.len());
        let png = [0x89, b'P', b'N', b'G', 0, 0xe9];
        assert_eq!(scan_file("a.png", &png), []);
        for term in expected {
            let bytes = [&png[..], term.as_bytes()].concat();
            assert_eq!(scan_file("a.png", &bytes).len(), 1, "{term}");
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
        // Escrita à parte da constante: tirar um nome de lá quebra este teste.
        let expected = [
            "Codex Shredder",
            "codex-shredder",
            "Barrin's Codex",
            "barrins-codex",
            "Codex de Barrin",
            "Jodah's Codex",
            "jodahs-codex",
            "Codie, Ravenous Codex",
            "codie-ravenous-codex",
            "Codie, Vociferous Codex",
            "codie-vociferous-codex",
            "Gemini Engine",
            "gemini-engine",
            "Winter, Misanthropic Guide",
            "winter-misanthropic-guide",
        ];
        assert_eq!(expected.len(), CARD_NAMES.len());
        for name in expected {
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
    fn guildpact_passes_only_in_its_exact_line_of_its_file() {
        // Escritos à parte da constante: mudar um deles lá quebra este teste.
        let file = "crates/grimorio-index/src/totals.rs";
        let code = concat!("g", "pt");
        let line = format!("(\"{code}\", 165)");
        let list = |line: &str| format!("    (\"dis\", 180),\n    {line},\n");
        let caught = [format!("termo proibido \"{code}\"")];
        assert_eq!(scan_file(file, list(&line).as_bytes()), []);

        for other in [
            format!("(\"{code}\", 166)"),
            format!("(\"{code}\", 1650)"),
            format!("(\"{code}\",165)"),
            format!("\"{code}\", 165"),
            format!("(\"{code}\")"),
            line.to_uppercase(),
            code.to_string(),
            format!("{line}, // {code}"),
        ] {
            let found = scan_file(file, list(&other).as_bytes());
            assert_eq!(whats(&found), caught, "{other}");
        }
        for path in [
            "crates/grimorio-index/src/prints.rs",
            "crates/grimorio-store/src/totals.rs",
            "crates/grimorio-index/src/totals.rs.md",
            "x/crates/grimorio-index/src/totals.rs",
            "totals.rs",
        ] {
            let found = scan_file(path, list(&line).as_bytes());
            assert_eq!(whats(&found), caught, "{path}");
        }
        // Os outros termos continuam barrados no mesmo arquivo.
        let other = format!("{line}, {}", concat!("Open", "AI"));
        assert_eq!(scan_file(file, other.as_bytes()).len(), 1);

        // Mensagem, autor e committer de commit, e nome de arquivo.
        let ok = "Fulana <f@exemplo.com>";
        for entry in [
            format!("0123456789abcdef\n{line} <f@exemplo.com>\n{ok}\nAjuste"),
            format!("0123456789abcdef\n{ok}\n{line} <f@exemplo.com>\nAjuste"),
            format!("0123456789abcdef\n{ok}\n{ok}\n{file}: {line}"),
        ] {
            assert_eq!(whats(&scan_commit(&entry)), caught, "{entry}");
        }
        assert_eq!(whats(&scan_file(&line, b"")), caught);
        assert_eq!(whats(&scan_past_name(&line)), caught);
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
            "producao.env",
            "a.sqlite",
            "a.sqlite3",
            "a.db-journal",
            "a.p12",
            "a.pfx",
            "a.pem",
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
}
