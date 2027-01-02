//! O envio das imagens guardadas ao computador da pessoa: a rede, o código que ele mostra e o
//! andamento. O código fica com o leitor, e esta tela nunca o recebe.

use leptos::{ev, html, prelude::*, task::spawn_local, web_sys};

use super::{
    KeptImages, ReaderStatus, SeekEvent, SendEvent, SendFault, SendGate, Sent, WrongCode,
    catalog::megabytes,
    sight::{show_camera, sight},
    steady::{Act, aim, keep_focus, moved, steady_button},
    view::{Desk, header},
};
use crate::{collection_list::counted, modal::Modal};

/// O que um botão do envio faz.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Go {
    Open,
    Leave,
    /// A pessoa leu para onde vão, e quer.
    Next,
    /// Confere tudo outra vez.
    Retry,
    /// Procura outro código: o de antes só serve uma vez.
    Again,
    AskCamera,
    Settings,
    Stop,
}

impl Go {
    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Open => "Enviar ao computador",
            Self::Leave => "Voltar",
            Self::Next => "Continuar",
            Self::Retry => "Tentar de novo",
            Self::Again => "Apontar de novo",
            Self::AskCamera => "Permitir a câmera",
            Self::Settings => "Abrir as configurações do Android",
            Self::Stop => "Parar o envio",
        }
    }
}

/// Em que pé está. `is_late` é o que mudou depois do código: nada saiu.
#[derive(Clone, Debug, PartialEq)]
enum Step {
    Idle,
    Checking,
    Offered {
        asks: bool,
        is_late: bool,
    },
    /// O Android pergunta à pessoa.
    Asking,
    Blocked {
        gate: SendGate,
        is_late: bool,
    },
    /// Não se soube se dá. A frase já diz por quê.
    Unknown(String),
    Seeking {
        is_open: bool,
        wrong: Option<WrongCode>,
    },
    NoCamera(ReaderStatus),
    /// A câmera parou antes de achar.
    Lost(String),
    Sending {
        sent: u64,
        total: u64,
        is_stopping: bool,
    },
    Ended(Sent),
}

const fn blocked(gate: SendGate) -> &'static str {
    match gate {
        SendGate::Ready | SendGate::Ask => "",
        SendGate::Denied => {
            "Sem essa permissão o envio não funciona. Ela fica nos ajustes do Android, em Dispositivos por perto."
        }
        SendGate::NoWifi => {
            "Ligue o Wi-Fi na mesma rede do computador. As imagens não vão pelos dados móveis."
        }
        SendGate::Vpn => "Há uma VPN ligada. Desligue-a para enviar.",
        SendGate::TooOld => "O envio precisa do Android 10 ou mais novo.",
        SendGate::Nothing => "Não há imagem para enviar.",
    }
}

const fn failed(fault: SendFault) -> &'static str {
    match fault {
        SendFault::NotFound => {
            "Não achei o computador. Confira se o programa está aberto e na mesma rede."
        }
        SendFault::NotTheOne => "Quem respondeu não é o computador do código. Nada foi enviado.",
        SendFault::Refused => "O computador recusou o envio. Use o código novo que aparece nele.",
        SendFault::ComputerFull => {
            "O computador não conseguiu guardar as imagens. Veja se há espaço nele. Nenhuma imagem foi apagada."
        }
        SendFault::Dropped | SendFault::Stopped => "O envio parou. Nenhuma imagem foi apagada.",
        SendFault::Unsure => {
            "Não deu para confirmar se chegou. Veja no computador. Nenhuma imagem foi apagada."
        }
        SendFault::NoCode => "Aponte para o código de novo.",
        SendFault::Unreadable => "Não consegui ler as imagens deste celular. Nada foi enviado.",
    }
}

fn ended(sent: Sent) -> String {
    match sent {
        Sent::Done(1) => "1 imagem chegou ao computador. Ela continua neste celular.".to_owned(),
        Sent::Done(count) => {
            format!("{count} imagens chegaram ao computador. Elas continuam neste celular.")
        }
        Sent::Blocked(gate) => blocked(gate).to_owned(),
        Sent::Failed(fault) => failed(fault).to_owned(),
    }
}

