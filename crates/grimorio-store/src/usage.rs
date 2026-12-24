//! Cruzamento da coleção com os decks. O contrato de cada caso de uso está em
//! `grimorio_core::collection::CollectionStore`.

use std::collections::{BTreeMap, BTreeSet};

use grimorio_core::card_meta::{is_basic_by_type_line, is_basic_land_name};
use grimorio_core::collation::CollationKey;
use grimorio_core::collection::{
    CardInDecks, CardRef, CardUse, CollectionCardId, DeckCardCopies, InDeck, InLocation, LocationId,
};
use grimorio_core::deck_import::CardZone;
use grimorio_core::decks::{DeckCardId, DeckId};
use grimorio_core::storage::StoreError;
use grimorio_core::text::normalize_name;
use rusqlite::{Connection, Row, params};

use crate::known::read;
use crate::lines::{UUID, filled, remove};
use crate::owners::{Card, Owners};
use crate::rows::{PRINTING, code};
use crate::{Outcome, Store, failed};

impl Store {
    pub fn find_cards(&self, cards: &[CardRef]) -> Outcome<Vec<CardUse>> {
        find_cards(&self.conn, cards)
    }

    pub fn deck_copies(&self, deck: &DeckId) -> Outcome<Vec<DeckCardCopies>> {
        let owners = Owners::find(&self.conn, &[])?;
        self.conn
            .prepare_cached("SELECT 1 FROM decks WHERE id = ?1 AND deleted_at IS NULL")
            .and_then(|mut select| select.query_row([&deck.0], |_| Ok(())))
            .map_err(failed)?;
        let lines: Vec<(DeckCardId, Card)> = self
            .conn
            .prepare_cached(
                "SELECT id, oracle_id, name_norm FROM deck_cards
                 WHERE deck_id = ?1 AND deleted_at IS NULL ORDER BY added_at, rowid",
            )
            .and_then(|mut select| {
                let rows = select.query_map([&deck.0], |row| {
                    let card = owners.card(row.get(1)?, &row.get::<_, String>(2)?);
                    Ok((DeckCardId(row.get(0)?), card))
                })?;
                rows.collect()
            })
            .map_err(failed)?;
        let mut uses = Uses::new(lines.iter().map(|(_, card)| card.clone()).collect());
        uses.read_locations(&self.conn, &owners)?;
        let copies = lines.into_iter().map(|(id, card)| DeckCardCopies {
            card: id,
            copies: uses.found.get(&card).map_or(0, CardUse::in_collection),
        });
        Ok(copies.collect())
    }

    pub fn card_usage(&self) -> Outcome<Vec<CardUse>> {
        let owners = Owners::find(&self.conn, &[])?;
        let mut uses = Uses::default();
        uses.read_decks(&self.conn, &owners)?;
        let basics = std::mem::take(&mut uses.basics);
        uses.found.retain(|card, _| !basics.contains(card));
        uses.wanted = Some(uses.found.keys().cloned().collect());
        uses.read_locations(&self.conn, &owners)?;
        uses.read_shared(&self.conn, &owners)?;
        let mut all: Vec<_> = uses.found.into_values().collect();
        all.sort_by_cached_key(|found| CollationKey::new(&found.card.name));
        Ok(all)
    }

