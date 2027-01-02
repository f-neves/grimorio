//! O leitor da câmera do lado da página: leva os pedidos da tela à casca e traz o que ela conta. O
//! código vem no pedaço da câmera (`grimorio-ui`, `deck_code.rs`).
//!
//! Por ora é só ensaio: a leva vai para um banco vazio, na memória da casca, por um comando que não
//! conhece o banco de verdade.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::pin::Pin;
use std::rc::Rc;

use grimorio_app::heard::{self, Count, Heard, Hint, InOrder, Sought};
use grimorio_calls::{Remote, Transport};
use grimorio_core::scan::{Limits, Outcome, Print};
use grimorio_core::storage::{Reply, StoreError};
use grimorio_scryfall::PrintKeeper;
use grimorio_ui::{
    Area, CardReader, ImageKept, KeepWhy, KeptImages, LoadCards, ReaderEvent, ReaderHint,
    ReaderStatus, Reread, RightCard, ScanStores, SeekEvent, SendEvent, SendFault, SendGate, Sent,
    Signal, SignalKind, StatusReply, WrongCode, Zoom,
};
use js_sys::{JSON, Reflect};
use leptos::wasm_split::SplitLoaderError;
use serde::Serialize;
use serde::de::DeserializeOwned;
use wasm_bindgen::prelude::{Closure, JsValue};
use wasm_bindgen_futures::spawn_local;

use crate::link::{ask_bank, invoke, read, shell};

type StartScan = fn(LoadCards, PrintKeeper) -> ScanStores;

/// O que a tela da câmera pede. `None` se o pedaço não chegar.
pub(crate) async fn scan_stores(cards: LoadCards, prints: PrintKeeper) -> Option<ScanStores> {
    let start = scan_requests().await.ok()?;
    Some(start(cards, prints))
}

#[cfg(not(debug_assertions))]
#[leptos::wasm_split::wasm_split(scan, wasm_split_path = leptos::wasm_split, fallible)]
fn scan_requests() -> Result<StartScan, SplitLoaderError> {
    Ok(start_scan)
}

#[cfg(debug_assertions)]
#[expect(clippy::unused_async, reason = "a separada espera o arquivo")]
async fn scan_requests() -> Result<StartScan, SplitLoaderError> {
    Ok(start_scan)
}

fn start_scan(cards: LoadCards, prints: PrintKeeper) -> ScanStores {
    ScanStores {
        reader: Rc::new(Reader::default()),
        batches: Rc::new(Remote(Rehearsal)),
        // O banco do ensaio nasce vazio, e nenhuma tela cria um local nele.
        places: Rc::new(|| Box::pin(async { Ok(Vec::new()) })),
        is_rehearsal: true,
        prints: Some(Rc::new(prints)),
        cards,
    }
}

/// O caminho até o banco do ensaio.
#[derive(Debug, Clone, Copy)]
struct Rehearsal;

impl Transport for Rehearsal {
    fn send(&self, call: String) -> Pin<Box<dyn Future<Output = Result<String, StoreError>>>> {
        Box::pin(ask_bank("rehearsal_call", call))
    }
}

#[derive(Clone, Default)]
struct Reader(Rc<Inner>);

type Hearer = Rc<dyn Fn(ReaderEvent)>;

#[derive(Default)]
struct Inner {
    hearer: RefCell<Option<Hearer>>,
    /// Cresce a cada abertura e a cada fechamento: o que ainda vem da anterior não conta.
    visit: Cell<u32>,
    /// O número, no Tauri, de quem ouve a abertura de agora.
    channel: Cell<Option<u32>>,
    area: Cell<Area>,
    count: Cell<Count>,
    /// A impressão que saiu de cada leitura, pela edição e o número: a que se recusa no "ler de novo".
    prints: RefCell<BTreeMap<u32, (String, String)>>,
    /// As recusadas: o que ainda estava a caminho delas não se ouve.
    dropped: RefCell<BTreeSet<u32>>,
    /// Parou sozinho. A casca já largou esta abertura, e o "Iniciar" precisa de outra.
    has_stopped: Cell<bool>,
    /// Cresce a cada procura do código e a cada fim dela: o que ainda vem da anterior não conta.
    search: Cell<u32>,
    /// O número, no Tauri, de quem ouve a procura.
    search_channel: Cell<Option<u32>>,
    /// A procura que se largou e a casca ainda não acabou de largar: até lá, a última palavra da
    /// leitura de antes pode estar a caminho.
    settling: Cell<Option<u32>>,
    /// O "Iniciar" tocado nesse meio-tempo.
    later: Cell<Option<Limits>>,
}

