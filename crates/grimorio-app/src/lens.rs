//! A câmera do lado do Android: os comandos da página e a ligação com o plugin em Kotlin.

use std::cell::{Cell, RefCell};
use std::error::Error;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::thread;
use std::time::Duration;

use grimorio_core::scan::{Limits, ScanIndex};
use grimorio_core::storage::StoreError;
use grimorio_frame::set_eye;
use grimorio_store::PrintFolder;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tauri::async_runtime::spawn;
use tauri::ipc::{Channel, InvokeBody, InvokeMessage, InvokeResolver, JavaScriptChannelId};
use tauri::plugin::mobile::PluginInvokeError;
use tauri::plugin::{self, PluginApi, PluginHandle, TauriPlugin};
use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, Manager, Wry};

use crate::album::Place;
use crate::eye::{Camera, Fallible, Tools, editions};
use crate::heard::{
    Heard, KeepWhy, Progress, RightCard, SendFault, SendGate, Sent, SignalKind, Sought, Zoom,
};
use crate::invite::Invite;
use crate::seek::{Seeker, Seen};
use crate::shelf::Shelf;
use crate::sight::{Eyes, letters};

/// A pasta do índice de impressões, a mesma do banco.
pub(crate) const PRINTS: &str = "impressoes";

/// Quem fala com o Kotlin. Um pedido por vez e em ordem: abrir e fechar não podem trocar de lugar.
pub(crate) struct Desk(Sender<Work>);

/// O estado em que a câmera pode ler, como o Kotlin o escreve.
const READY: &str = "ready";

type Work = Box<dyn FnOnce(&Hands) + Send>;

/// Quanto se espera por um quadro na procura do código, como na leitura das cartas.
const SILENCE: Duration = Duration::from_secs(8);

const SILENT: &str = "A câmera não está mandando imagem. Tente de novo.";

struct Hands {
    kotlin: PluginHandle<Wry>,
    /// Quem manda as imagens ao computador (`SendPlugin.kt`), e quantos envios já houve.
    sender: PluginHandle<Wry>,
    sends: Cell<u32>,
    camera: Camera,
    folder: PathBuf,
    /// A pasta do índice na última abertura da câmera.
    shelf: Shelf,
    /// Para o que outra thread conta entrar na fila dos pedidos.
    desk: Sender<Work>,
    /// A procura do código em curso, e quantas já houve.
    search: RefCell<Option<Search>>,
    searches: Cell<u32>,
    /// O convite achado, à espera do envio. Só na memória, e nunca vai para a página.
    invite: RefCell<Option<Invite>>,
}

struct Search {
    number: u32,
    page: Channel<Sought>,
}

/// Esquerda, topo, largura e altura, em px da página.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Area {
    left: f64,
    top: f64,
    width: f64,
    height: f64,
}

#[derive(Deserialize)]
struct Opening {
    area: Area,
    heard: JavaScriptChannelId,
    #[serde(default)]
    is_measuring: bool,
    #[serde(default)]
    follow: Follow,
    /// Quantas leituras a tela já ouviu, se a câmera parou sozinha.
    #[serde(default)]
    before: u32,
}

/// Como a câmera procura o foco sozinha. Só a tela de medida escolhe.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Follow {
    #[default]
    Photo,
    Video,
}

#[derive(Deserialize)]
struct Finding {
    area: Area,
    heard: JavaScriptChannelId,
}

#[derive(Deserialize)]
struct Hearing {
    heard: JavaScriptChannelId,
}

/// O envio, como o Kotlin o espera.
#[derive(Serialize)]
struct Sending {
    number: u32,
    address: String,
    port: u16,
    seal: String,
    code: String,
    folder: PathBuf,
    ids: Vec<String>,
    progressed: Channel,
}

#[derive(Serialize, Deserialize)]
struct Wanted {
    zoom: f64,
}

#[derive(Deserialize)]
struct Torch {
    is_on: bool,
}

/// O aviso de uma carta, como a página o pede.
#[derive(Deserialize)]
struct Signal {
    what: SignalKind,
    has_sound: bool,
    has_vibration: bool,
}

