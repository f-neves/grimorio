//! A fila de gravações de uma tela.
//!
//! Vai uma gravação por vez ao banco. Enquanto isso a tela já mostra o que foi
//! pedido: o que se vê é sempre o que está gravado com as pendentes aplicadas. Se uma
//! falha, só ela sai, e as outras seguem.
//!
//! O banco promete responder a todo pedido, então a fila espera sem prazo e nunca
//! repete sozinha: a gravação pode ter entrado. Quem demora aparece no aviso de
//! [`Waiting`]. A leitura corre por fora e não segura as gravações.

use std::{collections::HashSet, sync::Arc};

use grimorio_core::storage::{Reply, StoreError};
use leptos::{prelude::*, task::spawn_local};

use crate::{
    Notices,
    failure::{Failure, Retry},
    waiting::{Kind, PATIENCE, Wait, Waiting},
};

/// O que uma gravação faz com o que a tela mostra.
pub(crate) type Change<S> = Arc<dyn Fn(&mut S) + Send + Sync>;
pub(crate) type Ask<S> = Arc<dyn Fn(&S) -> Reply<Settled<S>> + Send + Sync>;

/// O que uma gravação muda: ids de decks ou de cartas.
pub(crate) type Targets = Arc<HashSet<String>>;

pub(crate) fn one(target: &str) -> Targets {
    Arc::new(HashSet::from([target.to_owned()]))
}

/// O que se sabe de uma gravação.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Fate {
    /// Na fila, no banco ou sem resposta: ainda não se sabe.
    Waiting,
    Saved,
    /// Não entrou.
    Failed,
    /// O banco caiu, e não dá para dizer se entrou.
    Unknown,
}

/// Como mostrar o que ainda não foi gravado.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mark {
    Creating,
    Saving,
    Deleting,
}

/// A mudança está no que o banco tem agora? Recebe o que se sabia antes de pedir e o
/// que a leitura trouxe. `None` quando não dá para dizer: aí não se oferece repetir.
pub(crate) type Landed<S> = Arc<dyn Fn(&S, &S) -> Option<bool> + Send + Sync>;

/// Diz o que a resposta perdida diria.
pub(crate) type Recovered<S> = Arc<dyn Fn(&S) + Send + Sync>;

/// Para a mudança que, feita de novo, não muda nada.
pub(crate) fn landed_by<S: Clone + PartialEq + 'static>(preview: Change<S>) -> Landed<S> {
    Arc::new(move |_, now| {
        let mut again = now.clone();
        preview(&mut again);
        Some(again == *now)
    })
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
    /// De que deck ela é, ou de que carta.
    pub(crate) name: String,
    /// O que ela muda. Uma gravação mais nova no mesmo alvo impede repetir esta.
    pub(crate) targets: Targets,
    pub(crate) mark: Mark,
    pub(crate) preview: Change<S>,
    /// Pede ao banco. Recebe o que está gravado, já com esta mudança.
    pub(crate) send: Ask<S>,
    /// Serve quando o banco cai antes de responder: a gravação pode ter entrado.
    pub(crate) landed: Landed<S>,
    /// A resposta traz algo para a pessoa. Se a gravação entrou sem ela, pede de novo:
    /// só para a que, repetida, não muda nada.
    pub(crate) needs_answer: bool,
    /// A gravação entrou, e a resposta se perdeu. Recebe o que se sabia antes de pedir, para dizer
    /// o que a resposta diria.
    pub(crate) recovered: Option<Recovered<S>>,
    /// Para quem pediu acompanhar. As outras só avisam quando falham.
    pub(crate) fate: Option<ArcRwSignal<Fate>>,
}

impl<S> Write<S> {
    fn tell(&self, now: Fate) {
        if let Some(fate) = &self.fate {
            fate.set(now);
        }
    }
}

impl<S> Clone for Write<S> {
    fn clone(&self) -> Self {
        Self {
            title: self.title,
            name: self.name.clone(),
            targets: self.targets.clone(),
            mark: self.mark,
            preview: self.preview.clone(),
            send: self.send.clone(),
            landed: self.landed.clone(),
            needs_answer: self.needs_answer,
            recovered: self.recovered.clone(),
            fate: self.fate.clone(),
        }
    }
}

/// Por que a tela não tem o que mostrar.
#[derive(Clone, PartialEq)]
pub(crate) enum Missing {
    Loading,
    Failed(StoreError),
}

/// Em que pé está a conversa com o banco.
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
    /// A gravação que ficou sem resposta, e o que se sabia antes dela. Continua na tela
    /// até a leitura dizer se entrou.
    doubtful: RwSignal<Option<(Write<S>, S)>>,
    known: Memo<Option<S>>,
    progress: StoredValue<Progress>,
    /// Guardados à parte: a fila é copiada para todo lado.
    notices: StoredValue<Notices>,
}