/// O lugar da câmera, como a casca o espera.
#[derive(Serialize)]
struct Place {
    left: f64,
    top: f64,
    width: f64,
    height: f64,
}

#[derive(Serialize)]
struct Touch {
    left: f64,
    top: f64,
}

#[derive(Serialize)]
struct Wanted {
    zoom: f64,
}

#[derive(Serialize)]
struct Torch {
    is_on: bool,
}

#[derive(Serialize)]
struct Alert {
    what: heard::SignalKind,
    has_sound: bool,
    has_vibration: bool,
}

#[derive(Serialize)]
struct Opening {
    area: Place,
    heard: String,
    before: u32,
}

#[derive(Serialize)]
struct Finding {
    area: Place,
    heard: String,
}

#[derive(Serialize)]
struct Hearing {
    heard: String,
}

#[derive(Serialize)]
struct Keep {
    opening: u64,
    reading: u32,
    why: heard::KeepWhy,
    right: Option<heard::RightCard>,
}

#[derive(Serialize)]
struct Of {
    opening: u64,
    reading: u32,
}

#[derive(Serialize)]
struct Start {
    limits: Limits,
}

#[derive(Serialize)]
struct Refusal {
    reading: u32,
    refused: Option<(String, String)>,
}

#[derive(Serialize)]
struct Named<'a> {
    name: &'a str,
}

#[derive(Serialize)]
struct Pairs {
    pairs: Vec<(String, String)>,
}

const UNOPENED: &str = "A câmera não abriu. Toque em Iniciar para tentar de novo.";

impl Reader {
    /// Diz à tela que parou, e solta a câmera: a imagem não aparece mais.
    fn stop(&self, why: String) {
        self.0.has_stopped.set(true);
        order("camera_pause", &JsValue::UNDEFINED);
        self.tell(ReaderEvent::Stopped(why));
    }

    fn tell(&self, event: ReaderEvent) {
        // Quem ouve pode trocar quem ouve.
        let hearer = self.0.hearer.borrow().clone();
        if let Some(hearer) = hearer {
            hearer(event);
        }
    }

    fn hear(&self, heard: Heard) {
        let number = |reading| {
            let mut count = self.0.count.get();
            let number = count.number(reading);
            self.0.count.set(count);
            number
        };
        let event = match heard {
            Heard::Name {
                reading,
                name,
                title,
            } => ReaderEvent::Name {
                reading: number(reading),
                name,
                title,
            },
            Heard::Unbroken { reading, from } => ReaderEvent::Unbroken {
                reading: number(reading),
                from: number(from),
            },
            Heard::Decision { reading, decision } => {
                let reading = number(reading);
                let print = match &decision.outcome {
                    Outcome::Enter(print) | Outcome::AskProxy(print) => Some(&**print),
                    Outcome::AskFinish { prints } => Some(&prints[0]),
                    _ => None,
                };
                if let Some(print) = print {
                    let print = (print.set.clone(), print.number.clone());
                    self.0.prints.borrow_mut().insert(reading, print);
                }
                ReaderEvent::Decision { reading, decision }
            }
            Heard::Gone { reading } => ReaderEvent::Gone {
                reading: number(reading),
            },
            Heard::Hint(hint) => ReaderEvent::Hint(hint.map(|hint| match hint {
                Hint::TooFar => ReaderHint::TooFar,
                Hint::TwoCards => ReaderHint::TwoCards,
                Hint::TooDark => ReaderHint::TooDark,
                Hint::Unsteady => ReaderHint::Unsteady,
            })),
            Heard::Stopped(why) => return self.stop(why),
            Heard::Zoom(zoom) => ReaderEvent::Zoom(zoom_of(zoom)),
            Heard::Opened(opening) => ReaderEvent::Opened(opening),
            Heard::Torch(is_on) => ReaderEvent::Torch(is_on),
            Heard::Proxy { reading, mark } => ReaderEvent::Proxy {
                reading: number(reading),
                mark,
            },
        };
        let own = match event {
            ReaderEvent::Name { reading, .. }
            | ReaderEvent::Unbroken { reading, .. }
            | ReaderEvent::Decision { reading, .. }
            | ReaderEvent::Proxy { reading, .. }
            | ReaderEvent::Gone { reading } => Some(reading),
            _ => None,
        };
        if own.is_some_and(|own| self.0.dropped.borrow().contains(&own)) {
            return;
        }
        self.tell(event);
    }