/// O mesmo, como o Kotlin o espera.
#[derive(Serialize)]
struct Alert {
    entered: bool,
    sound: bool,
    vibration: bool,
}

/// Onde a pessoa tocou, em px da página.
#[derive(Serialize, Deserialize)]
struct Touch {
    left: f64,
    top: f64,
}

#[derive(Deserialize)]
struct Start {
    limits: Limits,
}

/// A leitura recusada, e a impressão que tinha entrado com ela.
#[derive(Deserialize)]
struct Refusal {
    reading: u32,
    refused: Option<(String, String)>,
}

#[derive(Deserialize)]
struct Keep {
    opening: u64,
    reading: u32,
    why: KeepWhy,
    right: Option<RightCard>,
}

#[derive(Deserialize)]
struct Of {
    opening: u64,
    reading: u32,
}

#[derive(Deserialize)]
struct Named {
    name: String,
}

#[derive(Deserialize)]
struct Pairs {
    pairs: Vec<(String, String)>,
}

/// O pedido de abrir, como o Kotlin o espera.
#[derive(Serialize)]
struct Show {
    area: Area,
    follow: Follow,
    stopped: Channel,
    zoomed: Channel,
    torched: Channel,
}

/// A câmera parou sozinha, como o Kotlin o conta.
#[derive(Deserialize)]
struct Stopped {
    why: String,
}

/// A lanterna, como o Kotlin a conta.
#[derive(Deserialize)]
struct Lit {
    is_on: Option<bool>,
}

/// Onde um modelo está dentro do APK.
#[derive(Deserialize)]
struct Piece {
    start: u64,
    length: u64,
}

#[derive(Deserialize)]
struct Models {
    apk: PathBuf,
    achar: Piece,
    ler: Piece,
}

/// O que a câmera pesa no aparelho, para a tela de medida.
#[derive(Serialize)]
struct Load {
    /// Agora e o máximo desde que o aplicativo abriu, em KB.
    memory: Option<u64>,
    most: Option<u64>,
    heat: serde_json::Value,
}

pub(crate) fn plugin() -> TauriPlugin<Wry> {
    plugin::Builder::new("camera")
        .setup(|app, api| connect(app, &api))
        // A página que recarrega ou dá lugar a outra não chega a fechar a câmera.
        .on_page_load(|page, load| {
            if load.event() == PageLoadEvent::Started
                && let Some(desk) = page.try_state::<Desk>()
            {
                let _ = desk.0.send(Box::new(|hands| {
                    hands.stop_sending();
                    hands.leave_search();
                    hands.close();
                }));
            }
        })
        .build()
}

/// Quem manda as imagens, à parte: o Tauri guarda um lado em Kotlin por plugin. Entra antes de [`plugin`].
pub(crate) fn courier() -> TauriPlugin<Wry> {
    plugin::Builder::new("send")
        .setup(|app, api| {
            app.manage(Courier(
                api.register_android_plugin("com.neves.grimorio.dev", "SendPlugin")?,
            ));
            Ok(())
        })
        .build()
}

#[derive(Clone)]
struct Courier(PluginHandle<Wry>);

fn connect(app: &AppHandle, api: &PluginApi<Wry, ()>) -> Result<(), Box<dyn Error>> {
    let kotlin = api.register_android_plugin("com.neves.grimorio.dev", "CameraPlugin")?;
    let Courier(sender) = app.state::<Courier>().inner().clone();
    let folder = app.path().app_data_dir()?;
    let camera = {
        let (kotlin, folder) = (kotlin.clone(), folder.clone());
        Camera::start(move || load(&kotlin, &folder))
    };
    set_eye(Box::new(camera.clone()));
    let (desk, jobs) = channel::<Work>();
    let hands = Hands {
        kotlin,
        sender,
        sends: Cell::default(),
        camera,
        folder,
        shelf: Shelf::default(),
        desk: desk.clone(),
        search: RefCell::default(),
        searches: Cell::default(),
        invite: RefCell::default(),
    };
    thread::Builder::new()
        .name("grimorio-camera".into())
        .spawn(move || {
            for work in jobs {
                work(&hands);
            }
        })?;
    app.manage(Desk(desk));
    Ok(())
}

