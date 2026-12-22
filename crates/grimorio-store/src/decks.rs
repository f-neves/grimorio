//! Casos de uso dos decks. O contrato de cada um está em
//! `grimorio_core::decks::DeckStore`.

use std::collections::{BTreeMap, BTreeSet};

use grimorio_core::card_meta::{Color, uses_color_identity};
use grimorio_core::csv::CardFinish;
use grimorio_core::deck_import::CardZone;
use grimorio_core::decks::{
    CardKey, CardsWritten, Deck, DeckCard, DeckCardId, DeckChange, DeckId, DeckSummary,
    DeckWritten, NewDeckCard, OverLimit, Printing, PrintingChange, group_cards, over_limit,
};
use grimorio_core::storage::StoreError;
use grimorio_core::text::normalize_name;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::Value;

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
            let mut touched = Touched::default();
            if let Some(printing) = &card.printing {
                touched.save_printing(tx, deck, printing)?;
            }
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
                let line = Line {
                    quantity,
                    ..Line::of(&card)
                };
                place(tx, &card.id, &line)?;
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
            rewrite(tx, edits.collect::<Outcome<_>>()?, Touched::default())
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
            rewrite(tx, edits.collect::<Outcome<_>>()?, Touched::default())
        })
    }

    pub fn set_card_printings(&mut self, changes: &[PrintingChange]) -> Outcome<CardsWritten> {
        let ids: BTreeSet<_> = changes.iter().map(|change| &change.card).collect();
        if ids.len() < changes.len() {
            return Err(StoreError::Invalid("duas edições para a mesma linha"));
        }
        self.write(|tx| {
            let mut touched = Touched::default();
            for change in changes {
                let deck = read_card(tx, &change.card)?.deck_id;
                touched.save_printing(tx, &deck, &change.printing)?;
            }
            let edits = changes.iter().map(|change| {
                let card = read_card(tx, &change.card)?;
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
            rewrite(tx, edits.collect::<Outcome<_>>()?, touched)
        })
    }

    pub fn replace_cards(&mut self, deck: &DeckId, cards: &[NewDeckCard]) -> Outcome<CardsWritten> {
        self.write(|tx| {
            summary(tx, deck)?;
            let mut touched = Touched::default();
            for printing in cards.iter().filter_map(|card| card.printing.as_ref()) {
                touched.save_printing(tx, deck, printing)?;
            }
            let current = deck_cards(tx, deck)?;
            for cited in cite(&current, cards)? {
                let (lines, gone) = cited.plan();
                for old in &gone {
                    remove(tx, &old.id)?;
                    touched.removed(old.id.clone());
                }
                for (old, line) in lines {
                    let (id, mut wrote) = match old {
                        Some(old) if Line::of(old) == line => (old.id.clone(), false),
                        Some(old) => {
                            place(tx, &old.id, &line)?;
                            (old.id.clone(), true)
                        }
                        None => (put(tx, deck, &line)?, true),
                    };
                    // Trocar a edição pela lista não perde as etiquetas da carta.
                    for old in &gone {
                        wrote |= merge_tags(tx, &old.id, &id)?;
                    }
                    if wrote {
                        touched.changed(id);
                    }
                }
            }
            touched.finish(tx)
        })
    }
}

/// Uma carta citada pela lista importada, numa zona.
struct Cited<'a> {
    /// As linhas da lista, na ordem dela.
    asked: Vec<Known<'a>>,
    /// As linhas que o deck já tem.
    old: Vec<Known<'a>>,
}

/// Uma linha da lista ou do deck, com o que se sabe da carta.
struct Known<'a> {
    line: Line,
    key: CardKey,
    printing: Option<&'a Printing>,
    /// A linha do deck, se for de lá.
    row: Option<&'a DeckCard>,
}

impl<'a> Known<'a> {
    fn new(line: Line, printing: Option<&'a Printing>, row: Option<&'a DeckCard>) -> Self {
        let key = line.key(printing);
        Self {
            line,
            key,
            printing,
            row,
        }
    }

    fn is_identified(&self) -> bool {
        self.line.printing_id.is_some()
    }
}

/// Reúne a lista por zona e carta, com o que o deck já tem de cada uma.
fn cite<'a>(current: &'a [DeckCard], cards: &'a [NewDeckCard]) -> Outcome<Vec<Cited<'a>>> {
    let mut all: BTreeMap<(usize, usize), Cited<'a>> = BTreeMap::new();
    for (place, zone) in ZONES.into_iter().enumerate() {
        let mut lines = Vec::new();
        for card in cards.iter().filter(|card| card.zone == zone) {
            lines.push(Known::new(Line::new(card)?, card.printing.as_ref(), None));
        }
        for row in current.iter().filter(|row| row.zone == zone) {
            lines.push(Known::new(Line::of(row), row.printing.as_ref(), Some(row)));
        }
        let keys: Vec<_> = lines.iter().map(|line| line.key.clone()).collect();
        for (line, group) in lines.into_iter().zip(group_cards(&keys)) {
            // A lista vem antes do deck: o grupo que ela não abriu fica de fora.
            if line.row.is_none() {
                let cited = all.entry((place, group)).or_insert_with(|| Cited {
                    asked: Vec::new(),
                    old: Vec::new(),
                });
                cited.asked.push(line);
            } else if let Some(cited) = all.get_mut(&(place, group)) {
                cited.old.push(line);
            }
        }
    }
    Ok(all.into_values().collect())
}