    /// Larga a abertura de agora: o que ela ainda contar não se ouve.
    fn leave(&self) -> u32 {
        self.leave_search();
        unhear(&self.0.channel);
        self.0.has_stopped.set(false);
        let visit = self.0.visit.get().wrapping_add(1);
        self.0.visit.set(visit);
        visit
    }

    /// O mesmo, da procura do código.
    fn leave_search(&self) -> u32 {
        unhear(&self.0.search_channel);
        self.0.settling.take();
        self.0.later.take();
        let search = self.0.search.get().wrapping_add(1);
        self.0.search.set(search);
        search
    }

    /// Um ouvido para a próxima abertura ou procura, com o número dele no Tauri. Ouve enquanto
    /// `is_on` diz que ela é a de agora.
    fn channel<T: DeserializeOwned + 'static>(
        is_on: impl Fn() -> bool + 'static,
        tell: impl Fn(T) + 'static,
    ) -> Result<u32, StoreError> {
        let queue = RefCell::new(InOrder::default());
        let hear = Closure::<dyn Fn(JsValue)>::new(move |raw: JsValue| {
            let part = |name: &str| Reflect::get(&raw, &name.into()).unwrap_or_default();
            let message = part("message");
            // O fim do canal vem sem mensagem.
            let (Ok(index), false) = (read(&part("index")), message.is_undefined()) else {
                return;
            };
            // Fora do laço: quem ouve pode fechar a câmera.
            let ready = queue.borrow_mut().push(index, message);
            for message in ready {
                if !is_on() {
                    return;
                }
                match read(&message) {
                    Ok(heard) => tell(heard),
                    Err(error) => leptos::logging::error!("o leitor disse o que não sei: {error}"),
                }
            }
        });
        let listen = || {
            let (tauri, listen) = shell("transformCallback")?;
            // Quem o apaga é o navegador, depois de a página o largar.
            listen.call1(&tauri, &hear.into_js_value())
        };
        let id = listen().map_err(|error| StoreError::Failed(format!("{error:?}")))?;
        read(&id)
    }

    /// Pede à casca outra abertura, já. A resposta que chega depois de outra não vale mais.
    fn begin(&self, area: Area) -> impl Future<Output = Option<ReaderStatus>> + use<> {
        let visit = self.leave();
        self.0.area.set(area);
        let (own, hearer) = (self.clone(), self.clone());
        let channel = Self::channel(
            move || own.0.visit.get() == visit,
            move |heard| hearer.hear(heard),
        );
        let asked = channel.map(|channel| {
            self.0.channel.set(Some(channel));
            let opening = Opening {
                area: place(area),
                heard: format!("__CHANNEL__:{channel}"),
                before: self.0.count.get().before(),
            };
            ask_status("camera_open", &args(&opening))
        });
        let reader = self.clone();
        async move {
            let answer = match asked {
                Ok(answer) => answer.await,
                Err(error) => Err(error),
            };
            if reader.0.visit.get() != visit {
                return None;
            }
            Some(answer.unwrap_or_else(|_| {
                // A tela não tem um estado para isto: fica pronta, parada e com a frase.
                reader.stop(UNOPENED.to_owned());
                ReaderStatus::Ready
            }))
        }
    }
}

impl CardReader for Reader {
    fn status(&self) -> StatusReply {
        ready_or_not("camera_status")
    }

    fn ask_permission(&self) -> StatusReply {
        ready_or_not("camera_ask")
    }

    fn open_settings(&self) {
        order("camera_settings", &JsValue::UNDEFINED);
    }

    fn open(&self, area: Area) -> StatusReply {
        self.0.count.take();
        self.0.prints.take();
        self.0.dropped.take();
        let opened = self.begin(area);
        // Se outra tomou o lugar desta, a tela já não espera por ela.
        Box::pin(async move { opened.await.unwrap_or(ReaderStatus::Busy) })
    }

