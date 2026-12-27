//! A tela da câmera, uma carta por vez: a da câmera em cima, e embaixo dela as que passaram e
//! ainda pedem algo.
//!
//! As cartas trocam sozinhas debaixo do dedo. Por isso cada botão é sempre o mesmo elemento da
//! página: o que muda é o que ele faz, e o toque vale para o que estava escrito quando o dedo
//! desceu.

use std::rc::Rc;

use grimorio_core::scan::{Limits, PATIENCE_MS, ScanMode};
use leptos::{
    ev, html,
    prelude::*,
    task::spawn_local,
    wasm_bindgen::{JsCast, prelude::Closure},
    web_sys,
};

use super::{
    Area, CardReader, ReaderEvent, ReaderStatus, ScanStores, SharedBatch, StatusReply,
    batch::{Batch, Doubt, Entry, Step},
};
use crate::{
    Notices,
    access::Access,
    collection_list::counted,
    parts::{Button, Loading},
    shell::ScreenHeader,
};

/// O toque que cai logo depois de o botão mudar era para o que estava nele antes.
const SETTLE_MS: f64 = 400.0;
/// O clique que vem do mesmo toque não demora mais que isto. Depois, é de outro: do leitor de
/// tela, por exemplo, que não encosta dedo nenhum.
const LONGEST_PRESS_MS: f64 = 5_000.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Start,
    Pause,
    AddOne,
    Undo,
    Redo,
    Retry,
    OtherCopy,
    SameCard,
}

impl Act {
    fn label(self) -> &'static str {
        match self {
            Self::Start => "Iniciar",
            Self::Pause => "Pausar",
            Self::AddOne => "+1 cópia",
            Self::Undo => "Desfazer",
            Self::Redo => "Pôr de volta",
            Self::Retry => "Tentar",
            Self::OtherCopy => "É outra: somar 1",
            Self::SameCard => "É a mesma",
        }
    }
}

/// O que um botão faz agora, e com que carta.
type Offer = Option<(u64, Act)>;

/// Os dois botões da carta da câmera.
fn offers(entry: &Entry) -> [Option<Act>; 2] {
    match entry.step {
        // O de pôr de volta não fica onde estava o de desfazer.
        Step::In(_) if entry.copies == 0 && entry.error.is_none() => [Some(Act::Redo), None],
        Step::In(_) => {
            let first = if entry.error.is_some() {
                Act::Retry
            } else {
                Act::AddOne
            };
            [Some(first), (entry.copies > 0).then_some(Act::Undo)]
        }
        Step::Again(_) => [Some(Act::OtherCopy), Some(Act::SameCard)],
        _ => [None, None],
    }
}

/// O botão de uma carta que já passou.
fn line_offer(entry: &Entry) -> Option<Act> {
    match entry.step {
        Step::In(_) if entry.error.is_some() => Some(Act::Retry),
        Step::In(_) if entry.copies > 0 => Some(Act::Undo),
        Step::In(_) => Some(Act::Redo),
        Step::Again(_) => Some(Act::OtherCopy),
        _ => None,
    }
}

/// O que houve com a carta. `is_here` é a que está na câmera.
fn told(entry: &Entry, is_here: bool, access: Access) -> String {
    match &entry.step {
        Step::Waiting if entry.name.is_some() => "Vendo a edição…".to_owned(),
        Step::Waiting => "Lendo…".to_owned(),
        Step::Left => "Saiu antes de eu ver a edição. Não entrou.".to_owned(),
        Step::Unread if is_here => {
            "Continuo tentando. Incline um pouco a carta ou aproxime.".to_owned()
        }
        Step::Unread => "Não entrou.".to_owned(),
        Step::Doubt(Doubt::Edition(codes)) if codes.len() > 1 => {
            format!("Pode ser {}. Não entrou.", codes.join(", "))
        }
        Step::Doubt(Doubt::Edition(_)) => "Não sei qual é a edição. Não entrou.".to_owned(),
        Step::Doubt(Doubt::Foil) => "Não sei se é comum ou foil. Não entrou.".to_owned(),
        Step::Doubt(Doubt::Token) => "Pode ser uma ficha. Não entrou.".to_owned(),
        Step::Again(known) => format!("{}, igual à de antes. É outra cópia?", known.code()),
        Step::Same => "Era a mesma carta. Não somei.".to_owned(),
        Step::In(known) => {
            if let Some(error) = &entry.error {
                return format!("{} {}", entry.trouble(), access.explain(error));
            }
            if !entry.is_settled() {
                return "Gravando…".to_owned();
            }
            match entry.copies {
                0 => "Desfeita. Não está na coleção.".to_owned(),
                1 => format!("✓ Entrou. {}", known.detail()),
                copies => format!("✓ Entrou. {} · {copies} cópias", known.detail()),
            }
        }
    }
}

