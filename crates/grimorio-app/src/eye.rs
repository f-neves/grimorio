//! O fio do leitor. É o único que tem a sessão e o índice, e faz tudo em ordem: ler o quadro,
//! decidir, ler a linha da direita e responder quando o prazo passa.
//!
//! Um quadro por vez. O que chega com o leitor ocupado se perde, não faz fila.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use grimorio_core::scan::{Limits, Moment, Print, ScanIndex, TextLine};
use grimorio_core::storage::StoreError;
use grimorio_frame::{Eye, RawFrame};
use grimorio_reader::{Hint, News, Session, Shot, Step, Teller};

use crate::heard::{self, Heard, Measure};

/// De quanto em quanto se olha se o prazo de uma carta passou, sem quadro novo.
const TICK: Duration = Duration::from_millis(100);

/// O que se tira de um quadro. `Kept` é o que a linha da direita ainda vai precisar dele.
pub trait Sight {
    type Kept;
    /// O quadro lido, sem a hora. `None` se ele não bate com o tamanho que diz ter.
    fn see(
        &mut self,
        frame: &RawFrame,
        measure: &mut Measure,
    ) -> Fallible<Option<(Shot, Self::Kept)>>;
    fn maker(&mut self, kept: &Self::Kept) -> Fallible<Option<TextLine>>;
}

/// O erro é a frase para a tela.
pub type Fallible<T> = Result<T, String>;

/// O leitor e o índice, prontos.
pub type Tools<S> = (S, Box<dyn ScanIndex>);

type Tell = Box<dyn Fn(Heard) + Send>;

type Look = Box<dyn FnOnce(Fallible<&dyn ScanIndex>) + Send>;

enum Job {
    /// Começa do zero, e conta a este.
    Open {
        tell: Tell,
        is_measuring: bool,
    },
    Start(Limits),
    Pause,
    /// Larga a câmera sem dizer nada: quem ouvia já não está.
    Close,
    /// Acaba a leitura em curso, diz por que parou, se há um porquê, e larga a câmera.
    End {
        why: Option<String>,
        done: Box<dyn FnOnce() + Send>,
    },
    /// O índice mudou: larga o que está aberto.
    Forget,
    Frame(RawFrame),
    /// Uma consulta da tela ao índice, com a câmera aberta ou não.
    Look(Look),
}

/// Quem manda no fio do leitor.
#[derive(Debug, Clone)]
pub struct Camera {
    jobs: Sender<Job>,
    is_free: Arc<AtomicBool>,
}

/// Quanto se espera por um quadro com o leitor livre. A câmera leva perto de um segundo para abrir.
const SILENCE: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 8 });

const SILENT: &str = "A câmera não está mandando imagem. Tente de novo.";

const FELL: &str = "O leitor de cartas parou. Tente de novo.";

impl Camera {
    /// `load` abre as redes e o índice. Só roda na primeira vez que alguém abre a câmera, e de novo
    /// se falhou ou se o leitor caiu.
    pub fn start<S: Sight>(load: impl Fn() -> Fallible<Tools<S>> + Send + 'static) -> Self {
        let (jobs, inbox) = channel();
        let is_free = Arc::new(AtomicBool::new(false));
        let free = Arc::clone(&is_free);
        // Sem o fio, a fila fecha, e a tela fica sem resposta como se a câmera não abrisse.
        let _ = thread::Builder::new()
            .name("grimorio-leitor".into())
            .spawn(move || attend(&inbox, &free, &load));
        Self { jobs, is_free }
    }

    pub fn open(&self, tell: impl Fn(Heard) + Send + 'static, is_measuring: bool) {
        let tell = Box::new(tell);
        self.send(Job::Open { tell, is_measuring });
    }

    pub fn read(&self, limits: Limits) {
        self.send(Job::Start(limits));
    }

    pub fn pause(&self) {
        self.is_free.store(false, Ordering::Release);
        self.send(Job::Pause);
    }

    /// Depois disto nada mais chega a quem ouvia, fora o que já estava a caminho.
    pub fn close(&self) {
        self.is_free.store(false, Ordering::Release);
        self.send(Job::Close);
    }

    /// O mesmo, com a última palavra sobre a carta que estava na câmera. `done` roda depois dela.
    pub fn end(&self, why: Option<String>, done: impl FnOnce() + Send + 'static) {
        self.is_free.store(false, Ordering::Release);
        let done = Box::new(done);
        self.send(Job::End { why, done });
    }

