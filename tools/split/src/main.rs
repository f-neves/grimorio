//! Separa a página de publicação em pedaços: `split <programa>`.
//!
//! É um gancho do trunk, que o chama com a página já montada e diz as pastas pelo
//! ambiente. O trunk não separa o arquivo. Aqui se parte do que o cargo gerou, com as
//! relocações, e se refaz o que o trunk fez depois: wasm-bindgen, wasm-opt, nomes com o
//! resumo do conteúdo e `integrity` no `index.html`.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use eyre::{ContextCompat as _, Result, WrapErr as _, bail, ensure};
use sha2::{Digest as _, Sha256, Sha384};
use wasm_split_cli_support::{BernoulliCost, CostModel};

/// O que carrega os pedaços. Quem dá o nome é o separador.
const LOADER: &str = "__wasm_split.js";
/// Vai no fim dele: baixa um pedaço com prazo e confere a soma.
const DOWNLOAD: &str = include_str!("download.js");

fn main() -> Result<()> {
    let program = env::args().nth(1).wrap_err("uso: split <programa>")?;
    if env::var("TRUNK_PROFILE").as_deref() != Ok("release") {
        return Ok(());
    }
    let source = PathBuf::from(env::var("TRUNK_SOURCE_DIR")?);
    let dist = PathBuf::from(env::var("TRUNK_STAGING_DIR")?);
    let target =
        env::var_os("CARGO_TARGET_DIR").map_or_else(|| source.join("../../target"), PathBuf::from);
    let tools = Tools::find(&fs::read_to_string(source.join("Trunk.toml"))?)?;

    let index = dist.join("index.html");
    let html = fs::read_to_string(&index)?;
    let page = Page::read(&html)?;
    let work = target.join("split").join(&program);
    let input = target.join(format!("wasm32-unknown-unknown/web/{program}.wasm"));
    split(&input, &work, &page.name, &tools)?;

    let files = publish(&work, &page.name)?;
    for old in [&page.script, &page.wasm] {
        fs::remove_file(dist.join(old))?;
    }
    for file in &files {
        fs::write(dist.join(&file.name), &file.bytes)?;
        println!("{}: {} bytes", file.name, file.bytes.len());
    }
    fs::write(index, rewrite(&html, &page, &files)?)?;
    Ok(())
}

/// Os programas que o trunk usa, nas versões do `Trunk.toml`.
struct Tools {
    bindgen: PathBuf,
    opt: PathBuf,
}

impl Tools {
    fn find(config: &str) -> Result<Self> {
        let bindgen = setting(config, "wasm_bindgen")?;
        let opt = setting(config, "wasm_opt")?;
        Ok(Self {
            bindgen: tool("wasm-bindgen", bindgen, "")?,
            opt: tool("wasm-opt", opt, "bin")?,
        })
    }
}

fn setting<'a>(config: &'a str, key: &str) -> Result<&'a str> {
    config
        .lines()
        .filter_map(|line| line.split_once('='))
        .find(|(name, _)| name.trim() == key)
        .map(|(_, value)| value.trim().trim_matches('"'))
        .wrap_err_with(|| format!("o Trunk.toml não diz a versão em {key}"))
}

/// Como o trunk: o do `PATH`, se for da versão pedida, ou o que ele baixou.
fn tool(name: &str, version: &str, folder: &str) -> Result<PathBuf> {
    let number = version.trim_start_matches("version_");
    let output = Command::new(name).arg("--version").output();
    let is_wanted = output.is_ok_and(|output| {
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        text.split_whitespace()
            .any(|word| word == number || word == version)
    });
    if is_wanted {
        return Ok(name.into());
    }
    let caches = [
        env::var_os("LOCALAPPDATA").map(|home| Path::new(&home).join("trunkrs/trunk/cache")),
        env::var_os("HOME").map(|home| Path::new(&home).join(".cache/trunk")),
    ];
    let file = format!("{name}{}", env::consts::EXE_SUFFIX);
    caches
        .into_iter()
        .flatten()
        .map(|cache| {
            cache
                .join(format!("{name}-{version}"))
                .join(folder)
                .join(&file)
        })
        .find(|path| path.is_file())
        .wrap_err_with(|| format!("não achei o {name} {version}"))
}

/// O que o `index.html` do trunk diz da página inteira.
struct Page {
    /// O nome sem o resumo.
    name: String,
    script: String,
    wasm: String,
}

