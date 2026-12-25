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
use grimorio_core::storage::StoreError;
use grimorio_core::text::normalize_name;
use rusqlite::Connection;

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

/// As cartas de cada nome ou impressão.
type Found = BTreeMap<String, BTreeSet<Card>>;

/// Os nomes normalizados das linhas de cada impressão.
type Prints = BTreeMap<String, BTreeSet<String>>;

/// As cartas dos nomes sem `oracle_id`.
#[derive(Debug, Default)]
pub(crate) struct Owners {
    named: BTreeMap<String, Card>,
    /// As cartas a que o nome serve, quando são mais de uma.
    open: Found,
    /// As cartas das impressões que alguma linha sem carta conhecida usa.
    prints: BTreeMap<String, Card>,
}

impl Owners {
    /// Resolve os nomes de todas as linhas e os de `asked`.
    pub(crate) fn find(conn: &Connection, asked: &[CardRef]) -> Outcome<Self> {
        let Loose { names, prints } = Loose::read(conn, asked)?;
        if names.is_empty() {
            return Ok(Self::default());
        }

        let mut shown = Shown::read(conn, &names, &prints)?;
        let mut stored = stored(conn, &names)?;
        let english = english(conn, &names)?;
        // As de duas faces primeiro: são também donas das faces.
        let (whole, single): (Vec<_>, Vec<_>) =
            names.iter().partition(|(_, faces)| !faces.is_empty());
        let (mut owners, mut open) = (BTreeMap::new(), Found::new());
        for (name, faces) in whole.into_iter().chain(single) {
            let is_shown = shown.whole.contains_key(name) || english.contains(name);
            let mut cards = stored.whole.remove(name).unwrap_or_default();
            cards.extend(shown.whole.remove(name).unwrap_or_default());
            if !is_shown {
                cards.extend(stored.faces.remove(name).unwrap_or_default());
                cards.extend(shown.faces.remove(name).unwrap_or_default());
            }
            let card = if cards.len() > 1 {
                open.insert(name.clone(), std::mem::take(&mut cards));
                None
            } else {
                cards.pop_first()
            };
            let card = card.unwrap_or_else(|| Card::Named(name.clone()));
            for face in faces {
                let owners = shown.faces.entry(face.clone()).or_default();
                owners.insert(card.clone());
            }
            owners.insert(name.clone(), card);
        }
        let mut found = Self {
            named: owners,
            open,
            prints: BTreeMap::new(),
        };
        found.join_prints(&prints, shown.prints);
        Ok(found)
    }

    /// Linhas com a mesma impressão são da mesma carta, ainda que falte a ficha e o nome de cada
    /// uma seja outro. `loose` são os nomes das que não têm carta conhecida, e `prints`, as
    /// cartas das que têm, por impressão.
    fn join_prints(&mut self, loose: &Prints, mut prints: Found) {
        for (print, names) in loose {
            let cards = prints.entry(print.clone()).or_default();
            // O nome que serve a duas cartas não diz qual é: a impressão é que diz.
            let names = names.iter().filter(|name| !self.open.contains_key(*name));
            cards.extend(names.map(|name| self.card(None, name)));
        }
        // Dois nomes da mesma impressão passam a ser um só, também nas linhas sem impressão.
        let mut same = BTreeMap::<Card, Card>::new();
        let last = |same: &BTreeMap<Card, Card>, mut card: Card| {
            while let Some(next) = same.get(&card) {
                card = next.clone();
            }
            card
        };
        for cards in prints.values() {
            let cards: BTreeSet<Card> = cards.iter().map(|c| last(&same, c.clone())).collect();
            let known = cards.iter().filter(|card| matches!(card, Card::Known(_)));
            // Com duas cartas conhecidas, os nomes é que estão errados: cada um fica com a sua.
            if known.count() > 1 {
                continue;
            }
            // As conhecidas vêm primeiro na ordem.
            let mut cards = cards.into_iter();
            if let Some(first) = cards.next() {
                same.extend(cards.map(|card| (card, first.clone())));
            }
        }
        for card in self.named.values_mut() {
            *card = last(&same, card.clone());
        }
        for (print, cards) in prints {
            let mut cards: BTreeSet<Card> = cards.into_iter().map(|c| last(&same, c)).collect();
            if let (Some(card), true) = (cards.pop_first(), cards.is_empty()) {
                self.prints.insert(print, card);
            }
        }
    }

    /// A carta de uma linha. `name` já normalizado.
    pub(crate) fn line(&self, oracle: Option<String>, name: &str, printing: Option<&str>) -> Card {
        let print = printing.filter(|_| oracle.is_none());
        let print = print.and_then(|id| self.prints.get(id));
        print.cloned().unwrap_or_else(|| self.card(oracle, name))
    }