    /// O índice mudou. A câmera fecha, e a próxima abertura lê o novo.
    pub fn forget(&self) {
        self.is_free.store(false, Ordering::Release);
        self.send(Job::Forget);
    }

    /// Consulta o índice do leitor, entre um quadro e outro: outra cópia dele pesaria na memória.
    pub fn look(&self, look: impl FnOnce(Fallible<&dyn ScanIndex>) + Send + 'static) {
        self.send(Job::Look(Box::new(look)));
    }

    fn send(&self, job: Job) {
        let _ = self.jobs.send(job);
    }
}

impl Eye for Camera {
    fn is_free(&self) -> bool {
        self.is_free.load(Ordering::Acquire)
    }

    fn see(&self, frame: RawFrame) {
        // Um só entra, mesmo que dois achem o leitor livre.
        if self.is_free.swap(false, Ordering::AcqRel) {
            self.send(Job::Frame(frame));
        }
    }
}

/// Uma câmera aberta.
struct Visit {
    tell: Tell,
    is_measuring: bool,
    session: Session,
    teller: Teller,
    /// Vazio em pausa.
    limits: Option<Limits>,
    clock: Clock,
    /// Quando chegou o último quadro, ou quando se começou a esperar por um.
    heard_from: Instant,
    /// A leitura em curso, e quando o primeiro quadro dela chegou.
    began: Option<(u64, Instant)>,
}

/// O tempo de leitura. Em pausa ele não anda: senão a carta que estava na câmera perderia o prazo.
#[derive(Default)]
struct Clock {
    before: Duration,
    since: Option<Instant>,
}

impl Clock {
    fn ms(&self) -> u64 {
        let now = self.since.map_or(Duration::ZERO, |since| since.elapsed());
        u64::try_from((self.before + now).as_millis()).unwrap_or(u64::MAX)
    }

    fn run(&mut self) {
        self.since.get_or_insert_with(Instant::now);
    }

    fn stop(&mut self) {
        if let Some(since) = self.since.take() {
            self.before += since.elapsed();
        }
    }
}