fn name_of(entry: &Entry) -> String {
    let unread = || "Carta sem nome lido".to_owned();
    entry.name.clone().unwrap_or_else(unread)
}

/// A frase que o leitor de tela ouve: uma por carta, quando ela se resolve.
fn spoken(entry: &Entry, access: Access) -> String {
    let what = match &entry.step {
        Step::In(known) if entry.error.is_none() && entry.copies == 1 => {
            return format!("{}, {}, entrou.", name_of(entry), known.code());
        }
        Step::In(_) if entry.error.is_none() && entry.copies > 1 => {
            format!("{} cópias.", entry.copies)
        }
        _ => told(entry, true, access),
    };
    format!("{}: {what}", name_of(entry))
}

fn now() -> f64 {
    let clock = window().performance();
    clock.map_or(0.0, |clock| clock.now())
}

/// Um botão que muda de carta e de ação sem sair do lugar. Sem o que fazer, ele some e guarda o
/// espaço.
fn steady_button(
    class: &'static str,
    offer: Memo<Offer>,
    whose: impl Fn() -> Option<String> + Send + Sync + 'static,
    run: Callback<(u64, Act)>,
) -> impl IntoView {
    let since = StoredValue::new(f64::NEG_INFINITY);
    // Quando o dedo desceu, e o que estava escrito.
    let pressed = StoredValue::new(None::<(f64, Offer)>);
    Effect::new(move |_| {
        offer.track();
        since.set_value(now());
    });
    let aimed = move |at: f64| {
        let is_seen = at >= since.get_value() + SETTLE_MS;
        offer.get_untracked().filter(|_| is_seen)
    };
    let on_click = move |event: ev::MouseEvent| {
        let at = event.time_stamp();
        let press = pressed.try_update_value(Option::take).flatten();
        // O teclado não aponta: vale o que está escrito.
        let chosen = match press.filter(|_| event.detail() != 0) {
            Some((down, chosen)) if at - down < LONGEST_PRESS_MS => chosen,
            _ => aimed(at),
        };
        if let Some(chosen) = chosen {
            run.run(chosen);
        }
    };
    let on_key = move |event: ev::KeyboardEvent| {
        // A tecla segurada não repete a ação.
        if event.repeat() && event.key() == "Enter" {
            event.prevent_default();
        }
    };
    let is_away = move || offer.read().is_none();
    let label = move || offer.read().map(|(_, act)| act.label());
    let spoken = move || Some(format!("{}, {}", label()?, whose()?));
    view! {
        <button
            type="button"
            class=class
            class:away=is_away
            aria-hidden=move || is_away().then_some("true")
            tabindex=move || is_away().then_some("-1")
            aria-label=spoken
            on:pointerdown=move |event| {
                let at = event.time_stamp();
                pressed.set_value(Some((at, aimed(at))));
            }
            on:pointercancel=move |_| pressed.set_value(None)
            on:click=on_click
            on:keydown=on_key
        >
            {move || label().unwrap_or("\u{a0}")}
        </button>
    }
}

/// O que a tela sabe do leitor. Some com ela; a leva, não.
#[derive(Clone, Copy)]
struct Desk {
    stores: StoredValue<ScanStores, LocalStorage>,
    access: Access,
    batch: SharedBatch,
    status: RwSignal<Option<ReaderStatus>>,
    /// Uma pergunta ao leitor mais nova que esta já saiu?
    asked: StoredValue<u32>,
    is_running: RwSignal<bool>,
    /// Há uma carta na câmera?
    has_card: RwSignal<bool>,
    /// Por que parou, se não foi a pessoa.
    stopped: RwSignal<Option<String>>,
    said: RwSignal<String>,
    camera: NodeRef<html::Div>,
}

