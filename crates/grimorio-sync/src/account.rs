use std::collections::BTreeSet;
use std::fmt;

use grimorio_core::account::{AccountPart, AccountStore};
use grimorio_core::import::{MOST_NAMED, MOST_NOTES, MOST_ROWS, RawImport};
use grimorio_core::storage::StoreError;
use grimorio_supabase::{Error, Page, Select, Supabase, User};

use crate::tables::{CardRow, DeckRow, LocationRow, OwnedRow, SharedRow, Table, TagRow};

/// Linhas por página. O servidor corta em mil; se cortar antes, a leitura segue da última.
const PAGE: u32 = 1000;
/// Linhas por página depois de uma que não coube numa resposta. Os decks têm até 1 MB de
/// anotações, e dez deles cabem.
const SMALL_PAGE: u32 = 10;
/// A única coluna sem limite de tamanho.
const NOTES: &str = "notes";

/// Tudo o que se usa da conta, como está gravado lá. As listas vazias não provam uma conta
/// vazia: a tabela que nega o acesso também volta sem linhas.
#[derive(Clone)]
pub struct Account {
    pub user: User,
    pub rows: RawImport,
    /// Os nomes dos decks que vieram sem as anotações, porque elas não couberam. As linhas deles
    /// têm `notes_cut`.
    pub cut_notes: Vec<String>,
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
            .field("cut_notes", &self.cut_notes.len())
            .finish_non_exhaustive()
    }
}

/// Por que não se leu a conta. Nunca volta uma parte dela.
#[derive(Clone, PartialEq, Eq)]
pub enum DownloadError {
    Supabase(Error),
    /// As páginas desta tabela não fecharam com a contagem do servidor.
    Incomplete(&'static str),
    /// Com esta tabela, a conta passa dos limites que o backup também tem.
    TooMany(&'static str),
    /// Veio nesta tabela uma linha de outro usuário.
    NotYours(&'static str),
    /// Uma linha desta tabela não cabe numa resposta. `key` é a chave dela na conta, que em
    /// `multi_deck` é o nome da carta, ou `None` se a própria chave não cabe.
    RowTooBig {
        table: &'static str,
        key: Option<String>,
    },
}

/// Sem a chave da linha, que pode ser um nome.
impl fmt::Debug for DownloadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Supabase(error) => f.debug_tuple("Supabase").field(error).finish(),
            Self::Incomplete(table) => f.debug_tuple("Incomplete").field(table).finish(),
            Self::TooMany(table) => f.debug_tuple("TooMany").field(table).finish(),
            Self::NotYours(table) => f.debug_tuple("NotYours").field(table).finish(),
            Self::RowTooBig { table, .. } => f
                .debug_struct("RowTooBig")
                .field("table", table)
                .finish_non_exhaustive(),
        }
    }
}

impl fmt::Display for DownloadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Supabase(error) => error.fmt(f),
            Self::Incomplete(table) => write!(f, "a leitura de {table} veio incompleta"),
            Self::TooMany(table) => write!(f, "a conta tem linhas demais em {table}"),
            Self::NotYours(table) => write!(f, "{table} trouxe dados de outro usuário"),
            Self::RowTooBig { table, .. } => write!(f, "uma linha de {table} é grande demais"),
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
/// uma vez. Se continuar assim, as linhas vão como estão. Também se lê de novo quando as páginas
/// de uma tabela não fecham; na segunda vez, é erro.
pub async fn download(supabase: &Supabase) -> Result<Account, DownloadError> {
    let user = supabase.user().ok_or(Error::SignedOut)?;
    match read(supabase, &user).await {
        Ok(account) if !account.is_whole() => {}
        Err(DownloadError::Incomplete(_)) => {}
        done => return done,
    }
    read(supabase, &user).await
}