fn attend<S: Sight>(
    inbox: &Receiver<Job>,
    is_free: &AtomicBool,
    load: &impl Fn() -> Fallible<Tools<S>>,
) {
    let mut tools = None;
    let mut visit: Option<Visit> = None;
    loop {
        let is_reading = visit.as_ref().is_some_and(|own| own.limits.is_some());
        let job = if is_reading {
            inbox.recv_timeout(TICK)
        } else {
            inbox.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        if matches!(job, Err(RecvTimeoutError::Disconnected)) {
            return;
        }
        // Nestes, um quadro pode ter entrado na fila no meio: dizer que o leitor está livre poria outro
        // atrás dele, e dali em diante se leria sempre um quadro velho.
        let is_aside = matches!(job, Ok(Job::Look(_)) | Err(RecvTimeoutError::Timeout));
        // Pânico no meio de um quadro não pode calar a câmera.
        let work = AssertUnwindSafe(|| step(job.ok(), &mut visit, &mut tools, load));
        let done = catch_unwind(work).unwrap_or_else(|_| Err(FELL.to_owned()));
        if let Err(why) = done {
            // O índice ainda serve para a última palavra: as redes é que podem ter ficado pela metade.
            if let Some(visit) = visit.take() {
                visit.end(index_of(tools.as_ref()), Some(why));
            }
            tools = None;
        }
        let is_reading = visit.as_ref().is_some_and(|own| own.limits.is_some());
        if !is_aside || !is_reading {
            is_free.store(is_reading, Ordering::Release);
        }
    }
}

fn step<S: Sight>(
    job: Option<Job>,
    visit: &mut Option<Visit>,
    tools: &mut Option<Tools<S>>,
    load: &impl Fn() -> Fallible<Tools<S>>,
) -> Fallible<()> {
    match job {
        Some(Job::Open { tell, is_measuring }) => {
            // Antes de abrir as redes: se isso falha, é a quem abriu que se conta.
            *visit = Some(Visit::new(tell, is_measuring));
            if tools.is_none() {
                *tools = Some(load()?);
            }
        }
        Some(Job::Close) => *visit = None,
        Some(Job::End { why, done }) => {
            if let Some(visit) = visit.take() {
                visit.end(index_of(tools.as_ref()), why);
            }
            done();
        }
        Some(Job::Forget) => (*visit, *tools) = (None, None),
        Some(Job::Start(limits)) => {
            if let Some(visit) = visit {
                visit.limits = Some(limits);
                visit.clock.run();
                visit.heard_from = Instant::now();
            }
        }
        Some(Job::Pause) => {
            if let Some(visit) = visit {
                visit.limits = None;
                visit.clock.stop();
            }
        }
        Some(Job::Frame(frame)) => {
            if let (Some(visit), Some((sight, index))) = (visit, tools) {
                visit.frame(&frame, sight, &**index)?;
            }
        }
        Some(Job::Look(look)) => {
            if tools.is_none() {
                match load() {
                    Ok(new) => *tools = Some(new),
                    // É de quem perguntou, e não de quem está com a câmera aberta.
                    Err(why) => {
                        look(Err(why));
                        return Ok(());
                    }
                }
            }
            if let Some((_, index)) = tools {
                look(Ok(&**index));
            }
        }
        None => {
            if let (Some(own), Some((_, index))) = (visit.as_mut(), tools.as_ref()) {
                own.tick(&**index)?;
            }
            if let Some(own) = visit.take_if(|own| own.heard_from.elapsed() > SILENCE) {
                own.end(index_of(tools.as_ref()), Some(SILENT.to_owned()));
            }
        }
    }
    Ok(())
}

fn index_of<S>(tools: Option<&Tools<S>>) -> Option<&dyn ScanIndex> {
    tools.map(|(_, index)| &**index)
}

impl Visit {
    fn new(tell: Tell, is_measuring: bool) -> Self {
        Self {
            tell,
            is_measuring,
            session: Session::default(),
            teller: Teller::default(),
            limits: None,
            clock: Clock::default(),
            heard_from: Instant::now(),
            began: None,
        }
    }

    /// A última palavra sobre a carta que estava na câmera e, se há um porquê, por que parou. Nunca
    /// falha nem cai: quem fecha espera a resposta. Sem o índice, a carta sai sem a pergunta.
    fn end(mut self, index: Option<&dyn ScanIndex>, why: Option<String>) {
        let last = AssertUnwindSafe(|| {
            if let Some(index) = index {
                let news = self.teller.leave(index).unwrap_or_default();
                self.tell(news, None);
            }
        });
        let _ = catch_unwind(last);
        let stop = AssertUnwindSafe(|| {
            if let Some(why) = why {
                (self.tell)(Heard::Stopped(why));
            }
        });
        let _ = catch_unwind(stop);
    }

    fn frame<S: Sight>(
        &mut self,
        frame: &RawFrame,
        sight: &mut S,
        index: &dyn ScanIndex,
    ) -> Fallible<()> {
        // O quadro que chegou depois da pausa.
        let Some(limits) = &self.limits else {
            return Ok(());
        };
        let whole = Instant::now();
        let arrived = whole.checked_sub(frame.copying).unwrap_or(whole);
        let at_ms = self.clock.ms();
        let mut measure = Measure::default();
        let seen = sight.see(frame, &mut measure)?;
        self.heard_from = Instant::now();
        let Some((shot, kept)) = seen else {
            // Uma fila só destes não pode calar o prazo.
            return self.tick(index);
        };
        let start = Instant::now();
        let shot = Shot { at_ms, ..shot };
        let step = self.session.push(shot, index, limits, &today());
        let step: Step = step.map_err(|_| INDEX_FAILED)?;
        let reading = step.reading;
        let news = self.teller.step(step, index).map_err(|_| INDEX_FAILED)?;
        measure.decide = ms(start);
        self.tell(news, Some(arrived));
        // Só depois da resposta: a maioria das cartas não espera por esta linha.
        if let Some(reading) = self.session.wants_maker() {
            let start = Instant::now();
            if let Some(line) = sight.maker(&kept)? {
                let proxy = self.session.push_maker(reading, &line);
                let news = self.teller.proxy(proxy);
                self.tell(news, None);
            }
            measure.maker = Some(ms(start));
        }
        if self.is_measuring {
            measure.reading = number(reading);
            measure.whole = ms(whole);
            (self.tell)(Heard::Measure(measure));
        }
        Ok(())
    }

    /// Sem quadro novo, o prazo da carta ainda corre.
    fn tick(&mut self, index: &dyn ScanIndex) -> Fallible<()> {
        let Some(limits) = &self.limits else {
            return Ok(());
        };
        let today = today();
        let now = Moment {
            ms: self.clock.ms(),
            today: &today,
        };
        let late = self.session.answer_late(now, index, limits);
        if let Some(decision) = late.map_err(|_| INDEX_FAILED)? {
            let news = self.teller.decided(decision);
            self.tell(news, None);
        }
        Ok(())
    }

    /// `arrived` é a hora do quadro que trouxe a notícia.
    fn tell(&mut self, news: impl IntoIterator<Item = News>, arrived: Option<Instant>) {
        let news: Vec<News> = news.into_iter().collect();
        let gone = news.iter().find_map(|one| match one {
            News::Gone { reading } => Some(*reading),
            _ => None,
        });
        for one in news {
            let mut answered = None;
            match one {
                News::Unbroken { reading, .. } => self.began = arrived.map(|at| (reading, at)),
                // A pergunta de quem saiu antes da resposta não é tempo de resposta.
                News::Decision { reading, .. } if gone != Some(reading) => {
                    answered = Some(reading);
                }
                _ => {}
            }
            (self.tell)(heard(one));
            let began = self.began.filter(|(own, _)| Some(*own) == answered);
            if let Some((reading, began)) = began.filter(|_| self.is_measuring) {
                (self.tell)(Heard::Took {
                    reading: number(reading),
                    time: ms(began),
                });
            }
        }
    }
}

/// Todas as impressões da carta com este nome em inglês.
pub fn editions(index: &dyn ScanIndex, name: &str) -> Result<Vec<Print>, StoreError> {
    let mut all = Vec::new();
    for card in index.names().named(name) {
        all.extend(index.printings(card)?);
    }
    // O nome pode ser também o de um lado, ou o traduzido, de outra carta.
    all.retain(|print| print.name == name);
    Ok(all)
}

const INDEX_FAILED: &str = "O índice de cartas da câmera não abriu.";

fn heard(news: News) -> Heard {
    match news {
        News::Name { reading, name } => Heard::Name {
            reading: number(reading),
            name,
        },
        News::Unbroken { reading, from } => Heard::Unbroken {
            reading: number(reading),
            from: number(from),
        },
        News::Decision { reading, decision } => Heard::Decision {
            reading: number(reading),
            decision,
        },
        News::Gone { reading } => Heard::Gone {
            reading: number(reading),
        },
        News::Hint(hint) => Heard::Hint(hint.map(|hint| match hint {
            Hint::TooFar => heard::Hint::TooFar,
            Hint::TwoCards => heard::Hint::TwoCards,
        })),
        News::Proxy {
            reading,
            is_certain,
        } => Heard::Proxy {
            reading: number(reading),
            is_certain,
        },
    }
}

fn number(reading: u64) -> u32 {
    u32::try_from(reading).unwrap_or(u32::MAX)
}

/// Quanto passou desde `start`, em milissegundos.
pub fn ms(start: Instant) -> f32 {
    start.elapsed().as_secs_f32() * 1000.0
}

/// O dia de hoje em Greenwich, `AAAA-MM-DD`, como a data do índice.
fn today() -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    day(now.map_or(0, |now| now.as_secs() / 86_400))
}

