//! A entrada do que se baixou da conta do site antigo (ADR 0009).

use std::collections::{BTreeMap, BTreeSet};

use grimorio_core::account::{
    AccountAnswer, AccountChanges, AccountPart, AccountQuestion, RowChanges,
};
use grimorio_core::import::{
    Import, ImportChoice, ImportConfirmation, ImportDone, ImportTable, MOST_NAMED, MOST_ROWS,
    RawCard, RawDeck, RawImport, RawOwned, RawRow, Sample,
};
use grimorio_core::storage::StoreError;
use rusqlite::{Connection, Row, params};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::backup::{MOST_NOTES, MOST_TEXT};
use crate::enter::{self, Origins, Written};
use crate::lines::{NOW, UUID};
use crate::{Outcome, Store, failed, guard, sha256};

/// O começo do id, em `imports`, das entradas da conta. Estas não vencem.
pub(crate) const PREFIX: &str = "conta:";

/// As linhas da conta, do `begin` até entrarem.
#[derive(Debug)]
pub(crate) struct Incoming {
    account: String,
    /// Quantas faltam chegar.
    left: u32,
    rows: RawImport,
    /// As que já chegaram: uma repetida entraria duas vezes.
    seen: BTreeSet<(ImportTable, String)>,
}

/// As linhas que já vieram de uma conta, como entraram.
type Stored = BTreeMap<(String, String), String>;

impl Store {
    /// Começa a receber a conta deste usuário, com este total de linhas.
    pub fn begin_account(&mut self, account: String, rows: u32) -> Outcome<()> {
        self.account = None;
        if account.is_empty() {
            return Err(refused("a conta veio sem usuário"));
        }
        if rows > MOST_ROWS {
            return Err(refused("a conta tem mais de 500 mil linhas"));
        }
        self.account = Some(Incoming {
            account,
            left: rows,
            rows: RawImport::default(),
            seen: BTreeSet::new(),
        });
        Ok(())
    }

    /// Mais linhas de uma tabela. Com um erro, é preciso começar de novo.
    pub fn append_account(&mut self, part: AccountPart) -> Outcome<()> {
        let mut incoming = self.account.take().ok_or_else(not_started)?;
        incoming.add(part)?;
        self.account = Some(incoming);
        Ok(())
    }

    /// Grava o que foi escolhido, ou pergunta. Só entra sem perguntar o que nunca veio desta
    /// conta, e num banco que não tem nada da escolha.
    pub fn finish_account(
        &mut self,
        choice: ImportChoice,
        confirmation: Option<&ImportConfirmation>,
    ) -> Outcome<AccountAnswer> {
        let incoming = self.account.take().ok_or_else(not_started)?;
        if incoming.left > 0 {
            return Err(refused("a conta chegou cortada"));
        }
        if incoming.seen.is_empty() {
            return Ok(AccountAnswer::Empty);
        }
        let answer = self.write(|tx| {
            let plan = plan(tx, &incoming, choice)?;
            let Some(plan) = plan else {
                return Ok(None);
            };
            if let Some(question) = ask(tx, &incoming, &plan, confirmation)? {
                return Ok(Some(AccountAnswer::Ask(question)));
            }
            enter(tx, &incoming.account, plan).map(|done| Some(AccountAnswer::Done(done)))
        })?;
        if !matches!(answer, Some(AccountAnswer::Done(_))) {
            self.account = Some(incoming);
        }
        answer.ok_or_else(|| {
            refused(match choice {
                ImportChoice::Decks => "a conta não trouxe decks",
                ImportChoice::Collection => "a conta não trouxe coleção",
                ImportChoice::Everything => "a conta não trouxe decks nem coleção",
            })
        })
    }

    /// Larga as linhas que chegavam ou que esperavam a resposta.
    pub fn cancel_account(&mut self) {
        self.account = None;
    }

    /// Larga tudo o que chegava, do backup e da conta: quem mandava se foi.
    pub fn cancel_imports(&mut self) {
        self.cancel_backup();
        self.cancel_account();
    }

    /// Quando entrou algo desta conta pela última vez.
    pub fn last_account(&self, account: &str) -> Outcome<Option<i64>> {
        last(&self.conn, account)
    }
}

