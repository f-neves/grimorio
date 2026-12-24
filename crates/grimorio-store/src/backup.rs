//! A importação do backup do aplicativo antigo, que é o arquivo do banco dele inteiro.
//!
//! O arquivo é de fora, e não se confia nele: abre só para leitura, numa pasta à parte, e
//! nenhum SQL que venha dentro dele roda. As consultas são as daqui, com cada coluna pelo nome.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use grimorio_core::backup::{
    ATTEMPT_TAKEN, BackupAnswer, BackupEntered, BackupQuestion, LAST_VERSION, MOST_BYTES,
    SameContent,
};
use grimorio_core::collection::ImportId;
use grimorio_core::import::{
    Import, ImportChoice, ImportConfirmation, ImportContent, ImportDone, ImportLine, ImportOverlap,
    ImportTotals, MOST_NAMED, MOST_ROWS, RawCard, RawDeck, RawImport, RawLine, RawLocation,
    RawOwned, RawShared, RawTag, is_scryfall_id, scryfall_id, uuid,
};
use grimorio_core::storage::StoreError;
use grimorio_core::text::normalize_name;
use rusqlite::config::DbConfig;
use rusqlite::limits::Limit;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, ErrorCode, OptionalExtension, Row};

use crate::arrival::{Arrived, Arriving, BackupFolder};
use crate::enter::{self, Written, english, identity};
use crate::lines::NOW;
use crate::{Outcome, Store, failed, guard, sha256};

/// O começo do id, em `imports`, das linhas que são de um backup. Estas não vencem.
pub(crate) const PREFIX: &str = "backup:";
/// Mais linhas que isto, no catálogo de cartas que vai no arquivo, também não é coleção.
const MOST_CATALOG: u64 = 1_000_000;
/// O maior texto que se aceita num campo, em letras. Só as anotações dos decks podem ter
/// mais: delas só se conta se existem, e lê-se um pedaço.
pub(crate) const MOST_TEXT: usize = 10_000;
/// O maior tamanho das anotações de um deck, em bytes.
pub(crate) const MOST_NOTES: u32 = 1_000_000;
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
    backup: Import,
    /// A soma do conteúdo, que reconhece o mesmo arquivo depois.
    hash: String,
    /// A do conteúdo com as identidades que o catálogo do arquivo deu às linhas. É a ela que o
    /// usuário diz sim.
    identified: String,
}

