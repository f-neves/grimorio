//! Casos de uso da leva da câmera. O contrato de cada um está em
//! `grimorio_core::batch::BatchStore`.

use grimorio_core::batch::{
    Batch, BatchAsk, BatchCard, BatchDefaults, BatchEntry, BatchId, BatchPrint, BatchRead,
    BatchStarted, BatchStep, Kept, LineSeen, LineWas, auto_after,
};
use grimorio_core::collection::{CollectionCard, CollectionCardId, LocationId};
use grimorio_core::import::is_scryfall_id;
use grimorio_core::storage::StoreError;
use grimorio_core::tags::TagEdit;
use grimorio_core::text::normalize_name;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::{
    Line, Touched, card_name, card_of, check_location, find_line, living, read_card, unreadable,
};
use crate::lines::{NOW, filled, too_many};
use crate::tags::living_keys;
use crate::{Outcome, Store, failed};

impl Store {
    pub fn open_batch(&self) -> Outcome<Option<BatchRead>> {
        let open = open_id(&self.conn)?;
        open.map(|id| read_batch(&self.conn, &id)).transpose()
    }

    pub fn start_batch(&mut self, id: &BatchId, defaults: &BatchDefaults) -> Outcome<BatchStarted> {
        if filled(&id.0).is_none() {
            return Err(StoreError::Invalid("leva sem id".into()));
        }
        self.write(|tx| {
            if find_batch(tx, id)?.is_some() {
                let read = read_batch(tx, id)?;
                return Ok(BatchStarted {
                    read,
                    is_other: false,
                });
            }
            if let Some(open) = open_id(tx)? {
                let read = read_batch(tx, &open)?;
                return Ok(BatchStarted {
                    read,
                    is_other: true,
                });
            }
            let (location, text) = split_defaults(tx, defaults)?;
            tx.execute(
                &format!(
                    "INSERT INTO scan_batches (id, opened_at, location_id, defaults)
                     VALUES (?1, {NOW}, ?2, ?3)"
                ),
                params![id.0, location, text],
            )
            .map_err(failed)?;
            Ok(BatchStarted {
                read: read_batch(tx, id)?,
                is_other: false,
            })
        })
    }

    pub fn set_batch_defaults(&mut self, id: &BatchId, defaults: &BatchDefaults) -> Outcome<Batch> {
        self.write(|tx| {
            if the_batch(tx, id)?.closed_at.is_some() {
                return Err(StoreError::Invalid("a leva está fechada".into()));
            }
            let (location, text) = split_defaults(tx, defaults)?;
            tx.execute(
                "UPDATE scan_batches SET location_id = ?2, defaults = ?3 WHERE id = ?1",
                params![id.0, location, text],
            )
            .map_err(failed)?;
            the_batch(tx, id)
        })
    }

    pub fn keep_batch_card(&mut self, id: &BatchId, ask: &BatchAsk) -> Outcome<Kept> {
        check_ask(ask)?;
        self.write(|tx| keep(tx, id, ask))
    }

    pub fn close_batch(&mut self, id: &BatchId, is_checked: bool) -> Outcome<i64> {
        self.write(|tx| {
            tx.execute(
                &format!(
                    "UPDATE scan_batches SET closed_at = {NOW} WHERE id = ?1 AND closed_at IS NULL"
                ),
                [&id.0],
            )
            .map_err(failed)?;
            if is_checked {
                tx.execute(
                    &format!(
                        "UPDATE scan_cards SET checked_at = {NOW}
                         WHERE batch_id = ?1 AND auto IS NOT NULL AND checked_at IS NULL"
                    ),
                    [&id.0],
                )
                .map_err(failed)?;
            }
            // Nem os padrões: a leva que não se lê também se fecha.
            tx.query_row(
                "SELECT closed_at FROM scan_batches WHERE id = ?1",
                [&id.0],
                |row| row.get(0),
            )
            .map_err(failed)
        })
    }
}

/// Uma carta como está no banco.
struct CardRow {
    card: BatchCard,
    line: Option<CollectionCardId>,
    is_disturbed: bool,
    /// Se a última gravação foi um "Pôr de volta", a [`BatchCard::rev`] que o pedido trouxe.
    back: Option<u32>,
}