/// "5,4 MB". O que é pouco não se diz "0,0".
fn size(bytes: u64) -> String {
    let bytes = u32::try_from(bytes).unwrap_or(u32::MAX);
    megabytes(bytes.max(50_000))
}

/// O que se acrescenta ao que mudou depois do código.
const fn late(is_late: bool) -> &'static str {
    if is_late { "Nada foi enviado. " } else { "" }
}

impl Step {
    fn is_all_sent(&self) -> bool {
        matches!(self, Self::Sending { sent, total, .. } if *total > 0 && sent >= total)
    }

    fn title(&self) -> &'static str {
        match self {
            Self::Idle | Self::Checking => "Conferindo a rede…",
            Self::Offered { .. } => "Enviar ao computador?",
            Self::Asking => "Responda ao Android",
            Self::Blocked { .. } | Self::Unknown(_) => "Ainda não dá para enviar",
            Self::Seeking { .. } => "Aponte para o código na tela do computador.",
            Self::NoCamera(_) | Self::Lost(_) => "A câmera parou",
            Self::Sending {
                is_stopping: true, ..
            } => "Parando…",
            Self::Sending { .. } if self.is_all_sent() => "Conferindo…",
            Self::Sending { .. } => "Enviando as imagens",
            Self::Ended(Sent::Done(_)) => "Pronto",
            Self::Ended(Sent::Failed(SendFault::Unsure)) => "Não sei se chegou",
            Self::Ended(_) => "O envio não terminou",
        }
    }

    fn text(&self, kept: KeptImages) -> String {
        match self {
            Self::Idle | Self::Checking => String::new(),
            Self::Offered { asks, is_late } => {
                let count = counted(
                    u64::from(kept.corrected) + u64::from(kept.doubts),
                    "imagem",
                    "imagens",
                );
                let ask = if *asks {
                    " O Android vai pedir para achar dispositivos por perto. É para falar com o computador."
                } else {
                    ""
                };
                format!(
                    "{}São {count}, {} MB. As imagens vão direto para o computador, pelo Wi-Fi de casa. Nada passa pela internet.{ask}",
                    late(*is_late),
                    size(kept.bytes),
                )
            }
            Self::Asking => "É para falar com o computador.".to_owned(),
            Self::Blocked { gate, is_late } => format!("{}{}", late(*is_late), blocked(*gate)),
            Self::Unknown(why) | Self::Lost(why) => why.clone(),
            Self::Seeking { is_open: false, .. } => "Abrindo a câmera…".to_owned(),
            Self::Seeking { wrong, .. } => match wrong {
                None => "Chegue perto, até ele quase encher a moldura.",
                Some(WrongCode::NotOurs) => {
                    "Este não é o código do programa que recebe as imagens."
                }
                Some(WrongCode::NotHome) => {
                    "O endereço deste código não é de rede de casa. Nada foi enviado."
                }
            }
            .to_owned(),
            Self::NoCamera(status) => match status {
                ReaderStatus::NeedsPermission | ReaderStatus::Denied => {
                    "O Grimório precisa da câmera para ler o código."
                }
                ReaderStatus::NoCamera => "Este aparelho não tem câmera.",
                ReaderStatus::Ready | ReaderStatus::Busy => {
                    "Outro aplicativo está usando a câmera. Feche-o e tente de novo."
                }
            }
            .to_owned(),
            Self::Sending { total: 0, .. } => "Ligando ao computador…".to_owned(),
            Self::Sending { sent, total, .. } => {
                format!("{} de {} MB", size(*sent), size(*total))
            }
            Self::Ended(sent) => ended(*sent),
        }
    }

    /// Para quem ouve. O andamento, não: seria um aviso a cada pedaço.
    fn spoken(&self, kept: KeptImages) -> String {
        let text = match self {
            Self::Idle => return String::new(),
            Self::Sending { .. } | Self::Seeking { is_open: false, .. } => String::new(),
            // O título já se ouviu quando a câmera abriu.
            Self::Seeking { wrong: Some(_), .. } => return self.text(kept),
            _ => self.text(kept),
        };
        let title = self.title();
        let dot = if title.ends_with(char::is_alphanumeric) {
            "."
        } else {
            ""
        };
        format!("{title}{dot} {text}").trim_end().to_owned()
    }

    /// O botão da esquerda e o da direita.
    const fn offers(&self) -> [Option<Go>; 2] {
        let leave = Some(Go::Leave);
        match self {
            Self::Idle
            | Self::Sending {
                is_stopping: true, ..
            } => [None, None],
            Self::Sending { .. } => [Some(Go::Stop), None],
            Self::Offered { .. } => [leave, Some(Go::Next)],
            Self::Blocked {
                gate: SendGate::Denied,
                ..
            } => [Some(Go::Retry), Some(Go::Settings)],
            Self::NoCamera(ReaderStatus::Denied) => [Some(Go::Again), Some(Go::Settings)],
            Self::NoCamera(ReaderStatus::NeedsPermission) => [leave, Some(Go::AskCamera)],
            Self::Checking
            | Self::Asking
            | Self::Seeking { .. }
            | Self::Blocked {
                gate: SendGate::TooOld | SendGate::Nothing,
                ..
            }
            | Self::NoCamera(ReaderStatus::NoCamera)
            | Self::Ended(Sent::Done(_) | Sent::Failed(SendFault::Unreadable)) => [leave, None],
            Self::Blocked { .. } | Self::Unknown(_) => [leave, Some(Go::Retry)],
            Self::NoCamera(_) | Self::Lost(_) | Self::Ended(_) => [leave, Some(Go::Again)],
        }
    }
}

