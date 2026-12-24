//! Números do deck principal: terrenos, curva de mana e contagem por tipo.

use crate::card_meta::{TypeGroup, is_back_land, is_land};
use crate::deck_import::CardZone;
use crate::decks::{DeckCard, Printing};

/// Última coluna da curva: reúne os custos de 10 em diante.
pub const LAST_COLUMN: u8 = 10;

/// Números do deck principal. As outras zonas não contam.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DeckStats {
    pub lands: u64,
    /// Cópias com terreno só no verso. Não estão em `lands`: contam como a mágica da frente,
    /// na curva e nos tipos.
    pub back_lands: u64,
    /// Média de custo das cópias que estão na curva.
    pub average_mana_value: Option<f64>,
    pub curve: ManaCurve,
    /// Cópias de cada tipo, na ordem da lista de deck, sem os tipos ausentes. A
    /// carta pendente conta em `Other`.
    pub types: Vec<(TypeGroup, u64)>,
}

/// Cópias por custo, sem os terrenos.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ManaCurve {
    /// Uma posição por coluna, de 0 a [`LAST_COLUMN`].
    pub copies: [u64; LAST_COLUMN as usize + 1],
    /// Cópias fora da curva por falta dos dados da carta, como as pendentes.
    pub left_out: u64,
}

/// Uma coluna da curva, como a tela a mostra.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CurveColumn {
    /// Custo, o mesmo que [`mana_column`] devolve.
    pub mana_value: u8,
    pub copies: u64,
    /// A última, que se escreve com um "+": "5+".
    pub is_last: bool,
}

impl ManaCurve {
    /// As colunas a mostrar: até uma depois do maior custo do deck, e a do zero
    /// só se houver carta nela. Vazia quando nenhuma carta tem custo conhecido.
    pub fn columns(&self) -> Vec<CurveColumn> {
        let columns = || (0..=LAST_COLUMN).zip(self.copies);
        let Some((highest, _)) = columns().rfind(|(_, copies)| *copies > 0) else {
            return Vec::new();
        };
        let last = LAST_COLUMN.min(highest + 1);
        columns()
            .filter(|&(at, copies)| at <= last && (at > 0 || copies > 0))
            .map(|(mana_value, copies)| CurveColumn {
                mana_value,
                copies,
                is_last: mana_value == last,
            })
            .collect()
    }
}

/// Coluna da curva em que a carta cai, para o filtro por custo. `None` no terreno
/// e na carta sem dados.
pub fn mana_column(printing: Option<&Printing>) -> Option<u8> {
    let printing = printing?;
    if is_land(Some(printing)) {
        return None;
    }
    (0..LAST_COLUMN)
        .find(|&column| printing.mana_value < f64::from(column) + 0.5)
        .or(Some(LAST_COLUMN))
}

/// Os números do deck, a partir de todas as cartas dele.
pub fn deck_stats(cards: &[DeckCard]) -> DeckStats {
    let mut stats = DeckStats::default();
    let mut types = TypeGroup::ALL.map(|group| (group, 0));
    let (mut total, mut known) = (0.0, 0.0);
    for card in cards.iter().filter(|card| card.zone == CardZone::Main) {
        let copies = u64::from(card.quantity);
        let group = TypeGroup::of(card.printing.as_ref());
        for (_, count) in types.iter_mut().filter(|(other, _)| *other == group) {
            *count += copies;
        }
        let Some(printing) = &card.printing else {
            stats.curve.left_out += copies;
            continue;
        };
        if is_back_land(printing) {
            stats.back_lands += copies;
        }
        match mana_column(Some(printing)) {
            Some(column) => {
                stats.curve.copies[usize::from(column)] += copies;
                total += printing.mana_value * f64::from(card.quantity);
                known += f64::from(card.quantity);
            }
            None => stats.lands += copies,
        }
    }
    stats.average_mana_value = (known > 0.0).then(|| total / known);
    stats.types = types.into_iter().filter(|(_, count)| *count > 0).collect();
    stats
}
