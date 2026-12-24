//! O que se lê de uma carta: grupo de tipo, terreno, cores e formato.

use serde::{Deserialize, Serialize};

use crate::decks::Printing;
use crate::text::{has_word, normalize_name};

/// Grupo de tipo, na ordem de uma lista de deck.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TypeGroup {
    Creature,
    Planeswalker,
    Battle,
    Instant,
    Sorcery,
    Artifact,
    Enchantment,
    Land,
    Other,
}

impl TypeGroup {
    pub const ALL: [Self; 9] = [
        Self::Creature,
        Self::Planeswalker,
        Self::Battle,
        Self::Instant,
        Self::Sorcery,
        Self::Artifact,
        Self::Enchantment,
        Self::Land,
        Self::Other,
    ];

    /// Grupo da carta fora do campo. Criatura vence artefato e encantamento, e terreno vence
    /// artefato. Sem os dados, `Other`.
    pub fn of(printing: Option<&Printing>) -> Self {
        let line = own_types(printing).to_lowercase();
        [
            ("creature", Self::Creature),
            ("planeswalker", Self::Planeswalker),
            ("battle", Self::Battle),
            ("instant", Self::Instant),
            ("sorcery", Self::Sorcery),
            ("land", Self::Land),
            ("artifact", Self::Artifact),
            ("enchantment", Self::Enchantment),
        ]
        .into_iter()
        .find(|(word, _)| line.contains(word))
        .map_or(Self::Other, |(_, group)| group)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Creature => "Criaturas",
            Self::Planeswalker => "Planeswalkers",
            Self::Battle => "Batalhas",
            Self::Instant => "Mágicas instantâneas",
            Self::Sorcery => "Feitiços",
            Self::Artifact => "Artefatos",
            Self::Enchantment => "Encantamentos",
            Self::Land => "Terrenos",
            Self::Other => "Outros",
        }
    }
}

/// Os tipos que a carta tem fora do campo. A de duas faces é a da frente: a Saga que vira
/// criatura é encantamento, e a mágica com terreno atrás é mágica. A de duas metades, como
/// "Fire // Ice", é as duas.
fn own_types(printing: Option<&Printing>) -> &str {
    let Some(printing) = printing else {
        return "";
    };
    let line = &*printing.type_line;
    match line.split_once(" // ") {
        Some((front, _)) if printing.layout != "split" => front,
        _ => line,
    }
}

/// Terreno fora do campo.
pub fn is_land(printing: Option<&Printing>) -> bool {
    own_types(printing).to_lowercase().contains("land")
}

/// Terreno só no verso: "Sorcery // Land".
pub fn is_back_land(printing: &Printing) -> bool {
    !is_land(Some(printing)) && printing.type_line.to_lowercase().contains("land")
}

/// Terreno básico pela linha de tipo do Scryfall.
pub fn is_basic_by_type_line(type_line: Option<&str>) -> bool {
    let line = type_line.unwrap_or_default().to_lowercase();
    line.contains("basic") && line.contains("land")
}

/// Terreno básico pelo nome exato, em inglês ou português, para carta sem linha
/// de tipo. Acento, caixa e espaços não contam.
pub fn is_basic_land_name(name: Option<&str>) -> bool {
    name.is_some_and(|name| {
        matches!(
            normalize_name(name).as_str(),
            "plains"
                | "island"
                | "swamp"
                | "mountain"
                | "forest"
                | "wastes"
                | "snow-covered plains"
                | "snow-covered island"
                | "snow-covered swamp"
                | "snow-covered mountain"
                | "snow-covered forest"
                | "snow-covered wastes"
                | "planicie"
                | "ilha"
                | "pantano"
                | "montanha"
                | "floresta"
                | "ermo"
                | "planicie nevada"
                | "ilha nevada"
                | "pantano nevado"
                | "montanha nevada"
                | "floresta nevada"
                | "ermos nevados"
                | "planicie da neve"
                | "ilha da neve"
                | "pantano da neve"
                | "montanha da neve"
                | "floresta da neve"
        )
    })
}

/// Carta que se lê girando: dividida, de virar, plano ou batalha.
pub fn is_sideways(layout: Option<&str>, type_line: Option<&str>) -> bool {
    matches!(layout, Some("split" | "flip" | "planar"))
        || type_line
            .unwrap_or_default()
            .to_lowercase()
            .contains("battle")
}

/// Formato de uma cópia por carta. O formato é texto livre do usuário.
pub fn is_singleton_format(format: Option<&str>) -> bool {
    format.is_some_and(|f| {
        has_word(
            f,
            &[
                "commander",
                "brawl",
                "oathbreaker",
                "highlander",
                "edh",
                "pdh",
                "singleton",
                "canlander",
            ],
        )
    })
}

/// Formato que olha a identidade de cor, e não a cor do custo.
pub fn uses_color_identity(format: Option<&str>) -> bool {
    format.is_some_and(|f| {
        has_word(
            f,
            &[
                "commander",
                "edh",
                "brawl",
                "oathbreaker",
                "pdh",
                "canlander",
            ],
        )
    })
}

/// Cor de mana.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Color {
    White,
    Blue,
    Black,
    Red,
    Green,
}

impl Color {
    pub const ALL: [Self; 5] = [Self::White, Self::Blue, Self::Black, Self::Red, Self::Green];

    pub fn from_letter(letter: char) -> Option<Self> {
        match letter {
            'W' => Some(Self::White),
            'U' => Some(Self::Blue),
            'B' => Some(Self::Black),
            'R' => Some(Self::Red),
            'G' => Some(Self::Green),
            _ => None,
        }
    }

    pub fn letter(self) -> char {
        match self {
            Self::White => 'W',
            Self::Blue => 'U',
            Self::Black => 'B',
            Self::Red => 'R',
            Self::Green => 'G',
        }
    }
}

/// Cores da carta na ordem em que vieram, vazio quando incolor ou
/// desconhecida. Com `use_identity`, vale a identidade, se for conhecida.
pub fn card_colors(
    colors: Option<&str>,
    color_identity: Option<&str>,
    use_identity: bool,
) -> Vec<Color> {
    let source = color_identity.filter(|_| use_identity).or(colors);
    source
        .unwrap_or_default()
        .chars()
        .filter_map(Color::from_letter)
        .collect()
}

/// Como o filtro de cores compara a carta com a seleção.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ColorMode {
    /// As cores da carta cabem na seleção. Incolor cabe sempre.
    Subset,
    /// A carta tem exatamente as cores marcadas.
    Exact,
    /// A carta tem pelo menos as cores marcadas.
    Contains,
}

/// O que está marcado no filtro de cores.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ColorSelection {
    pub colors: Vec<Color>,
    pub colorless: bool,
}

/// A carta passa pelo filtro? Nada marcado deixa passar tudo.
pub fn color_matches(card: &[Color], selection: &ColorSelection, mode: ColorMode) -> bool {
    let selected = &selection.colors;
    if selected.is_empty() && !selection.colorless {
        return true;
    }
    let card_fits = card.iter().all(|c| selected.contains(c));
    let has_all = selected.iter().all(|c| card.contains(c));
    match mode {
        ColorMode::Subset => card_fits,
        ColorMode::Exact => card_fits && has_all,
        ColorMode::Contains if selected.is_empty() => card.is_empty(),
        ColorMode::Contains => has_all,
    }
}