impl Incoming {
    fn add(&mut self, part: AccountPart) -> Outcome<()> {
        match part {
            AccountPart::Decks(rows) => {
                let is_long = |notes: &String| notes.len() > MOST_NOTES as usize;
                if rows
                    .iter()
                    .any(|deck| deck.notes.as_ref().is_some_and(is_long))
                {
                    return Err(refused("as anotações de um deck passam de 1 MB"));
                }
                self.check(&rows)?;
                self.rows.decks.extend(rows);
            }
            AccountPart::Cards(rows) => {
                self.check(&rows)?;
                self.rows.cards.extend(rows);
            }
            AccountPart::Collection(rows) => {
                self.check(&rows)?;
                self.rows.collection.extend(rows);
            }
            AccountPart::Locations(rows) => {
                self.check(&rows)?;
                self.rows.locations.extend(rows);
            }
            AccountPart::Tags(rows) => {
                self.check(&rows)?;
                self.rows.tags.extend(rows);
            }
            AccountPart::Shared(rows) => {
                self.check(&rows)?;
                self.rows.shared.extend(rows);
            }
        }
        let most = MOST_NAMED as usize;
        for (len, reason) in [
            (self.rows.decks.len(), "a conta tem mais de 5 mil decks"),
            (
                self.rows.locations.len(),
                "a conta tem mais de 5 mil locais",
            ),
            (self.rows.tags.len(), "a conta tem mais de 5 mil etiquetas"),
        ] {
            if len > most {
                return Err(refused(reason));
            }
        }
        Ok(())
    }

    fn check<T: RawRow + Serialize>(&mut self, rows: &[T]) -> Outcome<()> {
        for row in rows {
            self.left = self
                .left
                .checked_sub(1)
                .ok_or_else(|| refused("a conta tem mais linhas que o anunciado"))?;
            let key = row
                .key()
                .ok_or_else(|| refused("linha da conta sem identificação"))?;
            if !self.seen.insert((T::TABLE, key)) {
                return Err(refused("linha da conta repetida"));
            }
            if has_long_text(&json(row)?) {
                return Err(refused("a conta tem um texto com mais de 10 mil letras"));
            }
        }
        Ok(())
    }
}

/// Se algum campo passa do que o backup aceita. As anotações têm o seu próprio limite.
fn has_long_text(value: &Value) -> bool {
    let Value::Object(fields) = value else {
        return false;
    };
    fields.iter().any(|(name, value)| match value {
        Value::String(text) => {
            name != "notes" && text.len() > MOST_TEXT && text.chars().count() > MOST_TEXT
        }
        other => has_long_text(other),
    })
}

/// A linha em JSON, sem os campos vazios.
fn json<T: Serialize>(row: &T) -> Outcome<Value> {
    let mut value = serde_json::to_value(row).map_err(unreadable)?;
    drop_empty(&mut value);
    Ok(value)
}

fn drop_empty(value: &mut Value) {
    if let Value::Object(fields) = value {
        fields.retain(|_, value| !value.is_null());
        fields.values_mut().for_each(drop_empty);
    }
}

/// O que entra e o que mudou.
struct Plan {
    first: Option<ImportChoice>,
    /// Se alguma parte da escolha já tinha vindo.
    has_come: bool,
    /// As linhas que entram ou se tentou pôr.
    rows: RawImport,
    import: Import,
    /// A soma do que entra.
    hash: String,
    changes: AccountChanges,
}

impl Plan {
    fn is_empty(&self) -> bool {
        self.first.is_none() && self.import.content.decks.is_empty()
    }
}