/// Atende os comandos da câmera. Devolve se conhecia o pedido.
pub(crate) fn handle(message: &InvokeMessage<Wry>, resolver: InvokeResolver<Wry>) -> bool {
    let desk = message.webview_ref().state::<Desk>();
    let work: Work = match message.command() {
        "camera_status" => plain(resolver, "status"),
        "camera_ask" => plain(resolver, "ask"),
        "camera_settings" => Box::new(move |hands| {
            answer(resolver, hands.kotlin::<()>("settings", ()));
        }),
        "camera_open" => {
            let Some(opening) = args::<Opening>(message) else {
                return false;
            };
            let page = opening.heard.channel_on(message.webview());
            Box::new(move |hands| {
                answer(resolver, hands.open(&opening, &page));
            })
        }
        "camera_find" | "camera_find_stop" | "images_gate" | "images_ask" | "images_send"
        | "images_stop" => {
            let Some(work) = sending(message, resolver) else {
                return false;
            };
            work
        }
        "camera_area" | "camera_focus" | "camera_zoom" | "camera_torch" | "camera_signal" => {
            let Some(work) = adjusting(message, resolver) else {
                return false;
            };
            work
        }
        "camera_start" => {
            let Some(Start { limits }) = args(message) else {
                return false;
            };
            Box::new(move |hands| answer(resolver, hands.start(limits)))
        }
        "camera_reread" => {
            let Some(Refusal { reading, refused }) = args(message) else {
                return false;
            };
            Box::new(move |hands| {
                let done = move |answer| resolver.resolve(serde_json::json!(answer));
                hands.camera.reread(reading, refused, done);
            })
        }
        "camera_keep_image"
        | "camera_forget_image"
        | "camera_kept_images"
        | "camera_delete_images" => {
            let Some(work) = images(message, resolver) else {
                return false;
            };
            work
        }
        "camera_pause" => Box::new(move |hands| {
            hands.camera.pause();
            answer(resolver, hands.kotlin::<()>("pause", ()));
        }),
        "camera_close" => Box::new(move |hands| {
            hands.stop_sending();
            hands.leave_search();
            hands.release();
            // Depois da última palavra sobre a carta que estava na câmera.
            hands.camera.end(None, move || resolver.resolve(()));
        }),
        "camera_printings" | "camera_prints" | "camera_index" | "camera_load" => {
            let Some(work) = lookup(message, resolver) else {
                return false;
            };
            work
        }
        "camera_lens" => Box::new(move |hands| {
            answer(resolver, hands.kotlin::<serde_json::Value>("lens", ()));
        }),
        _ => return false,
    };
    if desk.0.send(work).is_err() {
        // Quem esperava já largou o pedido: a página trata o silêncio como falha.
        return false;
    }
    true
}

/// Os pedidos sobre a câmera aberta: o lugar, a lente, a lanterna e os avisos.
fn adjusting(message: &InvokeMessage<Wry>, resolver: InvokeResolver<Wry>) -> Option<Work> {
    let work: Work = match message.command() {
        "camera_area" => {
            let area = args::<Area>(message)?;
            Box::new(move |hands| answer(resolver, hands.kotlin::<()>("area", area)))
        }
        "camera_focus" => {
            let touch = args::<Touch>(message)?;
            Box::new(move |hands| answer(resolver, hands.kotlin::<()>("focus", touch)))
        }
        "camera_zoom" => {
            let wanted = args::<Wanted>(message)?;
            Box::new(move |hands| answer(resolver, hands.kotlin::<()>("zoom", wanted)))
        }
        "camera_torch" => {
            let Torch { is_on } = args(message)?;
            let wanted = serde_json::json!({ "on": is_on });
            Box::new(move |hands| answer(resolver, hands.kotlin::<()>("torch", wanted)))
        }
        "camera_signal" => {
            let signal = args::<Signal>(message)?;
            let alert = Alert {
                entered: signal.what == SignalKind::Entered,
                sound: signal.has_sound,
                vibration: signal.has_vibration,
            };
            Box::new(move |hands| answer(resolver, hands.kotlin::<()>("signal", alert)))
        }
        _ => return None,
    };
    Some(work)
}