/// Manda a conta ao banco daqui, em partes. Depois dela, a tela chama `finish`.
pub async fn hand_over(account: Account, store: &dyn AccountStore) -> Result<(), StoreError> {
    let Account { user, rows, .. } = account;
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
    let Rows {
        all: mut decks,
        without_notes,
    } = rows::<DeckRow>(supabase, user, left).await?;
    let mut cut_notes = Vec::new();
    for deck in &mut decks {
        let is_long = |notes: &String| notes.len() > MOST_NOTES as usize;
        let came_without = deck
            .id
            .is_some_and(|id| without_notes.contains(&id.to_string()));
        if came_without || deck.notes.as_ref().is_some_and(is_long) {
            deck.notes = None;
            deck.notes_cut = true;
            cut_notes.push(deck.name.clone().unwrap_or_default());
        }
    }
    let rows = RawImport {
        decks,
        cards: rows::<CardRow>(supabase, user, left).await?.all,
        locations: rows::<LocationRow>(supabase, user, left).await?.all,
        collection: rows::<OwnedRow>(supabase, user, left).await?.all,
        tags: rows::<TagRow>(supabase, user, left).await?.all,
        shared: rows::<SharedRow>(supabase, user, left).await?.all,
        ..RawImport::default()
    };
    Ok(Account {
        user: user.clone(),
        rows,
        cut_notes,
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

/// As linhas de uma tabela.
struct Rows<V> {
    all: Vec<V>,
    /// As chaves das que vieram sem as anotações.
    without_notes: BTreeSet<String>,
}

/// Todas as linhas de uma tabela, em páginas.
///
/// Cada página pede as chaves maiores que a última, e não uma posição: linha que entra ou sai no
/// meio da leitura não desloca as outras. A contagem de cada uma diz quantas ainda havia dali em
/// diante, e a leitura só acaba quando a página traz todas. Se a seguinte diz que há menos do que
/// faltava, alguém apagou linhas ou o acesso acabou, e daqui não se sabe qual: é `Incomplete`.
/// `left` é quantas ainda cabem, com as das outras tabelas: o que passaria é recusado antes de
/// ser lido.
async fn rows<T: Table + PartialEq>(
    supabase: &Supabase,
    user: &User,
    left: &mut u64,
) -> Result<Rows<T::Value>, DownloadError> {
    let mut named = match T::NAME {
        DeckRow::NAME | LocationRow::NAME | TagRow::NAME => MOST_NAMED.into(),
        _ => u64::MAX,
    };
    let mut keys = BTreeSet::new();
    let mut all = Vec::new();
    let mut without_notes = BTreeSet::new();
    let mut after = None;
    let mut missing = 0;
    let mut size = PAGE;
    loop {
        let reader = Reader {
            supabase,
            user,
            after: after.as_deref(),
        };
        let (page, has_notes) = if size == 1 {
            // As seguintes podem caber juntas.
            size = SMALL_PAGE;
            reader.one::<T>().await?
        } else {
            match reader.read::<T>(T::COLUMNS.to_vec(), size).await {
                Err(Error::TooBig) => {
                    size = if size > SMALL_PAGE { SMALL_PAGE } else { 1 };
                    continue;
                }
                page => (page?, true),
            }
        };
        let Page { rows, total } = page;
        let count = rows.len() as u64;
        if count > total || (count == 0 && total > 0) || total < missing {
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
            if !has_notes {
                without_notes.insert(key.clone());
            }
            after = Some(key);
            all.push(row.value());
        }
        missing = total - count;
        if missing == 0 {
            return Ok(Rows { all, without_notes });
        }
    }
}

/// Quem lê, e a chave de onde continua.
struct Reader<'a> {
    supabase: &'a Supabase,
    user: &'a User,
    after: Option<&'a str>,
}

impl Reader<'_> {
    async fn read<T: Table>(
        &self,
        columns: Vec<&'static str>,
        limit: u32,
    ) -> Result<Page<T>, Error> {
        let mut select = Select::new(T::NAME, columns, T::KEY, limit);
        if let Some(after) = self.after {
            select = select.after(after.to_owned());
        }
        self.supabase.read(self.user, &select).await
    }

    /// Uma linha só, e se ela veio com as anotações, quando a tabela as tem.
    ///
    /// A conta não diz a versão da linha. O que se lê sem as anotações, antes e depois da
    /// resposta que não coube, tem de ser igual: se não é, o deck mudou no meio.
    async fn one<T: Table + PartialEq>(&self) -> Result<(Page<T>, bool), DownloadError> {
        let light = T::COLUMNS.iter().copied();
        let light: Vec<_> = light.filter(|column| *column != NOTES).collect();
        let before = if light.len() < T::COLUMNS.len() {
            Some(self.light::<T>(&light).await?)
        } else {
            None
        };
        match self.read(T::COLUMNS.to_vec(), 1).await {
            Err(Error::TooBig) => {}
            page => return Ok((page?, true)),
        }
        let Some(before) = before else {
            return Err(self.too_big::<T>().await);
        };
        let now = self.light::<T>(&light).await?;
        if now.rows == before.rows {
            Ok((now, false))
        } else {
            Err(DownloadError::Incomplete(T::NAME))
        }
    }

    async fn light<T: Table>(&self, columns: &[&'static str]) -> Result<Page<T>, DownloadError> {
        match self.read(columns.to_vec(), 1).await {
            Err(Error::TooBig) => Err(self.too_big::<T>().await),
            page => Ok(page?),
        }
    }

    /// Qual é a linha que não cabe.
    async fn too_big<T: Table>(&self) -> DownloadError {
        let page = self.read::<T>(vec!["user_id", T::KEY], 1).await;
        let key = match page {
            Ok(page) => page.rows.first().map(T::key),
            // A chave é que não cabe.
            Err(Error::TooBig) => None,
            Err(error) => return error.into(),
        };
        DownloadError::RowTooBig {
            table: T::NAME,
            key,
        }
    }
}
