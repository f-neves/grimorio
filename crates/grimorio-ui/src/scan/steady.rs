//! Botões que aguentam a carta trocar debaixo do dedo. O toque só vale se o que o botão fazia
//! quando ele começou ainda é o que faz quando termina, por mais que demore: o que começa numa
//! carta e acaba noutra não vale para nenhuma.

use std::cell::Cell;

use grimorio_core::{batch::LineSeen, csv::CardCondition};
use leptos::{ev, html, prelude::*, wasm_bindgen::JsCast, web_sys};

use super::{
    Entered, Out,
    batch::{Answer, Entry, Mark, Seen},
    send::Go,
};

/// O toque que cai logo depois de o botão mudar era para o que estava nele antes.
const SETTLE_MS: f64 = 400.0;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Act {
    Start,
    Pause,
    /// Baixa o catálogo.
    Download {
        is_again: bool,
    },
    /// Lê de novo a leva guardada.
    Load,
    OpenList,
    /// O que vale para as próximas.
    OpenTerms,
    /// Busca a carta pelo nome.
    Hunt,
    /// A que se achou, pelo nome em inglês.
    Named(String),
    Finish,
    /// Fecha a leva que não se lê.
    Close,
    /// As que esperam a pessoa.
    OpenCheck,
    /// Volta para a câmera e segue lendo.
    Resume,
    /// Terminar deixando de fora o que falta conferir.
    FinishAnyway,
    AddOne,
    RemoveOne,
    /// Esta leitura não vale: a carta sai da leva, ou não entra.
    Cancel,
    /// A leitura não vale, e a câmera lê a carta outra vez.
    Reread,
    /// Copia o que se leu da recusada.
    Copy,
    Redo,
    /// Volta o último gesto.
    UndoLast,
    Retry,
    /// Tudo o que se corrige dela.
    More,
    Condition(CardCondition),
    /// Passa a ser proxy, ou deixa de ser. O botão mostra o contrário, que é como ela está.
    Proxy(bool),
    /// A resposta: é proxy, ou é original.
    IsProxy(bool),
    /// Troca o idioma da que entrou por este.
    Lang(String),
    /// A resposta: ela está neste idioma.
    IsLang(String),
    /// Abre a pergunta inteira.
    Answer,
    /// A mesma resposta para todas estas.
    AnswerAll(Vec<u32>, Answer),
    Pick(Box<Entered>),
    /// O acabamento, com a edição já certa.
    PickFinish(Box<Entered>),
    /// Quantas destas leituras são outra cópia. As demais são a mesma carta.
    Copies(Seen, u32),
    Drop(Out),
    /// Todas as edições da carta.
    Widen,
    Back,
    /// Mexer na linha da coleção, que a pessoa viu assim.
    TakeAnyway(LineSeen),
    LeaveIt,
    /// O envio das imagens ao computador.
    Send(Go),
}

impl Act {
    pub(super) fn label(&self) -> &'static str {
        match self {
            Self::Start => "Iniciar",
            Self::Pause => "Pausar",
            Self::Download { is_again: false } => "Baixar",
            Self::Load | Self::Download { .. } => "Tentar de novo",
            Self::OpenList => "Leva",
            Self::OpenTerms => "Escolher o local",
            Self::Hunt => "Buscar nome",
            Self::Named(_) => "Esta carta",
            Self::Finish => "Terminar a leva",
            Self::Close => "Fechar esta leva",
            Self::AddOne => "+1 cópia",
            Self::OpenCheck | Self::Answer => "Conferir",
            Self::Resume => "Voltar a ler",
            Self::FinishAnyway => "Terminar sem elas",
            Self::RemoveOne => "-1 cópia",
            Self::Cancel => "Cancelar leitura",
            Self::Reread => "Ler de novo",
            Self::Copy => "Copiar o que li",
            Self::UndoLast => "Desfazer",
            Self::Redo => "Pôr de volta",
            Self::Retry => "Tentar",
            Self::More => "Mais opções",
            Self::Proxy(_) | Self::IsProxy(true) => "Proxy",
            Self::IsProxy(false) => "Original",
            // Cada botão escreve o seu.
            Self::Lang(_) | Self::IsLang(_) => "Este idioma",
            Self::Condition(_) => "Esta condição",
            Self::AnswerAll(..) => "Todas",
            Self::Pick(_) | Self::PickFinish(_) => "Esta",
            Self::Copies(_, 0) => "É a mesma",
            Self::Copies(..) => "É outra: somar 1",
            Self::Drop(Out::Token) => "É uma ficha",
            Self::Drop(Out::Dropped) => "Deixar de fora",
            Self::Widen => "Outra edição",
            Self::Back => "Voltar",
            Self::TakeAnyway(_) => "Tirar assim mesmo",
            Self::LeaveIt => "Deixar como está",
            Self::Send(go) => go.label(),
        }
    }
}

/// O que um botão faz, e com que carta. O zero não é de nenhuma.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Aim {
    no: u32,
    pub(super) act: Act,
    /// Como a carta estava, no botão que não muda quando ela muda.
    seen: Option<Box<Mark>>,
    /// O gesto que o "Desfazer" volta: outro que entre com o dedo encostado não é o que se queria.
    gesture: u32,
}

impl Aim {
    fn is_same_act(&self, other: &Self) -> bool {
        self.no == other.no && self.act == other.act
    }
}

pub(super) fn aim(no: u32, act: Act) -> Aim {
    Aim {
        no,
        act,
        seen: None,
        gesture: 0,
    }
}

