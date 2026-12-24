//! A tela Configurações. Por enquanto, só a entrada de "Trazer meus dados".

#![expect(unreachable_pub, reason = "a macro component troca pub(crate) por pub")]

use leptos::prelude::*;

use crate::{
    backup::BackupSlots,
    deck_code::{BackupCode, Code},
    icons,
    modal::Modal,
    part_window::PartWindow,
    parts::{EmptyState, Icon},
    shell::ScreenHeader,
};

#[component]
pub(crate) fn Settings() -> impl IntoView {
    let inside = match BackupCode::new() {
        Some(code) => view! { <Bring code/> }.into_any(),
        None => view! { <EmptyState title="Em construção" text="Esta tela ainda não tem banco."/> }
            .into_any(),
    };
    view! {
        <ScreenHeader title="Configurações" parent="/menus"/>
        <div class="content">{inside}</div>
    }
}

/// O botão e a janela de trazer os dados do Grimório atual.
#[component]
fn Bring(code: BackupCode) -> impl IntoView {
    let slots = BackupSlots {
        modal: Modal::new(),
        body: RwSignal::new(None),
    };
    let BackupSlots { modal, body } = slots;
    view! {
        <section class="menu-group">
            <h2 class="group-title">"Seus dados"</h2>
            <button type="button" class="menu-row" on:click=move |_| modal.open()>
                <Icon path=icons::TRAY_DOWN/>
                <span class="menu-label">
                    "Trazer meus dados" <small>"Do backup do Grimório atual"</small>
                </span>
                <Icon path=icons::CHEVRON_RIGHT/>
            </button>
        </section>
        <PartWindow
            modal
            title="Trazer meus dados"
            what="a importação"
            error=Signal::derive(move || code.error())
            load=Callback::new(move |()| code.load())
            body
        />
        // A pergunta antes de largar o arquivo, que vive com a tela.
        {move || match code.get() {
            Code::Ready((view, store)) => Some(view(&slots, store)),
            _ => None,
        }}
    }
}