    fn find_computer(&self, area: Area, heard: Box<dyn Fn(SeekEvent)>) -> StatusReply {
        let search = self.leave_search();
        // A casca acaba a leitura em curso. A última palavra dela ainda vem pelo ouvido de antes, e o
        // "Iniciar" seguinte abre de novo, como depois de uma parada.
        self.0.has_stopped.set(true);
        let (own, reader) = (self.clone(), self.clone());
        let tell = move |sought| {
            let event = match sought {
                Sought::Wrong(why) => SeekEvent::Wrong(match why {
                    heard::WrongCode::NotOurs => WrongCode::NotOurs,
                    heard::WrongCode::NotHome => WrongCode::NotHome,
                }),
                Sought::Found => SeekEvent::Found,
                Sought::Stopped(why) => SeekEvent::Stopped(why),
                Sought::Zoom(zoom) => return reader.tell(ReaderEvent::Zoom(zoom_of(zoom))),
                Sought::Torch(is_on) => return reader.tell(ReaderEvent::Torch(is_on)),
            };
            heard(event);
        };
        let asked = Self::channel(move || own.0.search.get() == search, tell).map(|channel| {
            self.0.search_channel.set(Some(channel));
            let finding = Finding {
                area: place(area),
                heard: format!("__CHANNEL__:{channel}"),
            };
            ask_status("camera_find", &args(&finding))
        });
        Box::pin(async move {
            match asked {
                Ok(answer) => answer.await.unwrap_or(ReaderStatus::Busy),
                Err(_) => ReaderStatus::Busy,
            }
        })
    }

    fn stop_finding(&self) {
        let search = self.leave_search();
        self.0.settling.set(Some(search));
        // A casca atende em ordem, e a procura só acaba depois da última palavra da leitura.
        let answer = invoke("camera_find_stop", &JsValue::UNDEFINED);
        let reader = self.clone();
        spawn_local(async move {
            if let Err(error) = answer.await {
                leptos::logging::warn!("a câmera não atendeu: {error}");
            }
            if reader.0.settling.get() == Some(search) {
                reader.0.settling.take();
                if let Some(limits) = reader.0.later.take() {
                    reader.start(limits);
                }
            }
        });
    }

    fn set_area(&self, area: Area) {
        self.0.area.set(area);
        order("camera_area", &args(&place(area)));
    }

    fn focus(&self, [left, top]: [f64; 2]) {
        order("camera_focus", &args(&Touch { left, top }));
    }

    fn set_zoom(&self, zoom: f64) {
        order("camera_zoom", &args(&Wanted { zoom }));
    }

    fn set_torch(&self, is_on: bool) {
        order("camera_torch", &args(&Torch { is_on }));
    }

    fn signal(&self, signal: Signal) {
        let what = match signal.what {
            SignalKind::Entered => heard::SignalKind::Entered,
            SignalKind::ToCheck => heard::SignalKind::ToCheck,
        };
        let alert = Alert {
            what,
            has_sound: signal.has_sound,
            has_vibration: signal.has_vibration,
        };
        order("camera_signal", &args(&alert));
    }

    fn start(&self, limits: Limits) {
        if self.0.settling.get().is_some() {
            // Abrir já largaria quem ouve a leitura de antes, e a carta dela se perderia.
            self.0.later.set(Some(limits));
            return;
        }
        let opened = self.0.has_stopped.get().then(|| {
            self.0.count.set(self.0.count.get().again());
            self.begin(self.0.area.get())
        });
        // Já, atrás da abertura: a casca atende em ordem.
        let started = ask_status("camera_start", &args(&Start { limits }));
        let visit = self.0.visit.get();
        let reader = self.clone();
        spawn_local(async move {
            let opened = match opened {
                Some(opened) => opened.await,
                None => Some(ReaderStatus::Ready),
            };
            let started = started.await;
            if reader.0.visit.get() != visit || reader.0.has_stopped.get() {
                return;
            }
            // Se nem abriu, é isso que se diz.
            let status = opened.filter(|status| *status != ReaderStatus::Ready);
            let why = match status.map_or(started, Ok) {
                Ok(status) => trouble(status),
                Err(_) => Some(UNOPENED),
            };
            if let Some(why) = why {
                reader.stop(why.to_owned());
            }
        });
    }