    /// `name` já normalizado.
    pub(crate) fn card(&self, oracle: Option<String>, name: &str) -> Card {
        if let Some(oracle) = oracle {
            return Card::Known(oracle);
        }
        let found = self.named.get(name).cloned();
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

/// As linhas sem carta conhecida.
struct Loose {
    /// Os nomes normalizados delas e os pedidos, com as faces de cada um.
    names: BTreeMap<String, Vec<String>>,
    prints: Prints,
}

impl Loose {
    fn read(conn: &Connection, asked: &[CardRef]) -> Outcome<Self> {
        let mut found = Self {
            names: BTreeMap::new(),
            prints: Prints::new(),
        };
        let mut select = conn
            .prepare_cached(&format!(
                "SELECT name, name_norm, printing_id FROM ({LINES}) WHERE oracle_id IS NULL
                 UNION ALL
                 SELECT name, name_norm, NULL FROM shared_cards
                 WHERE oracle_id IS NULL AND deleted_at IS NULL"
            ))
            .map_err(failed)?;
        let mut rows = select.query([]).map_err(failed)?;
        while let Some(row) = rows.next().map_err(failed)? {
            let mut read = || -> rusqlite::Result<()> {
                found.add(row.get_ref(0)?.as_str()?);
                if let Some(print) = row.get_ref(2)?.as_str_or_null()? {
                    let names = found.prints.entry(print.to_owned()).or_default();
                    names.insert(row.get(1)?);
                }
                Ok(())
            };
            read().map_err(failed)?;
        }
        for card in asked.iter().filter(|card| card.oracle_id.is_none()) {
            found.add(&card.name);
        }
        Ok(found)
    }

    fn add(&mut self, name: &str) {
        let faces = || CardKey::new(name, None, None, None).faces().to_vec();
        let has_faces = name.contains(" // ");
        let known = self.names.entry(normalize_name(name));
        known.or_insert_with(|| if has_faces { faces() } else { Vec::new() });
    }
}

/// O que as linhas de carta conhecida dizem das outras.
#[derive(Default)]
struct Shown {
    /// As cartas que alguma linha exibe com um dos nomes, inteiro.
    whole: Found,
    /// E como face.
    faces: Found,
    /// As cartas de cada impressão que alguma linha sem carta conhecida também usa.
    prints: Found,
}

impl Shown {
    fn read(
        conn: &Connection,
        names: &BTreeMap<String, Vec<String>>,
        prints: &Prints,
    ) -> Outcome<Self> {
        let mut found = Self::default();
        let mut select = conn
            .prepare_cached(&format!(
                "SELECT name, name_norm, oracle_id, printing_id FROM ({LINES})
                 WHERE oracle_id IS NOT NULL"
            ))
            .map_err(failed)?;
        let mut rows = select.query([]).map_err(failed)?;
        while let Some(row) = rows.next().map_err(failed)? {
            let mut read = || -> rusqlite::Result<()> {
                let add = |to: &mut Found, key: &str| -> rusqlite::Result<()> {
                    let cards = to.entry(key.to_owned()).or_default();
                    cards.insert(Card::Known(row.get(2)?));
                    Ok(())
                };
                let (name, whole) = (row.get_ref(0)?.as_str()?, row.get_ref(1)?.as_str()?);
                if names.contains_key(whole) {
                    add(&mut found.whole, whole)?;
                }
                if name.contains(" // ") {
                    let key = CardKey::new(name, None, None, None);
                    for face in key.faces().iter().filter(|face| names.contains_key(*face)) {
                        add(&mut found.faces, face)?;
                    }
                }
                let print = row.get_ref(3)?.as_str_or_null()?;
                if let Some(print) = print.filter(|print| prints.contains_key(*print)) {
                    add(&mut found.prints, print)?;
                }
                Ok(())
            };
            read().map_err(failed)?;
        }
        Ok(found)
    }
}

/// As cartas das impressões guardadas com cada nome.
struct Stored {
    whole: Found,
    faces: Found,
}

/// Numa consulta só: uma por nome levava segundos com 12 mil nomes sem ficha.
fn stored(conn: &Connection, names: &BTreeMap<String, Vec<String>>) -> Outcome<Stored> {
    let (mut whole, mut faces) = (Found::new(), Found::new());
    // `CROSS JOIN` põe os nomes por fora, para cada um ir direto ao índice.
    let mut select = conn
        .prepare_cached(
            "SELECT n.name, n.is_face, p.oracle_id
             FROM json_each(?1) j CROSS JOIN printing_names n ON n.name = j.value
             JOIN printings p ON p.id = n.printing_id",
        )
        .map_err(failed)?;
    let mut rows = select.query([list(names)?]).map_err(failed)?;
    while let Some(row) = rows.next().map_err(failed)? {
        let mut read = || -> rusqlite::Result<()> {
            let to = if row.get(1)? { &mut faces } else { &mut whole };
            let cards = to.entry(row.get(0)?).or_default();
            cards.insert(Card::Known(row.get(2)?));
            Ok(())
        };
        read().map_err(failed)?;
    }
    Ok(Stored { whole, faces })
}

/// Os que são o nome em inglês de uma impressão que alguma linha usa.
fn english(conn: &Connection, names: &BTreeMap<String, Vec<String>>) -> Outcome<BTreeSet<String>> {
    let mut found = BTreeSet::new();
    let mut select = conn
        .prepare_cached(
            "SELECT n.name, p.name
             FROM json_each(?1) j CROSS JOIN printing_names n ON n.name = j.value AND n.is_face = 0
             JOIN printings p ON p.id = n.printing_id
             WHERE EXISTS (SELECT 1 FROM collection c
                           WHERE c.printing_id = p.id AND c.deleted_at IS NULL)
               OR EXISTS (SELECT 1 FROM deck_cards c JOIN decks d ON d.id = c.deck_id
                          WHERE c.printing_id = p.id AND c.deleted_at IS NULL
                            AND d.deleted_at IS NULL)",
        )
        .map_err(failed)?;
    let mut rows = select.query([list(names)?]).map_err(failed)?;
    while let Some(row) = rows.next().map_err(failed)? {
        let (name, english): (String, String) = row
            .get(0)
            .and_then(|name| Ok((name, row.get(1)?)))
            .map_err(failed)?;
        if normalize_name(&english) == name {
            found.insert(name);
        }
    }
    Ok(found)
}

fn list(names: &BTreeMap<String, Vec<String>>) -> Outcome<String> {
    let names: Vec<&String> = names.keys().collect();
    serde_json::to_string(&names).map_err(|error| StoreError::Failed(error.to_string()))
}
