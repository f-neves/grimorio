//! A importação do backup do aplicativo antigo, que é o arquivo do banco dele inteiro.
//!
//! O arquivo é de fora, e não se confia nele: abre só para leitura, numa pasta à parte, e
//! nenhum SQL que venha dentro dele roda. As consultas são as daqui, com cada coluna pelo nome.

use std::collections::{BTreeMap, BTreeSet};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use grimorio_core::backup::{
    Backup, BackupAnswer, BackupChoice, BackupConfirmation, BackupContent, BackupImported,
    BackupLine, BackupOverlap, BackupOwned, BackupPlace, BackupQuestion, BackupShared,
    BackupSummary, BackupTotals, ImportedDeck, LAST_VERSION, LeftOut, LeftOutReason, LostEdition,
    MOST_BYTES, RawBackup, RawCard, RawDeck, RawLine, RawLocation, RawOwned, RawShared, RawTag,
    Remarks, SameContent,
};
use grimorio_core::collection::{CardRef, LocationId};
use grimorio_core::decks::DeckId;
use grimorio_core::storage::StoreError;
use grimorio_core::text::normalize_name;
use rusqlite::config::DbConfig;
use rusqlite::limits::Limit;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, ErrorCode, OptionalExtension, Row, params};

use crate::arrival::{Arrived, Arriving, BackupFolder};
use crate::lines::{NOW, UUID};
use crate::owners::Owners;
use crate::{Outcome, Store, collection, decks, failed, guard, sha256, usage};

/// O começo do id, em `imports`, das linhas que são de um backup. Estas não vencem.
pub(crate) const PREFIX: &str = "backup:";
/// Mais linhas que isto, somadas as tabelas do usuário, não é uma coleção.
const MOST_ROWS: u64 = 500_000;
/// O mesmo para o catálogo de cartas que vai no arquivo.
const MOST_CATALOG: u64 = 1_000_000;
/// E para decks, locais e etiquetas, cada um.
const MOST_NAMED: usize = 5_000;
/// O maior texto que se aceita num campo, em letras. Só as anotações dos decks podem ter
/// mais: delas só se conta se existem, e lê-se um pedaço.
const MOST_TEXT: usize = 10_000;
/// O maior tamanho das anotações de um deck, em bytes.
const MOST_NOTES: u32 = 1_000_000;
/// Bytes de um campo ou de uma linha, de qualquer tabela: um só entraria inteiro na memória.
const MOST_FIELD: i32 = 8_000_000;
/// Páginas do arquivo na memória, em KiB. É o padrão do SQLite, que o arquivo pode trocar.
const CACHE: i32 = 2_000;
const HEADER: &[u8] = b"SQLite format 3\0";
/// Onde o cabeçalho diz se o arquivo tem um diário à parte.
const JOURNAL: std::ops::Range<u32> = 18..20;

/// O arquivo, do `begin` até entrar.
#[derive(Debug)]
pub(crate) enum Incoming {
    Arriving {
        file: Arriving,
        /// O começo do arquivo, até o tamanho de [`HEADER`].
        head: Vec<u8>,
        got: u32,
        size: u32,
    },
    /// Já lido, à espera da resposta do usuário.
    Read(Box<Ready>),
}

#[derive(Debug)]
pub(crate) struct Ready {
    backup: Backup,
    /// A soma do conteúdo.
    hash: String,
}

/// O que se guarda em `imports` de cada backup: os totais, o que entrou, os nomes dos decks,
/// normalizados, e a [`identity`] das linhas da coleção.
type Record = (
    BackupTotals,
    BackupChoice,
    BTreeSet<String>,
    BTreeSet<String>,
);

impl Store {
    /// Liga a pasta onde o backup fica enquanto chega, e apaga dela o que uma queda deixou.
    /// Não falha: sem a pasta, só não se importa backup.
    #[must_use]
    pub fn with_backups(self, folder: BackupFolder) -> Self {
        Self {
            backups: swept(folder),
            ..self
        }
    }

    /// O mesmo, com o banco já em uso, para a pasta que abre depois dele. Se ela não abriu,
    /// quem for importar recebe o motivo.
    pub fn set_backups(&mut self, folder: Outcome<BackupFolder>) {
        self.backups = folder.and_then(swept);
    }

    pub fn has_backups(&self) -> bool {
        self.backups.is_ok()
    }

