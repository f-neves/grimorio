//! A entrada do que se baixou da conta do site antigo (ADR 0009).

use std::collections::{BTreeMap, BTreeSet};

use grimorio_core::account::{
    AccountAnswer, AccountChanges, AccountContent, AccountPart, AccountQuestion, RowChanges,
};
use grimorio_core::collection::LocationId;
use grimorio_core::decks::DeckId;
use grimorio_core::import::{
    Import, ImportChoice, ImportConfirmation, ImportContent, ImportDone, ImportLocation,
    ImportTable, MOST_NAMED, MOST_NOTES, MOST_ROWS, RawCard, RawDeck, RawImport, RawLocation,
    RawRow, Sample, uuid,
};
use grimorio_core::storage::StoreError;
use grimorio_core::tags::TagKey;
use grimorio_core::text::normalize_name;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::{Map, Value};

use crate::backup::MOST_TEXT;
use crate::enter::{self, Origins, Written};
use crate::lines::{NOW, UUID};
use crate::{Outcome, Store, collection, failed, guard, sha256};

/// O começo do id, em `imports`, das entradas da conta. Estas não vencem.
pub(crate) const PREFIX: &str = "conta:";

/// As linhas da conta, do `begin` até entrarem.
pub(crate) struct Incoming {
    account: String,
    /// Quantas faltam chegar.
    left: u32,
    rows: RawImport,
    /// As que já chegaram: uma repetida entraria duas vezes.
    seen: BTreeSet<(ImportTable, String)>,
    /// O que há nelas, depois de contado.
    content: Option<AccountContent>,
}

/// As linhas que já vieram de uma conta, pela tabela e pela chave.
type Stored = BTreeMap<(String, String), Kept>;

struct Kept {
    /// A linha como veio, em JSON.
    value: String,
    /// Se há uma linha daqui para ela.
    is_in: bool,
}

/// Uma linha da conta, pelos nomes das colunas dela.
type Columns = Map<String, Value>;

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
            content: None,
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

    /// Diz o que a conta trouxe, sem gravar nada. As linhas ficam à espera do `finish`.
    pub fn read_account(&mut self) -> Outcome<AccountContent> {
        let mut incoming = self.arrived()?;
        let content = incoming
            .content
            .unwrap_or_else(|| what_came(&incoming.rows));
        incoming.content = Some(content);
        self.account = Some(incoming);
        Ok(content)
    }

    /// As linhas, se chegaram todas. Com um erro, é preciso começar de novo.
    fn arrived(&mut self) -> Outcome<Incoming> {
        let incoming = self.account.take().ok_or_else(not_started)?;
        if incoming.left > 0 {
            return Err(refused("a conta chegou cortada"));
        }
        Ok(incoming)
    }

    /// Grava o que foi escolhido, ou pergunta. Só entra sem perguntar o que nunca veio desta
    /// conta, e num banco que não tem nada da escolha.
    pub fn finish_account(
        &mut self,
        choice: ImportChoice,
        confirmation: Option<&ImportConfirmation>,
    ) -> Outcome<AccountAnswer> {
        let incoming = self.arrived()?;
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

    /// Larga tudo o que era da página que se foi: o que chegava, do backup e da conta, e o que
    /// ela ia receber.
    pub fn forget_page(&mut self) {
        self.cancel_backup();
        self.cancel_account();
        self.reads = Vec::new();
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

    fn check<T: RawRow>(&mut self, rows: &[T]) -> Outcome<()> {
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
            if has_long_text(&columns(row)?) {
                return Err(refused("a conta tem um texto com mais de 10 mil letras"));
            }
        }
        Ok(())
    }
}

/// Se algum campo passa do que o backup aceita. As anotações têm o seu próprio limite.
fn has_long_text(row: &Columns) -> bool {
    row.iter().any(|(name, value)| {
        let text = value.as_str().unwrap_or_default();
        name != "notes" && text.len() > MOST_TEXT && text.chars().count() > MOST_TEXT
    })
}

