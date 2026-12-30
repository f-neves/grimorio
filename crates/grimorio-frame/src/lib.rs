//! A passagem do quadro da câmera, do Kotlin para o Rust, e mais nada.
//!
//! É a única crate do repositório sem o `forbid(unsafe_code)`, por causa do nome que o Java procura.
//! Os pontos são copiados: nenhum endereço da câmera sobrevive à chamada. Quem recebe confere os
//! tamanhos antes de ler.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use jni::JNIEnv;
use jni::objects::{JByteArray, JClass, JIntArray};
use jni::sys::{JNI_FALSE, JNI_TRUE, jboolean};

/// Um dos três planos do quadro, como a câmera o mandou.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawPlane {
    pub data: Vec<u8>,
    /// De uma linha à seguinte, e de um ponto ao seguinte, em bytes.
    pub row: usize,
    pub step: usize,
}

/// Um quadro da câmera em YUV 4:2:0. Os tamanhos são os que o Kotlin disse, sem conferir.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawFrame {
    pub width: usize,
    pub height: usize,
    /// Quanto girar para a imagem ficar em pé, em graus, no sentido do relógio.
    pub degrees: i32,
    /// A luz, o azul e o vermelho.
    pub planes: [RawPlane; 3],
    /// Quanto custou copiá-lo, do lado do Kotlin e do daqui.
    pub copying: Duration,
}

/// Quem lê os quadros.
pub trait Eye: Send {
    /// Se pode receber um agora. Se não pode, o quadro nem é copiado.
    fn is_free(&self) -> bool;
    /// Volta logo: quem chama é a thread da câmera.
    fn see(&self, frame: RawFrame);
}

static EYE: Mutex<Option<Box<dyn Eye>>> = Mutex::new(None);

/// Quem lê daqui em diante. Toma o lugar do anterior.
pub fn set_eye(eye: Box<dyn Eye>) {
    *EYE.lock().unwrap_or_else(PoisonError::into_inner) = Some(eye);
}

/// Se há quem leia agora.
fn is_free() -> bool {
    let work = || {
        let eye = EYE.lock().unwrap_or_else(PoisonError::into_inner);
        eye.as_ref().is_some_and(|eye| eye.is_free())
    };
    catch_unwind(work).unwrap_or(false)
}

/// Quantos números acompanham o quadro: largura, altura, graus, a linha e o passo de cada plano, e os
/// microssegundos que a cópia já levou no Kotlin.
const SIZES: usize = 10;

/// Entrega o quadro que `copy` traz. Devolve se alguém o recebeu. Pânico não passa daqui.
fn hand<E>(copy: impl FnOnce() -> Result<Option<RawFrame>, E>) -> Result<bool, E> {
    let work = || {
        let eye = EYE.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(eye) = eye.as_ref().filter(|eye| eye.is_free()) else {
            return Ok(false);
        };
        let Some(frame) = copy()? else {
            return Ok(false);
        };
        eye.see(frame);
        Ok(true)
    };
    catch_unwind(AssertUnwindSafe(work)).unwrap_or(Ok(false))
}

/// Junta os números aos pontos. `None` se algum número é negativo.
fn frame_of(sizes: [i32; SIZES], [light, blue, red]: [Vec<u8>; 3]) -> Option<RawFrame> {
    let [width, height, degrees, ..] = sizes;
    let size = |number: i32| usize::try_from(number).ok();
    let plane = |data, at: usize| {
        Some(RawPlane {
            data,
            row: size(sizes[at])?,
            step: size(sizes[at + 1])?,
        })
    };
    Some(RawFrame {
        width: size(width)?,
        height: size(height)?,
        degrees,
        planes: [plane(light, 3)?, plane(blue, 5)?, plane(red, 7)?],
        copying: Duration::from_micros(u64::try_from(sizes[9]).ok()?),
    })
}

