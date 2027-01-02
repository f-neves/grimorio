//! A tela da câmera: a carta em cima, e embaixo a pergunta que espera a pessoa ou, sem nenhuma, a
//! carta que está sendo lida, com as que passaram.

use std::{rc::Rc, time::Duration};

use grimorio_core::{
    batch::{Batch as BankBatch, BatchCard, BatchId, Kept},
    collection::LocationId,
    csv::{CardCondition, CardFinish},
    print_index::PrintIndexState,
    scan::{Limits, PATIENCE_MS, Print, ScanMode},
    storage::StoreError,
};
use js_sys::{Function, Promise, Reflect};
use leptos::{
    ev, html,
    prelude::*,
    task::spawn_local,
    wasm_bindgen::{JsCast, JsValue},
    web_sys,
};
use wasm_bindgen_futures::JsFuture;

use super::{
    Area, CardReader, CardState, Defaults, Entered, KeptBatch, Out, Question, ReaderEvent,
    ReaderHint, ReaderStatus, Reread, ScanStores, SeekEvent, StatusReply, Zoom,
    alerts::{Alerts, Ring},
    batch::{Answer, Batch, Doubt, Entry, Mark, Stuck, Unsaved, bank},
    catalog::{catalog, clock_note, follow_catalog, missing as lacks},
    check::{answered, check},
    images,
    list::list,
    more::more,
    question::{Shown, Wide, picture_at, question, shown},
    screen::SharedBatch,
    send::{self, Sending, follow_sending},
    sight::{Tap, advice, follow_area, show_camera, sight},
    steady::{Act, Offer, Run, aim, aim_at, aim_undo, keep_focus, moved, steady, steady_button},
    terms::{summary, terms},
};
pub(super) use crate::langs::{LANGS, lang_name};
use crate::{
    Notices,
    access::Access,
    card_data::CardData,
    collection_list::counted,
    deck_code::{CollectionCode, LoadCards},
    failure::is_unsure,
    modal::Modal,
    parts::{Button, Loading},
    shell::ScreenHeader,
};

/// "ABC 146", como está escrito na carta.
pub(super) fn code(print: &Print) -> String {
    let set = print.printed_set.to_uppercase();
    format!("{set} {}", print.printed_number)
}

pub(super) fn year(print: &Print) -> &str {
    print.released_at.get(..4).unwrap_or_default()
}

pub(super) fn finish_name(finish: CardFinish) -> &'static str {
    match finish {
        CardFinish::Nonfoil => "comum",
        CardFinish::Foil => "foil",
        CardFinish::Etched => "etched",
    }
}

/// "ABC 146 · 2009 · inglês · comum".
pub(super) fn detail(entered: &Entered) -> String {
    let finish = finish_name(entered.finish);
    // A mesma impressão em dois idiomas são duas linhas da coleção: diz-se sempre qual é.
    let lang = entered.lang.as_deref().map_or_default(lang_name);
    // A nova é a de sempre.
    let is_worn = entered.condition != CardCondition::NearMint;
    let condition = if is_worn {
        entered.condition.code()
    } else {
        ""
    };
    let proxy = if entered.proxy { "proxy" } else { "" };
    let code = code(&entered.print);
    let parts = [&*code, year(&entered.print), lang, finish, condition, proxy];
    let parts = parts.into_iter().filter(|part| !part.is_empty());
    parts.collect::<Vec<_>>().join(" · ")
}

/// Os botões da carta da câmera, menos o "Desfazer", que é do último gesto.
fn offers(desk: Desk, batch: &Batch, entry: &Entry) -> [Option<Act>; 3] {
    let is_failed = entry.error.is_some();
    let has_copy = entry.entered().is_none() || entry.copies > 0;
    let is_out = matches!(entry.state, Some(CardState::Out(_) | CardState::Same(_)));
    let again = desk.again.read();
    let again = again.as_ref().filter(|again| again.no == entry.no);
    let first = if is_failed {
        Some(Act::Retry)
    } else {
        let has_failed = again.is_some_and(|again| matches!(again.answer, Some(Err(_))));
        let can = batch.can_reread(entry.no) || has_failed;
        can.then_some(Act::Reread)
    };
    let has_report = again.is_some_and(|again| again.report().is_some());
    let last = if has_report { Act::Copy } else { Act::More };
    [
        first,
        (has_copy && !is_out).then_some(Act::Cancel),
        (has_report || entry.state.is_some()).then_some(last),
    ]
}

/// O botão de uma carta que já passou.
fn line_offer(entry: &Entry) -> Option<Act> {
    match entry.state {
        _ if entry.error.is_some() => Some(Act::Retry),
        Some(CardState::In(_)) if entry.copies == 0 => Some(Act::Redo),
        Some(CardState::In(_)) => Some(Act::More),
        _ => None,
    }
}

/// Por que ela não ficou gravada como se quer.
pub(super) fn failed(entry: &Entry, access: Access) -> Option<String> {
    let error = entry.error.as_ref()?;
    Some(if entry.is_missing() {
        "Ela já não estava guardada nesta leva. Toque em Tentar para gravar de novo.".to_owned()
    } else {
        format!("{} {}", entry.trouble(), access.explain(error))
    })
}

/// O que falta dizer dela, numa frase.
fn missing(entry: &Entry) -> String {
    let text = entry.missing().map_or_default(Doubt::text);
    let end = if text.ends_with('?') { "" } else { "." };
    format!("{text}{end}")
}

/// O que houve com a carta. `is_here` é a que está na câmera.
pub(super) fn told(entry: &Entry, is_here: bool, access: Access) -> String {
    if let Some(failed) = failed(entry, access) {
        return failed;
    }
    let Some(state) = &entry.state else {
        let is_named = entry.name.is_some();
        return if is_named {
            "Ainda não é certo. Lendo…"
        } else {
            "Lendo…"
        }
        .to_owned();
    };
    let text = match state {
        CardState::Unread if is_here => {
            "Continuo tentando. Incline um pouco a carta ou aproxime.".to_owned()
        }
        CardState::In(_) if entry.asks() && entry.block.is_none() => {
            format!("Entrou, e ficou para conferir: {}", missing(entry))
        }
        _ if entry.missing().is_some() => format!("Ficou para conferir: {}", missing(entry)),
        CardState::In(_) if entry.has_no_line() => "Não está mais na coleção.".to_owned(),
        CardState::Ask(_) | CardState::Twin(_) | CardState::Unread => "Não entrou.".to_owned(),
        CardState::Same(_) => "Era a mesma carta. Não somei.".to_owned(),
        CardState::Out(Out::Token) => "É uma ficha. Não entra na coleção.".to_owned(),
        CardState::Out(Out::Dropped) => "Cancelada. Ficou de fora.".to_owned(),
        CardState::In(_) if !entry.is_settled() && entry.copies == 0 => "Tirando…".to_owned(),
        CardState::In(_) if !entry.is_settled() => "Gravando…".to_owned(),
        CardState::In(entered) => match entry.copies {
            // É assim que ela volta.
            0 => format!("Cancelada. {}", detail(entered)),
            1 => format!("✓ Entrou. {}", detail(entered)),
            copies => format!("✓ Entrou. {} · {copies} cópias", detail(entered)),
        },
    };
    // A da câmera o diz à parte, por baixo dos botões.
    let note = entry.entered().and_then(|_| entry.proxy_note());
    let text = match note.filter(|_| !is_here) {
        Some(note) => format!("{text}. {note}"),
        None => text,
    };
    if entry.was_outdated() {
        format!("Ela já tinha mudado, e mostro como está. {text}")
    } else {
        text
    }
}

pub(super) fn name_of(entry: &Entry) -> String {
    let name = entry.printed().or(entry.name.as_deref());
    name.unwrap_or("Carta sem nome lido").to_owned()
}

/// "É a Syr Konrad, the Grim", na que traz outro nome impresso.
pub(super) fn alias(entry: &Entry) -> Option<String> {
    let name = entry.name.as_ref().filter(|_| entry.printed().is_some());
    name.map(|name| format!("É a {name}"))
}

/// A frase que o leitor de tela ouve: uma por carta, quando ela se resolve.
fn spoken(entry: &Entry, access: Access) -> String {
    let mut name = name_of(entry);
    if let Some(common) = entry.name.as_ref().filter(|_| entry.printed().is_some()) {
        // Os dois, para quem ouve: um é o da carta na mão, e o outro, o da coleção.
        name = format!("{name}, que é a {common}");
    }
    let is_plain = entry.error.is_none() && entry.block.is_none() && !entry.was_outdated();
    match &entry.state {
        Some(CardState::In(_)) if entry.has_no_line() => {
            format!("{name}: {}", told(entry, true, access))
        }
        Some(CardState::In(entered)) if is_plain && entry.copies == 1 => {
            let note = entry.proxy_note().map_or_default(|note| format!(" {note}"));
            let lang = entered.lang.as_deref().map_or_default(lang_name);
            let code = code(&entered.print);
            format!("{name}, {code}, {lang}, entrou.{note}")
        }
        Some(CardState::In(_)) if is_plain && entry.copies > 1 => {
            format!("{name}: {} cópias.", entry.copies)
        }
        _ => format!("{name}: {}", told(entry, true, access)),
    }
}

/// Um toque que mudou várias de uma vez, para o mesmo roteiro.
fn tell_group(nos: &[u32]) {
    for no in nos {
        tell_test(*no, || "Volta".to_owned());
    }
}

/// O toque que valeu, ou o que houve com a leva, para o roteiro sorteado conferir. Só na montagem
/// de desenvolvimento.
fn tell_test(no: u32, what: impl FnOnce() -> String) {
    if cfg!(debug_assertions) {
        leptos::logging::log!("câmera: {no} {}", what());
    }
}

