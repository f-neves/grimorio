//! A conta do site antigo, já baixada pela página, a caminho do banco daqui (ADR 0009).
//!
//! Só se traz da conta para cá: nada aqui grava nela.

use serde::{Deserialize, Serialize};

use crate::import::{
    ImportChoice, ImportConfirmation, ImportDone, ImportOverlap, ImportTable, ImportTotals,
    RawCard, RawDeck, RawLocation, RawOwned, RawShared, RawTag, Sample,
};
use crate::storage::Reply;

/// Grava o que se leu da conta. As linhas vão em partes, e o banco só mexe no que é do usuário
/// quando todas chegaram.
///
/// Decks e coleção têm cada um a sua primeira vez. Nela, a parte entra inteira. Depois, da
/// mesma conta só entram os decks que nunca vieram: o resto do que mudou lá é só relatado.
pub trait AccountStore {
    /// Começa a receber a conta deste usuário, com este total de linhas. O que chegava antes
    /// é largado.
    fn begin(&self, account: String, rows: u32) -> Reply<()>;
    /// Mais linhas, de uma tabela.
    fn append(&self, part: AccountPart) -> Reply<()>;
    /// Diz o que a conta trouxe, já vindo antes ou não. Não grava nada, e as linhas esperam o
    /// `finish`. De novo, devolve o mesmo, sem contar outra vez.
    fn read(&self) -> Reply<AccountContent>;
    /// Grava o que foi escolhido, numa transação só, ou pergunta. Depois da pergunta, as
    /// linhas esperam a resposta: não é preciso mandá-las de novo.
    fn finish(
        &self,
        choice: ImportChoice,
        confirmation: Option<ImportConfirmation>,
    ) -> Reply<AccountAnswer>;
    /// Larga o que chegou.
    fn cancel(&self) -> Reply<()>;
    /// Quando entrou algo desta conta pela última vez, em milissegundos desde 1970.
    fn last(&self, account: String) -> Reply<Option<i64>>;
}

/// Linhas de uma tabela da conta.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum AccountPart {
    Decks(Vec<RawDeck>),
    Cards(Vec<RawCard>),
    Collection(Vec<RawOwned>),
    Locations(Vec<RawLocation>),
    Tags(Vec<RawTag>),
    Shared(Vec<RawShared>),
}

/// O que serve do que a conta trouxe. `None` é a tabela que não trouxe linha nenhuma: pode ser
/// acesso negado, e não se sabe o que há nela.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountContent {
    pub decks: Option<u32>,
    /// `None` também quando nenhuma carta que veio é de um dos decks que vieram.
    pub deck_copies: Option<u64>,
    pub collection_lines: Option<u32>,
    pub collection_copies: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccountAnswer {
    /// Não veio linha nenhuma, e nada foi gravado. Não prova que a conta está vazia: o acesso
    /// negado se parece com isto.
    Empty,
    Done(ImportDone),
    /// Nada foi gravado.
    Ask(AccountQuestion),
}

/// O que se achou na conta, antes de gravar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountQuestion {
    /// Quando entrou algo desta conta pela última vez, se entrou.
    pub last_at: Option<i64>,
    /// Do que foi escolhido, o que nunca veio desta conta e entra inteiro.
    pub first: Option<ImportChoice>,
    /// O que entra com o sim: a parte de `first` e os decks que nunca vieram.
    pub new: ImportTotals,
    /// Os nomes dos decks que entram.
    pub new_decks: Sample<String>,
    /// Decks que tinham vindo sem carta nenhuma e agora as recebem. Só os que continuam vazios
    /// aqui.
    pub filled_decks: Sample<String>,
    /// Entram decks, e a conta não mostrou carta de deck nenhuma. Pode ser acesso negado: com o
    /// sim, eles entram vazios e recebem as cartas quando elas vierem.
    pub is_without_cards: bool,
    /// Quanto do que entra já está no banco, venha de onde vier.
    pub is_here: ImportOverlap,
    /// O que mudou na conta desde que veio, e não entra.
    pub changes: AccountChanges,
    /// Vai de volta em `finish` se o usuário confirmar. `None` se não há o que entrar.
    pub confirmation: Option<ImportConfirmation>,
}

/// A conta de agora contra o que veio dela, nas partes escolhidas que já vieram. Compara com a
/// linha como entrou, e não com a última leitura: o que não entrou continua sendo dito.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountChanges {
    /// Decks que mudaram lá, neles ou nas cartas.
    pub changed_decks: Sample<String>,
    /// Decks que vieram e não estão mais lá.
    pub gone_decks: Sample<String>,
    /// Decks que vieram, foram apagados aqui e continuam lá. Não voltam.
    pub deleted_here: Sample<String>,
    /// Decks em que não se sabe se as anotações mudaram, porque agora ou antes elas não couberam.
    /// Só por elas, nenhum entra em `changed_decks`.
    pub unknown_notes: Sample<String>,
    /// Cartas dos decks que vieram, menos as dos apagados aqui ou lá.
    pub cards: RowChanges,
    pub collection: RowChanges,
    /// As cartas de `collection`.
    pub collection_names: Sample<String>,
    /// Locais, etiquetas e cartas usadas em vários decks.
    pub others: RowChanges,
    /// Tabelas que tinham linhas e agora vieram vazias. Pode ser acesso negado: as linhas
    /// delas não contam como apagadas.
    pub emptied: Vec<ImportTable>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RowChanges {
    pub new: u32,
    pub changed: u32,
    pub gone: u32,
}
