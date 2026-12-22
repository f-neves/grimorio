//! Casos de uso dos decks. O contrato de cada um está em
//! `grimorio_core::decks::DeckStore`.

use std::collections::{BTreeMap, BTreeSet};

use grimorio_core::card_meta::{Color, uses_color_identity};
use grimorio_core::csv::CardFinish;
use grimorio_core::deck_import::CardZone;
use grimorio_core::decks::{
    CardKey, CardsWritten, Deck, DeckCard, DeckCardId, DeckChange, DeckId, DeckSummary,
    DeckWritten, NewDeckCard, OverLimit, PrintingChange, over_limit,
};
use grimorio_core::storage::StoreError;
use grimorio_core::text::normalize_name;
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::rows::{DECK_CARD, deck_card, save_printing};
use crate::{Outcome, Store, failed};

/// Agora, em milissegundos desde 1970.
const NOW: &str = "CAST(unixepoch('subsec') * 1000 AS INTEGER)";

/// Um uuid versão 4.
const UUID: &str = "(SELECT lower(substr(h, 1, 8) || '-' || substr(h, 9, 4) || '-4' ||
    substr(h, 14, 3) || '-' || substr('89AB', 1 + (random() & 3), 1) || substr(h, 18, 3) ||
    '-' || substr(h, 21)) FROM (SELECT hex(randomblob(16)) AS h))";

impl Store {
    pub fn list_decks(&self) -> Outcome<Vec<DeckSummary>> {
        summaries(&self.conn, None)
    }

    pub fn read_deck(&self, deck: &DeckId) -> Outcome<Deck> {
        Ok(Deck {
            summary: summary(&self.conn, deck)?,
            cards: deck_cards(&self.conn, deck)?,
        })
    }

    pub fn create_deck(&mut self, name: &str, format: Option<&str>) -> Outcome<DeckSummary> {
        let name = filled(name).ok_or(StoreError::Invalid("deck sem nome"))?;
        self.write(|tx| {
            let id = tx
                .query_row(
                    &format!(
                        "INSERT INTO decks (id, name, format, sort_order, created_at)
                         SELECT {UUID}, ?1, ?2, COALESCE(MIN(sort_order), 0) - 1, {NOW}
                         FROM decks WHERE deleted_at IS NULL
                         RETURNING id"
                    ),
                    params![name, format.and_then(filled)],
                    |row| row.get(0).map(DeckId),
                )
                .map_err(failed)?;
            summary(tx, &id)
        })
    }

    pub fn update_deck(&mut self, deck: &DeckId, change: &DeckChange) -> Outcome<DeckWritten> {
        self.write(|tx| {
            let set = |column: &str, value: &dyn rusqlite::ToSql| {
                let sql =
                    format!("UPDATE decks SET {column} = ?2 WHERE id = ?1 AND deleted_at IS NULL");
                tx.execute(&sql, params![deck.0, value]).map_err(failed)
            };
            match change {
                DeckChange::Name(name) => set(
                    "name",
                    &filled(name).ok_or(StoreError::Invalid("deck sem nome"))?,
                )?,
                DeckChange::Format(format) => set("format", &format.as_deref().and_then(filled))?,
                DeckChange::Cover(printing) => set("cover_id", printing)?,
                DeckChange::Virtual(is_virtual) => set("is_virtual", is_virtual)?,
            };
            let summary = summary(tx, deck)?;
            let over_limit = if matches!(change, DeckChange::Format(_)) {
                let cards = deck_cards(tx, deck)?;
                over_limit(summary.format.as_deref(), &cards, |_| true)
            } else {
                Vec::new()
            };
            Ok(DeckWritten {
                deck: summary,
                over_limit,
            })
        })
    }