/// O que a tela sabe do leitor. Some com ela; a leva, não.
#[derive(Clone, Copy)]
pub(super) struct Desk {
    inner: StoredValue<Inner, LocalStorage>,
    pub(super) access: Access,
    pub(super) batch: SharedBatch,
    pub(super) status: RwSignal<Option<ReaderStatus>>,
    /// O catálogo de cartas. `None` se o leitor não precisa de um.
    pub(super) index: RwSignal<Option<PrintIndexState>>,
    pub(super) is_running: RwSignal<bool>,
    /// Há uma carta na câmera?
    has_card: RwSignal<bool>,
    /// O que ajudaria a ler a que está na câmera.
    pub(super) hint: RwSignal<Option<ReaderHint>>,
    /// O zoom que vale, e os que se oferecem. `None` com a câmera desligada.
    pub(super) zoom: RwSignal<Option<Zoom>>,
    /// A lanterna está acesa? `None` se não há uma, ou com a câmera desligada.
    pub(super) torch: RwSignal<Option<bool>>,
    pub(super) alerts: RwSignal<Alerts>,
    /// O que um botão sobre a câmera acaba de fazer, e quantas vezes já se disse algo assim.
    pub(super) note: RwSignal<Option<&'static str>>,
    pub(super) noted: StoredValue<u32>,
    /// O que já se disse de uma imagem que não se guardou.
    pub(super) told_images: StoredValue<Option<&'static str>>,
    /// Onde se tocou na imagem, enquanto se mostra.
    pub(super) tapped: RwSignal<Option<Tap>>,
    /// Por que parou, se não foi a pessoa.
    stopped: RwSignal<Option<String>>,
    pub(super) said: RwSignal<String>,
    /// A leva guardada não veio.
    load_error: RwSignal<Option<StoreError>>,
    /// A lista da leva, por cima da câmera.
    list: Modal,
    /// Todas as edições de uma carta, por cima da pergunta.
    pub(super) wide: RwSignal<Option<Wide>>,
    /// Os padrões da leva, por cima da câmera.
    pub(super) terms: Modal,
    /// O envio das imagens, por cima dos padrões.
    pub(super) sending: Sending,
    /// Os locais da coleção, para os padrões. `None` enquanto não chegam.
    pub(super) places: RwSignal<Option<Places>>,
    /// As que esperam a pessoa, por cima da câmera ou da leva.
    check: Modal,
    /// O que se acaba de responder ali.
    pub(super) answered: RwSignal<Option<String>>,
    /// A carta cuja pergunta a pessoa abriu.
    pub(super) asked: RwSignal<Option<u32>>,
    ask_mode: Modal,
    /// A carta de "Mais opções".
    pub(super) more: RwSignal<Option<u32>>,
    more_mode: Modal,
    /// A que se mandou ler de novo por último.
    again: RwSignal<Option<Again>>,
    /// A leva termina assim que o banco tiver o que ficou de fora.
    pub(super) is_leaving: RwSignal<bool>,
    /// A carta que se busca pelo nome, e o que se escreveu.
    pub(super) hunting: RwSignal<Option<u32>>,
    pub(super) hunted: RwSignal<String>,
    /// "Todas as edições" e a busca também fecham com o voltar do aparelho, cada uma por si.
    wide_mode: Modal,
    hunt_mode: Modal,
    /// Como a carta estava quando as edições ou a busca abriram.
    opened: RwSignal<Option<(u32, Mark)>>,
    /// Para a coleção que está na tela, se a pessoa foi a ela com a gravação a caminho.
    collection: Option<CollectionCode>,
    /// Para as fichas do que foi a ela.
    data: Option<CardData>,
}

/// Uma leitura recusada.
#[derive(Clone, Debug, PartialEq)]
struct Again {
    no: u32,
    /// O que o leitor respondeu. O erro já vem escrito.
    answer: Option<Result<Reread, String>>,
    /// Se deu para copiar o que se leu, depois do toque.
    copied: Option<bool>,
    /// A leitura nova não veio no tempo dela.
    is_late: bool,
}

/// Quanto se espera pela leitura nova antes de pedir a carta: o dobro do prazo do leitor.
const REREAD_WAIT: Duration = Duration::from_millis(2 * PATIENCE_MS);

impl Again {
    /// O que se leu dela, se há o que copiar.
    fn report(&self) -> Option<&str> {
        let answer = self.answer.as_ref()?.as_ref().ok()?;
        Some(&*answer.report).filter(|report| !report.is_empty())
    }

    /// A carta que a câmera ainda procura. Parada, ou já com outra carta, não se espera nada.
    fn waited(&self, batch: &Batch, is_running: bool) -> Option<u32> {
        let is_open = match &self.answer {
            None => true,
            Some(answer) => answer.as_ref().is_ok_and(|answer| answer.is_here),
        };
        let is_last = batch.current().is_some_and(|entry| entry.no == self.no);
        (is_open && is_last && is_running && !self.is_late).then_some(self.no)
    }

    fn text(&self, is_running: bool) -> String {
        let is_gone = match &self.answer {
            Some(Ok(answer)) => self.is_late || !answer.is_here,
            _ => self.is_late,
        };
        match (self.copied, &self.answer) {
            (Some(true), _) => "Copiei. Cole na conversa.".to_owned(),
            (Some(false), _) => "Não consegui copiar.".to_owned(),
            (_, Some(Err(why))) => format!("Não consegui ler de novo. {why}"),
            _ if is_gone => {
                let first = if is_running {
                    "Mostre"
                } else {
                    "Toque em Iniciar e mostre"
                };
                format!("{first} a carta de novo.")
            }
            _ => "Lendo de novo…".to_owned(),
        }
    }
}

type Places = Result<Vec<(LocationId, String)>, StoreError>;

struct Inner {
    stores: ScanStores,
    /// Uma pergunta ao leitor mais nova que esta já saiu?
    asked: u32,
    /// A última leitura que saiu da câmera.
    gone: u32,
    /// A última que ele contou.
    last: u32,
    ring: Ring,
    /// Os avisos já ditos a quem ouve, desta carta.
    hinted: Vec<ReaderHint>,
    /// O lugar da câmera que o leitor conhece.
    area: Area,
    camera: NodeRef<html::Div>,
}

impl Desk {
    pub(super) fn reader(self) -> Rc<dyn CardReader> {
        self.inner
            .with_value(|inner| Rc::clone(&inner.stores.reader))
    }

    pub(super) fn cards(self) -> LoadCards {
        self.inner
            .with_value(|inner| Rc::clone(&inner.stores.cards))
    }

    /// O que cada opção da pergunta grava, com os padrões de quando a carta passou.
    pub(super) fn choices(self, no: u32, asked: &Question) -> Vec<Entered> {
        let batch = self.batch.read_untracked();
        batch.get(no).map_or_default(|entry| entry.choices(asked))
    }

    pub(super) fn stores(self) -> ScanStores {
        self.inner.with_value(|inner| inner.stores.clone())
    }

    /// Nada do que se lê vai para a coleção?
    pub(super) fn is_rehearsal(self) -> bool {
        self.inner.with_value(|inner| inner.stores.is_rehearsal)
    }

    pub(super) fn camera(self) -> Option<NodeRef<html::Div>> {
        self.inner.try_with_value(|inner| inner.camera)
    }

    /// Abre as edições ou a busca de uma carta. De umas para a outra, vale o que se viu primeiro.
    fn open_over(self, no: u32) {
        let is_open = untrack(|| self.wide.read().is_some() || self.hunting.read().is_some());
        if !is_open {
            let mark = self.batch.read_untracked().get(no).map(Entry::mark);
            self.opened.set(mark.map(|mark| (no, mark)));
        }
    }

    /// A carta das edições ou da busca, se ela mudou depois de abrirem.
    pub(super) fn changed_under(self, batch: &Batch) -> Option<u32> {
        let is_open = self.wide.read().is_some() || self.hunting.read().is_some();
        let opened = self.opened.read();
        let (no, mark) = opened.as_ref().filter(|_| is_open)?;
        let now = batch.get(*no).map(Entry::mark);
        (now.as_ref() != Some(mark)).then_some(*no)
    }

    /// Falta o catálogo: nem a câmera abre, nem a leva se relê, porque as edições estão nele.
    fn lacks_catalog(self) -> bool {
        lacks(self.index.read().as_ref()).is_some()
    }

    pub(super) fn run(self) -> Run {
        Callback::new(move |(no, act)| {
            tell_test(no, || format!("{act:?}"));
            self.act(no, act);
        })
    }

    fn area(self) -> Option<Area> {
        let camera = self.camera()?.try_get_untracked()??;
        let place = camera.get_bounding_client_rect();
        let (mut left, mut top) = (place.left(), place.top());
        if let Some(seen) = window().visual_viewport() {
            left -= seen.offset_left();
            top -= seen.offset_top();
        }
        Some([left, top, place.width(), place.height()])
    }

    /// Diz o lugar da câmera ainda que seja o mesmo.
    pub(super) fn place_again(self) {
        self.inner
            .try_update_value(|inner| inner.area = Area::default());
        self.place();
    }

    /// Diz ao leitor onde a câmera está, se ela mudou de lugar.
    pub(super) fn place(self) {
        if self.status.try_get_untracked().flatten() != Some(ReaderStatus::Ready) {
            return;
        }
        let Some(area) = self.area() else {
            return;
        };
        let is_new = self.inner.try_update_value(|inner| {
            let mut sides = inner.area.iter().zip(&area);
            let is_new = sides.any(|(old, new)| (old - new).abs() > 0.01);
            if is_new {
                inner.area = area;
            }
            is_new
        });
        if is_new == Some(true) {
            self.reader().set_area(area);
        }
    }

    /// Vê-se a câmera: ela lê cartas, ou procura o código do computador.
    pub(super) fn is_seeing(self) -> bool {
        self.is_running.get() || self.sending.is_seeking()
    }

