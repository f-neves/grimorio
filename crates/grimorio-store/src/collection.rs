//! Casos de uso da coleção. O contrato de cada um está em
//! `grimorio_core::collection::CollectionStore`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Display;
use std::hash::{DefaultHasher, Hash, Hasher};

use grimorio_core::collection::{
    CollectionCard, CollectionCardId, CollectionEdit, CollectionWritten, ImportId, Imported,
    ImportedLine, Location, LocationId, NewCollectionCard, Place, Shelves, SomeCopies, Taken,
    Totals, Withdrawal, Withdrawn, WithdrawnLine,
};
use grimorio_core::csv::{CardCondition, CardFinish};
use grimorio_core::decks::Printing;
use grimorio_core::import::ImportOwned;
use grimorio_core::storage::StoreError;
use grimorio_core::text::normalize_name;
use rusqlite::{Connection, OptionalExtension, params};

use crate::lines::{
    NOW, UUID, add_quantity, check_printing, check_sum, filled, keep_history, merge_tags, point_to,
    remove, reorder, unique,
};
use crate::owners::{Card, Owners};
use crate::rows::{COLLECTION_CARD, collection_card, save_printing};
use crate::{Outcome, Store, account, backup, failed};

const TABLE: &str = "collection";

/// Por quanto tempo uma importação repetida é reconhecida: 30 dias, em
/// milissegundos.
const IMPORTS_KEPT: i64 = 30 * 24 * 60 * 60 * 1000;

impl Store {
    pub fn shelves(&self) -> Outcome<Shelves> {
        shelves(&self.conn)
    }

    pub fn create_location(&mut self, name: &str) -> Outcome<Location> {
        let name = location_name(name)?;
        self.write(|tx| {
            if let Some(id) = named_location(tx, name)? {
                return location(tx, &id);
            }
            let id = tx
                .query_row(
                    &format!(
                        "INSERT INTO locations (id, name, name_norm, sort_order, created_at)
                         SELECT {UUID}, ?1, ?2, COALESCE(MAX(sort_order), -1) + 1, {NOW}
                         FROM locations WHERE deleted_at IS NULL
                         RETURNING id"
                    ),
                    [name, &normalize_name(name)],
                    |row| row.get(0).map(LocationId),
                )
                .map_err(failed)?;
            location(tx, &id)
        })
    }

    pub fn rename_location(&mut self, id: &LocationId, name: &str) -> Outcome<Location> {
        let name = location_name(name)?;
        self.write(|tx| {
            check_location(tx, id)?;
            if named_location(tx, name)?.is_some_and(|found| found != *id) {
                return Err(StoreError::NameTaken);
            }
            tx.execute(
                "UPDATE locations SET name = ?2, name_norm = ?3 WHERE id = ?1",
                [&id.0, name, &normalize_name(name)],
            )
            .map_err(failed)?;
            location(tx, id)
        })
    }

    pub fn set_location_cover(
        &mut self,
        id: &LocationId,
        printing: Option<&str>,
    ) -> Outcome<Location> {
        self.write(|tx| {
            check_location(tx, id)?;
            tx.execute(
                "UPDATE locations SET cover_id = ?2 WHERE id = ?1",
                params![id.0, printing],
            )
            .map_err(failed)?;
            location(tx, id)
        })
    }

    pub fn reorder_locations(&mut self, locations: &[LocationId]) -> Outcome<()> {
        let ids: Vec<&str> = locations.iter().map(|location| &*location.0).collect();
        self.write(|tx| reorder(tx, "locations", &ids))
    }

    pub fn delete_location(&mut self, id: &LocationId) -> Outcome<CollectionWritten> {
        self.write(|tx| {
            let cards = read_place(tx, &Place::Location(id.clone()))?;
            let mut touched = Touched::default();
            touched.rewrite(tx, cards, |line| line.location = None)?;
            remove(tx, "locations", &id.0)?;
            touched.finish(tx)
        })
    }

