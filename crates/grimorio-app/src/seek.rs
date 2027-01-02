//! Procura, nos quadros da câmera, o código que o computador mostra. Não lê cartas nem guarda imagem:
//! a câmera entrega os quadros a este fio no lugar do leitor, só enquanto a pessoa aponta para o
//! código.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::Duration;

use grimorio_frame::{Eye, RawFrame};
use rqrr::PreparedImage;

use crate::heard::WrongCode;
use crate::invite::Invite;

/// Quanto se descansa entre um quadro e outro: procurar em todos só esquentaria o aparelho.
const REST: Duration = Duration::from_millis(150);

/// O que a procura conta.
#[derive(Debug, PartialEq, Eq)]
pub enum Seen {
    Wrong(WrongCode),
    /// O último: depois dele a procura acaba.
    Found(Invite),
    /// A câmera não mandou quadro nenhum por este tempo. Também é o último.
    Silent,
}

/// Recebe os quadros. Quem o larga acaba a procura.
#[derive(Debug)]
pub struct Seeker {
    frames: Sender<RawFrame>,
    is_free: Arc<AtomicBool>,
}

impl Seeker {
    /// `silence` é quanto se espera por um quadro.
    pub fn start(silence: Duration, tell: impl Fn(Seen) + Send + 'static) -> Self {
        let (frames, inbox) = channel();
        let is_free = Arc::new(AtomicBool::new(true));
        let free = Arc::clone(&is_free);
        // Sem o fio, a fila fecha, e a tela fica como se a câmera não achasse nada.
        let _ = thread::Builder::new()
            .name("grimorio-codigo".into())
            .spawn(move || seek(&inbox, &free, silence, &tell));
        Self { frames, is_free }
    }
}

impl Eye for Seeker {
    fn is_free(&self) -> bool {
        self.is_free.load(Ordering::Acquire)
    }

    fn see(&self, frame: RawFrame) {
        if self.is_free.swap(false, Ordering::AcqRel) {
            let _ = self.frames.send(frame);
        }
    }
}

fn seek(inbox: &Receiver<RawFrame>, is_free: &AtomicBool, silence: Duration, tell: &impl Fn(Seen)) {
    let mut last = None;
    loop {
        let frame = match inbox.recv_timeout(silence) {
            Ok(frame) => frame,
            Err(RecvTimeoutError::Timeout) => return tell(Seen::Silent),
            Err(RecvTimeoutError::Disconnected) => return,
        };
        // Um quadro torto pode derrubar a biblioteca: o próximo serve.
        let texts = catch_unwind(AssertUnwindSafe(|| texts_in(&frame))).unwrap_or_default();
        let mut wrong = None;
        for text in texts {
            match Invite::read(&text) {
                Ok(invite) => return tell(Seen::Found(invite)),
                Err(why) => wrong = Some(why),
            }
        }
        if wrong.is_some() && wrong != last {
            last = wrong;
            wrong.into_iter().map(Seen::Wrong).for_each(tell);
        }
        thread::sleep(REST);
        is_free.store(true, Ordering::Release);
    }
}

