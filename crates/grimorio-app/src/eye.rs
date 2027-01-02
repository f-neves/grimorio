//! O fio do leitor. É o único que tem a sessão e o índice, e faz tudo em ordem: ler o quadro,
//! decidir, ler a linha da direita e responder quando o prazo passa.
//!
//! Um quadro por vez. O que chega com o leitor ocupado se perde, não faz fila.

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use grimorio_core::scan::{Decision, Limits, Moment, Outcome, Print, ScanIndex, TextLine};
use grimorio_core::storage::StoreError;
use grimorio_frame::{Eye, RawFrame};
use grimorio_reader::{Change, Hint, News, Session, Shot, Step, Teller};

use crate::album::{Album, Photo, Place};
use crate::heard::{self, Heard, ImageKept, KeepWhy, KeptImages, Measure, Reread, RightCard};

/// De quanto em quanto se olha se o prazo de uma carta passou, sem quadro novo.
const TICK: Duration = Duration::from_millis(100);

/// O que se tira de um quadro. `Kept` é o que ainda se vai precisar dele: a linha da direita e a imagem.
pub trait Sight {
    type Kept: Photo;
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
        before: u32,
        can_light: Arc<AtomicBool>,
    },
    Start(Limits),
    Pause,
    /// Larga a câmera sem dizer nada: quem ouvia já não está.
    Close,
    /// Acaba a leitura em curso, diz por que parou, se há um porquê, e larga a câmera.
    End {
        why: Option<String>,
        /// A tela fechou: as imagens da memória saem com ela.
        is_last: bool,
        done: Box<dyn FnOnce() + Send>,
    },
    /// O índice mudou: larga o que está aberto.
    Forget,
    Frame(RawFrame),
    /// A pessoa recusou o que saiu desta leitura. A impressão, se uma entrou, não entra mais sozinha
    /// até o aplicativo fechar.
    Reread {
        reading: u32,
        refused: Option<(String, String)>,
        done: Box<dyn FnOnce(Reread) + Send>,
    },
    /// Uma consulta da tela ao índice, com a câmera aberta ou não.
    Look(Look),
    /// Um pedido sobre as imagens das leituras, com a câmera aberta ou não.
    Images(Place, Images),
}

enum Images {
    Keep {
        of: (u64, u32),
        why: KeepWhy,
        right: Option<RightCard>,
        done: Box<dyn FnOnce(ImageKept) + Send>,
    },
    Forget {
        of: (u64, u32),
        done: Box<dyn FnOnce() + Send>,
    },
    Count(Box<dyn FnOnce(KeptImages) + Send>),
    Delete(Box<dyn FnOnce(KeptImages) + Send>),
    List(Box<dyn FnOnce((PathBuf, Vec<String>)) + Send>),
}

