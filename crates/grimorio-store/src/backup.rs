//! A importação do backup do aplicativo antigo, que é o arquivo do banco dele inteiro.
//!
//! O arquivo é de fora, e não se confia nele: abre só para leitura, na memória, e nenhum
//! SQL que venha dentro dele roda. As consultas são as daqui, com cada coluna pelo nome.

use std::collections::{BTreeMap, BTreeSet};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use grimorio_core::backup::{
    Backup, BackupContent, BackupImported, BackupPlace, BackupShared, BackupSummary, ImportedDeck,
    LAST_VERSION, LeftOut, LeftOutReason, MOST_BYTES, RawBackup, RawCard, RawDeck, RawLine,
    RawLocation, RawOwned, RawShared, RawTag,
};
use grimorio_core::collection::{CardRef, LocationId};
use grimorio_core::decks::DeckId;
use grimorio_core::storage::StoreError;
use grimorio_core::text::normalize_name;
use rusqlite::config::DbConfig;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, ErrorCode, OptionalExtension, Row, params};

use crate::lines::{NOW, UUID};
use crate::owners::Owners;
use crate::{Outcome, Store, collection, decks, failed, sha256, usage};

/// O começo do id, em `imports`, das linhas que são de um backup. Estas não vencem.
pub(crate) const PREFIX: &str = "backup:";
/// Mais linhas que isto, somadas as tabelas do usuário, não é uma coleção.
const MOST_ROWS: u64 = 500_000;
const HEADER: &[u8] = b"SQLite format 3\0";
/// Onde o cabeçalho diz se o arquivo tem um diário à parte.
const JOURNAL: std::ops::Range<usize> = 18..20;

/// O arquivo que está chegando.
#[derive(Debug)]
pub(crate) struct Incoming {
    bytes: Vec<u8>,
    size: usize,
}

impl Store {
    /// Começa a receber um backup deste tamanho. O que chegava antes é largado.
    pub fn begin_backup(&mut self, bytes: u32) -> Outcome<()> {
        self.backup = None;
        if bytes == 0 {
            return Err(refused("o arquivo está vazio"));
        }
        if bytes > MOST_BYTES {
            return Err(refused("o arquivo passa de 200 MB"));
        }
        let size = usize::try_from(bytes).map_err(|_| no_memory())?;
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(size).map_err(|_| no_memory())?;
        self.backup = Some(Incoming { bytes, size });
        Ok(())
    }

    /// O pedaço seguinte, em base64. Com um erro, é preciso começar de novo.
    pub fn append_backup(&mut self, part: &str) -> Outcome<()> {
        let mut incoming = self.backup.take().ok_or_else(not_started)?;
        let part = STANDARD
            .decode(part)
            .map_err(|_| refused("pedaço que não é base64"))?;
        if part.len() > incoming.size - incoming.bytes.len() {
            return Err(refused("o arquivo é maior que o anunciado"));
        }
        incoming.bytes.extend(part);
        self.backup = Some(incoming);
        Ok(())
    }

    /// Lê o arquivo que chegou e grava tudo, ou nada.
    pub fn finish_backup(&mut self) -> Outcome<BackupImported> {
        let incoming = self.backup.take().ok_or_else(not_started)?;
        if incoming.bytes.len() < incoming.size {
            return Err(refused("o arquivo chegou cortado"));
        }
        let (backup, hash) = read(incoming.bytes)?;
        self.write(|tx| {
            let id = format!("{PREFIX}{hash}");
            if let Some(before) = imported(tx, &id)? {
                return Ok(before);
            }
            let summary = write(tx, backup)?;
            let text = serde_json::to_string(&summary).map_err(unreadable)?;
            let done_at = tx
                .query_row(
                    &format!(
                        "INSERT INTO imports (id, list, lines, done_at) VALUES (?1, 0, ?2, {NOW})
                         RETURNING done_at"
                    ),
                    [&id, &text],
                    |row| row.get(0),
                )
                .map_err(failed)?;
            Ok(BackupImported {
                summary,
                done_at,
                is_repeated: false,
            })
        })
    }

    /// Quando entrou o último backup.
    pub fn last_backup(&self) -> Outcome<Option<i64>> {
        let sql = "SELECT MAX(done_at) FROM imports WHERE substr(id, 1, length(?1)) = ?1";
        let last = self.conn.query_row(sql, [PREFIX], |row| row.get(0));
        last.map_err(failed)
    }
}

