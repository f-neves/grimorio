//! A carta como o Scryfall a manda, e os nomes por que ela é achada.

use std::collections::BTreeSet;

use grimorio_core::card_meta::Color;
use grimorio_core::csv::CardFinish;
use grimorio_core::decks::Printing;
use grimorio_core::scan::{PrintBorder, PrintFrame, PrintLook};
use grimorio_core::search::{Edition, FoundCard, SearchError};
use grimorio_core::text::{fits_a_name, search_name, without_signs};
use serde::Deserialize;
use serde::de::IgnoredAny;

#[derive(Debug, Deserialize)]
pub(crate) struct Page {
    pub(crate) data: Vec<Card>,
    #[serde(default)]
    pub(crate) has_more: bool,
    /// Os pedidos de uma lista que o Scryfall não reconhece, como foram.
    #[serde(default)]
    pub(crate) not_found: Vec<Identifier>,
}

/// Um pedido de lista. Só interessa o que foi feito pelo id.
#[derive(Debug, Deserialize)]
pub(crate) struct Identifier {
    pub(crate) id: Option<String>,
}

impl Page {
    pub(crate) fn read(text: &str) -> Result<Self, SearchError> {
        serde_json::from_str(text).map_err(|error| SearchError::Failed(error.to_string()))
    }

    /// As cartas de papel.
    pub(crate) fn printings(&self) -> Vec<Printing> {
        self.cards(false)
    }

    /// As impressões que só existem nos jogos digitais.
    pub(crate) fn digital(&self) -> Vec<Printing> {
        self.cards(true)
    }

    /// O `oracle_id` das cartas de teste de jogo.
    pub(crate) fn playtest(&self) -> impl Iterator<Item = String> {
        let cards = self.data.iter().filter(|card| card.is_playtest());
        cards.filter_map(|card| Some(card.printing()?.oracle_id))
    }

    fn cards(&self, is_digital: bool) -> Vec<Printing> {
        let cards = self.data.iter();
        let cards = cards.filter(|card| card.is_digital() == is_digital);
        let printings = cards.filter_map(Card::printing);
        printings.filter(goes_in_a_deck).collect()
    }
}

#[derive(Debug, Deserialize)]
#[expect(clippy::struct_field_names, reason = "são os nomes do Scryfall")]
pub(crate) struct Card {
    pub(crate) id: String,
    lang: String,
    layout: String,
    set: String,
    pub(crate) set_name: Option<String>,
    collector_number: String,
    released_at: Option<String>,
    #[serde(default)]
    finishes: Vec<String>,
    #[serde(default)]
    games: Vec<String>,
    #[serde(default)]
    set_type: String,
    #[serde(default)]
    promo: bool,
    #[serde(default)]
    promo_types: Vec<String>,
    #[serde(default)]
    frame: String,
    #[serde(default)]
    frame_effects: Vec<String>,
    #[serde(default)]
    border_color: String,
    #[serde(default)]
    full_art: bool,
    #[serde(default)]
    textless: bool,
    #[serde(default)]
    color_identity: Vec<String>,
    #[serde(default)]
    card_faces: Vec<Face>,
    #[serde(flatten)]
    whole: Face,
}

/// O que tanto a carta quanto cada face podem trazer.
#[derive(Debug, Deserialize)]
struct Face {
    name: String,
    oracle_id: Option<String>,
    printed_name: Option<String>,
    flavor_name: Option<String>,
    cmc: Option<f64>,
    type_line: Option<String>,
    oracle_text: Option<String>,
    mana_cost: Option<String>,
    colors: Option<Vec<String>>,
    image_uris: Option<IgnoredAny>,
}

/// O que o Scryfall também chama de carta, e não vai num deck.
const NOT_CARDS: [&str; 5] = [
    "token",
    "double_faced_token",
    "emblem",
    "art_series",
    "front_card",
];

/// Marcador, cartão de tema e ficha também vêm com o leiaute de uma carta comum: esses só o
/// tipo separa.
pub(crate) fn goes_in_a_deck(printing: &Printing) -> bool {
    let kind = &*printing.type_line;
    !NOT_CARDS.contains(&&*printing.layout) && kind != "Card" && !kind.starts_with("Token")
}