    pub fn reorder_decks(&mut self, decks: &[DeckId]) -> Outcome<()> {
        self.write(|tx| {
            let mut rest: Vec<(DeckId, i64)> = {
                let mut statement = tx
                    .prepare_cached(
                        "SELECT id, sort_order FROM decks WHERE deleted_at IS NULL
                         ORDER BY sort_order, created_at DESC, id",
                    )
                    .map_err(failed)?;
                let rows = statement.query_map([], |row| Ok((DeckId(row.get(0)?), row.get(1)?)));
                rows.map_err(failed)?
                    .collect::<Result<_, _>>()
                    .map_err(failed)?
            };
            let mut ordered = Vec::with_capacity(rest.len());
            for deck in unique(decks) {
                let at = rest.iter().position(|(id, _)| id == deck);
                ordered.push(rest.remove(at.ok_or(StoreError::NotFound)?));
            }
            ordered.append(&mut rest);
            for (position, (id, current)) in (0..).zip(ordered) {
                // Só o que mudou de lugar vira gravação, e depois subida.
                if position != current {
                    tx.prepare_cached("UPDATE decks SET sort_order = ?2 WHERE id = ?1")
                        .and_then(|mut update| update.execute(params![id.0, position]))
                        .map_err(failed)?;
                }
            }
            Ok(())
        })
    }

    /// Marca só o deck: as cartas ficam escondidas por ele (ADR 0006).
    pub fn delete_deck(&mut self, deck: &DeckId) -> Outcome<()> {
        self.write(|tx| {
            let sql =
                format!("UPDATE decks SET deleted_at = {NOW} WHERE id = ?1 AND deleted_at IS NULL");
            match tx.execute(&sql, [&deck.0]).map_err(failed)? {
                0 => Err(StoreError::NotFound),
                _ => Ok(()),
            }
        })
    }

    pub fn add_card(&mut self, deck: &DeckId, card: &NewDeckCard) -> Outcome<CardsWritten> {
        let line = Line::new(card)?;
        self.write(|tx| {
            summary(tx, deck)?;
            if let Some(printing) = &card.printing {
                save_printing(tx, printing).map_err(failed)?;
            }
            let mut touched = Touched::default();
            touched.changed(put(tx, deck, &line)?);
            touched.finish(tx)
        })
    }

    pub fn set_card_quantity(&mut self, card: &DeckCardId, quantity: u32) -> Outcome<CardsWritten> {
        self.write(|tx| {
            let card = read_card(tx, card)?;
            let mut touched = Touched::default();
            if quantity == 0 {
                remove(tx, &card.id)?;
                touched.removed(card.id);
            } else {
                set_quantity(tx, &card.id, quantity)?;
                touched.changed(card.id);
            }
            touched.finish(tx)
        })
    }

    pub fn remove_cards(&mut self, cards: &[DeckCardId]) -> Outcome<CardsWritten> {
        self.write(|tx| {
            let mut touched = Touched::default();
            for id in unique(cards) {
                let card = read_card(tx, id)?;
                remove(tx, &card.id)?;
                touched.removed(card.id);
            }
            touched.finish(tx)
        })
    }

    pub fn clear_deck(&mut self, deck: &DeckId) -> Outcome<CardsWritten> {
        self.write(|tx| {
            summary(tx, deck)?;
            let mut touched = Touched::default();
            for card in deck_cards(tx, deck)? {
                remove(tx, &card.id)?;
                touched.removed(card.id);
            }
            touched.finish(tx)
        })
    }

    pub fn move_cards(&mut self, cards: &[DeckCardId], zone: CardZone) -> Outcome<CardsWritten> {
        self.write(|tx| {
            let edits = unique(cards).map(|id| {
                let card = read_card(tx, id)?;
                let line = Line {
                    zone,
                    ..Line::of(&card)
                };
                Ok((card, line))
            });
            rewrite(tx, edits.collect::<Outcome<_>>()?)
        })
    }

    pub fn set_cards_proxy(&mut self, cards: &[DeckCardId], proxy: bool) -> Outcome<CardsWritten> {
        self.write(|tx| {
            let edits = unique(cards).map(|id| {
                let card = read_card(tx, id)?;
                let line = Line {
                    proxy,
                    ..Line::of(&card)
                };
                Ok((card, line))
            });
            rewrite(tx, edits.collect::<Outcome<_>>()?)
        })
    }

