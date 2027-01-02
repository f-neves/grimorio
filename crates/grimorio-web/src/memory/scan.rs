//! O leitor e a leva de mentira, para a tela da câmera, que no site só existe aqui. Quem conta o
//! que a câmera viu é o evento `leitor` da janela, com um texto em JSON no `detail`:
//!
//! - `{"leu":1,"nome":"Raposa"}`: a carta 1 tem nome;
//! - `{"leu":3,"desde":1}`: a câmera não ficou vazia desde a carta 1;
//! - `{"leu":1,"decisao":{...}}`: a `Decision` dela;
//! - `{"leu":1,"proxy":{...}}`: um sinal de proxy à parte da decisão, um `ProxyMark`;
//! - `{"saiu":1}`: ela saiu da câmera;
//! - `{"aviso":"TooFar"}`, `TwoCards`, `TooDark`, `Unsteady` ou `null`: o que ajudaria a ler;
//! - `{"lanterna":true}`, `{"lanterna":false}` ou `{"lanterna":null}`: se ela está acesa, ou se não há;
//! - `{"parou":"Por quê."}`: o leitor parou sozinho;
//! - `{"codigo":"achou"}`, `NotOurs`, `NotHome` ou `{"codigo":{"parou":"Por quê."}}`: o que se conta de
//!   quem procura o código do computador. Só chega enquanto se procura;
//! - `{"envio":{"Progress":[10,40]}}`, `{"envio":{"Done":12}}`, `{"envio":{"Blocked":"NoWifi"}}` ou
//!   `{"envio":{"Failed":"Dropped"}}`: o que se conta do envio em curso. Os três últimos o acabam.
//!
//! A imagem da câmera é uma de listras berrantes, atrás da página, no lugar que a tela disse.
//!
//! Lê do `sessionStorage`:
//!
//! - `leitor-estado`: `pergunta`, `negada`, `sem-camera`, `ocupada` ou, sem nada, pronto;
//! - `leitor-imagem`: `Full`, `NoSpace` ou `NoFrame`, o que ele responde ao pedido de guardar uma imagem;
//! - `leitor-envio`: o que ele responde sobre poder mandar as imagens, um `SendGate`. Sem nada, `Ready`,
//!   ou `Nothing` sem imagem guardada;
//! - `leitor-permissao`: como fica `leitor-envio` depois da pergunta do Android. Sem nada, `Ready`;
//! - `leitor-edicoes`, uma lista de `Print`: o índice em que se procuram todas as edições, com a
//!   espera de `leitor-espera`, em ms;
//! - `banco-*`, como as outras telas: as chamadas são `open_batch`, `start_batch`, `set_defaults`, `places`, `keep`, `close_batch` e, do
//!   índice, `printings` e `prints`;
//! - `local-excluido`: `azul` ou `caixa`, o local que não existe mais;
//! - `banco-linha`: `mexida` ou `sumiu`, o que o banco acha da linha da coleção ao tirar cópias ou
//!   corrigir, e se a leva aberta já diz que a linha sumiu;
//! - `linha-proxy`: `sim`, a pessoa marcou na coleção a linha de que as cópias saem agora;
//! - `leva-ilegivel`: `sim`, o banco não lê a leva aberta, até alguém a fechar;
//! - `leitor-ensaio`: `sim`, a leva é um ensaio.
//!
//! - `indice`: o estado do índice de impressões, um texto como o do evento `indice`. Sem nada, o
//!   leitor não precisa de um.
//!
//! O evento `indice` da janela muda esse estado: `{"passo":"parado"}`, `{"passo":{"oferece":6400000}}`
//! (ou `null`, sem o tamanho), `{"passo":{"baixa":[0,6400000]}}` ou `{"passo":{"falha":"Offline"}}`, com
//! `"pronto":"2026-12-20"` se há um em uso. O que a tela pede a ele vai a `leitor-pedidos`: `watch` e
//! `download`.
//!
//! E escreve nele, para o roteiro conferir:
//!
//! - `leitor-pedidos`: os nomes do que a tela pediu ao leitor;
//! - `leitor-abertura`: o número da última abertura da câmera, que só cresce;
//! - `leitor-lanterna`: o que se pediu dela por último, `true` ou `false`;
//! - `leitor-imagens`: as imagens guardadas, por leitura, como `{"3":{"why":"Corrected","right":"Raposa ABC 146"}}`;
//! - `leitor-sinais`: os avisos pedidos, em ordem, como `Entered:som`, `ToCheck:vibra` ou `Entered:som+vibra`;
//! - `leitor-lugar`: o último lugar da câmera que ela disse;
//! - `leitor-limites`: o que se pediu a ele no último "Iniciar";
//! - `leitor-vistas`: as impressões que ele já contou, o resto do índice em que se relê a leva;
//! - `leva-gravada`: a leva inteira, um `BatchRead`, que se relê ao recarregar;
//! - `banco-a-caminho`: os números das cartas com um pedido sem resposta;
//! - `banco-recusou`: os números das cartas cujo último pedido não foi aceito, ou ficou sem resposta;
//! - `banco-terminando`: vazio, se nenhum fim de leva espera resposta;
//! - `banco-abrindo`: vazio, se nenhuma leva aberta espera resposta;
//! - `banco-permissoes`: de cada pedido com licença para mexer na linha mexida, o número da carta.
//!
//! Nada disto toca na coleção.