/// Quem manda no fio do leitor.
#[derive(Debug, Clone)]
pub struct Camera {
    jobs: Sender<Job>,
    is_free: Arc<AtomicBool>,
    /// O aparelho tem lanterna, e ela está apagada.
    can_light: Arc<AtomicBool>,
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
        Self {
            jobs,
            is_free,
            can_light: Arc::default(),
        }
    }

    /// `before` é quantas leituras a tela já ouviu desta câmera, se ela parou sozinha e abre de novo.
    /// Com zero, é outra tela, e as imagens da anterior saem da memória.
    pub fn open(&self, tell: impl Fn(Heard) + Send + 'static, is_measuring: bool, before: u32) {
        let tell = Box::new(tell);
        self.send(Job::Open {
            tell,
            is_measuring,
            before,
            can_light: Arc::clone(&self.can_light),
        });
    }

    /// A lanterna está acesa? `None` se não há. O leitor só a pede apagada.
    pub fn lit(&self, is_on: Option<bool>) {
        self.can_light
            .store(is_on == Some(false), Ordering::Release);
    }

    /// Guarda no aparelho a imagem desta abertura e leitura, pelos números que a tela conhece. De outra
    /// abertura, nada muda. A mesma outra vez
    /// troca o porquê e a resposta.
    pub fn keep_image(
        &self,
        place: Place,
        of: (u64, u32),
        why: KeepWhy,
        right: Option<RightCard>,
        done: impl FnOnce(ImageKept) + Send + 'static,
    ) {
        let done = Box::new(done);
        let keep = Images::Keep {
            of,
            why,
            right,
            done,
        };
        self.send(Job::Images(place, keep));
    }

    /// Apaga do aparelho a imagem desta leitura.
    pub fn forget_image(&self, place: Place, of: (u64, u32), done: impl FnOnce() + Send + 'static) {
        let done = Box::new(done);
        self.send(Job::Images(place, Images::Forget { of, done }));
    }

    pub fn kept_images(&self, place: Place, done: impl FnOnce(KeptImages) + Send + 'static) {
        self.send(Job::Images(place, Images::Count(Box::new(done))));
    }

    /// Apaga todas as imagens do aparelho, e diz o que sobrou.
    pub fn delete_images(&self, place: Place, done: impl FnOnce(KeptImages) + Send + 'static) {
        self.send(Job::Images(place, Images::Delete(Box::new(done))));
    }

    /// Onde estão as imagens do aparelho, e o nome de cada uma.
    pub fn list_images(
        &self,
        place: Place,
        done: impl FnOnce((PathBuf, Vec<String>)) + Send + 'static,
    ) {
        self.send(Job::Images(place, Images::List(Box::new(done))));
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
        // Sem um porquê, foi a tela que fechou.
        let is_last = why.is_none();
        self.send(Job::End { why, is_last, done });
    }

    /// Acaba a leitura em curso, com a última palavra, e deixa a câmera para outro uso. A tela segue
    /// aberta: as imagens dela continuam na memória, e a próxima abertura pode ser a mesma.
    /// `done` roda depois dessa palavra.
    pub fn rest(&self, done: impl FnOnce() + Send + 'static) {
        self.is_free.store(false, Ordering::Release);
        let done = Box::new(done);
        self.send(Job::End {
            why: None,
            is_last: false,
            done,
        });
    }

    /// O índice mudou. A câmera fecha, e a próxima abertura lê o novo.
    pub fn forget(&self) {
        self.is_free.store(false, Ordering::Release);
        self.send(Job::Forget);
    }

    /// Esquece esta leitura e lê a carta de novo. Nada mais se diz dela.
    pub fn reread(
        &self,
        reading: u32,
        refused: Option<(String, String)>,
        done: impl FnOnce(Reread) + Send + 'static,
    ) {
        let done = Box::new(done);
        self.send(Job::Reread {
            reading,
            refused,
            done,
        });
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
    /// Quanto somar ao número da leitura para dar o que a tela conhece.
    before: u32,
    can_light: Arc<AtomicBool>,
    session: Session,
    teller: Teller,
    /// Vazio em pausa.
    limits: Option<Limits>,
    clock: Clock,
    /// Quando chegou o último quadro, ou quando se começou a esperar por um.
    heard_from: Instant,
    /// A leitura em curso, e quando o primeiro quadro dela chegou.
    began: Option<(u64, Instant)>,
    notes: Notes,
    /// As leituras que tiveram resposta neste passo.
    answered: Vec<u64>,
    /// A última recusada, e o que se respondeu.
    reread: Option<(u64, Reread)>,
}

/// O que se leu nas últimas leituras, em texto, para a pessoa copiar quando o leitor erra. Só na
/// memória.
#[derive(Default)]
struct Notes(VecDeque<Note>);

/// Uma leitura, linha por linha, e a última palavra sobre ela.
struct Note {
    reading: u64,
    lines: Vec<String>,
    last: Option<String>,
}