/// O que se guarda em `imports` de cada backup: os totais, o que entrou, os nomes dos decks,
/// normalizados, e a [`identity`] das linhas da coleção.
type Record = (
    ImportTotals,
    ImportChoice,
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

    /// Lê o arquivo que chegou e diz o que há nele, sem gravar nada. O que foi lido fica à
    /// espera do `finish`.
    pub fn read_backup(&mut self) -> Outcome<ImportTotals> {
        let ready = self.ready()?;
        let totals = ready.backup.content.totals();
        self.backup = Some(Incoming::Read(ready));
        Ok(totals)
    }

    /// O arquivo lido, agora ou antes. Com um erro, é preciso começar de novo.
    fn ready(&mut self) -> Outcome<Box<Ready>> {
        match self.backup.take().ok_or_else(not_started)? {
            Incoming::Arriving { got, size, .. } if got < size => {
                Err(refused("o arquivo chegou cortado"))
            }
            Incoming::Arriving { head, size, .. } if head != HEADER || size < 512 => {
                Err(not_ours())
            }
            Incoming::Arriving { file, .. } => Ok(Box::new(read(&file.finish()?)?)),
            Incoming::Read(ready) => Ok(ready),
        }
    }

    /// Lê o arquivo que chegou e grava o que foi escolhido, ou nada. Se o banco já tem algo
    /// do que foi escolhido e a confirmação não é a deste arquivo, pergunta. A tentativa que já
    /// entrou não entra de novo.
    pub fn finish_backup(
        &mut self,
        attempt: &ImportId,
        choice: ImportChoice,
        confirmation: Option<&ImportConfirmation>,
    ) -> Outcome<BackupAnswer> {
        // Antes do arquivo: quem repete porque a resposta se perdeu já não o tem.
        let attempt = attempt_id(attempt)?;
        let before = self.attempt(&attempt)?;
        if let Some(before) = &before
            && self.backup.is_none()
        {
            return Ok(BackupAnswer::Already(before.entered()));
        }
        let ready = self.ready()?;
        if !ready.backup.has(choice) {
            self.backup = Some(Incoming::Read(ready));
            return Err(refused(if choice == ImportChoice::Decks {
                "o arquivo não tem decks"
            } else {
                "o arquivo não tem coleção"
            }));
        }
        if let Some(before) = before {
            // Os decks que entraram não dizem nada da coleção pedida agora, nem de outro arquivo.
            if before.content == ready.hash
                && before.choice() == Some(what_enters(&ready.backup, choice))
            {
                return Ok(BackupAnswer::Already(before.entered()));
            }
            self.backup = Some(Incoming::Read(ready));
            return Err(refused(ATTEMPT_TAKEN));
        }
        let (answer, waiting) = self.write(|tx| {
            if let Some(question) = ask(tx, &ready, choice, confirmation)? {
                return Ok((BackupAnswer::Ask(question), Some(ready)));
            }
            Ok((
                BackupAnswer::Done(enter(tx, *ready, choice, &attempt)?),
                None,
            ))
        })?;
        self.backup = waiting.map(Incoming::Read);
        Ok(answer)
    }

    /// Larga o arquivo que chegava ou que esperava a resposta.
    pub fn cancel_backup(&mut self) {
        self.backup = None;
    }

    /// Se esta tentativa entrou, seja qual for a hora que o aparelho marca.
    pub fn entered_backup(&self, attempt: &ImportId) -> Outcome<Option<BackupEntered>> {
        let before = self.attempt(&attempt_id(attempt)?)?;
        Ok(before.map(|before| before.entered()))
    }

    fn attempt(&self, attempt: &str) -> Outcome<Option<Attempt>> {
        let found: Option<(String, String, i64)> = self
            .conn
            .query_row(
                "SELECT id, lines, done_at FROM imports
                 WHERE substr(id, 1, length(?1)) = ?1 AND substr(id, -36) = ?2",
                [PREFIX, attempt],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(failed)?;
        Ok(found.map(|(id, record, at)| {
            let content = id[PREFIX.len()..].split(':').next().unwrap_or_default();
            Attempt {
                content: content.to_owned(),
                record: serde_json::from_str(&record).ok(),
                at,
            }
        }))
    }

    /// Quando entrou o último backup.
    pub fn last_backup(&self) -> Outcome<Option<i64>> {
        let sql = "SELECT MAX(done_at) FROM imports WHERE substr(id, 1, length(?1)) = ?1";
        let last = self.conn.query_row(sql, [PREFIX], |row| row.get(0));
        last.map_err(failed)
    }
}

/// Uma tentativa que entrou.
struct Attempt {
    /// A soma do conteúdo que ela trouxe.
    content: String,
    record: Option<Record>,
    at: i64,
}

impl Attempt {
    fn choice(&self) -> Option<ImportChoice> {
        self.record.as_ref().map(|record| record.1)
    }

    fn entered(&self) -> BackupEntered {
        BackupEntered {
            at: self.at,
            totals: self.record.as_ref().map(|record| record.0),
        }
    }
}

/// O uuid da tentativa, em minúsculas. É o fim do id dela em `imports`.
fn attempt_id(attempt: &ImportId) -> Outcome<String> {
    uuid(&attempt.0).ok_or_else(|| refused("tentativa sem identificador"))
}

fn swept(folder: BackupFolder) -> Outcome<BackupFolder> {
    folder.sweep().map(|()| folder)
}

/// A pergunta a fazer antes de gravar, se o banco já tem algo do que foi escolhido.
fn ask(
    conn: &Connection,
    ready: &Ready,
    choice: ImportChoice,
    confirmation: Option<&ImportConfirmation>,
) -> Outcome<Option<BackupQuestion>> {
    if !guard::has_any(conn, choice)? {
        return Ok(None);
    }
    let right = guard::confirmation(conn, &ready.identified)?;
    if confirmation == Some(&right) {
        return Ok(None);
    }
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
        let mut overlap = ImportOverlap::default();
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
        confirmation: right,
    }))
}