/// A coluna `entry`: a carta, com o que só interessa a quem a tirou e pôs de volta.
#[derive(Serialize, Deserialize)]
struct StoredEntry {
    #[serde(flatten)]
    entry: BatchEntry,
    #[serde(flatten)]
    beside: Beside,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Beside {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    was: Option<LineWas>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    told: Option<BatchEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    back: Option<u32>,
}

/// Marca as cartas de leva que têm cópias nesta linha: saíram cópias dela, ou ela saiu, por outro
/// caminho. Vão também as que chegaram a ela por junção.
pub(super) fn disturb(conn: &Connection, line: &CollectionCardId) -> Outcome<()> {
    conn.prepare_cached(
        "WITH RECURSIVE line (id) AS (
           VALUES (?1)
           UNION SELECT c.id FROM collection c JOIN line ON c.merged_into = line.id
         )
         UPDATE scan_cards SET is_disturbed = 1
         WHERE line_id IS NOT NULL AND line_id IN (SELECT id FROM line)",
    )
    .and_then(|mut update| update.execute([&line.0]))
    .map_err(failed)?;
    Ok(())
}

/// Marca as cartas de leva cuja linha já não existe. É o [`disturb`] de esvaziar, numa vez só.
pub(super) fn disturb_gone(conn: &Connection) -> Outcome<()> {
    conn.prepare_cached(
        "WITH RECURSIVE up (start, id) AS (
           SELECT line_id, line_id FROM scan_cards WHERE line_id IS NOT NULL AND is_disturbed = 0
           UNION SELECT up.start, c.merged_into FROM up JOIN collection c ON c.id = up.id
             WHERE c.merged_into IS NOT NULL
         )
         UPDATE scan_cards SET is_disturbed = 1
         WHERE line_id IN (SELECT up.start FROM up JOIN collection c ON c.id = up.id
                           WHERE c.deleted_at IS NOT NULL AND c.merged_into IS NULL)",
    )
    .and_then(|mut update| update.execute([]))
    .map_err(failed)?;
    Ok(())
}

/// O [`disturb`] de várias linhas numa vez só. A que se juntou a outra leva junto essa outra.
pub(super) fn disturb_all(conn: &Connection, lines: &[&CollectionCardId]) -> Outcome<()> {
    let ids = to_text(&lines)?;
    conn.prepare_cached(
        "WITH RECURSIVE up (id) AS (
           SELECT value FROM json_each(?1)
           UNION SELECT c.merged_into FROM up JOIN collection c ON c.id = up.id
             WHERE c.merged_into IS NOT NULL
         ), line (id) AS (
           SELECT id FROM up
           UNION SELECT c.id FROM line JOIN collection c ON c.merged_into = line.id
         )
         UPDATE scan_cards SET is_disturbed = 1
         WHERE line_id IS NOT NULL AND line_id IN (SELECT id FROM line)",
    )
    .and_then(|mut update| update.execute([&ids]))
    .map_err(failed)?;
    Ok(())
}

/// Se alguma leva tem cópias na coleção.
pub(super) fn has_copies(conn: &Connection) -> Outcome<bool> {
    conn.prepare_cached("SELECT EXISTS (SELECT 1 FROM scan_cards WHERE line_id IS NOT NULL)")
        .and_then(|mut select| select.query_row([], |row| row.get(0)))
        .map_err(failed)
}

/// A linha em que estas cópias estão agora, se ainda existe.
fn follow(conn: &Connection, line: &CollectionCardId) -> Outcome<Option<CollectionCard>> {
    let last = last_of(conn, line).map_err(failed)?;
    last.map_or(Ok(None), |id| living(conn, &id))
}

/// O id da linha em que estas cópias estão agora. `None` se ela não existe mais.
fn last_of(
    conn: &Connection,
    line: &CollectionCardId,
) -> rusqlite::Result<Option<CollectionCardId>> {
    // `UNION` para numa volta, que não deve existir.
    conn.prepare_cached(
        "WITH RECURSIVE line (id) AS (
               VALUES (?1)
               UNION SELECT c.merged_into FROM collection c JOIN line ON c.id = line.id
                 WHERE c.merged_into IS NOT NULL
             )
             SELECT c.id FROM collection c JOIN line ON c.id = line.id WHERE c.deleted_at IS NULL",
    )
    .and_then(|mut select| {
        let id = |row: &Row<'_>| row.get(0).map(CollectionCardId);
        select.query_row([&line.0], id).optional()
    })
}