    pub fn set_card_printings(&mut self, changes: &[PrintingChange]) -> Outcome<CardsWritten> {
        let ids: BTreeSet<_> = changes.iter().map(|change| &change.card).collect();
        if ids.len() < changes.len() {
            return Err(StoreError::Invalid("duas edições para a mesma linha"));
        }
        self.write(|tx| {
            let edits = changes.iter().map(|change| {
                let card = read_card(tx, &change.card)?;
                save_printing(tx, &change.printing).map_err(failed)?;
                let name = match &change.name {
                    Some(name) => filled(name).ok_or(StoreError::Invalid("carta sem nome"))?,
                    None => &card.name,
                };
                let line = Line {
                    name: name.to_owned(),
                    printing_id: Some(change.printing.id.clone()),
                    oracle_id: Some(change.printing.oracle_id.clone()),
                    finish: change.finish.unwrap_or(card.finish),
                    ..Line::of(&card)
                };
                Ok((card, line))
            });
            rewrite(tx, edits.collect::<Outcome<_>>()?)
        })
    }

    pub fn replace_cards(&mut self, deck: &DeckId, cards: &[NewDeckCard]) -> Outcome<CardsWritten> {
        self.write(|tx| {
            summary(tx, deck)?;
            let current = deck_cards(tx, deck)?;
            for printing in cards.iter().filter_map(|card| card.printing.as_ref()) {
                save_printing(tx, printing).map_err(failed)?;
            }
            // As linhas que a lista cita, na mesma zona, dão lugar às dela.
            let mut replaced = BTreeMap::new();
            let mut lines: Vec<Line> = Vec::new();
            for cited in cite(&current, cards)? {
                lines.extend(cited.lines_to_write());
                replaced.extend(cited.old.iter().map(|old| (old.id.clone(), *old)));
            }

            // Linha idêntica continua a mesma, só com a quantidade da lista.
            let mut kept = Vec::new();
            for line in &lines {
                let twin = replaced
                    .values()
                    .find(|old| Line::of(old).is_same_line(line));
                let twin = twin.map(|old| (old.id.clone(), old.quantity));
                if let Some((id, _)) = &twin {
                    replaced.remove(id);
                }
                kept.push(twin);
            }
            let mut touched = Touched::default();
            for id in replaced.keys() {
                remove(tx, id)?;
                touched.removed(id.clone());
            }
            let replaced: Vec<_> = replaced.values().map(|old| (old, old.key())).collect();
            for (line, kept) in lines.iter().zip(kept) {
                let (id, mut wrote) = match kept {
                    Some((id, quantity)) if quantity == line.quantity => (id, false),
                    Some((id, _)) => {
                        set_quantity(tx, &id, line.quantity)?;
                        (id, true)
                    }
                    None => (put(tx, deck, line)?, true),
                };
                // Trocar a edição pela lista não perde as etiquetas da carta.
                if !replaced.is_empty() {
                    let key = read_card(tx, &id)?.key();
                    let same = replaced
                        .iter()
                        .filter(|(old, other)| old.zone == line.zone && other.is_same(&key));
                    for (old, _) in same {
                        wrote |= merge_tags(tx, &old.id, &id)?;
                    }
                }
                if wrote {
                    touched.changed(id);
                }
            }
            touched.finish(tx)
        })
    }
}

/// Uma carta citada pela lista importada, numa zona.
struct Cited<'a> {
    /// As linhas da lista, com as idênticas somadas.
    lines: Vec<Line>,
    zone: CardZone,
    /// A carta, como cada linha da lista a escreveu.
    keys: Vec<CardKey>,
    /// As linhas que o deck já tem.
    old: Vec<&'a DeckCard>,
}