/// O que da escolha há no arquivo: "tudo", num que só tem decks, são os decks.
fn what_enters(backup: &Import, choice: ImportChoice) -> ImportChoice {
    match (
        choice.has_decks() && backup.has(ImportChoice::Decks),
        choice.has_collection() && backup.has(ImportChoice::Collection),
    ) {
        (true, false) => ImportChoice::Decks,
        (false, true) => ImportChoice::Collection,
        _ => ImportChoice::Everything,
    }
}

fn enter(
    conn: &Connection,
    ready: Ready,
    choice: ImportChoice,
    attempt: &str,
) -> Outcome<ImportDone> {
    let entered = what_enters(&ready.backup, choice);
    let Written {
        summary,
        decks,
        lines,
        ..
    } = enter::write(conn, ready.backup, choice)?;
    let record: Record = (summary.totals(), entered, decks, lines);
    let text = serde_json::to_string(&record).map_err(unreadable)?;
    // O mesmo conteúdo pode entrar mais de uma vez: o id leva a tentativa no fim.
    let done_at = conn
        .query_row(
            &format!(
                "INSERT INTO imports (id, list, lines, done_at)
                 VALUES (?1, 0, ?2, {NOW}) RETURNING done_at"
            ),
            [format!("{PREFIX}{}:{attempt}", ready.hash), text],
            |row| row.get(0),
        )
        .map_err(failed)?;
    Ok(ImportDone { summary, done_at })
}