/// Quantas cópias as levas dizem ter nesta linha.
fn claimed(conn: &Connection, line: &CollectionCardId) -> Outcome<i64> {
    conn.prepare_cached(
        "WITH RECURSIVE line (id) AS (
           VALUES (?1)
           UNION SELECT c.id FROM collection c JOIN line ON c.merged_into = line.id
         )
         SELECT COALESCE(SUM(copies), 0) FROM scan_cards
         WHERE line_id IS NOT NULL AND line_id IN (SELECT id FROM line)",
    )
    .and_then(|mut select| select.query_row([&line.0], |row| row.get(0)))
    .map_err(failed)
}

/// Se sobra dúvida de que as cópias da carta ainda estão na linha.
fn is_doubtful(conn: &Connection, row: &CardRow, line: &CollectionCard) -> Outcome<bool> {
    Ok(row.is_disturbed || claimed(conn, &line.id)? > i64::from(line.quantity))
}

fn check_ask(ask: &BatchAsk) -> Outcome<()> {
    let invalid = |reason: &'static str| Err(StoreError::Invalid(reason.into()));
    if ask.copies > 0 && ask.step != BatchStep::In {
        return invalid("só a carta resolvida tem cópias");
    }
    let Some(entry) = &ask.entry else {
        return match ask.step {
            BatchStep::In if ask.copies == 0 => Ok(()),
            BatchStep::In | BatchStep::Twin => invalid("falta dizer que carta é"),
            _ => Ok(()),
        };
    };
    card_name(&entry.name)?;
    match &entry.print {
        Some(print) if !is_scryfall_id(&print.id) || filled(&print.oracle_id).is_none() => {
            invalid("impressão sem id ou sem oracle_id")
        }
        _ => Ok(()),
    }
}

fn keep(conn: &Connection, id: &BatchId, ask: &BatchAsk) -> Outcome<Kept> {
    let batch = the_batch(conn, id)?;
    let old = find_card(conn, id, ask.no)?;
    if let Some(row) = &old
        && (row.card.is_done(ask) || is_back(row, ask))
    {
        return Ok(Kept::Done {
            card: Box::new(row.card.clone()),
            written: None,
        });
    }
    let rev = old.as_ref().map(|row| row.card.rev);
    if rev != ask.seen {
        let card = old.map(|row| Box::new(row.card));
        return Ok(Kept::Outdated { card });
    }
    if old.is_none() && batch.closed_at.is_some() {
        return Ok(Kept::Closed);
    }
    let entry = match &old {
        Some(row) => row.card.wanted(ask),
        None => ask.entry.clone(),
    };
    let ask = &BatchAsk {
        entry,
        ..ask.clone()
    };
    let beside = beside(conn, old.as_ref(), ask)?;
    let mut touched = Touched {
        by_batch: true,
        ..Touched::default()
    };
    let held = match settle(conn, &batch, old.as_ref(), ask, &mut touched)? {
        Ok(held) => held,
        Err(refused) => return Ok(refused),
    };
    write_card(conn, id, old.as_ref(), ask, &held, beside)?;
    let has_changed = !(touched.changed.is_empty() && touched.removed.is_empty());
    let written = has_changed.then(|| touched.finish(conn)).transpose()?;
    let card = find_card(conn, id, ask.no)?.ok_or(StoreError::NotFound)?;
    Ok(Kept::Done {
        card: Box::new(card.card),
        written: written.map(Box::new),
    })
}

/// O mesmo "Pôr de volta", que já entrou, e a resposta se perdeu? A `entry` dele é a de antes.
fn is_back(row: &CardRow, ask: &BatchAsk) -> bool {
    ask.as_it_was
        && row.back.is_some()
        && row.back == ask.seen
        && row.card.is_done(&BatchAsk {
            entry: row.card.entry.clone(),
            ..ask.clone()
        })
}

