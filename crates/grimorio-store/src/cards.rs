//! O índice de nomes: todas as cartas de papel, num arquivo só de leitura que se baixa
//! pronto. Fica separado do banco do usuário, que não depende dele para nada.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, ErrorKind, Write};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use flate2::write::GzDecoder;
use grimorio_core::decks::Printing;
use grimorio_core::search::{IndexFile, IndexState, Listed};
use grimorio_core::storage::StoreError;
use grimorio_core::text::{fits_a_name, name_key, search_name, without_signs};
use rusqlite::{Connection, ErrorCode, ToSql};

use crate::folder::{CardFolder, PREFIX, SUFFIX};
use crate::known::{read, words};
use crate::{Outcome, Store, failed, sha256};

/// O formato que este programa lê, no `user_version` do arquivo. Quem o grava é o
/// `grimorio-index`.
pub(crate) const FORMAT: u32 = 1;
/// Com quantos dias o arquivo pede outro.
const OLD: u32 = 30;
/// Até esta data, a carta de duas faces do índice pode trazer as cores somadas das duas.
const ONE_FACE_SINCE: &str = "2027-01-01";
/// Arquivo maior que isto não é o índice, que tem cerca de 16 MB.
const MOST_BYTES: u32 = 64 * 1024 * 1024;
/// Memória para as páginas lidas, em KiB. Cabe a tabela dos nomes, que cada busca lê
/// inteira.
const CACHE: i64 = 8 * 1024;
const GZIP: [u8; 2] = [0x1f, 0x8b];

/// O índice deste aparelho.
#[derive(Debug)]
pub(crate) struct Cards {
    folder: CardFolder,
    current: Option<Current>,
    incoming: Option<Incoming>,
}

/// O arquivo em uso.
#[derive(Debug)]
struct Current {
    name: String,
    conn: Connection,
    updated_at: String,
    /// O arquivo gerado antes de 23/12/2026 não diz quais são as cartas de teste.
    has_playtest: bool,
}

/// O que está chegando. Serve também ao índice de impressões.
#[derive(Debug)]
pub(crate) struct Incoming {
    file: IndexFile,
    body: Body,
}

#[derive(Debug)]
enum Body {
    Empty,
    Gzip(Box<GzDecoder<Capped>>),
    /// O navegador já descomprimiu, porque o servidor disse que era `gzip`.
    Plain(Capped),
}

/// Bytes até um limite. O que passa dele é erro, antes de ocupar a memória: um pedaço
/// pequeno pode se abrir em centenas de megabytes.
#[derive(Debug)]
struct Capped {
    bytes: Vec<u8>,
    most: usize,
}

