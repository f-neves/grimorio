//! A tela Configurações. Por enquanto, só a entrada de "Trazer meus dados".

#![expect(unreachable_pub, reason = "a macro component troca pub(crate) por pub")]

use leptos::prelude::*;

use crate::{
    deck_code::{BackupCode, Code},
    icons,
    modal::Modal,
    open_deck::OpenDecks,
    part_window::MissingCode,
    parts::{EmptyState, Icon, Loading},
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

/// O botão de trazer os dados do Grimório atual. A janela vem no pedaço, pedido no primeiro
/// toque, e se abre ao chegar.
#[component]
fn Bring(code: BackupCode) -> impl IntoView {
    let modal = Modal::new();
    let is_asked = RwSignal::new(false);
    let press = move |_| {
        if is_asked.get_untracked() {
            modal.open();
        } else {
            is_asked.set(true);
        }
        code.load();
    };
    let rest = move || {
        if !is_asked.get() {
            return None;
        }
        Some(match code.get() {
            Code::Ready((view, store)) => view(modal, store),
            Code::Loading => view! { <Loading/> }.into_any(),
            Code::Missing(error) => {
                let decks = expect_context::<OpenDecks>();
                let is_writing = Signal::derive(move || decks.is_writing());
                view! {
                    <MissingCode
                        error
                        what="a importação"
                        is_writing
                        on_retry=move |()| code.load()
                    />
                }
                .into_any()
            }
        })
    };
    view! {
        <section class="menu-group">
            <h2 class="group-title">"Seus dados"</h2>
            <button type="button" class="menu-row" on:click=press>
                <Icon path=icons::TRAY_DOWN/>
                <span class="menu-label">
                    "Trazer meus dados" <small>"Do backup do Grimório atual"</small>
                </span>
                <Icon path=icons::CHEVRON_RIGHT/>
            </button>
        </section>
        <div class="part-wait" role="status">
            {rest}
        </div>
    }
}