/// O que se guarda ao lado da carta, antes de mexer na linha dela.
fn beside(conn: &Connection, old: Option<&CardRow>, ask: &BatchAsk) -> Outcome<Beside> {
    let Some(old) = old else {
        return Ok(Beside::default());
    };
    let entry = ask.entry.as_ref();
    let (mut was, told) = old.card.after(ask, entry);
    let is_leaving = old.card.copies > 0 && ask.copies == 0;
    if is_leaving
        && let (Some(before), Some(entry), Some(own)) = (&old.card.entry, entry, &old.line)
    {
        was = follow(conn, own)?.map(|line| {
            let line = LineWas::of(&line, before);
            LineWas {
                entry: line.entry.changed(before, entry),
                ..line
            }
        });
    }
    let is_back = ask.as_it_was && old.card.was.is_some() && ask.copies > 0;
    Ok(Beside {
        was,
        told,
        back: is_back.then_some(old.card.rev),
    })
}

/// O que a leva passa a ter na coleção por esta carta.
#[derive(Default)]
struct Held {
    copies: u32,
    line: Option<CollectionCardId>,
    is_disturbed: bool,
}

/// Leva a coleção ao que o pedido diz. O erro é a resposta que não grava nada, e nada foi mexido
/// até ali.
///
/// A carta gravada fica sempre com as cópias do pedido. Se a coleção não as tem todas, ela fica
/// marcada, e tirá-las pergunta.
fn settle(
    conn: &Connection,
    batch: &Batch,
    old: Option<&CardRow>,
    ask: &BatchAsk,
    touched: &mut Touched,
) -> Outcome<Result<Held, Kept>> {
    let held = old.map_or(0, |row| row.card.copies);
    let more = ask.copies.saturating_sub(held);
    let before = old.and_then(|row| row.card.entry.as_ref());
    let is_moving = held > 0 && ask.copies > 0 && before != ask.entry.as_ref();
    let Some((row, own)) = old.and_then(|row| Some((row, row.line.as_ref()?))) else {
        let was = old.and_then(|row| row.card.was.as_ref());
        return place(conn, batch, ask, (more, was), touched);
    };
    let is_taking = ask.copies < held || is_moving;
    if !is_taking && more == 0 && ask.take_anyway.is_none() {
        return Ok(Ok(Held {
            copies: held,
            line: Some(own.clone()),
            is_disturbed: row.is_disturbed,
        }));
    }
    let Some(line) = follow(conn, own)? else {
        if ask.take_anyway != Some(LineSeen::Gone) {
            return Ok(Err(Kept::LineGone));
        }
        if more == 0 {
            // Não há o que tirar nem o que mudar.
            return Ok(Ok(Held {
                copies: ask.copies,
                line: (ask.copies > 0).then(|| own.clone()),
                is_disturbed: ask.copies > 0,
            }));
        }
        // As cópias já saíram: só entra o que o pedido tem a mais.
        let placed = place(conn, batch, ask, (more, None), touched)?;
        return Ok(placed.map(|new| Held {
            copies: ask.copies,
            is_disturbed: true,
            ..new
        }));
    };
    let is_doubtful = is_doubtful(conn, row, &line)?;
    let is_refused = match &ask.take_anyway {
        // O "sim" só serve para a linha que a pessoa viu, ainda que a dúvida tenha acabado.
        Some(LineSeen::Here { line: seen }) => **seen != line,
        Some(LineSeen::Gone) => true,
        None => is_taking && is_doubtful,
    };
    if is_refused {
        let line = Box::new(line);
        return Ok(Err(Kept::LineTouched { line }));
    }
    let place = ask.entry.as_ref().and_then(|entry| entry.location.as_ref());
    if is_moving && let Some(at) = place {
        let is_new_place = before.is_some_and(|before| before.location.as_ref() != Some(at));
        if is_new_place && !is_living_place(conn, at)? {
            return Ok(Err(Kept::PlaceLost));
        }
    }
    let there = Held {
        copies: held,
        line: Some(own.clone()),
        is_disturbed: is_doubtful,
    };
    adjust(conn, there, line, before, ask, touched).map(Ok)
}

