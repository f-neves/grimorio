//! A fila de gravações de uma tela.
//!
//! Vai uma gravação por vez ao banco. Enquanto isso a tela já mostra o que foi
//! pedido: o que se vê é sempre o que está gravado com as pendentes aplicadas. Se uma
//! falha, só ela sai, e as outras seguem.
//!
//! O banco promete responder a todo pedido, então a fila espera sem prazo e nunca
//! repete sozinha: a gravação pode ter entrado. Quem demora aparece no aviso de
//! [`Waiting`]. A leitura corre por fora e não segura as gravações.

use std::sync::Arc;

use grimorio_core::storage::{Reply, StoreError};
use leptos::{prelude::*, task::spawn_local};

use crate::{
    failure::{Failure, Retry},
    waiting::{Kind, PATIENCE, Wait, Waiting},
};

/// O que uma gravação faz com o que a tela mostra.
pub(crate) type Change<S> = Arc<dyn Fn(&mut S) + Send + Sync>;
pub(crate) type Ask<S> = Arc<dyn Fn(&S) -> Reply<Settled<S>> + Send + Sync>;

/// Como mostrar o que ainda não foi gravado.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mark {
    Creating,
    Saving,
    Deleting,
}

/// O que fazer quando o banco confirma.
pub(crate) struct Settled<S> {
    /// Leva ao que está gravado o que o banco respondeu.
    pub(crate) change: Box<dyn FnOnce(&mut S)>,
    /// Roda depois, com a tela já certa.
    pub(crate) then: Box<dyn FnOnce()>,
}

pub(crate) struct Write<S> {
    /// O que dizer se falhar.
    pub(crate) title: &'static str,
    /// De que deck ela é.
    pub(crate) name: String,
    /// O que ela muda. Uma gravação mais nova no mesmo alvo impede repetir esta.
    pub(crate) target: String,
    pub(crate) mark: Mark,
    pub(crate) preview: Change<S>,
    /// Pede ao banco. Recebe o que está gravado, já com esta mudança.
    pub(crate) send: Ask<S>,
}

impl<S> Clone for Write<S> {
    fn clone(&self) -> Self {
        Self {
            title: self.title,
            name: self.name.clone(),
            target: self.target.clone(),
            mark: self.mark,
            preview: self.preview.clone(),
            send: self.send.clone(),
        }
    }
}

/// Em que pé está a conversa com o banco.
#[derive(Clone, Copy, Default)]
struct Progress {
    /// Há uma gravação no banco.
    is_writing: bool,
    /// Uma gravação falhou: as outras esperam a leitura, mas não para sempre.
    is_held: bool,
    must_read: bool,
    /// A leitura em curso. As anteriores não contam mais.
    reading: Option<Wait>,
}

/// O que uma tela lê e grava. Vive com o aplicativo: a resposta pode chegar depois
/// que a pessoa mudou de tela.
pub(crate) struct Writes<S: Send + Sync + 'static> {
    read: StoredValue<Box<dyn Fn() -> Reply<S>>, LocalStorage>,
    /// O que está no banco, pela última notícia. `None` antes da primeira.
    saved: RwSignal<Option<S>>,
    /// A última leitura falhou.
    error: RwSignal<Option<StoreError>>,
    /// A primeira é a que está no banco agora.
    pending: RwSignal<Vec<(Wait, Write<S>)>>,
    shown: Memo<Option<Result<S, StoreError>>>,
    progress: StoredValue<Progress>,
    failure: Failure,
    waiting: Waiting,
}

impl<S: Send + Sync + 'static> Clone for Writes<S> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S: Send + Sync + 'static> Copy for Writes<S> {}