/// Os pedidos sobre o computador que recebe as imagens: o código dele e o envio.
fn sending(message: &InvokeMessage<Wry>, resolver: InvokeResolver<Wry>) -> Option<Work> {
    let work: Work = match message.command() {
        "camera_find" => {
            let Finding { area, heard } = args(message)?;
            let page = heard.channel_on(message.webview());
            Box::new(move |hands| answer(resolver, hands.find(area, page)))
        }
        "camera_find_stop" => Box::new(move |hands| {
            if hands.leave_search() {
                hands.release();
            }
            resolver.resolve(());
        }),
        "images_gate" => Box::new(move |hands| hands.gate("gate", resolver)),
        "images_ask" => Box::new(move |hands| hands.gate("ask", resolver)),
        "images_send" => {
            let Hearing { heard } = args(message)?;
            let page = heard.channel_on(message.webview());
            Box::new(move |hands| hands.send_images(page, resolver))
        }
        "images_stop" => Box::new(move |hands| {
            hands.stop_sending();
            resolver.resolve(());
        }),
        _ => return None,
    };
    Some(work)
}

/// Os pedidos sobre o índice.
fn lookup(message: &InvokeMessage<Wry>, resolver: InvokeResolver<Wry>) -> Option<Work> {
    let work: Work = match message.command() {
        "camera_printings" => {
            let Named { name } = args(message)?;
            look(resolver, move |index| editions(index, &name))
        }
        "camera_prints" => {
            let Pairs { pairs } = args(message)?;
            look(resolver, move |index| index.prints(&pairs))
        }
        "camera_index" => Box::new(move |hands| resolver.resolve(hands.index_date())),
        "camera_load" => Box::new(move |hands| answer(resolver, hands.load())),
        _ => return None,
    };
    Some(work)
}

/// Os pedidos sobre as imagens guardadas.
fn images(message: &InvokeMessage<Wry>, resolver: InvokeResolver<Wry>) -> Option<Work> {
    let work: Work = match message.command() {
        "camera_keep_image" => {
            let Keep {
                opening,
                reading,
                why,
                right,
            } = args(message)?;
            Box::new(move |hands| match hands.images() {
                Ok(place) => {
                    let done = move |kept| resolver.resolve(serde_json::json!(kept));
                    hands
                        .camera
                        .keep_image(place, (opening, reading), why, right, done);
                }
                Err(why) => resolver.reject(why),
            })
        }
        "camera_forget_image" => {
            let Of { opening, reading } = args(message)?;
            Box::new(move |hands| match hands.images() {
                Ok(place) => {
                    let done = move || resolver.resolve(());
                    hands.camera.forget_image(place, (opening, reading), done);
                }
                Err(why) => resolver.reject(why),
            })
        }
        "camera_kept_images" => Box::new(move |hands| match hands.images() {
            Ok(place) => {
                let done = move |kept| resolver.resolve(serde_json::json!(kept));
                hands.camera.kept_images(place, done);
            }
            Err(why) => resolver.reject(why),
        }),
        "camera_delete_images" => Box::new(move |hands| match hands.images() {
            Ok(place) => {
                let done = move |kept| resolver.resolve(serde_json::json!(kept));
                hands.camera.delete_images(place, done);
            }
            Err(why) => resolver.reject(why),
        }),
        _ => return None,
    };
    Some(work)
}

fn args<T: DeserializeOwned>(message: &InvokeMessage<Wry>) -> Option<T> {
    match message.payload() {
        InvokeBody::Json(args) => serde_json::from_value(args.clone()).ok(),
        InvokeBody::Raw(_) => None,
    }
}

fn answer<T: Serialize>(resolver: InvokeResolver<Wry>, answer: Fallible<T>) {
    match answer {
        Ok(answer) => resolver.resolve(serde_json::json!(answer)),
        Err(why) => resolver.reject(why),
    }
}