    pub fn collection_cards(&self, place: &Place) -> Outcome<Vec<CollectionCard>> {
        read_place(&self.conn, place)
    }

    pub fn pending_collection(&self) -> Outcome<Vec<CollectionCard>> {
        read_cards(&self.conn, "c.printing_id IS NULL", None)
    }

    pub fn add_to_collection(&mut self, card: &NewCollectionCard) -> Outcome<CollectionWritten> {
        self.write(|tx| {
            let mut touched = Touched::default();
            touched.add(tx, card)?;
            touched.finish(tx)
        })
    }

    pub fn import_collection(
        &mut self,
        import: &ImportId,
        cards: &[NewCollectionCard],
    ) -> Outcome<Imported> {
        let id =
            filled(&import.0).ok_or_else(|| StoreError::Invalid("importação sem id".into()))?;
        let list = digest(cards)?;
        self.write(|tx| {
            let mut touched = Touched::default();
            if let Some(lines) = imported(tx, id, list)? {
                return Ok(Imported {
                    lines,
                    is_repeated: true,
                    written: touched.finish(tx)?,
                });
            }
            let mut lines = Vec::with_capacity(cards.len());
            for card in cards {
                lines.push(match touched.add(tx, card) {
                    Ok(id) => ImportedLine::Added(id),
                    Err(StoreError::Invalid(reason)) => ImportedLine::Refused(reason),
                    Err(error) => return Err(error),
                });
            }
            let text = serde_json::to_string(&lines).map_err(unreadable)?;
            tx.execute(
                &format!(
                    "INSERT INTO imports (id, list, lines, done_at) VALUES (?1, ?2, ?3, {NOW})"
                ),
                params![id, list, text],
            )
            .map_err(failed)?;
            tx.execute(
                &format!(
                    "DELETE FROM imports WHERE done_at < {NOW} - ?1
                       AND substr(id, 1, length(?2)) <> ?2
                       AND substr(id, 1, length(?3)) <> ?3"
                ),
                params![IMPORTS_KEPT, backup::PREFIX, account::PREFIX],
            )
            .map_err(failed)?;
            Ok(Imported {
                lines,
                is_repeated: false,
                written: touched.finish(tx)?,
            })
        })
    }

    pub fn set_collection_quantity(
        &mut self,
        card: &CollectionCardId,
        quantity: u32,
    ) -> Outcome<CollectionWritten> {
        self.write(|tx| {
            read_card(tx, card)?;
            let mut touched = Touched::default();
            touched.set_quantity(tx, card, quantity)?;
            touched.finish(tx)
        })
    }

    pub fn remove_from_collection(
        &mut self,
        cards: &[CollectionCardId],
    ) -> Outcome<CollectionWritten> {
        self.write(|tx| {
            let mut touched = Touched::default();
            for id in unique(cards) {
                read_card(tx, id)?;
                touched.set_quantity(tx, id, 0)?;
            }
            touched.finish(tx)
        })
    }

    pub fn clear_collection(&mut self, place: &Place) -> Outcome<CollectionWritten> {
        self.write(|tx| {
            let (filter, location) = filter(tx, place)?;
            let removed = tx
                .prepare_cached(&format!(
                    "UPDATE collection AS c SET deleted_at = {NOW}
                     WHERE c.deleted_at IS NULL AND {filter} RETURNING id"
                ))
                .and_then(|mut update| {
                    let id = |row: &rusqlite::Row<'_>| row.get(0).map(CollectionCardId);
                    match location {
                        Some(location) => update.query_map([location], id)?.collect(),
                        None => update.query_map([], id)?.collect(),
                    }
                })
                .map_err(failed)?;
            Touched {
                removed,
                ..Touched::default()
            }
            .finish(tx)
        })
    }

    pub fn move_collection(
        &mut self,
        cards: &[CollectionCardId],
        to: Option<&LocationId>,
    ) -> Outcome<CollectionWritten> {
        self.write(|tx| {
            to.map_or(Ok(()), |to| check_location(tx, to))?;
            let mut touched = Touched::default();
            let cards = read_each(tx, cards)?;
            touched.rewrite(tx, cards, |line| line.location = to.cloned())?;
            touched.finish(tx)
        })
    }

