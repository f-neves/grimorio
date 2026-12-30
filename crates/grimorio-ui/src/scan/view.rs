//! A tela da câmera: a carta em cima, e embaixo a pergunta que espera a pessoa ou, sem nenhuma, a
//! carta que está sendo lida, com as que passaram.

use std::rc::Rc;

use grimorio_core::{
    batch::{Batch as BankBatch, BatchCard, BatchId, Kept},
    collection::LocationId,
    csv::{CardCondition, CardFinish},
    print_index::PrintIndexState,
    scan::{Limits, PATIENCE_MS, Print, ScanMode},
    storage::StoreError,
};
use leptos::{ev, html, prelude::*, task::spawn_local, web_sys};

use super::{
    Area, CardReader, CardState, Defaults, Entered, KeptBatch, Out, Question, ReaderEvent,
    ReaderHint, ReaderStatus, ScanStores, StatusReply, Zoom,
    batch::{Batch, Entry, Mark, Stuck, Unsaved, bank, other_lang},
    catalog::{catalog, clock_note, follow_catalog, missing},
    list::list,
    question::{Wide, question, shown},
    screen::SharedBatch,
    sight::{Tap, advice, follow_area, show_camera, sight},
    steady::{Act, Offer, Run, aim, aim_at, keep_focus, moved, steady, steady_button},
    terms::{summary, terms},
};
use crate::{
    Notices,
    access::Access,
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

pub(super) const LANGS: [(&str, &str); 12] = [
    ("en", "inglês"),
    ("pt", "português"),
    ("es", "espanhol"),
    ("fr", "francês"),
    ("de", "alemão"),
    ("it", "italiano"),
    ("ru", "russo"),
    ("ja", "japonês"),
    ("ko", "coreano"),
    ("zhs", "chinês simplificado"),
    ("zht", "chinês tradicional"),
    ("ph", "phyrexiano"),
];

pub(super) fn lang_name(lang: &str) -> &str {
    let known = LANGS.iter().find(|(code, _)| *code == lang);
    known.map_or(lang, |(_, name)| name)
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

/// Marcar como proxy a que tem cópia na coleção, ou desmarcar.
pub(super) fn proxy(entry: &Entry) -> Option<Act> {
    entry.has_copy().then(|| Act::Proxy(!entry.is_proxy()))
}

/// Trocar o idioma da que tem cópia na coleção, se a edição existe no outro.
pub(super) fn switch_lang(entry: &Entry) -> Option<Act> {
    let entered = entry.entered().filter(|_| entry.has_copy())?;
    other_lang(entered).ok().map(Act::Lang)
}

/// Os botões da carta da câmera, em duas linhas de três. O que não serve deixa o lugar vazio.
fn offers(entry: &Entry) -> [Option<Act>; 6] {
    let is_failed = entry.error.is_some();
    match entry.state {
        // O de pôr de volta não fica onde estava o de desfazer.
        Some(CardState::In(_)) if entry.copies == 0 && !is_failed => {
            [Some(Act::Redo), None, None, None, None, None]
        }
        Some(CardState::In(_)) => {
            let first = if is_failed { Act::Retry } else { Act::AddOne };
            let undo = (entry.copies > 0).then_some(Act::Undo);
            let [fix, proxy, lang] = if is_failed {
                [None, None, None]
            } else {
                [Some(Act::Fix), proxy(entry), switch_lang(entry)]
            };
            [Some(first), undo, fix, None, proxy, lang]
        }
        Some(_) if is_failed => [Some(Act::Retry), None, None, None, None, None],
        Some(CardState::Unread) => [
            Some(Act::Hunt),
            Some(Act::Drop(Out::Dropped)),
            None,
            None,
            None,
            None,
        ],
        _ => [None, None, None, None, None, None],
    }
}

/// O botão de uma carta que já passou.
fn line_offer(entry: &Entry) -> Option<Act> {
    match entry.state {
        _ if entry.error.is_some() => Some(Act::Retry),
        Some(CardState::In(_)) if entry.copies > 0 => Some(Act::Undo),
        Some(CardState::In(_)) => Some(Act::Redo),
        Some(CardState::Unread) => Some(Act::Drop(Out::Dropped)),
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
        _ if entry.block.is_some() => "Espera a sua resposta.".to_owned(),
        CardState::Ask(_) | CardState::Twin(_) => "Espera a sua resposta.".to_owned(),
        CardState::In(_) if entry.asks() => "Entrou, e espera a sua resposta.".to_owned(),
        CardState::In(_) if entry.has_no_line() => "Não está mais na coleção.".to_owned(),
        CardState::Unread if is_here => {
            "Continuo tentando. Incline um pouco a carta ou aproxime.".to_owned()
        }
        CardState::Unread => "Não entrou.".to_owned(),
        CardState::Same(_) => "Era a mesma carta. Não somei.".to_owned(),
        CardState::Out(Out::Token) => "É uma ficha. Não entra na coleção.".to_owned(),
        CardState::Out(Out::Dropped) => "Ficou de fora.".to_owned(),
        CardState::In(_) if !entry.is_settled() && entry.copies == 0 => "Desfazendo…".to_owned(),
        CardState::In(_) if !entry.is_settled() => "Gravando…".to_owned(),
        CardState::In(entered) => match entry.copies {
            // É assim que ela volta.
            0 => format!("Desfeita. {}", detail(entered)),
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
    hint: RwSignal<Option<ReaderHint>>,
    /// O zoom que vale, e os que se oferecem. `None` com a câmera desligada.
    pub(super) zoom: RwSignal<Option<Zoom>>,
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
    /// Os locais da coleção, para os padrões. `None` enquanto não chegam.
    pub(super) places: RwSignal<Option<Places>>,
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
        missing(self.index.read().as_ref()).is_some()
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
                self.batch.update(|batch| batch.decide(reading, *decision));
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
            ReaderEvent::Zoom(_) => {}
        }
        self.save();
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
            self.send_one(no, stores.clone());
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
                if has_written
                    && !stores.is_rehearsal
                    && let Some(collection) = self.collection
                {
                    collection.reread_data();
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
        });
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
                tell_test(0, || "Terminou".to_owned());
            }
        });
    }

    /// Outra leva começou: o leitor volta a contar do 1.
    fn restart(self) {
        self.reader().close();
        self.zoom.set(None);
        self.inner.update_value(|inner| {
            inner.gone = 0;
            inner.last = 0;
        });
        self.stopped.set(None);
        self.has_card.set(false);
        let open = move || self.check(|reader| reader.status());
        if untrack(|| self.list.is_open()) {
            self.list.close_then(open);
        } else {
            // Sem câmera não há "Iniciar".
            self.status.set(None);
            open();
        }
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
        self.close_over(move || {
            for open in [self.list, self.terms] {
                if untrack(|| open.is_open()) {
                    open.close();
                }
            }
        });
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
            no_promos: defaults.no_promos,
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
        let close_hunt = move || {
            if untrack(|| self.hunt_mode.is_open()) {
                self.hunt_mode.close_then(then);
            } else {
                then();
            }
        };
        if untrack(|| self.wide_mode.is_open()) {
            self.wide_mode.close_then(close_hunt);
        } else {
            close_hunt();
        }
    }

    /// Roda depois de a lista fechar, se ela está aberta.
    fn after_list(self, action: impl FnOnce() + 'static) {
        if untrack(|| self.list.is_open()) {
            self.list.close_then(move || {
                action();
                request_animation_frame(keep_focus);
            });
        } else {
            action();
        }
    }

    /// A edição escolhida, ou o acabamento.
    fn pick(self, no: u32, act: Act) {
        let (entered, is_finish) = match act {
            Act::Pick(entered) => (entered, false),
            Act::PickFinish(entered) => (entered, true),
            _ => return,
        };
        self.close_over(|| ());
        if untrack(|| self.batch.read().is_ending()) {
            return;
        }
        self.batch
            .update(|batch| batch.pick(no, *entered, is_finish));
        self.save();
    }

    fn act(self, no: u32, act: Act) {
        let change = |change: &dyn Fn(&mut Batch)| {
            if untrack(|| self.batch.read().is_ending()) {
                return;
            }
            self.batch.update(|batch| change(batch));
            self.save();
        };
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
            Act::OpenList => {
                self.pause("Parei enquanto você via a leva.");
                self.leave();
                self.batch.update(Batch::forget_end_error);
                // O que se corrigia fica para trás: a leva pode terminar ali.
                self.close_over(move || self.list.enter());
            }
            Act::Finish | Act::Close => self.finish(),
            Act::AddOne => change(&|batch| batch.add_one(no)),
            Act::Undo => change(&|batch| batch.undo(no)),
            Act::Redo => change(&|batch| batch.redo(no)),
            Act::Proxy(is_proxy) => change(&|batch| batch.set_proxy(no, is_proxy)),
            Act::IsProxy(is_proxy) => change(&|batch| batch.answer_proxy(no, is_proxy)),
            Act::Lang(lang) => change(&|batch| batch.set_lang(no, lang)),
            Act::IsLang(lang) => change(&|batch| batch.answer_lang(no, &lang)),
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
            Act::Copies(seen, copies) => change(&|batch| batch.count_copies(&seen, copies)),
            Act::Drop(why) => change(&|batch| batch.drop_card(no, why)),
            Act::TakeAnyway(seen) => change(&|batch| batch.unblock(no, Some(&seen))),
            Act::LeaveIt => change(&|batch| batch.unblock(no, None)),
            Act::Later => self.batch.update(|batch| batch.put_off(no)),
            Act::Back if untrack(|| self.wide_mode.is_open()) => self.wide_mode.close(),
            Act::Back => self.hunt_mode.close(),
            Act::OpenTerms => self.open_terms(),
            Act::Named(name) => self.widen(no, name),
            Act::Widen | Act::Fix => {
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
                    self.after_list(move || self.widen(no, name));
                }
            }
            Act::Hunt => {
                self.hunted.set(String::new());
                self.open_over(no);
                let open = move || {
                    self.hunting.set(Some(no));
                    self.hunt_mode.enter();
                };
                if untrack(|| self.wide_mode.is_open()) {
                    // Das edições, a busca toma o lugar delas.
                    self.wide.set(None);
                    self.wide_mode.close_then(open);
                } else {
                    self.after_list(open);
                }
            }
            Act::Answer => {
                self.batch.update(|batch| batch.bring(no));
                self.after_list(|| ());
            }
        }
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