/// Coleções que se compram em pacote ou em deck pronto. Ficam de fora Secret Lair, promoções,
/// brindes e reimpressões de luxo.
const REGULAR_SETS: [&str; 11] = [
    "expansion",
    "core",
    "masters",
    "commander",
    "draft_innovation",
    "eternal",
    "starter",
    "duel_deck",
    "planechase",
    "archenemy",
    "premium_deck",
];
/// A The List vem como `masters`, mas repete cartas de outras coleções com o número delas.
const THE_LIST: &str = "plst";
const SPECIAL_FRAMES: [&str; 5] = [
    "showcase",
    "extendedart",
    "inverted",
    "etched",
    "shatteredglass",
];
/// Tipos de promo que não dizem que promo é: só vale o seguinte.
const VAGUE_PROMOS: [&str; 3] = ["boosterfun", "universesbeyond", "playtest"];
/// Quando a moldura moderna chegou. Depois disso, a antiga é tratamento especial.
const MODERN_FRAME: &str = "2003-07-28";

/// Uma carta de papel dos dados em massa, para montar o índice de nomes.
#[derive(Debug, Clone, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "cada um é uma pergunta à parte"
)]
pub struct BulkCard {
    pub printing: Printing,
    /// `AAAA-MM-DD`, ou vazia se o Scryfall não diz.
    pub released_at: String,
    pub has_image: bool,
    /// De uma coleção regular, e não promocional.
    pub is_regular: bool,
    /// Sem tratamento especial de moldura, borda ou arte.
    pub is_plain: bool,
    /// Carta de teste de jogo.
    pub is_playtest: bool,
    pub set_name: String,
    /// De uma edição só de promos.
    pub is_promo_set: bool,
    pub finishes: Vec<CardFinish>,
    /// Os nomes que só esta impressão traz, inteiro e de cada face: "The Recycler" é a Loxodon
    /// Warhammer.
    pub titles: BTreeSet<String>,
    /// Os nomes impressos, inteiro e de cada face, também o que é igual ao inglês.
    pub printed_names: BTreeSet<String>,
    pub look: PrintLook,
    /// A moldura ou a borda que este programa não conhece, com o nome do Scryfall.
    pub strange_looks: Vec<String>,
}

impl BulkCard {
    /// `None` na que só existe nos jogos digitais, não vai num deck ou não diz de que
    /// carta é.
    pub fn read(json: &str) -> serde_json::Result<Option<Self>> {
        let card: Card = serde_json::from_str(json)?;
        if !card.games.iter().any(|game| game == "paper") {
            return Ok(None);
        }
        let has_image = |face: &Face| face.image_uris.is_some();
        let printing = card.printing().filter(goes_in_a_deck);
        Ok(printing.map(|printing| Self {
            printing,
            released_at: card.released_at.clone().unwrap_or_default(),
            has_image: has_image(&card.whole) || card.card_faces.iter().any(has_image),
            is_regular: !card.promo
                && card.set != THE_LIST
                && REGULAR_SETS.contains(&&*card.set_type),
            is_plain: card.is_plain(),
            is_playtest: card.is_playtest(),
            set_name: card.set_name.clone().unwrap_or_default(),
            is_promo_set: card.set_type == "promo",
            finishes: card.finishes().collect(),
            titles: card.titles(),
            printed_names: std::iter::once(&card.whole)
                .chain(&card.card_faces)
                .filter_map(|face| face.printed_name.clone())
                .collect(),
            look: card.look(),
            strange_looks: card.strange_looks(),
        }))
    }
}

/// Uma ficha, que não vai em deck e pode ter nome e número de carta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BulkToken {
    /// O código no Scryfall: as de `akh` estão em `takh`.
    pub set: String,
    pub number: String,
    /// O nome inteiro e o de cada face.
    pub names: Vec<String>,
}

impl BulkToken {
    /// `None` na que não é ficha de papel.
    pub fn read(json: &str) -> serde_json::Result<Option<Self>> {
        let card: Card = serde_json::from_str(json)?;
        let is_token = matches!(&*card.layout, "token" | "double_faced_token" | "emblem")
            || card
                .whole
                .type_line
                .as_deref()
                .is_some_and(|kind| kind.starts_with("Token"));
        let is_paper = card.games.iter().any(|game| game == "paper");
        if !is_token || !is_paper {
            return Ok(None);
        }
        let mut names: Vec<_> = card
            .card_faces
            .iter()
            .map(|face| face.name.clone())
            .collect();
        names.push(card.whole.name.clone());
        Ok(Some(Self {
            set: card.set,
            number: card.collector_number,
            names,
        }))
    }
}

