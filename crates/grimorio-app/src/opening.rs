//! Em que pé está a abertura do banco, visto da página. Sem JavaScript, para ser provado
//! fora do Android.

use grimorio_core::storage::StoreStatus;

/// O estado do banco e as tentativas de abrir.
#[derive(Debug)]
pub struct Opening {
    status: StoreStatus,
    last: Attempt,
}

/// Uma tentativa. Quem a recebe pede a abertura à casca e traz a resposta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub struct Attempt(u32);

impl Opening {
    /// Começa abrindo, com a primeira tentativa.
    pub fn start() -> (Self, Attempt) {
        let first = Attempt(0);
        let opening = Self {
            status: StoreStatus::Opening,
            last: first,
        };
        (opening, first)
    }

    pub fn status(&self) -> &StoreStatus {
        &self.status
    }

    /// A pessoa pediu outra tentativa: a abertura falhou, ou demora.
    pub fn retry(&mut self) -> Option<Attempt> {
        let is_open = self.status == StoreStatus::Ready;
        (!is_open).then(|| self.begin())
    }

    /// O banco caiu, ou alguém precisa dele depois de uma falha. Se já está abrindo, basta
    /// esperar.
    pub fn reopen(&mut self) -> Option<Attempt> {
        let is_opening = self.status == StoreStatus::Opening;
        (!is_opening).then(|| self.begin())
    }

    fn begin(&mut self) -> Attempt {
        self.last = Attempt(self.last.0.wrapping_add(1));
        self.status = StoreStatus::Opening;
        self.last
    }

    /// A resposta de uma tentativa. A falha de uma anterior não conta, porque a seguinte
    /// já está na fila; o banco aberto serve, venha de qual vier.
    pub fn answered(&mut self, attempt: Attempt, status: StoreStatus) {
        if attempt == self.last || status == StoreStatus::Ready {
            self.status = status;
        }
    }
}