use std::{
    cell::{Cell, RefCell},
    future::{pending, ready},
    rc::Rc,
};

use grimorio_core::{
    batch::{
        Batch, BatchAsk, BatchCard, BatchDefaults, BatchEntry, BatchId, BatchRead, BatchStarted,
        BatchStep, BatchStore, Kept, LineSeen, LineWas, auto_after,
    },
    collection::{CollectionCard, CollectionCardId, LocationId},
    print_index::{PrintIndex, PrintIndexError, PrintIndexState, PrintIndexStep},
    scan::{Decision, Limits, Outcome, Print},
    storage::{Reply, StoreError},
};
use grimorio_ui::{
    Area, CardReader, ImageKept, KeepWhy, KeptImages, LoadCards, ReaderEvent, ReaderHint,
    ReaderStatus, Reread, RightCard, ScanStores, SeekEvent, SendEvent, SendFault, SendGate, Sent,
    Signal, StatusReply, WrongCode, Zoom,
};
use leptos::{
    ev::Custom,
    prelude::{document, window_event_listener},
    wasm_bindgen::JsCast as _,
    web_sys::{CustomEvent, HtmlElement},
};
use serde_json::{Value, from_str, from_value, to_string};

use super::{MemoryAccess, Reflect, planned_failure, read, storage, take, wait};

const ASKED: &str = "leitor-pedidos";
const SEEN: &str = "leitor-vistas";
const KEPT: &str = "leva-gravada";
const SENT: &str = "banco-a-caminho";
const REFUSED: &str = "banco-recusou";
const OPENING: &str = "banco-abrindo";
const ENDING: &str = "banco-terminando";
const UNREADABLE: &str = "leva-ilegivel";

pub(super) fn stores(access: Rc<MemoryAccess>, cards: LoadCards) -> ScanStores {
    // O que estava a caminho morreu com a página de antes.
    write(SENT, "[]");
    write(REFUSED, "[]");
    write(ENDING, "");
    write(OPENING, "");
    let reader = MemoryReader::default();
    let hearer = reader.clone();
    // Vale até a página fechar.
    let _ = window_event_listener(Custom::<CustomEvent>::new("leitor"), move |event| {
        let text = event.detail().as_string().unwrap_or_default();
        if let Some(event) = parse_sending(&text) {
            return hearer.tell_sending(event);
        }
        match (parse_code(&text), parse(&text)) {
            (Some(event), _) => hearer.tell_seeker(event),
            (None, Some(event)) => hearer.tell(event),
            (None, None) => leptos::logging::error!("o leitor de mentira não entendeu: {text}"),
        }
    });
    let prints = read("indice").and_then(|text| index_state(&text));
    let prints = prints.map(|state| {
        let index = MemoryIndex {
            state: Rc::new(RefCell::new(state)),
            hearer: Rc::default(),
        };
        let ours = index.clone();
        let _ = window_event_listener(Custom::<CustomEvent>::new("indice"), move |event| {
            let text = event.detail().as_string().unwrap_or_default();
            match index_state(&text) {
                Some(state) => ours.tell(state),
                None => leptos::logging::error!("o índice de mentira não entendeu: {text}"),
            }
        });
        let index: Rc<dyn PrintIndex> = Rc::new(index);
        index
    });
    ScanStores {
        prints,
        reader: Rc::new(reader),
        places: Rc::new({
            let batches = MemoryBatches(access.clone());
            move || batches.reply("places", || Ok(places()))
        }),
        batches: Rc::new(MemoryBatches(access)),
        is_rehearsal: read("leitor-ensaio").is_some(),
        cards,
    }
}

fn index_state(text: &str) -> Option<PrintIndexState> {
    let told: Value = from_str(text).ok()?;
    let ready = told.get("pronto").and_then(Value::as_str);
    let step = told.get("passo")?;
    let step = if step == "parado" {
        PrintIndexStep::Idle
    } else if let Some(bytes) = step.get("oferece") {
        let bytes = number(bytes);
        PrintIndexStep::Offered { bytes }
    } else if let Some(parts) = step.get("baixa") {
        PrintIndexStep::Loading {
            got: number(parts.get(0)?)?,
            bytes: number(parts.get(1)?)?,
        }
    } else {
        PrintIndexStep::Failed(match step.get("falha")?.as_str()? {
            "Offline" => PrintIndexError::Offline,
            "NotPublished" => PrintIndexError::NotPublished,
            "Broken" => PrintIndexError::Broken,
            "NoSpace" => PrintIndexError::NoSpace,
            other => PrintIndexError::Other(other.to_owned()),
        })
    };
    let ready = ready.map(str::to_owned);
    Some(PrintIndexState { ready, step })
}

