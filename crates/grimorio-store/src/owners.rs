//! De que carta é cada linha, para contar e cruzar a coleção com os decks
//! (ADR 0007).
//!
//! A regra do nome é a da importação de lista (`names`), sem os nomes que cada deck
//! aprendeu: vale a única carta
//! que o aparelho conhece com aquele nome, e com mais de uma a linha fica à parte.
//! Aqui não há zonas: contam todas as linhas, da coleção e dos decks.

use std::collections::{BTreeMap, BTreeSet};

use grimorio_core::collection::CardRef;
use grimorio_core::decks::CardKey;
use grimorio_core::text::normalize_name;
use rusqlite::Connection;

use crate::names::stored;
use crate::{Outcome, failed};

/// Uma carta, em qualquer impressão.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Card {
    /// O `oracle_id`.
    Known(String),
    /// O nome normalizado, quando não se sabe de que carta ele é.
    Named(String),
}

/// As linhas que valem, com ou sem carta conhecida.
const LINES: &str = "
    SELECT name, name_norm, oracle_id, printing_id FROM collection WHERE deleted_at IS NULL
    UNION ALL
    SELECT c.name, c.name_norm, c.oracle_id, c.printing_id
    FROM deck_cards c JOIN decks d ON d.id = c.deck_id
    WHERE c.deleted_at IS NULL AND d.deleted_at IS NULL";

type Found = BTreeMap<String, BTreeSet<Card>>;

/// As cartas dos nomes sem `oracle_id`.
#[derive(Debug, Default)]
pub(crate) struct Owners {
    owners: BTreeMap<String, Card>,
    /// As cartas a que o nome serve, quando são mais de uma.
    open: Found,
}

impl Owners {
    /// Resolve os nomes de todas as linhas e os de `asked`.
    pub(crate) fn find(conn: &Connection, asked: &[CardRef]) -> Outcome<Self> {
        let mut names: Vec<String> = conn
            .prepare_cached(&format!(
                "SELECT name FROM ({LINES}) WHERE oracle_id IS NULL
                 UNION
                 SELECT name FROM shared_cards WHERE oracle_id IS NULL AND deleted_at IS NULL"
            ))
            .and_then(|mut select| select.query_map([], |row| row.get(0))?.collect())
            .map_err(failed)?;
        let loose = asked.iter().filter(|card| card.oracle_id.is_none());
        names.extend(loose.map(|card| card.name.clone()));
        if names.is_empty() {
            return Ok(Self::default());
        }

        let keys: BTreeMap<String, CardKey> = names
            .iter()
            .map(|name| (normalize_name(name), CardKey::new(name, None, None, None)))
            .collect();
        let (mut shown, mut faces) = shown(conn, &keys)?;
        // As de duas faces primeiro: são também donas das faces.
        let (whole, single): (Vec<_>, Vec<_>) =
            keys.iter().partition(|(_, key)| !key.faces().is_empty());
        let (mut owners, mut open) = (BTreeMap::new(), Found::new());
        for (name, key) in whole.into_iter().chain(single) {
            let known = |cards: Vec<String>| cards.into_iter().map(Card::Known);
            let mut cards: BTreeSet<Card> = known(stored(conn, name, false)?).collect();
            let is_shown = shown.contains_key(name) || is_english(conn, name)?;
            cards.extend(shown.remove(name).unwrap_or_default());
            if !is_shown {
                cards.extend(known(stored(conn, name, true)?));
                cards.extend(faces.remove(name).unwrap_or_default());
            }
            let card = if cards.len() > 1 {
                open.insert(name.clone(), std::mem::take(&mut cards));
                None
            } else {
                cards.pop_first()
            };
            let card = card.unwrap_or_else(|| Card::Named(name.clone()));
            for face in key.faces() {
                faces.entry(face.clone()).or_default().insert(card.clone());
            }
            owners.insert(name.clone(), card);
        }
        Ok(Self { owners, open })
    }

    /// `name` já normalizado.
    pub(crate) fn card(&self, oracle: Option<String>, name: &str) -> Card {
        if let Some(oracle) = oracle {
            return Card::Known(oracle);
        }
        let found = self.owners.get(name).cloned();
        found.unwrap_or_else(|| Card::Named(name.to_owned()))
    }

    /// As outras cartas que esta pode ser, quando dela só se sabe o nome.
    pub(crate) fn doubts(&self, card: &Card) -> impl Iterator<Item = &Card> {
        let name = match card {
            Card::Named(name) => self.open.get(name),
            Card::Known(_) => None,
        };
        name.into_iter().flatten()
    }

    pub(crate) fn of(&self, card: &CardRef) -> Card {
        self.card(card.oracle_id.clone(), &normalize_name(&card.name))
    }
}

/// As cartas que alguma linha exibe com um destes nomes, inteiro e como face.
fn shown(conn: &Connection, wanted: &BTreeMap<String, CardKey>) -> Outcome<(Found, Found)> {
    let (mut whole, mut faces) = (Found::new(), Found::new());
    let mut select = conn
        .prepare_cached(&format!(
            "SELECT name, name_norm, oracle_id FROM ({LINES}) WHERE oracle_id IS NOT NULL"
        ))
        .map_err(failed)?;
    let mut rows = select.query([]).map_err(failed)?;
    while let Some(row) = rows.next().map_err(failed)? {
        let text = |column: usize| row.get_ref(column).map_err(failed);
        let name = text(1)?.as_str().unwrap_or_default();
        let oracle = || row.get(2).map(Card::Known).map_err(failed);
        if wanted.contains_key(name) {
            whole.entry(name.to_owned()).or_default().insert(oracle()?);
        }
        let name = text(0)?.as_str().unwrap_or_default();
        if name.contains(" // ") {
            for face in CardKey::new(name, None, None, None).faces() {
                if wanted.contains_key(face) {
                    faces.entry(face.clone()).or_default().insert(oracle()?);
                }
            }
        }
    }
    Ok((whole, faces))
}

/// É o nome em inglês de uma impressão que alguma linha usa?
fn is_english(conn: &Connection, name: &str) -> Outcome<bool> {
    let mut select = conn
        .prepare_cached(
            "SELECT p.name FROM printing_names n JOIN printings p ON p.id = n.printing_id
             WHERE n.name = ?1 AND n.is_face = 0 AND (
               EXISTS (SELECT 1 FROM collection c
                       WHERE c.printing_id = p.id AND c.deleted_at IS NULL)
               OR EXISTS (SELECT 1 FROM deck_cards c JOIN decks d ON d.id = c.deck_id
                          WHERE c.printing_id = p.id AND c.deleted_at IS NULL
                            AND d.deleted_at IS NULL))",
        )
        .map_err(failed)?;
    let mut rows = select.query([name]).map_err(failed)?;
    while let Some(row) = rows.next().map_err(failed)? {
        let english: String = row.get(0).map_err(failed)?;
        if normalize_name(&english) == name {
            return Ok(true);
        }
    }
    Ok(false)
}