const ZONES: [CardZone; 5] = [
    CardZone::Commander,
    CardZone::Companion,
    CardZone::Main,
    CardZone::Side,
    CardZone::Maybe,
];

impl<'a> Cited<'a> {
    /// Como a carta fica: cada linha, com a do deck que ela reaproveita, e as do
    /// deck que saem.
    fn plan(&self) -> (Vec<(Option<&'a DeckCard>, Line)>, Vec<&'a DeckCard>) {
        let mut gone: Vec<&DeckCard> = self.old.iter().filter_map(|old| old.row).collect();
        let mut kept = Vec::new();
        let mut lines = self.lines_to_write();
        for line in &mut lines {
            let twin = gone.iter().position(|row| Line::of(row).is_same_line(line));
            let twin = twin.map(|at| gone.remove(at));
            if let Some(row) = twin {
                line.name.clone_from(&row.name);
            }
            kept.push(twin);
            if line.printing_id.is_none() {
                line.oracle_id = self.oracle_for(line);
            }
        }
        self.keep_names(&mut lines);
        // Se sai uma linha e entra uma, é a mesma carta física em outra edição.
        for proxy in [false, true] {
            let mut entering =
                (0..lines.len()).filter(|&at| kept[at].is_none() && lines[at].proxy == proxy);
            let mut leaving = (0..gone.len()).filter(|&at| gone[at].proxy == proxy);
            if let (Some(line), None, Some(row), None) = (
                entering.next(),
                entering.next(),
                leaving.next(),
                leaving.next(),
            ) {
                kept[line] = Some(gone.remove(row));
            }
        }
        (kept.into_iter().zip(lines).collect(), gone)
    }

    /// A carta de uma linha que segue sem edição. Fica anotada nela porque o nome
    /// pode deixar de bastar: a edição que o dizia talvez saia do deck agora.
    fn oracle_for(&self, line: &Line) -> Option<String> {
        let own = line.key(None);
        let known = || {
            let all = self.asked.iter().chain(&self.old);
            all.filter(|other| other.line.oracle_id.is_some())
        };
        let source = known().find(|other| other.key.shares_name(&own));
        source.or_else(|| known().next())?.line.oracle_id.clone()
    }

    /// O nome que a lista usa para uma carta sem edição tem de continuar em
    /// alguma linha. Sem ele, a mesma lista não acharia a carta da próxima vez.
    fn keep_names(&self, lines: &mut [Line]) {
        let all = || self.asked.iter().chain(&self.old);
        let mut wanted: Vec<&str> = Vec::new();
        for asked in self.asked.iter().filter(|asked| !asked.is_identified()) {
            wanted.push(&asked.line.name);
            let is_found = |lines: &[Line]| {
                wanted.iter().all(|name| {
                    lines.iter().any(|line| {
                        let same = all().find(|other| other.line.printing_id == line.printing_id);
                        let printing = same.and_then(|other| other.printing);
                        line.key(printing).has_name(name)
                    })
                })
            };
            if is_found(lines) {
                continue;
            }
            // De preferência o nome inteiro, com as duas faces.
            let names = all().filter(|other| {
                let own = CardKey::new(&other.line.name, None, None, None);
                own.has_name(&asked.line.name)
            });
            let Some(name) = names
                .map(|other| &other.line.name)
                .max_by_key(|name| name.len())
            else {
                continue;
            };
            for at in 0..lines.len() {
                if lines[at].printing_id.is_none() {
                    continue;
                }
                let before = std::mem::replace(&mut lines[at].name, name.clone());
                if is_found(lines) {
                    break;
                }
                lines[at].name = before;
            }
        }
    }

    /// As linhas da lista, com a edição das não identificadas resolvida e as
    /// idênticas somadas.
    fn wanted(&self) -> Vec<Line> {
        let mut all: Vec<Line> = Vec::new();
        for asked in &self.asked {
            let mut line = asked.line.clone();
            if !asked.is_identified()
                && let Some(source) = self.source_for(&line)
            {
                line = Line {
                    quantity: line.quantity,
                    proxy: line.proxy,
                    ..source
                };
            }
            match all.iter_mut().find(|other| other.is_same_line(&line)) {
                Some(other) => other.quantity = other.quantity.saturating_add(line.quantity),
                None => all.push(line),
            }
        }
        all
    }

    /// A edição e o acabamento de uma carta que a lista não identificou. Ela não
    /// apaga os dados da que já estava pronta: fica com a edição de uma linha do
    /// deck que a lista não cita, depois com a que a própria lista traz, e por
    /// último com qualquer uma do deck. Acabamento marcado na lista vale; sem
    /// marca, vem junto da edição, salvo se a lista também a traz marcada com ele.
    ///
    /// A escolha não depende do que a importação anterior da mesma lista mudou,
    /// para a segunda não mexer no deck.
    fn source_for(&self, line: &Line) -> Option<Line> {
        let has_mark = line.finish != CardFinish::Nonfoil;
        let listed = || self.asked.iter().filter(|other| other.is_identified());
        let ready = || self.old.iter().filter(|other| other.is_identified());
        let mine = |other: &&Known<'_>| other.line.proxy == line.proxy;
        // O acabamento que a lista marcou em outra linha destas não é o da comum.
        let is_taken = |finish: CardFinish| {
            finish != CardFinish::Nonfoil
                && self.asked.iter().any(|other| {
                    !other.is_identified() && mine(&other) && other.line.finish == finish
                })
        };
        let with_mark = |found: &Line| Line {
            finish: if has_mark || is_taken(found.finish) {
                line.finish
            } else {
                found.finish
            },
            ..found.clone()
        };
        let is_listed = |line: &Line| listed().any(|other| other.line.is_same_line(line));
        let is_free = |old: &&Known<'_>| {
            !is_listed(&old.line)
                && !is_listed(&with_mark(&old.line))
                && (has_mark || !is_taken(old.line.finish))
        };
        // O id desempata: a ordem das linhas muda de uma importação para a outra.
        let rank = |old: &&Known<'_>| {
            (
                old.line.finish != line.finish,
                !old.key.has_name(&line.name),
                old.line.printing_id.clone(),
            )
        };
        let source = ready()
            .filter(mine)
            .filter(is_free)
            .min_by_key(rank)
            .or_else(|| listed().find(mine))
            .or_else(|| listed().next())
            .or_else(|| ready().filter(mine).min_by_key(rank))
            .or_else(|| ready().min_by_key(rank))?;
        Some(with_mark(&source.line))
    }

    /// As linhas que a carta passa a ter. A quantidade da lista é o total. Ficam
    /// primeiro as cópias reais que já existem, depois as proxies que já
    /// existem, e só o que ainda faltar entra como cópia real. Se a lista marca
    /// proxy, vale o que ela diz.
    fn lines_to_write(&self) -> Vec<Line> {
        let mut lines = self.wanted();
        if lines.iter().any(|line| line.proxy) {
            return lines;
        }
        let old = || self.old.iter().map(|old| &old.line);
        let total: u64 = lines.iter().map(|line| u64::from(line.quantity)).sum();
        let real = old().filter(|old| !old.proxy);
        let real: u64 = real.map(|old| u64::from(old.quantity)).sum();
        let mut room = total.saturating_sub(real);
        let mut proxies = Vec::new();
        // As prontas antes das que só têm nome.
        let mut existing: Vec<_> = old().filter(|old| old.proxy).collect();
        existing.sort_by_key(|old| old.printing_id.is_none());
        for old in existing {
            let quantity = take(&mut room, old.quantity);
            proxies.push(Line {
                quantity,
                ..old.clone()
            });
        }
        // O que as proxies cobrem sai das cópias que seriam novas. Sempre há
        // novas bastantes, porque as reais que já existem ficam.
        let mut covered = proxies.iter().map(|line| u64::from(line.quantity)).sum();
        for line in lines.iter_mut().rev() {
            let twin = old().find(|old| old.is_same_line(line));
            let owned = twin.map_or(0, |old| old.quantity);
            line.quantity -= take(&mut covered, line.quantity.saturating_sub(owned));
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
#[derive(Debug, Clone, PartialEq, Eq)]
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
        printing.map_or(Ok(()), check_printing)?;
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

    fn key(&self, printing: Option<&Printing>) -> CardKey {
        CardKey::new(
            &self.name,
            self.printing_id.as_deref(),
            self.oracle_id.as_deref(),
            printing,
        )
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

/// Sem os dois ids, cartas diferentes passariam por uma só.
fn check_printing(printing: &Printing) -> Outcome<()> {
    if filled(&printing.id).is_none() || filled(&printing.oracle_id).is_none() {
        return Err(StoreError::Invalid("impressão sem id ou sem oracle_id"));
    }
    Ok(())
}

/// Linhas mexidas por uma gravação.
#[derive(Debug, Default)]
struct Touched {
    changed: Vec<DeckCardId>,
    removed: Vec<DeckCardId>,
    /// Impressões com dados novos, e o deck que a gravação mexe.
    printings: BTreeSet<(DeckId, String)>,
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

    fn save_printing(
        &mut self,
        conn: &Connection,
        deck: &DeckId,
        printing: &Printing,
    ) -> Outcome<()> {
        check_printing(printing)?;
        if save_printing(conn, printing).map_err(failed)? {
            self.printings.insert((deck.clone(), printing.id.clone()));
        }
        Ok(())
    }

    /// Relê o que mudou e confere o limite de cópias.
    fn finish(mut self, conn: &Connection) -> Outcome<CardsWritten> {
        for (deck, printing) in std::mem::take(&mut self.printings) {
            let ids: Vec<DeckCardId> = conn
                .prepare_cached(
                    "SELECT id FROM deck_cards
                     WHERE printing_id = ?1 AND deck_id = ?2 AND deleted_at IS NULL
                     ORDER BY added_at, rowid",
                )
                .and_then(|mut select| {
                    let id = |row: &Row<'_>| row.get(0).map(DeckCardId);
                    select.query_map([&printing, &deck.0], id)?.collect()
                })
                .map_err(failed)?;
            for id in ids {
                self.changed(id);
            }
        }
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
fn rewrite(
    conn: &Connection,
    edits: Vec<(DeckCard, Line)>,
    mut touched: Touched,
) -> Outcome<CardsWritten> {
    let edits: Vec<_> = edits
        .into_iter()
        .filter(|(card, line)| Line::of(card) != *line)
        .collect();
    for (card, _) in &edits {
        remove(conn, &card.id)?;
    }
    for (card, line) in edits {
        if let Some(twin) = find_line(conn, &card.deck_id, &line)? {
            add_quantity(conn, &twin, line.quantity)?;
            merge_tags(conn, &card.id, &twin)?;
            conn.prepare_cached("UPDATE deck_cards SET merged_into = ?2 WHERE id = ?1")
                .and_then(|mut update| update.execute([&card.id.0, &twin.0]))
                .map_err(failed)?;
            touched.changed(twin);
            touched.removed(card.id);
        } else {
            place(conn, &card.id, &line)?;
            touched.changed(card.id);
        }
    }
    touched.finish(conn)
}

/// Põe a linha como `line`, viva.
fn place(conn: &Connection, id: &DeckCardId, line: &Line) -> Outcome<()> {
    conn.prepare_cached(
        "UPDATE deck_cards SET zone = ?2, printing_id = ?3, oracle_id = ?4, name = ?5,
           name_norm = ?6, finish = ?7, proxy = ?8, quantity = ?9, deleted_at = NULL
         WHERE id = ?1",
    )
    .and_then(|mut update| {
        update.execute(params![
            id.0,
            line.zone.code(),
            line.printing_id,
            line.oracle_id,
            line.name,
            normalize_name(&line.name),
            line.finish.code(),
            line.proxy,
            line.quantity,
        ])
    })
    .map_err(failed)?;
    Ok(())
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

fn remove(conn: &Connection, id: &DeckCardId) -> Outcome<()> {
    conn.prepare_cached(&format!(
        "UPDATE deck_cards SET deleted_at = {NOW} WHERE id = ?1"
    ))
    .and_then(|mut update| update.execute([&id.0]))
    .map_err(failed)?;
    Ok(())
}

/// Junta em `to` as etiquetas postas à mão em `from`. Diz se `to` mudou. Sem
/// etiqueta nenhuma, vale a automática (`NULL`) se um dos lados a tinha.
fn merge_tags(conn: &Connection, from: &DeckCardId, to: &DeckCardId) -> Outcome<bool> {
    let read = |id: &DeckCardId| -> Outcome<Option<Vec<Value>>> {
        let text: Option<String> = conn
            .prepare_cached("SELECT tags FROM deck_cards WHERE id = ?1")
            .and_then(|mut select| select.query_row([&id.0], |row| row.get(0)))
            .map_err(failed)?;
        text.map(|text| serde_json::from_str(&text))
            .transpose()
            .map_err(|error| StoreError::Failed(error.to_string()))
    };
    let (extra, before) = (read(from)?, read(to)?);
    let automatic = extra.is_none() || before.is_none();
    let mut tags = before.clone().unwrap_or_default();
    for tag in extra.unwrap_or_default() {
        if !tags.contains(&tag) {
            tags.push(tag);
        }
    }
    let after = Some(tags).filter(|tags| !(automatic && tags.is_empty()));
    if before == after {
        return Ok(false);
    }
    let text = after.map(|tags| Value::from(tags).to_string());
    conn.prepare_cached("UPDATE deck_cards SET tags = ?2 WHERE id = ?1")
        .and_then(|mut update| update.execute(params![to.0, text]))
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