/// `None` se a conta não trouxe nada da escolha, nem agora nem antes.
fn plan(conn: &Connection, incoming: &Incoming, choice: ImportChoice) -> Outcome<Option<Plan>> {
    let stored = stored(conn, &incoming.account)?;
    let came = |tables: &[ImportTable]| {
        let mut kinds = stored.keys().map(|(kind, _)| kind.as_str());
        kinds.any(|kind| tables.iter().any(|table| table.code() == kind))
    };
    let decks_came = came(&[ImportTable::Decks, ImportTable::Cards]);
    let collection_came = came(&[ImportTable::Collection, ImportTable::Locations]);

    let all = &incoming.rows;
    let mut rows = RawImport::default();
    if choice.has_decks() && !decks_came {
        rows.decks.clone_from(&all.decks);
        rows.cards.clone_from(&all.cards);
        rows.shared.clone_from(&all.shared);
    } else if choice.has_decks() {
        let is_new = |deck: &&RawDeck| !stored.contains_key(&place(*deck));
        rows.decks = all.decks.iter().filter(is_new).cloned().collect();
        let ids: BTreeSet<_> = rows.decks.iter().filter_map(|deck| deck.id).collect();
        let is_theirs = |card: &&RawCard| card.deck.is_some_and(|deck| ids.contains(&deck));
        rows.cards = all.cards.iter().filter(is_theirs).cloned().collect();
    }
    if choice.has_collection() && !collection_came {
        rows.collection.clone_from(&all.collection);
        rows.locations.clone_from(&all.locations);
    }
    rows.tags.clone_from(&all.tags);
    if decks_came || collection_came {
        // Só as que as cartas de agora usam: a que o usuário apagou aqui não volta à toa.
        let used = used_tags(&rows);
        rows.tags.retain(|tag| {
            let key = tag.key.as_deref().unwrap_or_default();
            used.contains(key.trim())
        });
    }

    let mut import = rows.clone().read(read_tags);
    // Sem edição, a carta se reconhece só pelo nome, e o do site antigo era o em inglês.
    for line in import.content.lines_mut() {
        if let (None, Some(english)) = (&line.printing, &line.english) {
            line.name.clone_from(english);
        }
    }
    let first = match (
        !decks_came && import.has(ImportChoice::Decks),
        !collection_came && import.has(ImportChoice::Collection),
    ) {
        (true, true) => Some(ImportChoice::Everything),
        (true, false) => Some(ImportChoice::Decks),
        (false, true) => Some(ImportChoice::Collection),
        (false, false) => None,
    };
    let compares_decks = choice.has_decks() && decks_came;
    let compares_collection = choice.has_collection() && collection_came;
    let has_come = compares_decks || compares_collection;
    if first.is_none() && !has_come {
        return Ok(None);
    }
    let ids: Vec<_> = import.content.decks.iter().map(|deck| deck.from).collect();
    let text = serde_json::to_vec(&(&incoming.account, ids, &import.content));
    let hash = sha256(&text.map_err(unreadable)?);
    let mut changes = AccountChanges::default();
    if compares_decks {
        let deleted = deleted_here(conn, &incoming.account)?;
        compare_decks(&stored, all, &deleted, &mut changes)?;
    }
    if compares_collection {
        compare_collection(&stored, all, &mut changes)?;
    }
    if has_come {
        compare_others(&stored, &all.tags, &mut changes)?;
    }
    Ok(Some(Plan {
        first,
        has_come,
        rows,
        import,
        hash,
        changes,
    }))
}

fn read_tags(text: &str) -> Option<Vec<String>> {
    serde_json::from_str(text).ok()
}

/// As etiquetas postas à mão nas cartas que entram.
fn used_tags(rows: &RawImport) -> BTreeSet<String> {
    let cards = rows.cards.iter().map(|card| &card.line);
    let lines = cards.chain(rows.collection.iter().map(|owned| &owned.line));
    let tags = lines.filter_map(|line| read_tags(line.hand_tags()?));
    tags.flatten().collect()
}

/// A pergunta a fazer, se não é a primeira vez num banco sem nada da escolha nem veio o sim.
fn ask(
    conn: &Connection,
    incoming: &Incoming,
    plan: &Plan,
    confirmation: Option<&ImportConfirmation>,
) -> Outcome<Option<AccountQuestion>> {
    let is_taken = match plan.first {
        Some(first) => guard::has_any(conn, first)?,
        None => false,
    };
    if !plan.has_come && !is_taken {
        return Ok(None);
    }
    let right = guard::confirmation(conn, &plan.hash)?;
    if !plan.is_empty() && confirmation == Some(&right) {
        return Ok(None);
    }
    let content = &plan.import.content;
    let mut new_decks = Sample::default();
    for deck in &content.decks {
        new_decks.push(deck.name.clone());
    }
    Ok(Some(AccountQuestion {
        last_at: last(conn, &incoming.account)?,
        first: plan.first,
        new: content.totals(),
        new_decks,
        is_here: guard::overlap(conn, content)?,
        changes: plan.changes.clone(),
        confirmation: (!plan.is_empty()).then_some(right),
    }))
}