    pub fn in_decks(&self) -> Outcome<Vec<CardInDecks>> {
        let owners = Owners::find(&self.conn, &[])?;
        let mut uses = Uses::default();
        uses.read_decks(&self.conn, &owners)?;
        uses.wanted = Some(uses.found.keys().cloned().collect());
        uses.read_shared(&self.conn, &owners)?;
        // Todas de uma vez, na ordem do id.
        let sql = format!(
            "{PRINTING} WHERE p.id IN (
               SELECT c.printing_id FROM deck_cards c JOIN decks d ON d.id = c.deck_id
               WHERE c.deleted_at IS NULL AND d.deleted_at IS NULL) ORDER BY p.id"
        );
        let printings = read(&self.conn, &sql, &[])?;
        let (keys, mut cards): (Vec<Card>, Vec<CardInDecks>) = uses
            .found
            .into_iter()
            .map(|(key, found)| {
                let id = found.printing_id.as_ref();
                let at = id.and_then(|id| printings.binary_search_by_key(&id, |p| &p.id).ok());
                let card = CardInDecks {
                    card: found.card,
                    printing_id: found.printing_id.clone(),
                    printing: at.map(|at| printings[at].clone()),
                    decks: found.decks,
                    shared: found.shared,
                    lines: Vec::new(),
                    doubtful: Vec::new(),
                };
                (key, card)
            })
            .unzip();
        let prints = deck_prints(&self.conn, &owners, &keys)?;
        // As que um deck só tem pelo nome, com cada carta a que ele serve.
        let mut open: Vec<(&Card, usize)> = Vec::new();
        for (at, key) in keys.iter().enumerate() {
            open.extend(owners.doubts(key).map(|card| (card, at)));
        }
        let sql =
            "SELECT oracle_id, name_norm, id, printing_id FROM collection WHERE deleted_at IS NULL
                   ORDER BY added_at, rowid";
        each(&self.conn, sql, |row| {
            let card = owners.card(row.get(0)?, row.get_ref(1)?.as_str()?);
            let id = CollectionCardId(row.get(2)?);
            // A mesma impressão é a mesma carta, ainda que falte a ficha e o nome seja outro.
            let printing: Option<String> = row.get(3)?;
            let same = printing.and_then(|id| prints.get(&id));
            let mut own: BTreeSet<usize> = same.into_iter().flatten().copied().collect();
            own.extend(keys.binary_search(&card));
            // Se a impressão já diz que carta é, o nome não deixa dúvida.
            let mut known = own.iter().map(|&at| &keys[at]);
            let known = known.find(|key| matches!(key, Card::Known(_)));
            let card = known.unwrap_or(&card);
            // Uma vez cada carta que a linha pode ser, fora a que ela é.
            let mut doubts = BTreeSet::new();
            for card in std::iter::once(card).chain(owners.doubts(card)) {
                doubts.extend(keys.binary_search(card));
                let same = open.iter().filter(|(other, _)| *other == card);
                doubts.extend(same.map(|(_, at)| *at));
            }
            for at in doubts {
                if !own.contains(&at) {
                    cards[at].doubtful.push(id.clone());
                }
            }
            for own in own {
                cards[own].lines.push(id.clone());
            }
            Ok(())
        })?;
        cards.sort_by_cached_key(|found| CollationKey::new(&found.card.name));
        Ok(cards)
    }

    pub fn set_shared(&mut self, card: &CardRef, copies: Option<u32>) -> Outcome<CardUse> {
        let name =
            filled(&card.name).ok_or_else(|| StoreError::Invalid("carta sem nome".into()))?;
        self.write(|tx| {
            let owners = Owners::find(tx, std::slice::from_ref(card))?;
            let wanted = owners.of(card);
            // A mesma carta pode ter sido marcada antes de se saber qual era.
            let same = shared(tx, &owners)?
                .into_iter()
                .filter(|(card, ..)| *card == wanted);
            let mut same = same.map(|(_, id, _)| id);
            let kept = copies.and_then(|_| same.next());
            for id in same {
                remove(tx, "shared_cards", &id)?;
            }
            if let Some(copies) = copies {
                let oracle = match &wanted {
                    Card::Known(oracle) => Some(oracle),
                    Card::Named(_) => None,
                };
                let insert = format!(
                    "INSERT INTO shared_cards (id, oracle_id, name, name_norm, quantity)
                     VALUES (COALESCE(?1, {UUID}), ?2, ?3, ?4, ?5)"
                );
                let sql = if kept.is_some() {
                    "UPDATE shared_cards SET oracle_id = ?2, name = ?3, name_norm = ?4,
                       quantity = ?5 WHERE id = ?1"
                } else {
                    &insert
                };
                tx.execute(
                    sql,
                    params![kept, oracle, name, normalize_name(name), copies],
                )
                .map_err(failed)?;
            }
            let found = find_cards(tx, std::slice::from_ref(card))?.pop();
            found.ok_or(StoreError::NotFound)
        })
    }
}

