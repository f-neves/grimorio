//! O backup do aplicativo antigo, como a tela o manda e o que ela recebe de volta. O que dele
//! serve ao banco novo está em [`import`](crate::import).

use serde::{Deserialize, Serialize};

use crate::collection::ImportId;
use crate::import::{ImportChoice, ImportConfirmation, ImportDone, ImportOverlap, ImportTotals};
use crate::storage::Reply;

/// A última versão que o aplicativo antigo gravou, no `user_version` do arquivo.
pub const LAST_VERSION: u32 = 31;
/// A frase do `Invalid` de quando a tentativa já trouxe outro conteúdo ou outra escolha. Por ela a
/// tela sabe que é só criar outra tentativa.
pub const ATTEMPT_TAKEN: &str = "esta tentativa já trouxe outros dados";
/// Tamanho máximo do arquivo, em bytes.
pub const MOST_BYTES: u32 = 500 * 1024 * 1024;

/// Importa o backup do aplicativo antigo. O arquivo vai em pedaços, na ordem.
pub trait BackupStore {
    /// Começa a receber um arquivo deste tamanho. O que chegava antes é largado.
    fn begin(&self, bytes: u32) -> Reply<()>;
    /// O pedaço seguinte, em base64. `at` é o byte do arquivo em que ele começa: o que não
    /// encaixa no anterior é recusado.
    fn append(&self, at: u32, part: String) -> Reply<()>;
    /// Lê o que chegou e diz o que há nele, seja qual for a escolha. Não grava nada, e o que
    /// foi lido espera o `finish`. De novo, devolve o mesmo, sem ler outra vez.
    fn read(&self) -> Reply<ImportTotals>;
    /// Lê o que chegou, se o `read` não leu, e grava o que foi escolhido, numa transação só. Não apaga nem troca
    /// nada do que já existe.
    ///
    /// Se o banco já tem decks ou coleção, do que foi escolhido, só grava com a confirmação
    /// que vem na pergunta. Depois da pergunta, o arquivo lido espera a resposta: não é
    /// preciso mandá-lo de novo.
    ///
    /// `attempt` é um uuid que a tela cria antes e mantém ao tentar outra vez, também com o sim.
    /// Se ele já entrou com este conteúdo e esta escolha, ou não há arquivo à espera, nada é
    /// gravado de novo, e o arquivo é largado. Se entrou com outros, é `Invalid` com
    /// [`ATTEMPT_TAKEN`], nada é gravado, e o arquivo continua à espera.
    fn finish(
        &self,
        attempt: ImportId,
        choice: ImportChoice,
        confirmation: Option<ImportConfirmation>,
    ) -> Reply<BackupAnswer>;
    /// Larga o arquivo e libera a memória dele.
    fn cancel(&self) -> Reply<()>;
    /// Se esta tentativa entrou. É o que a tela pergunta quando a resposta do `finish` se perde.
    fn entered(&self, attempt: ImportId) -> Reply<Option<BackupEntered>>;
    /// Quando entrou o último backup, em milissegundos desde 1970. Só para mostrar: o relógio do
    /// aparelho pode voltar.
    fn last(&self) -> Reply<Option<i64>>;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BackupAnswer {
    Done(ImportDone),
    /// Nada foi gravado.
    Ask(BackupQuestion),
    /// Esta tentativa já tinha entrado, e nada foi gravado agora.
    Already(BackupEntered),
}

/// Uma tentativa que entrou.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupEntered {
    /// Quando, em milissegundos desde 1970.
    pub at: i64,
    /// O que entrou com ela. `None` se o registro não se lê.
    pub totals: Option<ImportTotals>,
}

/// O banco já tem decks ou coleção, de outro backup, de uma lista, da conta ou postos à mão.
/// Se forem os mesmos do arquivo, os decks se repetiriam e a coleção dobraria.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupQuestion {
    /// Quando entrou o último backup, se houve.
    pub last_at: Option<i64>,
    /// O que entrou com ele. `None` também quando o registro dele não se lê.
    pub last: Option<ImportTotals>,
    /// O que há neste arquivo inteiro, seja qual for a escolha.
    pub new: ImportTotals,
    /// Se já entrou um arquivo com este mesmo conteúdo.
    pub same_content: Option<SameContent>,
    /// O que deste arquivo já tinha vindo em backups anteriores. `None` se o registro de
    /// algum deles não se lê: não se sabe.
    pub came_before: Option<ImportOverlap>,
    /// O que deste arquivo está no banco agora, venha de onde vier.
    pub is_here: ImportOverlap,
    /// Vai de volta em `finish` se o usuário confirmar.
    pub confirmation: ImportConfirmation,
}

/// O arquivo de mesmo conteúdo que já entrou, inteiro ou em parte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SameContent {
    /// Quando, na última vez.
    pub at: i64,
    /// O que entrou dele, somadas as vezes. `None` se o registro de alguma não se lê.
    pub entered: Option<ImportChoice>,
}