/// Reúne a lista por carta e zona, com o que o deck já tem de cada uma.
fn cite<'a>(current: &'a [DeckCard], cards: &[NewDeckCard]) -> Outcome<Vec<Cited<'a>>> {
    let mut unclaimed: Vec<_> = current.iter().map(|old| (old, old.key())).collect();
    let mut all: Vec<Cited<'a>> = Vec::new();
    for card in cards {
        let line = Line::new(card)?;
        let printing = card.printing.as_ref();
        let key = CardKey::new(
            &line.name,
            line.oracle_id.as_deref(),
            printing.map(|p| &*p.name),
        );
        let known = all.iter().position(|cited| {
            cited.zone == card.zone && cited.keys.iter().any(|other| other.is_same(&key))
        });
        let mut cited = match known {
            Some(at) => all.remove(at),
            None => Cited {
                lines: Vec::new(),
                zone: card.zone,
                keys: Vec::new(),
                old: Vec::new(),
            },
        };
        unclaimed.retain(|(old, other)| {
            let same = old.zone == card.zone && other.is_same(&key);
            if same {
                cited.old.push(old);
            }
            !same
        });
        cited.add(line);
        cited.keys.push(key);
        // Volta para o mesmo lugar: a ordem da lista é a das linhas novas.
        all.insert(known.unwrap_or(all.len()), cited);
    }
    Ok(all)
}

impl Cited<'_> {
    fn add(&mut self, mut line: Line) {
        // Carta que a lista não identificou não apaga os dados da que já estava
        // pronta: fica com a edição dela, de preferência a de uma cópia real.
        if line.printing_id.is_none() {
            let ready = self.old.iter().filter(|old| old.printing_id.is_some());
            if let Some(ready) = ready.min_by_key(|old| old.proxy != line.proxy) {
                line = Line {
                    quantity: line.quantity,
                    proxy: line.proxy,
                    ..Line::of(ready)
                };
            }
        }
        match self
            .lines
            .iter_mut()
            .find(|other| other.is_same_line(&line))
        {
            Some(other) => other.quantity = other.quantity.saturating_add(line.quantity),
            None => self.lines.push(line),
        }
    }

    /// As linhas que a carta passa a ter. A quantidade da lista é o total. Ficam
    /// primeiro as cópias reais que já existem, depois as proxies que já
    /// existem, e só o que ainda faltar entra como cópia real. Se a lista marca
    /// proxy, vale o que ela diz.
    fn lines_to_write(&self) -> Vec<Line> {
        let mut lines = self.lines.clone();
        if lines.iter().any(|line| line.proxy) {
            return lines;
        }
        let total: u64 = lines.iter().map(|line| u64::from(line.quantity)).sum();
        let real = self.old.iter().filter(|old| !old.proxy);
        let real: u64 = real.map(|old| u64::from(old.quantity)).sum();
        let mut room = total.saturating_sub(real);
        let mut proxies = Vec::new();
        for old in self.old.iter().filter(|old| old.proxy) {
            let quantity = take(&mut room, old.quantity);
            proxies.push(Line {
                quantity,
                ..Line::of(old)
            });
        }
        // O que as proxies cobrem sai primeiro das cópias que seriam novas.
        let mut covered = proxies.iter().map(|line| u64::from(line.quantity)).sum();
        for line in lines.iter_mut().rev() {
            let twin = self.old.iter().find(|old| Line::of(old).is_same_line(line));
            let owned = twin.map_or(0, |old| old.quantity);
            line.quantity -= take(&mut covered, line.quantity.saturating_sub(owned));
        }
        for line in lines.iter_mut().rev() {
            line.quantity -= take(&mut covered, line.quantity);
        }
        lines.extend(proxies);
        lines.retain(|line| line.quantity > 0);
        lines
    }
}

/// Tira de `from` até `wanted` cópias e diz quantas tirou.
fn take(from: &mut u64, wanted: u32) -> u32 {
    let taken = u32::try_from(*from).unwrap_or(u32::MAX).min(wanted);
    *from -= u64::from(taken);
    taken
}

/// O que identifica uma linha do deck (ADR 0007), com o que se grava nela.
#[derive(Debug, Clone)]
struct Line {
    name: String,
    zone: CardZone,
    printing_id: Option<String>,
    oracle_id: Option<String>,
    finish: CardFinish,
    proxy: bool,
    quantity: u32,
}