fn imported(conn: &Connection, id: &str) -> Outcome<Option<BackupImported>> {
    let found: Option<(String, i64)> = conn
        .query_row(
            "SELECT lines, done_at FROM imports WHERE id = ?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(failed)?;
    let read = |(lines, done_at): (String, i64)| {
        Ok(BackupImported {
            summary: serde_json::from_str(&lines).map_err(unreadable)?,
            done_at,
            is_repeated: true,
        })
    };
    found.map(read).transpose()
}

/// O conteúdo do arquivo e a soma dele. A soma do arquivo não serve: o aplicativo antigo
/// anota no próprio banco a hora de cada backup.
fn read(bytes: Vec<u8>) -> Outcome<(Backup, String)> {
    let file = open(bytes)?;
    let mut backup = read_rows(&file)?.read(|text| serde_json::from_str(text).ok());
    if backup.content.is_empty() && backup.left_out.is_empty() {
        return Err(refused(
            "o arquivo não tem decks nem coleção. O backup feito no site só traz o catálogo de cartas",
        ));
    }
    let hash = sha256(&serde_json::to_vec(&backup.content).map_err(unreadable)?);
    identify(&file, &mut backup.content)?;
    Ok((backup, hash))
}

fn open(mut bytes: Vec<u8>) -> Outcome<Connection> {
    if !bytes.starts_with(HEADER) || bytes.len() < 512 {
        return Err(not_ours());
    }
    // O aplicativo antigo junta o diário ao arquivo antes de copiar, mas a marca de que há
    // diário fica, e na memória o SQLite recusa o arquivo com ela.
    if bytes[JOURNAL] == [2, 2] {
        bytes[JOURNAL].fill(1);
    }
    let mut conn = Connection::open_in_memory().map_err(failed)?;
    for (config, is_on) in [
        (DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true),
        (DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false),
        (DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, false),
        (DbConfig::SQLITE_DBCONFIG_ENABLE_VIEW, false),
    ] {
        conn.set_db_config(config, is_on).map_err(failed)?;
    }
    // Senão a conferência avaliaria as condições escritas nas tabelas do arquivo.
    conn.pragma_update(None, "ignore_check_constraints", true)
        .map_err(failed)?;
    conn.deserialize_read_exact("main", &*bytes, bytes.len(), true)
        .map_err(damaged)?;
    drop(bytes);

    let version: u32 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(damaged)?;
    if version > LAST_VERSION {
        return Err(StoreError::Invalid(
            format!("o backup é da versão {version}, e este programa conhece até a {LAST_VERSION}")
                .into(),
        ));
    }
    // O aplicativo antigo nunca criou visão nem tabela virtual. Antes de qualquer outra
    // leitura: as duas rodam o que vem escrito nelas.
    let has_foreign = conn
        .prepare(
            "SELECT 1 FROM sqlite_schema
             WHERE type = 'view' OR (type = 'table' AND sql NOT LIKE 'CREATE TABLE%')",
        )
        .and_then(|mut select| select.exists([]))
        .map_err(damaged)?;
    let is_ours = version > 0 && !has_foreign;
    if !is_ours || !Table::has(&conn, "decks")? || !Table::has(&conn, "deck_cards")? {
        return Err(not_ours());
    }
    let check: String = conn
        .query_row("PRAGMA quick_check(1)", [], |row| row.get(0))
        .map_err(damaged)?;
    if check == "ok" {
        Ok(conn)
    } else {
        Err(refused("o arquivo está estragado"))
    }
}

/// Uma tabela do arquivo e as colunas que ela tem.
struct Table<'a> {
    conn: &'a Connection,
    name: &'static str,
    columns: BTreeSet<String>,
}

impl<'a> Table<'a> {
    fn has(conn: &Connection, name: &str) -> Outcome<bool> {
        conn.prepare("SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = ?1")
            .and_then(|mut select| select.exists([name]))
            .map_err(damaged)
    }