impl Page {
    fn read(html: &str) -> Result<Self> {
        let script = linked(html, "modulepreload")?;
        let wasm = linked(html, "preload")?;
        let (name, _) = script
            .rsplit_once('-')
            .wrap_err("programa sem resumo no nome")?;
        Ok(Self {
            name: name.to_owned(),
            script,
            wasm,
        })
    }
}

/// O arquivo do único `<link>` com este `rel`.
fn linked(html: &str, rel: &str) -> Result<String> {
    let start = format!("<link rel=\"{rel}\" href=\"/");
    let mut links = html.split(&*start).skip(1);
    let (Some(link), None) = (links.next(), links.next()) else {
        bail!("esperava um só {rel} no index.html");
    };
    let (name, _) = link.split_once('"').wrap_err("link sem fim")?;
    Ok(name.to_owned())
}

/// Quantos bytes vale um arquivo a mais, na conta que junta os comuns pequenos. Com os 16 KiB de
/// fábrica, a coleção baixava 16.843 bytes que só os outros pedaços usam. Os arquivos são pedidos
/// todos juntos, e um a mais custa menos do que isso.
const REQUEST_COST: usize = 4 * 1024;

/// Deixa na pasta de trabalho os arquivos da página, ainda com os nomes de origem.
fn split(input: &Path, work: &Path, name: &str, tools: &Tools) -> Result<()> {
    if work.exists() {
        fs::remove_dir_all(work)?;
    }
    fs::create_dir_all(work)?;
    let wasm = fs::read(input).wrap_err_with(|| format!("não li {}", input.display()))?;
    let main = work.join("main.wasm");
    let module = format!("./{name}.js");
    let mut options = wasm_split_cli_support::Options::new(&wasm);
    options.output_dir = work;
    options.main_out_path = &main;
    options.main_module = &module;
    options.cost_model = Some(CostModel::Binary(BernoulliCost {
        request_cost: REQUEST_COST,
        load_probability: 0.05,
    }));
    let parts = wasm_split_cli_support::transform(options)?;
    ensure!(
        !parts.prefetch_map.is_empty(),
        "nada saiu do arquivo principal"
    );
    run(Command::new(&tools.bindgen)
        .args([
            "--target=web",
            "--no-typescript",
            "--keep-lld-exports",
            "--no-demangle",
        ])
        .arg(format!("--out-name={name}"))
        .arg("--out-dir")
        .arg(work)
        .arg(&main))?;
    fs::remove_file(main)?;
    for file in names(work)?.iter().filter(|name| is(name, "wasm")) {
        let file = work.join(file);
        run(Command::new(&tools.opt)
            .arg("-Oz")
            .arg(&file)
            .arg("-o")
            .arg(&file))?;
    }
    Ok(())
}

fn run(command: &mut Command) -> Result<()> {
    let status = command.status().wrap_err_with(|| format!("{command:?}"))?;
    ensure!(status.success(), "{command:?}: {status}");
    Ok(())
}

fn names(folder: &Path) -> Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(folder)? {
        names.push(entry?.file_name().to_string_lossy().into_owned());
    }
    names.sort();
    Ok(names)
}

fn is(name: &str, extension: &str) -> bool {
    Path::new(name)
        .extension()
        .is_some_and(|found| found == extension)
}

struct File {
    /// O nome de origem.
    from: String,
    name: String,
    bytes: Vec<u8>,
}

impl File {
    fn integrity(&self) -> String {
        integrity(&self.bytes)
    }
}

fn integrity(bytes: &[u8]) -> String {
    format!("sha384-{}", STANDARD.encode(Sha384::digest(bytes)))
}

/// Como um script cita outro arquivo.
struct Citation {
    old: String,
    new: String,
    sum: String,
    size: usize,
}