/// Tira, muda e soma na linha em que estão as cópias da carta. Já se sabe que pode.
fn adjust(
    conn: &Connection,
    there: Held,
    line: CollectionCard,
    before: Option<&BatchEntry>,
    ask: &BatchAsk,
    touched: &mut Touched,
) -> Outcome<Held> {
    let less = there.copies.saturating_sub(ask.copies);
    let more = ask.copies.saturating_sub(there.copies);
    // Na linha em que falta, tira só o que há: nunca de outra parecida, nem das que a carta
    // continua tendo.
    let less = less.min(line.quantity.saturating_sub(ask.copies));
    let rest = line.quantity - less;
    if less > 0 {
        touched.set_quantity(conn, &line.id, rest)?;
    }
    let others = claimed(conn, &line.id)? - i64::from(there.copies);
    let stays = ask.copies.min(there.copies);
    let here = stays.min(rest);
    let from = line.id.clone();
    let mut to = from.clone();
    let mut is_disturbed = there.is_disturbed;
    if here > 0
        && let (Some(before), Some(after)) = (before, &ask.entry)
        && before != after
    {
        let line = CollectionCard {
            quantity: rest,
            ..line
        };
        if let Some(moved) = correct(conn, (&line, others), here, before, after, touched)? {
            to = moved;
        }
    }
    let is_moved = to != from;
    if is_moved {
        is_disturbed = here < stays;
    }
    // Com o "sim", pode ter saído cópia que outra carta da leva dizia ter.
    let own = if is_moved { 0 } else { here };
    let left = living(conn, &from)?.map_or(0, |line| line.quantity);
    if others > i64::from(left) - i64::from(own) {
        disturb(conn, &from)?;
    }
    if more > 0 {
        let now = read_card(conn, &to)?;
        let sum = now.quantity.checked_add(more);
        let sum = sum.ok_or_else(|| too_many(&now.name))?;
        touched.set_quantity(conn, &to, sum)?;
    }
    if ask.copies == 0 {
        return Ok(Held::default());
    }
    Ok(Held {
        copies: ask.copies,
        // Se a linha se juntou a outra, a anotação continua na de origem: desfazer a junção a
        // traz de volta com as cópias.
        line: if is_moved { Some(to) } else { there.line },
        is_disturbed,
    })
}

/// Põe as cópias que a carta ainda não tem. Com a linha de que elas saíram, voltam também a troca e
/// as etiquetas, se a carta é a mesma.
fn place(
    conn: &Connection,
    batch: &Batch,
    ask: &BatchAsk,
    (copies, was): (u32, Option<&LineWas>),
    touched: &mut Touched,
) -> Outcome<Result<Held, Kept>> {
    let Some(entry) = ask.entry.as_ref().filter(|_| copies > 0) else {
        return Ok(Ok(Held::default()));
    };
    let is_lost = match &entry.location {
        Some(location) => !is_living_place(conn, location)?,
        None => false,
    };
    // Sem o destino da leva, a que não diz o seu espera por ele. A fechada não ganha outro.
    let has_no_place = entry.location.is_none() && batch.is_place_lost && batch.closed_at.is_none();
    if is_lost || has_no_place {
        return Ok(Err(Kept::PlaceLost));
    }
    let print = entry.print.as_ref();
    let was = was.filter(|was| was.entry.is_same_card(entry));
    let line = Line {
        name: card_name(&entry.name)?,
        location: entry.location.clone(),
        printing_id: print.map(|print| print.id.clone()),
        // A linha que volta pode ser de uma impressão de que nunca se soube a carta.
        oracle_id: print
            .map(|print| card_id(conn, print))
            .transpose()?
            .filter(|id| !id.is_empty()),
        finish: entry.finish,
        condition: entry.condition,
        proxy: entry.proxy,
        for_trade: was.is_some_and(|was| was.for_trade),
        quantity: copies,
    };
    check_room(conn, &line)?;
    let (id, _) = touched.put(conn, &line)?;
    touched.changed(id.clone());
    if let Some(was) = was.filter(|was| !was.tags.is_empty()) {
        // A etiqueta apagada no meio não volta.
        let living = living_keys(conn)?;
        let put = was.tags.iter().filter(|key| living.contains(key));
        let edit = TagEdit {
            put: put.cloned().collect(),
            take: Vec::new(),
        };
        touched.edit_tags(conn, &id, &edit)?;
    }
    Ok(Ok(Held {
        copies,
        line: Some(id),
        is_disturbed: false,
    }))
}