/// Uma consulta ao índice, no fio do leitor. O erro vai como o do banco.
fn look<T: Serialize>(
    resolver: InvokeResolver<Wry>,
    find: impl FnOnce(&dyn ScanIndex) -> Result<T, StoreError> + Send + 'static,
) -> Work {
    Box::new(move |hands| {
        hands.camera.look(
            move |index| match index.map_err(StoreError::Failed).and_then(find) {
                Ok(found) => resolver.resolve(serde_json::json!(found)),
                Err(error) => resolver.reject(error),
            },
        );
    })
}

fn plain(resolver: InvokeResolver<Wry>, command: &'static str) -> Work {
    Box::new(move |hands| answer(resolver, hands.kotlin::<String>(command, ())))
}

/// Pede ao Kotlin e espera.
fn ask<T: DeserializeOwned>(
    kotlin: &PluginHandle<Wry>,
    command: &str,
    args: impl Serialize,
) -> Fallible<T> {
    kotlin
        .run_mobile_plugin(command, args)
        .map_err(|error| match error {
            PluginInvokeError::InvokeRejected(why) => why.message,
            _ => None,
        })
        .map_err(|why| why.unwrap_or_else(|| "A câmera não respondeu.".to_owned()))
}

impl Hands {
    fn kotlin<T: DeserializeOwned>(&self, command: &str, args: impl Serialize) -> Fallible<T> {
        ask(&self.kotlin, command, args)
    }

    /// A pasta das imagens guardadas, que o Android não copia, e quanto há livre no aparelho.
    fn images(&self) -> Fallible<Place> {
        self.kotlin("images", ())
    }

    /// Lê daqui em diante. Depois de uma pausa, liga antes a câmera de novo.
    fn start(&self, limits: Limits) -> Fallible<String> {
        let status: String = self.kotlin("resume", ())?;
        if status == READY {
            self.camera.read(limits);
        } else {
            self.camera.close();
        }
        Ok(status)
    }

    fn close(&self) {
        self.camera.close();
        self.release();
    }

    fn release(&self) {
        // Sem resposta, a atividade já acabou, e a câmera foi com ela.
        let _ = self.kotlin::<()>("close", ());
    }

    /// Mostra a câmera e procura nela o código do computador. Nada se lê de carta: os quadros vão a
    /// outro fio. Devolve em que pé ela ficou.
    fn find(&self, area: Area, page: Channel<Sought>) -> Fallible<String> {
        self.leave_search();
        let (rested, rest) = channel();
        self.camera.rest(move || {
            let _ = rested.send(());
        });
        let number = self.searches.get().wrapping_add(1);
        self.searches.set(number);
        let desk = self.desk.clone();
        let stopped = Channel::new(move |body| {
            if let Ok(Stopped { why }) = body.deserialize() {
                let end = move |hands: &Self| hands.found(number, Sought::Stopped(why));
                let _ = desk.send(Box::new(end));
            }
            Ok(())
        });
        let zoomed = {
            let page = page.clone();
            Channel::new(move |body| {
                if let Ok(zoom) = body.deserialize::<Zoom>() {
                    let _ = page.send(Sought::Zoom(zoom));
                }
                Ok(())
            })
        };
        let torched = {
            let page = page.clone();
            Channel::new(move |body| {
                if let Ok(Lit { is_on }) = body.deserialize() {
                    let _ = page.send(Sought::Torch(is_on));
                }
                Ok(())
            })
        };
        let show = Show {
            area,
            follow: Follow::default(),
            stopped,
            zoomed,
            torched,
        };
        let status: String = self.kotlin("open", show)?;
        if status == READY {
            *self.search.borrow_mut() = Some(Search { number, page });
            let desk = self.desk.clone();
            let seeker = Seeker::start(SILENCE, move |seen| {
                let _ = desk.send(Box::new(move |hands| hands.seen(number, seen)));
            });
            let Ok(seeker) = seeker else {
                self.leave_search();
                self.release();
                return Err("A câmera não respondeu.".to_owned());
            };
            set_eye(Box::new(seeker));
        }
        // A página só larga a leitura de antes depois desta resposta, e a última palavra dela vai antes.
        let _ = rest.recv_timeout(SILENCE);
        Ok(status)
    }