/// O envio, que continua por um instante depois de a tela dele fechar: falta saber como acabou.
#[derive(Clone, Copy)]
pub(super) struct Sending {
    pub(super) mode: Modal,
    step: RwSignal<Step>,
    kept: RwSignal<KeptImages>,
    /// O que se pediu por último. A resposta do que veio antes não conta.
    turn: StoredValue<u32>,
    /// Como acabou, para as imagens em "Esta leva".
    told: RwSignal<Option<String>>,
    /// A tela dele acaba de fechar.
    has_returned: StoredValue<bool>,
}

impl Sending {
    pub(super) fn new() -> Self {
        Self {
            mode: Modal::new(),
            step: RwSignal::new(Step::Idle),
            kept: RwSignal::new(KeptImages::default()),
            turn: StoredValue::new(0),
            told: RwSignal::new(None),
            has_returned: StoredValue::new(false),
        }
    }

    /// As imagens estão saindo?
    pub(super) fn is_busy(self) -> bool {
        matches!(*self.step.read(), Step::Sending { .. })
    }

    /// A câmera procura o código?
    pub(super) fn is_seeking(self) -> bool {
        matches!(*self.step.read(), Step::Seeking { is_open: true, .. })
    }

    /// O que dizer do último, ao lado das imagens.
    pub(super) fn told(self) -> Option<String> {
        if self.is_busy() {
            return Some("Parando o envio…".to_owned());
        }
        self.told.get()
    }

    /// Diz uma vez se a pessoa vem dele.
    pub(super) fn take_return(self) -> bool {
        let took = self.has_returned.try_update_value(std::mem::take);
        took == Some(true)
    }

    pub(super) fn forget_told(self) {
        self.told.try_set(None);
    }

    fn next_turn(self) -> u32 {
        let turn = self.turn.try_update_value(|turn| {
            *turn += 1;
            *turn
        });
        turn.unwrap_or_default()
    }

    /// Ainda é isto que se espera, e a tela existe?
    fn is_now(self, turn: u32) -> bool {
        self.turn.try_get_value() == Some(turn)
    }
}

pub(super) fn act(desk: Desk, go: Go) {
    let sending = desk.sending;
    match go {
        Go::Open => {
            if !untrack(|| sending.is_busy()) {
                sending.mode.enter();
                sending.has_returned.set_value(true);
                check(desk, false);
            }
        }
        Go::Leave => sending.mode.close(),
        Go::Next => match sending.step.get_untracked() {
            Step::Offered { asks: true, .. } => ask(desk),
            Step::Offered { .. } => seek(desk),
            _ => {}
        },
        Go::Retry => check(desk, false),
        Go::Again => check(desk, true),
        Go::AskCamera => ask_camera(desk),
        Go::Settings => desk.reader().open_settings(),
        Go::Stop => stop(desk),
    }
}