impl Notes {
    /// Quantas leituras se guardam, e quantas linhas de cada uma.
    const KEPT: usize = 10;
    const LINES: usize = 60;

    fn add(&mut self, reading: u64, line: impl FnOnce() -> String) {
        if self.0.back().is_none_or(|last| last.reading != reading) {
            if self.0.len() >= Self::KEPT {
                self.0.pop_front();
            }
            self.0.push_back(Note {
                reading,
                lines: Vec::new(),
                last: None,
            });
        }
        if let Some(note) = self.0.back_mut()
            && note.lines.len() < Self::LINES
        {
            note.lines.push(line());
        }
    }

    /// Pode vir depois de a leitura seguinte começar, e vale a mais nova.
    fn close(&mut self, reading: u64, answer: &str) {
        if let Some(note) = self.0.iter_mut().find(|note| note.reading == reading) {
            note.last = Some(format!("última palavra -> {answer}"));
        }
    }

    fn of(&self, reading: u64) -> String {
        let Some(own) = self.0.iter().find(|note| note.reading == reading) else {
            return String::new();
        };
        let lines: Vec<&str> = own
            .lines
            .iter()
            .chain(&own.last)
            .map(|line| &**line)
            .collect();
        lines.join("\n")
    }
}

/// O que se leu num quadro, numa linha.
fn text_of(shot: &Shot) -> String {
    let join = |lines: &[TextLine]| {
        let all: Vec<&str> = lines.iter().map(|line| &*line.text).collect();
        all.join(" / ")
    };
    let mut parts = vec![
        format!("nome [{}]", join(&shot.name)),
        format!("rodapé [{}]", join(&shot.foot)),
    ];
    if !shot.other_foot.is_empty() {
        parts.push(format!("outro rodapé [{}]", join(&shot.other_foot)));
    }
    parts.extend(shot.hint.as_ref().map(|hint| format!("pedaço [{hint}]")));
    parts.push(if shot.found {
        format!("altura {:.0}", shot.height)
    } else {
        "sem contorno".to_owned()
    });
    if shot.has_two {
        parts.push("duas cartas".to_owned());
    }
    parts.extend(shot.light.map(|light| format!("luz {light:.0}")));
    parts.extend(shot.sharpness.map(|own| format!("nitidez {own:.2}")));
    parts.join(" ")
}