    /// Começa a receber um backup deste tamanho. O que chegava antes é largado.
    pub fn begin_backup(&mut self, bytes: u32) -> Outcome<()> {
        self.backup = None;
        if bytes == 0 {
            return Err(refused("o arquivo está vazio"));
        }
        if bytes > MOST_BYTES {
            return Err(refused("o arquivo passa de 500 MB"));
        }
        let folder = self.backups.as_ref().map_err(Clone::clone)?;
        self.backup = Some(Incoming::Arriving {
            file: folder.begin(bytes)?,
            head: Vec::new(),
            got: 0,
            size: bytes,
        });
        Ok(())
    }

    /// O pedaço seguinte, em base64, e em que byte do arquivo ele começa. Com um erro, é
    /// preciso começar de novo.
    pub fn append_backup(&mut self, at: u32, part: &str) -> Outcome<()> {
        let Some(Incoming::Arriving {
            mut file,
            mut head,
            got,
            size,
        }) = self.backup.take()
        else {
            return Err(not_started());
        };
        if at != got {
            return Err(refused("pedaço de backup fora do lugar"));
        }
        let mut part = STANDARD
            .decode(part)
            .map_err(|_| refused("pedaço que não é base64"))?;
        let end = u32::try_from(part.len())
            .ok()
            .and_then(|len| got.checked_add(len));
        let Some(end) = end.filter(|end| *end <= size) else {
            return Err(refused("o arquivo é maior que o anunciado"));
        };
        // O aplicativo antigo junta o diário ao arquivo antes de copiar, mas a marca de que
        // há diário fica. Com ela, o SQLite procuraria um ao lado do arquivo.
        for (at, byte) in (got..).zip(&mut part) {
            if at >= JOURNAL.end {
                break;
            }
            if JOURNAL.contains(&at) && *byte == 2 {
                *byte = 1;
            }
        }
        let missing = HEADER.len().saturating_sub(head.len());
        head.extend(part.iter().take(missing));
        file.write(got, &part)?;
        self.backup = Some(Incoming::Arriving {
            file,
            head,
            got: end,
            size,
        });
        Ok(())
    }

    /// Lê o arquivo que chegou e grava o que foi escolhido, ou nada. Se o banco já tem algo
    /// do que foi escolhido e a confirmação não é a deste arquivo, pergunta.
    pub fn finish_backup(
        &mut self,
        choice: BackupChoice,
        confirmation: Option<&BackupConfirmation>,
    ) -> Outcome<BackupAnswer> {
        let ready = match self.backup.take().ok_or_else(not_started)? {
            Incoming::Arriving { got, size, .. } if got < size => {
                return Err(refused("o arquivo chegou cortado"));
            }
            Incoming::Arriving { head, size, .. } if head != HEADER || size < 512 => {
                return Err(not_ours());
            }
            Incoming::Arriving { file, .. } => Box::new(read(&file.finish()?)?),
            Incoming::Read(ready) => ready,
        };
        if !ready.backup.has(choice) {
            self.backup = Some(Incoming::Read(ready));
            return Err(refused(if choice == BackupChoice::Decks {
                "o arquivo não tem decks"
            } else {
                "o arquivo não tem coleção"
            }));
        }
        let (answer, waiting) = self.write(|tx| {
            if let Some(question) = ask(tx, &ready, choice, confirmation)? {
                return Ok((BackupAnswer::Ask(question), Some(ready)));
            }
            Ok((BackupAnswer::Done(enter(tx, *ready, choice)?), None))
        })?;
        self.backup = waiting.map(Incoming::Read);
        Ok(answer)
    }

    /// Larga o arquivo que chegava ou que esperava a resposta.
    pub fn cancel_backup(&mut self) {
        self.backup = None;
    }

    /// Quando entrou o último backup.
    pub fn last_backup(&self) -> Outcome<Option<i64>> {
        let sql = "SELECT MAX(done_at) FROM imports WHERE substr(id, 1, length(?1)) = ?1";
        let last = self.conn.query_row(sql, [PREFIX], |row| row.get(0));
        last.map_err(failed)
    }
}

fn swept(folder: BackupFolder) -> Outcome<BackupFolder> {
    folder.sweep().map(|()| folder)
}