/// A carta da câmera, com os botões dela.
fn current_card(desk: Desk) -> AnyView {
    let Desk {
        access,
        batch,
        has_card,
        is_running,
        ..
    } = desk;
    let title = move || match batch.read().current() {
        Some(entry) if entry.name.is_none() && entry.state.is_none() => "Vendo a carta".to_owned(),
        Some(entry) if entry.state == Some(CardState::Unread) => "Ainda não li o nome".to_owned(),
        Some(entry) => name_of(entry),
        None if is_running.get() => "Ponha a carta na moldura".to_owned(),
        None => "Pronto para ler".to_owned(),
    };
    let text = move || {
        if let Some(error) = desk.load_error.get() {
            return format!(
                "Não consegui ler a leva guardada. {}",
                access.explain(&error)
            );
        }
        let batch = batch.read();
        if batch.is_ending() {
            return "Terminando a leva…".to_owned();
        }
        if let Some(error) = batch.end_error() {
            return format!("A leva não terminou. {}", access.explain(error));
        }
        match batch.current() {
            Some(entry) => told(entry, has_card.get(), access),
            None => "Confira para onde as cartas vão, logo abaixo.".to_owned(),
        }
    };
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
            let act = offers(entry).into_iter().nth(which)??;
            Some(aim_at(entry, act))
        })
    };
    // Antes da primeira, a segunda linha dá lugar à faixa dos padrões.
    let has_none = Memo::new(move |_| batch.read().current().is_none());
    Effect::new(move |_| {
        has_none.track();
        moved();
    });
    let owner = Signal::derive(move || batch.read().current().map(name_of));
    let button = |which| steady_button("button outline", offer(which), owner, desk.run());
    view! {
        <div class="scan-card">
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
        <div class="scan-acts" class:first=has_none>
            {(0..6).map(button).collect_view()}
        </div>
        <p class="scan-why">
            {move || batch.read().current().filter(|entry| entry.entered().is_some())?.proxy_note()}
        </p>
    }
    .into_any()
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