/// Muda estas cópias da linha no que a correção mudou, e só nisso: o local, a condição e as
/// etiquetas são os que a linha tem agora. Devolve a linha em que ficaram, ou nada, se a pessoa
/// já a tinha corrigido na coleção.
///
/// `from` é a linha e quantas cópias dela as outras cartas de leva dizem ter.
fn correct(
    conn: &Connection,
    (from, others): (&CollectionCard, i64),
    copies: u32,
    before: &BatchEntry,
    after: &BatchEntry,
    touched: &mut Touched,
) -> Outcome<Option<CollectionCardId>> {
    let old = Line::of(from);
    let mut line = old.clone();
    let name = card_name(&after.name)?;
    // Outra carta: a edição que a pessoa escolheu na coleção era da errada. Se ela também já corrigiu
    // a carta lá, a edição de lá só sai por outra que o pedido traga.
    let is_new_card = !before.is_same_card(after);
    let is_other_card = is_new_card && !is_of_card(conn, &old, after)?;
    // A mesma carta com outro nome, como a "Golbez" e a Syr Konrad. O que a pessoa escreveu fica.
    let [was, own, new] = [&before.name, &old.name, &name].map(|name| normalize_name(name));
    let is_new_print = !before.is_same_print(after);
    let has_new_print = is_new_print && (after.print.is_some() || !is_new_card);
    // O nome da ficha de antes não serve à edição nova.
    let is_of_sheet = has_new_print && from.is_named_by_sheet();
    let is_renamed = !is_new_card && (is_of_sheet || was != new && was == own);
    if is_other_card || is_renamed {
        line.name = name;
    }
    if is_other_card || has_new_print {
        let print = after.print.as_ref();
        line.printing_id = print.map(|print| print.id.clone());
        line.oracle_id = print.map(|print| card_id(conn, print)).transpose()?;
    }
    if before.finish != after.finish {
        line.finish = after.finish;
    }
    if before.condition != after.condition {
        line.condition = after.condition;
    }
    if before.proxy != after.proxy {
        line.proxy = after.proxy;
    }
    if before.location != after.location {
        line.location.clone_from(&after.location);
    }
    if line == old {
        return Ok(None);
    }
    line.quantity = copies;
    let is_same = find_line(conn, &line)?.is_some_and(|id| id == from.id);
    // A linha inteira muda e guarda o id. As cópias de outra carta de leva não vão junto.
    let is_whole = copies == from.quantity && others <= 0;
    if is_same && !is_whole {
        // A linha é uma só: das cópias dos outros, só o nome da mesma impressão muda junto.
        line.oracle_id.clone_from(&old.oracle_id);
        if line.printing_id.is_none() || line.name == old.name {
            return Ok(None);
        }
    }
    if is_same || is_whole {
        if !is_same {
            check_room(conn, &line)?;
        }
        line.quantity = from.quantity;
        touched.write_lines(conn, vec![(from.clone(), line)])?;
        let now = follow(conn, &from.id)?.ok_or(StoreError::NotFound)?;
        return Ok(Some(now.id));
    }
    check_room(conn, &line)?;
    touched.set_quantity(conn, &from.id, from.quantity - copies)?;
    let (id, _) = touched.split(conn, &from.id, &line)?;
    Ok(Some(id))
}

/// A linha já é da carta deste pedido? Sem o id de uma das duas, só o nome diz.
fn is_of_card(conn: &Connection, line: &Line, entry: &BatchEntry) -> Outcome<bool> {
    let wanted = entry.print.as_ref().map(|print| card_id(conn, print));
    let wanted = wanted.transpose()?.filter(|id| !id.is_empty());
    let own = line.oracle_id.as_ref().filter(|id| !id.is_empty());
    Ok(match (own, wanted) {
        (Some(own), Some(wanted)) => *own == wanted,
        _ => normalize_name(&line.name) == normalize_name(&entry.name),
    })
}

