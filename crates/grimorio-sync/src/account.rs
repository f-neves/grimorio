use std::collections::BTreeSet;
use std::fmt;

use grimorio_core::account::{AccountPart, AccountStore};
use grimorio_core::import::{MOST_NAMED, MOST_ROWS, RawImport};
use grimorio_core::storage::StoreError;
use grimorio_supabase::{Error, Page, Select, Supabase, User};

use crate::tables::{CardRow, DeckRow, LocationRow, OwnedRow, SharedRow, Table, TagRow};

/// Linhas por página. O servidor corta em mil; se cortar antes, a leitura segue da última.
const PAGE: u32 = 1000;

/// Tudo o que se usa da conta, como está gravado lá. As listas vazias não provam uma conta
/// vazia: a tabela que nega o acesso também volta sem linhas.
#[derive(Clone)]
pub struct Account {
    pub user: User,
    pub rows: RawImport,
}

/// Só as contagens.
impl fmt::Debug for Account {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Account")
            .field("decks", &self.rows.decks.len())
            .field("cards", &self.rows.cards.len())
            .field("collection", &self.rows.collection.len())
            .field("locations", &self.rows.locations.len())
            .field("tags", &self.rows.tags.len())
            .field("shared", &self.rows.shared.len())
            .finish_non_exhaustive()
    }
}

/// Por que não se leu a conta. Nunca volta uma parte dela.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadError {
    Supabase(Error),
    /// As páginas desta tabela não fecharam com a contagem do servidor.
    Incomplete(&'static str),
    /// Com esta tabela, a conta passa dos limites que o backup também tem.
    TooMany(&'static str),
    /// Veio nesta tabela uma linha de outro usuário.
    NotYours(&'static str),
}

impl fmt::Display for DownloadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Supabase(error) => error.fmt(f),
            Self::Incomplete(table) => write!(f, "a leitura de {table} veio incompleta"),
            Self::TooMany(table) => write!(f, "a conta tem linhas demais em {table}"),
            Self::NotYours(table) => write!(f, "{table} trouxe dados de outro usuário"),
        }
    }
}

impl std::error::Error for DownloadError {}

impl From<Error> for DownloadError {
    fn from(error: Error) -> Self {
        Self::Supabase(error)
    }
}

/// Lê a conta de quem entrou, inteira ou nada.
///
/// As tabelas não são lidas no mesmo instante. Se vier carta de um deck que não veio, ou
/// coleção num local que não veio, alguém mexeu na conta durante a leitura, e ela é feita mais
/// uma vez. Se continuar assim, as linhas vão como estão.
pub async fn download(supabase: &Supabase) -> Result<Account, DownloadError> {
    let user = supabase.user().ok_or(Error::SignedOut)?;
    let account = read(supabase, &user).await?;
    if account.is_whole() {
        return Ok(account);
    }
    read(supabase, &user).await
}

/// Manda a conta ao banco daqui, em partes. Depois dela, a tela chama `finish`.
pub async fn hand_over(account: Account, store: &dyn AccountStore) -> Result<(), StoreError> {
    let Account { user, rows } = account;
    let parts: Vec<(u32, AccountPart)> = [
        parts(rows.decks, AccountPart::Decks),
        parts(rows.cards, AccountPart::Cards),
        parts(rows.collection, AccountPart::Collection),
        parts(rows.locations, AccountPart::Locations),
        parts(rows.tags, AccountPart::Tags),
        parts(rows.shared, AccountPart::Shared),
    ]
    .into_iter()
    .flatten()
    .collect();
    let count = parts.iter().map(|(count, _)| count).sum();
    store.begin(user.id, count).await?;
    for (_, part) in parts {
        store.append(part).await?;
    }
    Ok(())
}

/// Pedaços de até [`PAGE`] linhas, com quantas há em cada um.
fn parts<T>(rows: Vec<T>, make: fn(Vec<T>) -> AccountPart) -> Vec<(u32, AccountPart)> {
    let mut rows = rows.into_iter();
    let mut parts = Vec::new();
    loop {
        let part: Vec<T> = rows.by_ref().take(PAGE as usize).collect();
        if part.is_empty() {
            return parts;
        }
        let count = u32::try_from(part.len()).unwrap_or(PAGE);
        parts.push((count, make(part)));
    }
}

/// Os pais antes dos filhos: assim, o que se cria durante a leitura aparece como filho sem pai.
async fn read(supabase: &Supabase, user: &User) -> Result<Account, DownloadError> {
    let left = &mut u64::from(MOST_ROWS);
    let rows = RawImport {
        decks: rows::<DeckRow>(supabase, user, left).await?,
        cards: rows::<CardRow>(supabase, user, left).await?,
        locations: rows::<LocationRow>(supabase, user, left).await?,
        collection: rows::<OwnedRow>(supabase, user, left).await?,
        tags: rows::<TagRow>(supabase, user, left).await?,
        shared: rows::<SharedRow>(supabase, user, left).await?,
        ..RawImport::default()
    };
    Ok(Account {
        user: user.clone(),
        rows,
    })
}

impl Account {
    /// Se todo filho veio com o pai.
    fn is_whole(&self) -> bool {
        let rows = &self.rows;
        let decks: BTreeSet<_> = rows.decks.iter().map(|deck| deck.id).collect();
        let places: BTreeSet<_> = rows.locations.iter().map(|place| place.id).collect();
        let mut cards = rows.cards.iter().filter(|card| card.deck.is_some());
        let mut owned = rows.collection.iter().filter(|it| it.location.is_some());
        cards.all(|card| decks.contains(&card.deck))
            && owned.all(|it| places.contains(&it.location))
    }
}

/// Todas as linhas de uma tabela, em páginas.
///
/// Cada página pede as chaves maiores que a última, e não uma posição: linha que entra ou sai no
/// meio da leitura não desloca as outras. A contagem de cada uma diz quantas ainda havia dali em
/// diante, e a leitura só acaba quando a página traz todas. `left` é quantas ainda cabem, com as
/// das outras tabelas: o que passaria é recusado antes de ser lido.
async fn rows<T: Table>(
    supabase: &Supabase,
    user: &User,
    left: &mut u64,
) -> Result<Vec<T::Value>, DownloadError> {
    let mut named = match T::NAME {
        DeckRow::NAME | LocationRow::NAME | TagRow::NAME => MOST_NAMED.into(),
        _ => u64::MAX,
    };
    let mut keys = BTreeSet::new();
    let mut all = Vec::new();
    let mut after = None;
    loop {
        let mut select = Select::new(T::NAME, T::COLUMNS.to_vec(), T::KEY, PAGE);
        if let Some(key) = after.take() {
            select = select.after(key);
        }
        let Page { rows, total } = supabase.read::<T>(user, &select).await?;
        let count = rows.len() as u64;
        if count > total || (count == 0 && total > 0) {
            return Err(DownloadError::Incomplete(T::NAME));
        }
        if total > named.min(*left) {
            return Err(DownloadError::TooMany(T::NAME));
        }
        named -= count;
        *left -= count;
        for row in rows {
            if row.user() != user.id {
                return Err(DownloadError::NotYours(T::NAME));
            }
            let key = row.key();
            if !keys.insert(key.clone()) {
                return Err(DownloadError::Incomplete(T::NAME));
            }
            after = Some(key);
            all.push(row.value());
        }
        if count == total {
            return Ok(all);
        }
    }
}
