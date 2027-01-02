//! O WebAssembly do site e do aplicativo montados: teto de tamanho e extensões usadas (ADR 0002).

use std::collections::{BTreeSet, HashMap};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// O teto de cada `.wasm` do `dist/`, pelo começo do nome, em bytes: a medida do CI
/// mais 2%, arredondada para cima ao milhar. São separados porque quem abre o site
/// espera pela página, e o crescimento dela não pode se esconder no do worker.
///
/// Quem passar do teto por função nova sobe o teto no mesmo PR, com a medida e o
/// motivo no texto do PR. Passar sem função nova é defeito a procurar.
///
/// O worker foi de 1.652.238 a cerca de 1.790.000 com a conta do site antigo e a lista somada de
/// uma vez: as linhas de seis tabelas chegam da página em pedaços, são guardadas e comparadas.
/// Chegou a 1.815.120 com as fichas que faltam: a lista delas, o motivo de cada id sem ficha e a
/// marca de digital. E a 1.889.160 com as etiquetas: criar, mudar, apagar, pôr e tirar em várias
/// linhas do deck e da coleção. Com o desfazer da coleção e a mudança em parte das cópias, foi de
/// 1.922.877 a 1.974.323: guardar o que cada gravação mudou, conferir o que a tela devolve e pôr
/// as linhas de volta. E a 2.042.388 com a leva da câmera: cinco pedidos, a carta gravada com a
/// coleção, e a conferência das cópias que a pessoa tirou por outro caminho.
/// Foi de 2.062.505 a 2.113.917 com o limite de cópias cumprido na gravação: o corte de cada pedido,
/// o da lista importada e a linha do maybeboard que se divide.
/// Outros 38.000 são da carta da leva que volta como a linha estava: a linha guardada ao desfazer, com a
/// troca e as etiquetas, e o pedido repetido que não soma. Parte disso é a marca de proxy do leitor.
/// E de 2.156.407 a 2.157.124 com a correção da leva que reconhece a carta pelo `oracle_id` e a impressão
/// pelo id dela.
///
/// O pedaço do deck passou de 544.000 e chegou a 551.239 com as fichas que faltam: a fila que
/// fica atrás de quem digita, a divisão do lote recusado e a conferência do nome. A lista
/// colada o levou a 738.544, e saiu dele: vem no `split-data`, o de "Trazer meus dados". O que
/// os dois usam fica no `chunk`, que o carregador pede junto. Tinha ido de 534.153 a 568.248
/// com o passar de carta em carta: a ampliada com as vizinhas, o arrastar e as setas na lista.
/// E de 359.065 a 369.944 com o limite de cópias do formato, que a tela corta como o banco. O corte
/// levou o pedaço comum maior de 98.081 a 114.283 e, no aplicativo, a página de 824.533 a 827.698 e
/// o deck de 335.435 a 346.313. As telas que dizem o limite o levaram a 354.011: quanto cabe, na
/// quantidade e ao adicionar, a opção de mover apagada e a conferência do corte quando o banco cai.
///
/// O `split-data` foi de 163.404 a cerca de 269.700 com "Trazer meus dados": ler as respostas do
/// banco, que são grandes, a janela dos passos e os textos do resumo e da pergunta. A tela
/// Configurações, com o botão que o pede, fica na página.
/// Chegou a 281.212 quando a tela passou a perguntar ao banco se a tentativa entrou, e a mostrar
/// o que entrou quando o resumo se perde.
/// Foi de cerca de 271.500 a cerca de 420.200 com importar um arquivo CSV: ler e conferir o arquivo,
/// procurar as edições no Scryfall, a pergunta do banco e as telas de cada passo. Só vem quando a
/// pessoa abre uma dessas janelas. O `split-deck` desceu para cerca de 361.400: o que ele divide com
/// o importar passou aos comuns, e o teto dele desceu junto.
/// E a cerca de 428.900 com a leitura do arquivo aos pedaços, o nome que se confere com o id, os
/// avisos do acabamento e da proxy que não se reconhecem, e a pergunta que se refaz se o banco saiu.
/// E a cerca de 470.800 com escolher, no fim da importação, a edição das cartas que entraram sem ela.
///
/// O `split-collection` nasceu com 163.340: metade são os pedidos da coleção ao banco, também os
/// de mudar e importar. Com ele, o que mais de um pedaço usa se divide em três comuns, e o do
/// deck desceu: a carta ampliada passou a um deles.
/// Tinha chegado a 283.411, e 43 mil eram pedidos que a tela não faz: importar, retirar e cruzar
/// com os decks. Eles ficaram em interfaces à parte.
/// Foi de 235.900 a 355.446 com as mudanças: a fila delas, o "− n +" na linha e na carta ampliada,
/// a janela de mover, a seleção de várias, a barra do desfazer e a lista que muda sem outra
/// leitura. O pedaço comum maior e o worker subiram junto, com o pedido de desfazer.
/// Chegou a cerca de 378.000 quando mover, remover e desfazer passaram a esperar as quantidades,
/// e a falta de resposta a ser conferida também no local de destino. E a cerca de 388.000 com a
/// releitura antes de repetir, a da carta ampliada que está em outro local, e a seleção que larga
/// a linha que mudou. E a cerca de 396.000 com o número escrito no campo, que espera a vez, passa
/// de um trecho a outro com a linha, e diz quando não vale. E a cerca de 401.000 quando ele passou a
/// valer só com "Gravar" ou Enter.
/// E a cerca de 415.000 com os botões de criar e renomear um local, a janela que os abre e a vez
/// deles na fila. O que a janela do nome faz vem no `split-edit`, no primeiro toque: é o pedaço do
/// que muda os locais. A janela que espera um pedaço chegar saiu do deck para o comum maior, que
/// foi de 87.971 a 98.456. O `split-edit` nasceu com 18.670, só com o nome, e foi a cerca de
/// 73.300 com o menu do local, a lista de ordenar e a exclusão: a coleção não cresceu com eles.
/// E a cerca de 76.500 com o nome conferido no banco antes de gravar, e a pausa do toque no menu.
/// E a cerca de 153.300 com o que as cartas são: condição, acabamento, edição, etiquetas, proxy e
/// troca, com a escolha entre as edições e o aviso das etiquetas que a cópia perde. Ele também só
/// vem no primeiro toque.
/// E de cerca de 190.900 a cerca de 239.400 com exportar em CSV e em texto. Num pedaço à parte, o que
/// ele divide com os outros faria a coleção baixar 24.000 a mais ao abrir.
/// A página ganhou o baixar do navegador, cerca de 2.400.
///
/// O `split-viewer` nasceu com cerca de 37.550, com a carta ampliada, que estava num comum da
/// coleção e do deck.
///
/// O `split-scan`, da câmera, foi de 234.645 a 238.837 com o idioma e a estrela guardados na carta
/// sem nome, a pergunta da que ficou sem a vizinha ao reabrir a leva, e o que se diz de cada carta
/// quando a leva terminou noutra janela. E a 244.016 com as impressões lidas guardadas em cada
/// carta, que se comparam com as das vizinhas, e com o aviso do fim pelo que o banco tem. E a 259.962
/// com a dúvida calculada sobre a leva inteira, cada botão com o que a pessoa via da carta, a releitura
/// dos padrões sem resposta e o que entrou mais de uma vez, no fim. E a 275.889 com a conversão da
/// carta para os tipos do banco e de volta, a linha da coleção que sumiu e o aviso do ensaio.
/// E de 280.182 a 283.332 com a marca de proxy de uma carta só, num botão da câmera, da lista e das
/// perguntas de edição e de acabamento.
/// E de 283.299 a 291.566 com a câmera atrás da página: seguir o lugar dela, os dois avisos do
/// leitor e o que se diz de cada um a quem ouve.
///
/// A página do aplicativo foi a 855.177 com o índice de impressões, que o site não leva: quando
/// procurar outro, o download com o quanto já veio, e a entrega ao banco.
///
/// Os pedaços vêm antes da página porque o nome deles começa igual. `page` é a
/// página do aplicativo. Ela só é montada no PR que toca no aplicativo: quem sobe o teto
/// do site confere o dela com `gh workflow run app.yml --ref <ramo>`.
/// O `split-scan` foi de 291.403 a 306.909 com a tela do catálogo: o tamanho, o andamento e as falhas.
/// Com o leitor ligado foi a 428.744, e a 445.297 com a proxy reconhecida: a pergunta, o motivo em cada edição e a marca que chega
/// depois. Com o "ler de novo", a 455.139, e a 472.251 com os dois nomes da
/// carta, o idioma e a linha que diz de que carta se fala.
/// E de 493.382 a 610.944 com a leitura que não para: "Para conferir", com as respostas na linha e
/// para o grupo, 23.700; "Mais opções", 15.800; e o cancelar, o desfazer e o "ler de novo" na leva e
/// na câmera. Nenhum código veio de outro pedaço. O tipo de cada grupo, repetido por dentro da tela,
/// custava 16.000 e saiu.
/// E de 616.322 a 633.765 com a lanterna, o som e a vibração: os três botões, o que se diz ao tocar
/// neles, a escolha guardada no aparelho e a conta de um aviso por carta.
/// E a 654.286 com a imagem guardada das cartas em dúvida, corrigidas e relidas: o que se diz ao leitor
/// de cada uma, e a contagem com o apagar, em "Esta leva".
/// E de 676.594 a 711.420 com as telas do envio das imagens: a rede, a procura do código, o andamento e
/// a frase de cada fim. São centenas de funções pequenas, e só a parte da tela tem perto de 20.000.
const MAX_BYTES: [(&str, u64); 14] = [
    ("grimorio-web-chunk", 117_000),
    ("grimorio-web-split-data", 501_000),
    ("grimorio-web-split-deck", 391_000),
    ("grimorio-web-split-edit", 245_000),
    ("grimorio-web-split-viewer", 39_000),
    ("grimorio-web", 852_000),
    ("page-chunk", 115_000),
    ("page-split-data", 498_000),
    ("page-split-deck", 362_000),
    ("page-split-edit", 245_000),
    ("page-split-scan", 726_000),
    ("page-split-viewer", 39_000),
    ("page", 873_000),
    ("store-worker", 2_201_000),
];