    /// `None` se a versão do arquivo ainda não a tinha.
    fn find(conn: &'a Connection, name: &'static str) -> Outcome<Option<Self>> {
        if !Self::has(conn, name)? {
            return Ok(None);
        }
        let columns: Vec<(String, i64)> = conn
            .prepare(&format!("PRAGMA table_xinfo({name})"))
            .and_then(|mut select| {
                let column = |row: &Row<'_>| Ok((row.get("name")?, row.get("hidden")?));
                select.query_map([], column)?.collect()
            })
            .map_err(damaged)?;
        // Coluna calculada roda a conta escrita no arquivo.
        if columns.iter().any(|(_, hidden)| *hidden != 0) {
            return Err(not_ours());
        }
        Ok(Some(Self {
            conn,
            name,
            columns: columns.into_iter().map(|(name, _)| name).collect(),
        }))
    }

    /// Lê todas as linhas, na ordem em que foram criadas. A coluna que falta vem vazia.
    fn read(&self, columns: &[&str], each: &mut dyn FnMut(&Fields<'_, '_>)) -> Outcome<()> {
        let mut asked = String::new();
        for column in columns {
            if !asked.is_empty() {
                asked.push_str(", ");
            }
            asked.push_str(if self.columns.contains(*column) {
                column
            } else {
                "NULL"
            });
        }
        // Sem os índices do arquivo, que também podem trazer contas.
        let sql = format!(
            "SELECT {asked} FROM main.{} NOT INDEXED ORDER BY rowid",
            self.name
        );
        let mut select = self.conn.prepare(&sql).map_err(damaged)?;
        let mut rows = select.query([]).map_err(damaged)?;
        while let Some(row) = rows.next().map_err(damaged)? {
            each(&Fields(row));
        }
        Ok(())
    }

    fn count(&self) -> Outcome<u32> {
        let sql = format!("SELECT count(*) FROM main.{} NOT INDEXED", self.name);
        self.conn
            .query_row(&sql, [], |row| row.get(0))
            .map_err(damaged)
    }
}

/// Uma linha do arquivo. As tabelas antigas aceitam qualquer tipo em qualquer coluna: o que
/// não é do tipo esperado conta como vazio.
struct Fields<'a, 'b>(&'a Row<'b>);

impl Fields<'_, '_> {
    fn text(&self, column: usize) -> Option<String> {
        let value = self.0.get_ref(column).ok()?;
        value.as_str().ok().map(str::to_owned)
    }

    fn number(&self, column: usize) -> Option<i64> {
        match self.0.get_ref(column).ok()? {
            ValueRef::Integer(number) => Some(number),
            _ => None,
        }
    }
}

const LINE: [&str; 10] = [
    "name",
    "english_name",
    "quantity",
    "scryfall_id",
    "set_code",
    "collector_number",
    "proxy",
    "tags",
    "tags_src",
    "added_at",
];

/// As colunas de [`LINE`], que vêm primeiro.
fn line(row: &Fields<'_, '_>) -> RawLine {
    RawLine {
        name: row.text(0),
        english: row.text(1),
        quantity: row.number(2),
        printing: row.text(3),
        set_code: row.text(4),
        number: row.text(5),
        proxy: row.number(6),
        tags: row.text(7),
        tags_from: row.text(8),
        added_at: row.number(9),
    }
}