fn find_cards(conn: &Connection, cards: &[CardRef]) -> Outcome<Vec<CardUse>> {
    let owners = Owners::find(conn, cards)?;
    let mut uses = Uses::new(cards.iter().map(|card| owners.of(card)).collect());
    uses.read_decks(conn, &owners)?;
    uses.read_locations(conn, &owners)?;
    uses.read_shared(conn, &owners)?;
    let found = cards.iter().map(|card| {
        let found = uses.found.get(&owners.of(card)).cloned();
        CardUse {
            card: card.clone(),
            ..found.unwrap_or_else(|| empty(card.clone()))
        }
    });
    Ok(found.collect())
}

fn empty(card: CardRef) -> CardUse {
    CardUse {
        card,
        printing_id: None,
        decks: Vec::new(),
        locations: Vec::new(),
        shared: None,
    }
}

/// Por impressão usada em algum deck, as posições em `keys` das cartas que a usam.
fn deck_prints(
    conn: &Connection,
    owners: &Owners,
    keys: &[Card],
) -> Outcome<BTreeMap<String, BTreeSet<usize>>> {
    let sql = "SELECT c.oracle_id, c.name_norm, c.printing_id
               FROM deck_cards c JOIN decks d ON d.id = c.deck_id
               WHERE c.deleted_at IS NULL AND d.deleted_at IS NULL
                 AND c.printing_id IS NOT NULL";
    let mut prints = BTreeMap::<String, BTreeSet<usize>>::new();
    each(conn, sql, |row| {
        let card = owners.card(row.get(0)?, row.get_ref(1)?.as_str()?);
        let print = prints.entry(row.get(2)?).or_default();
        print.extend(keys.binary_search(&card));
        Ok(())
    })?;
    Ok(prints)
}

/// Onde estão as cartas.
#[derive(Default)]
struct Uses {
    /// Só estas interessam. Sem a lista, todas.
    wanted: Option<BTreeSet<Card>>,
    found: BTreeMap<Card, CardUse>,
    basics: BTreeSet<Card>,
}

impl Uses {
    fn new(wanted: BTreeSet<Card>) -> Self {
        Self {
            wanted: Some(wanted),
            ..Self::default()
        }
    }

    /// A carta da linha, se interessa. As colunas de `row` começam por carta, nome
    /// normalizado, nome e impressão.
    fn entry(&mut self, row: &Row<'_>, owners: &Owners) -> rusqlite::Result<Option<&mut CardUse>> {
        let card = owners.card(row.get(0)?, row.get_ref(1)?.as_str()?);
        if self
            .wanted
            .as_ref()
            .is_some_and(|wanted| !wanted.contains(&card))
        {
            return Ok(None);
        }
        let name = row.get(2)?;
        let found = self.found.entry(card).or_insert_with_key(|card| {
            empty(CardRef {
                name,
                oracle_id: match card {
                    Card::Known(oracle) => Some(oracle.clone()),
                    Card::Named(_) => None,
                },
            })
        });
        if found.printing_id.is_none() {
            found.printing_id = row.get(3)?;
        }
        Ok(Some(found))
    }

    fn read_decks(&mut self, conn: &Connection, owners: &Owners) -> Outcome<()> {
        let sql = "SELECT c.oracle_id, c.name_norm, c.name, c.printing_id, c.deck_id, d.name,
                          d.is_virtual, c.zone, c.proxy, c.quantity, p.type_line, p.name
                   FROM deck_cards c JOIN decks d ON d.id = c.deck_id
                   LEFT JOIN printings p ON p.id = c.printing_id
                   WHERE c.deleted_at IS NULL AND d.deleted_at IS NULL
                   ORDER BY d.sort_order, d.created_at DESC, d.id, c.added_at, c.rowid";
        each(conn, sql, |row| {
            let type_line: Option<String> = row.get(10)?;
            let is_basic = if type_line.is_some() {
                is_basic_by_type_line(type_line.as_deref())
            } else {
                is_basic_land_name(Some(&row.get::<_, String>(2)?))
            };
            if is_basic {
                self.basics
                    .insert(owners.card(row.get(0)?, row.get_ref(1)?.as_str()?));
            }
            let Some(found) = self.entry(row, owners)? else {
                return Ok(());
            };
            let new = InDeck {
                deck: DeckId(row.get(4)?),
                deck_name: row.get(5)?,
                is_virtual: row.get(6)?,
                zone: code(row, 7, CardZone::from_code)?,
                proxy: row.get(8)?,
                quantity: u64::from(row.get::<_, u32>(9)?),
            };
            let same = found
                .decks
                .iter_mut()
                .find(|old| old.deck == new.deck && old.zone == new.zone && old.proxy == new.proxy);
            match same {
                Some(old) => old.quantity += new.quantity,
                None => found.decks.push(new),
            }
            Ok(())
        })
    }