/// O teto de cada página com os pedaços dela. Dividir repete código, e isso não aparece
/// no tamanho de cada arquivo.
/// A do aplicativo foi de 2.612.475 a 2.696.153 com a tela da câmera, que o site não leva: 74.780 no
/// pedaço dela, que só se baixa ao abri-la. E a 2.781.851 com a fila de perguntas, todas as edições
/// da carta e a lista da leva: 158.167 no mesmo pedaço.
/// A do site foi a 2.709.653 com a escolha da edição no fim da importação, toda no `split-data`.
/// E a do aplicativo a 2.923.032 com remover as cartas de um local, com 7.088 a mais no `split-edit`:
/// a pergunta, a janela que não fecha enquanto grava e o aviso do desfazer que se perdeu.
/// E de 2.971.267 a 3.000.759 com o limite de cópias do formato, que a tela corta como o banco. Com as
/// telas que o dizem, foi a cerca de 3.017.000, e a do site de 2.728.032 a cerca de 2.772.000.
/// E a mais cerca de 31.500 com o índice de impressões, na página do aplicativo. Foi a 3.078.275 com a
/// pergunta "Trocar" que conta o que cabe: a conta do limite passa a ir também no `split-data`.
/// E a 3.220.850 com o leitor da câmera ligado à tela: 428.744 no `split-scan`, com os pedidos da leva ao
/// banco e o que o leitor conta. Só baixa quem abre a câmera.
/// E a 3.237.580 com a proxy reconhecida na câmera. E de 3.285.968 a 3.406.350 com a leitura que não
/// para, toda no `split-scan`. E a 3.482.799 com o código do computador e o envio das imagens: 675.514 no
/// `split-scan`.
const MAX_PAGES: [(&str, u64); 2] = [("grimorio-web", 2_828_000), ("page", 3_553_000)];