    pub fn move_collection_copies(
        &mut self,
        copies: &[SomeCopies],
        to: Option<&LocationId>,
    ) -> Outcome<CollectionWritten> {
        let ids: BTreeSet<_> = copies.iter().map(|some| &some.card).collect();
        if ids.len() < copies.len() {
            return Err(StoreError::Invalid("a mesma linha duas vezes".into()));
        }
        self.write(|tx| {
            to.map_or(Ok(()), |to| check_location(tx, to))?;
            let mut touched = Touched::default();
            let mut whole = Vec::new();
            for some in copies {
                let card = read_card(tx, &some.card)?;
                if some.quantity == 0 || some.quantity > card.quantity {
                    let reason = "a linha não tem essa quantidade de cópias";
                    return Err(StoreError::Invalid(reason.into()));
                }
                if some.quantity == card.quantity {
                    whole.push(card);
                } else if card.location.as_ref() != to {
                    touched.set_quantity(tx, &card.id, card.quantity - some.quantity)?;
                    let line = Line {
                        location: to.cloned(),
                        quantity: some.quantity,
                        ..Line::of(&card)
                    };
                    touched.split(tx, &card.id, &line)?;
                }
            }
            touched.rewrite(tx, whole, |line| line.location = to.cloned())?;
            touched.finish(tx)
        })
    }

    pub fn set_collection_proxy(
        &mut self,
        cards: &[CollectionCardId],
        proxy: bool,
    ) -> Outcome<CollectionWritten> {
        self.write(|tx| {
            let mut touched = Touched::default();
            let cards = read_each(tx, cards)?;
            touched.rewrite(tx, cards, |line| line.proxy = proxy)?;
            touched.finish(tx)
        })
    }

    pub fn edit_collection(&mut self, edits: &[CollectionEdit]) -> Outcome<CollectionWritten> {
        let of_card: BTreeMap<_, _> = edits.iter().map(|edit| (&edit.card, edit)).collect();
        if of_card.len() < edits.len() {
            return Err(StoreError::Invalid(
                "duas mudanças para a mesma linha".into(),
            ));
        }
        self.write(|tx| {
            let mut touched = Touched::default();
            let mut changes = Vec::with_capacity(edits.len());
            // Todas antes de ler as linhas: a impressão de uma mudança pode trocar a carta
            // da linha de outra.
            for printing in edits.iter().filter_map(|edit| edit.printing.as_ref()) {
                touched.save_printing(tx, printing)?;
            }
            for edit in edits {
                let card = read_card(tx, &edit.card)?;
                let mut line = Line::of(&card);
                if let Some(name) = &edit.name {
                    line.name = card_name(name)?;
                }
                if let Some(printing) = &edit.printing {
                    line.printing_id = Some(printing.id.clone());
                    line.oracle_id = Some(printing.oracle_id.clone());
                }
                line.finish = edit.finish.unwrap_or(line.finish);
                line.condition = edit.condition.unwrap_or(line.condition);
                changes.push((card, line));
            }
            touched.write_lines(tx, changes)?;
            touched.finish(tx)
        })
    }

    pub fn set_for_trade(
        &mut self,
        cards: &[CollectionCardId],
        for_trade: bool,
    ) -> Outcome<CollectionWritten> {
        self.write(|tx| {
            let mut touched = Touched::default();
            let cards = read_each(tx, cards)?;
            touched.rewrite(tx, cards, |line| line.for_trade = for_trade)?;
            touched.finish(tx)
        })
    }