    fn reread(&self, reading: u32) -> Reply<Reread> {
        self.0.dropped.borrow_mut().insert(reading);
        let refusal = Refusal {
            // A de uma abertura que parou já não se guarda, mas a impressão dela se recusa.
            reading: self.0.count.get().own(reading).unwrap_or_default(),
            refused: self.0.prints.borrow().get(&reading).cloned(),
        };
        let answer = invoke("camera_reread", &args(&refusal));
        Box::pin(async move {
            let heard::Reread { is_here, report } = read(&answer.await?)?;
            Ok(Reread { is_here, report })
        })
    }

    fn keep_image(
        &self,
        opening: u64,
        reading: u32,
        why: KeepWhy,
        right: Option<RightCard>,
    ) -> Reply<ImageKept> {
        let why = match why {
            KeepWhy::Corrected => heard::KeepWhy::Corrected,
            KeepWhy::Reread => heard::KeepWhy::Reread,
            KeepWhy::Doubt => heard::KeepWhy::Doubt,
        };
        let right = right.map(|right| heard::RightCard {
            name: right.name,
            print: right.print,
            lang: right.lang,
            finish: right.finish,
            is_proxy: right.is_proxy,
        });
        let keep = Keep {
            opening,
            reading,
            why,
            right,
        };
        let answer = invoke("camera_keep_image", &args(&keep));
        Box::pin(async move {
            Ok(match read(&answer.await?)? {
                heard::ImageKept::Saved => ImageKept::Saved,
                heard::ImageKept::NoFrame => ImageKept::NoFrame,
                heard::ImageKept::Full => ImageKept::Full,
                heard::ImageKept::NoSpace => ImageKept::NoSpace,
            })
        })
    }

    fn forget_image(&self, opening: u64, reading: u32) -> Reply<()> {
        let answer = invoke("camera_forget_image", &args(&Of { opening, reading }));
        Box::pin(async move { answer.await.map(|_| ()) })
    }

    fn kept_images(&self) -> Reply<KeptImages> {
        count_images("camera_kept_images")
    }

    fn delete_images(&self) -> Reply<KeptImages> {
        count_images("camera_delete_images")
    }

    fn send_gate(&self) -> Reply<SendGate> {
        ask_gate("images_gate")
    }

    fn ask_network(&self) -> Reply<SendGate> {
        ask_gate("images_ask")
    }

    fn send_images(&self, heard: Box<dyn Fn(SendEvent)>) -> Reply<Sent> {
        let is_on = Rc::new(Cell::new(true));
        let own = Rc::clone(&is_on);
        let tell = move |heard::Progress { sent, total }| {
            heard(SendEvent::Progress { sent, total });
        };
        let channel = Self::channel(move || own.get(), tell);
        let answer = channel.map(|channel| {
            let hearing = Hearing {
                heard: format!("__CHANNEL__:{channel}"),
            };
            (channel, invoke("images_send", &args(&hearing)))
        });
        Box::pin(async move {
            let (channel, answer) = answer?;
            let answer = answer.await;
            is_on.set(false);
            unhear(&Cell::new(Some(channel)));
            Ok(match read(&answer?)? {
                heard::Sent::Done(count) => Sent::Done(count),
                heard::Sent::Blocked(gate) => Sent::Blocked(gate_of(gate)),
                heard::Sent::Failed(fault) => Sent::Failed(match fault {
                    heard::SendFault::NotFound => SendFault::NotFound,
                    heard::SendFault::NotTheOne => SendFault::NotTheOne,
                    heard::SendFault::Refused => SendFault::Refused,
                    heard::SendFault::ComputerFull => SendFault::ComputerFull,
                    heard::SendFault::Dropped => SendFault::Dropped,
                    heard::SendFault::Stopped => SendFault::Stopped,
                    heard::SendFault::Unsure => SendFault::Unsure,
                    heard::SendFault::NoCode => SendFault::NoCode,
                    heard::SendFault::Unreadable => SendFault::Unreadable,
                }),
            })
        })
    }

    fn stop_sending(&self) {
        order("images_stop", &JsValue::UNDEFINED);
    }

    fn pause(&self) {
        self.0.later.take();
        order("camera_pause", &JsValue::UNDEFINED);
    }

    fn close(&self) {
        self.leave();
        order("camera_close", &JsValue::UNDEFINED);
    }

