//! O backup do aplicativo antigo: o que há nele e o que dele serve ao banco novo.
//!
//! O arquivo é um banco `SQLite`, e quem o abre é o `grimorio-store`. Aqui ficam as regras:
//! de linhas como estavam gravadas ([`RawBackup`]) para linhas que podem entrar
//! ([`Backup`]), com a conta do que ficou de fora. Nada é adivinhado: valor que não se
//! entende deixa a linha de fora, com o motivo.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::mem::take;

use serde::{Deserialize, Serialize};

use crate::csv::{CardCondition, CardFinish};
use crate::deck_import::CardZone;
use crate::decks::DeckId;
use crate::storage::Reply;
use crate::text::{normalize_name, trim};

/// A última versão que o aplicativo antigo gravou, no `user_version` do arquivo.
pub const LAST_VERSION: u32 = 31;
/// Tamanho máximo do arquivo, em bytes.
pub const MOST_BYTES: u32 = 500 * 1024 * 1024;
/// Mais linhas que isto, somadas as tabelas do usuário, não é uma coleção. Vale também para a
/// conta.
pub const MOST_ROWS: u32 = 500_000;
/// E mais decks, locais ou etiquetas que isto, de cada um.
pub const MOST_NAMED: u32 = 5_000;
/// Quantos itens uma [`Sample`] guarda.
pub const MOST_LISTED: usize = 200;

/// Importa o backup do aplicativo antigo. O arquivo vai em pedaços, na ordem.
pub trait BackupStore {
    /// Começa a receber um arquivo deste tamanho. O que chegava antes é largado.
    fn begin(&self, bytes: u32) -> Reply<()>;
    /// O pedaço seguinte, em base64. `at` é o byte do arquivo em que ele começa: o que não
    /// encaixa no anterior é recusado.
    fn append(&self, at: u32, part: String) -> Reply<()>;
    /// Lê o que chegou e grava o que foi escolhido, numa transação só. Não apaga nem troca
    /// nada do que já existe.
    ///
    /// Se o banco já tem decks ou coleção, do que foi escolhido, só grava com a confirmação
    /// que vem na pergunta. Depois da pergunta, o arquivo lido espera a resposta: não é
    /// preciso mandá-lo de novo.
    fn finish(
        &self,
        choice: BackupChoice,
        confirmation: Option<BackupConfirmation>,
    ) -> Reply<BackupAnswer>;
    /// Larga o arquivo e libera a memória dele.
    fn cancel(&self) -> Reply<()>;
    /// Quando entrou o último backup, em milissegundos desde 1970.
    fn last(&self) -> Reply<Option<i64>>;
}

/// O que do arquivo entra. As etiquetas do usuário vão com qualquer um.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BackupChoice {
    Everything,
    /// Os decks e as cartas marcadas como usadas em vários.
    Decks,
    /// A coleção e os locais.
    Collection,
}

impl BackupChoice {
    pub fn has_decks(self) -> bool {
        self != Self::Collection
    }

    pub fn has_collection(self) -> bool {
        self != Self::Decks
    }

