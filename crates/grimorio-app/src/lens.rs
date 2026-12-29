//! A câmera do lado do Android: os comandos da página e a ligação com o plugin em Kotlin.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::error::Error;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::thread;
use std::time::SystemTime;

use grimorio_core::scan::{CardNo, Limits, ScanIndex};
use grimorio_core::storage::StoreError;
use grimorio_frame::set_eye;
use grimorio_store::{PrintFile, PrintFolder};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tauri::ipc::{Channel, InvokeBody, InvokeMessage, InvokeResolver, JavaScriptChannelId};
use tauri::plugin::mobile::PluginInvokeError;
use tauri::plugin::{self, PluginApi, PluginHandle, TauriPlugin};
use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, Manager, Wry};

use crate::eye::{Camera, Fallible, Tools, editions};
use crate::heard::Heard;
use crate::sight::{Eyes, letters};

/// A pasta do índice de impressões, a mesma do banco.
pub(crate) const PRINTS: &str = "impressoes";
/// O nome, nela, do que a pessoa põe à mão pela tela de medida: a pasta só olha os que começam
/// assim. Vale o mais novo.
const OWN: &str = "impressoes-a-mao.db";
/// O que acabou de chegar, ainda sem conferir.
const ARRIVING: &str = "impressoes.novo";

/// Quem fala com o Kotlin. Um pedido por vez e em ordem: abrir e fechar não podem trocar de lugar.
pub(crate) struct Desk(Sender<Work>);

/// O estado em que a câmera pode ler, como o Kotlin o escreve.
const READY: &str = "ready";

type Work = Box<dyn FnOnce(&Hands) + Send>;

struct Hands {
    kotlin: PluginHandle<Wry>,
    camera: Camera,
    folder: PathBuf,
    /// A pasta do índice na última abertura da câmera.
    seen: RefCell<Files>,
}

/// O nome e a hora de cada arquivo.
type Files = BTreeSet<(OsString, Option<SystemTime>)>;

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
}

#[derive(Deserialize)]
struct Start {
    limits: Limits,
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
    stopped: Channel,
}

#[derive(Serialize)]
struct Pick<'a> {
    to: &'a Path,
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
                let _ = desk.0.send(Box::new(Hands::close));
            }
        })
        .build()
}

fn connect(app: &AppHandle, api: &PluginApi<Wry, ()>) -> Result<(), Box<dyn Error>> {
    let kotlin = api.register_android_plugin("com.neves.grimorio.dev", "CameraPlugin")?;
    let folder = app.path().app_data_dir()?;
    let camera = {
        let (kotlin, folder) = (kotlin.clone(), folder.clone());
        Camera::start(move || load(&kotlin, &folder))
    };
    set_eye(Box::new(camera.clone()));
    let hands = Hands {
        kotlin,
        camera,
        folder,
        seen: RefCell::default(),
    };
    let (desk, jobs) = channel::<Work>();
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
                answer(
                    resolver,
                    hands.open(opening.area, opening.is_measuring, &page),
                );
            })
        }
        "camera_area" => {
            let Some(area) = args::<Area>(message) else {
                return false;
            };
            Box::new(move |hands| answer(resolver, hands.kotlin::<()>("area", area)))
        }
        "camera_start" => {
            let Some(Start { limits }) = args(message) else {
                return false;
            };
            Box::new(move |hands| answer(resolver, hands.start(limits)))
        }
        "camera_pause" => Box::new(move |hands| {
            hands.camera.pause();
            answer(resolver, hands.kotlin::<()>("pause", ()));
        }),
        "camera_close" => Box::new(move |hands| {
            hands.release();
            // Depois da última palavra sobre a carta que estava na câmera.
            hands.camera.end(None, move || resolver.resolve(()));
        }),
        "camera_printings" => {
            let Some(Named { name }) = args(message) else {
                return false;
            };
            look(resolver, move |index| editions(index, &name))
        }
        "camera_prints" => {
            let Some(Pairs { pairs }) = args(message) else {
                return false;
            };
            look(resolver, move |index| index.prints(&pairs))
        }
        "camera_index" => Box::new(move |hands| resolver.resolve(hands.index_date())),
        "camera_pick" => Box::new(move |hands| answer(resolver, hands.pick())),
        "camera_load" => Box::new(move |hands| answer(resolver, hands.load())),
        _ => return false,
    };
    if desk.0.send(work).is_err() {
        // Quem esperava já largou o pedido: a página trata o silêncio como falha.
        return false;
    }
    true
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

    /// Mostra a câmera, sem ler ainda. Devolve em que pé ela ficou.
    fn open(&self, area: Area, is_measuring: bool, page: &Channel<Heard>) -> Fallible<String> {
        self.camera.close();
        let camera = self.camera.clone();
        let stopped = Channel::new(move |body| {
            #[derive(Deserialize)]
            struct Stopped {
                why: String,
            }
            let why = body.deserialize().map(|Stopped { why }| why);
            camera.end(why.ok(), || ());
            Ok(())
        });
        let status: String = self.kotlin("open", Show { area, stopped })?;
        if status == READY {
            self.renew();
            let page = page.clone();
            // A página que fechou não ouve mais, e o comando de fechar vem atrás.
            self.camera.open(
                move |heard| {
                    let _ = page.send(heard);
                },
                is_measuring,
            );
        }
        Ok(status)
    }

    /// Larga o índice aberto se há outro no lugar dele: o aplicativo baixa um novo toda semana. Só
    /// entre uma abertura e outra da câmera.
    fn renew(&self) {
        let files = fs::read_dir(self.folder.join(PRINTS)).into_iter().flatten();
        let files = files.filter_map(|file| {
            let file = file.ok()?;
            // O que ainda está chegando tem outro fim de nome.
            file.path().extension().filter(|end| *end == "db")?;
            let changed = file.metadata().and_then(|about| about.modified());
            Some((file.file_name(), changed.ok()))
        });
        let files: Files = files.collect();
        let is_other = files != *self.seen.borrow();
        if is_other {
            self.seen.replace(files);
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

    /// Troca o índice pelo arquivo que a pessoa escolher, se ele for um índice. Devolve a data do
    /// que ficou.
    fn pick(&self) -> Fallible<Option<String>> {
        let new = self.folder.join(ARRIVING);
        if self.kotlin::<bool>("pick", Pick { to: &new })? {
            // Consultar também: um arquivo cortado ainda abre.
            let read = PrintFile::open(&new).and_then(|index| index.printings(CardNo(1)).map(drop));
            if read.is_err() {
                let _ = fs::remove_file(&new);
                return Err("Este arquivo não é o índice da câmera, ou é de outra versão.".into());
            }
            self.close();
            self.camera.forget();
            let prints = self.folder.join(PRINTS);
            fs::create_dir_all(&prints)
                .and_then(|()| fs::rename(&new, prints.join(OWN)))
                .map_err(|_| "Não deu para guardar o índice.")?;
        }
        Ok(self.index_date())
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