/// A resposta e o motivo.
fn answer_of(decision: &Decision) -> String {
    let prints = |all: &[Print]| {
        let all = all.iter();
        let all: Vec<String> = all
            .map(|print| format!("{} {} {}", print.name, print.set, print.number))
            .collect();
        all.join(", ")
    };
    let answer = match &decision.outcome {
        Outcome::Enter(print) => format!("entra {}", prints(std::slice::from_ref(&**print))),
        Outcome::AskPrint { prints: all, .. } => format!("pergunta {}", prints(all)),
        Outcome::AskFinish { prints: all } => format!("pergunta o acabamento {}", prints(&**all)),
        Outcome::AskProxy(print) => {
            format!(
                "pergunta se é proxy {}",
                prints(std::slice::from_ref(&**print))
            )
        }
        // Do modo do nome, que a câmera não usa.
        Outcome::EnterCard(_) | Outcome::AskCard { .. } => "só o nome".to_owned(),
        Outcome::NoAnswer => "nada".to_owned(),
    };
    let last = if decision.is_final { ", final" } else { "" };
    format!("{answer} ({:?}{last})", decision.why)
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
    // Fora da abertura: a pessoa pode fechar a câmera e pôr a mesma carta de novo.
    let mut refused = Vec::new();
    // Fora dela também: a câmera pode parar sozinha, e a pessoa ainda corrige o que já se leu.
    let mut album = Album::default();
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
        let is_aside = matches!(
            job,
            Ok(Job::Look(_) | Job::Reread { .. } | Job::Images(..))
                | Err(RecvTimeoutError::Timeout)
        );
        // Pânico no meio de um quadro não pode calar a câmera.
        let work = AssertUnwindSafe(|| {
            step(
                job.ok(),
                &mut visit,
                &mut tools,
                &mut refused,
                &mut album,
                load,
            )
        });
        let done = catch_unwind(work).unwrap_or_else(|_| Err(FELL.to_owned()));
        if let Err(why) = done {
            // O índice ainda serve para a última palavra: as redes é que podem ter ficado pela metade.
            if let Some(visit) = visit.take() {
                visit.end(index_of(tools.as_ref()), Some(why), &mut album);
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
    refused: &mut Vec<(String, String)>,
    album: &mut Album<S::Kept>,
    load: &impl Fn() -> Fallible<Tools<S>>,
) -> Fallible<()> {
    match job {
        Some(Job::Open {
            tell,
            is_measuring,
            before,
            can_light,
        }) => {
            // A que parou sozinha e volta segue a contagem, e é a mesma abertura.
            let is_same = before > 0 && album.opening() > 0;
            let opening = if is_same {
                album.opening()
            } else {
                album.open()
            };
            tell(Heard::Opened(opening));
            // Antes de abrir as redes: se isso falha, é a quem abriu que se conta.
            let mut own = Visit::new(tell, is_measuring, before, can_light);
            for (set, number) in refused.iter().cloned() {
                own.session.refuse(set, number);
            }
            *visit = Some(own);
            if tools.is_none() {
                *tools = Some(load()?);
            }
        }
        Some(Job::Close) => *visit = None,
        Some(Job::End { why, is_last, done }) => {
            if let Some(visit) = visit.take() {
                visit.end(index_of(tools.as_ref()), why, album);
            }
            if is_last {
                album.close();
            }
            done();
        }
        Some(Job::Images(place, images)) => {
            images.attend(place, album, visit.as_ref());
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
                visit.seal(album);
            }
        }
        Some(Job::Frame(frame)) => {
            if let (Some(visit), Some((sight, index))) = (visit, tools) {
                let done = visit.frame(&frame, sight, &**index, album);
                visit.relay(album);
                done?;
            }
        }
        Some(Job::Reread {
            reading,
            refused: print,
            done,
        }) => {
            // Mesmo sem câmera aberta: ela pode voltar com a mesma carta.
            if let Some((set, number)) = print.filter(|print| !refused.contains(print)) {
                if let Some(visit) = visit {
                    visit.session.refuse(set.clone(), number.clone());
                }
                refused.push((set, number));
            }
            let answer = visit.as_mut().map(|visit| visit.reread(reading.into()));
            done(answer.unwrap_or_default());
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
                let done = own.tick(&**index);
                own.relay(album);
                done?;
            }
            if let Some(own) = visit.take_if(|own| own.heard_from.elapsed() > SILENCE) {
                own.end(index_of(tools.as_ref()), Some(SILENT.to_owned()), album);
            }
        }
    }
    Ok(())
}

impl Images {
    fn attend<P: Photo>(self, place: Place, album: &mut Album<P>, visit: Option<&Visit>) {
        let text = |reading| visit.map_or_else(String::new, |visit| visit.text(reading));
        match self {
            Self::Keep {
                of,
                why,
                right,
                done,
            } => done(album.keep(of, why, right, place, text)),
            Self::Forget { of, done } => {
                album.forget(of, place);
                done();
            }
            Self::Count(done) => done(album.count(place)),
            Self::Delete(done) => done(album.delete(place)),
            Self::List(done) => done(album.list(place)),
        }
    }
}

fn index_of<S>(tools: Option<&Tools<S>>) -> Option<&dyn ScanIndex> {
    tools.map(|(_, index)| &**index)
}