/// O que a tela da coleção baixa ao abrir: o pedaço dela e os comuns que ele carrega. O arquivo
/// sozinho engana: o que ele divide com outro pedaço vai para um comum, e a tela baixa o mesmo.
/// Era de 564.904 com os locais, e foi a cerca de 589.000 com o botão e a janela de editar, e com
/// o que confere os locais quando o banco sai e volta. Aqui, no máximo 596.000.
/// Chegou a 595.726 no aplicativo, e desceu a cerca de 559.600 sem a carta ampliada.
const MAX_OPENING: [(&str, u64); 2] = [("grimorio-web", 596_000), ("page", 596_000)];

/// O pedaço da tela da coleção, que só tem teto junto com os comuns dele.
const COLLECTION: &str = "-split-collection-";

/// Extensões que o site pode exigir do navegador: as que o compilador liga
/// sozinho. Extensão nova só entra aqui depois de aprovada, porque o navegador
/// que não a conhece não abre o site.
const FEATURES: &[&str] = &[
    "bulk-memory",
    "bulk-memory-opt",
    "call-indirect-overlong",
    "multivalue",
    "mutable-globals",
    "nontrapping-fptoint",
    "reference-types",
    "sign-ext",
];

/// Confere os `.wasm` do `dist/` e conta todos os problemas de uma vez.
pub(crate) fn run(dist: &Path) -> Result<(), String> {
    let mut files = Vec::new();
    collect(dist, &mut files).map_err(|e| format!("{}: {e}", dist.display()))?;
    if files.is_empty() {
        return Err("nenhum WebAssembly no dist/".to_owned());
    }
    let mut problems = Vec::new();
    let mut pages = MAX_PAGES.map(|(name, max)| (name, max, 0));
    let mut sizes = HashMap::new();
    for path in files {
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        sizes.insert(name.clone().into_owned(), bytes.len() as u64);
        if name.contains(COLLECTION) {
            println!("{name}: {} bytes", bytes.len());
        } else if let Err(problem) = check_file(&name, bytes.len() as u64) {
            problems.push(problem);
        }
        for (page, _, size) in &mut pages {
            if name.starts_with(*page) {
                *size += bytes.len() as u64;
            }
        }
        if let Err(problem) = check_features(&bytes) {
            problems.push(format!("{}: {problem}", path.display()));
        }
    }
    for (page, max, size) in pages.into_iter().filter(|(.., size)| *size > 0) {
        println!("{page} com os pedaços: {size} bytes, teto de {max}");
        if let Err(problem) = check_size(size, max) {
            problems.push(format!("{page} com os pedaços: {problem}"));
        }
    }
    for (page, max) in MAX_OPENING {
        if let Err(problem) = check_opening(dist, page, max, &sizes) {
            problems.push(format!("{page}, a coleção ao abrir: {problem}"));
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\nerro: "))
    }
}

/// Soma o que a página baixa para abrir a coleção, pelo código que a própria página usa.
fn check_opening(
    dist: &Path,
    page: &str,
    max: u64,
    sizes: &HashMap<String, u64>,
) -> Result<(), String> {
    let start = format!("{page}{COLLECTION}");
    let Some(root) = sizes.keys().find(|name| name.starts_with(&start)) else {
        // A outra página não está neste `dist/`.
        let is_here = sizes.keys().any(|name| name.starts_with(page));
        return if is_here {
            Err(format!("falta o {start}*.wasm"))
        } else {
            Ok(())
        };
    };
    let loader = format!("{page}-wasm-split");
    let entries = std::fs::read_dir(dist).map_err(|e| format!("{}: {e}", dist.display()))?;
    let scripts = entries.filter_map(Result::ok).map(|entry| entry.path());
    let mut scripts = scripts.filter(|path| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        name.starts_with(&loader) && path.extension() == Some(OsStr::new("js"))
    });
    let path = scripts.next().ok_or(format!("falta o {loader}*.js"))?;
    let code = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let files = loaded_with(&code, root).ok_or(format!("não entendi o {}", path.display()))?;
    let mut size = 0;
    for file in &files {
        size += sizes.get(file).ok_or(format!("falta o {file}"))?;
    }
    println!(
        "{page}, a coleção ao abrir: {size} bytes em {} arquivos, teto de {max}",
        files.len()
    );
    check_size(size, max)
}