/// Vê se dá, e quantas há. `is_told` é quem já leu para onde elas vão.
fn check(desk: Desk, is_told: bool) {
    let sending = desk.sending;
    let turn = sending.next_turn();
    sending.step.set(Step::Checking);
    let reader = desk.reader();
    let (kept, gate) = (reader.kept_images(), reader.send_gate());
    spawn_local(async move {
        let (kept, gate) = (kept.await, gate.await);
        if !sending.is_now(turn) {
            return;
        }
        match kept.and_then(|kept| Ok((kept, gate?))) {
            Ok((kept, gate)) => {
                sending.kept.set(kept);
                arrive(desk, gate, is_told);
            }
            Err(error) => sending.step.set(Step::Unknown(desk.access.explain(&error))),
        }
    });
}

fn arrive(desk: Desk, gate: SendGate, is_told: bool) {
    let is_late = false;
    let step = match gate {
        SendGate::Ready if is_told => return seek(desk),
        SendGate::Ready | SendGate::Ask => Step::Offered {
            asks: gate == SendGate::Ask,
            is_late,
        },
        gate => Step::Blocked { gate, is_late },
    };
    desk.sending.step.set(step);
}

/// A pergunta do Android, que a tela já explicou.
fn ask(desk: Desk) {
    let sending = desk.sending;
    let turn = sending.next_turn();
    sending.step.set(Step::Asking);
    let answer = desk.reader().ask_network();
    spawn_local(async move {
        let answer = answer.await;
        if !sending.is_now(turn) {
            return;
        }
        match answer {
            Ok(gate) => arrive(desk, gate, true),
            Err(error) => sending.step.set(Step::Unknown(desk.access.explain(&error))),
        }
    });
}

fn ask_camera(desk: Desk) {
    let sending = desk.sending;
    let turn = sending.next_turn();
    let answer = desk.reader().ask_permission();
    spawn_local(async move {
        let status = answer.await;
        if !sending.is_now(turn) {
            return;
        }
        if status == ReaderStatus::Ready {
            seek(desk);
        } else {
            sending.step.set(Step::NoCamera(status));
        }
    });
}

fn seek(desk: Desk) {
    let sending = desk.sending;
    let turn = sending.next_turn();
    desk.end_search();
    sending.step.set(Step::Seeking {
        is_open: false,
        wrong: None,
    });
    // Depois de a câmera ter lugar na tela.
    request_animation_frame(move || {
        if !sending.is_now(turn) {
            return;
        }
        let answer = desk.find_computer(Box::new(move |event| {
            if sending.is_now(turn) {
                hear(desk, event);
            }
        }));
        spawn_local(async move {
            let status = answer.await;
            if !sending.is_now(turn) {
                return;
            }
            let is_seeking = untrack(|| matches!(*sending.step.read(), Step::Seeking { .. }));
            if !is_seeking {
                // Achou, ou parou, antes de responder.
            } else if status == ReaderStatus::Ready {
                sending.step.update(|step| {
                    if let Step::Seeking { is_open, .. } = step {
                        *is_open = true;
                    }
                });
                // Ela pode ter mudado de lugar enquanto abria.
                desk.place();
            } else {
                desk.end_search();
                sending.step.set(Step::NoCamera(status));
            }
        });
    });
}

fn hear(desk: Desk, event: SeekEvent) {
    let step = desk.sending.step;
    if !untrack(|| matches!(*step.read(), Step::Seeking { .. })) {
        return;
    }
    match event {
        SeekEvent::Wrong(why) => step.update(|step| {
            if let Step::Seeking { wrong, .. } = step {
                *wrong = Some(why);
            }
        }),
        SeekEvent::Found => {
            desk.end_search();
            send(desk);
        }
        SeekEvent::Stopped(why) => {
            desk.end_search();
            step.set(Step::Lost(why));
        }
    }
}

/// Manda. A pessoa já disse que queria, e o código acaba de chegar.
fn send(desk: Desk) {
    let sending = desk.sending;
    let turn = sending.next_turn();
    sending.step.set(Step::Sending {
        sent: 0,
        total: 0,
        is_stopping: false,
    });
    let heard = move |SendEvent::Progress { sent, total }| {
        if !sending.is_now(turn) {
            return;
        }
        sending.step.update(|step| {
            if let Step::Sending {
                sent: old,
                total: all,
                ..
            } = step
            {
                (*old, *all) = (sent, total);
            }
        });
    };
    let answer = desk.reader().send_images(Box::new(heard));
    spawn_local(async move {
        // Sem resposta, não se sabe o que saiu.
        let sent = answer.await.unwrap_or(Sent::Failed(SendFault::Unsure));
        if sending.is_now(turn) {
            end(desk, sent);
        }
    });
}