    /// Procura o código do computador com a câmera onde ela está na tela.
    pub(super) fn find_computer(self, heard: Box<dyn Fn(SeekEvent)>) -> StatusReply {
        let area = self.area().unwrap_or_default();
        self.inner.update_value(|inner| inner.area = area);
        self.reader().find_computer(area, heard)
    }

    /// A câmera não é mais, ou ainda não é, da procura do código. De volta à leva, o leitor ouve o
    /// lugar dela outra vez.
    pub(super) fn end_search(self) {
        self.stop(Some("Parei enquanto você enviava as imagens.".to_owned()));
        self.inner
            .update_value(|inner| inner.area = Area::default());
    }

    /// Diz isto no lugar de por que a leitura parou, se ela não voltou.
    pub(super) fn rest(self, text: &str) {
        if !self.is_running.get_untracked() {
            self.stopped.set(Some(text.to_owned()));
        }
    }

    /// Espera a resposta do leitor e, se dá para ler, liga a câmera, ainda sem ler.
    fn check(self, ask: impl FnOnce(&dyn CardReader) -> StatusReply) {
        if untrack(|| self.batch.read().is_stuck() || self.lacks_catalog()) {
            return;
        }
        let turn = self.inner.try_update_value(|inner| {
            inner.asked += 1;
            inner.asked
        });
        let reader = self.reader();
        let answer = ask(&*reader);
        spawn_local(async move {
            let is_last = move || self.inner.try_with_value(|inner| inner.asked) == turn;
            let mut status = answer.await;
            // A tela pode ter fechado, ou perguntado de novo.
            if !is_last() {
                return;
            }
            if status == ReaderStatus::Ready {
                let area = self.area().unwrap_or_default();
                self.inner.update_value(|inner| inner.area = area);
                status = reader.open(area).await;
                if !is_last() {
                    return;
                }
            }
            self.status.set(Some(status));
            // Ela pode ter mudado de lugar enquanto abria.
            self.place();
        });
    }

    /// Traz a leva guardada. Sem ela não se lê: os números se repetiriam.
    fn load(self) {
        self.load_error.set(None);
        let is_known = |batch: &Batch| batch.is_loaded() && !batch.is_unsure_of_defaults();
        if self.batch.with_untracked(is_known) {
            return;
        }
        let stores = self.stores();
        // Com a leva já aqui, só falta saber dos padrões: a que terminou não começa outra.
        let is_loaded = self.batch.with_untracked(Batch::is_loaded);
        let defaults = self.batch.with_untracked(|batch| batch.defaults().clone());
        spawn_local(async move {
            let answer = if is_loaded {
                let open = stores.batches.open().await;
                open.map(|open| Opened::Again(open.map(|read| read.batch)))
            } else {
                open_or_start(&stores, defaults).await
            };
            match answer {
                Ok(opened) => {
                    self.batch.try_update(|batch| match opened {
                        Opened::Again(open) => batch.reread(open.as_ref()),
                        // Outra visita à tela pode tê-la trazido antes.
                        Opened::First(..) if batch.is_loaded() => {}
                        Opened::First(kept, is_place_lost) => {
                            batch.load(*kept);
                            if is_place_lost {
                                batch.lose_place();
                            }
                        }
                    });
                    self.send(&stores);
                }
                Err(StoreError::UnreadableBatch(id)) => {
                    self.batch.try_update(|batch| batch.found_unreadable(&id));
                }
                Err(error) => {
                    let _ = self.load_error.try_set(Some(error));
                }
            }
        });
    }

    pub(super) fn load_places(self) {
        self.places.set(None);
        let answer = (self.stores().places)();
        spawn_local(async move {
            let _ = self.places.try_set(Some(answer.await));
        });
    }

    fn stop(self, why: Option<String>) {
        self.is_running.set(false);
        self.has_card.set(false);
        self.show_hint(None);
        self.zoom.set(None);
        self.torch.set(None);
        self.note.set(None);
        self.tapped.set(None);
        self.inner.update_value(|inner| inner.hinted.clear());
        self.stopped.set(why);
    }

    fn pause(self, why: &str) {
        if self.is_running.get_untracked() {
            self.reader().pause();
            self.stop(Some(why.to_owned()));
        }
    }

    /// Quem esperava resposta fica com o que se leu. A resposta ainda pode chegar.
    fn leave(self) {
        self.batch.try_update(Batch::leave);
        self.save();
    }

    /// Troca o aviso. Quem ouve recebe cada um uma vez por carta, ainda que ele vá e volte.
    fn show_hint(self, hint: Option<ReaderHint>) {
        let old = self.hint.get_untracked();
        if old == hint {
            return;
        }
        self.hint.set(hint);
        let Some(hint) = hint else {
            // Dito de novo para a carta seguinte, o mesmo texto não se ouviria.
            if old.is_some_and(|old| self.said.with_untracked(|said| said == advice(old))) {
                self.said.set(String::new());
            }
            return;
        };
        let is_new = self.inner.try_update_value(|inner| {
            let is_new = !inner.hinted.contains(&hint);
            if is_new {
                inner.hinted.push(hint);
            }
            is_new
        });
        if is_new == Some(true) {
            self.said.set(advice(hint).to_owned());
        }
    }

    /// Outra carta, ou nenhuma: o aviso era da que estava ali.
    fn follow_card(self, event: &ReaderEvent) {
        let is_other = self.inner.try_update_value(|inner| match *event {
            ReaderEvent::Gone { reading } if reading >= inner.last => {
                inner.last = reading;
                inner.hinted.clear();
                true
            }
            ReaderEvent::Name { reading, .. }
            | ReaderEvent::Unbroken { reading, .. }
            | ReaderEvent::Decision { reading, .. }
                if reading > inner.last =>
            {
                // Se a de antes saiu, o que já se disse foi desta, ainda sem número.
                if inner.gone < inner.last {
                    inner.hinted.clear();
                }
                inner.last = reading;
                true
            }
            _ => false,
        });
        if is_other == Some(true) {
            self.show_hint(None);
        }
    }

    fn hear(self, event: ReaderEvent) {
        // Não é de carta nenhuma, e pode vir antes de a leva guardada chegar.
        if let ReaderEvent::Zoom(zoom) = event {
            self.zoom.set(Some(zoom));
            return;
        }
        if let ReaderEvent::Torch(torch) = event {
            self.torch.set(torch);
            return;
        }
        if let ReaderEvent::Opened(opening) = event {
            self.batch.update(|batch| batch.opened(opening));
            return;
        }
        self.follow_card(&event);
        let is_open = |batch: &Batch| batch.is_loaded() && !batch.is_ending();
        if !self.batch.with_untracked(is_open) {
            return;
        }
        match event {
            ReaderEvent::Name {
                reading,
                name,
                title,
            } => {
                self.batch
                    .update(|batch| batch.named(reading, name, title.as_deref()));
                self.see(reading);
            }
            ReaderEvent::Unbroken { reading, from } => {
                self.batch.update(|batch| batch.unbroken(reading, from));
            }
            ReaderEvent::Decision { reading, decision } => {
                let held = untrack(|| self.held());
                self.batch.update(|batch| {
                    batch.hold(held);
                    batch.decide(reading, *decision);
                });
                let batch = self.batch.read_untracked();
                if let Some(entry) = batch.current().filter(|_| batch.is_current(reading)) {
                    self.inner.update_value(|inner| inner.ring.follow(entry.no));
                }
                drop(batch);
                self.see(reading);
            }
            ReaderEvent::Proxy { reading, mark } => {
                self.batch.update(|batch| batch.marked(reading, mark));
            }
            ReaderEvent::Gone { reading } => {
                self.inner
                    .update_value(|inner| inner.gone = inner.gone.max(reading));
                if untrack(|| self.batch.read().is_current(reading)) {
                    self.has_card.set(false);
                }
                self.batch.update(|batch| batch.gone(reading));
            }
            // Com a leitura parada, o que chega já não ajuda.
            ReaderEvent::Hint(hint) => {
                let is_running = self.is_running.get_untracked();
                self.show_hint(hint.filter(|_| is_running));
                return;
            }
            ReaderEvent::Stopped(why) => self.stop(Some(why)),
            ReaderEvent::Zoom(_) | ReaderEvent::Torch(_) | ReaderEvent::Opened(_) => {}
        }
        self.save();
    }

    /// A carta que a pessoa tem aberta: o que ela escolhe não some debaixo do dedo.
    fn held(self) -> Option<u32> {
        let wide = self.wide.read().as_ref().map(|wide| wide.no);
        let over = wide.or(self.hunting.get());
        over.or(self.asked.get())
    }

    /// Há carta na câmera, se a leitura é a última e ela ainda não saiu.
    fn see(self, reading: u32) {
        let is_here = self.inner.with_value(|inner| reading > inner.gone);
        if is_here
            && self.is_running.get_untracked()
            && untrack(|| self.batch.read().is_current(reading))
        {
            self.has_card.set(true);
        }
    }

    /// Manda o que mudou na leva, e diz o fim de cada uma.
    pub(super) fn save(self) {
        self.send(&self.stores());
    }

    /// O mesmo, para quem pode sobrar depois da tela.
    pub(super) fn send(self, stores: &ScanStores) {
        for no in self
            .batch
            .try_update(Batch::take_touched)
            .unwrap_or_default()
        {
            let image = self.batch.try_update(|batch| batch.image_ask(no));
            if let Some(image) = image.flatten() {
                images::send(self, image, stores);
            }
            self.send_one(no, stores.clone());
        }
    }

