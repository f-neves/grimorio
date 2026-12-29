//! A thread do banco. É a única que abre o arquivo, e atende um pedido por vez, na
//! ordem de chegada.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::mpsc::{Receiver, SendError, Sender, channel};
use std::thread;
use std::time::Duration;

use grimorio_core::storage::{StoreError, StoreStatus};
use grimorio_store::Store;
use rusqlite::Connection;

/// Quem manda pedidos à thread.
#[derive(Debug)]
pub struct Bank(Sender<Job>);

enum Job {
    Call(String, Reply<Result<String, StoreError>>),
    Open(Reply<StoreStatus>),
    /// Só responde: os pedidos de antes já foram atendidos.
    Mark(Sender<()>),
}

type Reply<T> = Box<dyn FnOnce(T) + Send>;

impl Bank {
    /// `open` abre o banco, e `serve` atende um pedido em texto. Nada é aberto antes
    /// do primeiro pedido. `renew` recebe o banco já aberto quando uma página pede para
    /// abrir: ela acabou de carregar, e o que a anterior deixou no meio não continua.
    pub fn start<S>(
        open: impl Fn() -> Result<S, StoreError> + Send + 'static,
        renew: impl Fn(&mut S) + Send + 'static,
        serve: impl Fn(&mut S, &str) -> String + Send + 'static,
    ) -> Self {
        let (sender, jobs) = channel();
        // Sem a thread, a fila fecha e cada pedido volta com erro.
        let _ = thread::Builder::new()
            .name("grimorio-banco".into())
            .spawn(move || attend(&jobs, open, renew, serve));
        Self(sender)
    }

    /// Põe o pedido na fila, sem esperar. O erro é de pedido que o banco não atendeu.
    pub fn call(
        &self,
        call: String,
        reply: impl FnOnce(Result<String, StoreError>) + Send + 'static,
    ) {
        self.send(Job::Call(call, Box::new(reply)));
    }

    /// Responde com o estado do banco. Se a última abertura falhou, tenta outra vez.
    pub fn open(&self, reply: impl FnOnce(StoreStatus) + Send + 'static) {
        self.send(Job::Open(Box::new(reply)));
    }

    /// Espera o que já está na fila, até `limit`. Devolve se deu tempo.
    pub fn settle(&self, limit: Duration) -> bool {
        let (sender, reached) = channel();
        self.send(Job::Mark(sender));
        reached.recv_timeout(limit).is_ok()
    }

    fn send(&self, job: Job) {
        let Err(SendError(job)) = self.0.send(job) else {
            return;
        };
        let error = StoreError::Failed("a thread do banco não está de pé".into());
        match job {
            Job::Call(_, reply) => reply(Err(error)),
            Job::Open(reply) => reply(StoreStatus::Failed(error)),
            Job::Mark(_) => {}
        }
    }
}

/// Abre o arquivo, ou cria um novo.
pub fn open_file(path: &Path) -> Result<Store, StoreError> {
    let conn = Connection::open(path).map_err(|error| StoreError::Failed(error.to_string()))?;
    Store::new(conn)
}

/// O banco do ensaio: vazio, só na memória. Some com o aplicativo, e não sabe do arquivo.
pub fn open_rehearsal() -> Result<Store, StoreError> {
    let conn = Connection::open_in_memory();
    Store::new(conn.map_err(|error| StoreError::Failed(error.to_string()))?)
}

fn attend<S>(
    jobs: &Receiver<Job>,
    open: impl Fn() -> Result<S, StoreError>,
    renew: impl Fn(&mut S),
    serve: impl Fn(&mut S, &str) -> String,
) {
    let open = || {
        caught(&open).unwrap_or_else(|| Err(StoreError::Failed("a abertura do banco caiu".into())))
    };
    // Vazio quando falta abrir: no começo e depois de um pânico.
    let mut store = None;
    for job in jobs {
        match job {
            Job::Call(call, reply) => {
                let answer = match store.get_or_insert_with(open) {
                    Ok(open) => caught(|| serve(open, &call)).ok_or(StoreError::Interrupted),
                    Err(error) => Err(error.clone()),
                };
                if answer == Err(StoreError::Interrupted) {
                    // O pânico já desfez a transação. A conexão não serve mais.
                    store = None;
                }
                reply(answer);
            }
            Job::Open(reply) => {
                store = store.filter(Result::is_ok);
                if let Some(Ok(open)) = &mut store
                    && caught(|| renew(open)).is_none()
                {
                    store = None;
                }
                reply(match store.get_or_insert_with(open) {
                    Ok(_) => StoreStatus::Ready,
                    Err(error) => StoreStatus::Failed(error.clone()),
                });
            }
            Job::Mark(reached) => {
                // Quem esperava pode ter desistido.
                let _ = reached.send(());
            }
        }
    }
}

/// Roda `work` e contém o pânico: sem isso a thread morreria, e a tela ficaria
/// esperando a resposta.
fn caught<T>(work: impl FnOnce() -> T) -> Option<T> {
    catch_unwind(AssertUnwindSafe(work)).ok()
}