/// A carta desta impressão. O que o aparelho sabe dela vale mais que o índice.
fn card_id(conn: &Connection, print: &BatchPrint) -> Outcome<String> {
    let known = card_of(conn, &print.id)?;
    Ok(known.unwrap_or_else(|| print.oracle_id.clone()))
}

/// A soma tem de caber: senão a leva diria ter cópias que não entraram.
fn check_room(conn: &Connection, line: &Line) -> Outcome<()> {
    let Some(twin) = find_line(conn, line)? else {
        return Ok(());
    };
    let sum = read_card(conn, &twin)?.quantity.checked_add(line.quantity);
    sum.map(drop).ok_or_else(|| too_many(&line.name))
}

fn is_living_place(conn: &Connection, id: &LocationId) -> Outcome<bool> {
    match check_location(conn, id) {
        Err(StoreError::NotFound) => Ok(false),
        found => found.map(|()| true),
    }
}

fn write_card(
    conn: &Connection,
    id: &BatchId,
    old: Option<&CardRow>,
    ask: &BatchAsk,
    held: &Held,
    beside: Beside,
) -> Outcome<()> {
    let mut entry = ask.entry.clone();
    let location = entry.as_mut().and_then(|entry| entry.location.take());
    let location = location.map(|location| location.0);
    let entry = entry.map(|entry| to_text(&StoredEntry { entry, beside }));
    let entry = entry.transpose()?;
    let auto = auto_after(old.map(|row| &row.card), ask);
    let auto = auto.map(|auto| {
        to_text(&BatchEntry {
            location: None,
            ..auto
        })
    });
    let auto = auto.transpose()?;
    conn.prepare_cached(
        "INSERT INTO scan_cards (batch_id, no, rev, step, name, reading, entry, location_id, auto,
           copies, line_id, is_disturbed)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
         ON CONFLICT (batch_id, no) DO UPDATE SET rev = excluded.rev, step = excluded.step,
           name = excluded.name, reading = excluded.reading, entry = excluded.entry,
           location_id = excluded.location_id, auto = excluded.auto,
           copies = excluded.copies,
           line_id = excluded.line_id, is_disturbed = excluded.is_disturbed",
    )
    .and_then(|mut insert| {
        insert.execute(params![
            id.0,
            ask.no,
            old.map_or(0, |row| row.card.rev) + 1,
            ask.step.code(),
            ask.name,
            to_text(&ask.reading).map_err(|error| {
                rusqlite::Error::ToSqlConversionFailure(error.to_string().into())
            })?,
            entry,
            location,
            auto,
            held.copies,
            held.line.as_ref().map(|line| &line.0),
            held.is_disturbed,
        ])
    })
    .map_err(failed)?;
    Ok(())
}

fn to_text<T: Serialize>(value: &T) -> Outcome<String> {
    serde_json::to_string(value).map_err(unreadable)
}

fn split_defaults(
    conn: &Connection,
    defaults: &BatchDefaults,
) -> Outcome<(Option<String>, String)> {
    let mut defaults = defaults.clone();
    let location = defaults.location.take();
    location
        .as_ref()
        .map_or(Ok(()), |location| check_location(conn, location))?;
    Ok((location.map(|location| location.0), to_text(&defaults)?))
}

fn open_id(conn: &Connection) -> Outcome<Option<BatchId>> {
    conn.prepare_cached("SELECT id FROM scan_batches WHERE closed_at IS NULL")
        .and_then(|mut select| {
            let id = |row: &Row<'_>| row.get(0).map(BatchId);
            select.query_row([], id).optional()
        })
        .map_err(failed)
}

fn the_batch(conn: &Connection, id: &BatchId) -> Outcome<Batch> {
    find_batch(conn, id)?.ok_or(StoreError::NotFound)
}

