//! O catálogo de cartas, que é como a tela chama o índice de impressões: sem ele a câmera não lê.
//! Com um no aparelho, o que se passa com o seguinte não aparece: o de agora continua servindo.

use grimorio_core::{
    print_index::{PrintIndexError, PrintIndexState, PrintIndexStep},
    scan::is_clock_behind,
};
use leptos::prelude::*;

use super::{
    steady::{Act, aim, moved, steady_button},
    view::Desk,
};

const READY: &str = "O catálogo está pronto.";

/// O que se passa, se falta o catálogo.
pub(super) fn missing(state: Option<&PrintIndexState>) -> Option<&PrintIndexStep> {
    let state = state.filter(|state| state.ready.is_none())?;
    Some(&state.step)
}

/// Por que se pergunta mais: a data do celular está antes da do catálogo, e não se sabe se ele já
/// conhece as edições de hoje.
pub(super) fn clock_note(desk: Desk) -> Option<&'static str> {
    let index = desk.index.read();
    let ready = index.as_ref()?.ready.as_ref()?;
    let today = String::from(js_sys::Date::new_0().to_iso_string());
    is_clock_behind(ready, &today).then_some(
        "Confira a data do celular: ela está antes da data do catálogo de cartas. Enquanto isso, eu pergunto mais.",
    )
}

pub(super) fn megabytes(bytes: u32) -> String {
    let tenths = bytes.saturating_add(50_000) / 100_000;
    format!("{},{}", tenths / 10, tenths % 10)
}

fn failure(error: &PrintIndexError) -> &'static str {
    match error {
        PrintIndexError::Offline => {
            "Não consegui baixar o catálogo. Confira a internet e tente de novo."
        }
        PrintIndexError::NotPublished => {
            "O catálogo para esta versão do Grimório ainda não foi publicado. Tente de novo mais tarde."
        }
        PrintIndexError::Broken => "O catálogo chegou com defeito, e não o guardei. Tente de novo.",
        PrintIndexError::NoSpace => {
            "Não há espaço no aparelho para o catálogo. Libere espaço e tente de novo."
        }
        PrintIndexError::Other(_) => {
            "Não consegui guardar o catálogo. Feche o Grimório, abra de novo e tente outra vez."
        }
    }
}

fn text(step: &PrintIndexStep) -> String {
    match *step {
        PrintIndexStep::Idle => "Vendo se ele já está no aparelho…".to_owned(),
        PrintIndexStep::Offered { bytes } => {
            let size = bytes.map(|bytes| format!(" São {} MB.", megabytes(bytes)));
            format!(
                "É por ele que a câmera reconhece as cartas.{} Depois ele se atualiza sozinho.",
                size.unwrap_or_default()
            )
        }
        PrintIndexStep::Loading { bytes: 0, .. } => "Começando a baixar…".to_owned(),
        PrintIndexStep::Loading { got, bytes } if got >= bytes => {
            "Conferindo o que chegou…".to_owned()
        }
        PrintIndexStep::Loading { got, bytes } => {
            format!("Baixando: {} de {} MB", megabytes(got), megabytes(bytes))
        }
        PrintIndexStep::Failed(ref error) => failure(error).to_owned(),
    }
}

/// O que se diz a quem ouve, quando a pessoa pede e quando acaba. O andamento, não: seria um aviso
/// a cada centésimo.
fn spoken(state: Option<&PrintIndexState>) -> &'static str {
    match missing(state) {
        None => READY,
        Some(PrintIndexStep::Loading { .. }) => "Baixando o catálogo.",
        Some(PrintIndexStep::Failed(error)) => failure(error),
        Some(_) => "",
    }
}

/// Ouve o catálogo. É também como ele sabe que a câmera abriu, e procura outro se for a hora.
pub(super) fn follow_catalog(desk: Desk) {
    let Some(prints) = desk.stores().prints else {
        return;
    };
    let index = desk.index;
    // Antes de ouvir: a tela já nasce com o que se sabe.
    index.set(Some(prints.state()));
    let told = Memo::new(move |_| spoken(index.read().as_ref()));
    Effect::new(move |old: Option<&'static str>| {
        let now = told.get();
        if let Some(old) = old.filter(|old| *old != now) {
            // O que havia embaixo do dedo é outro.
            moved();
            // O que já estava no aparelho não é notícia.
            if now != READY || !old.is_empty() {
                desk.said.set(now.to_owned());
            }
        }
        now
    });
    prints.watch(Box::new(move |state| {
        // A tela pode ter fechado.
        let _ = index.try_set(Some(state));
    }));
}

/// No lugar da câmera, enquanto ele falta.
pub(super) fn catalog(desk: Desk) -> AnyView {
    let step = Memo::new(move |_| missing(desk.index.read().as_ref()).cloned());
    let text = move || step.read().as_ref().map(text);
    let loading = Memo::new(move |_| match *step.read() {
        Some(PrintIndexStep::Loading { got, bytes }) if bytes > 0 => Some((got, bytes)),
        _ => None,
    });
    let is_loading = Memo::new(move |_| loading.read().is_some());
    let bar = move || {
        is_loading.get().then(|| {
            let (_, bytes) = loading.get_untracked().unwrap_or_default();
            view! {
                <progress
                    aria-label="Quanto do catálogo já chegou"
                    max=bytes.to_string()
                    prop:value=move || loading.get().unwrap_or_default().0.to_string()
                ></progress>
            }
        })
    };
    let offer = Memo::new(move |_| {
        let is_again = match step.read().as_ref()? {
            PrintIndexStep::Offered { .. } => false,
            PrintIndexStep::Failed(_) => true,
            _ => return None,
        };
        Some(aim(0, Act::Download { is_again }))
    });
    view! {
        <div class="scan-cannot">
            <h2 class="scan-title" tabindex="-1">
                "Falta o catálogo de cartas"
            </h2>
            <p>{text}</p>
            <div class="scan-progress">{bar}</div>
            {steady_button("button primary", offer, Signal::stored(None), desk.run())}
        </div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(ready: Option<&str>, step: PrintIndexStep) -> PrintIndexState {
        PrintIndexState {
            ready: ready.map(str::to_owned),
            step,
        }
    }

    #[test]
    fn com_um_no_aparelho_a_camera_le_ainda_que_o_seguinte_falhe() {
        let failed = PrintIndexStep::Failed(PrintIndexError::Offline);
        assert_eq!(
            missing(Some(&state(Some("2026-12-20"), failed.clone()))),
            None
        );
        assert_eq!(missing(Some(&state(None, failed.clone()))), Some(&failed));
        assert_eq!(missing(None), None);
    }

    #[test]
    fn diz_o_tamanho_e_o_andamento() {
        let offered = |bytes| text(&PrintIndexStep::Offered { bytes });
        assert!(offered(Some(6_400_000)).contains("São 6,4 MB."));
        assert!(!offered(None).contains("MB"));
        let loading = |got, bytes| text(&PrintIndexStep::Loading { got, bytes });
        assert_eq!(loading(0, 0), "Começando a baixar…");
        assert_eq!(loading(2_100_000, 6_400_000), "Baixando: 2,1 de 6,4 MB");
        assert_eq!(loading(6_400_000, 6_400_000), "Conferindo o que chegou…");
    }
}
