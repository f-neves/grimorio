//! Ordem das listas de cartas, no deck e na coleção.
//!
//! O agrupamento por tipo é outra escolha, feita na tela: aqui se ordena uma
//! lista só.

use std::cmp::{Ordering, Reverse};

use crate::card_meta::{Color, is_land};
use crate::collation::CollationKey;

/// Critério de ordem.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SortMode {
    Newest,
    Oldest,
    Name,
    Color,
    ManaValue,
    Price,
    Quantity,
    Set,
}

impl SortMode {
    pub const ALL: [Self; 8] = [
        Self::Newest,
        Self::Oldest,
        Self::Name,
        Self::Color,
        Self::ManaValue,
        Self::Price,
        Self::Quantity,
        Self::Set,
    ];

    /// Código gravado nas preferências.
    pub fn code(self) -> &'static str {
        match self {
            Self::Newest => "date-desc",
            Self::Oldest => "date-asc",
            Self::Name => "name",
            Self::Color => "color",
            Self::ManaValue => "cmc",
            Self::Price => "price",
            Self::Quantity => "qty",
            Self::Set => "set",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.code() == code)
    }

    /// Título da lista quando ela não está agrupada por tipo.
    pub fn title(self) -> &'static str {
        match self {
            Self::Newest => "Mais recentes",
            Self::Oldest => "Mais antigas",
            Self::Name => "A → Z",
            Self::Color => "Por cor",
            Self::ManaValue => "Por custo de mana",
            Self::Price => "Mais caras primeiro",
            Self::Quantity => "Mais cópias primeiro",
            Self::Set => "Por set",
        }
    }
}

/// O que a ordenação precisa saber de uma carta.
#[derive(Debug, Clone, Copy, Default)]
pub struct SortableCard<'a> {
    pub name: &'a str,
    /// `None` quando não se sabe.
    pub colors: Option<&'a [Color]>,
    pub type_line: Option<&'a str>,
    pub mana_value: Option<f64>,
    pub quantity: i64,
    pub set_code: Option<&'a str>,
    /// Quando a carta foi cadastrada, em milissegundos.
    pub added_at: i64,
    pub price: Option<f64>,
}

/// Posição no eixo de cor: uma cor, na ordem WUBRG (0 a 4), multicolor (5),
/// incolor (6) e terreno (7).
pub fn color_rank(colors: Option<&[Color]>, type_line: Option<&str>) -> u8 {
    match colors.unwrap_or_default() {
        [] if is_land(type_line) => 7,
        [] => 6,
        [color] => match color {
            Color::White => 0,
            Color::Blue => 1,
            Color::Black => 2,
            Color::Red => 3,
            Color::Green => 4,
        },
        _ => 5,
    }
}

/// Ordena a lista pelo critério. Cartas empatadas ficam na ordem em que
/// estavam. `view` mostra os campos de cada item.
pub fn sort_cards<T>(items: &mut [T], mode: SortMode, view: impl Fn(&T) -> SortableCard<'_>) {
    items.sort_by_cached_key(|item| SortKey::new(mode, &view(item)));
}

/// Número que se ordena. Sem valor inválido: `NaN` conta como zero.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Number(f64);

impl Number {
    fn new(value: f64) -> Self {
        // Somar zero junta o zero negativo ao positivo.
        Self(if value.is_nan() { 0.0 } else { value + 0.0 })
    }
}

impl Eq for Number {}

impl PartialOrd for Number {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Number {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.total_cmp(&other.0)
    }
}

type ColorKey = (u8, CollationKey);

/// Só um critério é usado por lista, então as variantes nunca se misturam.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum SortKey {
    Newest(Reverse<i64>),
    Oldest(i64),
    Name(CollationKey),
    Color(ColorKey, CollationKey),
    /// Sem custo conhecido, conta como 99.
    ManaValue(Number, ColorKey, CollationKey),
    /// Sem preço, vai para o fim.
    Price(Reverse<Number>, CollationKey),
    Quantity(Reverse<i64>, CollationKey),
    /// Sem edição, vai para o fim.
    Set(bool, CollationKey, CollationKey),
}

impl SortKey {
    fn new(mode: SortMode, card: &SortableCard<'_>) -> Self {
        let name = || CollationKey::new(card.name);
        let color = || {
            let letters = card.colors.unwrap_or_default().iter();
            let letters: String = letters.map(|color| color.letter()).collect();
            (
                color_rank(card.colors, card.type_line),
                CollationKey::new(&letters),
            )
        };
        match mode {
            SortMode::Newest => Self::Newest(Reverse(card.added_at)),
            SortMode::Oldest => Self::Oldest(card.added_at),
            SortMode::Name => Self::Name(name()),
            SortMode::Color => Self::Color(color(), name()),
            SortMode::ManaValue => Self::ManaValue(
                Number::new(card.mana_value.unwrap_or(99.0)),
                color(),
                name(),
            ),
            SortMode::Price => {
                Self::Price(Reverse(Number::new(card.price.unwrap_or(-1.0))), name())
            }
            SortMode::Quantity => Self::Quantity(Reverse(card.quantity), name()),
            SortMode::Set => {
                let set_code = card.set_code.unwrap_or_default();
                Self::Set(set_code.is_empty(), CollationKey::new(set_code), name())
            }
        }
    }
}