/// A linha com as colunas da conta, sem as vazias.
fn columns<T: RawRow>(row: &T) -> Outcome<Columns> {
    let Value::Object(mut columns) = serde_json::to_value(row).map_err(unreadable)? else {
        return Err(refused("linha da conta sem colunas"));
    };
    if let Some(Value::Object(line)) = columns.remove("line") {
        columns.extend(line);
    }
    columns.retain(|_, value| !value.is_null());
    Ok(columns)
}

/// O que se guarda das anotações.
const NOTES: &str = "notes_sha256";
/// No lugar da soma, quando elas não couberam. Não é igual a soma nenhuma.
const UNKNOWN: &str = "unknown";

/// A chave da linha e o que se guarda dela. Das anotações, só a soma: servem para dizer que o
/// deck mudou lá, e o texto é do usuário.
fn kept<T: RawRow>(row: &T) -> Outcome<(String, Columns)> {
    let mut columns = columns(row)?;
    if let Some(Value::String(notes)) = columns.remove("notes") {
        let sum = sha256(notes.as_bytes());
        columns.insert(NOTES.to_owned(), sum.into());
    }
    if columns.remove("notes_cut").is_some() {
        columns.insert(NOTES.to_owned(), UNKNOWN.into());
    }
    Ok((row.key().unwrap_or_default(), columns))
}