    fn read_locations(&mut self, conn: &Connection, owners: &Owners) -> Outcome<()> {
        let sql = "SELECT c.oracle_id, c.name_norm, c.name, c.printing_id, c.location_id, c.proxy,
                          c.quantity
                   FROM collection c LEFT JOIN locations l ON l.id = c.location_id
                   WHERE c.deleted_at IS NULL
                   ORDER BY l.sort_order, l.created_at DESC, l.id, c.added_at, c.rowid";
        each(conn, sql, |row| {
            let Some(found) = self.entry(row, owners)? else {
                return Ok(());
            };
            let new = InLocation {
                location: row.get::<_, Option<String>>(4)?.map(LocationId),
                proxy: row.get(5)?,
                quantity: u64::from(row.get::<_, u32>(6)?),
            };
            let mut old = found.locations.iter_mut();
            match old.find(|old| old.location == new.location && old.proxy == new.proxy) {
                Some(old) => old.quantity += new.quantity,
                None => found.locations.push(new),
            }
            Ok(())
        })
    }

    /// Só em carta que já está em algum lugar, ou que foi pedida.
    fn read_shared(&mut self, conn: &Connection, owners: &Owners) -> Outcome<()> {
        for (card, _, (name, copies)) in shared(conn, owners)? {
            let is_wanted = |wanted: &BTreeSet<Card>| wanted.contains(&card);
            if self.wanted.as_ref().is_none_or(is_wanted) {
                let oracle_id = match &card {
                    Card::Known(oracle) => Some(oracle.clone()),
                    Card::Named(_) => None,
                };
                let found = self.found.entry(card);
                let found = found.or_insert_with(|| empty(CardRef { name, oracle_id }));
                found.shared.get_or_insert(copies);
            }
        }
        Ok(())
    }
}

type Shared = (Card, String, (String, u32));

/// As cartas que já têm número de cópias reais.
pub(crate) fn shared_cards(conn: &Connection, owners: &Owners) -> Outcome<BTreeSet<Card>> {
    let all = shared(conn, owners)?.into_iter();
    Ok(all.map(|(card, ..)| card).collect())
}

/// Marca uma carta que ainda não tem número.
pub(crate) fn insert_shared(
    conn: &Connection,
    card: &Card,
    name: &str,
    copies: u32,
) -> Outcome<String> {
    let oracle = match card {
        Card::Known(oracle) => Some(oracle),
        Card::Named(_) => None,
    };
    conn.prepare_cached(&format!(
        "INSERT INTO shared_cards (id, oracle_id, name, name_norm, quantity)
         VALUES ({UUID}, ?1, ?2, ?3, ?4) RETURNING id"
    ))
    .and_then(|mut insert| {
        let values = params![oracle, name, normalize_name(name), copies];
        insert.query_row(values, |row| row.get(0))
    })
    .map_err(failed)
}

/// As cartas usadas em múltiplos decks: a carta, o id, o nome e as cópias. As de
/// carta conhecida vêm primeiro.
fn shared(conn: &Connection, owners: &Owners) -> Outcome<Vec<Shared>> {
    let mut all = Vec::new();
    let sql = "SELECT oracle_id, name_norm, id, name, quantity FROM shared_cards
               WHERE deleted_at IS NULL ORDER BY oracle_id IS NULL, id";
    each(conn, sql, |row| {
        let card = owners.card(row.get(0)?, row.get_ref(1)?.as_str()?);
        all.push((card, row.get(2)?, (row.get(3)?, row.get(4)?)));
        Ok(())
    })?;
    Ok(all)
}

fn each(
    conn: &Connection,
    sql: &str,
    mut work: impl FnMut(&Row<'_>) -> rusqlite::Result<()>,
) -> Outcome<()> {
    conn.prepare_cached(sql)
        .and_then(|mut select| {
            let mut rows = select.query([])?;
            while let Some(row) = rows.next()? {
                work(row)?;
            }
            Ok(())
        })
        .map_err(failed)
}