    pub fn withdraw(
        &mut self,
        asked: &[Withdrawal],
        from: &Place,
        proxies: bool,
    ) -> Outcome<Withdrawn> {
        self.write(|tx| {
            let cards: Vec<_> = asked.iter().map(|asked| asked.card.clone()).collect();
            let owners = Owners::find(tx, &cards)?;
            let wanted: BTreeSet<Card> = cards.iter().map(|card| owners.of(card)).collect();
            let mut held = BTreeMap::<Card, Vec<CollectionCard>>::new();
            for card in read_place(tx, from)? {
                let key = owners.card(card.oracle_id.clone(), &normalize_name(&card.name));
                if (proxies || !card.proxy) && wanted.contains(&key) {
                    held.entry(key).or_default().push(card);
                }
            }
            for cards in held.values_mut() {
                // Reais antes de proxies, comuns antes de foil. Depois, a mais antiga.
                cards.sort_by_key(|card| (card.proxy, finish_order(card.finish)));
            }
            let (mut touched, mut lines) = (Touched::default(), Vec::with_capacity(asked.len()));
            for (asked, card) in asked.iter().zip(&cards) {
                let mut line = WithdrawnLine {
                    taken: Vec::new(),
                    missing: asked.quantity,
                };
                for held in held.get_mut(&owners.of(card)).into_iter().flatten() {
                    let quantity = held.quantity.min(line.missing);
                    let is_other =
                        asked.printing_id.is_some() && asked.printing_id != held.printing_id;
                    if quantity == 0 || is_other {
                        continue;
                    }
                    line.taken.push(Taken {
                        card: held.clone(),
                        quantity,
                    });
                    line.missing -= quantity;
                    held.quantity -= quantity;
                    touched.set_quantity(tx, &held.id, held.quantity)?;
                }
                lines.push(line);
            }
            Ok(Withdrawn {
                lines,
                written: touched.finish(tx)?,
            })
        })
    }
}

fn finish_order(finish: CardFinish) -> u8 {
    match finish {
        CardFinish::Nonfoil => 0,
        CardFinish::Foil => 1,
        CardFinish::Etched => 2,
    }
}

/// O que identifica uma linha da coleção (ADR 0007), com o que se grava nela.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Line {
    name: String,
    location: Option<LocationId>,
    printing_id: Option<String>,
    oracle_id: Option<String>,
    finish: CardFinish,
    condition: CardCondition,
    proxy: bool,
    for_trade: bool,
    quantity: u32,
}

impl Line {
    fn new(card: &NewCollectionCard) -> Outcome<Self> {
        if card.quantity == 0 {
            return Err(StoreError::Invalid("carta com quantidade zero".into()));
        }
        let printing = card.printing.as_ref();
        printing.map_or(Ok(()), check_printing)?;
        Ok(Self {
            name: card_name(&card.name)?,
            location: card.location.clone(),
            printing_id: printing.map(|p| p.id.clone()),
            oracle_id: printing.map(|p| p.oracle_id.clone()),
            finish: card.finish,
            condition: card.condition,
            proxy: card.proxy,
            quantity: card.quantity,
            for_trade: card.for_trade,
        })
    }

    fn of(card: &CollectionCard) -> Self {
        Self {
            name: card.name.clone(),
            location: card.location.clone(),
            printing_id: card.printing_id.clone(),
            oracle_id: card.oracle_id.clone(),
            finish: card.finish,
            condition: card.condition,
            proxy: card.proxy,
            quantity: card.quantity,
            for_trade: card.for_trade,
        }
    }

    /// Chave da impressão, igual à do índice `collection_identity`.
    fn printing_key(&self) -> String {
        match &self.printing_id {
            Some(id) => id.clone(),
            None => format!("nome:{}", normalize_name(&self.name)),
        }
    }

    fn location(&self) -> Option<&str> {
        self.location.as_ref().map(|location| &*location.0)
    }
}

fn card_name(name: &str) -> Outcome<String> {
    let name = filled(name).ok_or_else(|| StoreError::Invalid("carta sem nome".into()))?;
    Ok(name.to_owned())
}

