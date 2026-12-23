//! Um trabalho com prazo.

use std::future::poll_fn;
use std::pin::pin;
use std::task::Poll;

/// `None` se `late` acaba antes de `work`, que é largado onde estiver.
pub(crate) async fn before<T>(
    late: impl Future<Output = ()>,
    work: impl Future<Output = T>,
) -> Option<T> {
    let mut late = pin!(late);
    let mut work = pin!(work);
    poll_fn(|cx| match work.as_mut().poll(cx) {
        Poll::Ready(done) => Poll::Ready(Some(done)),
        Poll::Pending => late.as_mut().poll(cx).map(|()| None),
    })
    .await
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::future::poll_fn;
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};

    use super::before;

    /// Pronto quando o relógio de mentira chega à hora.
    async fn at(clock: &Cell<u32>, time: u32) {
        poll_fn(|_| {
            if clock.get() < time {
                Poll::Pending
            } else {
                Poll::Ready(())
            }
        })
        .await;
    }

    /// O trabalho que acaba em `work`, com prazo de 3: a resposta e a hora dela.
    fn run(work: u32) -> (Option<&'static str>, u32) {
        let clock = Cell::new(0);
        let work = async {
            at(&clock, work).await;
            "pronto"
        };
        let mut all = pin!(before(at(&clock, 3), work));
        loop {
            let mut cx = Context::from_waker(Waker::noop());
            if let Poll::Ready(answer) = all.as_mut().poll(&mut cx) {
                return (answer, clock.get());
            }
            clock.set(clock.get() + 1);
        }
    }

    #[test]
    fn the_work_has_until_the_deadline() {
        assert_eq!(run(0), (Some("pronto"), 0));
        assert_eq!(run(2), (Some("pronto"), 2));
        // Os dois na mesma hora: o trabalho feito não se joga fora.
        assert_eq!(run(3), (Some("pronto"), 3));
        // Um que não acaba nunca não segura o banco.
        assert_eq!(run(u32::MAX), (None, 3));
    }
}