/// O arquivo `root` e todos os que a página carrega com ele. `None` se o código não tem a forma
/// que se conhece: `const nome = ...makeLoad(...new URL("./arquivo"..., [outros]);`.
fn loaded_with(code: &str, root: &str) -> Option<BTreeSet<String>> {
    let mut parts = HashMap::new();
    for part in code
        .split("\nconst ")
        .flat_map(|part| part.split("\nexport const "))
    {
        let Some((name, rest)) = part.split_once(" = ").filter(|(_, rest)| {
            rest.starts_with("makeLoad(") || rest.starts_with("wrapAsyncCb(makeLoad(")
        }) else {
            continue;
        };
        let file = rest.split_once("new URL(\"./")?.1.split_once('"')?.0;
        let others = rest.split_once("\n, [")?.1.split_once(']')?.0;
        let others = others.split(", ").filter(|other| !other.is_empty());
        parts.insert(name, (file, others.collect::<Vec<_>>()));
    }
    let mut files = BTreeSet::new();
    let mut next: Vec<&str> = parts
        .iter()
        .filter(|(_, (file, _))| *file == root)
        .map(|(name, _)| *name)
        .collect();
    while let Some(name) = next.pop() {
        let (file, others) = parts.get(name)?;
        if files.insert((*file).to_owned()) {
            next.extend(others);
        }
    }
    (!files.is_empty()).then_some(files)
}