/// Linhas mexidas por uma gravação.
#[derive(Debug, Default)]
struct Touched {
    changed: Vec<CollectionCardId>,
    /// As de `changed`, para não repetir.
    seen: BTreeSet<CollectionCardId>,
    removed: Vec<CollectionCardId>,
    /// Impressões com dados novos.
    printings: BTreeSet<String>,
    /// Locais que já se conferiu que existem.
    locations: BTreeSet<LocationId>,
}

impl Touched {
    fn changed(&mut self, id: CollectionCardId) {
        if self.seen.insert(id.clone()) {
            self.changed.push(id);
        }
    }

    fn save_printing(&mut self, conn: &Connection, printing: &Printing) -> Outcome<()> {
        check_printing(printing)?;
        if save_printing(conn, printing).map_err(failed)? {
            self.printings.insert(printing.id.clone());
        }
        Ok(())
    }

    /// Só grava depois de conferir a carta: a recusada não deixa rastro.
    fn add(&mut self, conn: &Connection, card: &NewCollectionCard) -> Outcome<CollectionCardId> {
        let line = Line::new(card)?;
        if let Some(location) = &card.location
            && self.locations.insert(location.clone())
        {
            check_location(conn, location)?;
        }
        if let Some(printing) = &card.printing {
            self.save_printing(conn, printing)?;
        }
        let id = put(conn, &line)?;
        self.changed(id.clone());
        Ok(id)
    }

    /// Zero tira a linha, que guarda a quantidade que tinha.
    fn set_quantity(
        &mut self,
        conn: &Connection,
        id: &CollectionCardId,
        quantity: u32,
    ) -> Outcome<()> {
        if quantity == 0 {
            remove(conn, TABLE, &id.0)?;
            self.removed.push(id.clone());
            return Ok(());
        }
        conn.prepare_cached("UPDATE collection SET quantity = ?2 WHERE id = ?1")
            .and_then(|mut update| update.execute(params![id.0, quantity]))
            .map_err(failed)?;
        self.changed(id.clone());
        Ok(())
    }

    /// Faz a mesma mudança em várias linhas.
    fn rewrite(
        &mut self,
        conn: &Connection,
        cards: Vec<CollectionCard>,
        change: impl Fn(&mut Line),
    ) -> Outcome<()> {
        let edits = cards.into_iter().map(|card| {
            let mut line = Line::of(&card);
            change(&mut line);
            (card, line)
        });
        self.write_lines(conn, edits.collect())
    }

    /// Grava as linhas como ficaram e junta as que coincidirem. Todas saem do lugar
    /// antes de a primeira entrar: trocar as edições de duas linhas entre si não as
    /// mistura.
    fn write_lines(
        &mut self,
        conn: &Connection,
        edits: Vec<(CollectionCard, Line)>,
    ) -> Outcome<()> {
        let edits: Vec<_> = edits
            .into_iter()
            .filter(|(card, line)| Line::of(card) != *line)
            .collect();
        for (card, _) in &edits {
            remove(conn, TABLE, &card.id.0)?;
        }
        for (card, line) in edits {
            if let Some(twin) = find_line(conn, &line)? {
                add_quantity(conn, TABLE, &twin.0, line.quantity)?;
                merge_tags(conn, TABLE, &card.id.0, &twin.0)?;
                point_to(conn, TABLE, &card.id.0, &twin.0)?;
                self.changed(twin);
                self.removed.push(card.id);
            } else {
                place(conn, &card.id, &line)?;
                self.changed(card.id);
            }
        }
        Ok(())
    }

    /// Põe em `line` cópias que saíram de `from`, que continua com o resto. Só a linha
    /// nova leva as etiquetas: a que já existe fica com as dela, para que mover de
    /// volta não mude nenhuma das duas.
    fn split(&mut self, conn: &Connection, from: &CollectionCardId, line: &Line) -> Outcome<()> {
        let id = if let Some(twin) = find_line(conn, line)? {
            add_quantity(conn, TABLE, &twin.0, line.quantity)?;
            twin
        } else {
            let id = put(conn, line)?;
            conn.prepare_cached(
                "UPDATE collection SET tags = (SELECT tags FROM collection WHERE id = ?2)
                 WHERE id = ?1",
            )
            .and_then(|mut update| update.execute([&id.0, &from.0]))
            .map_err(failed)?;
            id
        };
        self.changed(id);
        Ok(())
    }

