//! A varredura inteira, pelo programa, em repositórios git temporários.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "o arquivo só roda em teste, e as funções de apoio falham com pânico"
)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const TERM: &str = concat!("cha", "tgpt");

/// Repositório temporário, apagado no fim do teste.
struct Repo {
    base: PathBuf,
    root: PathBuf,
}

impl Drop for Repo {
    fn drop(&mut self) {
        // Sobra de teste não é falha: a pasta fica dentro do `target/`.
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

impl Repo {
    fn new(name: &str) -> Self {
        let id = format!("scan-{name}-{}", std::process::id());
        let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join(id);
        let root = base.join("repo");
        std::fs::create_dir_all(&root).unwrap();
        let repo = Self { base, root };
        repo.git(&["init", "-q", "-b", "main"]);
        repo.git(&["config", "user.name", "Fulana"]);
        repo.git(&["config", "user.email", "fulana@exemplo.com"]);
        repo.write("leia.md", b"Texto limpo.\n");
        repo.commit("Primeiro commit");
        repo
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new("git");
        command
            .current_dir(&self.root)
            // Sem a configuração da máquina, e sem subir para o repositório de fora.
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", self.base.join("sem-configuracao"))
            .env("GIT_CEILING_DIRECTORIES", &self.base)
            .args(args);
        command
    }

    fn git(&self, args: &[&str]) -> String {
        self.git_with_input(args, b"")
    }

    fn git_with_input(&self, args: &[&str], input: &[u8]) -> String {
        let mut child = self
            .command(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(input).unwrap();
        let out = child.wait_with_output().unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "git {args:?}: {stderr}");
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    fn write(&self, path: &str, bytes: &[u8]) {
        std::fs::write(self.root.join(path), bytes).unwrap();
        self.git(&["add", "-f", "--", path]);
    }

    fn commit(&self, message: &str) {
        self.git(&["commit", "-q", "-m", message]);
    }

    /// Põe um arquivo no commit e o tira no seguinte.
    fn add_and_remove(&self, path: &str, bytes: &[u8]) {
        self.write(path, bytes);
        self.commit("Entra");
        self.git(&["rm", "-q", "--", path]);
        self.commit("Sai");
    }

    /// Roda a varredura: se passou, e o que escreveu.
    fn scan(&self) -> (bool, String) {
        scan_at(&self.root)
    }

    fn assert_caught(&self, expected: &[&str]) {
        let (ok, output) = self.scan();
        assert!(!ok, "a varredura passou: {output}");
        for text in expected {
            assert!(output.contains(text), "faltou {text:?} em: {output}");
        }
    }
}

fn scan_at(root: &Path) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .arg("scan")
        .current_dir(root)
        .output()
        .unwrap();
    let text = [out.stdout, out.stderr].concat();
    (
        out.status.success(),
        String::from_utf8_lossy(&text).into_owned(),
    )
}

#[test]
fn clean_repository_passes() {
    let repo = Repo::new("limpo");
    let (ok, output) = repo.scan();
    assert!(ok, "{output}");
}

#[test]
fn file_added_by_a_merge_and_removed_later_is_caught() {
    let repo = Repo::new("merge");
    repo.git(&["switch", "-q", "-c", "outro"]);
    repo.write("outro.md", b"Outro texto.\n");
    repo.commit("Outro ramo");
    repo.git(&["switch", "-q", "main"]);
    repo.git(&["merge", "-q", "--no-ff", "--no-commit", "outro"]);
    repo.write(".env", b"CHAVE=exemplo\n");
    repo.commit("Junta o outro ramo");
    repo.git(&["rm", "-q", "--", ".env"]);
    repo.commit("Sai");
    repo.assert_caught(&[".env (histórico): arquivo de ambiente local"]);
}

#[test]
fn removed_file_with_a_term_in_its_name_is_caught() {
    let repo = Repo::new("nome");
    let path = format!("notas-{TERM}.md");
    repo.add_and_remove(&path, b"Texto limpo.\n");
    repo.assert_caught(&[&format!("{path} (nome, histórico): termo proibido")]);
}

#[test]
fn utf16_text_is_read() {
    let repo = Repo::new("utf16");
    let text = format!("Feito com {TERM} \u{2014} ontem");
    let units = || text.encode_utf16();
    let le: Vec<u8> = units().flat_map(u16::to_le_bytes).collect();
    let be: Vec<u8> = units().flat_map(u16::to_be_bytes).collect();
    repo.write("le.txt", &[&[0xff, 0xfe], &le[..]].concat());
    repo.write("be.txt", &[&[0xfe, 0xff], &be[..]].concat());
    repo.commit("Textos");
    repo.assert_caught(&[
        "le.txt: termo proibido",
        "le.txt: travessão",
        "be.txt: termo proibido",
        "be.txt: travessão",
    ]);
}

#[test]
fn text_in_another_encoding_is_a_finding() {
    let repo = Repo::new("cp1252");
    // Windows-1252: 0xe7 e 0xe3 são letras acentuadas, 0x97 é o travessão.
    repo.write("a.txt", b"cole\xe7\xe3o \x97 decks\n");
    repo.commit("Texto");
    repo.assert_caught(&["a.txt: texto fora de UTF-8"]);
}

#[test]
fn symbolic_link_target_is_read() {
    let repo = Repo::new("link");
    let target = format!("../{TERM}/leia.md");
    let id = repo.git_with_input(&["hash-object", "-w", "--stdin"], target.as_bytes());
    let entry = format!("120000,{id},atalho");
    repo.git(&["update-index", "--add", "--cacheinfo", &entry]);
    repo.commit("Atalho");
    repo.assert_caught(&["atalho: termo proibido"]);
}

#[test]
fn file_with_a_name_outside_utf8_is_read() {
    let repo = Repo::new("nome-latin1");
    let text = format!("Feito com {TERM}\n");
    let id = repo.git_with_input(&["hash-object", "-w", "--stdin"], text.as_bytes());
    let entry = [format!("100644 {id}\tcole").as_bytes(), b"\xe7\xe3o.md\0"].concat();
    repo.git_with_input(&["update-index", "-z", "--index-info"], &entry);
    repo.commit("Nome em outra codificação");
    repo.assert_caught(&["o.md: termo proibido"]);
}

#[test]
fn versioned_content_counts_instead_of_the_working_tree() {
    let repo = Repo::new("indice");
    let text = format!("Feito com {TERM}\n");
    repo.write("mudado.md", text.as_bytes());
    repo.write("apagado.md", text.as_bytes());
    repo.commit("Textos");
    std::fs::write(repo.root.join("mudado.md"), "Texto limpo.\n").unwrap();
    std::fs::remove_file(repo.root.join("apagado.md")).unwrap();
    repo.assert_caught(&["mudado.md: termo proibido", "apagado.md: termo proibido"]);
}

#[test]
fn removed_content_is_scanned_for_terms_only() {
    let repo = Repo::new("conteudo");
    repo.add_and_remove("limpo.md", "Um texto \u{2014} com travessão.\n".as_bytes());
    let (ok, output) = repo.scan();
    assert!(ok, "travessão antigo não conta: {output}");

    let trailer = concat!("Co-Authored", "-By: Fulana <fulana@exemplo.com>");
    repo.add_and_remove(
        "nota.md",
        format!("Feito com {TERM}\n{trailer}\n").as_bytes(),
    );
    repo.assert_caught(&[
        "nota.md (histórico, objeto ",
        &format!("termo proibido \"{TERM}\""),
        concat!("termo proibido \"co-authored", "-by\""),
    ]);
}

#[test]
fn shallow_clone_is_refused() {
    let repo = Repo::new("raso");
    repo.write("segundo.md", b"Texto limpo.\n");
    repo.commit("Segundo commit");
    let url = format!("file:///{}", repo.root.display()).replace('\\', "/");
    let url = url.replace("file:////", "file:///");
    let shallow = repo.base.join("raso");
    repo.git(&[
        "clone",
        "-q",
        "--depth",
        "1",
        &url,
        shallow.to_str().unwrap(),
    ]);
    let (ok, output) = scan_at(&shallow);
    assert!(!ok, "{output}");
    assert!(output.contains("clone raso"), "{output}");
}