fn collect(dir: &Path, files: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            collect(&path, files)?;
        } else if path.extension() == Some(OsStr::new("wasm")) {
            files.push(path);
        }
    }
    Ok(())
}

fn check_file(name: &str, size: u64) -> Result<(), String> {
    let max = MAX_BYTES.iter().find(|(start, _)| name.starts_with(start));
    let Some((_, max)) = max else {
        return Err(format!("{name}: sem teto em xtask/src/wasm.rs"));
    };
    println!("{name}: {size} bytes, teto de {max}");
    check_size(size, *max).map_err(|problem| format!("{name}: {problem}"))
}

fn check_size(size: u64, max: u64) -> Result<(), String> {
    if size <= max {
        return Ok(());
    }
    Err(format!(
        "o WebAssembly tem {size} bytes e passou {} do teto de {max}. Se foi função nova, o teto passa a {} em xtask/src/wasm.rs, com a medida e o motivo no PR",
        size - max,
        ceiling(size),
    ))
}

/// A medida mais 2%, arredondada para cima ao milhar.
fn ceiling(size: u64) -> u64 {
    (size * 102).div_ceil(100_000) * 1000
}

/// Basta ler a lista declarada: o wasm-opt recusa o arquivo que usa instrução de
/// extensão fora dela.
fn check_features(wasm: &[u8]) -> Result<(), String> {
    let declared = declared_features(wasm)
        .filter(|names| !names.is_empty())
        .ok_or("não declara as extensões que usa. O perfil `web` não pode ter `strip`")?;
    let new: Vec<&str> = declared
        .iter()
        .map(String::as_str)
        .filter(|name| !FEATURES.contains(name))
        .collect();
    if new.is_empty() {
        return Ok(());
    }
    Err(format!(
        "extensão fora da lista aprovada em xtask/src/wasm.rs: {}",
        new.join(", ")
    ))
}

/// Os nomes da seção `target_features`, ou nada se ela falta ou está quebrada.
fn declared_features(wasm: &[u8]) -> Option<Vec<String>> {
    let mut rest = wasm.strip_prefix(b"\0asm\x01\0\0\0")?;
    while let Some((&id, after)) = rest.split_first() {
        rest = after;
        let mut section = take_block(&mut rest)?;
        // Zero é seção com nome; as outras são o programa.
        if id != 0 || take_block(&mut section)? != b"target_features" {
            continue;
        }
        let mut names = Vec::new();
        for _ in 0..take_number(&mut section)? {
            // O sinal antes do nome diz se a extensão é usada (`+`) ou proibida (`-`).
            let (&sign, after) = section.split_first()?;
            section = after;
            let name = take_block(&mut section)?;
            if sign != b'-' {
                names.push(String::from_utf8_lossy(name).into_owned());
            }
        }
        return Some(names);
    }
    None
}

/// Um trecho precedido do seu tamanho.
fn take_block<'a>(bytes: &mut &'a [u8]) -> Option<&'a [u8]> {
    let len = take_number(bytes)?;
    let (block, rest) = bytes.split_at_checked(usize::try_from(len).ok()?)?;
    *bytes = rest;
    Some(block)
}