    /// Relê o que mudou e conta de novo.
    fn finish(mut self, conn: &Connection) -> Outcome<CollectionWritten> {
        for printing in std::mem::take(&mut self.printings) {
            for card in read_cards(conn, "c.printing_id = ?1", Some(&printing))? {
                self.changed(card.id);
            }
        }
        let gone: BTreeSet<_> = self.removed.iter().collect();
        let alive = self.changed.iter().filter(|id| !gone.contains(id));
        let changed = alive.map(|id| read_card(conn, id));
        Ok(CollectionWritten {
            changed: changed.collect::<Outcome<_>>()?,
            shelves: shelves(conn)?,
            removed: self.removed,
        })
    }
}

/// Põe a linha como `line`, viva.
fn place(conn: &Connection, id: &CollectionCardId, line: &Line) -> Outcome<()> {
    conn.prepare_cached(
        "UPDATE collection SET location_id = ?2, printing_id = ?3, oracle_id = ?4, name = ?5,
           name_norm = ?6, finish = ?7, condition = ?8, proxy = ?9, quantity = ?10,
           for_trade = ?11, deleted_at = NULL
         WHERE id = ?1",
    )
    .and_then(|mut update| {
        update.execute(params![
            id.0,
            line.location(),
            line.printing_id,
            line.oracle_id,
            line.name,
            normalize_name(&line.name),
            line.finish.code(),
            line.condition.code(),
            line.proxy,
            line.quantity,
            line.for_trade,
        ])
    })
    .map_err(failed)?;
    Ok(())
}

/// Soma na linha idêntica ou cria uma.
fn put(conn: &Connection, line: &Line) -> Outcome<CollectionCardId> {
    if let Some(id) = find_line(conn, line)? {
        add_quantity(conn, TABLE, &id.0, line.quantity)?;
        return Ok(id);
    }
    conn.prepare_cached(&format!(
        "INSERT INTO collection (id, location_id, printing_id, oracle_id, name, name_norm,
           finish, condition, proxy, quantity, for_trade, added_at)
         VALUES ({UUID}, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, {NOW})
         RETURNING id"
    ))
    .and_then(|mut insert| {
        insert.query_row(
            params![
                line.location(),
                line.printing_id,
                line.oracle_id,
                line.name,
                normalize_name(&line.name),
                line.finish.code(),
                line.condition.code(),
                line.proxy,
                line.quantity,
                line.for_trade,
            ],
            |row| row.get(0).map(CollectionCardId),
        )
    })
    .map_err(failed)
}

/// Se a coleção já tem a linha em que esta entraria.
pub(crate) fn has_line(
    conn: &Connection,
    owned: &ImportOwned,
    place: Option<&LocationId>,
) -> Outcome<bool> {
    Ok(find_line(conn, &as_line(owned, place))?.is_some())
}

/// Uma linha do aplicativo antigo. A impressão entra só com o id: a ficha dela
/// chega depois.
pub(crate) fn import_line(
    conn: &Connection,
    owned: &ImportOwned,
    place: Option<&LocationId>,
) -> Outcome<CollectionCardId> {
    let line = as_line(owned, place);
    let twin = find_line(conn, &line)?;
    if let Some(twin) = &twin {
        check_sum(conn, TABLE, &twin.0, &owned.line)?;
    }
    let id = put(conn, &line)?;
    keep_history(conn, TABLE, &id.0, twin.is_none(), &owned.line)?;
    Ok(id)
}

fn as_line(owned: &ImportOwned, place: Option<&LocationId>) -> Line {
    Line {
        name: owned.line.name.clone(),
        location: place.cloned(),
        printing_id: owned.line.printing.clone(),
        oracle_id: owned.line.oracle.clone(),
        finish: owned.finish,
        condition: owned.condition,
        proxy: owned.line.proxy,
        for_trade: owned.for_trade,
        quantity: owned.line.quantity,
    }
}

