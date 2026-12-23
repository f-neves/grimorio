//! Os pedidos da página que ainda não têm resposta. Todo pedido termina: com a
//! resposta do banco ou com o erro que diz por que ela não vem.

use std::collections::{BTreeMap, VecDeque};

use futures_channel::oneshot::{Receiver, Sender, channel};
use grimorio_core::storage::{StoreError, StoreStatus};

type Answer = Result<String, StoreError>;

/// Um pedido numerado, pronto para ir ao worker.
pub type Numbered = (u32, String);

#[derive(Debug)]
pub struct Desk {
    status: StoreStatus,
    next: u32,
    /// Feitos enquanto o banco abria, na ordem.
    held: VecDeque<(Numbered, Sender<Answer>)>,
    /// Já com o worker.
    sent: BTreeMap<u32, Sender<Answer>>,
}

impl Default for Desk {
    fn default() -> Self {
        Self {
            status: StoreStatus::Opening,
            next: 0,
            held: VecDeque::new(),
            sent: BTreeMap::new(),
        }
    }
}

impl Desk {
    pub fn status(&self) -> &StoreStatus {
        &self.status
    }

    /// Recebe um pedido. Devolve onde a resposta chega e, com o banco aberto, o
    /// que mandar ao worker agora.
    pub fn ask(&mut self, call: String) -> (Receiver<Answer>, Option<Numbered>) {
        let (sender, receiver) = channel();
        if let Some(error) = self.refusal() {
            finish(sender, Err(error));
            return (receiver, None);
        }
        let id = self.next;
        self.next = self.next.wrapping_add(1);
        if self.status == StoreStatus::Ready {
            self.sent.insert(id, sender);
            return (receiver, Some((id, call)));
        }
        self.held.push_back(((id, call), sender));
        (receiver, None)
    }

    pub fn answer(&mut self, id: u32, answer: String) {
        if let Some(sender) = self.sent.remove(&id) {
            finish(sender, Ok(answer));
        }
    }

    /// Muda o estado. Devolve os pedidos que esperavam, para mandar na ordem.
    pub fn set_status(&mut self, status: StoreStatus) -> Vec<Numbered> {
        self.status = status;
        if let Some(error) = self.refusal() {
            for (_, sender) in self.held.drain(..) {
                finish(sender, Err(error.clone()));
            }
        }
        if self.status != StoreStatus::Ready {
            return Vec::new();
        }
        let held = std::mem::take(&mut self.held);
        let send = |((id, call), sender)| {
            self.sent.insert(id, sender);
            (id, call)
        };
        held.into_iter().map(send).collect()
    }

    /// O worker morreu. Não se sabe se os pedidos que estavam com ele entraram.
    pub fn interrupt(&mut self) {
        for (_, sender) in std::mem::take(&mut self.sent) {
            finish(sender, Err(StoreError::Interrupted));
        }
    }

    /// O worker está abrindo o banco ou tem pedido por responder?
    pub fn is_busy(&self) -> bool {
        self.status == StoreStatus::Opening || !self.sent.is_empty()
    }

    /// Por que o banco não atende agora.
    fn refusal(&self) -> Option<StoreError> {
        match &self.status {
            StoreStatus::Opening | StoreStatus::Ready => None,
            StoreStatus::InOtherTab(_) => Some(StoreError::InUse),
            StoreStatus::Failed(error) => Some(error.clone()),
        }
    }
}

/// As quedas do worker. Uma se conserta abrindo outro; várias seguidas, não.
#[derive(Debug, Default)]
pub struct Falls(Vec<f64>);

impl Falls {
    /// Quantas quedas em [`Self::WINDOW`] ainda abrem outro worker.
    const LIMIT: usize = 3;
    /// Em milissegundos.
    const WINDOW: f64 = 60_000.0;

    /// Anota uma queda na hora `now`, em milissegundos. Diz se vale abrir outro.
    pub fn may_restart(&mut self, now: f64) -> bool {
        self.0.retain(|fall| (now - fall).abs() < Self::WINDOW);
        self.0.push(now);
        self.0.len() <= Self::LIMIT
    }
}