    /// Avisa, se é a carta da câmera e ainda não se avisou.
    fn ring(self, no: u32, stores: &ScanStores) {
        let what = self.batch.try_with_untracked(|batch| {
            let entry = batch.get(no)?;
            entry.sign()
        });
        let Some(what) = what.flatten() else {
            return;
        };
        let is_due = self.is_running.try_get_untracked() == Some(true)
            && self
                .inner
                .try_update_value(|inner| inner.ring.take(no, what))
                == Some(true);
        let sign = self.alerts.try_get_untracked().filter(|_| is_due);
        if let Some(sign) = sign.and_then(|alerts| alerts.sign(what)) {
            stores.reader.signal(sign);
        }
    }

    fn send_one(self, no: u32, stores: ScanStores) {
        let Self {
            access,
            batch,
            said,
            ..
        } = self;
        let next = move || {
            let next = batch.try_update(|batch| {
                let ask = batch.next_write(no)?;
                Some((batch.id().clone(), ask))
            });
            next.flatten()
        };
        // A tela pode ter fechado, e a gravação segue.
        let say = move || {
            let text = batch.with_untracked(|batch| {
                let entry = batch.get(no).filter(|entry| !entry.is_writing())?;
                Some(spoken(entry, access))
            });
            if let Some(text) = text
                && said.try_with_untracked(|said| *said != text) == Some(true)
            {
                said.set(text);
            }
        };
        let Some(ask) = next() else {
            say();
            self.ring(no, &stores);
            return;
        };
        spawn_local(async move {
            let mut ask = Some(ask);
            while let Some((id, sent)) = ask.take() {
                let answer = stores.batches.keep(id, sent).await;
                let has_written = match &answer {
                    Ok(Kept::Done { written, .. }) => written.is_some(),
                    Ok(_) => false,
                    Err(error) => is_unsure(error),
                };
                if has_written && !stores.is_rehearsal {
                    batch.try_update_untracked(Batch::owe_sheets);
                    if let Some(collection) = self.collection {
                        collection.reread_data();
                    }
                }
                let prints = match &answer {
                    Ok(Kept::Outdated { card: Some(card) }) => {
                        prints(&stores, std::slice::from_ref(card)).await
                    }
                    // Na coleção, a pessoa pode ter dito que é de outra edição.
                    Ok(Kept::Done { card, .. }) if card.was.is_some() => {
                        prints(&stores, std::slice::from_ref(card)).await
                    }
                    _ => Ok(Vec::new()),
                };
                // Sem o índice, mostra-se o que o banco sabe dela.
                let prints = prints.unwrap_or_default();
                let has_more = batch.try_update(|batch| batch.wrote(no, answer, &prints));
                // O que o banco disse desta pode mudar o que se sabe das outras.
                self.send(&stores);
                if has_more == Some(true) {
                    ask = next();
                }
            }
            say();
            self.ring(no, &stores);
            // A que se gravou depois de a tela fechar.
            if self.inner.try_with_value(|_| ()).is_none() {
                self.ask_sheets();
            }
        });
    }

    /// Pede as fichas do que foi à coleção, no fim da leva e ao sair.
    fn ask_sheets(self) {
        let is_due = self.batch.try_update_untracked(Batch::take_sheets);
        if let Some(data) = self.data.filter(|_| is_due == Some(true)) {
            data.check();
        }
    }

    /// Procura todas as edições da carta.
    fn widen(self, no: u32, name: String) {
        self.open_over(no);
        let answer = self.reader().printings(&name);
        self.wide.set(Some(Wide {
            no,
            name: name.clone(),
            found: None,
            picked: None,
        }));
        self.wide_mode.enter();
        let access = self.access;
        spawn_local(async move {
            let found = answer.await.map_err(|error| access.explain(&error));
            // Só se ainda é o que está na tela.
            let is_waited = |wide: &Option<Wide>| {
                let wide = wide.as_ref();
                wide.is_some_and(|wide| wide.no == no && wide.name == name && wide.found.is_none())
            };
            if self.wide.try_with_untracked(is_waited) == Some(true) {
                self.wide.update(|wide| {
                    if let Some(wide) = wide {
                        wide.found = Some(found);
                    }
                });
            }
        });
    }

    /// Termina a leva e começa outra.
    fn finish(self) {
        let Some(id) = self.batch.try_update(Batch::begin_end).flatten() else {
            return;
        };
        let answer = self.stores().batches.close(id.clone(), false);
        let batch = self.batch;
        spawn_local(async move {
            let answer = answer.await.map(|_| ());
            let is_over = batch.try_update(|batch| batch.ended(&id, answer));
            if is_over == Some(true) {
                self.ask_sheets();
                tell_test(0, || "Terminou".to_owned());
            }
        });
    }

    /// Outra leva começou: o leitor volta a contar do 1.
    fn restart(self) {
        self.reader().close();
        self.zoom.set(None);
        self.torch.set(None);
        self.inner.update_value(|inner| {
            inner.ring = Ring::default();
            inner.gone = 0;
            inner.last = 0;
        });
        self.stopped.set(None);
        self.has_card.set(false);
        let open = move || self.check(|reader| reader.status());
        self.again.set(None);
        self.is_leaving.set(false);
        // Sem câmera não há "Iniciar".
        self.status.set(None);
        self.close_all(open);
    }

    /// A leva já tinha terminado: começa outra, com o que não se gravou já dito.
    fn reload(self) {
        self.batch.update(|batch| *batch = batch.following());
        tell_test(0, || "Terminou".to_owned());
    }

    /// A leva não segue: fecha a câmera e o que estiver por cima dela.
    fn halt(self, why: Stuck) {
        // A resposta do leitor que ainda vem não abre a câmera de novo.
        self.inner.update_value(|inner| inner.asked += 1);
        self.reader().close();
        self.stop(None);
        moved();
        // A tela troca inteira, e quem ouve precisa saber.
        self.said.set(stuck_title(why).to_owned());
        self.close_all(|| ());
    }

    fn start(self) {
        if untrack(|| self.batch.read().is_place_lost()) {
            self.open_terms();
            return;
        }
        // O leitor recebe os padrões ao começar: não pode ser com os que vão mudar.
        if !untrack(|| self.batch.read().can_start()) {
            return;
        }
        let defaults = self.batch.with_untracked(|batch| batch.defaults().clone());
        self.stopped.set(None);
        // Quem segue lendo já viu que ela não terminou.
        self.batch.update(Batch::forget_end_error);
        self.is_running.set(true);
        self.reader().start(Limits {
            mode: ScanMode::Printing,
            set: defaults.set,
            finish: defaults.finish,
            patience_ms: PATIENCE_MS,
        });
    }

    fn open_terms(self) {
        self.pause("Parei enquanto você via os padrões.");
        // Um local pode ter nascido desde a última vez.
        self.load_places();
        self.terms.enter();
    }

    /// Fecha as edições e a busca, a de cima primeiro, e segue.
    fn close_over(self, then: impl FnOnce() + 'static) {
        self.wide.set(None);
        self.hunting.set(None);
        close_each(&[self.wide_mode, self.hunt_mode], Box::new(then));
    }

    /// Fecha tudo o que está por cima da câmera, e segue.
    fn close_all(self, then: impl FnOnce() + 'static) {
        self.wide.set(None);
        self.hunting.set(None);
        self.asked.set(None);
        self.more.set(None);
        let over = [
            self.wide_mode,
            self.hunt_mode,
            self.sending.mode,
            self.terms,
            self.ask_mode,
            self.more_mode,
            self.check,
            self.list,
        ];
        close_each(&over, Box::new(then));
    }

    /// Para de ler enquanto se vê outra coisa. O que não se leu fica para conferir.
    fn look_away(self, why: &str) {
        self.pause(why);
        self.leave();
    }

    /// Muda a leva por um gesto da pessoa, que o "Desfazer" volta.
    fn gesture(self, change: impl FnOnce(&mut Batch)) {
        if untrack(|| self.batch.read().is_ending()) {
            return;
        }
        self.batch.update(|batch| batch.gesture(change));
        self.answered.set(None);
        self.save();
    }

    /// Volta o último gesto.
    fn undo_last(self) {
        if untrack(|| self.batch.read().is_ending()) {
            return;
        }
        tell_group(&untrack(|| self.batch.read().last_nos()));
        self.batch.update(|batch| {
            batch.undo_last();
        });
        self.again.set(None);
        self.answered.set(None);
        self.save();
    }

    /// Nada além de "Mais opções" está por cima da câmera?
    pub(super) fn is_over_camera(self) -> bool {
        !self.check.is_open() && !self.list.is_open()
    }

    /// A leitura desta não vale: ela sai da leva, e o leitor a lê outra vez.
    fn reread(self, no: u32) {
        let Some(reading) = self.batch.read_untracked().reading_of(no) else {
            return;
        };
        self.again.set(Some(Again {
            no,
            answer: None,
            copied: None,
            is_late: false,
        }));
        self.gesture(|batch| batch.refuse(no));
        let image = self.batch.try_update(|batch| batch.image_reread(no));
        if let Some(image) = image.flatten() {
            images::send(self, image, &self.stores());
        }
        let answer = self.reader().reread(reading);
        let access = self.access;
        spawn_local(async move {
            let answer = answer.await.map_err(|error| access.explain(&error));
            let is_waited = |again: &Option<Again>| {
                let again = again.as_ref();
                again.is_some_and(|again| again.no == no && again.answer.is_none())
            };
            if self.again.try_with_untracked(is_waited) != Some(true) {
                return;
            }
            self.again.update(|again| {
                if let Some(again) = again {
                    again.answer = Some(answer);
                    let is_running = self.is_running.get_untracked();
                    self.said.set(again.text(is_running));
                }
            });
        });
    }

    /// Copia o que o leitor contou da recusada, para a pessoa colar onde quiser.
    fn copy_report(self) {
        let report = self
            .again
            .with_untracked(|again| again.as_ref()?.report().map(str::to_owned));
        let Some(report) = report else {
            return;
        };
        spawn_local(async move {
            let is_done = copy(&report).await;
            self.again.try_update(|again| {
                if let Some(again) = again {
                    again.copied = Some(is_done);
                    self.said.set(again.text(true));
                }
            });
        });
    }