fn end(desk: Desk, sent: Sent) {
    let sending = desk.sending;
    sending.next_turn();
    let is_late = true;
    let step = match sent {
        // Dá outra vez: falta só o código.
        Sent::Blocked(SendGate::Ready) => Step::Ended(Sent::Failed(SendFault::NoCode)),
        Sent::Blocked(SendGate::Ask) => Step::Offered {
            asks: true,
            is_late,
        },
        Sent::Blocked(gate) => Step::Blocked { gate, is_late },
        sent => Step::Ended(sent),
    };
    if untrack(|| sending.mode.is_open()) {
        sending.step.set(step);
        return;
    }
    // A pessoa voltou com o envio em curso.
    let text = match step {
        Step::Ended(sent) => ended(sent),
        _ => failed(SendFault::Stopped).to_owned(),
    };
    sending.step.set(Step::Idle);
    desk.said.set(text.clone());
    desk.rest(&text);
    sending.told.set(Some(text));
}

/// Manda parar. Como acabou, quem diz é o leitor: pode já ter saído tudo.
fn stop(desk: Desk) {
    let is_new = desk.sending.step.try_update(|step| match step {
        Step::Sending { is_stopping, .. } => !std::mem::replace(is_stopping, true),
        _ => false,
    });
    if is_new == Some(true) {
        desk.reader().stop_sending();
    }
}

/// A tela do envio fechou, pelo botão ou pelo voltar.
fn leave(desk: Desk) {
    let sending = desk.sending;
    match sending.step.get_untracked() {
        Step::Sending { .. } => return stop(desk),
        Step::Seeking { .. } => {
            desk.reader().stop_finding();
            desk.end_search();
        }
        Step::Ended(sent) => sending.told.set(Some(ended(sent))),
        _ => {}
    }
    sending.next_turn();
    sending.step.set(Step::Idle);
}

/// Segue o que muda por fora: o voltar, a troca de aplicativo e quem ouve.
pub(super) fn follow_sending(desk: Desk) {
    let sending = desk.sending;
    sending.mode.on_closed(move || leave(desk));
    let changed = window_event_listener(ev::visibilitychange, move |_| {
        let is_hidden = document().visibility_state() == web_sys::VisibilityState::Hidden;
        match sending.step.get_untracked() {
            Step::Seeking { .. } if is_hidden => {
                sending.next_turn();
                desk.reader().stop_finding();
                desk.end_search();
                let why = "Parei porque você saiu desta tela.".to_owned();
                sending.step.set(Step::Lost(why));
            }
            // A rede ou a permissão podem ter mudado nas configurações.
            Step::Blocked {
                gate: SendGate::Denied | SendGate::NoWifi | SendGate::Vpn,
                ..
            } if !is_hidden => check(desk, false),
            _ => {}
        }
    });
    on_cleanup(move || changed.remove());
    let spoken = Memo::new(move |_| sending.step.read().spoken(sending.kept.get()));
    Effect::new(move |_| {
        let text = spoken.get();
        if !text.is_empty() {
            desk.said.set(text);
        }
    });
}

fn foot(desk: Desk) -> AnyView {
    let offer = move |which: usize| {
        Memo::new(move |_| {
            let go = desk.sending.step.read().offers().into_iter().nth(which)??;
            Some(aim(0, Act::Send(go)))
        })
    };
    let button =
        |class, which| steady_button(class, offer(which), Signal::stored(None), desk.run());
    view! {
        <div class="scan-foot scan-three">
            {button("button outline", 0)} {button("button primary", 1)}
        </div>
    }
    .into_any()
}

/// A câmera no lugar e no tamanho da leva, e embaixo o que procurar.
fn seeking(desk: Desk, title: AnyView, text: AnyView) -> AnyView {
    show_camera(desk);
    view! {
        <div class="scan">
            <div class="scan-camera" class:paused=move || !desk.sending.is_seeking()>
                <div class="scan-sight">{sight(desk, Signal::stored(false))}</div>
            </div>
            <section class="scan-panel" aria-label="Código do computador">
                <div class="scan-body scan-code">{title} {text}</div>
                {foot(desk)}
            </section>
        </div>
    }
    .into_any()
}