/// Quem pediu pode ter desistido de esperar.
fn finish(sender: Sender<Answer>, answer: Answer) {
    let _ = sender.send(answer);
}

#[cfg(test)]
mod tests {
    use super::{Answer, Desk, Falls};
    use futures_channel::oneshot::Receiver;
    use grimorio_core::storage::{StoreError, StoreStatus, TakeOver};

    fn got(receiver: &mut Receiver<Answer>) -> Option<Answer> {
        receiver.try_recv().unwrap()
    }

    #[test]
    fn calls_wait_for_the_store_in_order() {
        let mut desk = Desk::default();
        let (mut one, sent) = desk.ask("um".into());
        assert_eq!(sent, None);
        let (mut two, _) = desk.ask("dois".into());
        assert_eq!(got(&mut one), None);
        let sent = desk.set_status(StoreStatus::Ready);
        assert_eq!(sent, [(0, "um".to_owned()), (1, "dois".to_owned())]);
        let (mut three, sent) = desk.ask("três".into());
        assert_eq!(sent, Some((2, "três".to_owned())));
        // Respostas fora de ordem não se trocam, e a repetida não faz nada.
        desk.answer(2, "c".into());
        desk.answer(0, "a".into());
        desk.answer(0, "x".into());
        desk.answer(1, "b".into());
        assert_eq!(got(&mut one), Some(Ok("a".to_owned())));
        assert_eq!(got(&mut two), Some(Ok("b".to_owned())));
        assert_eq!(got(&mut three), Some(Ok("c".to_owned())));
    }

    #[test]
    fn only_falls_close_together_stop_the_restarts() {
        let mut falls = Falls::default();
        assert_eq!(
            [0.0, 1.0, 2.0, 3.0].map(|at| falls.may_restart(at)),
            [true, true, true, false]
        );
        assert!(falls.may_restart(60_003.0));
        let mut falls = Falls::default();
        assert!((0..20).all(|n| falls.may_restart(f64::from(n) * 25_000.0)));
    }

    #[test]
    fn every_call_ends() {
        let away = StoreStatus::InOtherTab(TakeOver::NotAsked);
        let failed = StoreStatus::Failed(StoreError::Unsupported);
        for (status, error) in [(away, StoreError::InUse), (failed, StoreError::Unsupported)] {
            let mut desk = Desk::default();
            let (mut held, _) = desk.ask(String::new());
            assert_eq!(desk.set_status(status), []);
            let (mut refused, sent) = desk.ask(String::new());
            assert_eq!(sent, None);
            assert_eq!(got(&mut held), Some(Err(error.clone())));
            assert_eq!(got(&mut refused), Some(Err(error)));
        }
    }

    #[test]
    fn a_dead_worker_interrupts_only_what_it_had() {
        let mut desk = Desk::default();
        desk.set_status(StoreStatus::Ready);
        let (mut sent, _) = desk.ask(String::new());
        desk.interrupt();
        assert_eq!(got(&mut sent), Some(Err(StoreError::Interrupted)));
        desk.set_status(StoreStatus::Opening);
        let (mut held, _) = desk.ask("novo".into());
        desk.interrupt();
        assert_eq!(got(&mut held), None);
        assert_eq!(desk.set_status(StoreStatus::Ready), [(1, "novo".into())]);
    }

    #[test]
    fn a_sent_call_still_gets_the_answer_after_the_store_leaves() {
        let mut desk = Desk::default();
        assert!(desk.is_busy());
        desk.set_status(StoreStatus::Ready);
        assert!(!desk.is_busy());
        let (mut sent, _) = desk.ask(String::new());
        desk.set_status(StoreStatus::InOtherTab(TakeOver::NotAsked));
        assert!(desk.is_busy());
        desk.answer(0, "feito".into());
        assert!(!desk.is_busy());
        assert_eq!(got(&mut sent), Some(Ok("feito".to_owned())));
    }
}