    /// A edição escolhida, ou o acabamento.
    fn pick(self, no: u32, act: Act) {
        let (entered, is_finish) = match act {
            Act::Pick(entered) => (entered, false),
            Act::PickFinish(entered) => (entered, true),
            _ => return,
        };
        self.close_over(|| ());
        self.gesture(|batch| batch.pick(no, *entered, is_finish));
    }

    fn act(self, no: u32, act: Act) {
        let change = |change: &dyn Fn(&mut Batch)| self.gesture(|batch| change(batch));
        match act {
            Act::Start => self.start(),
            Act::Pause => {
                self.reader().pause();
                self.stop(None);
            }
            Act::Load => self.load(),
            Act::Download { .. } => {
                if let Some(prints) = self.stores().prints {
                    prints.download();
                }
            }
            Act::Finish | Act::Close => self.finish(),
            Act::FinishAnyway => {
                self.is_leaving.set(true);
                let waiting = untrack(|| self.batch.read().waiting());
                let waiting: Vec<_> = waiting.into_iter().map(|(_, no)| no).collect();
                self.batch.update(Batch::leave_waiting);
                tell_group(&waiting);
                self.save();
            }
            Act::AddOne => change(&|batch| batch.add_one(no)),
            Act::RemoveOne => change(&|batch| batch.remove_one(no)),
            Act::Cancel => change(&|batch| batch.cancel(no)),
            Act::Reread => self.reread(no),
            Act::Copy => self.copy_report(),
            Act::Redo => change(&|batch| batch.redo(no)),
            Act::UndoLast => self.undo_last(),
            Act::Condition(condition) => change(&|batch| batch.set_condition(no, condition)),
            Act::Proxy(is_proxy) => change(&|batch| batch.set_proxy(no, is_proxy)),
            Act::IsProxy(is_proxy) => change(&|batch| {
                if batch.get(no).is_some_and(|entry| entry.entered().is_some()) {
                    batch.set_proxy(no, is_proxy);
                } else {
                    batch.answer_proxy(no, is_proxy);
                }
            }),
            Act::Lang(lang) => change(&|batch| batch.set_lang(no, &lang)),
            Act::IsLang(lang) => change(&|batch| batch.answer_lang(no, &lang)),
            Act::AnswerAll(nos, answer) => {
                if answer == Answer::Copies {
                    for no in &nos {
                        let seen = untrack(|| self.batch.read().seen(*no));
                        let count = u32::try_from(seen.len()).unwrap_or(u32::MAX);
                        tell_test(*no, || format!("{:?}", Act::Copies(seen, count)));
                    }
                }
                self.gesture(|batch| batch.answer_all(&nos, &answer));
                tell_group(&nos);
                let text = answered(nos.len());
                self.said.set(text.clone());
                self.answered.set(Some(text));
            }
            Act::Retry => change(&|batch| batch.retry(no)),
            Act::Pick(entered)
                if untrack(|| self.wide.read().is_some())
                    && untrack(|| self.batch.read().needs_finish(no, &entered)) =>
            {
                tell_test(no, || "Falta".to_owned());
                self.wide.update(|wide| {
                    if let Some(wide) = wide {
                        wide.picked = Some(entered);
                    }
                });
            }
            Act::Pick(_) | Act::PickFinish(_) => self.pick(no, act),
            Act::Copies(seen, copies) => {
                self.gesture(|batch| batch.count_copies(&seen, copies));
            }
            Act::Drop(why) => change(&|batch| batch.drop_card(no, why)),
            Act::TakeAnyway(seen) => change(&|batch| batch.unblock(no, Some(&seen))),
            Act::LeaveIt => change(&|batch| batch.unblock(no, None)),
            act => self.open(no, act),
        }
    }

    /// O que abre, troca ou fecha uma tela, sem mexer na leva.
    fn open(self, no: u32, act: Act) {
        match act {
            Act::OpenList => {
                self.look_away("Parei enquanto você via a leva.");
                self.batch.update(Batch::forget_end_error);
                self.list.enter();
            }
            Act::OpenCheck => {
                self.look_away("Parei enquanto você conferia.");
                self.answered.set(None);
                self.check.enter();
            }
            Act::More => {
                self.look_away("Parei enquanto você via a carta.");
                self.more.set(Some(no));
                self.more_mode.enter();
            }
            Act::Resume => self.close_all(move || self.start()),
            Act::Back => {
                let over = [
                    self.wide_mode,
                    self.hunt_mode,
                    self.ask_mode,
                    self.more_mode,
                ];
                if let Some(top) = over.into_iter().find(|mode| mode.is_top()) {
                    top.close();
                }
            }
            Act::OpenTerms => self.open_terms(),
            Act::Send(go) => send::act(self, go),
            Act::Named(name) => self.widen(no, name),
            Act::Widen => {
                // A que já está aberta tenta de novo com o mesmo nome.
                let name = self.wide.with_untracked(|wide| {
                    let wide = wide.as_ref().filter(|wide| wide.no == no);
                    wide.map(|wide| wide.name.clone())
                });
                let name = name.or_else(|| {
                    let batch = self.batch.read_untracked();
                    batch.get(no)?.name.clone()
                });
                if let Some(name) = name {
                    self.widen(no, name);
                }
            }
            Act::Hunt => {
                self.hunted.set(String::new());
                self.open_over(no);
                let open = move || {
                    self.hunting.set(Some(no));
                    self.hunt_mode.enter();
                };
                // Das edições, a busca toma o lugar delas.
                self.wide.set(None);
                close_each(&[self.wide_mode], Box::new(open));
            }
            Act::Answer => {
                self.asked.set(Some(no));
                self.ask_mode.enter();
            }
            _ => {}
        }
    }
}

/// Fecha destas as que estão abertas, a de cima primeiro, e depois roda `then`.
fn close_each(modals: &[Modal], then: Box<dyn FnOnce()>) {
    let Some(top) = modals.iter().find(|modal| modal.is_top()) else {
        then();
        return;
    };
    let rest: Vec<_> = modals
        .iter()
        .copied()
        .filter(|modal| modal != top)
        .collect();
    top.close_then(move || close_each(&rest, then));
}

/// Põe o texto na área de transferência. Diz se deu: a página pode não ter licença.
async fn copy(text: &str) -> bool {
    let get = |from: &JsValue, name: &str| Reflect::get(from, &name.into()).ok();
    let write = || {
        let navigator = get(&window(), "navigator")?;
        let clipboard = get(&navigator, "clipboard").filter(|one| !one.is_undefined())?;
        let write: Function = get(&clipboard, "writeText")?.dyn_into().ok()?;
        let promise = write.call1(&clipboard, &text.into()).ok()?;
        promise.dyn_into::<Promise>().ok()
    };
    match write() {
        Some(promise) => JsFuture::from(promise).await.is_ok(),
        None => false,
    }
}

/// Sair do aplicativo, ou apagar a tela, para a leitura. Ao voltar, ela espera o "Iniciar".
fn follow_page(desk: Desk) {
    let changed = window_event_listener(ev::visibilitychange, move |_| {
        if document().visibility_state() == web_sys::VisibilityState::Hidden {
            desk.pause("Parei porque você saiu desta tela.");
        } else if desk.status.get_untracked() != Some(ReaderStatus::Ready) {
            // A permissão pode ter mudado nas configurações.
            desk.check(|reader| reader.status());
        }
    });
    on_cleanup(move || changed.remove());
}

/// Traz a leva, e também a seguinte, quando esta termina. A câmera reabre com ela, mesmo que o fim
/// se tenha pedido noutra visita à tela.
fn follow_batch(desk: Desk, lacks_catalog: Memo<bool>) {
    let batch = desk.batch;
    // Sem a resposta dos padrões, só relendo a leva se sabe o que vale.
    let is_known =
        Memo::new(move |_| batch.read().is_loaded() && !batch.read().is_unsure_of_defaults());
    Effect::new(move |_| {
        if !lacks_catalog.get() && !is_known.get() {
            desk.load();
        }
    });
    let turn = Memo::new(move |_| batch.read().turn());
    Effect::new(move |seen: Option<u32>| {
        let now = turn.get();
        if seen.is_some_and(|seen| seen != now) {
            untrack(|| desk.restart());
        }
        now
    });
}

/// Por que não dá para ler, e o que fazer.
fn cannot(desk: Desk, status: ReaderStatus) -> AnyView {
    let (title, text) = match status {
        ReaderStatus::Ready => return ().into_any(),
        ReaderStatus::NeedsPermission | ReaderStatus::Denied => (
            "O Grimório precisa da câmera",
            "Ela serve para ler o nome e o número das cartas. A imagem não sai do aparelho e não fica guardada.",
        ),
        ReaderStatus::NoCamera => (
            "Este aparelho não tem câmera",
            "Você pode pôr as cartas pela tela da coleção.",
        ),
        ReaderStatus::Busy => (
            "Outro aplicativo está usando a câmera",
            "Feche o outro aplicativo e tente de novo.",
        ),
    };
    let label = match status {
        ReaderStatus::Ready | ReaderStatus::NoCamera => None,
        ReaderStatus::NeedsPermission => Some("Permitir a câmera"),
        ReaderStatus::Denied => Some("Abrir as configurações do Android"),
        ReaderStatus::Busy => Some("Tentar de novo"),
    };
    let on_click = move || match status {
        ReaderStatus::NeedsPermission => desk.check(|reader| reader.ask_permission()),
        ReaderStatus::Denied => desk.reader().open_settings(),
        _ => desk.check(|reader| reader.status()),
    };
    let button = label.map(|label| view! { <Button on_click>{label}</Button> });
    view! {
        <div class="scan-cannot">
            <h2>{title}</h2>
            <p>{text}</p>
            {button}
        </div>
    }
    .into_any()
}