/// As linhas de uma tabela como se guardam, feitas uma por vez.
type Rows<'a> = &'a mut dyn Iterator<Item = Outcome<(String, Columns)>>;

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
    // Uma tabela vazia pode ser acesso negado, e não fecha a porta: os locais sozinhos não são
    // a coleção.
    let collection_came = came(&[ImportTable::Collection]);
    let locations_came = came(&[ImportTable::Locations]);

    let all = &incoming.rows;
    let mut rows = RawImport::default();
    let mut empty = BTreeMap::new();
    if choice.has_decks() && !decks_came {
        rows.decks.clone_from(&all.decks);
        rows.cards.clone_from(&all.cards);
        rows.shared.clone_from(&all.shared);
    } else if choice.has_decks() {
        empty = empty_here(conn, &incoming.account)?;
        let having: BTreeSet<_> = all.cards.iter().filter_map(|card| card.deck).collect();
        empty.retain(|deck, _| having.contains(deck));
        let cards = ImportTable::Cards.code();
        let mut kept = stored.iter();
        if !kept.any(|((kind, _), kept)| kind == cards && kept.is_in) {
            // A carta de vários decks só se acha pelas cartas deles.
            let is_in = |shared| stored.get(&place(shared)).is_some_and(|kept| kept.is_in);
            let shared = all.shared.iter().filter(|shared| !is_in(*shared));
            rows.shared = shared.cloned().collect();
        }
        let enters = |deck: &&RawDeck| {
            let is_empty = deck.id.is_some_and(|id| empty.contains_key(&id));
            is_empty || !stored.contains_key(&place(*deck))
        };
        rows.decks = all.decks.iter().filter(enters).cloned().collect();
        let ids: BTreeSet<_> = rows.decks.iter().filter_map(|deck| deck.id).collect();
        let is_theirs = |card: &&RawCard| card.deck.is_some_and(|deck| ids.contains(&deck));
        rows.cards = all.cards.iter().filter(is_theirs).cloned().collect();
    }
    let has_collection = !all.collection.is_empty();
    if choice.has_collection() && !collection_came {
        rows.collection.clone_from(&all.collection);
        // Com a coleção vão todos: é neles que as cartas estão.
        let locations = all.locations.iter();
        let locations = locations.filter(|at| has_collection || !stored.contains_key(&place(*at)));
        rows.locations = locations.cloned().collect();
    }
    rows.tags.clone_from(&all.tags);
    if decks_came || collection_came || locations_came {
        // Só as que as cartas de agora usam: a que o usuário apagou aqui não volta à toa.
        let used = used_tags(&rows);
        rows.tags.retain(|tag| {
            let key = tag.key.as_deref().unwrap_or_default();
            used.contains(key.trim())
        });
    }

    let mut import = read(&rows, &mut empty);
    find_places(conn, incoming, &rows, &mut import)?;
    find_tags(conn, &incoming.account, &mut import)?;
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
    let compares_locations = choice.has_collection() && locations_came;
    let has_come = compares_decks || compares_collection || compares_locations;
    if first.is_none() && !has_come {
        return Ok(None);
    }
    let ids = import.content.decks.iter();
    let ids: Vec<_> = ids.map(|deck| (deck.from, &deck.into)).collect();
    let places = import.content.locations.iter();
    let places: Vec<_> = places.map(|place| (&place.from, &place.into)).collect();
    let text = serde_json::to_vec(&(&incoming.account, ids, places, &import.content));
    let hash = sha256(&text.map_err(unreadable)?);
    let mut changes = AccountChanges::default();
    if compares_decks {
        let deleted = deleted_here(conn, &incoming.account)?;
        let entering = rows.decks.iter().filter_map(RawRow::key).collect();
        compare_decks(&stored, all, &deleted, &entering, &mut changes)?;
    }
    if compares_collection {
        compare_collection(&stored, all, &mut changes)?;
    }
    if compares_locations {
        let are_entering = !collection_came && has_collection;
        compare_locations(&stored, &all.locations, are_entering, &mut changes)?;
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

/// As linhas lidas. `empty` são os decks daqui que recebem cartas.
fn read(rows: &RawImport, empty: &mut BTreeMap<i64, DeckId>) -> Import {
    let mut import = rows.clone().read(read_tags);
    for deck in &mut import.content.decks {
        deck.into = deck.from.and_then(|id| empty.remove(&id));
    }
    // Se nenhuma carta serve, não há o que perguntar.
    let decks = &mut import.content.decks;
    decks.retain(|deck| deck.into.is_none() || !deck.cards.is_empty());
    // Sem edição, a carta se reconhece só pelo nome, e o do site antigo era o em inglês.
    for line in import.content.lines_mut() {
        if let (None, Some(english)) = (&line.printing, &line.english) {
            line.name.clone_from(english);
        }
    }
    import
}

/// O que serve destas linhas, por tabela que trouxe alguma.
fn what_came(rows: &RawImport) -> AccountContent {
    let totals = read(rows, &mut BTreeMap::new()).content.totals();
    let has_decks = !rows.decks.is_empty();
    // Cartas que não são de nenhum destes decks não dizem quantas eles têm.
    let ids: BTreeSet<_> = rows.decks.iter().filter_map(|deck| deck.id).collect();
    let mut cards = rows.cards.iter().filter_map(|card| card.deck);
    let has_cards = cards.any(|deck| ids.contains(&deck));
    let has_collection = !rows.collection.is_empty();
    AccountContent {
        decks: has_decks.then_some(totals.decks),
        deck_copies: has_cards.then_some(totals.deck_copies),
        collection_lines: has_collection.then_some(totals.collection_lines),
        collection_copies: has_collection.then_some(totals.collection_copies),
    }
}

/// Um local que já veio desta conta e continua aqui.
struct Known {
    from: i64,
    id: LocationId,
    /// O nome de agora, aqui.
    name: String,
    /// O que tinha na conta quando veio, normalizado.
    old_name: String,
}

/// Diz a cada etiqueta que já veio desta conta qual é a daqui, mesmo que tenha mudado de nome.
fn find_tags(conn: &Connection, account: &str, import: &mut Import) -> Outcome<()> {
    let mut select = conn
        .prepare(
            "SELECT t.tag_key FROM account_rows r JOIN custom_tags t ON t.id = r.local_id
             WHERE r.account = ?1 AND r.kind = ?2 AND r.remote_id = ?3 AND t.deleted_at IS NULL",
        )
        .map_err(failed)?;
    for tag in &mut import.content.tags {
        if let Some(from) = tag.from {
            let values = params![account, ImportTable::Tags.code(), from.to_string()];
            let known = select.query_row(values, |row| row.get(0).map(TagKey));
            tag.into = known.optional().map_err(failed)?;
        }
    }
    // Pela chave de lá, para a que está nas linhas quando a tabela não veio. De duas com a mesma
    // chave vale a mais nova, a última.
    let mut select = conn
        .prepare(
            "SELECT json_extract(r.value, '$.key'), t.tag_key
             FROM account_rows r JOIN custom_tags t ON t.id = r.local_id
             WHERE r.account = ?1 AND r.kind = ?2 AND t.deleted_at IS NULL
             ORDER BY CAST(r.remote_id AS INTEGER)",
        )
        .map_err(failed)?;
    let mut rows = select
        .query([account, ImportTable::Tags.code()])
        .map_err(failed)?;
    while let Some(row) = rows.next().map_err(failed)? {
        let key: Option<String> = row.get(0).map_err(failed)?;
        if let Some(key) = key {
            let here = TagKey(row.get(1).map_err(failed)?);
            import
                .content
                .known_tags
                .insert(key.trim().to_owned(), here);
        }
    }
    Ok(())
}

/// Diz a cada local da conta qual é o daqui. O que já veio vai para o mesmo, com o nome que tem
/// agora aqui. O novo com o nome que outro tem hoje na conta fica junto dele. Os demais se acham
/// pelo nome, mas nunca num que é de outro local da conta: esses entram como "Nome (2)".
fn find_places(
    conn: &Connection,
    incoming: &Incoming,
    rows: &RawImport,
    import: &mut Import,
) -> Outcome<()> {
    let known = known_places(conn, &incoming.account)?;
    if known.is_empty() {
        return Ok(());
    }
    let split = split_places(&known, rows, &mut import.content);
    let joined = &mut import.collection.notices.joined_places;
    *joined = joined.saturating_sub(split);

    let places = &mut import.content.locations;
    let names: Vec<_> = places.iter().map(|at| normalize_name(&at.name)).collect();
    let mut taken = BTreeSet::new();
    // De dois que aqui são um só, fica com ele o que não mudou de nome na conta. Se os dois
    // mudaram, o de id menor, que `known` traz antes.
    for is_same_name in [true, false] {
        for own in &known {
            if taken.contains(&own.id) {
                continue;
            }
            let mut free = places.iter_mut().zip(&names);
            let found = free.find(|(place, name)| {
                let is_same = || **name == own.old_name;
                // Sem a tabela de locais, a carta só diz o nome dele.
                let is_it = place.from.contains(&own.from) || (place.from.is_empty() && is_same());
                place.into.is_none() && is_it && (!is_same_name || is_same())
            });
            if let Some((place, _)) = found {
                taken.insert(&own.id);
                place.into = Some(own.id.clone());
                place.name.clone_from(&own.name);
            }
        }
    }
    *joined += join_places(&known, &incoming.rows.locations, places, &names);
    keep_apart(conn, &known, places, names)
}

/// Os locais que vêm sem a coleção vêm sem os que já estão aqui: o novo com o mesmo nome de um
/// deles na conta se junta a ele agora. Devolve quantos juntou.
fn join_places(
    known: &[Known],
    rows: &[RawLocation],
    places: &mut [ImportLocation],
    names: &[String],
) -> u32 {
    let mut joined = 0;
    for home in known {
        let row = rows.iter().find(|row| row.id == Some(home.from));
        let Some(now) = row.and_then(|row| row.name.as_deref()) else {
            continue;
        };
        let now = normalize_name(now);
        for (place, name) in places.iter_mut().zip(names) {
            let is_new = || !known.iter().any(|known| place.from.contains(&known.from));
            if place.into.is_none() && *name == now && is_new() {
                place.into = Some(home.id.clone());
                place.name.clone_from(&home.name);
                joined += 1;
            }
        }
    }
    joined
}

/// Dá outro nome ao local que entraria num que é de outro da conta.
fn keep_apart(
    conn: &Connection,
    known: &[Known],
    places: &mut [ImportLocation],
    mut names: Vec<String>,
) -> Outcome<()> {
    for place in places.iter_mut().filter(|place| place.into.is_none()) {
        let here = collection::named_location(conn, &place.name)?;
        if !here.is_some_and(|id| known.iter().any(|known| known.id == id)) {
            continue;
        }
        for number in 2.. {
            let name = format!("{} ({number})", place.name);
            let key = normalize_name(&name);
            if !names.contains(&key) && collection::named_location(conn, &name)?.is_none() {
                names.push(key);
                place.name = name;
                break;
            }
        }
    }
    Ok(())
}

fn known_places(conn: &Connection, account: &str) -> Outcome<Vec<Known>> {
    conn.prepare(
        "SELECT CAST(remote_id AS INTEGER), locations.id, locations.name,
                COALESCE(json_extract(value, '$.name'), '')
         FROM account_rows JOIN locations ON locations.id = local_id
         WHERE account = ?1 AND kind = 'locations' AND deleted_at IS NULL ORDER BY 1",
    )
    .and_then(|mut select| {
        let row = |row: &Row<'_>| {
            Ok(Known {
                from: row.get(0)?,
                id: LocationId(row.get(1)?),
                name: row.get(2)?,
                old_name: normalize_name(&row.get::<_, String>(3)?),
            })
        };
        select.query_map([account], row)?.collect()
    })
    .map_err(failed)
}