impl Line {
    fn new(card: &NewDeckCard) -> Outcome<Self> {
        if card.quantity == 0 {
            return Err(StoreError::Invalid("carta com quantidade zero"));
        }
        let name = filled(&card.name).ok_or(StoreError::Invalid("carta sem nome"))?;
        let printing = card.printing.as_ref();
        Ok(Self {
            name: name.to_owned(),
            zone: card.zone,
            printing_id: printing.map(|p| p.id.clone()),
            oracle_id: printing.map(|p| p.oracle_id.clone()),
            finish: card.finish,
            proxy: card.proxy,
            quantity: card.quantity,
        })
    }

    fn of(card: &DeckCard) -> Self {
        Self {
            name: card.name.clone(),
            zone: card.zone,
            printing_id: card.printing_id.clone(),
            oracle_id: card.oracle_id.clone(),
            finish: card.finish,
            proxy: card.proxy,
            quantity: card.quantity,
        }
    }

    /// Chave da impressão, igual à do índice `deck_cards_identity`.
    fn printing_key(&self) -> String {
        match &self.printing_id {
            Some(id) => id.clone(),
            None => format!("nome:{}", normalize_name(&self.name)),
        }
    }

    fn is_same_line(&self, other: &Self) -> bool {
        self.zone == other.zone
            && self.finish == other.finish
            && self.proxy == other.proxy
            && self.printing_key() == other.printing_key()
    }
}

/// Linhas mexidas por uma gravação.
#[derive(Debug, Default)]
struct Touched {
    changed: Vec<DeckCardId>,
    removed: Vec<DeckCardId>,
}

impl Touched {
    fn changed(&mut self, id: DeckCardId) {
        if !self.changed.contains(&id) {
            self.changed.push(id);
        }
    }

    fn removed(&mut self, id: DeckCardId) {
        self.removed.push(id);
    }

    /// Relê o que mudou e confere o limite de cópias.
    fn finish(self, conn: &Connection) -> Outcome<CardsWritten> {
        let changed = self
            .changed
            .iter()
            .map(|id| read_card(conn, id))
            .collect::<Outcome<Vec<_>>>()?;
        let decks: BTreeSet<_> = changed.iter().map(|card| &card.deck_id).collect();
        let mut over: Vec<OverLimit> = Vec::new();
        for deck in decks {
            let format: Option<String> = conn
                .query_row("SELECT format FROM decks WHERE id = ?1", [&deck.0], |row| {
                    row.get(0)
                })
                .map_err(failed)?;
            let cards = deck_cards(conn, deck)?;
            over.extend(over_limit(format.as_deref(), &cards, |card| {
                self.changed.contains(&card.id)
            }));
        }
        Ok(CardsWritten {
            changed,
            removed: self.removed,
            over_limit: over,
        })
    }
}

/// Grava as linhas como ficaram e junta as que coincidirem. Todas saem do lugar
/// antes de a primeira entrar: trocar as edições de duas linhas entre si não as
/// mistura.
fn rewrite(conn: &Connection, edits: Vec<(DeckCard, Line)>) -> Outcome<CardsWritten> {
    let mut touched = Touched::default();
    let edits: Vec<_> = edits
        .into_iter()
        .filter(|(card, line)| {
            let old = Line::of(card);
            !old.is_same_line(line) || old.name != line.name || old.oracle_id != line.oracle_id
        })
        .collect();
    for (card, _) in &edits {
        remove(conn, &card.id)?;
    }
    for (card, line) in edits {
        if let Some(twin) = find_line(conn, &card.deck_id, &line)? {
            add_quantity(conn, &twin, line.quantity)?;
            merge_tags(conn, &card.id, &twin)?;
            touched.changed(twin);
            touched.removed(card.id);
            continue;
        }
        conn.prepare_cached(
            "UPDATE deck_cards SET zone = ?2, printing_id = ?3, oracle_id = ?4, name = ?5,
               name_norm = ?6, finish = ?7, proxy = ?8, deleted_at = NULL
             WHERE id = ?1",
        )
        .and_then(|mut update| {
            update.execute(params![
                card.id.0,
                line.zone.code(),
                line.printing_id,
                line.oracle_id,
                line.name,
                normalize_name(&line.name),
                line.finish.code(),
                line.proxy,
            ])
        })
        .map_err(failed)?;
        touched.changed(card.id);
    }
    touched.finish(conn)
}