impl<S: Send + Sync + 'static> Clone for Writes<S> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S: Send + Sync + 'static> Copy for Writes<S> {}

impl<S: Clone + PartialEq + Send + Sync + 'static> Writes<S> {
    pub(crate) fn new(read: impl Fn() -> Reply<S> + 'static, notices: &Notices) -> Self {
        let saved = RwSignal::new(None::<S>);
        let error = RwSignal::new(None::<StoreError>);
        let pending = RwSignal::new(Vec::<(Wait, Write<S>)>::new());
        let doubtful = RwSignal::new(None::<(Write<S>, S)>);
        let known = Memo::new(move |_| {
            let mut state = saved.get()?;
            doubtful.with(|doubtful| {
                if let Some((write, _)) = doubtful {
                    (write.preview)(&mut state);
                }
            });
            pending.with(|pending| {
                for (_, write) in pending {
                    (write.preview)(&mut state);
                }
            });
            Some(state)
        });
        Self {
            read: StoredValue::new_local(Box::new(read)),
            saved,
            error,
            pending,
            doubtful,
            known,
            progress: StoredValue::new(Progress {
                is_writing: false,
                is_held: false,
                must_read: false,
                reading: None,
            }),
            notices: StoredValue::new(*notices),
        }
    }

    fn waiting(self) -> Waiting {
        self.notices.with_value(|notices| notices.waiting)
    }

    fn failure(self) -> Failure {
        self.notices.with_value(|notices| notices.failure)
    }

    /// Tira o "Tentar de novo" da gravação que falhou: repetida, gravaria o que já mudou.
    pub(crate) fn drop_retry(self, fate: &ArcRwSignal<Fate>) {
        self.failure().drop_retry(fate);
    }

    /// A leitura não chegou, ou a última falhou.
    pub(crate) fn missing(self) -> Option<Missing> {
        let access = self.failure().access;
        match self.error.get() {
            // Quando o banco abrir, a leitura é refeita.
            Some(_) if access.is_coming() => Some(Missing::Loading),
            Some(error) => Some(Missing::Failed(error)),
            None => self.known.with(Option::is_none).then_some(Missing::Loading),
        }
    }

    /// O gravado, com as pendentes. Continua aqui quando a última leitura falha: quem
    /// mostra uma lista confere antes o [`missing`](Self::missing).
    pub(crate) fn known(self) -> Memo<Option<S>> {
        self.known
    }

    /// Esta gravação ficou sem resposta, e a tela ainda não sabe se ela entrou?
    pub(crate) fn is_doubtful(self, target: &str) -> bool {
        self.doubtful
            .with(|doubtful| matches!(doubtful, Some((write, _)) if write.targets.contains(target)))
    }

    /// O que está pendente neste alvo. Excluir pesa mais do que mudar.
    pub(crate) fn mark(self, target: &str) -> Option<Mark> {
        let doubtful = self.doubtful.read();
        let pending = self.pending.read();
        let doubtful = doubtful.iter().map(|(write, _)| write);
        let writes = doubtful.chain(pending.iter().map(|(_, write)| write));
        let mut marks = writes
            .filter(|w| w.targets.contains(target))
            .map(|w| w.mark);
        let first = marks.next()?;
        let mut all = [first].into_iter().chain(marks);
        Some(all.find(|mark| *mark != Mark::Saving).unwrap_or(first))
    }

    /// Falta gravar alguma coisa, ou saber se foi gravada?
    pub(crate) fn is_writing(self) -> bool {
        !self.pending.read().is_empty() || self.doubtful.read().is_some()
    }

    /// Há leitura ou gravação em curso?
    pub(crate) fn is_busy(self) -> bool {
        untrack(|| self.is_writing()) || self.progress.with_value(|now| now.reading.is_some())
    }

    /// Leva ao que está gravado uma mudança que outra fila gravou. A leitura em curso
    /// pode ter saído antes dela, e é refeita.
    pub(crate) fn amend(self, change: impl FnOnce(&mut S)) {
        self.saved.update(|saved| {
            if let Some(saved) = saved {
                change(saved);
            }
        });
        if self.progress.with_value(|now| now.reading.is_some()) {
            self.progress.update_value(|now| now.must_read = true);
        }
    }

    /// Lê de novo, depois das gravações pendentes.
    pub(crate) fn load(self) {
        if self.error.with_untracked(Option::is_some) {
            self.error.set(None);
        }
        self.progress.update_value(|now| now.must_read = true);
        self.run();
    }

    /// O banco abriu ou falhou: o que a tela mostra pode não valer mais. Se nenhuma tela
    /// pediu a leitura, ou se ela já espera a resposta, não faz nada.
    pub(crate) fn reread(self) {
        let is_used = self.saved.with_untracked(Option::is_some)
            || self.error.with_untracked(Option::is_some);
        if is_used && self.progress.with_value(|now| now.reading.is_none()) {
            self.load();
        }
    }

    /// Põe uma gravação na fila.
    pub(crate) fn push(self, write: Write<S>) {
        self.failure().outdate(&write.targets);
        write.tell(Fate::Waiting);
        let wait = self.waiting().start(Kind::Write);
        self.pending.update(|pending| pending.push((wait, write)));
        self.run();
    }

    /// Manda a próxima ao banco, se for a hora.
    fn run(self) {
        if self.progress.with_value(|now| now.is_writing)
            || self.progress.with_value(|now| now.is_held)
        {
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
        } else if self.progress.with_value(|now| now.must_read) {
            self.read();
        }
    }

    fn read(self) {
        self.progress.update_value(|now| now.must_read = false);
        self.forget_reading();
        let wait = self.waiting().start(Kind::Read);
        self.progress.update_value(|now| now.reading = Some(wait));
        let reply = self.read.with_value(|read| read());
        spawn_local(async move {
            let reply = reply.await;
            // O deck pode já ter saído da memória, com esta leitura trocada por outra.
            if self.progress.try_with_value(|now| now.reading) != Some(Some(wait)) {
                return;
            }
            self.forget_reading();
            match reply {
                Ok(state) => {
                    self.settle_doubt(Some(&state));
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
        let reading = self.progress.with_value(|now| now.reading);
        self.progress.update_value(|now| now.reading = None);
        if let Some(wait) = reading {
            self.waiting().end(wait);
        }
        reading.is_some()
    }

    /// Resolve a gravação sem resposta pelo que a leitura trouxe. Se ela entrou, não há
    /// o que avisar. Só se sabe que repetir é seguro quando se vê que não entrou.
    fn settle_doubt(self, now: Option<&S>) {
        if self.doubtful.with_untracked(Option::is_none) {
            return;
        }
        let doubtful = self.doubtful.try_update(Option::take).flatten();
        let Some((write, before)) = doubtful else {
            return;
        };
        match now.and_then(|now| (write.landed)(&before, now)) {
            Some(true) => {
                if let Some(recovered) = &write.recovered {
                    recovered(&before);
                }
                write.tell(Fate::Saved);
                if write.needs_answer && self.is_newest(&write) {
                    self.push(write);
                }
            }
            landed => self.report(write, &StoreError::Interrupted, landed.is_some()),
        }
    }

    /// Nada na fila mexe no mesmo alvo?
    fn is_newest(self, write: &Write<S>) -> bool {
        self.pending.with_untracked(|pending| {
            let mut newer = pending.iter();
            newer.all(|(_, newer)| newer.targets.is_disjoint(&write.targets))
        })
    }

    fn report(self, write: Write<S>, error: &StoreError, can_repeat: bool) {
        write.tell(if can_repeat {
            Fate::Failed
        } else {
            Fate::Unknown
        });
        let again = write.clone();
        let retry: Retry = Arc::new(move || {
            self.failure().access.revive();
            self.push(again.clone());
        });
        let retry = (self.is_newest(&write) && can_repeat).then_some(retry);
        self.failure().report(write, error, retry);
    }

    /// As gravações podem seguir.
    fn release(self) {
        self.settle_doubt(None);
        self.progress.update_value(|now| now.is_held = false);
        self.run();
    }

    async fn write(self, write: Write<S>) {
        let before = self.saved.get_untracked();
        let reply = match before.clone() {
            Some(mut state) => {
                (write.preview)(&mut state);
                (write.send)(&state).await
            }
            // Só se grava sobre o que já se leu.
            None => Err(StoreError::Failed("gravação antes da leitura".to_owned())),
        };
        self.pending.update(|pending| {
            for (wait, _) in pending.drain(..1) {
                self.waiting().end(wait);
            }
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
                write.tell(Fate::Saved);
                (settled.then)();
            }
            Err(error) => {
                // O que falhou pode ter falhado por o banco já não ser o que a tela
                // pensa: a próxima gravação espera a leitura.
                self.progress.update_value(|now| now.is_held = true);
                match before.filter(|_| error == StoreError::Interrupted) {
                    Some(before) => self.doubtful.set(Some((write, before))),
                    None => self.report(write, &error, true),
                }
                self.read();
                let held = self.progress.with_value(|now| now.reading);
                set_timeout(
                    move || {
                        // O deck pode já ter saído da memória.
                        let reading = self.progress.try_with_value(|now| now.reading);
                        if held.is_some() && reading == Some(held) {
                            self.release();
                        }
                    },
                    PATIENCE,
                );
            }
        }
    }
}