fn enter(conn: &Connection, account: &str, plan: Plan) -> Outcome<ImportDone> {
    let Written {
        summary, origins, ..
    } = enter::write(conn, plan.import, ImportChoice::Everything)?;
    let rows = &plan.rows;
    keep(conn, account, &rows.decks, &origins)?;
    keep(conn, account, &rows.cards, &origins)?;
    keep(conn, account, &rows.collection, &origins)?;
    keep(conn, account, &rows.locations, &origins)?;
    keep(conn, account, &rows.tags, &origins)?;
    keep(conn, account, &rows.shared, &origins)?;
    let text = serde_json::to_string(&summary.totals()).map_err(unreadable)?;
    let done_at = conn
        .query_row(
            &format!(
                "INSERT INTO imports (id, list, lines, done_at)
                 VALUES (?1 || {UUID}, 0, ?2, {NOW}) RETURNING done_at"
            ),
            [format!("{PREFIX}{account}:"), text],
            |row| row.get(0),
        )
        .map_err(failed)?;
    Ok(ImportDone { summary, done_at })
}

/// Anota de onde veio cada linha, também das que não puderam entrar: sem isso, pareceriam
/// novas a cada vez. A que já estava anotada só muda se entrou de novo.
fn keep<T: RawRow + Serialize>(
    conn: &Connection,
    account: &str,
    rows: &[T],
    origins: &Origins,
) -> Outcome<()> {
    let mut insert = conn
        .prepare_cached(
            "INSERT INTO account_rows (account, kind, remote_id, local_id, value)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT DO UPDATE SET local_id = excluded.local_id, value = excluded.value
               WHERE excluded.local_id IS NOT NULL",
        )
        .map_err(failed)?;
    for row in rows {
        let key = row.key().unwrap_or_default();
        let value = json(row)?.to_string();
        let at = (T::TABLE, key);
        let id = origins.get(&at);
        insert
            .execute(params![account, T::TABLE.code(), at.1, id, value])
            .map_err(failed)?;
    }
    Ok(())
}

fn stored(conn: &Connection, account: &str) -> Outcome<Stored> {
    conn.prepare("SELECT kind, remote_id, value FROM account_rows WHERE account = ?1")
        .and_then(|mut select| {
            let row = |row: &Row<'_>| Ok(((row.get(0)?, row.get(1)?), row.get(2)?));
            select.query_map([account], row)?.collect()
        })
        .map_err(failed)
}

/// Os ids, na conta, dos decks que vieram dela e foram apagados aqui.
fn deleted_here(conn: &Connection, account: &str) -> Outcome<BTreeSet<String>> {
    conn.prepare(
        "SELECT remote_id FROM account_rows JOIN decks ON decks.id = local_id
         WHERE account = ?1 AND kind = 'decks' AND deleted_at IS NOT NULL",
    )
    .and_then(|mut select| select.query_map([account], |row| row.get(0))?.collect())
    .map_err(failed)
}

fn last(conn: &Connection, account: &str) -> Outcome<Option<i64>> {
    let sql = "SELECT MAX(done_at) FROM imports WHERE substr(id, 1, length(?1)) = ?1";
    let prefix = format!("{PREFIX}{account}:");
    conn.query_row(sql, [prefix], |row| row.get(0))
        .map_err(failed)
}

/// Onde a linha está em [`Stored`].
fn place<T: RawRow>(row: &T) -> (String, String) {
    (T::TABLE.code().to_owned(), row.key().unwrap_or_default())
}