impl Visit {
    fn new(tell: Tell, is_measuring: bool, before: u32, can_light: Arc<AtomicBool>) -> Self {
        Self {
            tell,
            is_measuring,
            before,
            can_light,
            session: Session::default(),
            teller: Teller::default(),
            limits: None,
            clock: Clock::default(),
            heard_from: Instant::now(),
            began: None,
            notes: Notes::default(),
            answered: Vec::new(),
            reread: None,
        }
    }

    /// O que se leu desta leitura, pelo número que a tela lhe dá.
    fn text(&self, reading: u32) -> String {
        let own = reading.saturating_sub(self.before);
        self.notes.of(own.into())
    }

    /// Depois disto, nenhum quadro é imagem da leitura de agora.
    fn seal<P: Photo>(&self, album: &mut Album<P>) {
        let reading = self.before.saturating_add(number(self.session.reading()));
        album.seal(reading, |reading| self.text(reading));
    }

    /// Passa adiante o texto das leituras que tiveram resposta agora.
    fn relay<P: Photo>(&mut self, album: &mut Album<P>) {
        for reading in std::mem::take(&mut self.answered) {
            let reading = self.before.saturating_add(number(reading));
            album.said(reading, &self.text(reading));
        }
    }

    /// Larga esta leitura, se é a de agora. Se já há outra carta na câmera, a dela segue.
    fn reread(&mut self, reading: u64) -> Reread {
        // O segundo toque no mesmo botão ouve o mesmo, e não derruba a leitura nova.
        if let Some((_, answer)) = self.reread.as_ref().filter(|(last, _)| *last == reading) {
            return answer.clone();
        }
        let is_current = reading > 0 && self.session.reading() == reading;
        let is_here = is_current && self.limits.is_some() && self.session.is_here();
        if is_current {
            self.session.forget();
            self.teller.forget();
            self.began = None;
        }
        let report = self.notes.of(reading);
        let answer = Reread { is_here, report };
        if is_current {
            self.reread = Some((reading, answer.clone()));
        }
        answer
    }