type IndexHearer = Rc<dyn Fn(PrintIndexState)>;

#[derive(Clone)]
struct MemoryIndex {
    state: Rc<RefCell<PrintIndexState>>,
    hearer: Rc<RefCell<Option<IndexHearer>>>,
}

impl MemoryIndex {
    fn tell(&self, state: PrintIndexState) {
        self.state.replace(state.clone());
        let hearer = self.hearer.borrow().clone();
        if let Some(hearer) = hearer {
            hearer(state);
        }
    }
}

impl PrintIndex for MemoryIndex {
    fn state(&self) -> PrintIndexState {
        self.state.borrow().clone()
    }

    fn watch(&self, changed: Box<dyn Fn(PrintIndexState)>) {
        note("watch");
        self.hearer.replace(Some(Rc::from(changed)));
    }

    fn download(&self) {
        note("download");
        let ready = self.state().ready;
        let step = PrintIndexStep::Loading { got: 0, bytes: 0 };
        self.tell(PrintIndexState { ready, step });
    }
}

/// O andamento, ou como o envio acabou.
fn parse_sending(text: &str) -> Option<Result<SendEvent, Sent>> {
    let event: Value = from_str(text).ok()?;
    let event = event.get("envio")?;
    if let Some(progress) = event.get("Progress") {
        let part = |at: usize| progress.get(at).and_then(Value::as_u64);
        let (sent, total) = (part(0)?, part(1)?);
        return Some(Ok(SendEvent::Progress { sent, total }));
    }
    if let Some(count) = event.get("Done") {
        return Some(Err(Sent::Done(number(count)?)));
    }
    if let Some(gate) = event.get("Blocked") {
        return Some(Err(Sent::Blocked(gate_of(gate.as_str()?)?)));
    }
    let fault = match event.get("Failed")?.as_str()? {
        "NotFound" => SendFault::NotFound,
        "NotTheOne" => SendFault::NotTheOne,
        "Refused" => SendFault::Refused,
        "ComputerFull" => SendFault::ComputerFull,
        "Dropped" => SendFault::Dropped,
        "Stopped" => SendFault::Stopped,
        "Unsure" => SendFault::Unsure,
        "NoCode" => SendFault::NoCode,
        "Unreadable" => SendFault::Unreadable,
        _ => return None,
    };
    Some(Err(Sent::Failed(fault)))
}

fn gate_of(name: &str) -> Option<SendGate> {
    Some(match name {
        "Ready" => SendGate::Ready,
        "Ask" => SendGate::Ask,
        "Denied" => SendGate::Denied,
        "NoWifi" => SendGate::NoWifi,
        "Vpn" => SendGate::Vpn,
        "TooOld" => SendGate::TooOld,
        "Nothing" => SendGate::Nothing,
        _ => return None,
    })
}

fn gate() -> SendGate {
    if images().is_empty() {
        return SendGate::Nothing;
    }
    let told = read("leitor-envio").and_then(|name| gate_of(&name));
    told.unwrap_or(SendGate::Ready)
}

fn parse_code(text: &str) -> Option<SeekEvent> {
    let event: Value = from_str(text).ok()?;
    let code = event.get("codigo")?;
    if let Some(why) = code.get("parou") {
        return Some(SeekEvent::Stopped(why.as_str()?.to_owned()));
    }
    match code.as_str()? {
        "achou" => Some(SeekEvent::Found),
        "NotOurs" => Some(SeekEvent::Wrong(WrongCode::NotOurs)),
        "NotHome" => Some(SeekEvent::Wrong(WrongCode::NotHome)),
        _ => None,
    }
}

fn parse(text: &str) -> Option<ReaderEvent> {
    let event: Value = from_str(text).ok()?;
    if let Some(why) = event.get("parou") {
        return Some(ReaderEvent::Stopped(why.as_str()?.to_owned()));
    }
    if let Some(hint) = event.get("aviso") {
        return Some(ReaderEvent::Hint(match hint.as_str() {
            Some("TooFar") => Some(ReaderHint::TooFar),
            Some("TwoCards") => Some(ReaderHint::TwoCards),
            Some("TooDark") => Some(ReaderHint::TooDark),
            Some("Unsteady") => Some(ReaderHint::Unsteady),
            Some(_) => return None,
            None => None,
        }));
    }
    if let Some(reading) = event.get("saiu") {
        let reading = number(reading)?;
        return Some(ReaderEvent::Gone { reading });
    }
    if let Some(zoom) = event.get("zoom") {
        let [now, start] = ["now", "start"].map(|part| zoom.get(part).and_then(Value::as_f64));
        let choices = zoom.get("choices")?.as_array()?;
        return Some(ReaderEvent::Zoom(Zoom {
            now: now?,
            start: start?,
            choices: choices.iter().filter_map(Value::as_f64).collect(),
        }));
    }
    if let Some(torch) = event.get("lanterna") {
        return Some(ReaderEvent::Torch(torch.as_bool()));
    }
    let reading = number(event.get("leu")?)?;
    if let Some(name) = event.get("nome") {
        let name = name.as_str()?.to_owned();
        let title = event.get("impresso").and_then(Value::as_str);
        return Some(ReaderEvent::Name {
            reading,
            name,
            title: title.map(ToOwned::to_owned),
        });
    }
    if let Some(from) = event.get("desde") {
        let from = number(from)?;
        return Some(ReaderEvent::Unbroken { reading, from });
    }
    if let Some(mark) = event.get("proxy") {
        let mark = from_value(mark.clone()).ok()?;
        return Some(ReaderEvent::Proxy { reading, mark });
    }
    let decision: Decision = from_value(event.get("decisao")?.clone()).ok()?;
    remember(&decision);
    let decision = Box::new(decision);
    Some(ReaderEvent::Decision { reading, decision })
}