    /// O que uma e outra trazem, juntas.
    #[must_use]
    pub fn and(self, other: Self) -> Self {
        if self == other {
            self
        } else {
            Self::Everything
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BackupAnswer {
    Done(BackupImported),
    /// Nada foi gravado.
    Ask(BackupQuestion),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupImported {
    pub summary: BackupSummary,
    pub done_at: i64,
}

/// O banco já tem decks ou coleção, de outro backup, de uma lista, da conta ou postos à mão.
/// Se forem os mesmos do arquivo, os decks se repetiriam e a coleção dobraria.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupQuestion {
    /// Quando entrou o último backup, se houve.
    pub last_at: Option<i64>,
    /// O que entrou com ele. `None` também quando o registro dele não se lê.
    pub last: Option<BackupTotals>,
    /// O que há neste arquivo inteiro, seja qual for a escolha.
    pub new: BackupTotals,
    /// Se já entrou um arquivo com este mesmo conteúdo.
    pub same_content: Option<SameContent>,
    /// O que deste arquivo já tinha vindo em backups anteriores. `None` se o registro de
    /// algum deles não se lê: não se sabe.
    pub came_before: Option<BackupOverlap>,
    /// O que deste arquivo está no banco agora, venha de onde vier.
    pub is_here: BackupOverlap,
    /// Vai de volta em `finish` se o usuário confirmar.
    pub confirmation: BackupConfirmation,
}

/// O arquivo de mesmo conteúdo que já entrou, inteiro ou em parte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SameContent {
    /// Quando, na última vez.
    pub at: i64,
    /// O que entrou dele, somadas as vezes. `None` se o registro de alguma não se lê.
    pub entered: Option<BackupChoice>,
}

/// Vale para um arquivo e só enquanto o banco está como na pergunta. Quem a faz é o banco: a
/// tela a recebe numa [`BackupQuestion`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupConfirmation(String);

impl BackupConfirmation {
    /// `content` é a soma do conteúdo do arquivo, e `state`, o que o banco tinha.
    pub fn new(content: &str, state: &str) -> Self {
        Self(format!("{content} {state}"))
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupTotals {
    pub decks: u32,
    pub deck_copies: u64,
    pub collection_lines: u32,
    pub collection_copies: u64,
}

/// Quanto do arquivo se repete.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupOverlap {
    /// Decks de mesmo nome.
    pub decks: u32,
    /// Linhas da coleção com a mesma identidade (ADR 0007), e as cópias delas no arquivo.
    pub collection_lines: u32,
    pub collection_copies: u64,
}

impl BackupOverlap {
    /// Conta uma linha da coleção.
    pub fn add(&mut self, owned: &BackupOwned) {
        self.collection_lines += 1;
        self.collection_copies += u64::from(owned.line.quantity);
    }
}

/// Os primeiros de uma lista que pode ser enorme.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sample<T> {
    pub first: Vec<T>,
    /// Quantos há além destes.
    pub more: u32,
}

impl<T> Default for Sample<T> {
    fn default() -> Self {
        Self {
            first: Vec::new(),
            more: 0,
        }
    }
}

impl<T> Sample<T> {
    pub fn push(&mut self, item: T) {
        if self.first.len() < MOST_LISTED {
            self.first.push(item);
        } else {
            self.more += 1;
        }
    }

    pub fn is_empty(&self) -> bool {
        self.first.is_empty()
    }

    fn append(&mut self, other: Self) {
        for item in other.first {
            self.push(item);
        }
        self.more += other.more;
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupSummary {
    pub decks: Vec<ImportedDeck>,
    /// Linhas da coleção no arquivo que entraram. No banco podem ser menos: as iguais se
    /// somam.
    pub collection_lines: u32,
    pub collection_copies: u64,
    /// Locais criados. O de nome igual ao de um que já existe não conta.
    pub new_locations: u32,
    pub new_tags: u32,
    /// Cartas marcadas como usadas em vários decks.
    pub shared: u32,
    pub left_out: Sample<LeftOut>,
    /// Linhas que entraram sem a edição que tinham no arquivo.
    pub lost_editions: Sample<LostEdition>,
    pub notices: BackupNotices,
}

impl BackupSummary {
    pub fn totals(&self) -> BackupTotals {
        BackupTotals {
            decks: count(self.decks.len()),
            deck_copies: self.decks.iter().map(|deck| deck.copies).sum(),
            collection_lines: self.collection_lines,
            collection_copies: self.collection_copies,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportedDeck {
    pub deck: DeckId,
    pub name: String,
    /// O nome no arquivo, se já havia outro deck com ele.
    pub renamed_from: Option<String>,
    pub lines: u32,
    pub copies: u64,
}

/// Uma linha do arquivo que não entrou.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeftOut {
    pub place: BackupPlace,
    /// Vazio na carta sem nome.
    pub name: String,
    pub quantity: Option<i64>,
    pub reason: LeftOutReason,
}

/// Uma linha com coleção no arquivo, e às vezes número, que entrou sem edição: não se achou
/// a impressão, ou o aplicativo antigo a tinha como pendente.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LostEdition {
    pub place: BackupPlace,
    pub name: String,
    pub set_code: String,
    pub number: Option<String>,
    pub quantity: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BackupPlace {
    /// O nome do deck.
    Deck(String),
    /// Um deck que não está no arquivo.
    LostDeck,
    Collection,
    /// As cartas usadas em vários decks.
    Shared,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum LeftOutReason {
    NoName,
    /// Zero, negativa, grande demais ou que não é número.
    BadQuantity,
    NoDeck,
    UnknownZone(String),
    UnknownFinish(String),
    UnknownCondition(String),
    /// A carta já tem número de cópias reais no banco novo, e vale o dele.
    AlreadyShared,
    /// O arquivo só tem um pedaço do nome, e nenhuma carta dele o tem.
    UnknownCard,
}

/// O que entrou mudado ou não tem lugar no banco novo. São contagens.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupNotices {
    /// Linhas de deck: o aplicativo antigo não guardava o acabamento, e entram como comuns.
    pub finish_unknown: u32,
    /// Linhas sem edição, para escolher depois.
    pub without_edition: u32,
    /// Linhas com edição, mas sem se saber de que carta ela é até a ficha chegar.
    pub without_card: u32,
    /// Decks e locais cuja capa não diz de que carta é.
    pub covers: u32,
    /// Decks com anotações.
    pub notes: u32,
    /// Linhas com etiquetas postas à mão que não se entendem.
    pub tags: u32,
    /// Linhas da coleção num local que não está no arquivo: entram sem local.
    pub lost_places: u32,
    /// Locais que se juntaram a outro do arquivo, por só diferirem em acento ou caixa.
    pub joined_places: u32,
    /// Locais sem nome. Não entram, e as cartas deles entram sem local.
    pub nameless_places: u32,
    /// Etiquetas do usuário sem chave. Não entram.
    pub keyless_tags: u32,
    /// Lista de desejos.
    pub wishlist: u32,
    /// Faltantes anotados à mão.
    pub missing: u32,
    /// Dias do histórico de valor.
    pub value_days: u32,
}

impl BackupNotices {
    fn append(&mut self, other: &Self) {
        let Self {
            finish_unknown,
            without_edition,
            without_card,
            covers,
            notes,
            tags,
            lost_places,
            joined_places,
            nameless_places,
            keyless_tags,
            wishlist,
            missing,
            value_days,
        } = other;
        self.finish_unknown += *finish_unknown;
        self.without_edition += *without_edition;
        self.without_card += *without_card;
        self.covers += *covers;
        self.notes += *notes;
        self.tags += *tags;
        self.lost_places += *lost_places;
        self.joined_places += *joined_places;
        self.nameless_places += *nameless_places;
        self.keyless_tags += *keyless_tags;
        self.wishlist += *wishlist;
        self.missing += *missing;
        self.value_days += *value_days;
    }
}

/// As linhas como estão no arquivo. Coluna que a versão dele não tem é `None`.
#[derive(Debug, Clone, Default)]
pub struct RawBackup {
    pub decks: Vec<RawDeck>,
    pub cards: Vec<RawCard>,
    pub collection: Vec<RawOwned>,
    pub locations: Vec<RawLocation>,
    pub tags: Vec<RawTag>,
    pub shared: Vec<RawShared>,
    pub wishlist: u32,
    pub missing: u32,
    pub value_days: u32,
}

#[derive(Debug, Clone, Default)]
pub struct RawDeck {
    pub id: Option<i64>,
    pub name: Option<String>,
    pub format: Option<String>,
    pub notes: Option<String>,
    pub cover: Option<String>,
    pub is_virtual: Option<i64>,
    pub order: Option<i64>,
    pub created_at: Option<i64>,
}

#[derive(Debug, Clone, Default)]
pub struct RawCard {
    pub deck: Option<i64>,
    pub line: RawLine,
    pub zone: Option<String>,
    /// Antes de haver `zone`: 1 no sideboard.
    pub sideboard: Option<i64>,
}

#[derive(Debug, Clone, Default)]
pub struct RawOwned {
    pub line: RawLine,
    pub finish: Option<String>,
    pub condition: Option<String>,
    /// `defined` se o usuário escolheu a edição.
    pub edition: Option<String>,
    pub location: Option<i64>,
    /// Antes de haver a tabela de locais.
    pub location_name: Option<String>,
    pub for_trade: Option<i64>,
}

/// O que as linhas do deck e as da coleção têm em comum.
#[derive(Debug, Clone, Default)]
pub struct RawLine {
    pub name: Option<String>,
    pub english: Option<String>,
    pub quantity: Option<i64>,
    pub printing: Option<String>,
    pub set_code: Option<String>,
    pub number: Option<String>,
    pub proxy: Option<i64>,
    pub tags: Option<String>,
    pub tags_from: Option<String>,
    pub added_at: Option<i64>,
}

#[derive(Debug, Clone, Default)]
pub struct RawLocation {
    pub id: Option<i64>,
    pub name: Option<String>,
    pub cover: Option<String>,
    pub order: Option<i64>,
    pub created_at: Option<i64>,
}

#[derive(Debug, Clone, Default)]
pub struct RawTag {
    pub key: Option<String>,
    pub label: Option<String>,
    pub color: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct RawShared {
    /// O nome em inglês, normalizado.
    pub key: Option<String>,
    pub quantity: Option<i64>,
}

/// O que entra no banco novo.
#[derive(Debug, Clone, Default)]
pub struct Backup {
    pub content: BackupContent,
    /// O que vale para qualquer escolha.
    pub general: Remarks,
    pub decks: Remarks,
    pub collection: Remarks,
}

/// O que há a dizer de uma parte do arquivo.
#[derive(Debug, Clone, Default)]
pub struct Remarks {
    pub left_out: Sample<LeftOut>,
    pub notices: BackupNotices,
}

impl Remarks {
    fn append(&mut self, other: Self) {
        self.left_out.append(other.left_out);
        self.notices.append(&other.notices);
    }
}

impl Backup {
    /// Se o arquivo tem algo desta escolha, mesmo que nada possa entrar.
    pub fn has(&self, choice: BackupChoice) -> bool {
        let content = &self.content;
        let has_decks = !content.decks.is_empty() || !self.decks.left_out.is_empty();
        let has_collection = !content.collection.is_empty()
            || !content.locations.is_empty()
            || !self.collection.left_out.is_empty();
        (choice.has_decks() && has_decks) || (choice.has_collection() && has_collection)
    }

    /// Só o que foi escolhido, com o que há a dizer dele.
    pub fn choose(self, choice: BackupChoice) -> (BackupContent, Remarks) {
        let (mut content, mut remarks) = (self.content, self.general);
        if choice.has_decks() {
            remarks.append(self.decks);
        } else {
            content.decks.clear();
            content.shared.clear();
        }
        if choice.has_collection() {
            remarks.append(self.collection);
        } else {
            content.collection.clear();
            content.locations.clear();
        }
        (content, remarks)
    }
}

/// Os dados do usuário. A soma deste conteúdo, em JSON, é o que reconhece o mesmo arquivo:
/// ficam fora dela os campos que o aplicativo antigo completa sozinho ao abrir um deck ou
/// um local.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct BackupContent {
    /// Na ordem da tela.
    pub decks: Vec<BackupDeck>,
    pub collection: Vec<BackupOwned>,
    pub locations: Vec<BackupLocation>,
    pub tags: Vec<BackupTag>,
    pub shared: Vec<BackupShared>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BackupDeck {
    pub name: String,
    pub format: Option<String>,
    pub cover: Option<String>,
    pub is_virtual: bool,
    pub created_at: Option<i64>,
    pub cards: Vec<(CardZone, BackupLine)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BackupOwned {
    pub line: BackupLine,
    pub finish: CardFinish,
    pub condition: CardCondition,
    /// Posição em `locations`.
    pub location: Option<usize>,
    pub for_trade: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BackupLine {
    pub name: String,
    #[serde(skip)]
    pub english: Option<String>,
    pub quantity: u32,
    /// O id do Scryfall.
    pub printing: Option<String>,
    /// Coleção e número, para achar a impressão da linha sem id.
    #[serde(skip)]
    pub edition: Option<BackupEdition>,
    /// A mesma, na linha sem id: nessa o aplicativo antigo não mexe.
    pub typed_edition: Option<BackupEdition>,
    /// O usuário ainda não escolheu a edição.
    pub is_pending: bool,
    /// De que carta é. Não vem na linha: quem abre o arquivo procura no catálogo dele.
    #[serde(skip)]
    pub oracle: Option<String>,
    pub proxy: bool,
    /// Só as postas à mão. `None` deixa valer a automática.
    pub tags: Option<Vec<String>>,
    pub added_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BackupEdition {
    pub set_code: String,
    pub number: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BackupLocation {
    pub name: String,
    pub cover: Option<String>,
    pub created_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BackupTag {
    pub key: String,
    pub label: String,
    pub color: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BackupShared {
    pub key: String,
    pub quantity: u32,
}

/// Cor da etiqueta que veio sem nenhuma.
const GRAY: &str = "#888888";
/// Onde o aplicativo antigo punha o que não tinha ordem.
const NO_ORDER: i64 = 999_999;

impl BackupContent {
    pub fn totals(&self) -> BackupTotals {
        let copies = |line: &BackupLine| u64::from(line.quantity);
        let cards = self.decks.iter().flat_map(|deck| &deck.cards);
        BackupTotals {
            decks: count(self.decks.len()),
            deck_copies: cards.map(|(_, line)| copies(line)).sum(),
            collection_lines: count(self.collection.len()),
            collection_copies: self.collection.iter().map(|o| copies(&o.line)).sum(),
        }
    }

    /// As linhas dos decks e as da coleção.
    pub fn lines(&self) -> impl Iterator<Item = &BackupLine> {
        let cards = self.decks.iter().flat_map(|deck| &deck.cards);
        let owned = self.collection.iter().map(|owned| &owned.line);
        cards.map(|(_, line)| line).chain(owned)
    }

    pub fn lines_mut(&mut self) -> impl Iterator<Item = &mut BackupLine> {
        let cards = self.decks.iter_mut().flat_map(|deck| &mut deck.cards);
        let owned = self.collection.iter_mut().map(|owned| &mut owned.line);
        cards.map(|(_, line)| line).chain(owned)
    }
}

impl RawBackup {
    /// `read_tags` lê uma lista de textos em JSON.
    pub fn read(self, read_tags: fn(&str) -> Option<Vec<String>>) -> Backup {
        let mut out = Reader {
            content: BackupContent::default(),
            remarks: Remarks::default(),
            read_tags,
        };
        let places = out.locations(self.locations);
        out.collection(self.collection, places);
        let collection = take(&mut out.remarks);
        out.decks(self.decks, self.cards);
        for shared in self.shared {
            out.shared(&shared);
        }
        let decks = take(&mut out.remarks);
        for tag in self.tags {
            out.tag(&tag);
        }
        let mut general = out.remarks;
        general.notices.wishlist = self.wishlist;
        general.notices.missing = self.missing;
        general.notices.value_days = self.value_days;
        Backup {
            content: out.content,
            general,
            decks,
            collection,
        }
    }
}

struct Reader {
    content: BackupContent,
    /// Da parte que está sendo lida.
    remarks: Remarks,
    read_tags: fn(&str) -> Option<Vec<String>>,
}

/// Onde cada local do arquivo ficou em `BackupContent::locations`.
#[derive(Default)]
struct Places {
    by_id: BTreeMap<i64, usize>,
    by_name: BTreeMap<String, usize>,
}

impl Reader {
    fn locations(&mut self, mut all: Vec<RawLocation>) -> Places {
        all.sort_by_cached_key(|place| {
            let name = place.name.as_deref().unwrap_or_default().to_lowercase();
            (place.order.unwrap_or(NO_ORDER), name, place.id)
        });
        let mut places = Places::default();
        for place in all {
            let Some(name) = filled(place.name.as_ref()) else {
                self.remarks.notices.nameless_places += 1;
                continue;
            };
            let before = self.content.locations.len();
            let at = self.place(&mut places, &name, place.created_at);
            self.remarks.notices.joined_places += u32::from(at < before);
            let cover = self.cover(place.cover.as_ref());
            let new = &mut self.content.locations[at];
            new.cover = new.cover.take().or(cover);
            if let Some(id) = place.id {
                places.by_id.insert(id, at);
            }
        }
        places
    }

    /// O local deste nome. Os que só diferem em acento ou caixa são um só no banco novo.
    fn place(&mut self, places: &mut Places, name: &str, created_at: Option<i64>) -> usize {
        let locations = &mut self.content.locations;
        let at = places.by_name.entry(normalize_name(name));
        *at.or_insert_with(|| {
            locations.push(BackupLocation {
                name: name.to_owned(),
                cover: None,
                created_at: date(created_at),
            });
            locations.len() - 1
        })
    }

    fn decks(&mut self, mut decks: Vec<RawDeck>, cards: Vec<RawCard>) {
        decks.sort_by_key(|deck| {
            let order = deck.order.unwrap_or(NO_ORDER);
            (order, Reverse(deck.created_at), deck.id)
        });
        let mut places = BTreeMap::new();
        for deck in decks {
            if filled(deck.notes.as_ref()).is_some() {
                self.remarks.notices.notes += 1;
            }
            let cover = self.cover(deck.cover.as_ref());
            let decks = &mut self.content.decks;
            if let Some(id) = deck.id {
                places.insert(id, decks.len());
            }
            decks.push(BackupDeck {
                name: filled(deck.name.as_ref()).unwrap_or_else(|| "Sem nome".to_owned()),
                format: filled(deck.format.as_ref()),
                cover,
                is_virtual: is_on(deck.is_virtual),
                created_at: date(deck.created_at),
                cards: Vec::new(),
            });
        }
        for card in cards {
            let deck = card.deck.and_then(|id| places.get(&id).copied());
            let read = match deck {
                Some(_) => zone(&card).and_then(|zone| Ok((zone, self.line(&card.line)?))),
                None => Err(LeftOutReason::NoDeck),
            };
            let decks = &mut self.content.decks;
            match (read, deck) {
                (Ok(card), Some(deck)) => {
                    decks[deck].cards.push(card);
                    self.remarks.notices.finish_unknown += 1;
                }
                (Err(reason), Some(deck)) => {
                    let place = BackupPlace::Deck(decks[deck].name.clone());
                    self.leave(place, &card.line, reason);
                }
                (_, None) => {
                    self.leave(BackupPlace::LostDeck, &card.line, LeftOutReason::NoDeck);
                }
            }
        }
    }

    fn collection(&mut self, all: Vec<RawOwned>, mut places: Places) {
        for owned in all {
            match self.owned(&owned, &mut places) {
                Ok(owned) => self.content.collection.push(owned),
                Err(reason) => self.leave(BackupPlace::Collection, &owned.line, reason),
            }
        }
    }

    fn owned(
        &mut self,
        owned: &RawOwned,
        places: &mut Places,
    ) -> Result<BackupOwned, LeftOutReason> {
        let finish = code(
            owned.finish.as_ref(),
            CardFinish::from_code,
            LeftOutReason::UnknownFinish,
        )?;
        let condition = code(
            owned.condition.as_ref(),
            CardCondition::from_code,
            LeftOutReason::UnknownCondition,
        )?;
        let mut line = self.line(&owned.line)?;
        // Sem a escolha do usuário, o id é só o da carta que a busca mostrou.
        if owned.edition.as_deref() != Some("defined") {
            line.printing = None;
            line.is_pending = true;
        }
        let location = match (owned.location, filled(owned.location_name.as_ref())) {
            (Some(id), _) => {
                let found = places.by_id.get(&id).copied();
                self.remarks.notices.lost_places += u32::from(found.is_none());
                found
            }
            // Com a tabela de locais, o texto é sobra de antes dela.
            (None, Some(name)) if places.by_id.is_empty() => Some(self.place(places, &name, None)),
            (None, _) => None,
        };
        Ok(BackupOwned {
            line,
            finish: finish.unwrap_or_default(),
            condition: condition.unwrap_or_default(),
            location,
            for_trade: is_on(owned.for_trade),
        })
    }

    fn line(&mut self, line: &RawLine) -> Result<BackupLine, LeftOutReason> {
        let name = filled(line.name.as_ref()).ok_or(LeftOutReason::NoName)?;
        let quantity = quantity(line.quantity).filter(|quantity| *quantity > 0);
        let quantity = quantity.ok_or(LeftOutReason::BadQuantity)?;
        let is_manual = line.tags_from.as_deref() == Some("manual");
        let tags = line.tags.as_ref().filter(|_| is_manual);
        let read = tags.and_then(|tags| (self.read_tags)(tags));
        self.remarks.notices.tags += u32::from(tags.is_some() && read.is_none());
        let printing = line.printing.as_deref().and_then(uuid);
        let edition = filled(line.set_code.as_ref()).map(|set| BackupEdition {
            set_code: set.to_lowercase(),
            number: filled(line.number.as_ref()),
        });
        Ok(BackupLine {
            name,
            english: filled(line.english.as_ref()),
            quantity,
            typed_edition: edition.clone().filter(|_| printing.is_none()),
            printing,
            edition,
            is_pending: false,
            oracle: None,
            proxy: is_on(line.proxy),
            tags: read,
            added_at: date(line.added_at),
        })
    }

    /// A capa é o endereço de uma imagem, na rede ou no aparelho, com o id da impressão no
    /// nome do arquivo.
    fn cover(&mut self, address: Option<&String>) -> Option<String> {
        let address = filled(address)?;
        let file = address.rsplit(['/', '\\']).next().unwrap_or_default();
        let id = file.get(..36).and_then(uuid);
        self.remarks.notices.covers += u32::from(id.is_none());
        id
    }

    fn tag(&mut self, tag: &RawTag) {
        let Some(key) = filled(tag.key.as_ref()) else {
            self.remarks.notices.keyless_tags += 1;
            return;
        };
        let label = filled(tag.label.as_ref());
        let label = label.unwrap_or_else(|| key.trim_start_matches("u:").to_owned());
        self.content.tags.push(BackupTag {
            key,
            label,
            color: filled(tag.color.as_ref()).unwrap_or_else(|| GRAY.to_owned()),
        });
    }

    fn shared(&mut self, shared: &RawShared) {
        let key = filled(shared.key.as_ref());
        let reason = match (key.clone(), quantity(shared.quantity)) {
            (Some(key), Some(quantity)) => {
                let shared = BackupShared { key, quantity };
                self.content.shared.push(shared);
                return;
            }
            (None, _) => LeftOutReason::NoName,
            (_, None) => LeftOutReason::BadQuantity,
        };
        self.remarks.left_out.push(LeftOut {
            place: BackupPlace::Shared,
            name: key.unwrap_or_default(),
            quantity: shared.quantity,
            reason,
        });
    }

    fn leave(&mut self, place: BackupPlace, line: &RawLine, reason: LeftOutReason) {
        self.remarks.left_out.push(LeftOut {
            place,
            name: filled(line.name.as_ref()).unwrap_or_default(),
            quantity: line.quantity,
            reason,
        });
    }
}

fn zone(card: &RawCard) -> Result<CardZone, LeftOutReason> {
    let zone = code(
        card.zone.as_ref(),
        CardZone::from_code,
        LeftOutReason::UnknownZone,
    )?;
    Ok(match zone {
        Some(zone) => zone,
        None if is_on(card.sideboard) => CardZone::Side,
        None => CardZone::Main,
    })
}

/// `None` na coluna que a versão do arquivo não tem.
fn code<T>(
    text: Option<&String>,
    parse: fn(&str) -> Option<T>,
    unknown: fn(String) -> LeftOutReason,
) -> Result<Option<T>, LeftOutReason> {
    let parse = |text: &String| parse(text).ok_or_else(|| unknown(text.clone()));
    text.map(parse).transpose()
}

fn filled(text: Option<&String>) -> Option<String> {
    let text = trim(text?);
    (!text.is_empty()).then(|| text.to_owned())
}

fn quantity(number: Option<i64>) -> Option<u32> {
    number.and_then(|number| u32::try_from(number).ok())
}

/// O arquivo tem limite de linhas, muito abaixo deste máximo.
fn count(items: usize) -> u32 {
    u32::try_from(items).unwrap_or(u32::MAX)
}

fn is_on(flag: Option<i64>) -> bool {
    flag.is_some_and(|flag| flag != 0)
}

/// Zero era o valor de quem não tinha data.
fn date(ms: Option<i64>) -> Option<i64> {
    ms.filter(|ms| *ms > 0)
}

fn uuid(text: &str) -> Option<String> {
    let is_dash = |at: usize| matches!(at, 8 | 13 | 18 | 23);
    let mut letters = text.bytes().enumerate();
    let is_uuid = text.len() == 36
        && letters.all(|(at, letter)| {
            if is_dash(at) {
                letter == b'-'
            } else {
                letter.is_ascii_hexdigit()
            }
        });
    is_uuid.then(|| text.to_lowercase())
}
