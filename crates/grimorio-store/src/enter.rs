//! A gravação do que vem de fora, do backup ou da conta. Só acrescenta ao que há aqui.

use std::collections::{BTreeMap, BTreeSet};

use grimorio_core::collection::{CardRef, LocationId};
use grimorio_core::decks::DeckId;
use grimorio_core::import::{
    Import, ImportChoice, ImportContent, ImportDeck, ImportLine, ImportOwned, ImportPlace,
    ImportShared, ImportSummary, ImportTable, ImportedDeck, LeftOut, LeftOutReason, LostEdition,
    Remarks, is_scryfall_id,
};
use grimorio_core::text::normalize_name;
use rusqlite::{Connection, OptionalExtension, params};

use crate::lines::{NOW, UUID};
use crate::owners::Owners;
use crate::tags::{TagsIn, import_tags};
use crate::{Outcome, collection, decks, failed, sha256, usage};

/// A identidade de uma linha da coleção (ADR 0007), com o local pelo nome, encurtada para
/// guardar.
pub(crate) fn identity(content: &ImportContent, owned: &ImportOwned) -> String {
    let place = owned.location.map(|at| &content.locations[at].name);
    let line = &owned.line;
    let mut hash = sha256(
        format!(
            "{}\n{}\n{}\n{}\n{}\n{}",
            place.map_or_else(String::new, |name| normalize_name(name)),
            match &line.printing {
                Some(id) => id.clone(),
                None => format!("nome:{}", normalize_name(&line.name)),
            },
            owned.finish.code(),
            owned.condition.code(),
            line.proxy,
            owned.for_trade
        )
        .as_bytes(),
    );
    hash.truncate(16);
    hash
}

/// O que foi gravado.
pub(crate) struct Written {
    pub(crate) summary: ImportSummary,
    /// Os nomes dos decks, normalizados.
    pub(crate) decks: BTreeSet<String>,
    /// A [`identity`] das linhas da coleção.
    pub(crate) lines: BTreeSet<String>,
    pub(crate) origins: Origins,
}

/// O id daqui de cada linha da origem que entrou, pela tabela e pela chave dela lá. As que se
/// somaram têm o mesmo.
pub(crate) type Origins = BTreeMap<(ImportTable, String), String>;

fn note(origins: &mut Origins, table: ImportTable, from: Option<i64>, id: &str) {
    if let Some(from) = from {
        origins.insert((table, from.to_string()), id.to_owned());
    }
}

/// O nome por que o aplicativo antigo reconhecia a carta.
pub(crate) fn english(line: &ImportLine) -> String {
    normalize_name(line.english.as_ref().unwrap_or(&line.name))
}

pub(crate) fn write(
    conn: &Connection,
    mut import: Import,
    choice: ImportChoice,
) -> Outcome<Written> {
    // O que este aparelho sabe da impressão vale mais que a origem.
    let mut oracle = conn
        .prepare("SELECT oracle_id FROM printings WHERE id = ?1")
        .map_err(failed)?;
    for line in import.content.lines_mut() {
        // O id da impressão é a identidade da linha: o que não é um juntaria cartas diferentes.
        if line
            .printing
            .as_deref()
            .is_some_and(|id| !is_scryfall_id(id))
        {
            line.printing = None;
        }
        if let Some(id) = &line.printing {
            let known = oracle.query_row([id], |row| row.get(0)).optional();
            line.oracle = known.map_err(failed)?.or(line.oracle.take());
        }
    }
    // De tudo o que veio, também do que não entra.
    let cards = shared_names(&import.content);
    let (mut content, Remarks { left_out, notices }) = import.choose(choice);
    let mut summary = ImportSummary {
        left_out,
        notices,
        ..ImportSummary::default()
    };
    note_editions(&content, &mut summary);
    let mut origins = Origins::new();
    let tags = import_tags(conn, &content)?;
    summary.new_tags = tags.added;
    summary.loose_tags = tags.loose;
    note_tags(conn, &content, &tags, &mut origins)?;
    for line in content.lines_mut() {
        for key in line.tags.iter_mut().flatten() {
            if let Some(here) = tags.keys.get(key) {
                key.clone_from(&here.0);
            }
        }
    }
    let places = write_locations(conn, &content, &mut summary, &mut origins)?;
    write_decks(conn, &content, &mut summary, &mut origins)?;
    for owned in &content.collection {
        let place = owned.location.map(|at| &places[at]);
        let id = collection::import_line(conn, owned, place)?;
        note(
            &mut origins,
            ImportTable::Collection,
            owned.line.from,
            &id.0,
        );
        summary.collection_lines += 1;
        summary.collection_copies += u64::from(owned.line.quantity);
    }
    write_shared(conn, &content, &cards, &mut summary, &mut origins)?;
    let decks = content.decks.iter().map(|deck| normalize_name(&deck.name));
    let lines = content.collection.iter();
    let lines = lines.map(|owned| identity(&content, owned)).collect();
    Ok(Written {
        summary,
        decks: decks.collect(),
        lines,
        origins,
    })
}

