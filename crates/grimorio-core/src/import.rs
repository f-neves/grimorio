//! A importação dos dados do aplicativo e do site antigos: o que há neles e o que deles serve
//! ao banco novo.
//!
//! A origem é um arquivo de backup, que o `grimorio-store` abre, ou a conta, que o
//! `grimorio-sync` baixa. As duas têm as mesmas tabelas. Aqui ficam as regras: de linhas como
//! estavam gravadas ([`RawImport`]) para linhas que podem entrar
//! ([`Import`]), com a conta do que ficou de fora. Nada é adivinhado: valor que não se
//! entende deixa a linha de fora, com o motivo.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::fmt;
use std::mem::take;

use serde::{Deserialize, Serialize};

use crate::collection::LocationId;
use crate::csv::{CardCondition, CardFinish};
use crate::deck_import::CardZone;
use crate::decks::DeckId;
use crate::tags::{GRAY, TagKey, key_label};
use crate::text::{normalize_name, trim};

/// Mais linhas que isto, somadas as tabelas do usuário, não é uma coleção. Vale também para a
/// conta.
pub const MOST_ROWS: u32 = 500_000;
/// E mais decks, locais ou etiquetas que isto, de cada um.
pub const MOST_NAMED: u32 = 5_000;
/// Bytes das anotações de um deck.
pub const MOST_NOTES: u32 = 1_000_000;
/// Quantos itens uma [`Sample`] guarda.
pub const MOST_LISTED: usize = 200;

/// O que da origem entra. As etiquetas do usuário vão com qualquer um.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImportChoice {
    Everything,
    /// Os decks e as cartas marcadas como usadas em vários.
    Decks,
    /// A coleção e os locais.
    Collection,
}