    fn seen(&self, number: u32, seen: Seen) {
        match seen {
            Seen::Wrong(why) => {
                if let Some(search) = &*self.search.borrow()
                    && search.number == number
                {
                    let _ = search.page.send(Sought::Wrong(why));
                }
            }
            Seen::Found(invite) => {
                if self.is_searching(number) {
                    self.found(number, Sought::Found);
                    self.invite.replace(Some(invite));
                }
            }
            Seen::Silent => self.found(number, Sought::Stopped(SILENT.to_owned())),
        }
    }

    fn is_searching(&self, number: u32) -> bool {
        let search = self.search.borrow();
        search.as_ref().is_some_and(|own| own.number == number)
    }

    /// A procura acabou assim. O que vem de uma que já se largou não conta.
    fn found(&self, number: u32, how: Sought) {
        if !self.is_searching(number) {
            return;
        }
        let search = self.search.take();
        self.leave_search();
        self.release();
        if let Some(search) = search {
            let _ = search.page.send(how);
        }
    }

    /// Larga a procura e o convite, e devolve os quadros ao leitor de cartas. Diz se havia procura.
    fn leave_search(&self) -> bool {
        self.invite.replace(None);
        set_eye(Box::new(self.camera.clone()));
        self.search.take().is_some()
    }

    /// Se dá para mandar, antes ou depois de perguntar à pessoa. Sem imagem, nem se pergunta.
    fn gate(&self, command: &'static str, resolver: InvokeResolver<Wry>) {
        let place = match self.images() {
            Ok(place) => place,
            Err(why) => return resolver.reject(why),
        };
        let kotlin = self.sender.clone();
        self.camera.list_images(place, move |(_, ids)| {
            if ids.is_empty() {
                return resolver.resolve(serde_json::json!(SendGate::Nothing));
            }
            // A pessoa pode demorar a responder, e o fio do leitor não espera por ela.
            spawn(async move {
                let gate = kotlin.run_mobile_plugin_async::<SendGate>(command, ());
                match gate.await {
                    Ok(gate) => resolver.resolve(serde_json::json!(gate)),
                    Err(_) => resolver.reject("O Android não disse como está a rede."),
                }
            });
        });
    }

    /// Manda as imagens ao computador do convite, que só serve a um envio. Responde quando acaba, e o
    /// resto dos pedidos não espera.
    fn send_images(&self, page: Channel<Progress>, resolver: InvokeResolver<Wry>) {
        let done = move |sent: Sent| resolver.resolve(serde_json::json!(sent));
        let Some(invite) = self.invite.take() else {
            return done(Sent::Failed(SendFault::NoCode));
        };
        let Ok(place) = self.images() else {
            return done(Sent::Failed(SendFault::Unreadable));
        };
        // Um por vez: o de antes não pode seguir sem ninguém que o pare.
        self.stop_sending();
        let number = self.sends.get().wrapping_add(1);
        self.sends.set(number);
        let kotlin = self.sender.clone();
        self.camera.list_images(place, move |(folder, ids)| {
            if ids.is_empty() {
                return done(Sent::Blocked(SendGate::Nothing));
            }
            let progressed = Channel::new(move |body| {
                if let Ok(progress) = body.deserialize::<Progress>() {
                    let _ = page.send(progress);
                }
                Ok(())
            });
            let sending = Sending {
                number,
                address: invite.address.to_string(),
                port: invite.port,
                seal: invite.seal,
                code: invite.code,
                folder,
                ids,
                progressed,
            };
            spawn(async move {
                // O Kotlin responde sempre. Sem resposta, não se sabe até onde foi.
                let sent = kotlin.run_mobile_plugin_async("send", sending).await;
                done(sent.unwrap_or(Sent::Failed(SendFault::Unsure)));
            });
        });
    }