impl Desk {
    fn reader(self) -> Rc<dyn CardReader> {
        self.stores.with_value(|stores| Rc::clone(&stores.reader))
    }

    fn area(self) -> Option<Area> {
        let camera = self.camera.try_get_untracked()??;
        let place = camera.get_bounding_client_rect();
        Some([place.left(), place.top(), place.width(), place.height()])
    }

    /// Espera a resposta do leitor e, se dá para ler, liga a câmera, ainda sem ler.
    fn check(self, ask: impl FnOnce(&dyn CardReader) -> StatusReply) {
        let turn = self.asked.get_value() + 1;
        self.asked.set_value(turn);
        let reader = self.reader();
        let answer = ask(&*reader);
        spawn_local(async move {
            let is_last = move || self.asked.try_get_value() == Some(turn);
            let mut status = answer.await;
            // A tela pode ter fechado, ou perguntado de novo.
            if !is_last() {
                return;
            }
            if status == ReaderStatus::Ready {
                status = reader.open(self.area().unwrap_or_default()).await;
                if !is_last() {
                    return;
                }
            }
            self.status.set(Some(status));
        });
    }

    fn stop(self, why: Option<String>) {
        self.is_running.set(false);
        self.has_card.set(false);
        self.stopped.set(why);
    }

    fn hear(self, event: ReaderEvent) {
        match event {
            ReaderEvent::Name { reading, name } => {
                self.batch.update(|batch| batch.named(reading, name));
                self.see(reading);
            }
            ReaderEvent::Decision { reading, decision } => {
                let changed = self
                    .batch
                    .try_update(|batch| batch.decide(reading, *decision))
                    .flatten();
                self.see(reading);
                if let Some(no) = changed {
                    self.save(no);
                }
            }
            ReaderEvent::Gone { reading } => {
                if untrack(|| self.batch.read().is_current(reading)) {
                    self.has_card.set(false);
                }
                self.batch.update(|batch| batch.gone(reading));
            }
            ReaderEvent::Stopped(why) => self.stop(Some(why)),
        }
    }

    fn see(self, reading: u64) {
        if self.is_running.get_untracked() && untrack(|| self.batch.read().is_current(reading)) {
            self.has_card.set(true);
        }
    }

    /// Manda o que falta gravar da carta, e diz o fim. A que não tem o que gravar também se diz.
    fn save(self, no: u64) {
        let Self {
            stores,
            access,
            batch,
            said,
            ..
        } = self;
        let keeper = stores.with_value(|stores| Rc::clone(&stores.keeper));
        let next = move || batch.try_update(|batch| batch.next_write(no)).flatten();
        // A tela pode ter fechado, e a gravação segue.
        let say = move || {
            let text = batch.with_untracked(|batch| {
                let entry = batch.get(no).filter(|_| !batch.is_writing_card(no))?;
                Some(spoken(entry, access))
            });
            if let Some(text) = text {
                let _ = said.try_set(text);
            }
        };
        let Some(card) = next() else {
            say();
            return;
        };
        spawn_local(async move {
            let mut card = Some(card);
            while let Some(sent) = card.take() {
                let answer = keeper.keep(sent).await;
                let has_more = batch.try_update(|batch| batch.wrote(no, answer));
                if has_more == Some(true) {
                    card = next();
                }
            }
            say();
        });
    }

    fn act(self, (no, act): (u64, Act)) {
        let change = |change: fn(&mut Batch, u64)| {
            self.batch.update(|batch| change(batch, no));
            self.save(no);
        };
        match act {
            Act::Start => {
                self.stopped.set(None);
                self.is_running.set(true);
                self.reader().start(Limits {
                    mode: ScanMode::Printing,
                    set: None,
                    no_promos: false,
                    patience_ms: PATIENCE_MS,
                });
            }
            Act::Pause => {
                self.reader().pause();
                self.stop(None);
            }
            Act::AddOne => change(Batch::add_one),
            Act::Undo => change(Batch::undo),
            Act::Redo => change(Batch::redo),
            Act::Retry => change(|_, _| ()),
            Act::OtherCopy => change(|batch, no| batch.answer_twin(no, true)),
            Act::SameCard => change(|batch, no| batch.answer_twin(no, false)),
        }
    }
}