/// O que houve na conta com uma linha.
enum Fate<'a, T> {
    New(&'a T),
    Changed(&'a T),
    /// Como ela era.
    Gone(T),
}

/// Compara uma tabela com o que veio dela, e diz a `each` cada diferença. Se tinha linhas e
/// veio vazia, só anota isso.
fn compare<T: RawRow + DeserializeOwned>(
    stored: &Stored,
    now: &[T],
    emptied: &mut Vec<ImportTable>,
    each: &mut dyn FnMut(&Fate<'_, T>),
) -> Outcome<()> {
    let code = T::TABLE.code();
    let mut before: BTreeMap<&str, &str> = stored
        .iter()
        .filter(|((kind, _), _)| kind == code)
        .map(|((_, key), value)| (key.as_str(), value.as_str()))
        .collect();
    if now.is_empty() && !before.is_empty() {
        emptied.push(T::TABLE);
        return Ok(());
    }
    for row in now {
        let key = row.key().unwrap_or_default();
        let Some(old) = before.remove(key.as_str()) else {
            each(&Fate::New(row));
            continue;
        };
        let old: T = serde_json::from_str(old).map_err(unreadable)?;
        if old.settled() != row.clone().settled() {
            each(&Fate::Changed(row));
        }
    }
    for old in before.into_values() {
        each(&Fate::Gone(serde_json::from_str(old).map_err(unreadable)?));
    }
    Ok(())
}

fn count<T>(changes: &mut RowChanges, fate: &Fate<'_, T>) {
    match fate {
        Fate::New(_) => changes.new += 1,
        Fate::Changed(_) => changes.changed += 1,
        Fate::Gone(_) => changes.gone += 1,
    }
}

fn compare_decks(
    stored: &Stored,
    now: &RawImport,
    deleted: &BTreeSet<String>,
    changes: &mut AccountChanges,
) -> Outcome<()> {
    let AccountChanges {
        changed_decks,
        gone_decks,
        deleted_here,
        cards,
        others,
        emptied,
        ..
    } = changes;
    let name = |deck: &RawDeck| deck.name.clone().unwrap_or_default();
    let mut touched = BTreeSet::new();
    compare(stored, &now.decks, emptied, &mut |fate| match fate {
        Fate::New(_) => {}
        Fate::Changed(deck) => touched.extend(deck.id),
        Fate::Gone(deck) => {
            if !deck.key().is_some_and(|key| deleted.contains(&key)) {
                gone_decks.push(name(deck));
            }
        }
    })?;
    // As cartas contam só nos decks que vieram e estão nos dois lados.
    let kept: BTreeSet<Option<i64>> = now
        .decks
        .iter()
        .filter(|deck| stored.contains_key(&place(*deck)))
        .filter(|deck| !deck.key().is_some_and(|key| deleted.contains(&key)))
        .map(|deck| deck.id)
        .collect();
    compare(stored, &now.cards, emptied, &mut |fate| {
        let deck = match fate {
            Fate::New(card) | Fate::Changed(card) => card.deck,
            Fate::Gone(card) => card.deck,
        };
        if kept.contains(&deck) {
            count(cards, fate);
            touched.extend(deck);
        }
    })?;
    for deck in &now.decks {
        if deck.key().is_some_and(|key| deleted.contains(&key)) {
            deleted_here.push(name(deck));
        } else if deck.id.is_some_and(|id| touched.contains(&id)) {
            changed_decks.push(name(deck));
        }
    }
    compare(stored, &now.shared, emptied, &mut |fate| {
        count(others, fate);
    })
}

fn compare_collection(
    stored: &Stored,
    now: &RawImport,
    changes: &mut AccountChanges,
) -> Outcome<()> {
    let AccountChanges {
        collection,
        collection_names,
        others,
        emptied,
        ..
    } = changes;
    compare(stored, &now.collection, emptied, &mut |fate| {
        let owned: &RawOwned = match fate {
            Fate::New(owned) | Fate::Changed(owned) => owned,
            Fate::Gone(owned) => owned,
        };
        count(collection, fate);
        collection_names.push(owned.line.name.clone().unwrap_or_default());
    })?;
    compare(stored, &now.locations, emptied, &mut |fate| {
        count(others, fate);
    })
}

fn compare_others<T: RawRow + DeserializeOwned>(
    stored: &Stored,
    now: &[T],
    changes: &mut AccountChanges,
) -> Outcome<()> {
    let AccountChanges {
        others, emptied, ..
    } = changes;
    compare(stored, now, emptied, &mut |fate| count(others, fate))
}

fn refused(reason: &'static str) -> StoreError {
    StoreError::Invalid(reason.into())
}

fn not_started() -> StoreError {
    refused("linhas da conta sem começo")
}

#[expect(clippy::needless_pass_by_value, reason = "serve direto ao `map_err`")]
fn unreadable(error: serde_json::Error) -> StoreError {
    StoreError::Failed(error.to_string())
}