pub(super) fn aim_undo(gesture: u32) -> Aim {
    Aim {
        gesture,
        ..aim(0, Act::UndoLast)
    }
}

pub(super) fn aim_at(entry: &Entry, act: Act) -> Aim {
    let seen = Some(Box::new(entry.mark()));
    Aim {
        seen,
        ..aim(entry.no, act)
    }
}

/// O que o botão faz agora.
pub(super) type Offer = Option<Aim>;

pub(super) type Run = Callback<(u32, Act)>;

thread_local! {
    /// Quando os botões mudaram de lugar, sem mudarem do que fazem.
    static MOVED: Cell<f64> = const { Cell::new(f64::NEG_INFINITY) };
}

/// O que há embaixo do dedo mudou de lugar: o toque que cai agora era para outra coisa.
pub(super) fn moved() {
    MOVED.set(now());
}

fn now() -> f64 {
    let clock = window().performance();
    clock.map_or(0.0, |clock| clock.now())
}

/// Leva o foco ao título, se ele ficou em lugar nenhum ou num botão que sumiu.
pub(super) fn keep_focus() {
    let active = document().active_element();
    let is_lost = active
        .is_none_or(|active| active.tag_name() == "BODY" || active.class_list().contains("away"));
    if is_lost {
        focus_title();
    }
}

pub(super) fn focus_title() {
    if let Ok(Some(title)) = document().query_selector(".scan-title")
        && let Ok(title) = title.dyn_into::<web_sys::HtmlElement>()
    {
        let options = web_sys::FocusOptions::new();
        options.set_prevent_scroll(true);
        let _ = title.focus_with_options(&options);
    }
}

/// O botão. Um código só para todos, porque são muitos. Sem o que fazer, ele some e guarda o espaço. `spoken` é o nome inteiro, para quem
/// ouve; `inside`, o que se vê.
pub(super) fn steady(
    class: &'static str,
    offer: Memo<Offer>,
    spoken: Signal<Option<String>>,
    run: Run,
    inside: AnyView,
) -> AnyView {
    let node = NodeRef::<html::Button>::new();
    let since = StoredValue::new(f64::NEG_INFINITY);
    // O que estava escrito quando o toque, ou a tecla, começou. `Some(None)`: nada que valesse.
    let pressed = StoredValue::new(None::<Offer>);
    // Como o botão ficou pelo próprio toque, com a mesma ação: somar várias não espera.
    let own = StoredValue::new(None::<Aim>);
    Effect::new(move |_| {
        let is_away = offer.read().is_none();
        let own = own.try_update_value(Option::take).flatten();
        if own.is_none() || own != *offer.read() {
            since.set_value(now());
        }
        let has_focus = node.get_untracked().is_some_and(|node| {
            let node: &web_sys::Element = &node;
            document().active_element().as_ref() == Some(node)
        });
        if is_away && has_focus {
            request_animation_frame(keep_focus);
        }
    });
    let aimed = move |at: f64| {
        let is_seen = at >= since.get_value().max(MOVED.get()) + SETTLE_MS;
        offer.get_untracked().filter(|_| is_seen)
    };
    let on_click = move |event: ev::MouseEvent| {
        let press = pressed.try_update_value(Option::take).flatten();
        // O leitor de tela toca sem encostar: vale o que está escrito.
        let chosen = press.unwrap_or_else(|| aimed(event.time_stamp()));
        if let Some(chosen) = chosen
            && *offer.read_untracked() == Some(chosen.clone())
        {
            run.run((chosen.no, chosen.act.clone()));
            let after = offer.try_get_untracked().flatten();
            own.try_set_value(after.filter(|after| after.is_same_act(&chosen)));
            // Depois de a tela mudar com isso.
            request_animation_frame(keep_focus);
        }
    };
    let on_key = move |event: ev::KeyboardEvent| {
        if !matches!(event.key().as_str(), "Enter" | " ") {
            return;
        }
        if !event.repeat() {
            pressed.set_value(Some(aimed(event.time_stamp())));
        } else if event.key() == "Enter" {
            // A tecla segurada não repete a ação.
            event.prevent_default();
        }
    };
    let is_away = move || offer.read().is_none();
    let pressed_now = move || match offer.read().as_ref()?.act {
        Act::Proxy(next) => Some((!next).to_string()),
        _ => None,
    };
    view! {
        <button
            node_ref=node
            type="button"
            class=class
            class:away=is_away
            aria-hidden=move || is_away().then_some("true")
            tabindex=move || is_away().then_some("-1")
            aria-label=spoken
            aria-pressed=pressed_now
            on:pointerdown=move |event| pressed.set_value(Some(aimed(event.time_stamp())))
            on:pointercancel=move |_| pressed.set_value(None)
            on:click=on_click
            on:keydown=on_key
        >
            {inside}
        </button>
    }
    .into_any()
}

/// O botão com o nome da ação escrito, e o da carta para quem ouve.
pub(super) fn steady_button(
    class: &'static str,
    offer: Memo<Offer>,
    whose: Signal<Option<String>>,
    run: Run,
) -> AnyView {
    let label = move || offer.read().as_ref().map(|aim| aim.act.label());
    let spoken = Signal::derive(move || Some(format!("{}, {}", label()?, whose.get()?)));
    let text = move || label().unwrap_or("\u{a0}");
    steady(class, offer, spoken, run, text.into_any())
}