fn find_line(conn: &Connection, line: &Line) -> Outcome<Option<CollectionCardId>> {
    conn.prepare_cached(
        "SELECT id FROM collection
         WHERE COALESCE(printing_id, 'nome:' || name_norm) = ?1 AND finish = ?2
           AND condition = ?3 AND proxy = ?4 AND COALESCE(location_id, '') = COALESCE(?5, '')
           AND for_trade = ?6
           AND deleted_at IS NULL",
    )
    .and_then(|mut select| {
        select
            .query_row(
                params![
                    line.printing_key(),
                    line.finish.code(),
                    line.condition.code(),
                    line.proxy,
                    line.location(),
                    line.for_trade,
                ],
                |row| row.get(0).map(CollectionCardId),
            )
            .optional()
    })
    .map_err(failed)
}

/// Uma linha viva.
fn read_card(conn: &Connection, id: &CollectionCardId) -> Outcome<CollectionCard> {
    conn.prepare_cached(&format!(
        "{COLLECTION_CARD} WHERE c.id = ?1 AND c.deleted_at IS NULL"
    ))
    .and_then(|mut select| select.query_row([&id.0], collection_card))
    .map_err(failed)
}

/// Cada linha citada, uma vez.
fn read_each(conn: &Connection, ids: &[CollectionCardId]) -> Outcome<Vec<CollectionCard>> {
    unique(ids).map(|id| read_card(conn, id)).collect()
}

fn read_place(conn: &Connection, place: &Place) -> Outcome<Vec<CollectionCard>> {
    let (filter, location) = filter(conn, place)?;
    read_cards(conn, filter, location)
}

fn read_cards(
    conn: &Connection,
    filter: &str,
    value: Option<&str>,
) -> Outcome<Vec<CollectionCard>> {
    conn.prepare_cached(&format!(
        "{COLLECTION_CARD} WHERE c.deleted_at IS NULL AND {filter} ORDER BY c.added_at, c.rowid"
    ))
    .and_then(|mut select| match value {
        Some(value) => select.query_map([value], collection_card)?.collect(),
        None => select.query_map([], collection_card)?.collect(),
    })
    .map_err(failed)
}

/// A condição de um lugar e o valor dela, conferindo que o local existe.
fn filter<'a>(conn: &Connection, place: &'a Place) -> Outcome<(&'static str, Option<&'a str>)> {
    Ok(match place {
        Place::Everywhere => ("TRUE", None),
        Place::Unplaced => ("c.location_id IS NULL", None),
        Place::Location(id) => {
            check_location(conn, id)?;
            ("c.location_id = ?1", Some(&id.0))
        }
    })
}

fn check_location(conn: &Connection, id: &LocationId) -> Outcome<()> {
    conn.prepare_cached("SELECT 1 FROM locations WHERE id = ?1 AND deleted_at IS NULL")
        .and_then(|mut select| select.query_row([&id.0], |_| Ok(())))
        .map_err(failed)
}

fn location_name(name: &str) -> Outcome<&str> {
    filled(name).ok_or_else(|| StoreError::Invalid("local sem nome".into()))
}

pub(crate) fn named_location(conn: &Connection, name: &str) -> Outcome<Option<LocationId>> {
    conn.query_row(
        "SELECT id FROM locations WHERE name_norm = ?1 AND deleted_at IS NULL",
        [normalize_name(name)],
        |row| row.get(0).map(LocationId),
    )
    .optional()
    .map_err(failed)
}

fn location(conn: &Connection, id: &LocationId) -> Outcome<Location> {
    let mut locations = shelves(conn)?.locations.into_iter();
    locations
        .find(|location| location.id == *id)
        .ok_or(StoreError::NotFound)
}