impl ImportChoice {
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
pub struct ImportDone {
    pub summary: ImportSummary,
    pub done_at: i64,
}

/// Vale para um conteúdo e só enquanto o banco está como na pergunta. Quem a faz é o banco: a
/// tela a recebe numa pergunta, como a [`BackupQuestion`](crate::backup::BackupQuestion).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportConfirmation(String);

impl ImportConfirmation {
    /// `content` é a soma do conteúdo, e `state`, o que o banco tinha.
    pub fn new(content: &str, state: &str) -> Self {
        Self(format!("{content} {state}"))
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportTotals {
    pub decks: u32,
    pub deck_copies: u64,
    pub collection_lines: u32,
    pub collection_copies: u64,
}

/// Quanto da origem se repete.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportOverlap {
    /// Decks de mesmo nome.
    pub decks: u32,
    /// Linhas da coleção que se repetem, e as cópias delas na origem. No que está no banco agora,
    /// a carta conta em qualquer local e com ou sem a marca de troca. No que já veio antes, a
    /// linha tem a mesma identidade (ADR 0007).
    pub collection_lines: u32,
    pub collection_copies: u64,
}

impl ImportOverlap {
    /// Conta uma linha da coleção.
    pub fn add(&mut self, owned: &ImportOwned) {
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
pub struct ImportSummary {
    pub decks: Vec<ImportedDeck>,
    /// Linhas da coleção na origem que entraram. No banco podem ser menos: as iguais se
    /// somam.
    pub collection_lines: u32,
    pub collection_copies: u64,
    /// Locais criados. O de nome igual ao de um que já existe não conta.
    pub new_locations: u32,
    pub new_tags: u32,
    /// Etiquetas que estavam nas linhas sem nome na origem, e que aqui não havia.
    pub loose_tags: u32,
    /// Cartas marcadas como usadas em vários decks.
    pub shared: u32,
    pub left_out: Sample<LeftOut>,
    /// Linhas que entraram sem a edição que tinham na origem.
    pub lost_editions: Sample<LostEdition>,
    pub notices: ImportNotices,
}

impl ImportSummary {
    pub fn totals(&self) -> ImportTotals {
        ImportTotals {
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
    /// O nome na origem, se já havia outro deck com ele.
    pub renamed_from: Option<String>,
    pub lines: u32,
    pub copies: u64,
}

/// Uma linha da origem que não entrou.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeftOut {
    pub place: ImportPlace,
    /// Vazio na carta sem nome.
    pub name: String,
    pub quantity: Option<i64>,
    pub reason: LeftOutReason,
}

/// Uma linha com coleção na origem, e às vezes número, que entrou sem edição: não se achou
/// a impressão, ou o aplicativo antigo a tinha como pendente.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LostEdition {
    pub place: ImportPlace,
    pub name: String,
    pub set_code: String,
    pub number: Option<String>,
    pub quantity: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImportPlace {
    /// O nome do deck.
    Deck(String),
    /// Um deck que não está na origem.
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
    /// A origem só tem um pedaço do nome, e nenhuma carta dela o tem.
    UnknownCard,
}

/// O que entrou mudado ou não tem lugar no banco novo. São contagens.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportNotices {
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
    /// Linhas cujas etiquetas o aplicativo antigo pôs sozinho (ramp, remoção). Não entram.
    pub automatic_tags: u32,
    /// Linhas da coleção num local que não está na origem: entram sem local.
    pub lost_places: u32,
    /// Locais que se juntaram a outro da origem, por só diferirem em acento ou caixa.
    pub joined_places: u32,
    /// Locais sem nome. Não entram, e as cartas deles entram sem local.
    pub nameless_places: u32,
    /// Etiquetas sem chave, na lista do usuário ou numa linha. Não entram.
    pub keyless_tags: u32,
    /// Lista de desejos.
    pub wishlist: u32,
    /// Faltantes anotados à mão.
    pub missing: u32,
    /// Dias do histórico de valor.
    pub value_days: u32,
}

impl ImportNotices {
    fn append(&mut self, other: &Self) {
        let Self {
            finish_unknown,
            without_edition,
            without_card,
            covers,
            notes,
            tags,
            automatic_tags,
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
        self.automatic_tags += *automatic_tags;
        self.lost_places += *lost_places;
        self.joined_places += *joined_places;
        self.nameless_places += *nameless_places;
        self.keyless_tags += *keyless_tags;
        self.wishlist += *wishlist;
        self.missing += *missing;
        self.value_days += *value_days;
    }
}

/// As linhas como estão na origem. Coluna que a versão dela não tem é `None`.
#[derive(Debug, Clone, Default)]
pub struct RawImport {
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

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawDeck {
    pub id: Option<i64>,
    pub name: Option<String>,
    pub format: Option<String>,
    pub notes: Option<String>,
    /// Tinha anotações, e elas não couberam: `notes` vem vazio.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub notes_cut: bool,
    #[serde(rename = "cover_uri")]
    pub cover: Option<String>,
    #[serde(rename = "virtual")]
    pub is_virtual: Option<i64>,
    #[serde(rename = "sort_order")]
    pub order: Option<i64>,
    pub created_at: Option<i64>,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawCard {
    /// Só a linha da conta o traz, aqui e nas outras tabelas sem ordem própria.
    pub id: Option<i64>,
    #[serde(rename = "deck_id")]
    pub deck: Option<i64>,
    pub line: RawLine,
    pub zone: Option<String>,
    /// Antes de haver `zone`: 1 no sideboard.
    pub sideboard: Option<i64>,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawOwned {
    pub id: Option<i64>,
    pub line: RawLine,
    pub finish: Option<String>,
    pub condition: Option<String>,
    /// `defined` se o usuário escolheu a edição.
    #[serde(rename = "edition_status")]
    pub edition: Option<String>,
    #[serde(rename = "location_id")]
    pub location: Option<i64>,
    /// Antes de haver a tabela de locais.
    #[serde(rename = "location")]
    pub location_name: Option<String>,
    pub for_trade: Option<i64>,
}

/// O que as linhas do deck e as da coleção têm em comum.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawLine {
    pub name: Option<String>,
    #[serde(rename = "english_name")]
    pub english: Option<String>,
    pub quantity: Option<i64>,
    #[serde(rename = "scryfall_id")]
    pub printing: Option<String>,
    pub set_code: Option<String>,
    #[serde(rename = "collector_number")]
    pub number: Option<String>,
    pub proxy: Option<i64>,
    pub tags: Option<String>,
    #[serde(rename = "tags_src")]
    pub tags_from: Option<String>,
    pub added_at: Option<i64>,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawLocation {
    pub id: Option<i64>,
    pub name: Option<String>,
    #[serde(rename = "cover_uri")]
    pub cover: Option<String>,
    #[serde(rename = "sort_order")]
    pub order: Option<i64>,
    pub created_at: Option<i64>,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawTag {
    pub id: Option<i64>,
    pub key: Option<String>,
    pub label: Option<String>,
    pub color: Option<String>,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawShared {
    /// O nome em inglês, normalizado.
    #[serde(rename = "match_key")]
    pub key: Option<String>,
    #[serde(rename = "real_qty")]
    pub quantity: Option<i64>,
}

/// O conteúdo é do usuário, e não aparece em mensagem nenhuma.
macro_rules! private_debug {
    ($($row:ident)*) => {$(
        impl fmt::Debug for $row {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(stringify!($row))
            }
        }
    )*};
}

private_debug! { RawDeck RawCard RawOwned RawLine RawLocation RawTag RawShared }

/// Uma linha de uma tabela da origem. Em JSON, os campos têm o nome das colunas da conta, e é
/// assim que o banco guarda o que veio dela: o nome aqui muda à vontade, o de lá não.
pub trait RawRow: Serialize {
    const TABLE: ImportTable;

    /// O que a distingue das outras da tabela. Nenhuma linha da conta vem sem isto.
    fn key(&self) -> Option<String>;
}

/// As tabelas do usuário, com o nome que têm na origem em [`code`](Self::code).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ImportTable {
    Decks,
    Cards,
    Collection,
    Locations,
    Tags,
    Shared,
}

impl ImportTable {
    pub fn code(self) -> &'static str {
        match self {
            Self::Decks => "decks",
            Self::Cards => "deck_cards",
            Self::Collection => "collection",
            Self::Locations => "locations",
            Self::Tags => "custom_tags",
            Self::Shared => "multi_deck",
        }
    }
}

fn id_key(id: Option<i64>) -> Option<String> {
    id.map(|id| id.to_string())
}

impl RawRow for RawDeck {
    const TABLE: ImportTable = ImportTable::Decks;

    fn key(&self) -> Option<String> {
        id_key(self.id)
    }
}

impl RawRow for RawCard {
    const TABLE: ImportTable = ImportTable::Cards;

    fn key(&self) -> Option<String> {
        id_key(self.id)
    }
}

impl RawRow for RawOwned {
    const TABLE: ImportTable = ImportTable::Collection;

    fn key(&self) -> Option<String> {
        id_key(self.id)
    }
}

impl RawRow for RawLocation {
    const TABLE: ImportTable = ImportTable::Locations;

    fn key(&self) -> Option<String> {
        id_key(self.id)
    }
}

impl RawRow for RawTag {
    const TABLE: ImportTable = ImportTable::Tags;

    fn key(&self) -> Option<String> {
        id_key(self.id)
    }
}

impl RawRow for RawShared {
    const TABLE: ImportTable = ImportTable::Shared;

    fn key(&self) -> Option<String> {
        self.key.clone()
    }
}

impl RawLine {
    /// As etiquetas, em JSON, se foi o usuário quem as pôs.
    pub fn hand_tags(&self) -> Option<&String> {
        let is_manual = self.tags_from.as_deref() == Some("manual");
        self.tags.as_ref().filter(|_| is_manual)
    }
}

/// Se o usuário escolheu a edição da linha da coleção.
fn is_defined(edition: Option<&String>) -> bool {
    edition.is_some_and(|edition| edition == "defined")
}

/// O que entra no banco novo.
#[derive(Debug, Clone, Default)]
pub struct Import {
    pub content: ImportContent,
    /// O que vale para qualquer escolha.
    pub general: Remarks,
    pub decks: Remarks,
    pub collection: Remarks,
}

/// O que há a dizer de uma parte da origem.
#[derive(Debug, Clone, Default)]
pub struct Remarks {
    pub left_out: Sample<LeftOut>,
    pub notices: ImportNotices,
}

impl Remarks {
    fn append(&mut self, other: Self) {
        self.left_out.append(other.left_out);
        self.notices.append(&other.notices);
    }
}

impl Import {
    /// Se a origem tem algo desta escolha, mesmo que nada possa entrar.
    pub fn has(&self, choice: ImportChoice) -> bool {
        let content = &self.content;
        let has_decks = !content.decks.is_empty() || !self.decks.left_out.is_empty();
        let has_collection = !content.collection.is_empty()
            || !content.locations.is_empty()
            || !self.collection.left_out.is_empty();
        (choice.has_decks() && has_decks) || (choice.has_collection() && has_collection)
    }

    /// Só o que foi escolhido, com o que há a dizer dele.
    pub fn choose(self, choice: ImportChoice) -> (ImportContent, Remarks) {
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
pub struct ImportContent {
    /// Na ordem da tela.
    pub decks: Vec<ImportDeck>,
    pub collection: Vec<ImportOwned>,
    pub locations: Vec<ImportLocation>,
    pub tags: Vec<ImportTag>,
    /// As etiquetas daqui que já vieram desta origem, pela chave que têm lá.
    #[serde(skip)]
    pub known_tags: BTreeMap<String, TagKey>,
    pub shared: Vec<ImportShared>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ImportDeck {
    /// O id na origem. Fica fora da soma, como nos outros tipos.
    #[serde(skip)]
    pub from: Option<i64>,
    /// O deck daqui que recebe as cartas, se já existe. `None` cria um.
    #[serde(skip)]
    pub into: Option<DeckId>,
    pub name: String,
    pub format: Option<String>,
    pub cover: Option<String>,
    pub is_virtual: bool,
    pub created_at: Option<i64>,
    pub cards: Vec<(CardZone, ImportLine)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ImportOwned {
    pub line: ImportLine,
    pub finish: CardFinish,
    pub condition: CardCondition,
    /// Posição em `locations`.
    pub location: Option<usize>,
    pub for_trade: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ImportLine {
    #[serde(skip)]
    pub from: Option<i64>,
    pub name: String,
    #[serde(skip)]
    pub english: Option<String>,
    pub quantity: u32,
    /// O id do Scryfall.
    pub printing: Option<String>,
    /// Coleção e número, para achar a impressão da linha sem id.
    #[serde(skip)]
    pub edition: Option<ImportEdition>,
    /// A mesma, na linha sem id: nessa o aplicativo antigo não mexe.
    pub typed_edition: Option<ImportEdition>,
    /// O usuário ainda não escolheu a edição.
    pub is_pending: bool,
    /// De que carta é. Não vem na linha: quem abre o arquivo de backup procura no catálogo dele.
    #[serde(skip)]
    pub oracle: Option<String>,
    pub proxy: bool,
    /// Só as postas à mão. `None` deixa valer a automática.
    pub tags: Option<Vec<String>>,
    pub added_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ImportEdition {
    pub set_code: String,
    pub number: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ImportLocation {
    /// Os que se juntaram neste.
    #[serde(skip)]
    pub from: Vec<i64>,
    /// O local daqui que recebe as cartas, se já se sabe qual é. `None` procura pelo nome.
    #[serde(skip)]
    pub into: Option<LocationId>,
    pub name: String,
    pub cover: Option<String>,
    pub created_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ImportTag {
    #[serde(skip)]
    pub from: Option<i64>,
    /// A chave da que já veio daqui para cá, mesmo que tenha mudado de nome. `None` a procura
    /// pelo nome.
    #[serde(skip)]
    pub into: Option<TagKey>,
    pub key: String,
    pub label: String,
    pub color: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ImportShared {
    /// A chave como está na origem, que não tem outro id.
    #[serde(skip)]
    pub from: Option<String>,
    pub key: String,
    pub quantity: u32,
}

/// Onde o aplicativo antigo punha o que não tinha ordem.
const NO_ORDER: i64 = 999_999;

impl ImportContent {
    pub fn totals(&self) -> ImportTotals {
        let copies = |line: &ImportLine| u64::from(line.quantity);
        let cards = self.decks.iter().flat_map(|deck| &deck.cards);
        ImportTotals {
            decks: count(self.decks.iter().filter(|deck| deck.into.is_none()).count()),
            deck_copies: cards.map(|(_, line)| copies(line)).sum(),
            collection_lines: count(self.collection.len()),
            collection_copies: self.collection.iter().map(|o| copies(&o.line)).sum(),
        }
    }

    /// As linhas dos decks e as da coleção.
    pub fn lines(&self) -> impl Iterator<Item = &ImportLine> {
        let cards = self.decks.iter().flat_map(|deck| &deck.cards);
        let owned = self.collection.iter().map(|owned| &owned.line);
        cards.map(|(_, line)| line).chain(owned)
    }

    pub fn lines_mut(&mut self) -> impl Iterator<Item = &mut ImportLine> {
        let cards = self.decks.iter_mut().flat_map(|deck| &mut deck.cards);
        let owned = self.collection.iter_mut().map(|owned| &mut owned.line);
        cards.map(|(_, line)| line).chain(owned)
    }
}

impl RawImport {
    /// `read_tags` lê uma lista de textos em JSON.
    pub fn read(self, read_tags: fn(&str) -> Option<Vec<String>>) -> Import {
        let mut out = Reader {
            content: ImportContent::default(),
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
        Import {
            content: out.content,
            general,
            decks,
            collection,
        }
    }
}

struct Reader {
    content: ImportContent,
    /// Da parte que está sendo lida.
    remarks: Remarks,
    read_tags: fn(&str) -> Option<Vec<String>>,
}

/// Onde cada local da origem ficou em `ImportContent::locations`.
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
            new.from.extend(place.id);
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
            locations.push(ImportLocation {
                from: Vec::new(),
                into: None,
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
            if deck.notes_cut || filled(deck.notes.as_ref()).is_some() {
                self.remarks.notices.notes += 1;
            }
            let cover = self.cover(deck.cover.as_ref());
            let decks = &mut self.content.decks;
            if let Some(id) = deck.id {
                places.insert(id, decks.len());
            }
            decks.push(ImportDeck {
                from: deck.id,
                into: None,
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
                Some(_) => zone(&card).and_then(|zone| Ok((zone, self.line(card.id, &card.line)?))),
                None => Err(LeftOutReason::NoDeck),
            };
            let decks = &mut self.content.decks;
            match (read, deck) {
                (Ok(card), Some(deck)) => {
                    decks[deck].cards.push(card);
                    self.remarks.notices.finish_unknown += 1;
                }
                (Err(reason), Some(deck)) => {
                    let place = ImportPlace::Deck(decks[deck].name.clone());
                    self.leave(place, &card.line, reason);
                }
                (_, None) => {
                    self.leave(ImportPlace::LostDeck, &card.line, LeftOutReason::NoDeck);
                }
            }
        }
    }

    fn collection(&mut self, all: Vec<RawOwned>, mut places: Places) {
        for owned in all {
            match self.owned(&owned, &mut places) {
                Ok(owned) => self.content.collection.push(owned),
                Err(reason) => self.leave(ImportPlace::Collection, &owned.line, reason),
            }
        }
    }

    fn owned(
        &mut self,
        owned: &RawOwned,
        places: &mut Places,
    ) -> Result<ImportOwned, LeftOutReason> {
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
        let mut line = self.line(owned.id, &owned.line)?;
        // Sem a escolha do usuário, o id é só o da carta que a busca mostrou.
        if !is_defined(owned.edition.as_ref()) {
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
        Ok(ImportOwned {
            line,
            finish: finish.unwrap_or_default(),
            condition: condition.unwrap_or_default(),
            location,
            for_trade: is_on(owned.for_trade),
        })
    }

    fn line(&mut self, from: Option<i64>, line: &RawLine) -> Result<ImportLine, LeftOutReason> {
        let name = filled(line.name.as_ref()).ok_or(LeftOutReason::NoName)?;
        let quantity = quantity(line.quantity).filter(|quantity| *quantity > 0);
        let quantity = quantity.ok_or(LeftOutReason::BadQuantity)?;
        let tags = line.hand_tags();
        let mut read = tags.and_then(|tags| (self.read_tags)(tags));
        self.remarks.notices.tags += u32::from(tags.is_some() && read.is_none());
        if let Some(tags) = &mut read {
            tags.retain(|key| {
                let is_keyless = key.trim().is_empty();
                self.remarks.notices.keyless_tags += u32::from(is_keyless);
                !is_keyless
            });
        }
        let is_automatic = tags.is_none() && line.tags.as_ref().is_some_and(|tags| tags != "[]");
        self.remarks.notices.automatic_tags += u32::from(is_automatic);
        let printing = line.printing.as_deref().and_then(uuid);
        let edition = filled(line.set_code.as_ref()).map(|set| ImportEdition {
            set_code: set.to_lowercase(),
            number: filled(line.number.as_ref()),
        });
        Ok(ImportLine {
            from,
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
        let label = label.unwrap_or_else(|| key_label(&key));
        self.content.tags.push(ImportTag {
            from: tag.id,
            into: None,
            key,
            label,
            color: filled(tag.color.as_ref()).unwrap_or_else(|| GRAY.to_owned()),
        });
    }

    fn shared(&mut self, shared: &RawShared) {
        let key = filled(shared.key.as_ref());
        let reason = match (key.clone(), quantity(shared.quantity)) {
            (Some(key), Some(quantity)) => {
                let from = shared.key.clone();
                let shared = ImportShared {
                    from,
                    key,
                    quantity,
                };
                self.content.shared.push(shared);
                return;
            }
            (None, _) => LeftOutReason::NoName,
            (_, None) => LeftOutReason::BadQuantity,
        };
        self.remarks.left_out.push(LeftOut {
            place: ImportPlace::Shared,
            name: key.unwrap_or_default(),
            quantity: shared.quantity,
            reason,
        });
    }

    fn leave(&mut self, place: ImportPlace, line: &RawLine, reason: LeftOutReason) {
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

/// O id que o Scryfall aceita: UUID da versão 4. Por causa de um que não é, ele recusa o
/// pedido inteiro.
pub fn is_scryfall_id(id: &str) -> bool {
    let has = |at: usize, wanted: &[u8]| id.as_bytes().get(at).is_some_and(|b| wanted.contains(b));
    uuid(id).is_some() && has(14, b"4") && has(19, b"89abAB")
}

/// O id de uma impressão, em minúsculas, se o Scryfall o aceitaria. O zerado tem a forma de um
/// e não é de carta nenhuma.
pub fn scryfall_id(text: &str) -> Option<String> {
    uuid(text).filter(|id| is_scryfall_id(id))
}

/// O texto em minúsculas, se tem a forma de um uuid.
pub fn uuid(text: &str) -> Option<String> {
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