/// As colunas de [`LINE`] e depois `more`.
fn with_line(more: &[&'static str]) -> Vec<&'static str> {
    [&LINE[..], more].concat()
}

fn read_rows(file: &Connection) -> Outcome<RawBackup> {
    let mut raw = RawBackup::default();
    let mut rows = 0;
    for name in [
        "decks",
        "deck_cards",
        "collection",
        "locations",
        "custom_tags",
        "multi_deck",
    ] {
        if let Some(table) = Table::find(file, name)? {
            rows += u64::from(table.count()?);
        }
    }
    if rows > MOST_ROWS {
        return Err(refused("o arquivo tem mais de 500 mil linhas"));
    }
    if let Some(table) = Table::find(file, "decks")? {
        let columns = [
            "id",
            "name",
            "format",
            "notes",
            "cover_uri",
            "virtual",
            "sort_order",
            "created_at",
        ];
        table.read(&columns, &mut |row| {
            raw.decks.push(RawDeck {
                id: row.number(0),
                name: row.text(1),
                format: row.text(2),
                notes: row.text(3),
                cover: row.text(4),
                is_virtual: row.number(5),
                order: row.number(6),
                created_at: row.number(7),
            });
        })?;
    }
    if let Some(table) = Table::find(file, "deck_cards")? {
        table.read(&with_line(&["deck_id", "zone", "sideboard"]), &mut |row| {
            raw.cards.push(RawCard {
                line: line(row),
                deck: row.number(10),
                zone: row.text(11),
                sideboard: row.number(12),
            });
        })?;
    }
    if let Some(table) = Table::find(file, "collection")? {
        let more = &[
            "finish",
            "condition",
            "edition_status",
            "location_id",
            "location",
            "for_trade",
        ];
        table.read(&with_line(more), &mut |row| {
            raw.collection.push(RawOwned {
                line: line(row),
                finish: row.text(10),
                condition: row.text(11),
                edition: row.text(12),
                location: row.number(13),
                location_name: row.text(14),
                for_trade: row.number(15),
            });
        })?;
    }
    read_small(file, &mut raw)?;
    let count = |name| Table::find(file, name)?.map_or(Ok(0), |table| table.count());
    raw.wishlist = count("watchlist")?;
    raw.missing = count("missing_manual")?;
    raw.value_days = count("value_history")?;
    Ok(raw)
}

/// Os locais, as etiquetas do usuário e as cartas usadas em vários decks.
fn read_small(file: &Connection, raw: &mut RawBackup) -> Outcome<()> {
    if let Some(table) = Table::find(file, "locations")? {
        let columns = ["id", "name", "cover_uri", "sort_order", "created_at"];
        table.read(&columns, &mut |row| {
            raw.locations.push(RawLocation {
                id: row.number(0),
                name: row.text(1),
                cover: row.text(2),
                order: row.number(3),
                created_at: row.number(4),
            });
        })?;
    }
    if let Some(table) = Table::find(file, "custom_tags")? {
        table.read(&["key", "label", "color"], &mut |row| {
            raw.tags.push(RawTag {
                key: row.text(0),
                label: row.text(1),
                color: row.text(2),
            });
        })?;
    }
    if let Some(table) = Table::find(file, "multi_deck")? {
        table.read(&["match_key", "real_qty"], &mut |row| {
            raw.shared.push(RawShared {
                key: row.text(0),
                quantity: row.number(1),
            });
        })?;
    }
    Ok(())
}

/// Uma impressão do catálogo do arquivo.
struct Known {
    printing: Option<String>,
    oracle: String,
    name: String,
}

/// Procura no catálogo do próprio arquivo a impressão das linhas que só dizem coleção e
/// número, e de que carta é cada uma.
fn identify(file: &Connection, content: &mut BackupContent) -> Outcome<()> {
    let ids: BTreeSet<_> = content.lines().filter_map(|l| l.printing.clone()).collect();
    let editions: BTreeSet<_> = content.lines().filter_map(|l| l.edition.clone()).collect();
    let names: BTreeSet<_> = content.lines().map(english).collect();
    let mut by_id = BTreeMap::<String, String>::new();
    let mut by_edition = BTreeMap::<(String, String), Known>::new();
    let mut by_name = BTreeMap::<String, BTreeSet<String>>::new();
    // O índice de cartas primeiro: é o que o aplicativo antigo conferia mais.
    for (table, number) in [("card_index", "collector_number"), ("printings", "number")] {
        let Some(table) = Table::find(file, table)? else {
            continue;
        };
        let columns = [
            "scryfall_id",
            "oracle_id",
            "english_name",
            "set_code",
            number,
        ];
        table.read(&columns, &mut |row| {
            let (Some(oracle), Some(name)) = (row.text(1), row.text(2)) else {
                return;
            };
            let printing = row.text(0).map(|id| id.to_lowercase());
            let name = normalize_name(&name);
            if let Some(id) = printing.as_ref().filter(|id| ids.contains(*id)) {
                by_id.entry(id.clone()).or_insert_with(|| oracle.clone());
            }
            if names.contains(&name) {
                let all = by_name.entry(name.clone()).or_default();
                all.insert(oracle.clone());
            }
            if let Some(edition) = row.text(3).map(|set| set.to_lowercase()).zip(row.text(4))
                && editions.contains(&edition)
            {
                by_edition.entry(edition).or_insert(Known {
                    printing,
                    oracle,
                    name,
                });
            }
        })?;
    }
    for line in content.lines_mut() {
        let name = english(line);
        let edition = line.edition.as_ref().and_then(|at| by_edition.get(at));
        let edition = edition.filter(|known| known.name == name);
        if line.printing.is_none() {
            line.printing = edition.and_then(|known| known.printing.clone());
        }
        let Some(id) = &line.printing else {
            // Sem edição, a carta se reconhece só pelo nome, e o do aplicativo antigo era o
            // em inglês: "Raio" se perderia da Lightning Bolt dos decks.
            if let Some(english) = &line.english {
                line.name.clone_from(english);
            }
            continue;
        };
        let only = by_name.get(&name).filter(|all| all.len() == 1);
        line.oracle = by_id
            .get(id)
            .or(edition.map(|known| &known.oracle))
            .or_else(|| only?.first())
            .cloned();
    }
    Ok(())
}

/// O nome por que o aplicativo antigo reconhecia a carta.
fn english(line: &grimorio_core::backup::BackupLine) -> String {
    normalize_name(line.english.as_ref().unwrap_or(&line.name))
}

fn write(conn: &Connection, backup: Backup) -> Outcome<BackupSummary> {
    let Backup {
        mut content,
        left_out,
        notices,
    } = backup;
    let mut summary = BackupSummary {
        left_out,
        notices,
        ..BackupSummary::default()
    };
    // O que este aparelho sabe da impressão vale mais que o arquivo.
    let mut oracle = conn
        .prepare("SELECT oracle_id FROM printings WHERE id = ?1")
        .map_err(failed)?;
    for line in content.lines_mut() {
        let Some(id) = &line.printing else {
            summary.notices.without_edition += 1;
            continue;
        };
        let known = oracle.query_row([id], |row| row.get(0)).optional();
        line.oracle = known.map_err(failed)?.or(line.oracle.take());
        summary.notices.without_card += u32::from(line.oracle.is_none());
    }
    let places = write_locations(conn, &content, &mut summary)?;
    write_decks(conn, &content, &mut summary)?;
    for owned in &content.collection {
        let place = owned.location.map(|at| &places[at]);
        collection::import_line(conn, owned, place)?;
        summary.collection_lines += 1;
        summary.collection_copies += u64::from(owned.line.quantity);
    }
    write_tags(conn, &content, &mut summary)?;
    write_shared(conn, &content, &mut summary)?;
    Ok(summary)
}

fn write_locations(
    conn: &Connection,
    content: &BackupContent,
    summary: &mut BackupSummary,
) -> Outcome<Vec<LocationId>> {
    let mut places = Vec::with_capacity(content.locations.len());
    for place in &content.locations {
        if let Some(id) = collection::named_location(conn, &place.name)? {
            places.push(id);
            continue;
        }
        let id = conn
            .prepare_cached(&format!(
                "INSERT INTO locations (id, name, name_norm, cover_id, sort_order, created_at)
                 SELECT {UUID}, ?1, ?2, ?3, COALESCE(MAX(sort_order), -1) + 1,
                        MIN(COALESCE(?4, {NOW}), {NOW})
                 FROM locations WHERE deleted_at IS NULL
                 RETURNING id"
            ))
            .and_then(|mut insert| {
                let name = normalize_name(&place.name);
                let values = params![place.name, name, place.cover, place.created_at];
                insert.query_row(values, |row| row.get(0).map(LocationId))
            })
            .map_err(failed)?;
        places.push(id);
        summary.new_locations += 1;
    }
    Ok(places)
}

/// Os decks entram depois dos que já existem, na ordem que tinham entre si.
fn write_decks(
    conn: &Connection,
    content: &BackupContent,
    summary: &mut BackupSummary,
) -> Outcome<()> {
    let mut taken: BTreeSet<String> = conn
        .prepare("SELECT name FROM decks WHERE deleted_at IS NULL")
        .and_then(|mut select| select.query_map([], |row| row.get(0))?.collect())
        .map_err(failed)?;
    taken = taken.iter().map(|name| normalize_name(name)).collect();
    // Dois decks de mesmo nome no arquivo continuam assim.
    let own = content.decks.iter().map(|deck| normalize_name(&deck.name));
    let own: BTreeSet<String> = own.collect();
    for deck in &content.decks {
        let mut name = deck.name.clone();
        if taken.contains(&normalize_name(&name)) {
            let is_free = |name: &String| {
                let name = normalize_name(name);
                !taken.contains(&name) && !own.contains(&name)
            };
            let mut others = (2..).map(|number: u32| format!("{} ({number})", deck.name));
            name = others.find(is_free).unwrap_or(name);
            taken.insert(normalize_name(&name));
        }
        let id = conn
            .prepare_cached(&format!(
                "INSERT INTO decks (id, name, format, cover_id, is_virtual, sort_order, created_at)
                 SELECT {UUID}, ?1, ?2, ?3, ?4, COALESCE(MAX(sort_order), -1) + 1,
                        MIN(COALESCE(?5, {NOW}), {NOW})
                 FROM decks WHERE deleted_at IS NULL
                 RETURNING id"
            ))
            .and_then(|mut insert| {
                let values = params![
                    name,
                    deck.format,
                    deck.cover,
                    deck.is_virtual,
                    deck.created_at
                ];
                insert.query_row(values, |row| row.get(0).map(DeckId))
            })
            .map_err(failed)?;
        let (mut lines, mut copies) = (0, 0);
        for (zone, line) in &deck.cards {
            decks::import_line(conn, &id, *zone, line)?;
            lines += 1;
            copies += u64::from(line.quantity);
        }
        summary.decks.push(ImportedDeck {
            deck: id,
            renamed_from: (name != deck.name).then(|| deck.name.clone()),
            name,
            lines,
            copies,
        });
    }
    Ok(())
}

/// A etiqueta que já existe fica como está.
fn write_tags(
    conn: &Connection,
    content: &BackupContent,
    summary: &mut BackupSummary,
) -> Outcome<()> {
    let mut insert = conn
        .prepare(&format!(
            "INSERT INTO custom_tags (id, tag_key, label, color, created_at)
             SELECT {UUID}, ?1, ?2, ?3, {NOW}
             WHERE NOT EXISTS (SELECT 1 FROM custom_tags
                               WHERE tag_key = ?1 AND deleted_at IS NULL)"
        ))
        .map_err(failed)?;
    for tag in &content.tags {
        let added = insert.execute([&tag.key, &tag.label, &tag.color]);
        summary.new_tags += u32::from(added.map_err(failed)? > 0);
    }
    Ok(())
}

/// O arquivo só guarda o nome normalizado: o de mostrar vem das linhas dele.
fn write_shared(
    conn: &Connection,
    content: &BackupContent,
    summary: &mut BackupSummary,
) -> Outcome<()> {
    let mut cards = BTreeMap::<String, CardRef>::new();
    for line in content.lines() {
        let card = cards.entry(english(line)).or_insert_with(|| CardRef {
            name: line.english.clone().unwrap_or_else(|| line.name.clone()),
            oracle_id: None,
        });
        card.oracle_id = card.oracle_id.take().or_else(|| line.oracle.clone());
    }
    let mut leave = |shared: &BackupShared, reason| {
        summary.left_out.push(LeftOut {
            place: BackupPlace::Shared,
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
        usage::insert_shared(conn, &owners.of(&card), &card.name, shared.quantity)?;
        summary.shared += 1;
    }
    Ok(())
}

fn refused(reason: &'static str) -> StoreError {
    StoreError::Invalid(reason.into())
}

fn not_ours() -> StoreError {
    refused("o arquivo não é um backup do Grimório")
}

fn not_started() -> StoreError {
    refused("pedaço de backup sem começo")
}

fn no_memory() -> StoreError {
    StoreError::Failed("sem memória para o backup".to_owned())
}

/// Erro ao ler o arquivo: a culpa é dele, menos na falta de memória.
#[expect(
    clippy::needless_pass_by_value,
    reason = "serve direto ao `map_err`, como `failed`"
)]
fn damaged(error: rusqlite::Error) -> StoreError {
    if error.sqlite_error_code() == Some(ErrorCode::OutOfMemory) {
        no_memory()
    } else {
        refused("o arquivo está estragado")
    }
}

#[expect(clippy::needless_pass_by_value, reason = "serve direto ao `map_err`")]
fn unreadable(error: serde_json::Error) -> StoreError {
    StoreError::Failed(error.to_string())
}