fn number(value: &Value) -> Option<u32> {
    u32::try_from(value.as_u64()?).ok()
}

/// O índice de verdade tem tudo o que o leitor diz; o daqui, só o que já passou.
fn remember(decision: &Decision) {
    let told = match &decision.outcome {
        Outcome::Enter(print) | Outcome::AskProxy(print) => vec![(**print).clone()],
        Outcome::AskPrint { prints, .. } => prints.clone(),
        Outcome::AskFinish { prints } => prints.to_vec(),
        _ => return,
    };
    let mut seen = prints(SEEN);
    seen.retain(|one| {
        !told
            .iter()
            .any(|print| is_same(one, &print.set, &print.number))
    });
    seen.extend(told);
    write(SEEN, &to_string(&seen).unwrap_or_default());
}

fn prints(key: &str) -> Vec<Print> {
    let prints = read(key).and_then(|prints| from_str(&prints).ok());
    prints.unwrap_or_default()
}

fn is_same(print: &Print, set: &str, number: &str) -> bool {
    print.set == set && print.number == number
}

type Hearer = Rc<dyn Fn(ReaderEvent)>;
type Seeker = Rc<dyn Fn(SeekEvent)>;

/// Um envio em curso: quem ouve, e como acabou.
#[derive(Clone)]
struct Sending {
    heard: Rc<dyn Fn(SendEvent)>,
    end: Rc<Cell<Option<Sent>>>,
}

#[derive(Clone, Default)]
struct MemoryReader {
    hearer: Rc<RefCell<Option<Hearer>>>,
    seeker: Rc<RefCell<Option<Seeker>>>,
    sending: Rc<RefCell<Option<Sending>>>,
    /// O código que a procura achou, que só serve a um envio.
    has_code: Rc<Cell<bool>>,
    is_open: Rc<Cell<bool>>,
}

impl MemoryReader {
    fn tell_sending(&self, event: Result<SendEvent, Sent>) {
        let sending = self.sending.borrow().clone();
        match (sending, event) {
            (Some(sending), Ok(event)) => (sending.heard)(event),
            (Some(sending), Err(end)) => sending.end.set(Some(end)),
            (None, _) => {}
        }
    }

    /// Conta a quem procura o código. Achado ou parado, a procura acaba.
    fn tell_seeker(&self, event: SeekEvent) {
        let is_over = !matches!(event, SeekEvent::Wrong(_));
        let seeker = self.seeker.borrow().clone();
        self.has_code
            .set(seeker.is_some() && event == SeekEvent::Found);
        if is_over {
            self.seeker.take();
        }
        if let Some(seeker) = seeker {
            seeker(event);
        }
    }

    /// Conta à tela, se a câmera está aberta.
    fn tell(&self, event: ReaderEvent) {
        let hearer = self.hearer.borrow().clone();
        if let Some(hearer) = hearer.filter(|_| self.is_open.get()) {
            hearer(event);
        }
    }
}

/// O número da última abertura da câmera.
const OPENING_NO: &str = "leitor-abertura";

fn opening_no() -> u64 {
    let no = read(OPENING_NO).and_then(|no| no.parse().ok());
    no.unwrap_or_default()
}

type Images = serde_json::Map<String, Value>;

fn images() -> Images {
    let images = read("leitor-imagens").and_then(|images| from_str(&images).ok());
    images.unwrap_or_default()
}

fn write_images(images: &Images) {
    write("leitor-imagens", &to_string(images).unwrap_or_default());
}

fn note(what: &str) {
    let mut asked = read(ASKED).unwrap_or_default();
    asked.push_str(what);
    asked.push(' ');
    write(ASKED, &asked);
}

fn write(key: &str, text: &str) {
    if let Some(storage) = storage() {
        let _ = Reflect::set(&storage, &key.into(), &text.into());
    }
}

