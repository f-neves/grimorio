//! Um arquivo de cada programa, com cartas de verdade e coleção inventada. Aqui estão em UTF-8
//! com `\n`; o teste os passa para os bytes que cada programa grava.
#![expect(
    clippy::unwrap_used,
    reason = "num teste, o erro inesperado deve parar tudo"
)]

use grimorio_core::csv::{CsvLanguage, CsvRow, ParsedCollection, csv_text, parse_collection_csv};

/// Quantidade, nome, edição, acabamento, condição, idioma, fim do id e se é proxy.
fn describe(row: &CsvRow) -> String {
    let language = match row.language() {
        CsvLanguage::Unsaid => "-",
        CsvLanguage::Known(code) => code,
        CsvLanguage::Unknown => "?",
    };
    let id = row.printing_id().unwrap_or_default();
    format!(
        "{} {} | {} {} | {} {} {language} | {} {}",
        row.quantity,
        row.name,
        row.set_code.as_deref().unwrap_or("-"),
        row.collector_number.as_deref().unwrap_or("-"),
        row.finish.code(),
        row.condition.code(),
        id.get(35..).unwrap_or("-"),
        if row.proxy { "proxy" } else { "real" },
    )
}

/// Tudo o que há no arquivo, sem nenhum aviso além de `skipped`.
fn read(bytes: &[u8], skipped: &[usize]) -> Vec<String> {
    read_with(bytes, skipped, &[])
}

/// O mesmo, com as colunas que não se leem.
fn read_with(bytes: &[u8], skipped: &[usize], unused: &[&str]) -> Vec<String> {
    let text = csv_text(bytes);
    assert_eq!(text.damaged, []);
    let ParsedCollection {
        rows,
        unknown_conditions,
        unknown_finishes,
        unknown_proxies,
        skipped: left,
        unused_columns,
        has_quantity,
        is_old_list,
    } = parse_collection_csv(&text.text).unwrap();
    assert_eq!(unknown_conditions, []);
    assert_eq!(unknown_finishes, []);
    assert_eq!(unknown_proxies, []);
    assert_eq!(unused_columns, unused);
    assert!(has_quantity);
    let is_list = text.text.contains("Quantidade,Carta,");
    assert_eq!(is_old_list, is_list);
    assert_eq!(left.iter().map(|s| s.line).collect::<Vec<_>>(), skipped);
    rows.iter().map(describe).collect()
}

/// O CSV da coleção do Grimório antigo não tem marca, nem quebra no fim.
#[test]
fn the_old_collection() {
    let text = include_str!("csv/grimorio-antigo.csv");
    let expected = [
        "3 Opt | DMR 60 | foil SP - | a real",
        "1 Fire // Ice | MH2 290 | nonfoil NM - | b proxy",
        "2 Borrowing 100,000 Arrows | PTK 33 | nonfoil NM - | - real",
        "4 Ilha | - - | nonfoil NM - | - real",
    ];
    assert_eq!(read(text.trim_end().as_bytes(), &[]), expected);
}

/// A lista que ele salva como CSV, com o título de cada parte numa linha sem quantidade.
#[test]
fn the_old_list() {
    let text = include_str!("csv/grimorio-antigo-lista.csv");
    let bytes = text.trim_end().replace('\n', "\r\n").into_bytes();
    let expected = [
        "3 Opt | DMR 60 | foil NM - | - real",
        "2 Borrowing 100,000 Arrows | PTK - | nonfoil NM - | - real",
        "4 Ilha | - - | nonfoil NM - | - real",
        "1 Ação | PLST DD1-33 | etched NM - | - real",
    ];
    assert_eq!(read(&bytes, &[5]), expected);
}

/// O deste programa, e ele salvo de novo pelo Excel: "CSV", em Windows-1252, "CSV UTF-8", com a
/// marca, e "Texto Unicode", em UTF-16 com tabulação.
#[test]
fn ours_and_what_excel_makes_of_it() {
    let text = include_str!("csv/grimorio.csv");
    let expected = [
        "3 Opt | DMR 60 | foil SP pt | a real",
        "1 Fire // Ice | MH2 290 | nonfoil NM en | b proxy",
        "2 Kongming, \"Sleeping Dragon\" | PTK 33 | nonfoil NM - | - real",
        "4 Ação | - - | nonfoil NM - | - real",
    ];
    let marked = format!("\u{feff}{text}");
    assert_eq!(read(marked.trim_end().as_bytes(), &[]), expected);
    let excel = text.replace('\n', "\r\n");
    let ansi: Vec<u8> = excel.chars().map(|c| u8::try_from(c).unwrap()).collect();
    assert_eq!(read(&ansi, &[]), expected);
    let utf8 = format!("\u{feff}{excel}");
    assert_eq!(read(utf8.as_bytes(), &[]), expected);
    let tabs = utf8.replace(';', "\t");
    let utf16: Vec<u8> = tabs.encode_utf16().flat_map(u16::to_le_bytes).collect();
    assert_eq!(read(&utf16, &[]), expected);
    // Sem as células vazias do fim, como fazem outras planilhas.
    let lines = excel.lines().map(|line| line.trim_end_matches(';'));
    let short = lines.collect::<Vec<_>>().join("\r\n") + "\r\n";
    assert_eq!(read(short.as_bytes(), &[]), expected);
}

/// O cabeçalho é suposto: é o que uma busca mostra de
/// <https://software.codidact.com/posts/294785/294787>, que transcreveria a ajuda do Moxfield. Nem
/// ela nem a ajuda abrem a programa. O que não se reconhece volta em `unused_columns`.
#[test]
fn moxfield() {
    let text = include_str!("csv/moxfield.csv");
    let expected = [
        "3 Opt | dmr 60 | foil NM en | - real",
        "1 Lightning Bolt | m11 149 | nonfoil SP pt | - real",
        "2 Fire // Ice | mh2 290 | etched HP ja | - proxy",
    ];
    let unused = [
        "Tradelist Count",
        "Tags",
        "Last Modified",
        "Alter",
        "Purchase Price",
    ];
    assert_eq!(read_with(text.as_bytes(), &[], &unused), expected);
}