impl Card {
    /// O Scryfall marca a carta de teste de jogo, seja de que coleção for.
    fn is_playtest(&self) -> bool {
        self.promo_types.iter().any(|kind| kind == "playtest")
    }

    /// Só existe nos jogos digitais.
    pub(crate) fn is_digital(&self) -> bool {
        !self.games.is_empty() && !self.games.iter().any(|game| game == "paper")
    }

    fn look(&self) -> PrintLook {
        let has_effect = |name: &str| self.frame_effects.iter().any(|effect| effect == name);
        let is_kind = |kind: &&String| !VAGUE_PROMOS.contains(&&***kind);
        PrintLook {
            frame: PrintFrame::from_name(&self.frame),
            border: PrintBorder::from_name(&self.border_color),
            is_full_art: self.full_art,
            is_showcase: has_effect("showcase"),
            is_extended: has_effect("extendedart"),
            promo: self.promo_types.iter().find(is_kind).cloned(),
        }
    }

    fn strange_looks(&self) -> Vec<String> {
        let look = self.look();
        let frame = (look.frame == PrintFrame::Other).then(|| format!("moldura {:?}", self.frame));
        let border = look.border == PrintBorder::Other;
        let border = border.then(|| format!("borda {:?}", self.border_color));
        frame.into_iter().chain(border).collect()
    }

    fn is_plain(&self) -> bool {
        let is_retro = matches!(&*self.frame, "1993" | "1997")
            && self.released_at.as_deref() >= Some(MODERN_FRAME);
        let is_special = |effect: &String| SPECIAL_FRAMES.contains(&&**effect);
        !(is_retro
            || self.full_art
            || self.textless
            || self.border_color == "borderless"
            || self.frame_effects.iter().any(is_special)
            || self.promo_types.iter().any(|kind| kind == "boosterfun"))
    }

    /// `None` na que não diz de que carta é: não há como guardá-la.
    pub(crate) fn printing(&self) -> Option<Printing> {
        let whole = &self.whole;
        // A reversível é a mesma carta dos dois lados: vale a primeira face.
        let twice = self.layout == "reversible_card"
            && self
                .card_faces
                .iter()
                .all(|face| face.name == self.card_faces[0].name);
        let faces = match self.card_faces.first() {
            Some(first) if twice => std::slice::from_ref(first),
            _ => &self.card_faces,
        };
        let name = match faces.first() {
            Some(first) if twice => &first.name,
            _ => &whole.name,
        };
        let join = |field: fn(&Face) -> Option<&String>, between: &str| {
            let of_faces = || {
                let all = faces
                    .iter()
                    .filter_map(field)
                    .filter(|text| !text.is_empty());
                all.map(String::as_str).collect::<Vec<_>>().join(between)
            };
            field(whole).cloned().unwrap_or_else(of_faces)
        };
        // Face sem nome próprio nesta impressão fica com o inglês.
        let named = |field: fn(&Face) -> Option<&String>| {
            let of_faces = || {
                faces.iter().any(|face| field(face).is_some()).then(|| {
                    let all = faces
                        .iter()
                        .map(|face| field(face).unwrap_or(&face.name).as_str());
                    all.collect::<Vec<_>>().join(" // ")
                })
            };
            field(whole).cloned().or_else(of_faces)
        };
        let printed = named(|face| face.printed_name.as_ref());
        let flavor = named(|face| face.flavor_name.as_ref());
        let printed_name = if self.lang == "en" {
            flavor.or(printed)
        } else {
            printed.or(flavor)
        };
        // Com uma cor em cada face, a carta tem a da frente. A de duas metades traz a cor inteira.
        let front = || faces.first().and_then(|face| face.colors.as_ref());
        let colors = whole.colors.as_ref().or_else(front);
        let has_color = |color: &Color| {
            colors.is_some_and(|colors| colors.iter().any(|c| letter(c) == Some(*color)))
        };
        let in_identity = |color: &Color| {
            self.color_identity
                .iter()
                .any(|c| letter(c) == Some(*color))
        };
        let first_face = |face: &Face| face.oracle_id.clone();
        Some(Printing {
            id: self.id.clone(),
            oracle_id: first_face(whole).or_else(|| faces.iter().find_map(first_face))?,
            set_code: self.set.clone(),
            collector_number: self.collector_number.clone(),
            lang: self.lang.clone(),
            name: name.clone(),
            printed_name: printed_name.filter(|printed| printed != name),
            type_line: join(|face| face.type_line.as_ref(), " // "),
            oracle_text: join(|face| face.oracle_text.as_ref(), "\n//\n"),
            mana_cost: join(|face| face.mana_cost.as_ref(), " // "),
            mana_value: whole
                .cmc
                .or_else(|| faces.iter().find_map(|face| face.cmc))
                .unwrap_or(0.0),
            colors: Color::ALL.into_iter().filter(has_color).collect(),
            color_identity: Color::ALL.into_iter().filter(in_identity).collect(),
            layout: self.layout.clone(),
            has_back: self
                .card_faces
                .get(1)
                .is_some_and(|back| back.image_uris.is_some()),
        })
    }