/// O texto de cada QR do quadro. Só olha a luz, e em qualquer posição: não precisa girar.
fn texts_in(frame: &RawFrame) -> Vec<String> {
    let (width, height) = (frame.width, frame.height);
    let light = &frame.planes[0];
    let last = |count: usize, step: usize| count.checked_sub(1)?.checked_mul(step);
    let end = last(height, light.row)
        .zip(last(width, light.step))
        .and_then(|(down, across)| down.checked_add(across));
    if end.is_none_or(|end| end >= light.data.len()) {
        return Vec::new();
    }
    let dot = |x: usize, y: usize| light.data[y * light.row + x * light.step];
    let mut image = PreparedImage::prepare_from_greyscale(width, height, dot);
    let codes = image.detect_grids();
    let texts = codes.iter().filter_map(|code| code.decode().ok());
    texts.map(|(_, text)| text).collect()
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::time::Instant;

    use grimorio_frame::RawPlane;

    use super::*;

    /// Um QR inventado, com o endereço 192.168.0.105.
    const CODE: &str = include_str!("seek/code.txt");

    /// O QR no meio de um quadro cinza, com `side` pontos por quadrinho e sobra no fim de cada linha.
    fn frame(side: usize, is_turned: bool) -> RawFrame {
        let (width, height, row) = (640, 480, 656);
        let lines: Vec<&[u8]> = CODE.lines().map(str::as_bytes).collect();
        let count = lines.len() + 8;
        let (left, top) = ((width - count * side) / 2, (height - count * side) / 2);
        let mut data = vec![90; row * height];
        for y in 0..count * side {
            for x in 0..count * side {
                let (x_at, y_at) = (x / side, y / side);
                let (down, across) = if is_turned {
                    (x_at, y_at)
                } else {
                    (y_at, x_at)
                };
                // Girado, e não espelhado: a coluna conta do outro lado.
                let across = if is_turned {
                    count - 1 - across
                } else {
                    across
                };
                let line = down.checked_sub(4).and_then(|down| lines.get(down));
                let dot = across.checked_sub(4).and_then(|own| line?.get(own));
                data[(top + y) * row + left + x] = if dot == Some(&b'#') { 30 } else { 220 };
            }
        }
        RawFrame {
            width,
            height,
            planes: [
                RawPlane { data, row, step: 1 },
                RawPlane::default(),
                RawPlane::default(),
            ],
            ..RawFrame::default()
        }
    }

    fn start(silence: Duration) -> (Seeker, Arc<Mutex<Vec<Seen>>>) {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let own = Arc::clone(&heard);
        let seeker = Seeker::start(silence, move |seen| {
            if let Ok(mut all) = own.lock() {
                all.push(seen);
            }
        });
        (seeker, heard)
    }

    fn wait(is_done: impl Fn() -> bool) -> bool {
        let start = Instant::now();
        while !is_done() {
            if start.elapsed() > Duration::from_secs(5) {
                return false;
            }
            thread::sleep(Duration::from_millis(5));
        }
        true
    }

    #[test]
    fn the_code_is_read_in_any_position() {
        for (side, is_turned) in [(9, false), (5, false), (6, true)] {
            let texts = texts_in(&frame(side, is_turned));
            let found: Vec<_> = texts.iter().map(|own| Invite::read(own)).collect();
            let [Ok(invite)] = &found[..] else {
                panic!("{side} {is_turned}: {}", found.len());
            };
            assert_eq!(invite.address.to_string(), "192.168.0.105");
            assert_eq!((invite.port, invite.code.len()), (53124, 22));
        }
    }

    #[test]
    fn a_frame_that_does_not_fit_has_nothing() {
        assert_eq!(texts_in(&RawFrame::default()), [""; 0]);
        let mut short = frame(9, false);
        short.planes[0].data.truncate(5000);
        assert_eq!(texts_in(&short), [""; 0]);
        let mut huge = frame(9, false);
        huge.planes[0].row = usize::MAX;
        assert_eq!(texts_in(&huge), [""; 0]);
    }

    #[test]
    fn the_search_ends_when_the_code_is_found() {
        let (seeker, heard) = start(Duration::from_secs(60));
        let blank = RawFrame {
            planes: [
                RawPlane {
                    data: vec![90; 656 * 480],
                    row: 656,
                    step: 1,
                },
                RawPlane::default(),
                RawPlane::default(),
            ],
            ..frame(9, false)
        };
        seeker.see(blank);
        assert!(!seeker.is_free(), "um quadro por vez");
        assert!(wait(|| seeker.is_free()));
        seeker.see(frame(9, false));
        assert!(wait(|| heard.lock().is_ok_and(|all| all.len() == 1)));
        let all = heard
            .lock()
            .map_or_default(|mut all| std::mem::take(&mut *all));
        assert!(matches!(all[..], [Seen::Found(_)]));
        thread::sleep(REST * 2);
        assert!(!seeker.is_free(), "achou: nenhum quadro entra mais");
    }

    #[test]
    fn a_camera_without_frames_says_so() {
        let (_seeker, heard) = start(Duration::from_millis(50));
        assert!(wait(|| heard
            .lock()
            .is_ok_and(|all| *all == [Seen::Silent])));
    }
}