/// Pinta a imagem no fundo da raiz: o corpo da página a cobre, como cobre a câmera de verdade.
fn draw(area: Option<Area>) {
    write("leitor-lugar", &to_string(&area).unwrap_or_default());
    let root = document().document_element();
    let Some(root) = root.and_then(|root| root.dyn_into::<HtmlElement>().ok()) else {
        return;
    };
    let image = area.map_or_default(|[left, top, width, height]| {
        format!(
            "repeating-linear-gradient(45deg, #f0f 0 14px, #fff 14px 28px) \
             {left}px {top}px / {width}px {height}px no-repeat"
        )
    });
    let _ = root.style().set_property("background", &image);
}

fn status() -> ReaderStatus {
    match read("leitor-estado").as_deref() {
        Some("pergunta") => ReaderStatus::NeedsPermission,
        Some("negada") => ReaderStatus::Denied,
        Some("sem-camera") => ReaderStatus::NoCamera,
        Some("ocupada") => ReaderStatus::Busy,
        _ => ReaderStatus::Ready,
    }
}

impl CardReader for MemoryReader {
    fn status(&self) -> StatusReply {
        note("status");
        Box::pin(ready(status()))
    }

    fn ask_permission(&self) -> StatusReply {
        note("ask_permission");
        Box::pin(ready(status()))
    }

    fn open_settings(&self) {
        note("open_settings");
    }

    fn open(&self, area: Area) -> StatusReply {
        note("open");
        draw(Some(area));
        self.is_open.set(true);
        write(OPENING_NO, &(opening_no() + 1).to_string());
        let reader = self.clone();
        Box::pin(async move {
            reader.tell(ReaderEvent::Opened(opening_no()));
            status()
        })
    }

    fn find_computer(&self, area: Area, heard: Box<dyn Fn(SeekEvent)>) -> StatusReply {
        note("find_computer");
        draw(Some(area));
        *self.seeker.borrow_mut() = Some(Rc::from(heard));
        Box::pin(ready(status()))
    }

    fn stop_finding(&self) {
        note("stop_finding");
        draw(None);
        self.has_code.set(false);
        self.seeker.take();
    }

    fn set_area(&self, area: Area) {
        note("set_area");
        draw(Some(area));
    }

    fn focus(&self, at: [f64; 2]) {
        note("focus");
        write("leitor-foco", &to_string(&at).unwrap_or_default());
    }

    /// Só acende quando o roteiro o diz.
    fn set_torch(&self, is_on: bool) {
        write("leitor-lanterna", &is_on.to_string());
    }

    fn keep_image(
        &self,
        opening: u64,
        reading: u32,
        why: KeepWhy,
        right: Option<RightCard>,
    ) -> Reply<ImageKept> {
        let kept = match read("leitor-imagem").as_deref() {
            Some("Full") => ImageKept::Full,
            Some("NoSpace") => ImageKept::NoSpace,
            Some("NoFrame") => ImageKept::NoFrame,
            _ if opening != opening_no() => ImageKept::NoFrame,
            _ => ImageKept::Saved,
        };
        if kept == ImageKept::Saved {
            let right = right.map(|right| {
                let print = right.print.map(|(set, number)| format!("{set} {number}"));
                let words = [Some(right.name), print, right.lang];
                words.into_iter().flatten().collect::<Vec<_>>().join(" ")
            });
            let mut all = images();
            let note = serde_json::json!({ "why": format!("{why:?}"), "right": right });
            all.insert(reading.to_string(), note);
            write_images(&all);
        }
        Box::pin(ready(Ok(kept)))
    }

    fn forget_image(&self, opening: u64, reading: u32) -> Reply<()> {
        if opening == opening_no() {
            let mut all = images();
            all.remove(&reading.to_string());
            write_images(&all);
        }
        Box::pin(ready(Ok(())))
    }

    fn kept_images(&self) -> Reply<KeptImages> {
        let (doubts, corrected): (Vec<_>, Vec<_>) = images()
            .into_iter()
            .partition(|(_, note)| note.get("why").and_then(Value::as_str) == Some("Doubt"));
        let [corrected, doubts] =
            [corrected, doubts].map(|all| u32::try_from(all.len()).unwrap_or(u32::MAX));
        Box::pin(ready(Ok(KeptImages {
            corrected,
            doubts,
            bytes: u64::from(corrected + doubts) * 450_000,
            limit: 100_000_000,
        })))
    }

    fn delete_images(&self) -> Reply<KeptImages> {
        write_images(&Images::new());
        self.kept_images()
    }

    fn signal(&self, signal: Signal) {
        let ways = [(signal.has_sound, "som"), (signal.has_vibration, "vibra")];
        let ways = ways.into_iter().filter(|(is_on, _)| *is_on);
        let ways: Vec<_> = ways.map(|(_, way)| way).collect();
        let told = read("leitor-sinais").unwrap_or_default();
        write(
            "leitor-sinais",
            &format!("{told}{:?}:{} ", signal.what, ways.join("+")),
        );
    }