/// Separa os locais que na conta passaram a ter o mesmo nome, mas são dois aqui. Devolve quantos
/// separou.
fn split_places(known: &[Known], rows: &RawImport, content: &mut ImportContent) -> u32 {
    let home = |from: i64| known.iter().find(|known| known.from == from);
    let mut split = 0;
    for at in 0..content.locations.len() {
        loop {
            let place = &mut content.locations[at];
            let mut homes = place.from.iter().filter_map(|from| home(*from));
            let first = homes.next().map(|known| &known.id);
            let Some(other) = homes.map(|known| &known.id).find(|id| Some(*id) != first) else {
                break;
            };
            let is_other = |from: &i64| home(*from).is_some_and(|known| known.id == *other);
            let (from, rest) = place.from.iter().partition(|from| is_other(from));
            place.from = rest;
            let new = ImportLocation {
                from,
                cover: None,
                ..place.clone()
            };
            let owned = rows.collection.iter();
            let owned =
                owned.filter(|owned| owned.location.is_some_and(|at| new.from.contains(&at)));
            let lines: BTreeSet<_> = owned.filter_map(|owned| owned.id).collect();
            let last = content.locations.len();
            for owned in &mut content.collection {
                if owned.line.from.is_some_and(|id| lines.contains(&id)) {
                    owned.location = Some(last);
                }
            }
            content.locations.push(new);
            split += 1;
        }
    }
    split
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
    let content = &plan.import.content;
    let is_without_cards = incoming.rows.cards.is_empty() && !content.decks.is_empty();
    if !plan.has_come && !is_taken && !is_without_cards {
        return Ok(None);
    }
    let right = guard::confirmation(conn, &plan.hash)?;
    if !plan.is_empty() && confirmation == Some(&right) {
        return Ok(None);
    }
    let (mut new_decks, mut filled_decks) = (Sample::default(), Sample::default());
    for deck in &content.decks {
        let names = match deck.into {
            None => &mut new_decks,
            Some(_) => &mut filled_decks,
        };
        names.push(deck.name.clone());
    }
    Ok(Some(AccountQuestion {
        last_at: last(conn, &incoming.account)?,
        first: plan.first,
        new: content.totals(),
        new_decks,
        filled_decks,
        is_without_cards,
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
fn keep<T: RawRow>(conn: &Connection, account: &str, rows: &[T], origins: &Origins) -> Outcome<()> {
    keep_rows(conn, account, T::TABLE, &mut rows.iter().map(kept), origins)
}

fn keep_rows(
    conn: &Connection,
    account: &str,
    table: ImportTable,
    rows: Rows<'_>,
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
        let (key, value) = row?;
        let at = (table, key);
        let id = origins.get(&at);
        insert
            .execute(params![
                account,
                table.code(),
                at.1,
                id,
                Value::Object(value).to_string()
            ])
            .map_err(failed)?;
    }
    Ok(())
}

fn stored(conn: &Connection, account: &str) -> Outcome<Stored> {
    conn.prepare(
        "SELECT kind, remote_id, value, local_id IS NOT NULL FROM account_rows WHERE account = ?1",
    )
    .and_then(|mut select| {
        let row = |row: &Row<'_>| {
            let kept = Kept {
                value: row.get(2)?,
                is_in: row.get(3)?,
            };
            Ok(((row.get(0)?, row.get(1)?), kept))
        };
        select.query_map([account], row)?.collect()
    })
    .map_err(failed)
}

/// Os ids, na conta, dos decks que vieram dela e não estão mais aqui.
fn deleted_here(conn: &Connection, account: &str) -> Outcome<BTreeSet<String>> {
    conn.prepare(
        "SELECT remote_id FROM account_rows LEFT JOIN decks ON decks.id = local_id
         WHERE account = ?1 AND kind = 'decks' AND local_id IS NOT NULL
           AND (decks.id IS NULL OR deleted_at IS NOT NULL)",
    )
    .and_then(|mut select| select.query_map([account], |row| row.get(0))?.collect())
    .map_err(failed)
}

/// Os decks que vieram desta conta sem carta nenhuma e continuam vazios aqui, pelo id de lá.
fn empty_here(conn: &Connection, account: &str) -> Outcome<BTreeMap<i64, DeckId>> {
    conn.prepare(
        "SELECT CAST(remote_id AS INTEGER), decks.id
         FROM account_rows JOIN decks ON decks.id = local_id
         WHERE account = ?1 AND kind = 'decks' AND deleted_at IS NULL
           AND NOT EXISTS (SELECT 1 FROM deck_cards
                           WHERE deck_id = decks.id AND deck_cards.deleted_at IS NULL)
           AND CAST(remote_id AS INTEGER) NOT IN (
             SELECT json_extract(value, '$.deck_id') FROM account_rows
             WHERE account = ?1 AND kind = 'deck_cards' AND local_id IS NOT NULL)",
    )
    .and_then(|mut select| {
        let row = |row: &Row<'_>| Ok((row.get(0)?, DeckId(row.get(1)?)));
        select.query_map([account], row)?.collect()
    })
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

/// Tira de uma linha da conta, com as colunas dela, o que muda lá sem o usuário mudar nada: o
/// que o aplicativo antigo completa sozinho ao abrir um deck ou um local, e a ordem da tela,
/// que muda em todas as linhas quando se arrasta uma.
fn settle(table: ImportTable, row: &mut Columns) {
    fn text<'a>(row: &'a Columns, column: &str) -> Option<&'a str> {
        row.get(column).and_then(Value::as_str)
    }
    let mut extra = vec!["sort_order", "english_name"];
    if text(row, "scryfall_id").and_then(uuid).is_some() {
        extra.extend(["set_code", "collector_number"]);
    }
    if text(row, "tags").is_none() || text(row, "tags_src") != Some("manual") {
        extra.extend(["tags", "tags_src"]);
    }
    if table == ImportTable::Collection && text(row, "edition_status") != Some("defined") {
        extra.push("scryfall_id");
    }
    for column in extra {
        row.remove(column);
    }
}

/// O que houve na conta com uma linha.
#[derive(Clone, Copy)]
enum Fate {
    New,
    Changed,
    /// Vem com a linha como ela era.
    Gone,
}

/// Compara uma tabela com o que veio dela, e diz a `each` cada diferença, com a chave e as
/// colunas. Se tinha linhas e veio vazia, só anota isso.
fn compare<T: RawRow>(
    stored: &Stored,
    now: &[T],
    emptied: &mut Vec<ImportTable>,
    each: &mut dyn FnMut(Fate, &str, &Columns),
) -> Outcome<()> {
    let mut now = now.iter().map(kept);
    compare_rows(stored, T::TABLE, &mut now, emptied, each)
}

fn compare_rows(
    stored: &Stored,
    table: ImportTable,
    now: Rows<'_>,
    emptied: &mut Vec<ImportTable>,
    each: &mut dyn FnMut(Fate, &str, &Columns),
) -> Outcome<()> {
    let mut before: BTreeMap<&str, &str> = stored
        .iter()
        .filter(|((kind, _), _)| kind == table.code())
        .map(|((_, key), kept)| (key.as_str(), kept.value.as_str()))
        .collect();
    let read = |old: &str| serde_json::from_str::<Columns>(old).map_err(unreadable);
    let mut now = now.peekable();
    if now.peek().is_none() && !before.is_empty() {
        emptied.push(table);
        return Ok(());
    }
    for row in now {
        let (key, mut new) = row?;
        let Some(old) = before.remove(key.as_str()) else {
            each(Fate::New, &key, &new);
            continue;
        };
        let mut old = read(old)?;
        settle(table, &mut old);
        settle(table, &mut new);
        if has_unknown_notes(&old) || has_unknown_notes(&new) {
            old.remove(NOTES);
            new.remove(NOTES);
        }
        if old != new {
            each(Fate::Changed, &key, &new);
        }
    }
    for (key, old) in before {
        each(Fate::Gone, key, &read(old)?);
    }
    Ok(())
}

fn has_unknown_notes(deck: &Columns) -> bool {
    deck.get(NOTES).and_then(Value::as_str) == Some(UNKNOWN)
}

fn count(changes: &mut RowChanges, fate: Fate) {
    match fate {
        Fate::New => changes.new += 1,
        Fate::Changed => changes.changed += 1,
        Fate::Gone => changes.gone += 1,
    }
}

fn name(columns: &Columns) -> String {
    let name = columns.get("name").and_then(Value::as_str);
    name.unwrap_or_default().to_owned()
}

/// `deleted` são os decks que não estão mais aqui, e `entering`, os que entram agora.
fn compare_decks(
    stored: &Stored,
    now: &RawImport,
    deleted: &BTreeSet<String>,
    entering: &BTreeSet<String>,
    changes: &mut AccountChanges,
) -> Outcome<()> {
    let AccountChanges {
        changed_decks,
        unknown_notes,
        gone_decks,
        deleted_here,
        cards,
        others,
        emptied,
        ..
    } = changes;
    let mut touched = BTreeSet::new();
    compare(
        stored,
        &now.decks,
        emptied,
        &mut |fate, key, deck| match fate {
            Fate::New => {}
            Fate::Changed => {
                touched.insert(key.to_owned());
            }
            Fate::Gone => {
                if !deleted.contains(key) {
                    gone_decks.push(name(deck));
                }
            }
        },
    )?;
    // As cartas contam só nos decks que vieram antes e estão nos dois lados.
    let kept: BTreeSet<String> = now
        .decks
        .iter()
        .filter_map(RawRow::key)
        .filter(|key| !deleted.contains(key) && !entering.contains(key))
        .collect();
    compare(stored, &now.cards, emptied, &mut |fate, _, card| {
        let deck = card.get("deck_id").map(Value::to_string);
        if let Some(deck) = deck.filter(|deck| kept.contains(deck)) {
            count(cards, fate);
            touched.insert(deck);
        }
    })?;
    for deck in &now.decks {
        let key = deck.key().unwrap_or_default();
        let name = || deck.name.clone().unwrap_or_default();
        if deleted.contains(&key) {
            deleted_here.push(name());
            continue;
        }
        if touched.contains(&key) {
            changed_decks.push(name());
        }
        let old = stored.get(&place(deck)).filter(|_| kept.contains(&key));
        if let Some(old) = old {
            let old = serde_json::from_str(&old.value).map_err(unreadable)?;
            if deck.notes_cut || has_unknown_notes(&old) {
                unknown_notes.push(name());
            }
        }
    }
    compare(stored, &now.shared, emptied, &mut |fate, _, _| {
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
        emptied,
        ..
    } = changes;
    compare(stored, &now.collection, emptied, &mut |fate, _, owned| {
        count(collection, fate);
        collection_names.push(name(owned));
    })
}

/// Os locais novos que entram agora, com a coleção, não são só notícia.
fn compare_locations(
    stored: &Stored,
    now: &[RawLocation],
    are_entering: bool,
    changes: &mut AccountChanges,
) -> Outcome<()> {
    let new = changes.others.new;
    compare_others(stored, now, changes)?;
    if are_entering {
        changes.others.new = new;
    }
    Ok(())
}

fn compare_others<T: RawRow>(
    stored: &Stored,
    now: &[T],
    changes: &mut AccountChanges,
) -> Outcome<()> {
    let AccountChanges {
        others, emptied, ..
    } = changes;
    compare(stored, now, emptied, &mut |fate, _, _| count(others, fate))
}

fn refused(reason: &'static str) -> StoreError {
    StoreError::Invalid(reason.into())
}

fn not_started() -> StoreError {
    StoreError::ArrivalLost
}

#[expect(clippy::needless_pass_by_value, reason = "serve direto ao `map_err`")]
fn unreadable(error: serde_json::Error) -> StoreError {
    StoreError::Failed(error.to_string())
}