/// Os arquivos com o nome de publicação. Eles se citam em círculo e só valem juntos, por
/// isso levam todos o mesmo resumo, tirado do conjunto.
fn publish(work: &Path, name: &str) -> Result<Vec<File>> {
    let mut files = Vec::new();
    for from in names(work)? {
        let bytes = fs::read(work.join(&from))?;
        files.push((from, bytes));
    }
    let mut all = Sha256::new();
    for (_, bytes) in &files {
        all.update(bytes);
    }
    let mut start = [0; 8];
    start.copy_from_slice(&all.finalize()[..8]);
    let sum = format!("{:016x}", u64::from_be_bytes(start));
    let mut files: Vec<_> = files
        .into_iter()
        .map(|(from, bytes)| File {
            name: published(&from, name, &sum),
            from,
            bytes,
        })
        .collect();
    let citations: Vec<_> = files
        .iter()
        .map(|file| Citation {
            old: file.from.clone(),
            new: file.name.clone(),
            sum: file.integrity(),
            size: file.bytes.len(),
        })
        .collect();
    for file in files.iter_mut().filter(|file| is(&file.from, "js")) {
        let text = String::from_utf8(std::mem::take(&mut file.bytes))?;
        file.bytes = cite(&text, &file.from, &citations)?.into_bytes();
    }
    Ok(files)
}

/// Todos começam pelo nome da página: é por ele que o `xtask wasm` acha o teto.
fn published(from: &str, name: &str, sum: &str) -> String {
    let rest = from.strip_prefix(name).unwrap_or(from);
    let (stem, extension) = rest.rsplit_once('.').unwrap_or((rest, ""));
    let (part, bindgen) = stem
        .strip_suffix("_bg")
        .map_or((stem, ""), |part| (part, "_bg"));
    let part = part.trim_start_matches('_').replace('_', "-");
    let dash = if part.is_empty() { "" } else { "-" };
    format!("{name}{dash}{part}-{sum}{bindgen}.{extension}")
}

/// Troca, num script, os endereços dos outros arquivos. O nome do módulo que o
/// WebAssembly importa é o mesmo texto e não pode mudar: só mudam o `from` e o `new URL`.
/// O pedaço é baixado pelo [`DOWNLOAD`], com a soma e o tamanho dele.
fn cite(text: &str, from: &str, files: &[Citation]) -> Result<String> {
    let mut text = text.to_owned();
    for Citation {
        old,
        new,
        sum,
        size,
    } in files
    {
        for dot in ["", "./"] {
            for quote in ['"', '\''] {
                for (before, after) in [("from ", ""), ("new URL(", ", import.meta.url)")] {
                    text = text.replace(
                        &format!("{before}{quote}{dot}{old}{quote}{after}"),
                        &format!("{before}{quote}./{new}{quote}{after}"),
                    );
                }
            }
        }
        if from == LOADER && is(old, "wasm") {
            let plain = format!("fetch(new URL(\"./{new}\", import.meta.url))");
            let checked =
                format!("download(new URL(\"./{new}\", import.meta.url), \"{sum}\", {size})");
            text = text.replace(&plain, &checked);
        }
    }
    if from == LOADER {
        // O principal quem baixa é a página.
        let is_part = |file: &&Citation| is(&file.old, "wasm") && !file.old.ends_with("_bg.wasm");
        let parts = files.iter().filter(is_part).count();
        ensure!(
            parts > 0 && text.matches("download(").count() == parts && !text.contains("fetch("),
            "um pedaço ficou sem a soma: o separador mudou o carregador"
        );
        text.push_str(DOWNLOAD);
    }
    Ok(text)
}

/// O `index.html` com os arquivos novos. O carregador também entra nele, para o navegador
/// conferir a soma dele e o buscar logo.
fn rewrite(html: &str, page: &Page, files: &[File]) -> Result<String> {
    let find = |from: &str| {
        files
            .iter()
            .find(|file| file.from == from)
            .wrap_err_with(|| format!("faltou {from}"))
    };
    let script = find(&format!("{}.js", page.name))?;
    let wasm = find(&format!("{}_bg.wasm", page.name))?;
    let loader = find(LOADER)?;
    let mut html = html.to_owned();
    for (old, new) in [(&page.script, script), (&page.wasm, wasm)] {
        let link = format!("href=\"/{old}\" crossorigin=\"anonymous\" integrity=\"");
        let (before, after) = html.split_once(&link).wrap_err("link sem integrity")?;
        let (_, after) = after.split_once('"').wrap_err("integrity sem fim")?;
        let sum = new.integrity();
        html = format!("{before}{link}{sum}\"{after}").replace(&**old, &new.name);
    }
    let link = format!(
        "<link rel=\"modulepreload\" href=\"/{}\" crossorigin=\"anonymous\" integrity=\"{}\"></head>",
        loader.name,
        loader.integrity(),
    );
    ensure!(
        html.matches("</head>").count() == 1,
        "index.html sem </head>"
    );
    Ok(html.replace("</head>", &link))
}