/// Conta as linhas sem edição ou sem carta conhecida, e lista as que tinham coleção.
fn note_editions(content: &ImportContent, summary: &mut ImportSummary) {
    let mut note = |line: &ImportLine, place: &dyn Fn() -> ImportPlace| {
        if line.printing.is_some() {
            summary.notices.without_card += u32::from(line.oracle.is_none());
            return;
        }
        summary.notices.without_edition += 1;
        if let Some(edition) = &line.edition {
            summary.lost_editions.push(LostEdition {
                place: place(),
                name: line.name.clone(),
                set_code: edition.set_code.clone(),
                number: edition.number.clone(),
                quantity: line.quantity,
            });
        }
    };
    for deck in &content.decks {
        for (_, line) in &deck.cards {
            note(line, &|| ImportPlace::Deck(deck.name.clone()));
        }
    }
    for owned in &content.collection {
        note(&owned.line, &|| ImportPlace::Collection);
    }
}

/// O primeiro lugar livre no fim da ordem do usuário.
fn next_order(conn: &Connection, table: &str) -> Outcome<i64> {
    let sql =
        format!("SELECT COALESCE(MAX(sort_order), -1) + 1 FROM {table} WHERE deleted_at IS NULL");
    conn.query_row(&sql, [], |row| row.get(0)).map_err(failed)
}

fn write_locations(
    conn: &Connection,
    content: &ImportContent,
    summary: &mut ImportSummary,
    origins: &mut Origins,
) -> Outcome<Vec<LocationId>> {
    let mut places = Vec::with_capacity(content.locations.len());
    let mut order = next_order(conn, "locations")?;
    for place in &content.locations {
        let mut keep = |id: LocationId| {
            for from in &place.from {
                note(origins, ImportTable::Locations, Some(*from), &id.0);
            }
            places.push(id);
        };
        let id = match &place.into {
            Some(id) => Some(id.clone()),
            None => collection::named_location(conn, &place.name)?,
        };
        if let Some(id) = id {
            keep(id);
            continue;
        }
        let id = conn
            .prepare_cached(&format!(
                "INSERT INTO locations (id, name, name_norm, cover_id, sort_order, created_at)
                 VALUES ({UUID}, ?1, ?2, ?3, ?5, MIN(COALESCE(?4, {NOW}), {NOW}))
                 RETURNING id"
            ))
            .and_then(|mut insert| {
                let name = normalize_name(&place.name);
                let values = params![place.name, name, place.cover, place.created_at, order];
                insert.query_row(values, |row| row.get(0).map(LocationId))
            })
            .map_err(failed)?;
        keep(id);
        order += 1;
        summary.new_locations += 1;
    }
    Ok(places)
}

/// Os decks entram depois dos que já existem, na ordem que tinham entre si.
fn write_decks(
    conn: &Connection,
    content: &ImportContent,
    summary: &mut ImportSummary,
    origins: &mut Origins,
) -> Outcome<()> {
    let mut taken = decks::names(conn)?;
    // O número a tentar primeiro em cada nome: com muitos decks iguais, não se recomeça do 2.
    let mut numbers = BTreeMap::<String, u32>::new();
    // Dois decks de mesmo nome na origem continuam assim.
    let own = content.decks.iter().map(|deck| normalize_name(&deck.name));
    let own: BTreeSet<String> = own.collect();
    for (order, deck) in (next_order(conn, "decks")?..).zip(&content.decks) {
        let (id, name) = if let Some(id) = &deck.into {
            let name = conn
                .query_row("SELECT name FROM decks WHERE id = ?1", [&id.0], |row| {
                    row.get(0)
                })
                .map_err(failed)?;
            (id.clone(), name)
        } else {
            let mut name = deck.name.clone();
            if taken.contains(&normalize_name(&name)) {
                let number = numbers.entry(normalize_name(&name)).or_insert(2);
                loop {
                    name = format!("{} ({number})", deck.name);
                    *number += 1;
                    let other = normalize_name(&name);
                    if !own.contains(&other) && taken.insert(other) {
                        break;
                    }
                }
            }
            let id = insert_deck(conn, deck, &name, order)?;
            note(origins, ImportTable::Decks, deck.from, &id.0);
            (id, name)
        };
        let (mut lines, mut copies) = (0, 0);
        for (zone, line) in &deck.cards {
            let card = decks::import_line(conn, &id, *zone, line)?;
            note(origins, ImportTable::Cards, line.from, &card.0);
            lines += 1;
            copies += u64::from(line.quantity);
        }
        summary.decks.push(ImportedDeck {
            deck: id,
            renamed_from: (deck.into.is_none() && name != deck.name).then(|| deck.name.clone()),
            name,
            lines,
            copies,
        });
    }
    Ok(())
}