/// Um `u32` em LEB128: sete bits por byte, do menos para o mais significativo.
fn take_number(bytes: &mut &[u8]) -> Option<u32> {
    let mut value = 0;
    for shift in (0..32).step_by(7) {
        let (&byte, rest) = bytes.split_first()?;
        *bytes = rest;
        value |= u32::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Um módulo com uma seção de programa de 200 bytes, cujo tamanho ocupa dois
    /// bytes, e a seção de extensões com os nomes dados.
    fn module(features: &[&str]) -> Vec<u8> {
        let mut section = vec![15];
        section.extend(b"target_features");
        section.push(u8::try_from(features.len()).unwrap());
        for feature in features {
            section.push(feature.as_bytes()[0]);
            section.push(u8::try_from(feature.len() - 1).unwrap());
            section.extend(&feature.as_bytes()[1..]);
        }
        let mut wasm = b"\0asm\x01\0\0\0".to_vec();
        wasm.extend([10, 0xc8, 0x01]);
        wasm.extend([0; 200]);
        wasm.extend([0, u8::try_from(section.len()).unwrap()]);
        wasm.extend(section);
        wasm
    }

    #[test]
    fn the_ceiling_is_two_percent_rounded_up() {
        assert_eq!(ceiling(100_000), 102_000);
        assert_eq!(ceiling(100_001), 103_000);
        assert_eq!(ceiling(1), 1000);
    }

    #[test]
    fn only_above_the_ceiling_fails_and_says_by_how_much() {
        assert!(check_size(1000, 1000).is_ok());
        let error = check_size(1001, 1000).unwrap_err();
        assert!(
            error.contains("1001 bytes e passou 1 do teto de 1000"),
            "{error}"
        );
    }

    #[test]
    fn each_file_has_its_own_ceiling() {
        for (start, max) in MAX_BYTES {
            assert!(check_file(&format!("{start}-1a2b.wasm"), max).is_ok());
            assert!(check_file(&format!("{start}-1a2b.wasm"), max + 1).is_err());
        }
        assert!(check_file("outro_bg.wasm", 1).is_err());
    }

    #[test]
    fn what_the_collection_loads_is_read_from_the_page() {
        let load = |name: &str, file: &str, others: &str| {
            format!(
                "\n{name} = makeLoad(() => {{\n    download(new URL(\"./{file}\", import.meta.url));\n}}\n, [{others}]);"
            )
        };
        let code = [
            load("const __chunk_5", "c5.wasm", ""),
            load("const __chunk_6", "c6.wasm", ""),
            load("const __chunk_7", "c7.wasm", "__chunk_5"),
            load("export const load_deck", "deck.wasm", "__chunk_6"),
            load("export const load_collection", "col.wasm", "__chunk_7"),
        ]
        .concat();
        let files = loaded_with(&code, "col.wasm").unwrap();
        assert_eq!(
            files.iter().collect::<Vec<_>>(),
            ["c5.wasm", "c7.wasm", "col.wasm"]
        );
        assert_eq!(loaded_with(&code, "outro.wasm"), None);
        let missing = code.replace("const __chunk_5", "const outro");
        assert_eq!(loaded_with(&missing, "col.wasm"), None);
        assert_eq!(
            loaded_with(&code.replace("\n, [", "\n; ["), "col.wasm"),
            None
        );
    }

    #[test]
    fn a_new_feature_fails_and_is_named() {
        assert_eq!(
            check_features(&module(&["+sign-ext", "+multivalue"])),
            Ok(())
        );
        let error = check_features(&module(&["+sign-ext", "+simd128"])).unwrap_err();
        assert!(error.ends_with(": simd128"), "{error}");
    }

    #[test]
    fn a_forbidden_feature_is_not_a_used_one() {
        assert_eq!(
            check_features(&module(&["+sign-ext", "-shared-mem"])),
            Ok(())
        );
    }

    #[test]
    fn a_file_that_does_not_declare_its_features_fails() {
        let whole = module(&["+sign-ext"]);
        let without_section = &whole[..8 + 3 + 200];
        assert!(check_features(without_section).is_err());
        assert!(check_features(&module(&[])).is_err());
        assert!(check_features(&module(&["-shared-mem"])).is_err());
        assert!(check_features(&whole[..whole.len() - 1]).is_err());
        assert!(check_features(b"<!DOCTYPE html>").is_err());
    }

    #[test]
    fn every_webassembly_counts_and_nothing_else() {
        let id = format!("wasm-{}", std::process::id());
        let dir = std::env::temp_dir().join(id);
        std::fs::create_dir_all(dir.join("area")).unwrap();
        for name in ["a.wasm", "area/b.wasm", "a.js"] {
            std::fs::write(dir.join(name), []).unwrap();
        }
        let mut files = Vec::new();
        let found = collect(&dir, &mut files);
        std::fs::remove_dir_all(&dir).unwrap();
        found.unwrap();
        files.sort();
        assert_eq!(files, [dir.join("a.wasm"), dir.join("area/b.wasm")]);
    }
}