/// O que falta a pessoa resolver: "2 perguntas · 1 pendente".
fn left(batch: &Batch) -> Option<String> {
    let count = |count: usize, one, many| {
        let count = u64::try_from(count).unwrap_or_default();
        (count > 0).then(|| counted(count, one, many))
    };
    let questions = count(batch.question_count(), "pergunta", "perguntas");
    let problems = count(batch.problem_count(), "pendente", "pendentes");
    let left: Vec<_> = questions.into_iter().chain(problems).collect();
    (!left.is_empty()).then(|| left.join(" · "))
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
    let open = Memo::new(move |_| batch.read().is_loaded().then(|| aim(0, Act::OpenList)));
    let left = move || left(&batch.read());
    let count = move || format!("Leva · {}", batch.read().count());
    let spoken = Signal::derive(move || {
        let copies = counted(batch.read().count().into(), "cópia", "cópias");
        let left = left().map(|left| format!(", {left}"));
        Some(format!("Ver a leva: {copies}{}", left.unwrap_or_default()))
    });
    let inside = view! {
        <span>{count}</span>
        <span class="scan-open">{left}</span>
    };
    view! {
        <div class="scan-foot" class:running=is_running>
            {steady("button outline scan-count", open, spoken, desk.run(), inside.into_any())}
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
    let shown = shown(desk);
    let hint = move || {
        if !is_running.get() {
            if batch.read().is_saving_defaults() {
                return "Gravando o que vale para esta leva…".to_owned();
            }
            if batch.read().is_unsure_of_defaults() {
                return "Não sei se gravei o que vale para esta leva. Relendo…".to_owned();
            }
            let text = stopped.get();
            let paused = "Pausada. Nada é lido até você tocar em Iniciar.";
            return text.unwrap_or_else(|| clock_note(desk).unwrap_or(paused).to_owned());
        }
        // Com uma pergunta por cima da imagem, é aqui que se vê o que a câmera lê.
        let batch = batch.read();
        let current = batch.current().filter(|entry| {
            let shown = shown.read();
            shown.as_ref().is_some_and(|shown| shown.no != entry.no)
        });
        match current {
            Some(entry) if entry.entered().is_some() && entry.is_settled() => {
                format!("✓ {}", name_of(entry))
            }
            Some(entry) if entry.name.is_some() => format!("Lendo: {}", name_of(entry)),
            _ if shown.read().is_some() => "Sigo lendo. Responda quando quiser.".to_owned(),
            _ => String::new(),
        }
    };
    let below = Signal::derive(move || match &*shown.read() {
        Some(shown) => Some(shown.no),
        None => batch.read().current().map(|entry| entry.no),
    });
    let body = NodeRef::<html::Div>::new();
    let has_question = Memo::new(move |_| shown.read().is_some());
    Effect::new(move |_| {
        shown.track();
        moved();
        // A pergunta se lê do começo.
        if let Some(body) = body.get_untracked() {
            body.set_scroll_top(0);
        }
        // A que se respondeu some com o botão que tinha o foco.
        request_animation_frame(|| {
            if document()
                .active_element()
                .is_some_and(|active| active.tag_name() != "BODY")
            {
                keep_focus();
            }
        });
    });
    show_camera(desk);
    let advice = move || desk.hint.get().map(advice);
    view! {
        <div class="scan" class:asking=has_question>
            <div class="scan-camera" class:paused=move || !is_running.get()>
                <div class="scan-sight">
                    {sight(desk, has_card.into())}
                </div>
                <p class="scan-hint">{hint}</p>
                // Quem ouve já o recebe por `said`.
                <p class="scan-advice" aria-hidden="true">
                    {advice}
                </p>
            </div>
            <section class="scan-panel" aria-label="Cartas lidas">
                <div class="scan-body" node_ref=body>
                    {move || match shown.get() {
                        Some(shown) => question(desk, shown),
                        None => current_card(desk),
                    }} {strip(desk)} {other_cards(desk, below)}
                </div>
                {foot(desk)}
            </section>
        </div>
    }
    .into_any()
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
        tapped: RwSignal::new(None),
        stopped: RwSignal::new(None),
        said: RwSignal::new(String::new()),
        load_error: RwSignal::new(None),
        list: Modal::new(),
        wide: RwSignal::new(None),
        terms: Modal::new(),
        places: RwSignal::new(None),
        hunting: RwSignal::new(None),
        hunted: RwSignal::new(String::new()),
        wide_mode: Modal::new(),
        hunt_mode: Modal::new(),
        opened: RwSignal::new(None),
        collection: use_context::<CollectionCode>(),
    }
}