    fn printings(&self, name: &str) -> Reply<Vec<Print>> {
        let answer = invoke("camera_printings", &args(&Named { name }));
        Box::pin(async move { read(&answer.await?) })
    }

    fn prints(&self, pairs: Vec<(String, String)>) -> Reply<Vec<Option<Print>>> {
        let answer = invoke("camera_prints", &args(&Pairs { pairs }));
        Box::pin(async move { read(&answer.await?) })
    }

    fn listen(&self, heard: Box<dyn Fn(ReaderEvent)>) {
        *self.0.hearer.borrow_mut() = Some(Rc::from(heard));
    }
}

fn ask_gate(command: &str) -> Reply<SendGate> {
    let answer = invoke(command, &JsValue::UNDEFINED);
    Box::pin(async move { Ok(gate_of(read(&answer.await?)?)) })
}

const fn gate_of(gate: heard::SendGate) -> SendGate {
    match gate {
        heard::SendGate::Ready => SendGate::Ready,
        heard::SendGate::Ask => SendGate::Ask,
        heard::SendGate::Denied => SendGate::Denied,
        heard::SendGate::NoWifi => SendGate::NoWifi,
        heard::SendGate::Vpn => SendGate::Vpn,
        heard::SendGate::TooOld => SendGate::TooOld,
        heard::SendGate::Nothing => SendGate::Nothing,
    }
}

/// Larga quem ouvia por este canal.
fn unhear(channel: &Cell<Option<u32>>) {
    if let Some(channel) = channel.take()
        && let Ok((tauri, forget)) = shell("unregisterCallback")
    {
        let _ = forget.call1(&tauri, &channel.into());
    }
}

fn zoom_of(
    heard::Zoom {
        now,
        start,
        choices,
    }: heard::Zoom,
) -> Zoom {
    Zoom {
        now,
        start,
        choices,
    }
}

/// Pergunta das imagens guardadas, com este comando.
fn count_images(command: &str) -> Reply<KeptImages> {
    let answer = invoke(command, &JsValue::UNDEFINED);
    Box::pin(async move {
        let heard::KeptImages {
            corrected,
            doubts,
            bytes,
            limit,
        } = read(&answer.await?)?;
        Ok(KeptImages {
            corrected,
            doubts,
            bytes,
            limit,
        })
    })
}

/// Por que não se lê, com a câmera assim.
fn trouble(status: ReaderStatus) -> Option<&'static str> {
    match status {
        ReaderStatus::Ready => None,
        ReaderStatus::NeedsPermission | ReaderStatus::Denied => {
            Some("O Android não deixou usar a câmera. Saia desta tela e volte, para permitir.")
        }
        ReaderStatus::NoCamera => Some("Este aparelho não tem câmera traseira."),
        ReaderStatus::Busy => {
            Some("Não consegui ligar a câmera. Ela pode estar em uso por outro aplicativo.")
        }
    }
}

fn place([left, top, width, height]: Area) -> Place {
    Place {
        left,
        top,
        width,
        height,
    }
}

/// O que vai com o comando.
fn args(value: &impl Serialize) -> JsValue {
    let text = serde_json::to_string(value).unwrap_or_default();
    JSON::parse(&text).unwrap_or_default()
}

/// Manda já, sem esperar a resposta.
fn order(command: &str, args: &JsValue) {
    let answer = invoke(command, args);
    spawn_local(async move {
        if let Err(error) = answer.await {
            leptos::logging::warn!("a câmera não atendeu: {error}");
        }
    });
}

fn ask_status(
    command: &str,
    args: &JsValue,
) -> impl Future<Output = Result<ReaderStatus, StoreError>> + use<> {
    let answer = invoke(command, args);
    async move {
        Ok(match answer.await?.as_string().as_deref() {
            Some("ready") => ReaderStatus::Ready,
            Some("ask") => ReaderStatus::NeedsPermission,
            Some("denied") => ReaderStatus::Denied,
            Some("none") => ReaderStatus::NoCamera,
            _ => ReaderStatus::Busy,
        })
    }
}

/// Sem resposta, vale tentar abrir: é a abertura que diz o que houve.
fn ready_or_not(command: &str) -> StatusReply {
    let answer = ask_status(command, &JsValue::UNDEFINED);
    Box::pin(async move { answer.await.unwrap_or(ReaderStatus::Ready) })
}