/// A pergunta a fazer antes de gravar, se o banco já tem algo do que foi escolhido.
fn ask(
    conn: &Connection,
    ready: &Ready,
    choice: BackupChoice,
    confirmation: Option<&BackupConfirmation>,
) -> Outcome<Option<BackupQuestion>> {
    let Some(confirmation) = guard::check(conn, choice, &ready.hash, confirmation)? else {
        return Ok(None);
    };
    let imports: Vec<(String, String, i64)> = conn
        .prepare(
            "SELECT id, lines, done_at FROM imports
             WHERE substr(id, 1, length(?1)) = ?1 ORDER BY done_at, rowid",
        )
        .and_then(|mut select| {
            let row = |row: &Row<'_>| Ok((row.get(0)?, row.get(1)?, row.get(2)?));
            select.query_map([PREFIX], row)?.collect()
        })
        .map_err(failed)?;
    let (mut last_at, mut last) = (None, None);
    let mut same_content: Option<SameContent> = None;
    let (mut decks, mut lines) = (BTreeSet::new(), BTreeSet::new());
    let mut is_readable = true;
    for (id, record, at) in imports {
        // O registro de outra versão do programa pode não se ler. A pergunta sai sem ele.
        let record: Option<Record> = serde_json::from_str(&record).ok();
        last_at = Some(at);
        last = record.as_ref().map(|record| record.0);
        let entered = record.as_ref().map(|record| record.1);
        if id[PREFIX.len()..].starts_with(&ready.hash) {
            let entered = match same_content {
                Some(before) => before.entered.zip(entered).map(|(a, b)| a.and(b)),
                None => entered,
            };
            same_content = Some(SameContent { at, entered });
        }
        if let Some((_, _, more_decks, more_lines)) = record {
            decks.extend(more_decks);
            lines.extend(more_lines);
        } else {
            is_readable = false;
        }
    }

    let content = &ready.backup.content;
    let came_before = || {
        let mut overlap = BackupOverlap::default();
        for deck in &content.decks {
            overlap.decks += u32::from(decks.contains(&normalize_name(&deck.name)));
        }
        for owned in &content.collection {
            if lines.contains(&identity(content, owned)) {
                overlap.add(owned);
            }
        }
        overlap
    };
    Ok(Some(BackupQuestion {
        last_at,
        last,
        new: content.totals(),
        same_content,
        came_before: is_readable.then(came_before),
        is_here: guard::overlap(conn, content)?,
        confirmation,
    }))
}

fn enter(conn: &Connection, ready: Ready, choice: BackupChoice) -> Outcome<BackupImported> {
    let entered = match (
        choice.has_decks() && ready.backup.has(BackupChoice::Decks),
        choice.has_collection() && ready.backup.has(BackupChoice::Collection),
    ) {
        (true, false) => BackupChoice::Decks,
        (false, true) => BackupChoice::Collection,
        _ => BackupChoice::Everything,
    };
    let (summary, decks, lines) = write(conn, ready.backup, choice)?;
    let record: Record = (summary.totals(), entered, decks, lines);
    let text = serde_json::to_string(&record).map_err(unreadable)?;
    // O mesmo conteúdo pode entrar mais de uma vez: o id leva um sorteio no fim.
    let done_at = conn
        .query_row(
            &format!(
                "INSERT INTO imports (id, list, lines, done_at)
                 VALUES (?1 || {UUID}, 0, ?2, {NOW}) RETURNING done_at"
            ),
            [format!("{PREFIX}{}:", ready.hash), text],
            |row| row.get(0),
        )
        .map_err(failed)?;
    Ok(BackupImported { summary, done_at })
}