fn stuck_title(why: Stuck) -> &'static str {
    match why {
        Stuck::Unsure => "Não sei se a leva terminou",
        Stuck::Over => "Esta leva já terminou",
        Stuck::Unreadable => "Não consigo ler esta leva",
    }
}

/// O que a leva que terminou noutra janela deixou por gravar. Passar de novo a carta que pode ter
/// entrado a poria duas vezes na coleção.
fn left_out(unsaved: &Unsaved) -> String {
    let Unsaved {
        out,
        unsure,
        unchanged,
    } = unsaved;
    let unsure_end = if unsure.len() == 1 {
        "ficou gravada"
    } else {
        "ficaram gravadas"
    };
    let parts = [
        (!out.is_empty()).then(|| format!("Não ficou gravado: {}.", out.join(", "))),
        (!unsure.is_empty()).then(|| {
            let names = unsure.join(", ");
            format!("Não sei se {names} {unsure_end}: confira na coleção antes de passar de novo.")
        }),
        (!unchanged.is_empty()).then(|| {
            let names = unchanged.join(", ");
            format!("Está na coleção sem a última mudança: {names}.")
        }),
    ];
    let parts: Vec<_> = parts.into_iter().flatten().collect();
    if parts.is_empty() {
        "Nada ficou por gravar.".to_owned()
    } else {
        parts.join(" ")
    }
}

/// A leva acabou, ou não se sabe: só dá para perguntar de novo.
fn stuck(desk: Desk, why: Stuck) -> AnyView {
    let batch = desk.batch;
    let is_over = match why {
        Stuck::Unsure => false,
        Stuck::Over => true,
        Stuck::Unreadable => return unreadable(desk),
    };
    let title = stuck_title(why);
    let label = if is_over {
        "Recarregar"
    } else {
        "Tentar de novo"
    };
    let text = move || {
        let batch = batch.read();
        if batch.is_asking_end() {
            return "Perguntando de novo…".to_owned();
        }
        if !is_over {
            return "O banco deste aparelho não respondeu. As cartas estão guardadas, e tentar de novo não termina duas vezes.".to_owned();
        }
        let left = left_out(&batch.unsaved());
        format!("Ela foi terminada em outra janela. {left}")
    };
    let is_busy = Signal::derive(move || {
        let batch = batch.read();
        batch.is_asking_end() || is_over && batch.is_writing()
    });
    let on_click = move || {
        if is_over {
            desk.reload();
        } else {
            desk.finish();
        }
    };
    view! {
        <div class="scan-cannot">
            <h2>{title}</h2>
            <p role="status">{text}</p>
            <Button disabled=is_busy on_click>
                {label}
            </Button>
        </div>
    }
    .into_any()
}

/// O banco não lê a leva. Só a pessoa a fecha, sabendo o que fica e o que se perde.
fn unreadable(desk: Desk) -> AnyView {
    let batch = desk.batch;
    let text = move || {
        let batch = batch.read();
        if batch.is_asking_end() {
            return "Fechando…".to_owned();
        }
        if let Some(error) = batch.end_error() {
            return format!("Não consegui fechar. {}", desk.access.explain(error));
        }
        let left = if batch.entries().is_empty() {
            "As que esperavam a sua resposta não entram.".to_owned()
        } else {
            left_out(&batch.unsaved())
        };
        format!(
            "O que este aparelho guardou dela está estragado. As cartas que já entraram continuam na coleção. {left} Para voltar a ler, feche esta leva, e outra começa vazia."
        )
    };
    let offer = Memo::new(move |_| {
        let batch = batch.read();
        let is_busy = batch.is_asking_end() || batch.is_writing();
        (!is_busy).then(|| aim(0, Act::Close))
    });
    view! {
        <div class="scan-cannot">
            <h2 class="scan-title" tabindex="-1">
                {stuck_title(Stuck::Unreadable)}
            </h2>
            <p role="status">{text}</p>
            {steady_button("button primary", offer, Signal::stored(None), desk.run())}
        </div>
    }
    .into_any()
}

/// De que carta se fala: a que está na câmera, a última que passou por ela ou uma de antes. `no` vazio
/// é a da câmera ou a última.
pub(super) fn whose(desk: Desk, no: Option<u32>) -> impl IntoView {
    let is_old = Memo::new(move |_| {
        let batch = desk.batch.read();
        no.is_some_and(|no| !batch.is_about_current(no))
    });
    let is_here = Memo::new(move |_| desk.has_card.get() && !is_old.get());
    let text = move || {
        if is_old.get() {
            "Carta anterior"
        } else if is_here.get() {
            "Esta carta"
        } else if desk.batch.read().current().is_some() {
            "Última carta"
        } else {
            ""
        }
    };
    view! {
        <div class="scan-whose" class:here=is_here id="scan-whose">
            {text}
        </div>
    }
}

/// O que se diz da carta de agora, ou da leva.
fn current_text(desk: Desk) -> String {
    if let Some(error) = desk.load_error.get() {
        return format!(
            "Não consegui ler a leva guardada. {}",
            desk.access.explain(&error)
        );
    }
    let batch = desk.batch.read();
    if batch.is_ending() {
        return "Terminando a leva…".to_owned();
    }
    if let Some(error) = batch.end_error() {
        return format!("A leva não terminou. {}", desk.access.explain(error));
    }
    let again = desk.again.read();
    match batch.current() {
        Some(entry) if entry.error.is_none() => match again.as_ref() {
            Some(again) if again.no == entry.no => again.text(desk.is_running.get()),
            _ => told(entry, desk.has_card.get(), desk.access),
        },
        Some(entry) => told(entry, desk.has_card.get(), desk.access),
        None if desk.is_running.get() => {
            "Não precisa encaixar na moldura: basta aparecer inteira e de perto.".to_owned()
        }
        None => "Confira para onde as cartas vão, logo abaixo.".to_owned(),
    }
}

/// A carta da câmera, com os botões dela.
fn current_card(desk: Desk) -> AnyView {
    let Desk {
        batch,
        has_card,
        is_running,
        ..
    } = desk;
    let title = move || match batch.read().current() {
        Some(entry) if entry.name.is_none() && entry.state.is_none() => "Vendo a carta".to_owned(),
        Some(entry) if entry.state == Some(CardState::Unread) => "Ainda não li o nome".to_owned(),
        Some(entry) => name_of(entry),
        None if is_running.get() => "Mostre uma carta".to_owned(),
        None => "Pronto para ler".to_owned(),
    };
    let text = move || current_text(desk);
    let has_entered = move || {
        let batch = batch.read();
        let is_open = !batch.is_ending() && batch.end_error().is_none();
        is_open
            && batch.current().is_some_and(|entry| {
                entry.entered().is_some() && entry.is_settled() && entry.copies > 0
            })
    };
    // O nome vem antes da resposta, e pode mudar. E o da que saiu não é o da carta na câmera.
    let is_faint = move || {
        let is_here = has_card.get();
        let batch = batch.read();
        let is_unsure = |entry: &Entry| entry.name.is_some() && entry.state.is_none();
        batch
            .current()
            .is_some_and(|entry| !is_here || is_unsure(entry))
    };
    let other_name = Memo::new(move |_| batch.read().current().and_then(alias));
    Effect::new(move |_| {
        // A linha dele empurra os botões.
        other_name.track();
        moved();
    });
    let offer = move |which: usize| {
        Memo::new(move |_| {
            let batch = batch.read();
            if batch.is_ending() {
                return None;
            }
            let entry = batch.current()?;
            let act = offers(desk, &batch, entry).into_iter().nth(which)??;
            Some(aim_at(entry, act))
        })
    };
    // Antes da primeira, o lugar dos botões é da faixa do que vale para a leva.
    let is_first = Memo::new(move |_| batch.read().current().is_none());
    Effect::new(move |_| {
        is_first.track();
        moved();
    });
    let image = Memo::new(move |_| {
        let batch = batch.read();
        picture_at(batch.current()?.only_print()?)
    });
    let owner = Signal::derive(move || batch.read().current().map(name_of));
    let button = |class, which| steady_button(class, offer(which), owner, desk.run());
    view! {
        <div class="scan-card">
            // O lugar existe sem a imagem: ela chega sem empurrar nada. Sem internet, fica vazio.
            <span class="scan-thumb" class:maybe=is_faint aria-hidden="true">
                {move || {
                    image.get().map(|src| view! { <img src=src alt="" width="146" height="204"/> })
                }}
            </span>
            <div>
            {whose(desk, None)}
            <h2
                class="scan-title"
                class:maybe=is_faint
                tabindex="-1"
                aria-describedby="scan-whose"
            >
                {title}
            </h2>
            {move || other_name.get().map(|name| view! { <p class="scan-alias">{name}</p> })}
            <p class="scan-told" class:entered=has_entered>
                {text}
            </p>
            </div>
        </div>
        <div class="scan-acts" class:first=is_first>
            {button("button outline scan-main", 0)} {button("button outline scan-main", 1)}
            {undo_button(desk)} {button("button outline", 2)}
        </div>
        <p class="scan-why">
            {move || batch.read().current().filter(|entry| entry.entered().is_some())?.proxy_note()}
        </p>
    }
    .into_any()
}

/// O "Desfazer" do último gesto. Sem gesto, ele fica apagado, no lugar dele.
pub(super) fn undo_button(desk: Desk) -> AnyView {
    let offer = Memo::new(move |_| {
        let batch = desk.batch.read();
        let can = batch.can_undo() && !batch.is_ending();
        can.then(|| aim_undo(batch.gestures()))
    });
    let label = Act::UndoLast.label();
    let spoken = Signal::stored(Some("Desfazer o último toque".to_owned()));
    steady(
        "button outline scan-undo",
        offer,
        spoken,
        desk.run(),
        label.into_any(),
    )
}