/// Soma na linha idêntica ou cria uma.
fn put(conn: &Connection, deck: &DeckId, line: &Line) -> Outcome<DeckCardId> {
    if let Some(id) = find_line(conn, deck, line)? {
        add_quantity(conn, &id, line.quantity)?;
        return Ok(id);
    }
    conn.prepare_cached(&format!(
        "INSERT INTO deck_cards (id, deck_id, zone, printing_id, oracle_id, name,
           name_norm, finish, proxy, quantity, added_at)
         VALUES ({UUID}, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, {NOW})
         RETURNING id"
    ))
    .and_then(|mut insert| {
        insert.query_row(
            params![
                deck.0,
                line.zone.code(),
                line.printing_id,
                line.oracle_id,
                line.name,
                normalize_name(&line.name),
                line.finish.code(),
                line.proxy,
                line.quantity,
            ],
            |row| row.get(0).map(DeckCardId),
        )
    })
    .map_err(failed)
}

fn find_line(conn: &Connection, deck: &DeckId, line: &Line) -> Outcome<Option<DeckCardId>> {
    conn.prepare_cached(
        "SELECT id FROM deck_cards
         WHERE deck_id = ?1 AND zone = ?2
           AND COALESCE(printing_id, 'nome:' || name_norm) = ?3
           AND finish = ?4 AND proxy = ?5 AND deleted_at IS NULL",
    )
    .and_then(|mut select| {
        select
            .query_row(
                params![
                    deck.0,
                    line.zone.code(),
                    line.printing_key(),
                    line.finish.code(),
                    line.proxy
                ],
                |row| row.get(0).map(DeckCardId),
            )
            .optional()
    })
    .map_err(failed)
}

/// Soma sem passar do que cabe em 32 bits.
fn add_quantity(conn: &Connection, id: &DeckCardId, quantity: u32) -> Outcome<()> {
    conn.prepare_cached(
        "UPDATE deck_cards SET quantity = MIN(quantity + ?2, 4294967295) WHERE id = ?1",
    )
    .and_then(|mut update| update.execute(params![id.0, quantity]))
    .map_err(failed)?;
    Ok(())
}

fn set_quantity(conn: &Connection, id: &DeckCardId, quantity: u32) -> Outcome<()> {
    conn.prepare_cached("UPDATE deck_cards SET quantity = ?2 WHERE id = ?1")
        .and_then(|mut update| update.execute(params![id.0, quantity]))
        .map_err(failed)?;
    Ok(())
}

fn remove(conn: &Connection, id: &DeckCardId) -> Outcome<()> {
    conn.prepare_cached(&format!(
        "UPDATE deck_cards SET deleted_at = {NOW} WHERE id = ?1"
    ))
    .and_then(|mut update| update.execute([&id.0]))
    .map_err(failed)?;
    Ok(())
}

/// Junta em `to` as etiquetas postas à mão em `from`. Diz se `to` mudou.
fn merge_tags(conn: &Connection, from: &DeckCardId, to: &DeckCardId) -> Outcome<bool> {
    let read = |id: &DeckCardId| -> Outcome<Option<Vec<String>>> {
        let text: Option<String> = conn
            .prepare_cached("SELECT tags FROM deck_cards WHERE id = ?1")
            .and_then(|mut select| select.query_row([&id.0], |row| row.get(0)))
            .map_err(failed)?;
        text.map(|text| serde_json::from_str(&text))
            .transpose()
            .map_err(|error| StoreError::Failed(error.to_string()))
    };
    let Some(extra) = read(from)? else {
        return Ok(false);
    };
    let before = read(to)?;
    let mut tags = before.clone().unwrap_or_default();
    for tag in extra {
        if !tags.contains(&tag) {
            tags.push(tag);
        }
    }
    if before.as_ref() == Some(&tags) {
        return Ok(false);
    }
    let text = serde_json::Value::from(tags).to_string();
    conn.execute(
        "UPDATE deck_cards SET tags = ?2 WHERE id = ?1",
        params![to.0, text],
    )
    .map_err(failed)?;
    Ok(true)
}

