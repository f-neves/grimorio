//! A abertura do banco vista da página, com a thread de verdade do outro lado.

#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::unwrap_used, reason = "teste")]

use std::sync::Mutex;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use grimorio_app::bank::Bank;
use grimorio_app::opening::{Attempt, Opening};
use grimorio_core::storage::{StoreError, StoreStatus};

fn failure(detail: &str) -> StoreError {
    StoreError::Failed(detail.into())
}

fn ask(bank: &Bank, attempt: Attempt) -> Receiver<(Attempt, StoreStatus)> {
    let (sender, answer) = channel();
    bank.open(move |status| sender.send((attempt, status)).unwrap());
    answer
}

fn receive(opening: &mut Opening, answer: &Receiver<(Attempt, StoreStatus)>) {
    let (attempt, status) = answer.recv_timeout(Duration::from_secs(30)).unwrap();
    opening.answered(attempt, status);
}

/// A primeira abertura fica presa, a pessoa pede outra, e só então a primeira responde.
#[test]
fn retrying_a_stuck_opening_opens_again() {
    let (release, held) = channel::<Result<(), StoreError>>();
    let held = Mutex::new(held);
    let open = move || held.lock().unwrap().recv().unwrap();
    let bank = Bank::start(open, |(): &mut ()| (), |(): &mut (), _: &str| String::new());

    let (mut opening, first) = Opening::start();
    let first = ask(&bank, first);
    let second = ask(&bank, opening.retry().unwrap());
    assert_eq!(*opening.status(), StoreStatus::Opening);

    release.send(Err(failure("preso"))).unwrap();
    receive(&mut opening, &first);
    // A tela continua esperando, porque a outra tentativa já está na fila.
    assert_eq!(*opening.status(), StoreStatus::Opening);
    release.send(Ok(())).unwrap();
    receive(&mut opening, &second);
    assert_eq!(*opening.status(), StoreStatus::Ready);
}

#[test]
fn a_late_opening_that_works_is_enough() {
    let (mut opening, first) = Opening::start();
    let second = opening.retry().unwrap();
    opening.answered(first, StoreStatus::Ready);
    assert_eq!(*opening.status(), StoreStatus::Ready);
    opening.answered(second, StoreStatus::Ready);
    assert_eq!(*opening.status(), StoreStatus::Ready);
    // Aberto, não há o que tentar.
    assert_eq!(opening.retry(), None);
}

#[test]
fn the_last_attempt_that_fails_is_told() {
    let (mut opening, first) = Opening::start();
    let second = opening.retry().unwrap();
    opening.answered(first, StoreStatus::Failed(failure("uma")));
    opening.answered(second, StoreStatus::Failed(failure("outra")));
    assert_eq!(*opening.status(), StoreStatus::Failed(failure("outra")));

    let third = opening.reopen().unwrap();
    assert_eq!(*opening.status(), StoreStatus::Opening);
    // Quem precisa do banco enquanto ele abre espera; a pessoa pode insistir.
    assert_eq!(opening.reopen(), None);
    assert!(opening.retry().is_some_and(|fourth| fourth != third));
}