/// As outras cartas: as que falharam e as últimas que passaram.
fn other_cards(desk: Desk, shown: Signal<Option<u32>>) -> impl IntoView {
    let Desk { access, batch, .. } = desk;
    let others = Memo::new(move |_| batch.read().others(shown.get()));
    let line = move |at: usize| {
        // A linha é do lugar, e não da carta: assim o botão não anda com o dedo em cima.
        let entry = Memo::new(move |_| {
            let no = *others.read().get(at)?;
            batch.read().get(no).cloned()
        });
        let offer = Memo::new(move |_| -> Offer {
            if batch.read().is_ending() {
                return None;
            }
            let entry = entry.read();
            let entry = entry.as_ref()?;
            line_offer(entry).map(|act| aim_at(entry, act))
        });
        let name = Signal::derive(move || entry.read().as_ref().map(name_of));
        let text = move || {
            let entry = entry.read();
            entry.as_ref().map(|entry| told(entry, false, access))
        };
        view! {
            <li class="scan-line">
                <div>
                    <h3>{name}</h3>
                    {move || entry.read().as_ref().and_then(alias).map(|alias| view! { <p>{alias}</p> })}
                    <p>{text}</p>
                </div>
                {steady_button("button outline", offer, name, desk.run())}
            </li>
        }
    };
    view! {
        <ul class="scan-lines">
            <For each=move || 0..others.read().len() key=|at| *at children=line/>
        </ul>
    }
}

/// O pé: a lista da leva e o "Iniciar".
fn foot(desk: Desk) -> impl IntoView {
    let Desk {
        batch,
        status,
        is_running,
        load_error,
        ..
    } = desk;
    let main = Memo::new(move |_| {
        if load_error.read().is_some() {
            return Some(aim(0, Act::Load));
        }
        let is_open = batch.read().is_loaded() && !batch.read().is_ending();
        let is_ready = status.get() == Some(ReaderStatus::Ready) && is_open;
        let act = if is_running.get() {
            Act::Pause
        } else {
            Act::Start
        };
        let can = act == Act::Pause || batch.read().can_start();
        (is_ready && can).then(|| aim(0, act))
    });
    let open = |act: Act| Memo::new(move |_| batch.read().is_loaded().then(|| aim(0, act.clone())));
    let waiting = Memo::new(move |_| batch.read().waiting().len());
    let to_check = view! {
        <span>"Para conferir"</span>
        <span class="scan-open">{waiting}</span>
    };
    let check_spoken = Signal::derive(move || Some(format!("Para conferir: {}", waiting.get())));
    let copies = move || batch.read().count();
    let failed = move || {
        let count = u64::try_from(batch.read().problem_count()).unwrap_or_default();
        (count > 0).then(|| counted(count, "pendente", "pendentes"))
    };
    let spoken = Signal::derive(move || {
        let copies = counted(copies().into(), "cópia", "cópias");
        let failed = failed().map(|failed| format!(", {failed}"));
        Some(format!(
            "Ver a leva: {copies}{}",
            failed.unwrap_or_default()
        ))
    });
    let inside = view! {
        <span>{move || format!("Leva · {}", copies())}</span>
        <span class="scan-open">{failed}</span>
    };
    let class = "button outline scan-count";
    view! {
        <div class="scan-foot scan-three" class:running=is_running>
            {steady(
                "button outline scan-tocheck",
                open(Act::OpenCheck),
                check_spoken,
                desk.run(),
                to_check.into_any(),
            )} {steady(class, open(Act::OpenList), spoken, desk.run(), inside.into_any())}
            {steady_button("button primary", main, Signal::stored(None), desk.run())}
        </div>
    }
}

/// A faixa que resume os padrões da leva, e os abre.
fn strip(desk: Desk) -> impl IntoView {
    let offer = Memo::new(move |_| {
        let batch = desk.batch.read();
        let is_open = batch.is_loaded() && !batch.is_ending();
        is_open.then(|| aim(0, Act::OpenTerms))
    });
    let spoken = Signal::derive(move || Some(format!("Mudar esta leva: {}", summary(desk))));
    let inside = view! { <span>{move || summary(desk)}</span> };
    steady("scan-strip", offer, spoken, desk.run(), inside.into_any())
}

/// A câmera, as cartas e o "Iniciar".
fn reading(desk: Desk) -> AnyView {
    let Desk {
        batch,
        is_running,
        has_card,
        stopped,
        ..
    } = desk;
    let hint = move || {
        if is_running.get() {
            return String::new();
        }
        if batch.read().is_saving_defaults() {
            return "Gravando o que vale para esta leva…".to_owned();
        }
        if batch.read().is_unsure_of_defaults() {
            return "Não sei se gravei o que vale para esta leva. Relendo…".to_owned();
        }
        let paused = "Pausada. Nada é lido até você tocar em Iniciar.";
        let text = stopped.get();
        text.unwrap_or_else(|| clock_note(desk).unwrap_or(paused).to_owned())
    };
    let below = Signal::derive(move || batch.read().current().map(|entry| entry.no));
    // Parada, oferece-se o que espera a pessoa. Lendo, só o número do pé muda.
    let check = Memo::new(move |_| {
        let is_open = !is_running.get() && !batch.read().waiting().is_empty();
        is_open.then(|| aim(0, Act::OpenCheck))
    });
    let label = move || {
        let count = u64::try_from(batch.read().waiting().len()).unwrap_or_default();
        format!("Conferir {}", counted(count, "carta", "cartas"))
    };
    // Lendo, a faixa e as que passaram dão o lugar à carta.
    let has_card_now = Memo::new(move |_| is_running.get() && batch.read().current().is_some());
    Effect::new(move |_| {
        has_card_now.track();
        check.track();
        moved();
    });
    show_camera(desk);
    // O que a câmera pede vem antes do que um botão fez.
    let advice = move || desk.hint.get().map(advice).or_else(|| desk.note.get());
    let none = Signal::stored(None);
    view! {
        <div class="scan">
            <div
                class="scan-camera"
                class:paused=move || !is_running.get()
                class:offering=move || check.read().is_some()
            >
                <div class="scan-sight">
                    {sight(desk, has_card.into())}
                </div>
                <p class="scan-hint">{hint}</p>
                <Show when=move || check.read().is_some()>
                        {steady(
                            "button primary scan-offer",
                            check,
                            none,
                            desk.run(),
                            label.into_any(),
                        )}
                    </Show>
                // Quem ouve já o recebe por `said`.
                <p class="scan-advice" class:note=move || desk.hint.read().is_none() aria-hidden="true">
                    {advice}
                </p>
            </div>
            <section class="scan-panel" aria-label="Cartas lidas">
                <div class="scan-body">
                    {current_card(desk)}
                    <Show when=move || !has_card_now.get()>
                        {strip(desk)} {other_cards(desk, below)}
                    </Show>
                </div>
                {foot(desk)}
            </section>
        </div>
    }
    .into_any()
}

/// A pergunta que a pessoa abriu, na tela toda.
fn asked(desk: Desk, shown: Memo<Option<Shown>>) -> AnyView {
    let body = NodeRef::<html::Div>::new();
    Effect::new(move |_| {
        shown.track();
        moved();
        // A pergunta se lê do começo.
        if let Some(body) = body.get_untracked() {
            body.set_scroll_top(0);
        }
        // A que se respondeu some com o botão que tinha o foco.
        request_animation_frame(keep_focus);
    });
    view! {
        {header("Conferir a carta")}
        <div class="scan-list" node_ref=body>
            {move || shown.get().map(|shown| question(desk, shown))}
        </div>
    }
    .into_any()
}

/// O que a tela mostra. Cada uma fica por cima das seguintes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Screen {
    Stuck(Stuck),
    Terms,
    Asked,
    More,
    Check,
    List,
    Catalog,
    Camera,
}

fn screen(desk: Desk, shown: Memo<Option<Shown>>, lacks_catalog: Memo<bool>) -> Memo<Screen> {
    Memo::new(move |_| {
        if let Some(why) = desk.batch.read().stuck() {
            Screen::Stuck(why)
        } else if desk.terms.is_open() {
            Screen::Terms
        } else if shown.read().is_some() {
            Screen::Asked
        } else if desk.more_mode.is_open() {
            Screen::More
        } else if desk.check.is_open() {
            Screen::Check
        } else if desk.list.is_open() {
            Screen::List
        } else if lacks_catalog.get() {
            Screen::Catalog
        } else {
            Screen::Camera
        }
    })
}

/// Fecha a pergunta que se respondeu, e termina a leva que só esperava o banco.
fn follow_answers(desk: Desk) {
    let batch = desk.batch;
    Effect::new(move |_| {
        // Uma por vez: as edições e a busca fecham antes.
        let is_under = desk.wide_mode.is_open() || desk.hunt_mode.is_open();
        let no = desk.asked.get();
        let is_done = no.is_some_and(|no| !batch.read().get(no).is_some_and(Entry::asks));
        if is_done && !is_under && desk.ask_mode.is_open() {
            desk.ask_mode.close();
        }
    });
    Effect::new(move |_| {
        if !desk.is_leaving.get() {
            return;
        }
        let (can, has_failed) = {
            let batch = batch.read();
            (batch.can_finish(), batch.problem_count() > 0)
        };
        if can {
            desk.finish();
        }
        if can || has_failed {
            desk.is_leaving.set(false);
        }
    });
}