/// Quanto já saiu. Antes de se saber de quanto, não há barra.
fn bar(desk: Desk) -> impl IntoView {
    let parts = Memo::new(move |_| match *desk.sending.step.read() {
        Step::Sending { sent, total, .. } if total > 0 => Some((sent, total)),
        _ => None,
    });
    let total = Memo::new(move |_| parts.get().map(|(_, total)| total));
    move || {
        total.get().map(|total| {
            view! {
                <progress
                    aria-label="Quanto já saiu do celular"
                    max=total.to_string()
                    prop:value=move || parts.get().unwrap_or_default().0.to_string()
                ></progress>
            }
        })
    }
}

/// A tela do envio, por cima de "Esta leva".
pub(super) fn sending(desk: Desk) -> AnyView {
    let Sending { step, kept, .. } = desk.sending;
    let has_camera = Memo::new(move |_| matches!(*step.read(), Step::Seeking { .. }));
    let heading = Memo::new(move |_| step.read().title());
    Effect::new(move |_| {
        heading.track();
        // O que há embaixo do dedo é outro.
        moved();
        request_animation_frame(keep_focus);
    });
    let inside = move || {
        let title = view! {
            <h2 class="scan-title" tabindex="-1">
                {heading}
            </h2>
        };
        let text = view! { <p>{move || step.read().text(kept.get())}</p> };
        if has_camera.get() {
            return seeking(desk, title.into_any(), text.into_any());
        }
        view! {
            <div class="scan-cannot">{title} {text} <div class="scan-progress">{bar(desk)}</div></div>
            {foot(desk)}
        }
        .into_any()
    };
    view! { {header("Enviar")} {inside} }.into_any()
}

/// O botão que abre o envio, ao lado das imagens guardadas.
pub(super) fn open_button(desk: Desk, can: Signal<bool>) -> AnyView {
    let offer = Memo::new(move |_| {
        let can = can.get() && !desk.sending.is_busy();
        can.then(|| aim(0, Act::Send(Go::Open)))
    });
    steady_button("button outline", offer, Signal::stored(None), desk.run())
}

/// De volta do envio, as imagens ficam à vista: é onde se tocou, e onde se diz como acabou.
pub(super) fn show_again(section: NodeRef<html::Section>, title: NodeRef<html::H2>) {
    request_animation_frame(move || {
        let (Some(section), Some(title)) = (
            section.try_get_untracked().flatten(),
            title.try_get_untracked().flatten(),
        ) else {
            return;
        };
        section.scroll_into_view();
        let options = web_sys::FocusOptions::new();
        options.set_prevent_scroll(true);
        let _ = title.focus_with_options(&options);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEPT: KeptImages = KeptImages {
        corrected: 3,
        doubts: 9,
        bytes: 5_400_000,
        limit: 100_000_000,
    };

    #[test]
    fn the_offer_says_how_many_go_and_asks_only_when_android_will() {
        let offered = |asks| {
            Step::Offered {
                asks,
                is_late: false,
            }
            .text(KEPT)
        };
        assert!(offered(false).starts_with("São 12 imagens, 5,4 MB."));
        assert!(!offered(false).contains("dispositivos"));
        assert!(offered(true).contains("dispositivos por perto"));
    }

    #[test]
    fn what_is_not_known_is_not_said() {
        let unsure = Step::Ended(Sent::Failed(SendFault::Unsure));
        let text = unsure.spoken(KEPT);
        assert!(text.contains("Não deu para confirmar"));
        assert!(!text.contains("Nada foi enviado") && !text.contains("chegaram"));
    }

    #[test]
    fn the_progress_is_not_spoken() {
        let at = |sent| Step::Sending {
            sent,
            total: 40,
            is_stopping: false,
        };
        assert_eq!(at(1).spoken(KEPT), at(39).spoken(KEPT));
        assert_eq!(at(40).spoken(KEPT), "Conferindo…");
    }

    #[test]
    fn one_image_is_not_many() {
        assert!(ended(Sent::Done(1)).starts_with("1 imagem chegou"));
        assert!(ended(Sent::Done(12)).starts_with("12 imagens chegaram"));
    }
}
