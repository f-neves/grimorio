//! Casos de uso da coleção. O contrato de cada um está em
//! `grimorio_core::collection::CollectionStore`.

mod batch;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Display;
use std::hash::{DefaultHasher, Hash, Hasher};

use grimorio_core::collection::{
    CollectionCard, CollectionCardId, CollectionEdit, CollectionWritten, CopiesEdit, CsvAnswer,
    CsvCard, CsvQuestion, ImportId, Imported, ImportedLine, Location, LocationId,
    NewCollectionCard, Place, Shelves, SomeCopies, Taken, Totals, Withdrawal, Withdrawn,
    WithdrawnLine,
};
use grimorio_core::csv::{CardCondition, CardFinish, CsvError};
use grimorio_core::decks::Printing;
use grimorio_core::import::{
    ImportChoice, ImportConfirmation, ImportOverlap, ImportOwned, ImportTotals, MOST_ROWS,
};
use grimorio_core::storage::StoreError;
use grimorio_core::tags::TagEdit;
use grimorio_core::text::normalize_name;
use grimorio_core::undo::{CollectionLine, CollectionUndo, UndoLine, WriteId};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use crate::lines::{
    NOW, UUID, add_quantity, check_printing, check_sum, edit_tags, filled, keep_history,
    merge_tags, point_to, remove, reorder, unique,
};
use crate::owners::{Card, Owners};
use crate::rows::{COLLECTION_CARD, collection_card, save_printing};
use crate::tags::check_edit;
use crate::undo::{self, Hidden, Kept, KeptLines, MOST_LINES};
use crate::{Outcome, Store, account, backup, failed, guard};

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
        let written = self.write(|tx| {
            let cards = read_place(tx, &Place::Location(id.clone()))?;
            let mut touched = Touched::default();
            touched.rewrite(tx, cards, |line| line.location = None)?;
            remove(tx, "locations", &id.0)?;
            touched.finish(tx)
        })?;
        // Desfazer poria linhas num local que não existe.
        self.undo.clear();
        Ok(written)
    }

    pub fn collection_cards(&self, place: &Place) -> Outcome<Vec<CollectionCard>> {
        read_place(&self.conn, place)
    }

    pub fn pending_collection(&self) -> Outcome<Vec<CollectionCard>> {
        read_cards(&self.conn, "c.printing_id IS NULL", None)
    }

    pub fn add_to_collection(&mut self, card: &NewCollectionCard) -> Outcome<CollectionWritten> {
        self.change(|tx, touched| touched.add(tx, card, None).map(drop))
    }

    pub fn import_collection(
        &mut self,
        import: &ImportId,
        cards: &[NewCollectionCard],
    ) -> Outcome<Imported> {
        let id = import_id(import)?;
        let list = digest(cards)?;
        let (done, write) = self.write(|tx| {
            if let Some(repeated) = repeated(tx, id, list)? {
                return Ok((repeated, None));
            }
            import_lines(tx, id, list, cards.iter().map(|card| (card, None)))
        })?;
        self.keep_import(id, done, write)
    }

    /// Guarda como se desfaz a importação que entrou. A repetida leva o desfazer da primeira, se
    /// ele ainda vale: a resposta dela pode ter se perdido.
    fn keep_import(
        &mut self,
        id: &str,
        mut done: Imported,
        write: Option<KeptWrite>,
    ) -> Outcome<Imported> {
        if let Some((write, lines)) = write {
            self.undo.keep(write, Some(id), lines);
        } else if done.is_repeated
            && let Some((write, lines)) = self.undo.of_import(id)
            && are_as_left(&self.conn, lines)?
        {
            done.written.undo = Some(undo::shown(write, lines));
        }
        Ok(done)
    }

    pub fn import_csv(
        &mut self,
        import: &ImportId,
        cards: &[CsvCard],
        confirmation: Option<&ImportConfirmation>,
    ) -> Outcome<CsvAnswer> {
        let id = import_id(import)?;
        if cards.len() > MOST_ROWS as usize {
            return Err(StoreError::Invalid(
                CsvError::TooManyLines.to_string().into(),
            ));
        }
        let list = digest(cards)?;
        let answer = self.write(|tx| {
            if let Some(repeated) = repeated(tx, id, list)? {
                return Ok(Ok((repeated, None)));
            }
            if guard::has_any(tx, ImportChoice::Collection)? {
                let right = guard::confirmation(tx, &format!("csv:{list}"))?;
                if confirmation != Some(&right) {
                    return Ok(Err(question(tx, cards, right)?));
                }
            }
            let lines = cards.iter();
            let lines = lines.map(|line| (&line.card, line.printing_id.as_deref()));
            import_lines(tx, id, list, lines).map(Ok)
        })?;
        match answer {
            Ok((done, write)) => self.keep_import(id, done, write).map(CsvAnswer::Done),
            Err(question) => Ok(CsvAnswer::Ask(question)),
        }
    }

    pub fn set_collection_quantity(
        &mut self,
        card: &CollectionCardId,
        quantity: u32,
    ) -> Outcome<CollectionWritten> {
        self.change(|tx, touched| {
            read_card(tx, card)?;
            touched.set_quantity(tx, card, quantity)
        })
    }

    pub fn remove_from_collection(
        &mut self,
        cards: &[CollectionCardId],
    ) -> Outcome<CollectionWritten> {
        self.change(|tx, touched| {
            for id in unique(cards) {
                read_card(tx, id)?;
                touched.set_quantity(tx, id, 0)?;
            }
            Ok(())
        })
    }

    pub fn clear_collection(&mut self, place: &Place) -> Outcome<CollectionWritten> {
        self.write(|tx| {
            let (filter, location) = filter(tx, place)?;
            let removed: Vec<CollectionCardId> = tx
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
            if !removed.is_empty() {
                batch::disturb_gone(tx)?;
            }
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
        self.change(|tx, touched| {
            to.map_or(Ok(()), |to| check_location(tx, to))?;
            let cards = read_each(tx, cards)?;
            touched.rewrite(tx, cards, |line| line.location = to.cloned())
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
        self.change(|tx, touched| {
            to.map_or(Ok(()), |to| check_location(tx, to))?;
            let mut whole = Vec::new();
            for some in copies {
                let card = read_card(tx, &some.card)?;
                check_copies(&card, some.quantity)?;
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
            touched.rewrite(tx, whole, |line| line.location = to.cloned())
        })
    }

    pub fn set_collection_proxy(
        &mut self,
        cards: &[CollectionCardId],
        proxy: bool,
    ) -> Outcome<CollectionWritten> {
        self.change(|tx, touched| {
            let cards = read_each(tx, cards)?;
            touched.rewrite(tx, cards, |line| line.proxy = proxy)
        })
    }

    pub fn tag_collection(
        &mut self,
        cards: &[CollectionCardId],
        edit: &TagEdit,
    ) -> Outcome<CollectionWritten> {
        self.change(|tx, touched| {
            check_edit(tx, edit)?;
            for id in unique(cards) {
                touched.edit_tags(tx, id, edit)?;
            }
            Ok(())
        })
    }

    pub fn edit_collection(&mut self, edits: &[CollectionEdit]) -> Outcome<CollectionWritten> {
        let of_card: BTreeMap<_, _> = edits.iter().map(|edit| (&edit.card, edit)).collect();
        if of_card.len() < edits.len() {
            return Err(StoreError::Invalid(
                "duas mudanças para a mesma linha".into(),
            ));
        }
        self.change(|tx, touched| {
            let mut changes = Vec::with_capacity(edits.len());
            // Todas antes de ler as linhas: a impressão de uma mudança pode trocar a carta
            // da linha de outra.
            for printing in edits.iter().filter_map(|edit| edit.printing.as_ref()) {
                touched.save_printing(tx, printing)?;
            }
            for edit in edits {
                let card = read_card(tx, &edit.card)?;
                let mut line = Line::of(&card);
                if let Some(printing) = &edit.printing {
                    line.change_printing(&card, printing);
                }
                if let Some(name) = &edit.name {
                    line.name = card_name(name)?;
                }
                line.finish = edit.finish.unwrap_or(line.finish);
                line.condition = edit.condition.unwrap_or(line.condition);
                changes.push((card, line));
            }
            touched.write_lines(tx, changes)
        })
    }

    pub fn edit_collection_copies(&mut self, edit: &CopiesEdit) -> Outcome<CollectionWritten> {
        let SomeCopies { card, quantity } = &edit.copies;
        self.change(|tx, touched| {
            check_edit(tx, &edit.tags)?;
            if let Some(printing) = &edit.printing {
                touched.save_printing(tx, printing)?;
            }
            let card = read_card(tx, card)?;
            check_copies(&card, *quantity)?;
            let old = Line::of(&card);
            let mut line = old.clone();
            if let Some(printing) = &edit.printing {
                line.change_printing(&card, printing);
            }
            line.finish = edit.finish.unwrap_or(line.finish);
            line.condition = edit.condition.unwrap_or(line.condition);
            line.proxy = edit.proxy.unwrap_or(line.proxy);
            line.for_trade = edit.for_trade.unwrap_or(line.for_trade);
            if *quantity == card.quantity {
                touched.edit_tags(tx, &card.id, &edit.tags)?;
                return touched.write_lines(tx, vec![(card, line)]);
            }
            if line == old {
                if edit.tags.put.is_empty() && edit.tags.take.is_empty() {
                    return Ok(());
                }
                let reason = "a etiqueta vale para todas as cópias da linha";
                return Err(StoreError::Invalid(reason.into()));
            }
            touched.set_quantity(tx, &card.id, card.quantity - quantity)?;
            line.quantity = *quantity;
            let (id, is_new) = touched.split(tx, &card.id, &line)?;
            // Tirar da linha que já havia mudaria cópias que ninguém citou.
            let take = edit.tags.take.iter().filter(|_| is_new);
            let tags = TagEdit {
                put: edit.tags.put.clone(),
                take: take.cloned().collect(),
            };
            touched.edit_tags(tx, &id, &tags)
        })
    }

    pub fn restore_collection(&mut self, undo: &CollectionUndo) -> Outcome<CollectionWritten> {
        let lines = self.undo.find(undo)?;
        let written = self.write(|tx| {
            if !are_as_left(tx, &lines)? {
                return Err(StoreError::CannotUndo);
            }
            // O conteúdo é o mesmo, mas a leva pode ter trocado as cópias no meio: não se sabe quais
            // delas o desfazer leva ou devolve.
            if batch::has_copies(tx)? {
                batch::disturb_all(tx, &lines.keys().collect::<Vec<_>>())?;
            }
            let mut touched = Touched::default();
            // Todas saem antes de a primeira voltar, como em `write_lines`.
            for (id, kept) in &lines {
                if kept.line.now.is_some() {
                    remove(tx, TABLE, &id.0)?;
                }
                if kept.line.was.is_none() {
                    touched.removed.push(id.clone());
                }
            }
            for (id, kept) in &lines {
                if let Some(was) = &kept.line.was {
                    bring_back(tx, id, was, &kept.hidden)?;
                    touched.changed(id.clone());
                }
            }
            touched.finish(tx)
        })?;
        self.undo.forget(&undo.writes);
        Ok(written)
    }

    pub fn set_for_trade(
        &mut self,
        cards: &[CollectionCardId],
        for_trade: bool,
    ) -> Outcome<CollectionWritten> {
        self.change(|tx, touched| {
            let cards = read_each(tx, cards)?;
            touched.rewrite(tx, cards, |line| line.for_trade = for_trade)
        })
    }

    pub fn withdraw(
        &mut self,
        asked: &[Withdrawal],
        from: &Place,
        proxies: bool,
    ) -> Outcome<Withdrawn> {
        let mut lines = Vec::with_capacity(asked.len());
        let written = self.change(|tx, touched| {
            let cards: Vec<_> = asked.iter().map(|asked| asked.card.clone()).collect();
            let owners = Owners::find(tx, &cards)?;
            let wanted: BTreeSet<Card> = cards.iter().map(|card| owners.of(card)).collect();
            let mut held = BTreeMap::<Card, Vec<CollectionCard>>::new();
            for card in read_place(tx, from)? {
                let name = normalize_name(&card.name);
                let print = card.printing_id.as_deref();
                let key = owners.line(card.oracle_id.clone(), &name, print);
                if (proxies || !card.proxy) && wanted.contains(&key) {
                    held.entry(key).or_default().push(card);
                }
            }
            for cards in held.values_mut() {
                // Reais antes de proxies, comuns antes de foil. Depois, a mais antiga.
                cards.sort_by_key(|card| (card.proxy, finish_order(card.finish)));
            }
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
            Ok(())
        })?;
        Ok(Withdrawn { lines, written })
    }

    /// Uma gravação que se desfaz.
    fn change(
        &mut self,
        work: impl FnOnce(&Connection, &mut Touched) -> Outcome<()>,
    ) -> Outcome<CollectionWritten> {
        let mut work = Some(work);
        self.change_by(&mut |tx, touched| work.take().map_or(Ok(()), |work| work(tx, touched)))
    }

    /// Uma cópia só no WebAssembly, e não uma por gravação.
    fn change_by(
        &mut self,
        work: &mut dyn FnMut(&Connection, &mut Touched) -> Outcome<()>,
    ) -> Outcome<CollectionWritten> {
        let (written, write) = self.write(|tx| {
            let mut touched = Touched::undoable();
            work(tx, &mut touched)?;
            touched.finish_undoable(tx)
        })?;
        if let Some((id, lines)) = write {
            self.undo.keep(id, None, lines);
        }
        Ok(written)
    }
}

/// Uma gravação que se desfaz, com o que ela mudou.
type KeptWrite = (WriteId, KeptLines);

/// Se as linhas ainda estão como a gravação as deixou.
fn are_as_left(conn: &Connection, lines: &KeptLines) -> Outcome<bool> {
    for (id, kept) in lines {
        let here = living(conn, id)?;
        if here.as_ref().map(CollectionLine::of) != kept.line.now {
            return Ok(false);
        }
    }
    Ok(true)
}

/// As linhas que mudaram, com o que tinham antes.
fn compare(before: BTreeMap<CollectionCardId, Before>, written: &CollectionWritten) -> KeptLines {
    let changed = written.changed.iter().map(|card| (&card.id, card));
    let changed: BTreeMap<_, _> = changed.collect();
    let removed: BTreeSet<_> = written.removed.iter().collect();
    let mut lines = KeptLines::new();
    for (id, before) in before {
        let now = changed.get(&id).map(|card| CollectionLine::of(card));
        if now.is_none() && !removed.contains(&id) {
            continue;
        }
        let (was, hidden) = before.unzip();
        if was != now {
            let line = UndoLine { was, now };
            let hidden = hidden.unwrap_or_default();
            lines.insert(id, Kept { line, hidden });
        }
    }
    lines
}

/// Põe a linha de volta como era. Se outra igual entrou no lugar dela, não dá.
fn bring_back(
    conn: &Connection,
    id: &CollectionCardId,
    was: &CollectionLine,
    hidden: &Hidden,
) -> Outcome<()> {
    // A ficha pode ter chegado depois.
    let known = was.printing_id.as_deref();
    let known = known.map(|id| card_of(conn, id)).transpose()?.flatten();
    let line = Line {
        name: was.name.clone(),
        location: was.location.clone(),
        printing_id: was.printing_id.clone(),
        oracle_id: known.or_else(|| hidden.oracle_id.clone()),
        finish: was.finish,
        condition: was.condition,
        proxy: was.proxy,
        for_trade: was.for_trade,
        quantity: was.quantity,
    };
    if find_line(conn, &line)?.is_some() {
        return Err(StoreError::CannotUndo);
    }
    place(conn, id, &line)?;
    let tags = (!hidden.is_automatic).then(|| serde_json::to_string(&was.tags));
    let tags = tags.transpose().map_err(unreadable)?;
    conn.prepare_cached("UPDATE collection SET added_at = ?2, tags = ?3 WHERE id = ?1")
        .and_then(|mut update| update.execute(params![id.0, was.added_at, tags]))
        .map_err(failed)?;
    Ok(())
}

fn finish_order(finish: CardFinish) -> u8 {
    match finish {
        CardFinish::Nonfoil => 0,
        CardFinish::Foil => 1,
        CardFinish::Etched => 2,
    }
}

fn import_id(import: &ImportId) -> Outcome<&str> {
    filled(&import.0).ok_or_else(|| StoreError::Invalid("importação sem id".into()))
}

/// A resposta da importação que já entrou.
fn repeated(conn: &Connection, id: &str, list: i64) -> Outcome<Option<Imported>> {
    let Some(lines) = imported(conn, id, list)? else {
        return Ok(None);
    };
    Ok(Some(Imported {
        lines,
        is_repeated: true,
        written: Touched::default().finish(conn)?,
    }))
}

/// Soma as linhas, cada uma com o id da impressão quando não há ficha.
fn import_lines<'a>(
    conn: &Connection,
    id: &str,
    list: i64,
    cards: impl Iterator<Item = (&'a NewCollectionCard, Option<&'a str>)>,
) -> Outcome<(Imported, Option<KeptWrite>)> {
    let mut touched = Touched::undoable();
    let mut lines = Vec::new();
    for (card, printing) in cards {
        lines.push(match touched.add(conn, card, printing) {
            Ok(id) => ImportedLine::Added(id),
            Err(StoreError::Invalid(reason)) => ImportedLine::Refused(reason),
            Err(error) => return Err(error),
        });
        // Já não se lembraria: não vale a pena juntar o resto.
        if touched.before.as_ref().map_or(0, BTreeMap::len) > MOST_LINES {
            touched.before = None;
        }
    }
    let text = serde_json::to_string(&lines).map_err(unreadable)?;
    conn.execute(
        &format!("INSERT INTO imports (id, list, lines, done_at) VALUES (?1, ?2, ?3, {NOW})"),
        params![id, list, text],
    )
    .map_err(failed)?;
    conn.execute(
        &format!(
            "DELETE FROM imports WHERE done_at < {NOW} - ?1
               AND substr(id, 1, length(?2)) <> ?2
               AND substr(id, 1, length(?3)) <> ?3"
        ),
        params![IMPORTS_KEPT, backup::PREFIX, account::PREFIX],
    )
    .map_err(failed)?;
    let (mut written, write) = touched.finish_undoable(conn)?;
    let write = write.filter(|(_, lines)| !lines.is_empty());
    if write.is_none() {
        written.undo = None;
    }
    let done = Imported {
        lines,
        is_repeated: false,
        written,
    };
    Ok((done, write))
}

/// O que há no arquivo e quanto dele já está na coleção. A linha que será recusada não conta.
fn question(
    conn: &Connection,
    cards: &[CsvCard],
    confirmation: ImportConfirmation,
) -> Outcome<CsvQuestion> {
    let (mut new, mut is_here) = (ImportTotals::default(), ImportOverlap::default());
    for CsvCard { card, printing_id } in cards {
        let Ok(line) = Line::new(card, printing_id.as_deref()) else {
            continue;
        };
        new.collection_lines += 1;
        new.collection_copies += u64::from(line.quantity);
        if has_card(conn, &line)? {
            is_here.collection_lines += 1;
            is_here.collection_copies += u64::from(line.quantity);
        }
    }
    Ok(CsvQuestion {
        new,
        is_here,
        confirmation,
    })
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
    /// Troca a edição de `card`, a linha como estava. O nome que veio da ficha de antes passa ao em inglês
    /// da nova, e o que a pessoa escreveu fica.
    fn change_printing(&mut self, card: &CollectionCard, new: &Printing) {
        if card.printing_id.as_ref() != Some(&new.id) && card.is_named_by_sheet() {
            self.name.clone_from(&new.name);
        }
        self.printing_id = Some(new.id.clone());
        self.oracle_id = Some(new.oracle_id.clone());
    }

    /// `printing_id` só vale sem a ficha.
    fn new(card: &NewCollectionCard, printing_id: Option<&str>) -> Outcome<Self> {
        if card.quantity == 0 {
            return Err(StoreError::Invalid("carta com quantidade zero".into()));
        }
        let printing = card.printing.as_ref();
        printing.map_or(Ok(()), check_printing)?;
        Ok(Self {
            name: card_name(&card.name)?,
            location: card.location.clone(),
            printing_id: printing
                .map(|p| &*p.id)
                .or(printing_id.and_then(filled))
                .map(str::to_owned),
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
    /// As linhas como eram, só na gravação que se desfaz. `None` na que nasceu nela.
    before: Option<BTreeMap<CollectionCardId, Before>>,
    /// Quem grava é a leva, que sabe que cópias são dela.
    by_batch: bool,
    /// Se alguma leva tem cópias na coleção, depois da primeira vez que se quis saber.
    has_batches: Option<bool>,
}

/// Uma linha antes da gravação.
type Before = Option<(CollectionLine, Hidden)>;

impl Touched {
    /// Para a gravação que se desfaz.
    fn undoable() -> Self {
        Self {
            before: Some(BTreeMap::new()),
            ..Self::default()
        }
    }

    /// `finish`, com o desfazer. `None` se as linhas de antes não foram guardadas.
    fn finish_undoable(
        mut self,
        conn: &Connection,
    ) -> Outcome<(CollectionWritten, Option<KeptWrite>)> {
        let before = self.before.take();
        let mut written = self.finish(conn)?;
        let Some(before) = before else {
            return Ok((written, None));
        };
        let lines = compare(before, &written);
        let id = conn
            .query_row(&format!("SELECT {UUID}"), [], |row| row.get(0))
            .map_err(failed)?;
        let id = WriteId(id);
        written.undo = Some(undo::shown(&id, &lines));
        Ok((written, Some((id, lines))))
    }

    fn changed(&mut self, id: CollectionCardId) {
        if self.seen.insert(id.clone()) {
            self.changed.push(id);
        }
    }

    /// Guarda a linha como está. Vem antes de mexer nela.
    fn remember(&mut self, conn: &Connection, id: &CollectionCardId) -> Outcome<()> {
        let Some(before) = &mut self.before else {
            return Ok(());
        };
        if before.contains_key(id) {
            return Ok(());
        }
        let card = read_card(conn, id)?;
        let is_automatic = card.tags.is_empty()
            && conn
                .prepare_cached("SELECT tags IS NULL FROM collection WHERE id = ?1")
                .and_then(|mut select| select.query_row([&id.0], |row| row.get(0)))
                .map_err(failed)?;
        let hidden = Hidden {
            is_automatic,
            oracle_id: card.oracle_id.clone(),
        };
        let line = CollectionLine::of(&card);
        before.insert(id.clone(), Some((line, hidden)));
        Ok(())
    }

    /// Soma na linha idêntica ou cria uma. Diz se criou.
    fn put(&mut self, conn: &Connection, line: &Line) -> Outcome<(CollectionCardId, bool)> {
        if let Some(twin) = find_line(conn, line)? {
            self.remember(conn, &twin)?;
            add_quantity(conn, TABLE, &twin.0, line.quantity)?;
            return Ok((twin, false));
        }
        let id = insert(conn, line)?;
        if let Some(before) = &mut self.before {
            before.insert(id.clone(), None);
        }
        Ok((id, true))
    }

    fn save_printing(&mut self, conn: &Connection, printing: &Printing) -> Outcome<()> {
        check_printing(printing)?;
        if save_printing(conn, printing).map_err(failed)? {
            self.printings.insert(printing.id.clone());
        }
        Ok(())
    }

    /// Só grava depois de conferir a carta: a recusada não deixa rastro.
    fn add(
        &mut self,
        conn: &Connection,
        card: &NewCollectionCard,
        printing_id: Option<&str>,
    ) -> Outcome<CollectionCardId> {
        let mut line = Line::new(card, printing_id)?;
        if let Some(location) = &card.location
            && self.locations.insert(location.clone())
        {
            check_location(conn, location)?;
        }
        if let Some(printing) = &card.printing {
            self.save_printing(conn, printing)?;
        } else if let Some(id) = &line.printing_id {
            line.oracle_id = card_of(conn, id)?;
        }
        let (id, _) = self.put(conn, &line)?;
        self.changed(id.clone());
        Ok(id)
    }

    fn edit_tags(
        &mut self,
        conn: &Connection,
        id: &CollectionCardId,
        edit: &TagEdit,
    ) -> Outcome<()> {
        self.remember(conn, id)?;
        if edit_tags(conn, TABLE, &id.0, edit)? {
            self.changed(id.clone());
        }
        Ok(())
    }

    /// Marca as cartas de leva desta linha, se ela vai ficar com menos cópias por outro caminho.
    fn disturb(&mut self, conn: &Connection, id: &CollectionCardId, quantity: u32) -> Outcome<()> {
        if self.by_batch {
            return Ok(());
        }
        let has_batches = match self.has_batches {
            Some(known) => known,
            None => *self.has_batches.insert(batch::has_copies(conn)?),
        };
        if !has_batches {
            return Ok(());
        }
        let is_less: bool = conn
            .prepare_cached("SELECT quantity > ?2 FROM collection WHERE id = ?1")
            .and_then(|mut select| select.query_row(params![id.0, quantity], |row| row.get(0)))
            .map_err(failed)?;
        if is_less {
            batch::disturb(conn, id)?;
        }
        Ok(())
    }

    /// Zero tira a linha, que guarda a quantidade que tinha. Todo caminho que tira ou separa
    /// cópias passa por aqui, menos `clear_collection`.
    fn set_quantity(
        &mut self,
        conn: &Connection,
        id: &CollectionCardId,
        quantity: u32,
    ) -> Outcome<()> {
        self.remember(conn, id)?;
        self.disturb(conn, id, quantity)?;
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
            self.remember(conn, &card.id)?;
        }
        for (card, _) in &edits {
            remove(conn, TABLE, &card.id.0)?;
        }
        for (card, line) in edits {
            if let Some(twin) = find_line(conn, &line)? {
                self.remember(conn, &twin)?;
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
    /// nova leva a data de entrada e as etiquetas: a que já existe fica com as dela, para que mover de
    /// volta não mude nenhuma das duas.
    ///
    /// Devolve a linha em que entraram, e se ela é nova.
    fn split(
        &mut self,
        conn: &Connection,
        from: &CollectionCardId,
        line: &Line,
    ) -> Outcome<(CollectionCardId, bool)> {
        let (id, is_new) = self.put(conn, line)?;
        if is_new {
            conn.prepare_cached(
                "UPDATE collection SET (added_at, tags) =
                   (SELECT added_at, tags FROM collection WHERE id = ?2)
                 WHERE id = ?1",
            )
            .and_then(|mut update| update.execute([&id.0, &from.0]))
            .map_err(failed)?;
        }
        self.changed(id.clone());
        Ok((id, is_new))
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
            undo: None,
        })
    }
}

/// Põe a linha como `line`, viva.
fn place(conn: &Connection, id: &CollectionCardId, line: &Line) -> Outcome<()> {
    conn.prepare_cached(
        "UPDATE collection SET location_id = ?2, printing_id = ?3, oracle_id = ?4, name = ?5,
           name_norm = ?6, finish = ?7, condition = ?8, proxy = ?9, quantity = ?10,
           for_trade = ?11, deleted_at = NULL, merged_into = NULL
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
    insert(conn, line)
}

fn insert(conn: &Connection, line: &Line) -> Outcome<CollectionCardId> {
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

/// Se a coleção já tem esta carta, em qualquer local.
pub(crate) fn has_owned(conn: &Connection, owned: &ImportOwned) -> Outcome<bool> {
    has_card(conn, &as_line(owned, None))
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

/// Se a coleção já tem esta carta em algum lugar, marcada para troca ou não.
fn has_card(conn: &Connection, line: &Line) -> Outcome<bool> {
    conn.prepare_cached(
        "SELECT EXISTS (SELECT 1 FROM collection
         WHERE COALESCE(printing_id, 'nome:' || name_norm) = ?1 AND finish = ?2
           AND condition = ?3 AND proxy = ?4 AND deleted_at IS NULL)",
    )
    .and_then(|mut select| {
        let card = params![
            line.printing_key(),
            line.finish.code(),
            line.condition.code(),
            line.proxy,
        ];
        select.query_row(card, |row| row.get(0))
    })
    .map_err(failed)
}

/// A linha em que esta se somaria, no mesmo local e com a mesma marca de troca.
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

/// A carta da impressão, se há a ficha dela.
fn card_of(conn: &Connection, printing: &str) -> Outcome<Option<String>> {
    conn.prepare_cached("SELECT oracle_id FROM printings WHERE id = ?1")
        .and_then(|mut select| select.query_row([printing], |row| row.get(0)).optional())
        .map_err(failed)
}

/// A linha, se está viva.
fn living(conn: &Connection, id: &CollectionCardId) -> Outcome<Option<CollectionCard>> {
    match read_card(conn, id) {
        Err(StoreError::NotFound) => Ok(None),
        found => found.map(Some),
    }
}

fn check_copies(card: &CollectionCard, quantity: u32) -> Outcome<()> {
    if quantity == 0 || quantity > card.quantity {
        let reason = "a linha não tem essa quantidade de cópias";
        return Err(StoreError::Invalid(reason.into()));
    }
    Ok(())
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

/// A impressão de maior custo de um lugar e, no empate, a que entrou primeiro.
#[derive(Default)]
struct Priciest {
    /// O id, o custo, quando entrou e o número da linha.
    best: Option<(String, f64, i64, i64)>,
}

impl Priciest {
    fn see(&mut self, id: &str, cost: f64, added_at: i64, line: i64) {
        let wins = self.best.as_ref().is_none_or(|(_, best, first, before)| {
            cost > *best || (cost >= *best && (added_at, line) < (*first, *before))
        });
        if wins {
            self.best = Some((id.to_owned(), cost, added_at, line));
        }
    }

    fn id(self) -> Option<String> {
        self.best.map(|(id, ..)| id)
    }
}

fn shelves(conn: &Connection) -> Outcome<Shelves> {
    let locations: Vec<Location> = conn
        .prepare_cached(
            "SELECT id, name, cover_id FROM locations WHERE deleted_at IS NULL
             ORDER BY sort_order, created_at DESC, id",
        )
        .and_then(|mut select| {
            let rows = select.query_map([], |row| {
                Ok(Location {
                    id: LocationId(row.get(0)?),
                    name: row.get(1)?,
                    cover: row.get(2)?,
                    priciest: None,
                    totals: Totals::default(),
                })
            })?;
            rows.collect()
        })
        .map_err(failed)?;
    let places: BTreeMap<String, usize> = (0..)
        .zip(&locations)
        .map(|(at, location)| (location.id.0.clone(), at))
        .collect();
    // Os locais, na ordem deles, e no fim o que está sem local.
    let unplaced = locations.len();
    let mut parts: Vec<(Totals, Priciest)> = Vec::new();
    parts.resize_with(unplaced + 1, Default::default);
    let mut all = (Totals::default(), Priciest::default());

    let owners = Owners::find(conn, &[])?;
    let mut select = conn
        .prepare_cached(
            "SELECT c.location_id, c.oracle_id, c.name_norm, c.proxy, c.printing_id, c.quantity,
                    p.mana_value, c.added_at, c.rowid
             FROM collection c LEFT JOIN printings p ON p.id = c.printing_id
             WHERE c.deleted_at IS NULL",
        )
        .map_err(failed)?;
    let mut rows = select.query([]).map_err(failed)?;
    // As cartas reais, com os lugares de cada uma.
    let mut cards = BTreeMap::<Card, BTreeSet<usize>>::new();
    while let Some(row) = rows.next().map_err(failed)? {
        let mut read = || -> rusqlite::Result<()> {
            let place = row.get_ref(0)?.as_str_or_null()?;
            let place = place.and_then(|id| places.get(id)).copied();
            let place = place.unwrap_or(unplaced);
            let (proxy, quantity): (bool, u32) = (row.get(3)?, row.get(5)?);
            let printing = row.get_ref(4)?.as_str_or_null()?;
            let cost: Option<f64> = row.get(6)?;
            for (totals, priciest) in [&mut parts[place], &mut all] {
                let copies = if proxy {
                    &mut totals.proxies
                } else {
                    &mut totals.copies
                };
                *copies += u64::from(quantity);
                totals.pending += u64::from(printing.is_none());
                if let (Some(id), Some(cost)) = (printing, cost) {
                    priciest.see(id, cost, row.get(7)?, row.get(8)?);
                }
            }
            if !proxy {
                let card = owners.line(row.get(1)?, row.get_ref(2)?.as_str()?, printing);
                cards.entry(card).or_default().insert(place);
            }
            Ok(())
        };
        read().map_err(failed)?;
    }
    for places in cards.values() {
        all.0.cards += 1;
        for &place in places {
            parts[place].0.cards += 1;
        }
    }
    let (loose, loose_priciest) = parts.pop().unwrap_or_default();
    let locations = locations.into_iter().zip(parts);
    let locations = locations.map(|(location, (totals, priciest))| Location {
        priciest: priciest.id(),
        totals,
        ..location
    });
    Ok(Shelves {
        locations: locations.collect(),
        unplaced: loose,
        all: all.0,
        unplaced_priciest: loose_priciest.id(),
        all_priciest: all.1.id(),
    })
}

/// Um resumo da lista, para reconhecer a que já entrou.
fn digest<T: Serialize>(cards: &[T]) -> Outcome<i64> {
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