/// Segue o lugar da câmera na tela.
fn follow_area(desk: &Desk) {
    let desk = *desk;
    let moved = Closure::<dyn Fn()>::new(move || {
        let is_open = desk.status.try_get_untracked().flatten() == Some(ReaderStatus::Ready);
        if is_open && let Some(area) = desk.area() {
            desk.reader().set_area(area);
        }
    });
    let observer = web_sys::ResizeObserver::new(moved.as_ref().unchecked_ref()).ok();
    let observer = StoredValue::new_local((observer, moved));
    Effect::new(move || {
        if let Some(camera) = desk.camera.get() {
            observer.with_value(|(observer, _)| {
                if let Some(observer) = observer {
                    observer.observe(&camera);
                }
            });
        }
    });
    on_cleanup(move || {
        let _ = observer.try_with_value(|(observer, _)| {
            if let Some(observer) = observer {
                observer.disconnect();
            }
        });
    });
}

/// Sair do aplicativo, ou apagar a tela, para a leitura. Ao voltar, ela espera o "Iniciar".
fn follow_page(desk: &Desk) {
    let desk = *desk;
    let changed = window_event_listener(ev::visibilitychange, move |_| {
        if document().visibility_state() == web_sys::VisibilityState::Hidden {
            if desk.is_running.get_untracked() {
                desk.reader().pause();
                desk.stop(Some("Parei porque você saiu desta tela.".to_owned()));
            }
        } else if desk.status.get_untracked() != Some(ReaderStatus::Ready) {
            // A permissão pode ter mudado nas configurações.
            desk.check(|reader| reader.status());
        }
    });
    on_cleanup(move || changed.remove());
}