    /// O zoom vale já, com os do S21 FE.
    fn set_zoom(&self, zoom: f64) {
        note("set_zoom");
        write("leitor-zoom", &zoom.to_string());
        self.tell(ReaderEvent::Zoom(Zoom {
            now: zoom,
            start: 1.5,
            choices: vec![1.0, 1.5, 2.0, 3.0],
        }));
    }

    fn start(&self, limits: Limits) {
        note("start");
        write("leitor-limites", &to_string(&limits).unwrap_or_default());
    }

    /// `leitor-saiu` diz que a carta já não está na câmera.
    fn reread(&self, reading: u32) -> Reply<Reread> {
        note(&format!("reread:{reading}"));
        Box::pin(async move {
            pause("leitor-espera").await;
            if let Some(error) = planned_failure("reread") {
                return Err(error);
            }
            Ok(Reread {
                is_here: read("leitor-saiu").is_none(),
                report: format!("leitura {reading}"),
            })
        })
    }

    fn send_gate(&self) -> Reply<SendGate> {
        note("send_gate");
        Box::pin(ready(Ok(gate())))
    }

    fn ask_network(&self) -> Reply<SendGate> {
        note("ask_network");
        if gate() == SendGate::Ask {
            let now = read("leitor-permissao");
            write("leitor-envio", now.as_deref().unwrap_or("Ready"));
        }
        Box::pin(ready(Ok(gate())))
    }

    /// Acaba quando o roteiro o diz, ou quando a tela manda parar.
    fn send_images(&self, heard: Box<dyn Fn(SendEvent)>) -> Reply<Sent> {
        note("send_images");
        if !self.has_code.take() {
            return Box::pin(ready(Ok(Sent::Failed(SendFault::NoCode))));
        }
        let end = Rc::new(Cell::new(None));
        self.sending.replace(Some(Sending {
            heard: Rc::from(heard),
            end: Rc::clone(&end),
        }));
        let sending = Rc::clone(&self.sending);
        Box::pin(async move {
            loop {
                if let Some(sent) = end.get() {
                    sending.take();
                    return Ok(sent);
                }
                wait(20).await;
            }
        })
    }

    fn stop_sending(&self) {
        note("stop_sending");
        self.tell_sending(Err(Sent::Failed(SendFault::Stopped)));
    }

    fn pause(&self) {
        note("pause");
    }

    fn close(&self) {
        note("close");
        draw(None);
        self.seeker.take();
        self.has_code.set(false);
        self.tell_sending(Err(Sent::Failed(SendFault::Stopped)));
        self.is_open.set(false);
    }

    fn printings(&self, name: &str) -> Reply<Vec<Print>> {
        let name = name.to_owned();
        Box::pin(async move {
            pause("leitor-espera").await;
            if let Some(error) = planned_failure("printings") {
                return Err(error);
            }
            let mut prints = prints("leitor-edicoes");
            prints.retain(|print| print.name == name);
            Ok(prints)
        })
    }

    fn prints(&self, pairs: Vec<(String, String)>) -> Reply<Vec<Option<Print>>> {
        Box::pin(async move {
            if let Some(error) = planned_failure("prints") {
                return Err(error);
            }
            let mut known = prints(SEEN);
            known.extend(prints("leitor-edicoes"));
            let find = |(set, number): (String, String)| {
                let mut known = known.iter();
                known.find(|print| is_same(print, &set, &number)).cloned()
            };
            Ok(pairs.into_iter().map(find).collect())
        })
    }

    fn listen(&self, heard: Box<dyn Fn(ReaderEvent)>) {
        *self.hearer.borrow_mut() = Some(Rc::from(heard));
    }
}

struct MemoryBatches(Rc<MemoryAccess>);

impl MemoryBatches {
    fn reply<T: 'static>(
        &self,
        call: &'static str,
        run: impl FnOnce() -> Result<T, StoreError> + 'static,
    ) -> Reply<T> {
        let access = self.0.clone();
        Box::pin(async move {
            access.opened().await?;
            pause("banco-espera").await;
            if take("banco-preso", call) {
                pending::<()>().await;
            }
            match planned_failure(call) {
                // O banco cai depois de gravar.
                Some(StoreError::Interrupted) if take("banco-entrou", call) => {
                    run()?;
                    Err(StoreError::Interrupted)
                }
                Some(error) => Err(error),
                None => run(),
            }
        })
    }
}

async fn pause(key: &str) {
    let ms = read(key).and_then(|ms| ms.parse().ok());
    wait(ms.unwrap_or(0)).await;
}

/// Escreve enquanto a resposta não vem.
fn noted<T: 'static>(key: &'static str, answer: Reply<T>) -> Reply<T> {
    Box::pin(async move {
        write(key, "sim");
        let answer = answer.await;
        write(key, "");
        answer
    })
}