impl Write for Capped {
    fn write(&mut self, part: &[u8]) -> io::Result<usize> {
        if part.len() > self.most - self.bytes.len() {
            return Err(ErrorKind::FileTooLarge.into());
        }
        self.bytes.extend_from_slice(part);
        Ok(part.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Store {
    /// Liga o índice de nomes que está na pasta. Não falha: sem índice, a busca vai à
    /// rede.
    #[must_use]
    pub fn with_cards(self, folder: CardFolder) -> Self {
        Self {
            cards: Some(Cards::open(folder)),
            ..self
        }
    }

    /// A pasta do índice não abriu. O banco segue sem ele, e quem for mantê-lo em dia
    /// recebe o motivo em vez de baixar um arquivo que não teria onde ficar.
    #[must_use]
    pub fn without_cards(self, why: StoreError) -> Self {
        Self {
            cards_error: Some(why),
            ..self
        }
    }

    /// `None` se não há índice no aparelho.
    pub fn index_state(&self) -> Outcome<Option<IndexState>> {
        if let Some(why) = &self.cards_error {
            return Err(why.clone());
        }
        let current = self.cards.as_ref().and_then(|cards| cards.current.as_ref());
        current.map(Current::state).transpose()
    }

    /// Impressões do índice com todas as palavras de `text` no nome. Primeiro as que
    /// começam com ele, e entre elas as de nome mais curto.
    pub fn index_containing(&mut self, text: &str, limit: u32) -> Outcome<Vec<Printing>> {
        let found = self.ask_index(|index| index.containing(text, limit))?;
        Ok(found.unwrap_or_default())
    }

    /// Impressões do índice com este nome, inteiro ou numa face. Contam os sinais.
    pub fn index_named(&mut self, text: &str) -> Outcome<Vec<Printing>> {
        let found = self.ask_index(|index| index.named(text))?;
        Ok(found.unwrap_or_default())
    }

    /// Para cada nome, as impressões do índice que o têm, inteiro ou numa face. Não contam
    /// acento, caixa nem sinais, como em [`name_key`].
    pub fn index_by_names(&mut self, names: &[String]) -> Outcome<Vec<Vec<Listed>>> {
        let found = self.ask_index(|index| index.by_names(names))?;
        Ok(found.unwrap_or_else(|| vec![Vec::new(); names.len()]))
    }

    /// `None` sem índice.
    fn ask_index<T>(&mut self, ask: impl FnOnce(&Current) -> Outcome<T>) -> Outcome<Option<T>> {
        let Some(cards) = &mut self.cards else {
            return Ok(None);
        };
        let Some(current) = &cards.current else {
            return Ok(None);
        };
        let found = ask(current);
        if found.is_err() && is_broken(&current.conn) {
            // Sem ele, a próxima abertura baixa outro.
            cards.discard();
        }
        found.map(Some)
    }

    /// Começa a receber um arquivo. O que chegava antes é largado.
    pub fn begin_index(&mut self, file: &IndexFile) -> Outcome<()> {
        let cards = self.cards.as_mut().ok_or(StoreError::Unsupported)?;
        cards.incoming = Some(Incoming::new(file)?);
        Ok(())
    }

    /// O pedaço seguinte do arquivo, em base64.
    pub fn append_index(&mut self, part: &str) -> Outcome<()> {
        let cards = self.cards.as_mut().ok_or(StoreError::Unsupported)?;
        let incoming = cards.incoming.take().ok_or_else(not_started)?;
        cards.incoming = Some(incoming.append(part)?);
        Ok(())
    }

    /// Confere o arquivo que chegou, grava, passa a usá-lo e apaga o velho. Com qualquer
    /// erro, o velho continua valendo.
    pub fn finish_index(&mut self) -> Outcome<()> {
        let cards = self.cards.as_mut().ok_or(StoreError::Unsupported)?;
        let incoming = cards.incoming.take().ok_or_else(not_started)?;
        cards.replace(incoming)
    }
}

impl Cards {
    /// Fica com o mais novo dos arquivos inteiros. Os outros são sobra de uma troca que
    /// não terminou.
    fn open(folder: CardFolder) -> Self {
        let names = folder.names().unwrap_or_default();
        let whole = names.iter().filter(|name| name.ends_with(SUFFIX));
        let current = whole
            .filter_map(|name| Current::open(&folder, name).ok())
            .max_by(|a, b| (&a.updated_at, &a.name).cmp(&(&b.updated_at, &b.name)));
        let cards = Self {
            folder,
            current,
            incoming: None,
        };
        cards.sweep();
        cards
    }

    fn replace(&mut self, incoming: Incoming) -> Outcome<()> {
        let name = format!("{PREFIX}{}{SUFFIX}", incoming.short_hash());
        let bytes = incoming.finish()?;
        if self.current.as_ref().is_some_and(|old| old.name == name) {
            return Ok(());
        }
        // Sobra que não se conseguiu apagar antes.
        if self.folder.names()?.contains(&name) {
            self.folder.remove(&name)?;
        }
        self.folder.write(&name, &bytes)?;
        drop(bytes);
        match Current::open(&self.folder, &name) {
            Ok(new) => self.current = Some(new),
            Err(error) => {
                let _ = self.folder.remove(&name);
                return Err(error);
            }
        }
        self.sweep();
        Ok(())
    }

    fn discard(&mut self) {
        self.current = None;
        self.sweep();
    }

    /// Apaga tudo menos o arquivo em uso. O que não sair agora sai na próxima abertura.
    fn sweep(&self) {
        let current = self.current.as_ref().map(|current| &current.name);
        for name in self.folder.names().unwrap_or_default() {
            if Some(&name) != current {
                let _ = self.folder.remove(&name);
            }
        }
    }
}

impl Current {
    fn open(folder: &CardFolder, name: &str) -> Outcome<Self> {
        let conn = folder.open(name)?;
        conn.pragma_update(None, "cache_size", -CACHE)
            .map_err(failed)?;
        let format: u32 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(failed)?;
        if format != FORMAT {
            return Err(StoreError::Invalid("índice de outro formato".into()));
        }
        let updated_at = conn
            .query_row("SELECT updated_at FROM about", [], |row| row.get(0))
            .map_err(failed)?;
        let sql = "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE name = 'playtest')";
        let has_playtest = conn.query_row(sql, [], |row| row.get(0)).map_err(failed)?;
        Ok(Self {
            name: name.to_owned(),
            conn,
            updated_at,
            has_playtest,
        })
    }

    /// A idade sai do SQLite, que tem relógio também no navegador. Data que ele não
    /// entende conta como velha.
    fn state(&self) -> Outcome<IndexState> {
        let sql = "SELECT COALESCE(julianday('now') - julianday(?1) > ?2, 1)";
        let values: [&dyn ToSql; 2] = [&self.updated_at, &OLD];
        let is_old = self.conn.query_row(sql, values, |row| row.get(0));
        Ok(IndexState {
            updated_at: self.updated_at.clone(),
            is_old: is_old.map_err(failed)?,
        })
    }

    /// O índice gerado antes da migração 0006 desfaria a correção dela. Nos de antes de 2027 vale
    /// a mesma conta, que não muda nada num que já esteja certo. Daí em diante vale o que ele
    /// diz: um dia uma frente pode ter cor sem ter custo.
    fn read(&self, sql: &str, values: &[&dyn ToSql]) -> Outcome<Vec<Printing>> {
        let mut found = read(&self.conn, sql, values)?;
        if *self.updated_at < *ONE_FACE_SINCE {
            for card in &mut found {
                if matches!(&*card.layout, "transform" | "modal_dfc") {
                    let front = card.mana_cost.split(" // ").next().unwrap_or_default();
                    card.colors.retain(|color| front.contains(color.letter()));
                }
            }
        }
        Ok(found)
    }

    fn containing(&self, text: &str, limit: u32) -> Outcome<Vec<Printing>> {
        let (text, words) = words(&search_name(text));
        if !fits_a_name(&text) {
            return Ok(Vec::new());
        }
        let has = " AND instr(n.name, ?) > 0".repeat(words.len());
        let sql = format!(
            "SELECT {} FROM (
               SELECT n.printing, n.name, length(n.name) AS size,
                      substr(n.name, 1, length(?1)) <> ?1 AS is_later
               FROM names n WHERE n.is_face = 0{has}
               ORDER BY is_later, size, n.name, n.printing LIMIT ?
             ) found
             JOIN printings p ON p.id = found.printing JOIN cards c ON c.id = p.card
             ORDER BY found.is_later, found.size, found.name, p.id",
            columns()
        );
        let mut values: Vec<&dyn ToSql> = vec![&text];
        values.extend(words.iter().map(|word| -> &dyn ToSql { word }));
        values.push(&limit);
        self.read(&sql, &values)
    }

    /// Vai direto pela chave da tabela.
    fn named(&self, text: &str) -> Outcome<Vec<Printing>> {
        let sql = format!(
            "SELECT {} FROM printings p JOIN cards c ON c.id = p.card
             WHERE p.id IN (SELECT printing FROM names WHERE name = ?1) ORDER BY p.id",
            columns()
        );
        self.read(&sql, &[&search_name(text)])
    }

    /// Lê todos os nomes uma vez, sejam quantos forem os pedidos: a coluna guarda os sinais,
    /// e com eles não dá para ir direto ao nome.
    fn by_names(&self, names: &[String]) -> Outcome<Vec<Vec<Listed>>> {
        let keys: Vec<String> = names.iter().map(|name| name_key(name)).collect();
        let mut found: BTreeMap<&str, BTreeSet<i64>> = BTreeMap::new();
        for key in &keys {
            found.entry(key).or_default();
        }
        let mut select = self
            .conn
            .prepare_cached("SELECT name, printing FROM names")
            .map_err(failed)?;
        let mut rows = select.query([]).map_err(failed)?;
        while let Some(row) = rows.next().map_err(failed)? {
            let name: String = row.get(0).map_err(failed)?;
            if let Some(printings) = found.get_mut(&*without_signs(&name)) {
                printings.insert(row.get(1).map_err(failed)?);
            }
        }
        let sql = format!(
            "SELECT {} FROM printings p JOIN cards c ON c.id = p.card WHERE p.id = ?1",
            columns()
        );
        let read_all = |key: &String| {
            let mut all = Vec::new();
            for id in &found[&**key] {
                let is_playtest = self.is_playtest(*id)?;
                let found = self.read(&sql, &[id])?.into_iter();
                all.extend(found.map(|printing| Listed {
                    printing,
                    is_playtest,
                }));
            }
            Ok(all)
        };
        keys.iter().map(read_all).collect()
    }

    fn is_playtest(&self, printing: i64) -> Outcome<bool> {
        if !self.has_playtest {
            return Ok(false);
        }
        let sql = "SELECT 1 FROM printings p JOIN playtest t ON t.card = p.card WHERE p.id = ?1";
        let found = self.conn.prepare_cached(sql);
        found
            .and_then(|mut select| select.exists([printing]))
            .map_err(failed)
    }
}

/// O arquivo se estragou? A leitura que falhou por outro motivo não conta.
pub(crate) fn is_broken(conn: &Connection) -> bool {
    let sql = "PRAGMA quick_check(1)";
    match conn.query_row(sql, [], |row| row.get::<_, String>(0)) {
        Ok(answer) => answer != "ok",
        Err(error) => matches!(
            error.sqlite_error_code(),
            Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
        ),
    }
}

/// As colunas de uma impressão, na ordem em que `read` as espera.
fn columns() -> String {
    format!(
        "{}, {}, p.set_code, p.collector_number, p.lang, c.name, p.printed_name, c.type_line,
         c.oracle_text, c.mana_cost, c.mana_value, c.colors, c.color_identity, p.layout,
         p.has_back",
        uuid("p.scryfall_id"),
        uuid("c.oracle_id")
    )
}

/// O uuid por extenso, a partir dos 16 bytes da coluna.
fn uuid(column: &str) -> String {
    let parts = [(1, 8), (9, 4), (13, 4), (17, 4), (21, 12)];
    let parts = parts.map(|(at, size)| format!("substr(hex({column}), {at}, {size})"));
    format!("lower({})", parts.join(" || '-' || "))
}

impl Incoming {
    pub(crate) fn new(file: &IndexFile) -> Outcome<Self> {
        let is_hash = file.sha256.len() == 64
            && file
                .sha256
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
        if !is_hash || file.opened_bytes > MOST_BYTES {
            return Err(StoreError::Invalid("arquivo de índice impossível".into()));
        }
        Ok(Self {
            file: file.clone(),
            body: Body::Empty,
        })
    }

    /// O pedaço da soma que vai no nome do arquivo.
    pub(crate) fn short_hash(&self) -> String {
        self.file.sha256.chars().take(16).collect()
    }

    pub(crate) fn append(mut self, part: &str) -> Outcome<Self> {
        let part = STANDARD
            .decode(part)
            .map_err(|_| StoreError::Invalid("pedaço que não é base64".into()))?;
        if let Body::Empty = self.body {
            let bytes = Capped {
                bytes: Vec::new(),
                most: usize::try_from(self.file.opened_bytes).unwrap_or(usize::MAX),
            };
            self.body = if part.starts_with(&GZIP) {
                Body::Gzip(Box::new(GzDecoder::new(bytes)))
            } else {
                Body::Plain(bytes)
            };
        }
        let written = match &mut self.body {
            Body::Empty => Ok(()),
            Body::Gzip(opened) => opened.write_all(&part),
            Body::Plain(bytes) => bytes.write_all(&part),
        };
        written.map(|()| self).map_err(|_| corrupt())
    }

    /// O arquivo aberto, se é mesmo o anunciado.
    pub(crate) fn finish(self) -> Outcome<Vec<u8>> {
        let bytes = match self.body {
            Body::Empty => Vec::new(),
            Body::Gzip(opened) => opened.finish().map_err(|_| corrupt())?.bytes,
            Body::Plain(bytes) => bytes.bytes,
        };
        if sha256(&bytes) == self.file.sha256 {
            Ok(bytes)
        } else {
            Err(corrupt())
        }
    }
}

fn corrupt() -> StoreError {
    StoreError::Invalid("o índice baixado não é o anunciado".into())
}

/// O banco trocou de aba ou caiu no meio, e o que tinha chegado se perdeu.
pub(crate) fn not_started() -> StoreError {
    StoreError::Invalid("pedaço de índice sem começo".into())
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use std::io::Write as _;

    use flate2::Compression;
    use flate2::write::{GzDecoder, GzEncoder};

    use super::Capped;

    /// 40 KB que se abrem em 40 MB param no limite, e não depois de abertos.
    #[test]
    fn a_small_part_that_swells_stops_at_the_limit() {
        let mut zip = GzEncoder::new(Vec::new(), Compression::fast());
        zip.write_all(&vec![0; 40 * 1024 * 1024]).unwrap();
        let zip = zip.finish().unwrap();
        let mut opened = GzDecoder::new(Capped {
            bytes: Vec::new(),
            most: 100_000,
        });
        opened.write_all(&zip).unwrap_err();
        assert!(opened.get_ref().bytes.capacity() < 300_000);
    }
}
