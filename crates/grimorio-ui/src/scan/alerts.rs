//! A lanterna, o som e a vibração. Os dois últimos nascem desligados, e a escolha fica no aparelho.

use std::time::Duration;

use js_sys::Reflect;
use leptos::{ev, prelude::*, wasm_bindgen::JsValue};

use super::{ReaderHint, Signal as Sign, SignalKind, view::Desk};
use crate::{icons, parts::Icon};

/// Onde a escolha fica no `localStorage`.
const KEPT: &str = "grimorio.camera.avisos";
/// Quanto tempo fica à vista o que o botão fez.
const NOTE_SHOWN: Duration = Duration::from_secs(4);

/// O `localStorage`. Pelo nome: o tipo dele no `web-sys` faria crescer a página do site, que não tem
/// câmera.
fn storage() -> Option<JsValue> {
    let storage = Reflect::get(&window(), &"localStorage".into()).ok()?;
    storage.is_object().then_some(storage)
}

/// Como a câmera avisa quem não está olhando para a tela.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Alerts {
    has_sound: bool,
    has_vibration: bool,
}

impl Alerts {
    fn read(text: &str) -> Self {
        let has = |what| text.split(' ').any(|one| one == what);
        Self {
            has_sound: has("som"),
            has_vibration: has("vibra"),
        }
    }

    fn text(self) -> String {
        let all = [(self.has_sound, "som"), (self.has_vibration, "vibra")];
        let on = all.into_iter().filter(|(is_on, _)| *is_on);
        on.map(|(_, what)| what).collect::<Vec<_>>().join(" ")
    }

    /// A escolha de antes. Sem ela, ou se não dá para ler, os dois desligados.
    pub(super) fn load() -> Self {
        let text = storage().and_then(|storage| Reflect::get(&storage, &KEPT.into()).ok());
        let text = text.and_then(|text| text.as_string());
        text.map_or_default(|text| Self::read(&text))
    }

    /// Vale nesta vez ainda que não dê para guardar.
    fn save(self) -> bool {
        storage().is_some_and(|storage| {
            Reflect::set(&storage, &KEPT.into(), &self.text().into()) == Ok(true)
        })
    }

    /// O aviso a pedir ao aparelho. `None` com os dois desligados.
    pub(super) fn sign(self, what: SignalKind) -> Option<Sign> {
        (self != Self::default()).then_some(Sign {
            what,
            has_sound: self.has_sound,
            has_vibration: self.has_vibration,
        })
    }
}

/// O aviso da carta que está na câmera: um quando entra, e um quando fica para conferir. A que ficou
/// para conferir e depois entrou sozinha avisa de novo; a que entrou, não.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Ring {
    no: u32,
    given: Option<SignalKind>,
}

impl Ring {
    /// Uma resposta do leitor sobre esta carta. Só as dele avisam, e não os toques da pessoa.
    pub(super) fn follow(&mut self, no: u32) {
        if self.no != no {
            *self = Self { no, given: None };
        }
    }

    /// Este aviso ainda não foi dado?
    pub(super) fn take(&mut self, no: u32, what: SignalKind) -> bool {
        let is_new = match self.given {
            None => true,
            Some(SignalKind::ToCheck) => what == SignalKind::Entered,
            Some(SignalKind::Entered) => false,
        };
        let is_due = no != 0 && self.no == no && is_new;
        if is_due {
            self.given = Some(what);
        }
        is_due
    }
}

/// Diz o que o botão fez, à vista e a quem ouve.
pub(super) fn tell(desk: Desk, text: &'static str) {
    desk.said.set(text.to_owned());
    desk.note.set(Some(text));
    let at = desk.noted.try_update_value(|count| {
        *count += 1;
        *count
    });
    set_timeout(
        move || {
            if desk.noted.try_get_value() == at {
                let _ = desk.note.try_set(None);
            }
        },
        NOTE_SHOWN,
    );
}