    /// O nome é um dos que a impressão traz? O da carta, o impresso e o de sabor, inteiros ou de
    /// uma face. Guarda mais nomes que [`Card::printing`], que fica com um impresso só.
    pub(crate) fn is_named(&self, name: &str) -> bool {
        let wanted = Wanted::new(name);
        let sides = std::iter::once(&self.whole).chain(&self.card_faces);
        let mut names = sides.flat_map(|side| {
            let others = [&side.printed_name, &side.flavor_name];
            others.into_iter().flatten().chain([&side.name])
        });
        names.any(|name| {
            let mut parts = name.split(" // ").chain([name.as_str()]);
            parts.any(|part| wanted.differs(part).is_some())
        })
    }

    fn titles(&self) -> BTreeSet<String> {
        let faces = &self.card_faces;
        let mut all: BTreeSet<_> = self.whole.flavor_name.iter().cloned().collect();
        all.extend(faces.iter().filter_map(|face| face.flavor_name.clone()));
        if faces.iter().any(|face| face.flavor_name.is_some()) {
            let names = faces
                .iter()
                .map(|face| face.flavor_name.as_ref().unwrap_or(&face.name).as_str());
            all.insert(names.collect::<Vec<_>>().join(" // "));
        }
        let parts = all.iter().flat_map(|name| name.split(" // "));
        let parts: Vec<_> = parts.map(str::to_owned).collect();
        all.extend(parts);
        all
    }

    fn finishes(&self) -> impl Iterator<Item = CardFinish> {
        let codes = self.finishes.iter();
        codes.filter_map(|code| CardFinish::from_code(code))
    }

    pub(crate) fn edition(&self) -> Option<Edition> {
        Some(Edition {
            card: found(self.printing()?),
            set_name: self.set_name.clone(),
            released_at: self.released_at.clone(),
            finishes: self.finishes().collect(),
        })
    }
}

fn letter(code: &str) -> Option<Color> {
    code.chars().next().and_then(Color::from_letter)
}

/// O nome a mostrar: o impresso em português ou, em inglês, o de sabor. Carta em
/// outro idioma aparece com o nome em inglês.
pub(crate) fn found(printing: Printing) -> FoundCard {
    let printed = printing
        .printed_name
        .as_ref()
        .filter(|_| is_shown(&printing));
    FoundCard {
        name: printed.unwrap_or(&printing.name).clone(),
        printing,
    }
}

/// Nos idiomas que o aplicativo mostra.
pub(crate) fn is_shown(printing: &Printing) -> bool {
    matches!(&*printing.lang, "en" | "pt")
}

/// O Scryfall não conta os sinais: perguntar por "-----" traz todas as cartas. Só o
/// sublinhado ele conta, e há carta que se chama "_____". Texto comprido demais também não
/// é nome.
pub(crate) fn can_be_asked(name: &str) -> bool {
    let name = name.trim();
    let is_blank = !name.is_empty() && name.chars().all(|c| c == '_');
    fits_a_name(name) && (is_blank || name.chars().any(char::is_alphanumeric))
}

/// Como um nome serve a uma carta, do melhor para o pior.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Match {
    English {
        is_face: bool,
    },
    /// Nome de sabor, numa impressão em inglês.
    Flavor {
        is_face: bool,
    },
    Portuguese {
        is_face: bool,
    },
    Other {
        is_face: bool,
    },
}

/// Um nome pedido. A ordem é a da comparação sem sinais.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Wanted {
    key: String,
    /// Com os sinais: "Waste Land" e "Wasteland" são cartas diferentes.
    text: String,
}

impl Wanted {
    pub(crate) fn new(text: &str) -> Self {
        let text = search_name(text);
        Self {
            key: without_signs(&text),
            text,
        }
    }