impl<S: Clone + PartialEq + Send + Sync + 'static> Writes<S> {
    pub(crate) fn new(
        read: impl Fn() -> Reply<S> + 'static,
        failure: Failure,
        waiting: Waiting,
    ) -> Self {
        let saved = RwSignal::new(None::<S>);
        let error = RwSignal::new(None::<StoreError>);
        let pending = RwSignal::new(Vec::<(Wait, Write<S>)>::new());
        let shown = Memo::new(move |_| {
            if let Some(error) = error.get() {
                return Some(Err(error));
            }
            let mut state = saved.get()?;
            pending.with(|pending| {
                for (_, write) in pending {
                    (write.preview)(&mut state);
                }
            });
            Some(Ok(state))
        });
        Self {
            read: StoredValue::new_local(Box::new(read)),
            saved,
            error,
            pending,
            shown,
            progress: StoredValue::new(Progress::default()),
            failure,
            waiting,
        }
    }

    /// O que a tela mostra: o gravado, com as pendentes.
    pub(crate) fn shown(self) -> Memo<Option<Result<S, StoreError>>> {
        self.shown
    }

    /// O que está pendente neste alvo. Excluir pesa mais do que mudar.
    pub(crate) fn mark(self, target: &str) -> Option<Mark> {
        self.pending.with(|pending| {
            let marks = || {
                pending
                    .iter()
                    .filter(|(_, w)| w.target == target)
                    .map(|(_, w)| w.mark)
            };
            marks()
                .find(|mark| *mark != Mark::Saving)
                .or(marks().next())
        })
    }

    /// Lê de novo, depois das gravações pendentes.
    pub(crate) fn load(self) {
        if self.error.with_untracked(Option::is_some) {
            self.error.set(None);
        }
        self.progress.update_value(|now| now.must_read = true);
        self.run();
    }

    /// Põe uma gravação na fila.
    pub(crate) fn push(self, write: Write<S>) {
        self.failure.outdate(&write.target);
        let wait = self.waiting.start(Kind::Write);
        self.pending.update(|pending| pending.push((wait, write)));
        self.run();
    }

    /// Manda a próxima ao banco, se for a hora.
    fn run(self) {
        if self.progress.get_value().is_writing || self.progress.get_value().is_held {
            return;
        }
        let next = self
            .pending
            .with_untracked(|pending| pending.first().map(|(_, write)| write.clone()));
        if let Some(write) = next {
            self.progress.update_value(|now| now.is_writing = true);
            spawn_local(async move {
                self.write(write).await;
                self.progress.update_value(|now| now.is_writing = false);
                self.run();
            });
        } else if self.progress.get_value().must_read {
            self.read();
        }
    }

    fn read(self) {
        self.progress.update_value(|now| now.must_read = false);
        self.forget_reading();
        let wait = self.waiting.start(Kind::Read);
        self.progress.update_value(|now| now.reading = Some(wait));
        let reply = self.read.with_value(|read| read());
        spawn_local(async move {
            let reply = reply.await;
            if self.progress.get_value().reading != Some(wait) {
                return;
            }
            self.forget_reading();
            match reply {
                Ok(state) => {
                    self.saved.set(Some(state));
                    self.error.set(None);
                }
                Err(error) => self.error.set(Some(error)),
            }
            self.release();
        });
    }

    /// A resposta da leitura em curso não interessa mais. Diz se havia uma.
    fn forget_reading(self) -> bool {
        let reading = self.progress.get_value().reading;
        self.progress.update_value(|now| now.reading = None);
        if let Some(wait) = reading {
            self.waiting.end(wait);
        }
        reading.is_some()
    }

    /// As gravações podem seguir.
    fn release(self) {
        self.progress.update_value(|now| now.is_held = false);
        self.run();
    }

    async fn write(self, write: Write<S>) {
        let reply = match self.saved.get_untracked() {
            Some(mut state) => {
                (write.preview)(&mut state);
                (write.send)(&state).await
            }
            // Só se grava sobre o que já se leu.
            None => Err(StoreError::Failed("gravação antes da leitura".to_owned())),
        };
        let mut is_newest = false;
        self.pending.update(|pending| {
            for (wait, _) in pending.drain(..1) {
                self.waiting.end(wait);
            }
            is_newest = pending
                .iter()
                .all(|(_, newer)| newer.target != write.target);
        });
        // A leitura em curso pode ter saído antes desta gravação.
        if self.forget_reading() || self.error.with_untracked(Option::is_some) {
            self.progress.update_value(|now| now.must_read = true);
        }
        match reply {
            Ok(settled) => {
                self.saved.update(|saved| {
                    if let Some(saved) = saved {
                        (settled.change)(saved);
                    }
                });
                (settled.then)();
            }
            Err(error) => {
                // O que falhou pode ter falhado por o banco já não ser o que a tela
                // pensa: a próxima gravação espera a leitura.
                self.progress.update_value(|now| now.is_held = true);
                self.read();
                let held = self.progress.get_value().reading;
                set_timeout(
                    move || {
                        if held.is_some() && self.progress.get_value().reading == held {
                            self.release();
                        }
                    },
                    PATIENCE,
                );
                let again = write.clone();
                let retry: Retry = Arc::new(move || self.push(again.clone()));
                let retry = is_newest.then_some(retry);
                self.failure.report(write, &error, retry);
            }
        }
    }
}