#[cfg(test)]
mod tests {
    use super::{Citation, DOWNLOAD, File, Page, cite, integrity, published, rewrite, setting};

    const HTML: &str = r#"<head><script type="module">
import init from '/grimorio-web-0a.js';
init({ module_or_path: '/grimorio-web-0b_bg.wasm' });</script>
<link rel="modulepreload" href="/grimorio-web-0a.js" crossorigin="anonymous" integrity="sha384-velho"><link rel="preload" href="/grimorio-web-0b_bg.wasm" crossorigin="anonymous" integrity="sha384-velho" as="fetch" type="application/wasm"></head>"#;

    fn file(from: &str) -> File {
        File {
            from: from.to_owned(),
            name: published(from, "grimorio-web", "ff"),
            bytes: from.as_bytes().to_vec(),
        }
    }

    #[test]
    fn every_file_starts_with_the_name_of_the_page() {
        let name = |from| published(from, "grimorio-web", "ff");
        assert_eq!(name("grimorio-web.js"), "grimorio-web-ff.js");
        assert_eq!(name("grimorio-web_bg.wasm"), "grimorio-web-ff_bg.wasm");
        assert_eq!(name("split_deck.wasm"), "grimorio-web-split-deck-ff.wasm");
        assert_eq!(name("__wasm_split.js"), "grimorio-web-wasm-split-ff.js");
    }

    #[test]
    fn the_page_points_to_the_new_files_with_their_sums() {
        let page = Page::read(HTML).unwrap();
        assert_eq!(page.name, "grimorio-web");
        let files = ["__wasm_split.js", "grimorio-web.js", "grimorio-web_bg.wasm"].map(file);
        let html = rewrite(HTML, &page, &files).unwrap();
        assert!(!html.contains("velho") && !html.contains("-0a") && !html.contains("-0b"));
        for file in &files {
            assert!(html.contains(&file.name) && html.contains(&file.integrity()));
        }
        assert!(Page::read("<head></head>").is_err());
    }

    #[test]
    fn a_part_is_never_fetched_without_its_sum() {
        let sum = integrity(b"pedaco");
        let files = [
            ("grimorio-web.js", "grimorio-web-ff.js"),
            ("split_deck.wasm", "grimorio-web-split-deck-ff.wasm"),
        ]
        .map(|(old, new)| Citation {
            old: old.to_owned(),
            new: new.to_owned(),
            sum: sum.clone(),
            size: 6,
        });
        let loader = "import { initSync } from \"./grimorio-web.js\";\nconst src = fetch(new URL(\"./split_deck.wasm\", import.meta.url));";
        let text = cite(loader, "__wasm_split.js", &files).unwrap();
        assert_eq!(
            text,
            format!(
                "import {{ initSync }} from \"./grimorio-web-ff.js\";\nconst src = download(new URL(\"./grimorio-web-split-deck-ff.wasm\", import.meta.url), \"{sum}\", 6);{DOWNLOAD}"
            )
        );
        // O comum a dois pedaços também leva a dele.
        let common = Citation {
            old: "chunk_3.wasm".to_owned(),
            new: "grimorio-web-chunk-3-ff.wasm".to_owned(),
            sum: integrity(b"comum"),
            size: 5,
        };
        let [script, part] = files;
        let files = [script, common, part];
        let both =
            format!("{loader}\nconst more = fetch(new URL(\"./chunk_3.wasm\", import.meta.url));");
        let text = cite(&both, "__wasm_split.js", &files).unwrap();
        assert!(text.contains(&format!("\"{}\", 5)", integrity(b"comum"))));
        // Um que o carregador não cita ficaria sem ela.
        assert!(cite(loader, "__wasm_split.js", &files).is_err());
        // O separador mudou a forma de baixar: a montagem para.
        assert!(cite("fetch(address)", "__wasm_split.js", &files).is_err());
        // O nome do módulo que o WebAssembly importa fica como está.
        let import = "return { \"./grimorio-web.js\": bindings };";
        assert_eq!(cite(import, "grimorio-web.js", &files).unwrap(), import);
    }

    #[test]
    fn the_versions_come_from_the_trunk_file() {
        let config = "[tools]\nwasm_bindgen = \"0.2.130\"\nwasm_opt = \"version_131\"\n";
        assert_eq!(setting(config, "wasm_opt").unwrap(), "version_131");
        assert!(setting(config, "sass").is_err());
    }
}