    pub(crate) fn key(&self) -> &str {
        &self.key
    }

    /// `None` se o nome é outro. Senão, se ele só bate sem contar os sinais.
    fn differs(&self, name: &str) -> Option<bool> {
        let name = search_name(name);
        (without_signs(&name) == self.key).then(|| name != self.text)
    }
}

/// Como o nome serve à carta e, entre os que servem igual, se só bate sem contar os sinais.
pub(crate) fn matches(printing: &Printing, wanted: &Wanted) -> Option<(Match, bool)> {
    let find = |name: &str| {
        if let Some(differs) = wanted.differs(name) {
            return Some((false, differs));
        }
        let faces = name.split(" // ").filter(|face| *face != name);
        let differs = faces.filter_map(|face| wanted.differs(face)).min()?;
        Some((true, differs))
    };
    if let Some((is_face, differs)) = find(&printing.name) {
        return Some((Match::English { is_face }, differs));
    }
    let (is_face, differs) = find(printing.printed_name.as_deref()?)?;
    let how = match &*printing.lang {
        "en" => Match::Flavor { is_face },
        "pt" => Match::Portuguese { is_face },
        _ => Match::Other { is_face },
    };
    Some((how, differs))
}

/// Uma carta que serve ao nome.
pub(crate) struct Candidate {
    pub(crate) how: Match,
    pub(crate) card: FoundCard,
    pub(crate) is_playtest: bool,
}

/// As cartas que melhor servem ao nome: uma impressão de cada, de preferência num
/// idioma que se mostra. As de teste de jogo, cujo `oracle_id` está em `playtest`, vêm no
/// fim.
pub(crate) fn best<'a>(
    printings: impl IntoIterator<Item = &'a Printing>,
    wanted: &Wanted,
    playtest: &BTreeSet<String>,
) -> Vec<Candidate> {
    let all = printings.into_iter();
    let mut all: Vec<_> = all
        .filter_map(|printing| Some((matches(printing, wanted)?, printing)))
        .collect();
    all.sort_by_key(|(how, printing)| {
        let is_playtest = playtest.contains(&printing.oracle_id);
        (
            *how,
            is_playtest,
            !is_shown(printing),
            printing.lang != "en",
        )
    });
    let first = all.first().map(|(how, _)| *how);
    let mut out: Vec<Candidate> = Vec::new();
    for (how, printing) in all {
        let is_new = out
            .iter()
            .all(|other| other.card.printing.oracle_id != printing.oracle_id);
        if Some(how) == first && is_new {
            let mut card = found(printing.clone());
            if matches!(how.0, Match::English { .. }) {
                card.name.clone_from(&printing.name);
            }
            out.push(Candidate {
                how: how.0,
                card,
                is_playtest: playtest.contains(&printing.oracle_id),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// As cores são as do Scryfall: numa carta de duas faces, só cada face as traz.
    #[test]
    fn a_card_has_the_colors_of_its_front() {
        let colors = |layout: &str, whole: &[&str], faces: [&[&str]; 2]| {
            let face = |colors: &[&str]| match colors {
                ["sem"] => json!({"name": "A"}),
                _ => json!({"name": "A", "colors": colors}),
            };
            let mut card = json!({
                "id": "1", "oracle_id": "2", "lang": "en", "layout": layout, "set": "tst",
                "collector_number": "1", "name": "A // B", "card_faces": faces.map(face),
                "color_identity": ["W", "U", "B", "R", "G"],
            });
            if whole != ["sem"] {
                card["colors"] = json!(whole);
            }
            let card: Card = serde_json::from_value(card).unwrap();
            let printing = card.printing().unwrap();
            assert_eq!(printing.color_identity, Color::ALL);
            let letters = printing.colors.iter().map(|color| color.letter());
            letters.collect::<String>()
        };
        let none = ["sem"].as_slice();
        // Esika, Search for Azcanta, Westvale Abbey, Fire // Ice e Bonecrusher Giant.
        let all = ["B", "G", "R", "U", "W"].as_slice();
        assert_eq!(colors("modal_dfc", none, [&["G"], all]), "G");
        assert_eq!(colors("transform", none, [&["U"], &[]]), "U");
        assert_eq!(colors("transform", none, [&[], &["B"]]), "");
        assert_eq!(colors("split", &["R", "U"], [none, none]), "UR");
        assert_eq!(colors("adventure", &["R"], [none, none]), "R");
    }
}