impl BatchStore for MemoryBatches {
    fn open(&self) -> Reply<Option<BatchRead>> {
        let answer = self.reply("open_batch", || {
            legible()?;
            Ok(kept().map(|mut read| {
                if self::read("banco-linha").as_deref() == Some("sumiu") {
                    let cards = read.cards.iter().filter(|card| card.copies > 0);
                    read.gone = cards.map(|card| card.no).collect();
                }
                read.batch.is_place_lost = is_lost(read.batch.defaults.location.as_ref());
                read
            }))
        });
        noted(OPENING, answer)
    }

    fn start(&self, id: BatchId, defaults: BatchDefaults) -> Reply<BatchStarted> {
        let answer = self.reply("start_batch", move || {
            legible()?;
            if let Some(read) = kept() {
                let is_other = read.batch.id != id;
                return Ok(BatchStarted { read, is_other });
            }
            if is_lost(defaults.location.as_ref()) {
                return Err(StoreError::NotFound);
            }
            let batch = Batch {
                id,
                opened_at: 0,
                closed_at: None,
                defaults,
                is_place_lost: false,
            };
            let read = BatchRead {
                batch,
                cards: Vec::new(),
                gone: Vec::new(),
            };
            save(&read);
            let is_other = false;
            Ok(BatchStarted { read, is_other })
        });
        noted(OPENING, answer)
    }

    fn set_defaults(&self, id: BatchId, defaults: BatchDefaults) -> Reply<Batch> {
        self.reply("set_defaults", move || {
            legible()?;
            let read = kept().filter(|read| read.batch.id == id);
            let closed = || StoreError::Invalid("a leva está fechada".into());
            let mut read = read.ok_or_else(closed)?;
            if is_lost(defaults.location.as_ref()) {
                return Err(StoreError::NotFound);
            }
            read.batch.defaults = defaults;
            save(&read);
            Ok(read.batch)
        })
    }

    fn keep(&self, id: BatchId, ask: BatchAsk) -> Reply<Kept> {
        let no = ask.no;
        if ask.take_anyway.is_some() {
            let before = read("banco-permissoes").unwrap_or_default();
            write("banco-permissoes", &format!("{before}{no} "));
        }
        let answer = self.reply("keep", move || keep(&id, ask));
        Box::pin(async move {
            mark(SENT, no, true);
            let answer = answer.await;
            mark(SENT, no, false);
            mark(REFUSED, no, !matches!(answer, Ok(Kept::Done { .. })));
            answer
        })
    }

    fn close(&self, id: BatchId, _: bool) -> Reply<i64> {
        let answer = self.reply("close_batch", move || {
            // A já terminada, o banco de verdade ainda a tem, e responde igual.
            if kept().is_some_and(|read| read.batch.id == id)
                && let Some(storage) = storage()
            {
                for key in [KEPT, UNREADABLE] {
                    let _ = Reflect::delete_property(&storage, &key.into());
                }
            }
            Ok(1)
        });
        noted(ENDING, answer)
    }
}

/// Põe a carta numa das listas de números, ou a tira.
fn mark(key: &str, no: u32, is_on: bool) {
    let list = read(key).and_then(|list| from_str(&list).ok());
    let mut list: Vec<u32> = list.unwrap_or_default();
    list.retain(|one| *one != no);
    if is_on {
        list.push(no);
    }
    write(key, &to_string(&list).unwrap_or_default());
}

/// Os locais que não foram excluídos.
fn places() -> Vec<(LocationId, String)> {
    let gone = read("local-excluido").unwrap_or_default();
    let places = [("azul", "Fichário azul"), ("caixa", "Caixa da estante")];
    let places = places.into_iter().filter(|(id, _)| *id != gone);
    let place = |(id, name): (&str, &str)| (LocationId(id.to_owned()), name.to_owned());
    places.map(place).collect()
}

fn is_lost(place: Option<&LocationId>) -> bool {
    place.is_some_and(|place| !places().iter().any(|(id, _)| id == place))
}

fn kept() -> Option<BatchRead> {
    from_str(&read(KEPT)?).ok()
}

/// O erro da leva aberta que não se lê, se é o caso.
fn legible() -> Result<(), StoreError> {
    let bad = kept().filter(|_| read(UNREADABLE).is_some());
    bad.map_or(Ok(()), |read| {
        Err(StoreError::UnreadableBatch(read.batch.id))
    })
}

fn save(batch: &BatchRead) {
    write(KEPT, &to_string(batch).unwrap_or_default());
}

/// A linha da coleção de onde tirar, se foi mexida por fora.
fn touched_line(entry: Option<&BatchEntry>) -> CollectionCard {
    let print = entry.and_then(|entry| entry.print.clone());
    CollectionCard {
        id: CollectionCardId("linha".to_owned()),
        location: entry.and_then(|entry| entry.location.clone()),
        name: entry.map_or_default(|entry| entry.name.clone()),
        quantity: 5,
        finish: entry.map_or_default(|entry| entry.finish),
        condition: entry.map_or_default(|entry| entry.condition),
        proxy: entry.is_some_and(|entry| entry.proxy),
        for_trade: false,
        oracle_id: print.as_ref().map(|print| print.oracle_id.clone()),
        printing_id: print.map(|print| print.id),
        printing: None,
        added_at: 0,
        tags: Vec::new(),
    }
}

