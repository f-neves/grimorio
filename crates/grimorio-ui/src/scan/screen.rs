//! O endereço da câmera: a espera pelo pedaço da tela.

use leptos::prelude::*;

use super::batch::Batch;
pub(crate) use super::view::scan_view;
use crate::{
    deck_code::{Code, ScanCode},
    part_window::MissingCode,
    parts::Loading,
    shell::ScreenHeader,
};

/// O endereço da tela. Não está no menu enquanto não houver leitor de verdade.
pub(crate) const PATH: &str = "/camera";

/// A leva, que não acaba quando a pessoa sai da tela: o que faltou gravar continua lá.
pub(crate) type SharedBatch = RwSignal<Batch>;

/// A tela, ou a espera pelo pedaço dela.
pub(crate) fn scan_screen(code: ScanCode) -> AnyView {
    code.load();
    let wait = |inside: AnyView| {
        view! {
            <ScreenHeader title="Ler cartas" parent="/menus"/>
            <div class="content">{inside}</div>
        }
        .into_any()
    };
    (move || match code.get() {
        Code::Ready((view, stores)) => view(stores, code.batch),
        Code::Loading => wait(view! { <Loading/> }.into_any()),
        Code::Missing(error) => wait(
            view! {
                <MissingCode
                    error
                    what="a leitura de cartas"
                    is_writing=Signal::derive(move || code.batch.read().is_writing())
                    on_retry=move |()| code.load()
                />
            }
            .into_any(),
        ),
    })
    .into_any()
}