fn copied(
    env: &JNIEnv<'_>,
    sizes: &JIntArray<'_>,
    planes: [&JByteArray<'_>; 3],
) -> jni::errors::Result<Option<RawFrame>> {
    let start = Instant::now();
    let mut numbers = [0; SIZES];
    env.get_int_array_region(sizes, 0, &mut numbers)?;
    let [light, blue, red] = planes.map(|plane| env.convert_byte_array(plane));
    let frame = frame_of(numbers, [light?, blue?, red?]);
    Ok(frame.map(|frame| RawFrame {
        copying: frame.copying + start.elapsed(),
        ..frame
    }))
}

/// `FrameLink.isFree`, do Kotlin: com o leitor ocupado, o quadro nem se copia lá.
#[expect(
    unsafe_code,
    reason = "o Java acha a função pelo nome, e só este nome a exporta"
)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_neves_grimorio_dev_FrameLink_isFree(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jboolean {
    if is_free() { JNI_TRUE } else { JNI_FALSE }
}

/// `FrameLink.push`, do Kotlin. `true` se o quadro foi aceito. Nenhum erro daqui vira exceção lá.
#[expect(
    unsafe_code,
    reason = "o Java acha a função pelo nome, e só este nome a exporta"
)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_neves_grimorio_dev_FrameLink_push<'a>(
    env: JNIEnv<'a>,
    _class: JClass<'a>,
    sizes: JIntArray<'a>,
    light: JByteArray<'a>,
    blue: JByteArray<'a>,
    red: JByteArray<'a>,
) -> jboolean {
    match hand(|| copied(&env, &sizes, [&light, &blue, &red])) {
        Ok(true) => JNI_TRUE,
        Ok(false) => JNI_FALSE,
        Err(_) => {
            // Um vetor menor do que se esperava deixa uma exceção à espera de quem chamou.
            let _ = env.exception_clear();
            JNI_FALSE
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;

    #[test]
    fn numbers_go_to_their_places() {
        let planes = || [vec![1], vec![2, 3], vec![4]];
        let frame = frame_of([1280, 960, 90, 1280, 1, 640, 2, 641, 3, 1500], planes());
        let plane = |data: &[u8], row, step| RawPlane {
            data: data.to_vec(),
            row,
            step,
        };
        let wanted = RawFrame {
            width: 1280,
            height: 960,
            degrees: 90,
            planes: [
                plane(&[1], 1280, 1),
                plane(&[2, 3], 640, 2),
                plane(&[4], 641, 3),
            ],
            copying: Duration::from_micros(1500),
        };
        assert_eq!(frame, Some(wanted));
        for at in [0, 1, 3, 4, 5, 6, 7, 8, 9] {
            let mut sizes = [1; SIZES];
            sizes[at] = -1;
            assert_eq!(frame_of(sizes, planes()), None, "número {at}");
        }
    }

    #[derive(Default)]
    struct Fake {
        is_free: AtomicBool,
        falls: AtomicBool,
        seen: Mutex<Vec<RawFrame>>,
    }

    struct Shared(Arc<Fake>);

    impl Eye for Shared {
        fn is_free(&self) -> bool {
            self.0.is_free.load(Ordering::Relaxed)
        }

        fn see(&self, frame: RawFrame) {
            assert!(!self.0.falls.load(Ordering::Relaxed), "caiu");
            if let Ok(mut seen) = self.0.seen.lock() {
                seen.push(frame);
            }
        }
    }

    /// Um teste só: quem lê é um para o processo inteiro.
    #[test]
    fn only_a_free_eye_gets_the_frame_and_a_fall_stays_here() {
        let frame = || Ok::<_, ()>(Some(RawFrame::default()));
        let count = |fake: &Fake| fake.seen.lock().map(|seen| seen.len()).ok();
        assert_eq!(hand(frame), Ok(false), "ninguém ouve");
        assert!(!is_free());

        let fake = Arc::new(Fake::default());
        set_eye(Box::new(Shared(Arc::clone(&fake))));
        let mut is_copied = false;
        let got = hand(|| {
            is_copied = true;
            frame()
        });
        assert_eq!((got, is_copied), (Ok(false), false), "ocupado não copia");
        assert!(!is_free());

        fake.is_free.store(true, Ordering::Relaxed);
        assert!(is_free());
        assert_eq!(hand(frame), Ok(true));
        assert_eq!(hand(|| Ok::<_, ()>(None)), Ok(false), "quadro que não bate");
        assert_eq!(hand(|| Err(7)), Err(7));
        assert_eq!(count(&fake), Some(1));

        fake.falls.store(true, Ordering::Relaxed);
        assert_eq!(hand(frame), Ok(false), "o pânico não passa");
        fake.falls.store(false, Ordering::Relaxed);
        assert_eq!(hand(frame), Ok(true), "e o seguinte volta a entrar");
    }
}