fn insert_deck(conn: &Connection, deck: &ImportDeck, name: &str, order: i64) -> Outcome<DeckId> {
    conn.prepare_cached(&format!(
        "INSERT INTO decks (id, name, format, cover_id, is_virtual, sort_order, created_at)
         VALUES ({UUID}, ?1, ?2, ?3, ?4, ?6, MIN(COALESCE(?5, {NOW}), {NOW}))
         RETURNING id"
    ))
    .and_then(|mut insert| {
        let values = params![
            name,
            deck.format,
            deck.cover,
            deck.is_virtual,
            deck.created_at,
            order
        ];
        insert.query_row(values, |row| row.get(0).map(DeckId))
    })
    .map_err(failed)
}

/// Anota de onde veio cada etiqueta. A que é igual a uma fixa não tem linha aqui.
fn note_tags(
    conn: &Connection,
    content: &ImportContent,
    tags: &TagsIn,
    origins: &mut Origins,
) -> Outcome<()> {
    let mut select = conn
        .prepare("SELECT id FROM custom_tags WHERE tag_key = ?1 AND deleted_at IS NULL")
        .map_err(failed)?;
    for tag in &content.tags {
        let id: Option<String> = select
            .query_row([&tags.keys[&tag.key].0], |row| row.get(0))
            .optional()
            .map_err(failed)?;
        if let Some(id) = id {
            note(origins, ImportTable::Tags, tag.from, &id);
        }
    }
    Ok(())
}

/// As cartas das linhas que a origem marca como usadas em vários decks. Ela só guarda o nome
/// normalizado: o de mostrar vem delas.
fn shared_names(content: &ImportContent) -> BTreeMap<String, CardRef> {
    let keys: BTreeSet<_> = content.shared.iter().map(|shared| &shared.key).collect();
    let mut cards = BTreeMap::<String, CardRef>::new();
    for line in content.lines() {
        let name = english(line);
        if !keys.contains(&name) {
            continue;
        }
        let card = cards.entry(name).or_insert_with(|| CardRef {
            name: line.english.clone().unwrap_or_else(|| line.name.clone()),
            oracle_id: None,
        });
        card.oracle_id = card.oracle_id.take().or_else(|| line.oracle.clone());
    }
    cards
}

fn write_shared(
    conn: &Connection,
    content: &ImportContent,
    cards: &BTreeMap<String, CardRef>,
    summary: &mut ImportSummary,
    origins: &mut Origins,
) -> Outcome<()> {
    let mut leave = |shared: &ImportShared, reason| {
        summary.left_out.push(LeftOut {
            place: ImportPlace::Shared,
            name: shared.key.clone(),
            quantity: Some(shared.quantity.into()),
            reason,
        });
    };
    let mut found = Vec::new();
    for shared in &content.shared {
        match cards.get(&shared.key) {
            Some(card) => found.push((shared, card.clone())),
            None => leave(shared, LeftOutReason::UnknownCard),
        }
    }
    let asked: Vec<CardRef> = found.iter().map(|(_, card)| card.clone()).collect();
    let owners = Owners::find(conn, &asked)?;
    let mut taken = usage::shared_cards(conn, &owners)?;
    for (shared, card) in found {
        if !taken.insert(owners.of(&card)) {
            leave(shared, LeftOutReason::AlreadyShared);
            continue;
        }
        let id = usage::insert_shared(conn, &owners.of(&card), &card.name, shared.quantity)?;
        if let Some(from) = &shared.from {
            origins.insert((ImportTable::Shared, from.clone()), id);
        }
        summary.shared += 1;
    }
    Ok(())
}