pub(crate) fn scan_view(stores: ScanStores, batch: SharedBatch) -> AnyView {
    let desk = new_desk(stores, batch);
    // O voltar do aparelho fecha uma por vez.
    desk.wide_mode.on_closed(move || desk.wide.set(None));
    desk.hunt_mode.on_closed(move || desk.hunting.set(None));
    Effect::new(move |_| {
        // Por baixo de uma tela que fecha, o dedo que sobra não acerta nada.
        desk.list.is_open();
        desk.terms.is_open();
        moved();
    });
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
    view! {
        <div class="scan-page">
            {rehearsal(desk)}
            {move || {
                if let Some(why) = stuck_why.get() {
                    return view! {
                        <ScreenHeader title="Ler cartas" parent="/menus"/>
                        {stuck(desk, why)}
                    }
                        .into_any();
                }
                if desk.list.is_open() {
                    return list(desk).into_any();
                }
                if desk.terms.is_open() {
                    return terms(desk);
                }
                if lacks_catalog.get() {
                    return view! {
                        <ScreenHeader title="Ler cartas" parent="/menus"/>
                        {catalog(desk)}
                    }
                        .into_any();
                }
                let inside = match is_out.get() {
                    Some(status) => cannot(desk, status),
                    None => reading(desk),
                };
                view! {
                    <ScreenHeader title="Ler cartas" parent="/menus"/>
                    {inside}
                    <Show when=move || desk.status.read().is_none()>
                        <div class="scan-wait">
                            <Loading/>
                        </div>
                    </Show>
                }
                    .into_any()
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