    /// Para o envio em curso, ou o que ainda vai começar.
    fn stop_sending(&self) {
        let number = serde_json::json!({ "number": self.sends.get() });
        let _ = ask::<()>(&self.sender, "stop", number);
    }

    /// Mostra a câmera, sem ler ainda. Devolve em que pé ela ficou.
    fn open(&self, opening: &Opening, page: &Channel<Heard>) -> Fallible<String> {
        self.leave_search();
        self.camera.close();
        let camera = self.camera.clone();
        let stopped = Channel::new(move |body| {
            let why = body.deserialize().map(|Stopped { why }| why);
            camera.end(why.ok(), || ());
            Ok(())
        });
        let zoomed = {
            let page = page.clone();
            Channel::new(move |body| {
                if let Ok(zoom) = body.deserialize::<Zoom>() {
                    let _ = page.send(Heard::Zoom(zoom));
                }
                Ok(())
            })
        };
        let torched = {
            let page = page.clone();
            let camera = self.camera.clone();
            Channel::new(move |body| {
                if let Ok(Lit { is_on }) = body.deserialize() {
                    camera.lit(is_on);
                    let _ = page.send(Heard::Torch(is_on));
                }
                Ok(())
            })
        };
        let status: String = self.kotlin(
            "open",
            Show {
                area: opening.area,
                follow: opening.follow,
                stopped,
                zoomed,
                torched,
            },
        )?;
        if status == READY {
            self.renew();
            let page = page.clone();
            // A página que fechou não ouve mais, e o comando de fechar vem atrás.
            self.camera.open(
                move |heard| {
                    let _ = page.send(heard);
                },
                opening.is_measuring,
                opening.before,
            );
        }
        Ok(status)
    }

    /// Larga o índice aberto se há outro no lugar dele: o aplicativo baixa um novo toda semana. Só
    /// entre uma abertura e outra da câmera.
    fn renew(&self) {
        if self.shelf.has_changed(&self.folder.join(PRINTS)) {
            self.camera.forget();
        }
    }

    fn prints(&self) -> PrintFolder {
        PrintFolder::new(self.folder.join(PRINTS))
    }

    /// De quando é o índice que está no aparelho. Nada se não há um que se leia.
    fn index_date(&self) -> Option<String> {
        let index = self.prints().open().ok()??;
        Some(index.updated_at().to_owned())
    }

    fn load(&self) -> Fallible<Load> {
        let status = fs::read_to_string("/proc/self/status").unwrap_or_default();
        let field = |name: &str| {
            let line = status.lines().find_map(|line| line.strip_prefix(name))?;
            line.split_whitespace().next()?.parse().ok()
        };
        Ok(Load {
            memory: field("VmRSS:"),
            most: field("VmHWM:"),
            heat: self.kotlin("heat", ())?,
        })
    }
}

/// Abre o índice e as redes.
fn load(kotlin: &PluginHandle<Wry>, folder: &Path) -> Fallible<Tools<Eyes>> {
    let index = PrintFolder::new(folder.join(PRINTS))
        .open()
        .map_err(|_| "O índice de cartas da câmera não abriu.")?
        .ok_or("Falta o índice de cartas da câmera neste aparelho.")?;
    let models: Models = ask(kotlin, "models", ())?;
    let mut apk = File::open(&models.apk).map_err(|_| UNREAD)?;
    let finder = piece(&mut apk, &models.achar)?;
    let reader = piece(&mut apk, &models.ler)?;
    Ok((Eyes::new(finder, reader, &letters())?, Box::new(index)))
}

const UNREAD: &str = "O leitor de cartas não abriu.";

/// Um pedaço do APK, que vai sem compressão.
fn piece(apk: &mut File, piece: &Piece) -> Fallible<Vec<u8>> {
    let mut bytes = Vec::new();
    let read = apk
        .seek(SeekFrom::Start(piece.start))
        .and_then(|_| apk.take(piece.length).read_to_end(&mut bytes));
    let is_whole = read.is_ok_and(|count| u64::try_from(count) == Ok(piece.length));
    is_whole.then_some(bytes).ok_or_else(|| UNREAD.to_owned())
}
