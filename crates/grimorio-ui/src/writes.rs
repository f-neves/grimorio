//! A fila de gravações de uma tela.
//!
//! Vai uma gravação por vez ao banco. Enquanto isso a tela já mostra o que foi
//! pedido: o que se vê é sempre o que está gravado com as pendentes aplicadas. Se uma
//! falha, só ela sai, e as outras seguem.

use std::sync::Arc;

use grimorio_core::storage::{Reply, StoreError};
use leptos::{prelude::*, task::spawn_local};

use crate::failure::{Failure, Retry};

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
            target: self.target.clone(),
            mark: self.mark,
            preview: self.preview.clone(),
            send: self.send.clone(),
        }
    }
}

/// O que uma tela lê e grava. Vive com o aplicativo: a resposta pode chegar depois
/// que a pessoa mudou de tela.
pub(crate) struct Writes<S: Send + Sync + 'static> {
    read: StoredValue<Box<dyn Fn() -> Reply<S>>, LocalStorage>,
    /// O que está no banco. `None` antes da primeira resposta.
    saved: RwSignal<Option<Result<S, StoreError>>>,
    /// A primeira é a que está no banco agora.
    pending: RwSignal<Vec<Write<S>>>,
    shown: Memo<Option<Result<S, StoreError>>>,
    must_read: StoredValue<bool>,
    busy: StoredValue<bool>,
    failure: Failure,
}

impl<S: Send + Sync + 'static> Clone for Writes<S> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S: Send + Sync + 'static> Copy for Writes<S> {}

impl<S: Clone + PartialEq + Send + Sync + 'static> Writes<S> {
    pub(crate) fn new(read: impl Fn() -> Reply<S> + 'static, failure: Failure) -> Self {
        let saved = RwSignal::new(None::<Result<S, StoreError>>);
        let pending = RwSignal::new(Vec::<Write<S>>::new());
        let shown = Memo::new(move |_| {
            let mut state = saved.get();
            if let Some(Ok(state)) = &mut state {
                pending.with(|pending| pending.iter().for_each(|write| (write.preview)(state)));
            }
            state
        });
        Self {
            read: StoredValue::new_local(Box::new(read)),
            saved,
            pending,
            shown,
            must_read: StoredValue::new(false),
            busy: StoredValue::new(false),
            failure,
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
                    .filter(|w| w.target == target)
                    .map(|w| w.mark)
            };
            marks()
                .find(|mark| *mark != Mark::Saving)
                .or(marks().next())
        })
    }

    /// Lê de novo, depois das gravações pendentes. Depois de um erro, mostra que está
    /// lendo.
    pub(crate) fn load(self) {
        if self
            .saved
            .with_untracked(|saved| matches!(saved, Some(Err(_))))
        {
            self.saved.set(None);
        }
        self.must_read.set_value(true);
        self.run();
    }

    /// Põe uma gravação na fila.
    pub(crate) fn push(self, write: Write<S>) {
        self.failure.outdate(&write.target);
        self.pending.update(|pending| pending.push(write));
        self.run();
    }

    fn run(self) {
        if self.busy.get_value() {
            return;
        }
        self.busy.set_value(true);
        spawn_local(async move {
            loop {
                let next = self
                    .pending
                    .with_untracked(|pending| pending.first().cloned());
                match next {
                    Some(write) => self.write(write).await,
                    None if self.must_read.get_value() => self.read().await,
                    None => break,
                }
            }
            self.busy.set_value(false);
        });
    }

    async fn read(self) {
        self.must_read.set_value(false);
        let reply = self.read.with_value(|read| read()).await;
        self.saved.set(Some(reply));
    }

    async fn write(self, write: Write<S>) {
        // Sem saber o que está gravado, a mudança não tem sobre o que valer.
        if !self
            .saved
            .with_untracked(|saved| matches!(saved, Some(Ok(_))))
        {
            self.read().await;
        }
        let reply = match self.saved.get_untracked() {
            Some(Ok(mut state)) => {
                (write.preview)(&mut state);
                (write.send)(&state).await
            }
            Some(Err(error)) => Err(error),
            None => return,
        };
        let is_newest = self.pending.try_update(|pending| {
            pending.drain(..1);
            pending.iter().all(|newer| newer.target != write.target)
        });
        match reply {
            Ok(settled) => {
                self.saved.update(|saved| {
                    if let Some(Ok(saved)) = saved {
                        (settled.change)(saved);
                    }
                });
                (settled.then)();
            }
            Err(error) => {
                self.must_read.set_value(true);
                let (title, target) = (write.title, write.target.clone());
                let retry: Retry = Arc::new(move || self.push(write.clone()));
                let retry = (is_newest == Some(true)).then_some(retry);
                self.failure.report(title, target, &error, retry);
            }
        }
    }
}