fn find_batch(conn: &Connection, id: &BatchId) -> Outcome<Option<Batch>> {
    let found = conn
        .prepare_cached(
            "SELECT b.opened_at, b.closed_at, b.location_id, b.defaults, l.deleted_at IS NOT NULL
             FROM scan_batches b LEFT JOIN locations l ON l.id = b.location_id
             WHERE b.id = ?1",
        )
        .and_then(|mut select| {
            let read = |row: &Row<'_>| {
                Ok(Batch {
                    id: id.clone(),
                    opened_at: row.get(0)?,
                    closed_at: row.get(1)?,
                    defaults: BatchDefaults {
                        location: row.get::<_, Option<String>>(2)?.map(LocationId),
                        ..json(row, 3)?
                    },
                    is_place_lost: row.get(4)?,
                })
            };
            select.query_row([&id.0], read).optional()
        });
    found.map_err(|error| in_batch(id, error))
}

fn read_batch(conn: &Connection, id: &BatchId) -> Outcome<BatchRead> {
    let batch = the_batch(conn, id)?;
    let (mut cards, mut gone) = (Vec::new(), Vec::new());
    conn.prepare_cached(&format!("{CARD} WHERE batch_id = ?1 ORDER BY no"))
        .and_then(|mut select| {
            for row in select.query_map([&id.0], card)? {
                let CardRow { card, line, .. } = row?;
                if let Some(line) = line
                    && last_of(conn, &line)?.is_none()
                {
                    gone.push(card.no);
                }
                cards.push(card);
            }
            Ok(())
        })
        .map_err(|error| in_batch(id, error))?;
    Ok(BatchRead { batch, cards, gone })
}

fn find_card(conn: &Connection, id: &BatchId, no: u32) -> Outcome<Option<CardRow>> {
    conn.prepare_cached(&format!("{CARD} WHERE batch_id = ?1 AND no = ?2"))
        .and_then(|mut select| select.query_row(params![id.0, no], card).optional())
        .map_err(|error| in_batch(id, error))
}

/// O erro ao ler a leva. Só o valor gravado que não se entende a faz ilegível: o que falha no
/// SQLite pode passar.
fn in_batch(id: &BatchId, error: rusqlite::Error) -> StoreError {
    use rusqlite::Error as E;
    match error {
        E::FromSqlConversionFailure(..)
        | E::IntegralValueOutOfRange(..)
        | E::InvalidColumnType(..)
        | E::Utf8Error(..) => StoreError::UnreadableBatch(id.clone()),
        other => failed(other),
    }
}

/// As colunas que [`card`] lê.
const CARD: &str = "SELECT no, rev, step, name, reading, entry, location_id, auto, copies, line_id,
    is_disturbed, checked_at FROM scan_cards";

fn card(row: &Row<'_>) -> rusqlite::Result<CardRow> {
    let step: String = row.get(2)?;
    let step = BatchStep::from_code(&step).ok_or_else(|| bad(2, format!("etapa {step}")))?;
    let stored: Option<StoredEntry> = maybe_json(row, 5)?;
    let (mut entry, beside) = stored.map_or_default(|stored| (Some(stored.entry), stored.beside));
    if let Some(entry) = &mut entry {
        entry.location = row.get::<_, Option<String>>(6)?.map(LocationId);
    }
    Ok(CardRow {
        card: BatchCard {
            no: row.get(0)?,
            rev: row.get(1)?,
            step,
            name: row.get(3)?,
            reading: json(row, 4)?,
            entry,
            copies: row.get(8)?,
            auto: maybe_json(row, 7)?,
            was: beside.was,
            told: beside.told,
            checked_at: row.get(11)?,
        },
        back: beside.back,
        line: row.get::<_, Option<String>>(9)?.map(CollectionCardId),
        is_disturbed: row.get(10)?,
    })
}

fn json<T: DeserializeOwned>(row: &Row<'_>, at: usize) -> rusqlite::Result<T> {
    let text: String = row.get(at)?;
    serde_json::from_str(&text).map_err(|error| bad(at, error.to_string()))
}

fn maybe_json<T: DeserializeOwned>(row: &Row<'_>, at: usize) -> rusqlite::Result<Option<T>> {
    let is_empty = row.get_ref(at)? == rusqlite::types::ValueRef::Null;
    if is_empty {
        Ok(None)
    } else {
        json(row, at).map(Some)
    }
}

fn bad(at: usize, reason: String) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(at, rusqlite::types::Type::Text, reason.into())
}
