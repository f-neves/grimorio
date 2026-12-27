//! O total impresso depois da barra, "269" em "001/269", por edição.

/// Lido na imagem de uma carta de cada edição, em 24/12/2026. O do Scryfall falta em quase metade
/// destas e está errado em três (`ss1`, `ust` e `v16`), por isso não entra: total errado faria a
/// carta perguntar sempre. Edição fora da lista fica sem total. De 2023 em diante o rodapé não o
/// traz, e a lista não cresce.
pub(crate) const TOTALS: [(&str, u32); 105] = [
    ("2x2", 331),
    ("2xm", 332),
    ("40k", 168),
    ("a25", 249),
    ("aer", 184),
    ("afr", 281),
    ("akh", 269),
    ("bbd", 254),
    ("bfz", 274),
    ("bro", 287),
    ("c14", 337),
    ("c15", 342),
    ("c16", 351),
    ("c17", 309),
    ("c18", 307),
    ("c19", 302),
    ("c20", 322),
    ("cc1", 8),
    ("cc2", 8),
    ("clb", 361),
    ("cm2", 312),
    ("cma", 320),
    ("cmr", 361),
    ("cn2", 221),
    ("cp1", 6),
    ("cp2", 6),
    ("cp3", 6),
    ("ddn", 82),
    ("ddo", 67),
    ("ddp", 80),
    ("ddq", 80),
    ("ddr", 76),
    ("dds", 65),
    ("ddt", 63),
    ("ddu", 76),
    ("dmr", 261),
    ("dmu", 281),
    ("dom", 269),
    ("dtk", 264),
    ("dvd", 62),
    ("e01", 106),
    ("e02", 47),
    ("eld", 269),
    ("ema", 249),
    ("emn", 205),
    ("evg", 62),
    ("exp", 45),
    ("frf", 185),
    ("gk1", 127),
    ("gk2", 133),
    ("gn2", 64),
    ("gn3", 136),
    ("gnt", 68),
    ("grn", 259),
    ("gs1", 40),
    ("gvl", 63),
    ("hou", 199),
    ("iko", 274),
    ("ima", 249),
    ("jvc", 62),
    ("khm", 285),
    ("kld", 264),
    ("ktk", 269),
    ("m15", 269),
    ("m19", 280),
    ("m20", 280),
    ("m21", 274),
    ("mh1", 254),
    ("mh2", 303),
    ("mid", 277),
    ("mm2", 249),
    ("mm3", 249),
    ("mps", 54),
    ("ncc", 93),
    ("neo", 302),
    ("ogw", 184),
    ("one", 271),
    ("ori", 272),
    ("pca", 156),
    ("q06", 10),
    ("rix", 196),
    ("rna", 259),
    ("snc", 281),
    ("soi", 297),
    ("ss1", 8),
    ("ss2", 8),
    ("ss3", 8),
    ("stx", 275),
    ("thb", 254),
    ("tsr", 289),
    ("uma", 254),
    ("und", 96),
    ("unf", 244),
    ("ust", 216),
    ("v14", 15),
    ("v15", 15),
    ("v16", 16),
    ("v17", 15),
    ("vow", 277),
    ("w16", 16),
    ("w17", 30),
    ("war", 264),
    ("xln", 279),
    ("zne", 30),
    ("znr", 280),
];

pub(crate) fn total(code: &str) -> Option<u32> {
    let at = TOTALS.binary_search_by_key(&code, |(code, _)| *code).ok()?;
    Some(TOTALS[at].1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_total_is_found() {
        for (code, printed) in TOTALS {
            assert_eq!(total(code), Some(printed), "{code} fora de ordem");
        }
        assert_eq!(total("xyz"), None);
    }
}