/// Pede a carta, se a leitura nova demora. Pausar, ler outra ou fechar a tela desfaz o relógio, e
/// "Iniciar" o começa de novo.
fn follow_reread(desk: Desk) {
    let waited = Memo::new(move |_| {
        let again = desk.again.read();
        again
            .as_ref()?
            .waited(&desk.batch.read(), desk.is_running.get())
    });
    Effect::new(move |_| {
        if waited.get().is_none() {
            return;
        }
        let ask = move || {
            desk.again.update(|again| {
                if let Some(again) = again {
                    again.is_late = true;
                    if again.copied.is_none() {
                        desk.said.set(again.text(true));
                    }
                }
            });
        };
        let clock = set_timeout_with_handle(ask, REREAD_WAIT).ok();
        on_cleanup(move || {
            if let Some(clock) = clock {
                clock.clear();
            }
        });
    });
}

/// O aviso de que a leva é só um ensaio, por cima de tudo o que a tela mostrar.
fn rehearsal(desk: Desk) -> impl IntoView {
    let text = "Ensaio: nada vai à coleção.";
    let is_on = desk.is_rehearsal();
    is_on.then(|| view! { <p class="scan-rehearsal">{text}</p> })
}

/// A tela de `/camera`.
fn new_desk(stores: ScanStores, batch: SharedBatch) -> Desk {
    Desk {
        inner: StoredValue::new_local(Inner {
            stores,
            asked: 0,
            gone: 0,
            last: 0,
            ring: Ring::default(),
            hinted: Vec::new(),
            area: Area::default(),
            camera: NodeRef::new(),
        }),
        access: expect_context::<Notices>().access,
        batch,
        status: RwSignal::new(None),
        index: RwSignal::new(None),
        is_running: RwSignal::new(false),
        has_card: RwSignal::new(false),
        hint: RwSignal::new(None),
        zoom: RwSignal::new(None),
        torch: RwSignal::new(None),
        alerts: RwSignal::new(Alerts::load()),
        note: RwSignal::new(None),
        noted: StoredValue::new(0),
        told_images: StoredValue::new(None),
        tapped: RwSignal::new(None),
        stopped: RwSignal::new(None),
        said: RwSignal::new(String::new()),
        load_error: RwSignal::new(None),
        list: Modal::new(),
        wide: RwSignal::new(None),
        terms: Modal::new(),
        sending: Sending::new(),
        check: Modal::new(),
        answered: RwSignal::new(None),
        asked: RwSignal::new(None),
        ask_mode: Modal::new(),
        more: RwSignal::new(None),
        more_mode: Modal::new(),
        again: RwSignal::new(None),
        is_leaving: RwSignal::new(false),
        places: RwSignal::new(None),
        hunting: RwSignal::new(None),
        hunted: RwSignal::new(String::new()),
        wide_mode: Modal::new(),
        hunt_mode: Modal::new(),
        opened: RwSignal::new(None),
        collection: use_context::<CollectionCode>(),
        data: use_context::<CardData>(),
    }
}

/// O cabeçalho das telas daqui, de um tipo só: em cada uma, ele se repetiria inteiro no pedaço.
pub(super) fn header(title: impl Into<Signal<String>>) -> AnyView {
    let title = title.into();
    view! { <ScreenHeader title parent="/menus"/> }.into_any()
}

pub(crate) fn scan_view(stores: ScanStores, batch: SharedBatch) -> AnyView {
    let desk = new_desk(stores, batch);
    // O voltar do aparelho fecha uma por vez.
    desk.wide_mode.on_closed(move || desk.wide.set(None));
    desk.hunt_mode.on_closed(move || desk.hunting.set(None));
    desk.ask_mode.on_closed(move || desk.asked.set(None));
    desk.more_mode.on_closed(move || desk.more.set(None));
    follow_answers(desk);
    follow_reread(desk);
    follow_sending(desk);
    batch.update(Batch::start_count);
    let reader = desk.reader();
    reader.listen(Box::new(move |event| desk.hear(event)));
    follow_catalog(desk);
    let lacks_catalog = Memo::new(move |_| desk.lacks_catalog());
    follow_batch(desk, lacks_catalog);
    desk.load_places();
    // Depois de a câmera ter lugar na tela.
    Effect::new(move |_| {
        if !lacks_catalog.get() {
            desk.check(|reader| reader.status());
        }
    });
    follow_area(desk);
    follow_page(desk);
    let reader = StoredValue::new_local(reader);
    on_cleanup(move || {
        reader.with_value(|reader| {
            reader.listen(Box::new(|_| ()));
            reader.close();
        });
        desk.leave();
        desk.ask_sheets();
    });
    let stuck_why = Memo::new(move |_| batch.read().stuck());
    Effect::new(move |_| {
        if let Some(why) = stuck_why.get() {
            desk.halt(why);
        }
    });
    let is_out = Memo::new(move |_| {
        let status = desk.status.get();
        status.filter(|status| *status != ReaderStatus::Ready)
    });
    let shown = shown(desk);
    let screen = screen(desk, shown, lacks_catalog);
    Effect::new(move |_| {
        // Por baixo de uma tela que fecha, o dedo que sobra não acerta nada.
        screen.track();
        moved();
    });
    let header = || header("Ler cartas");
    let camera = move || {
        let inside = move || match is_out.get() {
            Some(status) => cannot(desk, status),
            None => reading(desk),
        };
        view! {
            {header()}
            {inside}
            <Show when=move || desk.status.read().is_none()>
                <div class="scan-wait">
                    <Loading/>
                </div>
            </Show>
        }
    };
    view! {
        <div class="scan-page">
            {rehearsal(desk)}
            {move || match screen.get() {
                Screen::Stuck(why) => view! { {header()} {stuck(desk, why)} }.into_any(),
                Screen::Terms => terms(desk),
                Screen::Asked => asked(desk, shown),
                Screen::More => more(desk).into_any(),
                Screen::Check => check(desk).into_any(),
                Screen::List => list(desk).into_any(),
                Screen::Catalog => view! { {header()} {catalog(desk)} }.into_any(),
                Screen::Camera => camera().into_any(),
            }} <p class="unseen" role="status">
                {desk.said}
            </p>
        </div>
    }
    .into_any()
}

/// A leva que o banco entregou.
enum Opened {
    /// Com `true`, falta dizer para onde ela vai.
    First(Box<KeptBatch>, bool),
    /// A que a tela já tinha, relida. `None` se nenhuma está aberta.
    Again(Option<BankBatch>),
}

/// A leva aberta ou, se o banco diz que não há nenhuma, uma nova. Um erro nunca começa outra.
async fn open_or_start(stores: &ScanStores, defaults: Defaults) -> Result<Opened, StoreError> {
    let mut is_place_lost = false;
    let read = if let Some(read) = stores.batches.open().await? {
        read
    } else {
        let start = |defaults| stores.batches.start(BatchId(new_batch()), defaults);
        let started = match start(defaults.clone()).await {
            // O local da leva de antes foi excluído. Começa sem ele, e espera a pessoa dizer outro.
            Err(StoreError::NotFound) if defaults.location.is_some() => {
                is_place_lost = true;
                let defaults = Defaults {
                    location: None,
                    ..defaults
                };
                start(defaults).await?
            }
            started => started?,
        };
        started.read
    };
    let prints = prints(stores, &read.cards).await?;
    let kept = bank::batch(read, &prints);
    Ok(Opened::First(Box::new(kept), is_place_lost))
}

/// As impressões que estas cartas citam, relidas do índice. As que ele já não tem ficam de fora.
async fn prints(stores: &ScanStores, cards: &[BatchCard]) -> Result<Vec<Print>, StoreError> {
    let pairs = bank::pairs(cards);
    if pairs.is_empty() {
        return Ok(Vec::new());
    }
    let prints = stores.reader.prints(pairs).await?;
    Ok(prints.into_iter().flatten().collect())
}

fn new_batch() -> String {
    let crypto = window().crypto();
    crypto.map_or_else(|_| "leva".to_owned(), |crypto| crypto.random_uuid())
}

#[cfg(test)]
mod tests {
    use super::{Again, Batch, Reread};

    fn again(answer: Option<Result<Reread, String>>) -> Again {
        Again {
            no: 1,
            answer,
            copied: None,
            is_late: false,
        }
    }

    fn here(is_here: bool) -> Reread {
        let report = String::new();
        Reread { is_here, report }
    }

    /// Uma leva com as leituras dadas, a última na câmera.
    fn batch(readings: &[u32]) -> Batch {
        let mut batch = Batch::default();
        for reading in readings {
            batch.named(*reading, "Coruja do Lago".to_owned(), None);
        }
        batch
    }

    #[test]
    fn the_clock_waits_only_for_the_card_that_should_come() {
        let one = batch(&[1]);
        for answer in [None, Some(Ok(here(true)))] {
            assert_eq!(again(answer.clone()).waited(&one, true), Some(1));
            // Parada, o tempo não corre.
            assert_eq!(again(answer.clone()).waited(&one, false), None);
            // Outra leitura já abriu.
            assert_eq!(again(answer).waited(&batch(&[1, 2]), true), None);
        }
        // Já se pediu a carta, ou já se sabe que falhou.
        for answer in [Some(Ok(here(false))), Some(Err("Erro.".to_owned()))] {
            assert_eq!(again(answer).waited(&one, true), None);
        }
        let mut late = again(Some(Ok(here(true))));
        late.is_late = true;
        assert_eq!(late.waited(&one, true), None);
    }

    #[test]
    fn what_is_late_asks_for_the_card() {
        for answer in [None, Some(Ok(here(true))), Some(Ok(here(false)))] {
            let mut again = again(answer.clone());
            let is_here = answer != Some(Ok(here(false)));
            assert_eq!(again.text(true) == "Lendo de novo…", is_here);
            again.is_late = true;
            assert_eq!(again.text(true), "Mostre a carta de novo.");
            assert_eq!(
                again.text(false),
                "Toque em Iniciar e mostre a carta de novo."
            );
        }
        // O erro que chega depois do tempo diz mais.
        let mut failed = again(Some(Err("Erro.".to_owned())));
        failed.is_late = true;
        assert_eq!(failed.text(true), "Não consegui ler de novo. Erro.");
    }
}