/// Uma linha viva, de um deck vivo.
fn read_card(conn: &Connection, id: &DeckCardId) -> Outcome<DeckCard> {
    conn.prepare_cached(&format!(
        "{DECK_CARD} JOIN decks d ON d.id = c.deck_id
         WHERE c.id = ?1 AND c.deleted_at IS NULL AND d.deleted_at IS NULL"
    ))
    .and_then(|mut select| select.query_row([&id.0], deck_card))
    .map_err(failed)
}

fn deck_cards(conn: &Connection, deck: &DeckId) -> Outcome<Vec<DeckCard>> {
    conn.prepare_cached(&format!(
        "{DECK_CARD} WHERE c.deck_id = ?1 AND c.deleted_at IS NULL ORDER BY c.added_at, c.rowid"
    ))
    .and_then(|mut select| select.query_map([&deck.0], deck_card)?.collect())
    .map_err(failed)
}

fn summary(conn: &Connection, deck: &DeckId) -> Outcome<DeckSummary> {
    summaries(conn, Some(deck))?
        .pop()
        .ok_or(StoreError::NotFound)
}

/// Todos os decks vivos, ou só o pedido.
fn summaries(conn: &Connection, only: Option<&DeckId>) -> Outcome<Vec<DeckSummary>> {
    conn.prepare_cached(
        "SELECT d.id, d.name, d.format, d.is_virtual, d.cover_id,
                (SELECT c.printing_id
                 FROM deck_cards c LEFT JOIN printings p ON p.id = c.printing_id
                 WHERE c.deck_id = d.id AND c.zone = 'commander'
                   AND c.printing_id IS NOT NULL AND c.deleted_at IS NULL
                 ORDER BY p.mana_value DESC, c.added_at, c.rowid LIMIT 1),
                COALESCE(SUM(c.quantity), 0),
                COALESCE(GROUP_CONCAT(p.colors, ''), ''),
                COALESCE(GROUP_CONCAT(p.color_identity, ''), '')
         FROM decks d
         LEFT JOIN deck_cards c ON c.deck_id = d.id AND c.deleted_at IS NULL
         LEFT JOIN printings p ON p.id = c.printing_id
         WHERE d.deleted_at IS NULL AND (?1 IS NULL OR d.id = ?1)
         GROUP BY d.id
         ORDER BY d.sort_order, d.created_at DESC, d.id",
    )
    .and_then(|mut select| {
        select
            .query_map([only.map(|deck| &deck.0)], deck_summary)?
            .collect()
    })
    .map_err(failed)
}

fn deck_summary(row: &Row<'_>) -> rusqlite::Result<DeckSummary> {
    let format: Option<String> = row.get(2)?;
    let letters: String = row.get(if uses_color_identity(format.as_deref()) {
        8
    } else {
        7
    })?;
    Ok(DeckSummary {
        id: DeckId(row.get(0)?),
        name: row.get(1)?,
        is_virtual: row.get(3)?,
        cover: row.get(4)?,
        commander: row.get(5)?,
        card_count: row.get::<_, i64>(6)?.unsigned_abs(),
        colors: Color::ALL
            .into_iter()
            .filter(|color| letters.contains(color.letter()))
            .collect(),
        format,
    })
}

/// O texto sem espaços nas pontas, se sobrar algum.
fn filled(text: &str) -> Option<&str> {
    Some(text.trim()).filter(|text| !text.is_empty())
}

/// Cada id uma vez, na ordem em que veio.
fn unique<T: Ord>(ids: &[T]) -> impl Iterator<Item = &T> {
    let mut seen = BTreeSet::new();
    ids.iter().filter(move |id| seen.insert(*id))
}