/// O que o banco de verdade nem lê.
fn check(ask: &BatchAsk) -> Result<(), StoreError> {
    let invalid = |reason: &'static str| Err(StoreError::Invalid(reason.into()));
    if ask.copies > 0 && ask.step != BatchStep::In {
        return invalid("só a carta resolvida tem cópias");
    }
    let has_card = ask.copies > 0 || ask.step == BatchStep::Twin;
    let Some(entry) = &ask.entry else {
        return if has_card {
            invalid("falta dizer que carta é")
        } else {
            Ok(())
        };
    };
    match &entry.print {
        Some(print) if print.id.is_empty() || print.oracle_id.is_empty() => {
            invalid("impressão sem id ou sem oracle_id")
        }
        _ => Ok(()),
    }
}

/// O que o banco diz da linha de onde se tira, se não deixa.
fn refuse(old: &BatchCard, ask: &BatchAsk) -> Option<Kept> {
    let yes = ask.take_anyway.as_ref();
    let is_moving = old.copies > 0 && ask.copies > 0 && ask.entry != old.entry;
    let is_taking = ask.copies < old.copies || is_moving;
    match read("banco-linha").as_deref() {
        Some("mexida") if is_taking || yes.is_some() => {
            let line = Box::new(touched_line(old.entry.as_ref()));
            let is_seen = yes.is_some_and(|yes| *yes == LineSeen::Here { line: line.clone() });
            (!is_seen).then_some(Kept::LineTouched { line })
        }
        // Sem a linha, nem somar dá.
        Some("sumiu") if old.copies > 0 && ask.copies != old.copies || is_moving => {
            (yes != Some(&LineSeen::Gone)).then_some(Kept::LineGone)
        }
        _ => None,
    }
}

/// As respostas do banco de verdade, na mesma ordem.
fn keep(id: &BatchId, ask: BatchAsk) -> Result<Kept, StoreError> {
    check(&ask)?;
    legible()?;
    // Corrigir a de uma leva terminada o banco aceita, mas esta tela não chega a pedir.
    let is_marked_there = read("linha-proxy").is_some();
    let Some(mut read) = kept().filter(|read| read.batch.id == *id) else {
        return Ok(Kept::Closed);
    };
    let at = read.cards.binary_search_by_key(&ask.no, |card| card.no);
    let old = at.ok().map(|at| read.cards[at].clone());
    let done = |card: BatchCard, has_written: bool| Kept::Done {
        card: Box::new(card),
        // A tela só olha se veio: a coleção de mentira não muda.
        written: has_written.then(Box::default),
    };
    if let Some(old) = old.as_ref().filter(|old| old.is_done(&ask)) {
        return Ok(done(old.clone(), false));
    }
    if old.as_ref().map(|old| old.rev) != ask.seen {
        let card = old.map(Box::new);
        return Ok(Kept::Outdated { card });
    }
    if let Some(refused) = old.as_ref().and_then(|old| refuse(old, &ask)) {
        return Ok(refused);
    }
    let mut ask = ask;
    if let Some(old) = &old {
        ask.entry = old.wanted(&ask);
    }
    let place = ask.entry.as_ref().and_then(|entry| entry.location.as_ref());
    let has_none = old.as_ref().is_none_or(|old| old.copies == 0);
    if has_none && ask.copies > 0 && is_lost(place) {
        return Ok(Kept::PlaceLost);
    }
    let auto = auto_after(old.as_ref(), &ask);
    let has_written = old.as_ref().map_or(0, |old| old.copies) != ask.copies
        || ask.copies > 0 && old.as_ref().is_some_and(|old| old.entry != ask.entry);
    // A coleção de mentira só muda por fora na marca de proxy.
    let (mut was, told) = old
        .as_ref()
        .map_or_default(|old| old.after(&ask, ask.entry.as_ref()));
    if old.as_ref().is_some_and(|old| old.copies > 0) && ask.copies == 0 {
        was = ask.entry.clone().map(|entry| LineWas {
            entry: BatchEntry {
                proxy: entry.proxy || is_marked_there,
                ..entry
            },
            for_trade: false,
            tags: Vec::new(),
        });
    }
    let card = BatchCard {
        no: ask.no,
        rev: old.map_or(0, |old| old.rev) + 1,
        step: ask.step,
        name: ask.name,
        reading: ask.reading,
        entry: ask.entry,
        copies: ask.copies,
        auto,
        was,
        told,
        checked_at: None,
    };
    match at {
        Ok(at) => read.cards[at] = card.clone(),
        Err(at) => read.cards.insert(at, card.clone()),
    }
    save(&read);
    Ok(done(card, has_written))
}