/// A identidade de uma linha da coleção (ADR 0007), com o local pelo nome, encurtada para
/// guardar.
fn identity(content: &BackupContent, owned: &BackupOwned) -> String {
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

/// O conteúdo do arquivo e a soma dele. A soma do arquivo não serve: o aplicativo antigo
/// anota no próprio banco a hora de cada backup.
fn read(arrived: &Arrived) -> Outcome<Ready> {
    let file = open(arrived)?;
    let mut backup = read_rows(&file)?.read(|text| serde_json::from_str(text).ok());
    if !backup.has(BackupChoice::Everything) {
        return Err(refused(
            "o arquivo não tem decks nem coleção. O backup feito no site só traz o catálogo de cartas",
        ));
    }
    let content = &backup.content;
    for (len, reason) in [
        (content.decks.len(), "o arquivo tem mais de 5 mil decks"),
        (
            content.locations.len(),
            "o arquivo tem mais de 5 mil locais",
        ),
        (content.tags.len(), "o arquivo tem mais de 5 mil etiquetas"),
    ] {
        if len > MOST_NAMED {
            return Err(refused(reason));
        }
    }
    let hash = sha256(&serde_json::to_vec(content).map_err(unreadable)?);
    identify(&file, &mut backup.content)?;
    Ok(Ready { backup, hash })
}

fn open(arrived: &Arrived) -> Outcome<Connection> {
    let conn = arrived.open()?;
    for (config, is_on) in [
        (DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true),
        (DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false),
        (DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, false),
        (DbConfig::SQLITE_DBCONFIG_ENABLE_VIEW, false),
    ] {
        conn.set_db_config(config, is_on).map_err(failed)?;
    }
    conn.set_limit(Limit::SQLITE_LIMIT_LENGTH, MOST_FIELD)
        .map_err(failed)?;
    // Senão a conferência avaliaria as condições escritas nas tabelas do arquivo.
    conn.pragma_update(None, "ignore_check_constraints", true)
        .map_err(failed)?;
    // A pasta do navegador só tem lugar para o arquivo.
    conn.pragma_update(None, "temp_store", "MEMORY")
        .map_err(failed)?;

    let version: u32 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(damaged)?;
    if version > LAST_VERSION {
        return Err(StoreError::Invalid(
            format!("o backup é da versão {version}, e este programa conhece até a {LAST_VERSION}")
                .into(),
        ));
    }
    // O cabeçalho do arquivo pode pedir um cache que não cabe na memória.
    conn.pragma_update(None, "cache_size", -CACHE)
        .map_err(damaged)?;
    // O aplicativo antigo nunca criou visão nem tabela virtual. Antes de qualquer outra
    // leitura: as duas rodam o que vem escrito nelas. O `type` sozinho não basta: o SQLite
    // aceita "TABLE", e o `sql` dela pode ser o de uma tabela virtual.
    let has_foreign = conn
        .prepare(
            "SELECT 1 FROM sqlite_schema WHERE CASE type
               WHEN 'table' THEN substr(sql, 1, 13) IS NOT 'CREATE TABLE '
               WHEN 'trigger' THEN substr(sql, 1, 15) IS NOT 'CREATE TRIGGER '
               WHEN 'index' THEN sql IS NOT NULL AND substr(sql, 1, 13) IS NOT 'CREATE INDEX '
                                 AND substr(sql, 1, 20) IS NOT 'CREATE UNIQUE INDEX '
               ELSE 1 END",
        )
        .and_then(|mut select| select.exists([]))
        .map_err(damaged)?;
    let is_ours = version > 0 && !has_foreign;
    if !is_ours || !Table::has(&conn, "decks")? || !Table::has(&conn, "deck_cards")? {
        return Err(not_ours());
    }
    // Coluna calculada roda a conta escrita no arquivo, até na conferência.
    let has_computed = conn
        .prepare(
            "SELECT 1 FROM sqlite_schema AS s, pragma_table_xinfo(s.name) AS c
             WHERE s.type = 'table' AND c.hidden <> 0",
        )
        .and_then(|mut select| select.exists([]))
        .map_err(damaged)?;
    if has_computed {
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
        let columns = conn
            .prepare(&format!("PRAGMA table_info({name})"))
            .and_then(|mut select| select.query_map([], |row| row.get("name"))?.collect())
            .map_err(damaged)?;
        Ok(Some(Self {
            conn,
            name,
            columns,
        }))
    }

    /// Lê todas as linhas, na ordem em que foram criadas. A coluna que falta vem vazia.
    fn read(&self, columns: &[&str], each: &mut dyn FnMut(&Fields<'_, '_>)) -> Outcome<()> {
        let mut asked = String::new();
        for column in columns {
            if !asked.is_empty() {
                asked.push_str(", ");
            }
            asked.push_str(if !self.columns.contains(*column) {
                "NULL"
            } else if *column == "notes" {
                "substr(notes, 1, 1000)"
            } else {
                column
            });
        }
        if columns.contains(&"notes") && self.columns.contains("notes") {
            // O `octet_length` lê só o cabeçalho da linha.
            let sql = format!(
                "SELECT 1 FROM main.{} NOT INDEXED WHERE octet_length(notes) > {MOST_NOTES}",
                self.name
            );
            let is_long = self
                .conn
                .prepare(&sql)
                .and_then(|mut select| select.exists([]))
                .map_err(damaged)?;
            if is_long {
                return Err(refused("as anotações de um deck passam de 1 MB"));
            }
        }
        // Sem os índices do arquivo, que também podem trazer contas.
        let sql = format!(
            "SELECT {asked} FROM main.{} NOT INDEXED ORDER BY rowid",
            self.name
        );
        let mut select = self.conn.prepare(&sql).map_err(damaged)?;
        let mut rows = select.query([]).map_err(damaged)?;
        while let Some(row) = rows.next().map_err(damaged)? {
            for at in 0..columns.len() {
                let value = row.get_ref(at).map_err(damaged)?;
                if is_long(value) {
                    return Err(refused("o arquivo tem um texto com mais de 10 mil letras"));
                }
            }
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

fn is_long(value: ValueRef<'_>) -> bool {
    let Ok(bytes) = value.as_bytes() else {
        return false;
    };
    // O texto acentuado tem mais bytes que letras. O que não é texto conta em bytes.
    let letters = || {
        value
            .as_str()
            .map_or(bytes.len(), |text| text.chars().count())
    };
    bytes.len() > MOST_TEXT && letters() > MOST_TEXT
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

fn count(file: &Connection, tables: &[&'static str]) -> Outcome<u64> {
    let mut rows = 0;
    for name in tables {
        if let Some(table) = Table::find(file, name)? {
            rows += u64::from(table.count()?);
        }
    }
    Ok(rows)
}

fn read_rows(file: &Connection) -> Outcome<RawBackup> {
    let mut raw = RawBackup::default();
    let ours = [
        "decks",
        "deck_cards",
        "collection",
        "locations",
        "custom_tags",
        "multi_deck",
    ];
    if count(file, &ours)? > MOST_ROWS {
        return Err(refused("o arquivo tem mais de 500 mil linhas"));
    }
    if count(file, &["card_index", "printings"])? > MOST_CATALOG {
        return Err(refused(
            "o catálogo que vem no arquivo tem mais de 1 milhão de cartas",
        ));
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

/// O resumo, e as duas últimas partes de [`Record`].
type Written = (BackupSummary, BTreeSet<String>, BTreeSet<String>);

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
    let editions: BTreeSet<_> = content.lines().filter_map(edition).collect();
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
        let edition = edition(line).and_then(|at| by_edition.get(&at));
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

/// A coleção e o número da linha, se servem para achar a impressão.
fn edition(line: &BackupLine) -> Option<(String, String)> {
    let edition = line.edition.as_ref().filter(|_| !line.is_pending)?;
    Some((edition.set_code.clone(), edition.number.clone()?))
}

/// O nome por que o aplicativo antigo reconhecia a carta.
fn english(line: &BackupLine) -> String {
    normalize_name(line.english.as_ref().unwrap_or(&line.name))
}

fn write(conn: &Connection, mut backup: Backup, choice: BackupChoice) -> Outcome<Written> {
    // O que este aparelho sabe da impressão vale mais que o arquivo.
    let mut oracle = conn
        .prepare("SELECT oracle_id FROM printings WHERE id = ?1")
        .map_err(failed)?;
    for line in backup.content.lines_mut() {
        if let Some(id) = &line.printing {
            let known = oracle.query_row([id], |row| row.get(0)).optional();
            line.oracle = known.map_err(failed)?.or(line.oracle.take());
        }
    }
    // Do arquivo inteiro, também do que não entra.
    let cards = shared_names(&backup.content);
    let (content, Remarks { left_out, notices }) = backup.choose(choice);
    let mut summary = BackupSummary {
        left_out,
        notices,
        ..BackupSummary::default()
    };
    note_editions(&content, &mut summary);
    let places = write_locations(conn, &content, &mut summary)?;
    write_decks(conn, &content, &mut summary)?;
    for owned in &content.collection {
        let place = owned.location.map(|at| &places[at]);
        collection::import_line(conn, owned, place)?;
        summary.collection_lines += 1;
        summary.collection_copies += u64::from(owned.line.quantity);
    }
    write_tags(conn, &content, &mut summary)?;
    write_shared(conn, &content, &cards, &mut summary)?;
    let decks = content.decks.iter().map(|deck| normalize_name(&deck.name));
    let lines = content.collection.iter();
    let lines = lines.map(|owned| identity(&content, owned)).collect();
    Ok((summary, decks.collect(), lines))
}

/// Conta as linhas sem edição ou sem carta conhecida, e lista as que tinham coleção.
fn note_editions(content: &BackupContent, summary: &mut BackupSummary) {
    let mut note = |line: &BackupLine, place: &dyn Fn() -> BackupPlace| {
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
            note(line, &|| BackupPlace::Deck(deck.name.clone()));
        }
    }
    for owned in &content.collection {
        note(&owned.line, &|| BackupPlace::Collection);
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
    content: &BackupContent,
    summary: &mut BackupSummary,
) -> Outcome<Vec<LocationId>> {
    let mut places = Vec::with_capacity(content.locations.len());
    let mut order = next_order(conn, "locations")?;
    for place in &content.locations {
        if let Some(id) = collection::named_location(conn, &place.name)? {
            places.push(id);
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
        places.push(id);
        order += 1;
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
    let mut taken = decks::names(conn)?;
    // O número a tentar primeiro em cada nome: com muitos decks iguais, não se recomeça do 2.
    let mut numbers = BTreeMap::<String, u32>::new();
    // Dois decks de mesmo nome no arquivo continuam assim.
    let own = content.decks.iter().map(|deck| normalize_name(&deck.name));
    let own: BTreeSet<String> = own.collect();
    for (order, deck) in (next_order(conn, "decks")?..).zip(&content.decks) {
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
        let id = conn
            .prepare_cached(&format!(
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

/// As cartas das linhas que o arquivo marca como usadas em vários decks. Ele só guarda o nome
/// normalizado: o de mostrar vem delas.
fn shared_names(content: &BackupContent) -> BTreeMap<String, CardRef> {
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
    content: &BackupContent,
    cards: &BTreeMap<String, CardRef>,
    summary: &mut BackupSummary,
) -> Outcome<()> {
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

/// Erro ao ler o arquivo: a culpa é dele, menos na falta de memória e na falha do disco.
fn damaged(error: rusqlite::Error) -> StoreError {
    match error.sqlite_error_code() {
        Some(ErrorCode::OutOfMemory) => no_memory(),
        Some(ErrorCode::SystemIoFailure | ErrorCode::CannotOpen) => failed(error),
        Some(ErrorCode::TooBig) => refused("o arquivo tem um texto grande demais"),
        _ => refused("o arquivo está estragado"),
    }
}

#[expect(clippy::needless_pass_by_value, reason = "serve direto ao `map_err`")]
fn unreadable(error: serde_json::Error) -> StoreError {
    StoreError::Failed(error.to_string())
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use rusqlite::Connection;

    use super::{BackupFolder, CACHE, open};

    /// O cabeçalho guarda, no byte 48, quantas páginas o arquivo quer na memória.
    #[test]
    fn the_file_does_not_choose_the_cache() {
        let mut old = Connection::open_in_memory().unwrap();
        old.execute_batch(
            "CREATE TABLE decks (id); CREATE TABLE deck_cards (id); PRAGMA user_version = 3;",
        )
        .unwrap();
        let mut bytes = old.serialize("main").unwrap().to_vec();
        bytes[48..52].copy_from_slice(&1_000_000_000_u32.to_be_bytes());

        let path = std::env::temp_dir().join(format!("grimorio-cache-{}", std::process::id()));
        let mut file = BackupFolder::new(&path)
            .begin(bytes.len().try_into().unwrap())
            .unwrap();
        file.write(0, &bytes).unwrap();
        let arrived = file.finish().unwrap();
        let cache = |conn: &Connection| -> i32 {
            conn.query_row("PRAGMA cache_size", [], |row| row.get(0))
                .unwrap()
        };
        // Sem a nossa ordem, vale a do arquivo.
        assert_eq!(cache(&arrived.open().unwrap()), 1_000_000_000);
        assert_eq!(cache(&open(&arrived).unwrap()), -CACHE);
        drop(arrived);
        std::fs::remove_dir_all(path).unwrap();
    }
}