fn shelves(conn: &Connection) -> Outcome<Shelves> {
    let locations: Vec<Location> = conn
        .prepare_cached(
            "SELECT l.id, l.name, l.cover_id,
                    (SELECT c.printing_id
                     FROM collection c JOIN printings p ON p.id = c.printing_id
                     WHERE c.location_id = l.id AND c.deleted_at IS NULL
                     ORDER BY p.mana_value DESC, c.added_at, c.rowid LIMIT 1)
             FROM locations l WHERE l.deleted_at IS NULL
             ORDER BY l.sort_order, l.created_at DESC, l.id",
        )
        .and_then(|mut select| {
            let rows = select.query_map([], |row| {
                Ok(Location {
                    id: LocationId(row.get(0)?),
                    name: row.get(1)?,
                    cover: row.get(2)?,
                    priciest: row.get(3)?,
                    totals: Totals::default(),
                })
            })?;
            rows.collect()
        })
        .map_err(failed)?;
    let mut shelves = Shelves {
        locations,
        ..Shelves::default()
    };
    let places: BTreeMap<String, usize> = (0..)
        .zip(&shelves.locations)
        .map(|(at, location)| (location.id.0.clone(), at))
        .collect();

    let owners = Owners::find(conn, &[])?;
    let mut select = conn
        .prepare_cached(
            "SELECT location_id, oracle_id, name_norm, proxy, printing_id IS NULL, quantity
             FROM collection WHERE deleted_at IS NULL",
        )
        .map_err(failed)?;
    let mut rows = select.query([]).map_err(failed)?;
    // As cartas reais, com os lugares de cada uma.
    let mut cards = BTreeMap::<Card, BTreeSet<Option<usize>>>::new();
    while let Some(row) = rows.next().map_err(failed)? {
        let read = || -> rusqlite::Result<_> {
            let place = row.get_ref(0)?.as_str_or_null()?;
            let place = place.and_then(|id| places.get(id)).copied();
            Ok((place, row.get::<_, bool>(3)?, row.get(4)?, row.get(5)?))
        };
        let (place, proxy, is_pending, quantity): (_, _, bool, u32) = read().map_err(failed)?;
        let part = match place {
            Some(at) => &mut shelves.locations[at].totals,
            None => &mut shelves.unplaced,
        };
        for totals in [part, &mut shelves.all] {
            let copies = if proxy {
                &mut totals.proxies
            } else {
                &mut totals.copies
            };
            *copies += u64::from(quantity);
            totals.pending += u64::from(is_pending);
        }
        if !proxy {
            let card = (|| -> rusqlite::Result<_> {
                let name = row.get_ref(2)?.as_str()?;
                Ok(owners.card(row.get(1)?, name))
            })();
            cards
                .entry(card.map_err(failed)?)
                .or_default()
                .insert(place);
        }
    }
    for places in cards.values() {
        shelves.all.cards += 1;
        for place in places {
            match place {
                Some(at) => shelves.locations[*at].totals.cards += 1,
                None => shelves.unplaced.cards += 1,
            }
        }
    }
    Ok(shelves)
}

/// Um resumo da lista, para reconhecer a que já entrou.
fn digest(cards: &[NewCollectionCard]) -> Outcome<i64> {
    let mut hasher = DefaultHasher::new();
    serde_json::to_string(cards)
        .map_err(unreadable)?
        .hash(&mut hasher);
    Ok(hasher.finish().cast_signed())
}

/// O resultado da importação `id`, se ela já entrou.
fn imported(conn: &Connection, id: &str, list: i64) -> Outcome<Option<Vec<ImportedLine>>> {
    let found: Option<(i64, String)> = conn
        .query_row(
            "SELECT list, lines FROM imports WHERE id = ?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(failed)?;
    match found {
        None => Ok(None),
        Some((same, lines)) if same == list => {
            serde_json::from_str(&lines).map(Some).map_err(unreadable)
        }
        Some(_) => Err(StoreError::Invalid(
            "esta importação já entrou, com outra lista".into(),
        )),
    }
}

fn unreadable(error: impl Display) -> StoreError {
    StoreError::Failed(error.to_string())
}