/// O conteúdo do arquivo e a soma dele. A soma do arquivo não serve: o aplicativo antigo
/// anota no próprio banco a hora de cada backup.
fn read(arrived: &Arrived) -> Outcome<Ready> {
    let file = open(arrived)?;
    let mut backup = read_rows(&file)?.read(|text| serde_json::from_str(text).ok());
    if !backup.has(ImportChoice::Everything) {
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
        if len as u64 > MOST_NAMED.into() {
            return Err(refused(reason));
        }
    }
    let hash = sha256(&serde_json::to_vec(content).map_err(unreadable)?);
    identify(&file, &mut backup.content)?;
    let lines = backup.content.lines();
    let ids: Vec<_> = lines
        .map(|l| (&l.printing, &l.oracle, &l.name, &l.english))
        .collect();
    let ids = serde_json::to_string(&ids).map_err(unreadable)?;
    let identified = sha256(format!("{hash}\n{ids}").as_bytes());
    Ok(Ready {
        backup,
        hash,
        identified,
    })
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
    for (name, always) in ALWAYS {
        let Some(table) = Table::find(&conn, name)? else {
            continue;
        };
        if !always.iter().all(|column| table.columns.contains(*column)) {
            return Err(not_ours());
        }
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

/// As colunas que cada tabela tem desde a primeira versão do aplicativo antigo que a criou, e
/// nenhuma depois tirou. Sem elas, o arquivo é de outro programa.
const ALWAYS: [(&str, &[&str]); 6] = [
    ("decks", &["id", "name", "format", "notes", "created_at"]),
    (
        "deck_cards",
        &[
            "id",
            "deck_id",
            "name",
            "scryfall_id",
            "quantity",
            "sideboard",
        ],
    ),
    (
        "collection",
        &[
            "id",
            "name",
            "english_name",
            "match_key",
            "scryfall_id",
            "set_code",
            "quantity",
        ],
    ),
    ("locations", &["id", "name", "created_at"]),
    ("custom_tags", &["id", "key", "label", "color"]),
    ("multi_deck", &["match_key", "real_qty"]),
];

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

fn read_rows(file: &Connection) -> Outcome<RawImport> {
    let mut raw = RawImport::default();
    let ours = [
        "decks",
        "deck_cards",
        "collection",
        "locations",
        "custom_tags",
        "multi_deck",
    ];
    if count(file, &ours)? > MOST_ROWS.into() {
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
                id: None,
                line: line(row),
                deck: row.number(10),
                zone: row.text(11),
                sideboard: row.number(12),
            });
        })?;
    }
    if let Some(table) = Table::find(file, "collection")? {
        // Com a tabela de locais, o texto é sobra de antes dela: apagar o local não o limpava.
        let has_places = Table::has(file, "locations")?;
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
                id: None,
                line: line(row),
                finish: row.text(10),
                condition: row.text(11),
                edition: row.text(12),
                location: row.number(13),
                location_name: row.text(14).filter(|_| !has_places),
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
fn read_small(file: &Connection, raw: &mut RawImport) -> Outcome<()> {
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
                id: None,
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
    oracle: Option<String>,
    name: String,
}

/// Procura no catálogo do próprio arquivo a impressão das linhas que só dizem coleção e
/// número, e de que carta é cada uma.
fn identify(file: &Connection, content: &mut ImportContent) -> Outcome<()> {
    // Sem um id que sirva, a impressão da linha se procura como a das que vieram sem ele.
    for line in content.lines_mut() {
        line.printing.take_if(|id| !is_scryfall_id(id));
    }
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
            // Vazia, juntaria cartas diferentes.
            let oracle = row.text(1).filter(|id| !id.trim().is_empty());
            let printing = row.text(0).as_deref().and_then(scryfall_id);
            // Sem a carta, a linha ainda diz qual é a impressão.
            let Some(name) = row
                .text(2)
                .filter(|_| oracle.is_some() || printing.is_some())
            else {
                return;
            };
            let name = normalize_name(&name);
            if let Some((id, oracle)) = printing.as_ref().zip(oracle.as_ref())
                && ids.contains(id)
            {
                by_id.entry(id.clone()).or_insert_with(|| oracle.clone());
            }
            if let Some(oracle) = &oracle
                && names.contains(&name)
            {
                let all = by_name.entry(name.clone()).or_default();
                all.insert(oracle.clone());
            }
            if let Some(edition) = row.text(3).map(|set| set.to_lowercase()).zip(row.text(4))
                && editions.contains(&edition)
            {
                let known = Known {
                    printing,
                    oracle,
                    name,
                };
                match by_edition.entry(edition) {
                    Entry::Vacant(free) => {
                        free.insert(known);
                    }
                    // Da mesma carta, uma linha completa a outra. De outra, a que não tem id que
                    // sirva perde o lugar.
                    Entry::Occupied(mut taken) => {
                        let taken = taken.get_mut();
                        if taken.name == known.name {
                            taken.printing = taken.printing.take().or(known.printing);
                            taken.oracle = taken.oracle.take().or(known.oracle);
                        } else if taken.printing.is_none() && known.printing.is_some() {
                            *taken = known;
                        }
                    }
                }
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
            .or(edition.and_then(|known| known.oracle.as_ref()))
            .or_else(|| only?.first())
            .cloned();
    }
    Ok(())
}

/// A coleção e o número da linha, se servem para achar a impressão.
fn edition(line: &ImportLine) -> Option<(String, String)> {
    let edition = line.edition.as_ref().filter(|_| !line.is_pending)?;
    Some((edition.set_code.clone(), edition.number.clone()?))
}

fn refused(reason: &'static str) -> StoreError {
    StoreError::Invalid(reason.into())
}

fn not_ours() -> StoreError {
    refused("o arquivo não é um backup do Grimório")
}

fn not_started() -> StoreError {
    StoreError::ArrivalLost
}

fn no_memory() -> StoreError {
    StoreError::Failed("sem memória para o backup".to_owned())
}

/// Erro ao ler o arquivo: a culpa é dele, menos na falta de memória ou de espaço e na falha do disco.
fn damaged(error: rusqlite::Error) -> StoreError {
    match error.sqlite_error_code() {
        Some(ErrorCode::OutOfMemory) => no_memory(),
        Some(ErrorCode::SystemIoFailure | ErrorCode::CannotOpen | ErrorCode::DiskFull) => {
            failed(error)
        }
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
            "CREATE TABLE decks (id, name, format, notes, created_at);
             CREATE TABLE deck_cards (id, deck_id, name, scryfall_id, quantity, sideboard);
             PRAGMA user_version = 3;",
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