    /// A última palavra sobre a carta que estava na câmera e, se há um porquê, por que parou. Nunca
    /// falha nem cai: quem fecha espera a resposta. Sem o índice, a carta sai sem a pergunta.
    fn end<P: Photo>(
        mut self,
        index: Option<&dyn ScanIndex>,
        why: Option<String>,
        album: &mut Album<P>,
    ) {
        let last = AssertUnwindSafe(|| {
            if let Some(index) = index {
                let news = self.teller.leave(index).unwrap_or_default();
                self.tell(news, None);
            }
        });
        let _ = catch_unwind(last);
        let images = AssertUnwindSafe(|| {
            self.seal(album);
            self.relay(album);
        });
        let _ = catch_unwind(images);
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
        album: &mut Album<S::Kept>,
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
        let can_light = self.can_light.load(Ordering::Acquire);
        let shot = Shot {
            at_ms,
            can_light,
            ..shot
        };
        let text = text_of(&shot);
        let score = (
            !shot.name.is_empty(),
            !shot.foot.is_empty(),
            measure.sharpness.unwrap_or_default(),
        );
        let has_two = shot.has_two;
        let step = self.session.push(shot, index, limits, &today());
        let step: Step = step.map_err(|_| INDEX_FAILED)?;
        let reading = step.reading;
        // O que pode ser de outra carta não é imagem desta.
        let is_own = !has_two && !matches!(step.change, Change::Unsure | Change::Gone);
        self.notes.add(reading, || {
            let answer = step.decision.as_ref().map(answer_of);
            let answer = answer.map_or_else(String::new, |answer| format!(" -> {answer}"));
            format!("{at_ms} ms, {:?}: {text}{answer}", step.change)
        });
        let news = self.teller.step(step, index).map_err(|_| INDEX_FAILED)?;
        measure.decide = ms(start);
        self.tell(news, Some(arrived));
        // Só depois da resposta: a maioria das cartas não espera por esta linha.
        if let Some(reading) = self.session.wants_maker() {
            let start = Instant::now();
            if let Some(line) = sight.maker(&kept)? {
                let text = || format!("linha da direita [{}]", line.text);
                self.notes.add(reading, text);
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
        } else if is_own {
            let reading = self.before.saturating_add(number(reading));
            album.offer(reading, score, kept, |reading| self.text(reading));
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
            let text = || format!("{} ms, prazo -> {}", now.ms, answer_of(&decision));
            self.notes.add(self.session.reading(), text);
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
            if let News::Decision { reading, decision } = &one {
                self.notes.close(*reading, &answer_of(decision));
                self.answered.push(*reading);
            }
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
            // A resposta melhor, que pode vir depois, não conta outra vez.
            let began = self.began.take_if(|(own, _)| Some(*own) == answered);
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
        News::Name {
            reading,
            name,
            title,
        } => Heard::Name {
            reading: number(reading),
            name,
            title,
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
            Hint::TooDark => heard::Hint::TooDark,
            Hint::Unsteady => heard::Hint::Unsteady,
        })),
        News::Proxy { reading, mark } => Heard::Proxy {
            reading: number(reading),
            mark,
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
    /// legível, 2 um quadro que não bate, 3 um erro e 4 um pânico. O 8 é uma carta no escuro.
    struct Fake;

    /// O número do quadro, no lugar da imagem.
    impl Photo for u8 {
        fn jpeg(&self) -> Option<Vec<u8>> {
            Some(vec![*self; 10])
        }
    }

    impl Sight for Fake {
        type Kept = u8;

        fn see(&mut self, frame: &RawFrame, _: &mut Measure) -> Fallible<Option<(Shot, u8)>> {
            match frame.width {
                2 => return Ok(None),
                5 => thread::sleep(Duration::from_millis(100)),
                3 => return Err("quebrou".to_owned()),
                4 => panic!("caiu"),
                _ => {}
            }
            // O 6 e o 7 têm rodapé, e o 7, duas cartas.
            let has_card = [1, 5, 6, 7, 8].contains(&frame.width);
            let foot = TextLine {
                text: "Ilus. Fulano".to_owned(),
                area: [0.1, 0.94, 0.6, 0.96],
                confidence: None,
            };
            let line = TextLine {
                text: "Xyzzy Qwfp".to_owned(),
                area: [0.1, 0.05, 0.6, 0.09],
                confidence: None,
            };
            let shot = Shot {
                found: has_card,
                height: 900.0,
                name: vec![line; usize::from(has_card)],
                foot: vec![foot; usize::from(frame.width > 5)],
                has_two: frame.width == 7,
                light: (frame.width == 8).then_some(20.0),
                ..Shot::default()
            };
            Ok(Some((shot, u8::try_from(frame.width).unwrap_or(0))))
        }

        fn maker(&mut self, _: &u8) -> Fallible<Option<TextLine>> {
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
                Heard::Opened(_) => return,
                Heard::Measure(_) => "medida".to_owned(),
                Heard::Took { reading, time } if time >= 150.0 => format!("{reading} levou"),
                other => format!("{other:?}"),
            };
            if let Ok(mut log) = heard.lock() {
                log.push(text);
            }
        };
        camera.open(tell, is_measuring, 0);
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
    fn the_light_is_asked_for_only_while_it_is_off() {
        let (camera, _) = ready();
        let asked = "Hint(Some(TooDark))".to_owned();
        for (is_on, is_asked) in [(None, false), (Some(true), false), (Some(false), true)] {
            camera.lit(is_on);
            let log = open(&camera, false);
            camera.read(limits(60_000));
            for _ in 0..5 {
                show(&camera, 8);
            }
            assert!(wait(|| camera.is_free()));
            assert_eq!(said(&log).contains(&asked), is_asked, "{is_on:?}");
        }
    }

    #[test]
    fn a_refused_reading_is_forgotten_and_its_text_comes_back() {
        let (camera, _) = ready();
        let log = open(&camera, false);
        camera.read(limits(60_000));
        show(&camera, 1);
        assert!(wait(|| said(&log) == ["1 começou"]));
        let reread = |reading| {
            let (send, answer) = channel();
            camera.reread(reading, None, move |own| {
                let _ = send.send(own);
            });
            answer.recv_timeout(Duration::from_secs(5)).ok()
        };
        // Uma que não existe não mexe na de agora.
        assert_eq!(reread(7), Some(Reread::default()));
        let own = reread(1).unwrap_or_default();
        assert!(own.is_here);
        assert!(own.report.contains("nome [Xyzzy Qwfp]"), "{}", own.report);
        assert_eq!(reread(1).as_ref(), Some(&own), "o segundo toque");
        show(&camera, 1);
        assert!(wait(|| said(&log) == ["1 começou", "2 começou"]));
        assert_eq!(reread(1).as_ref(), Some(&own));
        show(&camera, 1);
        assert!(wait(|| camera.is_free()));
        assert_eq!(said(&log), ["1 começou", "2 começou"]);
        // Em pausa, a pessoa precisa pôr a carta de novo.
        camera.pause();
        assert!(reread(2).is_some_and(|own| !own.is_here && !own.report.is_empty()));
    }

    #[test]
    fn an_image_outlives_the_camera_that_stopped_but_not_the_screen() {
        let folder = std::env::temp_dir().join(format!("grimorio-olho-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let place = || Place {
            folder: folder.clone(),
            free: u64::MAX,
        };
        let (camera, _) = ready();
        let keep = |opening, reading| {
            let (send, answer) = channel();
            camera.keep_image(
                place(),
                (opening, reading),
                KeepWhy::Doubt,
                None,
                move |own| {
                    let _ = send.send(own);
                },
            );
            answer.recv_timeout(Duration::from_secs(5)).ok()
        };
        let read = |before, event: &str| {
            let log = Log::default();
            let heard = Arc::clone(&log);
            let (send, opening) = channel();
            let tell = move |event| {
                if let Heard::Opened(opening) = event {
                    let _ = send.send(opening);
                    return;
                }
                if let (Heard::Unbroken { reading, .. }, Ok(mut log)) = (event, heard.lock()) {
                    log.push(format!("{reading} começou"));
                }
            };
            camera.open(tell, false, before);
            camera.read(limits(60_000));
            show(&camera, 1);
            assert!(wait(|| said(&log) == [event]));
            assert!(wait(|| camera.is_free()));
            opening.recv_timeout(Duration::from_secs(5)).unwrap_or(0)
        };
        let old = read(0, "1 começou");
        // Parou sozinha e abriu de novo: a tela chama de 2 a primeira desta.
        camera.end(Some("parou".to_owned()), || ());
        assert_eq!(read(1, "1 começou"), old);
        assert_eq!(
            [1, 2, 3].map(|reading| keep(old, reading)),
            [
                Some(ImageKept::Saved),
                Some(ImageKept::Saved),
                Some(ImageKept::NoFrame)
            ]
        );
        let texts = std::fs::read_dir(&folder).into_iter().flatten().flatten();
        let texts = texts.filter_map(|file| std::fs::read_to_string(file.path()).ok());
        assert_eq!(
            texts
                .filter(|text| text.contains("nome [Xyzzy Qwfp]"))
                .count(),
            2
        );
        // A câmera serviu a outra coisa no meio, e a tela não fechou.
        camera.rest(|| ());
        assert_eq!(read(2, "1 começou"), old);
        assert_eq!(
            [1, 3].map(|reading| keep(old, reading)),
            [ImageKept::Saved; 2].map(Some)
        );
        // A tela que fecha leva as da memória, e as do aparelho ficam.
        camera.end(None, || ());
        let new = read(0, "1 começou");
        let asked = [(old, 1), (new, 2), (new, 1)].map(|(opening, reading)| keep(opening, reading));
        assert_eq!(
            asked,
            [ImageKept::NoFrame, ImageKept::NoFrame, ImageKept::Saved].map(Some)
        );
        let (send, answer) = channel();
        camera.list_images(place(), move |list| {
            let _ = send.send(list);
        });
        let names = [(old, 1), (old, 2), (old, 3), (new, 1)];
        let names = names.map(|(opening, reading)| format!("{opening:013}-{reading:06}"));
        let listed = answer.recv_timeout(Duration::from_secs(5)).ok();
        assert_eq!(listed, Some((folder.clone(), names.to_vec())));
        let (send, answer) = channel();
        camera.delete_images(place(), move |left| {
            let _ = send.send(left);
        });
        let left = answer.recv_timeout(Duration::from_secs(5)).ok();
        assert_eq!(left.map(|left| (left.corrected, left.doubts)), Some((0, 0)));
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn the_image_is_of_the_card_before_the_pause_and_has_the_last_word() {
        let folder =
            std::env::temp_dir().join(format!("grimorio-olho-pausa-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let (camera, _) = ready();
        // Os quadros antes da pausa, os de depois, e o que se guarda.
        for (before, after, kept) in [(&[1, 7][..], &[6][..], 1), (&[1, 7, 6], &[1], 6)] {
            let log = Log::default();
            let heard = Arc::clone(&log);
            let (send, opening) = channel();
            let (send_answer, answer) = channel();
            let tell = move |event| match event {
                Heard::Opened(opening) => drop(send.send(opening)),
                Heard::Unbroken { .. } => {
                    if let Ok(mut log) = heard.lock() {
                        log.push("começou".to_owned());
                    }
                }
                Heard::Decision { .. } => {
                    let _ = send_answer.send(());
                }
                _ => {}
            };
            camera.open(tell, false, 0);
            camera.read(limits(400));
            for width in before {
                show(&camera, *width);
            }
            assert!(wait(|| camera.is_free() && said(&log) == ["começou"]));
            let opening = opening.recv_timeout(Duration::from_secs(5)).unwrap_or(0);
            let place = Place {
                folder: folder.clone(),
                free: u64::MAX,
            };
            camera.keep_image(place.clone(), (opening, 1), KeepWhy::Doubt, None, |_| ());
            camera.pause();
            camera.read(limits(400));
            for width in after {
                show(&camera, *width);
            }
            // O prazo, que só corre com a câmera lendo, traz a resposta depois da pausa.
            assert!(answer.recv_timeout(Duration::from_secs(5)).is_ok());
            let (send, ended) = channel();
            camera.end(None, move || {
                let _ = send.send(());
            });
            assert!(ended.recv_timeout(Duration::from_secs(5)).is_ok());
            assert_eq!(said(&log), ["começou"], "é a mesma leitura");
            let files = std::fs::read_dir(&folder).into_iter().flatten().flatten();
            let (mut image, mut note) = (Vec::new(), String::new());
            for path in files.map(|file| file.path()) {
                if path.extension().is_some_and(|kind| kind == "jpg") {
                    image = std::fs::read(path).unwrap_or_default();
                } else {
                    note = std::fs::read_to_string(path).unwrap_or_default();
                }
            }
            assert_eq!(image.first(), Some(&kept));
            assert!(note.contains("última palavra -> "), "{note}");
            camera.delete_images(place, |_| ());
        }
        let _ = std::fs::remove_dir_all(&folder);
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
            match event {
                Heard::Gone { .. } => panic!("caiu"),
                Heard::Opened(_) => return,
                _ => {}
            }
            if let Ok(mut log) = heard.lock() {
                log.push("ouvi".to_owned());
            }
        };
        camera.open(tell, false, 0);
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
                has_english_pt: false,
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
        // A frase sai um instante antes.
        assert!(wait(|| !camera.is_free()));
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