/// O dia do calendário, contado de 1/1/1970. O ano começa em março, para o 29 de fevereiro ficar no
/// fim dele.
fn day(since: u64) -> String {
    let days = since + 719_468;
    let (era, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let from_march = (5 * day + 2) / 153;
    let day = day - (153 * from_march + 2) / 5 + 1;
    let month = if from_march < 10 {
        from_march + 3
    } else {
        from_march - 9
    };
    let year = era * 400 + year + u64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::AtomicU32;

    use grimorio_core::scan::{CardNo, ModernFooter, NameBook, PrintKind, PrintLook, ScanMode};

    use super::*;

    /// Um índice sem carta nenhuma: toda resposta é "não sei", quando o prazo passa.
    struct Empty(NameBook);

    impl ScanIndex for Empty {
        fn names(&self) -> &NameBook {
            &self.0
        }
        fn has_set(&self, _: &str) -> bool {
            false
        }
        fn at(&self, _: &str, _: &str) -> Result<Vec<Print>, StoreError> {
            Ok(Vec::new())
        }
        fn printings(&self, _: CardNo) -> Result<Vec<Print>, StoreError> {
            Ok(Vec::new())
        }
        fn prints(&self, pairs: &[(String, String)]) -> Result<Vec<Option<Print>>, StoreError> {
            Ok(vec![None; pairs.len()])
        }
        fn updated_at(&self) -> &'static str {
            "2026-01-01"
        }
    }

    /// O que cada quadro traz vai na largura dele: 0 é a câmera vazia, 1 uma carta sem nome
    /// legível, 2 um quadro que não bate, 3 um erro e 4 um pânico.
    struct Fake;

    impl Sight for Fake {
        type Kept = ();

        fn see(&mut self, frame: &RawFrame, _: &mut Measure) -> Fallible<Option<(Shot, ())>> {
            match frame.width {
                2 => return Ok(None),
                5 => thread::sleep(Duration::from_millis(100)),
                3 => return Err("quebrou".to_owned()),
                4 => panic!("caiu"),
                _ => {}
            }
            let has_card = [1, 5].contains(&frame.width);
            let line = TextLine {
                text: "Xyzzy Qwfp".to_owned(),
                area: [0.1, 0.05, 0.6, 0.09],
                confidence: None,
            };
            let shot = Shot {
                found: has_card,
                height: 900.0,
                name: vec![line; usize::from(has_card)],
                ..Shot::default()
            };
            Ok(Some((shot, ())))
        }

        fn maker(&mut self, (): &()) -> Fallible<Option<TextLine>> {
            Ok(None)
        }
    }

    type Log = Arc<Mutex<Vec<String>>>;

    fn camera(loads: &Arc<AtomicU32>) -> Camera {
        let loads = Arc::clone(loads);
        Camera::start(move || {
            if loads.fetch_add(1, Ordering::Relaxed) == 0 {
                return Err("sem índice".to_owned());
            }
            Ok((Fake, Box::new(Empty(NameBook::new([])))))
        })
    }

    fn open(camera: &Camera, is_measuring: bool) -> Log {
        let log = Log::default();
        let heard = Arc::clone(&log);
        let tell = move |event| {
            let text = match event {
                Heard::Stopped(why) => format!("parou: {why}"),
                Heard::Unbroken { reading, .. } => format!("{reading} começou"),
                Heard::Decision { reading, .. } => format!("{reading} resposta"),
                Heard::Gone { reading } => format!("{reading} saiu"),
                Heard::Measure(_) => "medida".to_owned(),
                Heard::Took { reading, time } if time >= 150.0 => format!("{reading} levou"),
                other => format!("{other:?}"),
            };
            if let Ok(mut log) = heard.lock() {
                log.push(text);
            }
        };
        camera.open(tell, is_measuring);
        log
    }

    fn said(log: &Log) -> Vec<String> {
        log.lock().map_or_default(|log| log.clone())
    }

    /// Espera até `is_done`, por no máximo cinco segundos.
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

    fn show(camera: &Camera, width: usize) {
        assert!(wait(|| camera.is_free()), "o leitor não ficou livre");
        camera.see(RawFrame {
            width,
            ..RawFrame::default()
        });
    }

    fn limits(patience_ms: u64) -> Limits {
        Limits {
            mode: ScanMode::Printing,
            set: None,
            no_promos: false,
            finish: None,
            patience_ms,
        }
    }

    /// Uma câmera já aberta, depois da abertura que falhou.
    fn ready() -> (Camera, Arc<AtomicU32>) {
        let loads = Arc::default();
        let camera = camera(&loads);
        let log = open(&camera, false);
        assert!(wait(|| said(&log) == ["parou: sem índice"]));
        (camera, loads)
    }

    #[test]
    fn an_open_that_failed_is_told_and_tried_again() {
        let (camera, loads) = ready();
        let log = open(&camera, false);
        camera.read(limits(60_000));
        show(&camera, 1);
        assert!(wait(|| said(&log) == ["1 começou"]));
        // Fechar e abrir recomeça do 1, com as mesmas redes.
        camera.close();
        let again = open(&camera, false);
        camera.read(limits(60_000));
        show(&camera, 1);
        assert!(wait(|| said(&again) == ["1 começou"]));
        assert_eq!(said(&log), ["1 começou"]);
        assert_eq!(loads.load(Ordering::Relaxed), 2);
        // Com outro índice, tudo se abre de novo.
        camera.forget();
        let other = open(&camera, false);
        camera.read(limits(60_000));
        show(&camera, 1);
        assert!(wait(|| said(&other) == ["1 começou"]));
        assert_eq!(loads.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn the_deadline_answers_without_a_new_frame() {
        let (camera, _) = ready();
        let log = open(&camera, false);
        camera.read(limits(150));
        show(&camera, 1);
        assert!(wait(|| said(&log) == ["1 começou", "1 resposta"]));
    }

    #[test]
    fn a_paused_camera_takes_nothing_and_its_clock_stops() {
        let (camera, _) = ready();
        let log = open(&camera, false);
        assert!(!camera.is_free(), "aberta ainda não lê");
        camera.read(limits(400));
        show(&camera, 1);
        assert!(wait(|| said(&log) == ["1 começou"]));
        camera.pause();
        camera.see(RawFrame::default());
        thread::sleep(Duration::from_millis(600));
        assert!(!camera.is_free());
        assert_eq!(said(&log), ["1 começou"], "o prazo não corre em pausa");
        camera.read(limits(400));
        assert!(wait(|| said(&log) == ["1 começou", "1 resposta"]));
    }

    #[test]
    fn numbers_only_when_asked_and_a_bad_frame_is_dropped() {
        let (camera, _) = ready();
        let log = open(&camera, true);
        camera.read(limits(60_000));
        show(&camera, 2);
        show(&camera, 0);
        show(&camera, 1);
        assert!(wait(|| said(&log).len() == 3));
        assert_eq!(said(&log), ["medida", "1 começou", "medida"]);
    }

    #[test]
    fn an_error_or_a_fall_stops_the_camera_and_the_next_one_works() {
        let (camera, loads) = ready();
        for (width, why) in [(3, "quebrou"), (4, FELL)] {
            let log = open(&camera, false);
            camera.read(limits(60_000));
            show(&camera, width);
            assert!(wait(|| said(&log) == [format!("parou: {why}")]));
            assert!(!camera.is_free());
        }
        let log = open(&camera, false);
        camera.read(limits(60_000));
        show(&camera, 1);
        assert!(wait(|| said(&log) == ["1 começou"]));
        assert_eq!(loads.load(Ordering::Relaxed), 4, "as redes abrem de novo");
        // A carta que estava na câmera tem a última palavra.
        assert!(wait(|| camera.is_free()));
        show(&camera, 4);
        let stopped = format!("parou: {FELL}");
        assert!(wait(|| said(&log) == ["1 começou", "1 saiu", &stopped]));
    }

    #[test]
    fn closing_answers_even_if_the_last_word_falls() {
        let (camera, _) = ready();
        let log = Log::default();
        let heard = Arc::clone(&log);
        let tell = move |event| {
            if let Heard::Gone { .. } = event {
                panic!("caiu");
            }
            if let Ok(mut log) = heard.lock() {
                log.push("ouvi".to_owned());
            }
        };
        camera.open(tell, false);
        camera.read(limits(60_000));
        show(&camera, 1);
        assert!(wait(|| said(&log) == ["ouvi"]));
        let ended = Arc::clone(&log);
        camera.end(None, move || {
            if let Ok(mut log) = ended.lock() {
                log.push("fechou".to_owned());
            }
        });
        assert!(wait(|| said(&log) == ["ouvi", "fechou"]));
    }

    #[test]
    fn a_look_at_the_index_does_not_disturb_the_reading() {
        let loads = Arc::default();
        let camera = camera(&loads);
        let answers = Log::default();
        let look = |camera: &Camera| {
            let answers = Arc::clone(&answers);
            camera.look(move |index| {
                let text = index.map_or_else(|why| why, |index| index.updated_at().to_owned());
                if let Ok(mut answers) = answers.lock() {
                    answers.push(text);
                }
            });
        };
        // Sem câmera aberta, e com o índice que ainda não abriu.
        look(&camera);
        look(&camera);
        assert!(wait(|| said(&answers) == ["sem índice", "2026-01-01"]));
        assert!(!camera.is_free());
        let log = open(&camera, false);
        look(&camera);
        assert!(wait(|| said(&answers).len() == 3));
        assert!(!camera.is_free(), "aberta ainda não lê");
        camera.read(limits(60_000));
        look(&camera);
        show(&camera, 1);
        assert!(wait(
            || said(&answers).len() == 4 && said(&log) == ["1 começou"]
        ));
        assert!(wait(|| camera.is_free()));
        assert_eq!(loads.load(Ordering::Relaxed), 2, "o mesmo índice do leitor");
    }

    /// Duas cartas que atendem por "Fogo": uma tem esse nome, e a outra, um lado dela.
    struct Shared(NameBook);

    impl ScanIndex for Shared {
        fn names(&self) -> &NameBook {
            &self.0
        }
        fn has_set(&self, _: &str) -> bool {
            false
        }
        fn at(&self, _: &str, _: &str) -> Result<Vec<Print>, StoreError> {
            Ok(Vec::new())
        }
        fn printings(&self, card: CardNo) -> Result<Vec<Print>, StoreError> {
            let name = if card.0 == 1 { "Fogo" } else { "Fogo // Gelo" };
            Ok(vec![Print {
                card,
                oracle_id: String::new(),
                name: name.to_owned(),
                set: "abc".to_owned(),
                number: "1".to_owned(),
                set_name: String::new(),
                released_at: "2020-01-01".to_owned(),
                kind: PrintKind::Regular,
                printed_set: "abc".to_owned(),
                printed_number: "1".to_owned(),
                printed_total: None,
                modern_footer: ModernFooter::Yes,
                has_token: false,
                has_named_token: false,
                titles: Vec::new(),
                langs: Vec::new(),
                finishes: Vec::new(),
                look: PrintLook::default(),
            }])
        }
        fn prints(&self, pairs: &[(String, String)]) -> Result<Vec<Option<Print>>, StoreError> {
            Ok(vec![None; pairs.len()])
        }
        fn updated_at(&self) -> &'static str {
            "2026-01-01"
        }
    }

    #[test]
    fn editions_are_of_the_card_with_that_very_name() {
        let names = [
            ("Fogo", CardNo(1), "en"),
            ("Fogo", CardNo(2), "en"),
            ("Fogo // Gelo", CardNo(2), "en"),
            ("X", CardNo(1), "en"),
        ];
        let index = Shared(NameBook::new(names));
        let cards = |name| {
            let found = editions(&index, name).unwrap_or_default();
            found.iter().map(|print| print.card.0).collect::<Vec<_>>()
        };
        assert_eq!(cards("Fogo"), [1]);
        assert_eq!(cards("Fogo // Gelo"), [2]);
        assert_eq!(cards("Gelo"), [0; 0]);
    }

    #[test]
    fn bad_frames_do_not_hold_the_deadline() {
        let (camera, _) = ready();
        let log = open(&camera, false);
        camera.read(limits(300));
        show(&camera, 1);
        assert!(wait(|| said(&log) == ["1 começou"]));
        let start = Instant::now();
        while said(&log).len() < 2 && start.elapsed() < Duration::from_millis(900) {
            if camera.is_free() {
                show(&camera, 2);
            }
        }
        assert_eq!(said(&log), ["1 começou", "1 resposta"]);
    }

    #[test]
    fn the_time_of_a_card_counts_from_the_arrival_of_its_first_frame() {
        let (camera, _) = ready();
        let log = open(&camera, true);
        camera.read(limits(150));
        show(&camera, 5);
        let wanted = ["1 começou", "medida", "1 resposta", "1 levou"];
        assert!(wait(|| said(&log) == wanted), "{:?}", said(&log));
    }

    #[test]
    fn ending_gives_the_last_word_before_the_answer() {
        let (camera, _) = ready();
        let log = open(&camera, false);
        camera.read(limits(60_000));
        show(&camera, 1);
        assert!(wait(|| said(&log) == ["1 começou"]));
        let ended = Arc::clone(&log);
        camera.end(Some("fim".to_owned()), move || {
            if let Ok(mut log) = ended.lock() {
                log.push("fechou".to_owned());
            }
        });
        assert!(wait(|| said(&log).len() == 4));
        assert_eq!(said(&log), ["1 começou", "1 saiu", "parou: fim", "fechou"]);
        assert!(!camera.is_free());
    }

    #[test]
    fn a_camera_without_frames_says_so() {
        let (camera, _) = ready();
        let log = open(&camera, false);
        camera.read(limits(60_000));
        assert!(wait(|| said(&log) == [format!("parou: {SILENT}")]));
        assert!(!camera.is_free());
    }

    #[test]
    fn days_of_the_calendar() {
        for (since, wanted) in [
            (0, "1970-01-01"),
            (11_016, "2000-02-29"),
            (11_017, "2000-03-01"),
            (20_454, "2026-01-01"),
            (20_818, "2026-12-31"),
            (21_243, "2028-02-29"),
        ] {
            assert_eq!(day(since), wanted);
        }
    }
}