/// Por que não dá para ler, e o que fazer.
fn cannot(desk: &Desk, status: ReaderStatus) -> AnyView {
    let desk = *desk;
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

/// A carta da câmera, com os dois botões dela.
fn current_card(desk: &Desk) -> impl IntoView + use<> {
    let desk = *desk;
    let Desk {
        access,
        batch,
        is_running,
        ..
    } = desk;
    let title = move || match batch.read().current() {
        Some(entry) if entry.step == Step::Unread && entry.name.is_none() => {
            "Ainda não li o nome".to_owned()
        }
        Some(entry) => name_of(entry),
        None if is_running.get() => "Ponha a carta na moldura".to_owned(),
        None => "Pronto para ler".to_owned(),
    };
    let text = move || match batch.read().current() {
        Some(entry) => told(entry, is_running.get(), access),
        None => "As cartas entram sem local, como comuns e NM.".to_owned(),
    };
    let has_entered = move || {
        let batch = batch.read();
        batch.current().is_some_and(|entry| {
            matches!(entry.step, Step::In(_)) && entry.is_settled() && entry.copies > 0
        })
    };
    let offer = move |which: usize| {
        Memo::new(move |_| {
            let batch = batch.read();
            let entry = batch.current()?;
            offers(entry)[which].map(|act| (entry.no, act))
        })
    };
    let whose = move || batch.read().current().map(name_of);
    let run = Callback::new(move |chosen| desk.act(chosen));
    view! {
        <div class="scan-card">
            <h2>{title}</h2>
            <p class="scan-told" class:entered=has_entered>
                {text}
            </p>
        </div>
        <div class="scan-acts">
            {steady_button("button outline", offer(0), whose, run)}
            {steady_button("button outline", offer(1), whose, run)}
        </div>
    }
}

/// As outras cartas: as que pedem algo e as últimas que passaram.
fn other_cards(desk: &Desk) -> impl IntoView + use<> {
    let desk = *desk;
    let Desk { access, batch, .. } = desk;
    let others = Memo::new(move |_| batch.read().others());
    let run = Callback::new(move |chosen| desk.act(chosen));
    let line = move |at: usize| {
        // A linha é do lugar, e não da carta: assim o botão não anda com o dedo em cima.
        let entry = Memo::new(move |_| {
            let no = *others.read().get(at)?;
            batch.read().get(no).cloned()
        });
        let offer = Memo::new(move |_| {
            let entry = entry.read();
            let entry = entry.as_ref()?;
            line_offer(entry).map(|act| (entry.no, act))
        });
        let name = move || entry.read().as_ref().map(name_of);
        let text = move || {
            entry
                .read()
                .as_ref()
                .map(|entry| told(entry, false, access))
        };
        view! {
            <li class="scan-line">
                <div>
                    <h3>{name}</h3>
                    <p>{text}</p>
                </div>
                {steady_button("button outline", offer, name, run)}
            </li>
        }
    };
    view! {
        <ul class="scan-lines">
            <For each=move || 0..others.read().len() key=|at| *at children=line/>
        </ul>
    }
}

/// A câmera, as cartas e o "Iniciar".
fn reading(desk: &Desk) -> impl IntoView + use<> {
    let desk = *desk;
    let Desk {
        batch,
        status,
        is_running,
        has_card,
        stopped,
        said,
        camera,
        ..
    } = desk;
    let hint = move || {
        if is_running.get() {
            return None;
        }
        let text = stopped.get();
        Some(text.unwrap_or_else(|| "Pausada. Nada é lido até você tocar em Iniciar.".to_owned()))
    };
    let main = Memo::new(move |_| {
        let act = if is_running.get() {
            Act::Pause
        } else {
            Act::Start
        };
        (status.get() == Some(ReaderStatus::Ready)).then_some((0, act))
    });
    let run = Callback::new(move |chosen| desk.act(chosen));
    let open = move || {
        let open = batch.read().open_count();
        let open = u64::try_from(open).unwrap_or_default();
        (open > 0).then(|| counted(open, "pendente", "pendentes"))
    };
    view! {
        <div class="scan">
            <div class="scan-camera" node_ref=camera>
                <div class="scan-frame" class:seen=has_card></div>
                <p class="scan-hint" role="status">
                    {hint}
                </p>
            </div>
            <section class="scan-panel" aria-label="Cartas lidas">
                <div class="scan-body">{current_card(&desk)} {other_cards(&desk)}</div>
                <div class="scan-foot" class:running=is_running>
                    <p>
                        <span>"Leva · " {move || batch.read().count()}</span>
                        <span class="scan-open">{open}</span>
                    </p>
                    {steady_button("button primary", main, || None, run)}
                </div>
            </section>
            <p class="unseen" role="status">
                {said}
            </p>
        </div>
    }
}

/// A tela de `/camera`.
pub(crate) fn scan_view(stores: ScanStores, batch: SharedBatch) -> AnyView {
    let desk = Desk {
        stores: StoredValue::new_local(stores),
        access: expect_context::<Notices>().access,
        batch,
        status: RwSignal::new(None),
        asked: StoredValue::new(0),
        is_running: RwSignal::new(false),
        has_card: RwSignal::new(false),
        stopped: RwSignal::new(None),
        said: RwSignal::new(String::new()),
        camera: NodeRef::new(),
    };
    batch.update(|batch| batch.open(new_batch));
    let reader = desk.reader();
    reader.listen(Box::new(move |event| desk.hear(event)));
    // Depois de a câmera ter lugar na tela.
    Effect::new(move |_| desk.check(|reader| reader.status()));
    follow_area(&desk);
    follow_page(&desk);
    let reader = StoredValue::new_local(reader);
    on_cleanup(move || {
        reader.with_value(|reader| {
            reader.listen(Box::new(|_| ()));
            reader.close();
        });
        batch.update(Batch::leave);
    });
    let is_out = Memo::new(move |_| {
        let status = desk.status.get();
        status.filter(|status| *status != ReaderStatus::Ready)
    });
    view! {
        <div class="scan-page">
            <ScreenHeader title="Ler cartas" parent="/menus"/>
            {move || match is_out.get() {
                Some(status) => cannot(&desk, status),
                None => reading(&desk).into_any(),
            }}
            <Show when=move || desk.status.read().is_none()>
                <div class="scan-wait">
                    <Loading/>
                </div>
            </Show>
        </div>
    }
    .into_any()
}

fn new_batch() -> String {
    let crypto = window().crypto();
    crypto.map_or_else(|_| String::new(), |crypto| crypto.random_uuid())
}