/// Troca um dos dois. Ao ligar, dá uma amostra só dele.
fn change(desk: Desk, set: fn(&mut Alerts), sample: Alerts, texts: [&'static str; 2]) {
    let old = desk.alerts.get_untracked();
    let mut now = old;
    set(&mut now);
    desk.alerts.set(now);
    let is_on = now.text().len() > old.text().len();
    if is_on && let Some(sign) = sample.sign(SignalKind::Entered) {
        desk.reader().signal(sign);
    }
    let is_kept = now.save();
    let text = if is_on { texts[0] } else { texts[1] };
    tell(
        desk,
        if is_kept {
            text
        } else {
            "Vale só desta vez: não consegui guardar a escolha."
        },
    );
}

fn toggle(
    label: &'static str,
    icon: &'static str,
    is_on: Signal<bool>,
    is_wanted: Signal<bool>,
    act: Callback<()>,
) -> AnyView {
    view! {
        <button
            type="button"
            class="scan-zoom"
            class:wanted=is_wanted
            aria-label=label
            aria-pressed=move || is_on.get().to_string()
            on:click=move |event: ev::MouseEvent| {
                // Não é um toque na imagem.
                event.stop_propagation();
                act.run(());
            }
        >
            <span>
                <Icon path=icon/>
            </span>
        </button>
    }
    .into_any()
}

/// Os três botões, do outro lado da moldura. A lanterna é a última: sem ela, os outros não andam.
pub(super) fn alerts(desk: Desk) -> AnyView {
    let sound = Callback::new(move |()| {
        let sample = Alerts {
            has_sound: true,
            ..Alerts::default()
        };
        let texts = ["Som ligado.", "Som desligado."];
        change(desk, |now| now.has_sound = !now.has_sound, sample, texts);
    });
    let vibration = Callback::new(move |()| {
        let sample = Alerts {
            has_vibration: true,
            ..Alerts::default()
        };
        let texts = [
            "Vibração ligada. Se não vibrar, ligue a resposta ao toque no Android.",
            "Vibração desligada.",
        ];
        change(
            desk,
            |now| now.has_vibration = !now.has_vibration,
            sample,
            texts,
        );
    });
    let has_torch = Memo::new(move |_| desk.torch.read().is_some());
    let is_lit = Signal::derive(move || *desk.torch.read() == Some(true));
    // O aviso de escuro leva ao botão.
    let is_wanted = Signal::derive(move || {
        *desk.hint.read() == Some(ReaderHint::TooDark) && *desk.torch.read() == Some(false)
    });
    let none = Signal::stored(false);
    let torch = Callback::new(move |()| {
        let is_on = desk.torch.get_untracked() != Some(true);
        desk.reader().set_torch(is_on);
    });
    let has_sound = Signal::derive(move || desk.alerts.read().has_sound);
    let has_vibration = Signal::derive(move || desk.alerts.read().has_vibration);
    // De um tipo só, para não se repetir dentro do da câmera.
    let is_seeing = Memo::new(move |_| desk.is_seeing());
    let all = move || {
        is_seeing.get().then(|| {
            // Procurando o código do computador, não há carta de que avisar.
            let is_reading = desk.is_running.get();
            let own = is_reading.then(|| {
                let sound = toggle("Som", icons::VOLUME, has_sound, none, sound);
                [sound, toggle("Vibração", icons::VIBRATE, has_vibration, none, vibration)]
            });
            view! {
                <div class="scan-alerts" role="group" aria-label="Avisos e lanterna">
                    {own.map(|own| own.into_iter().collect_view())}
                    {move || has_torch.get().then(|| toggle("Lanterna", icons::FLASHLIGHT, is_lit, is_wanted, torch))}
                </div>
            }
            .into_any()
        })
    };
    all.into_any()
}

#[cfg(test)]
mod tests {
    use super::{Alerts, Ring, SignalKind};

    #[test]
    fn both_alerts_start_off_and_each_is_kept_by_itself() {
        assert_eq!(Alerts::read(""), Alerts::default());
        assert_eq!(Alerts::default().sign(SignalKind::Entered), None);
        for (has_sound, has_vibration) in [(true, false), (false, true), (true, true)] {
            let alerts = Alerts {
                has_sound,
                has_vibration,
            };
            assert_eq!(Alerts::read(&alerts.text()), alerts);
            let sign = alerts.sign(SignalKind::ToCheck);
            let sign = sign.map(|sign| (sign.has_sound, sign.has_vibration));
            assert_eq!(sign, Some((has_sound, has_vibration)));
        }
    }

    #[test]
    fn each_card_rings_once_and_again_only_if_it_enters_after_a_doubt() {
        let mut ring = Ring::default();
        assert!(!ring.take(0, SignalKind::Entered), "nenhuma carta ainda");
        ring.follow(1);
        assert!(ring.take(1, SignalKind::ToCheck));
        assert!(!ring.take(1, SignalKind::ToCheck));
        ring.follow(1);
        assert!(ring.take(1, SignalKind::Entered), "entrou depois");
        assert!(!ring.take(1, SignalKind::ToCheck), "já entrou");
        ring.follow(2);
        assert!(!ring.take(1, SignalKind::Entered), "a de antes");
        assert!(ring.take(2, SignalKind::Entered));
        assert!(!ring.take(2, SignalKind::Entered));
    }
}
