//! Telas e componentes do Grimório, comuns ao site e ao aplicativo.
//!
//! Só conhece as interfaces do `grimorio-core`. Quem entrega as implementações
//! é quem monta a [`App`]: o `grimorio-web` ou o `grimorio-app` (ADR 0002).

mod access;
mod add_card;
mod backup;
mod backup_text;
pub mod browser;
mod card_data;
mod card_viewer;
mod collection;
mod collection_file;
mod collection_list;
mod collection_view;
mod deck_code;
mod deck_list;
mod deck_screen;
mod deck_view;
mod decks;
pub mod dialogs;
mod failure;
mod filters;
mod icons;
mod images;
mod import_list;
mod langs;
mod list_check;
pub mod modal;
mod open_deck;
mod over_limit;
mod part_window;
pub mod parts;
mod row_window;
mod scan;
mod settings;
mod shell;
#[cfg(debug_assertions)]
mod showcase;
mod sortable;
pub mod theme;
mod waiting;
mod writes;

use access::{Access, OtherTab, OtherTabCover, is_covered};
pub use access::{Advice, SaveFile, Stores};
use card_data::CardData;
use collection::Collection;
use deck_code::{CollectionCode, DeckCode, provide_loaders};
pub use deck_code::{
    CollectionStores, ImportStores, LoadBackups, LoadCards, LoadCollection, LoadImports, LoadScan,
};
use deck_list::DeckList;
use deck_screen::DeckScreen;
use decks::Decks;
use failure::{Failure, FailureDialog};
use leptos::prelude::*;
use leptos_router::{
    components::{A, Route, Router, Routes},
    path,
};
use open_deck::OpenDecks;
use over_limit::{OverLimitDialog, OverLimitNotice};
pub use scan::{
    Area, CardReader, ImageKept, KeepWhy, KeptImages, LoadPlaces, ReaderEvent, ReaderHint,
    ReaderStatus, Reread, RightCard, ScanStores, SeekEvent, SendEvent, SendFault, SendGate, Sent,
    Signal, SignalKind, StatusReply, WrongCode, Zoom,
};
use shell::{Menus, Pending, ScreenHeader, Sidebar};
use waiting::{Waiting, WaitingNotice};

/// Quem entrega os arquivos.
#[derive(Clone, Copy)]
struct Saver(StoredValue<SaveFile, LocalStorage>);

/// Os avisos que são da casca, e não de uma tela.
#[derive(Clone, Copy)]
struct Notices {
    access: Access,
    failure: Failure,
    over_limit: OverLimitNotice,
    waiting: Waiting,
}

/// Liga as telas ao banco.
fn connect(stores: Stores) -> Notices {
    let Stores {
        decks,
        access,
        cards,
        backups,
        collection,
        imports,
        save,
        advice,
        scan,
    } = stores;
    #[cfg(not(any(feature = "scan", debug_assertions)))]
    let _ = scan;
    #[cfg(any(feature = "scan", debug_assertions))]
    if let Some(stores) = scan {
        provide_context(deck_code::ScanCode::new(stores));
    }
    let code = DeckCode::new(cards);
    provide_context(code);
    provide_loaders(backups, imports);
    provide_context(deck_code::ViewerCode::new());
    let collection = CollectionCode::new(collection);
    provide_context(collection);
    provide_context(Saver(StoredValue::new_local(save)));
    let access = Access::new(access, advice);
    let notices = Notices {
        access,
        failure: Failure::new(access),
        over_limit: OverLimitNotice::new(),
        waiting: Waiting::new(),
    };
    provide_context(notices);
    let list = DeckList::new(decks.clone(), &notices);
    provide_context(list);
    let open = OpenDecks::new(decks.clone(), list, &notices);
    provide_context(open);
    provide_context(CardData::new(decks, code, list, open, collection));
    access.watch(move || {
        list.reread();
        open.reread();
        collection.reread();
        notices.failure.doubt_all();
    });
    notices
}

/// O aplicativo inteiro: roteador, casca e telas.
#[component]
pub fn App(
    /// O banco deste aparelho. Sem ele, a tela Decks diz que está em construção.
    stores: Option<Stores>,
) -> impl IntoView {
    browser::use_browser_unicode();
    modal::listen();
    theme::Theme::provide();
    let notices = stores.map(connect);
    view! {
        <Router>
            <Shell notices/>
        </Router>
    }
}

#[component]
fn Shell(notices: Option<Notices>) -> impl IntoView {
    modal::connect_router();
    let access = notices.map(|notices| notices.access);
    view! {
        <div class="shell" inert=move || is_covered(access)>
            <Sidebar/>
            <main>
                <Routes fallback=NotFound>
                    <Route path=path!("/") view=Decks/>
                    <Route path=path!("/deck/:id") view=DeckScreen/>
                    <Route path=path!("/colecao/:place?") view=Collection/>
                    <Route path=path!("/menus") view=Menus/>
                    <Route path=path!("/:screen") view=Pending/>
                </Routes>
            </main>
        </div>
        {notices
            .map(|notices| {
                let Notices { access, failure, over_limit, waiting } = notices;
                view! {
                    <OtherTabCover access/>
                    <FailureDialog failure/>
                    <OverLimitDialog notice=over_limit/>
                    <div class="shell-notices">
                        <WaitingNotice waiting access/>
                    </div>
                }
            })}
    }
}

/// Os mesmos avisos dentro da janela aberta: com ela, o resto da página não se toca
/// nem é lido em voz alta.
#[component]
fn DialogNotices() -> impl IntoView {
    use_context::<Notices>().map(|notices| {
        let Notices {
            access,
            failure,
            over_limit,
            waiting,
        } = notices;
        let held = move || {
            let held = failure.held() + &over_limit.held();
            (!held.is_empty()).then(|| {
                let next = if failure.can_retry_held() {
                    "Para ver os detalhes e tentar de novo, feche esta janela."
                } else {
                    "Os detalhes aparecem quando esta janela fechar."
                };
                view! {
                    <p class="dialog-message">
                        {held} {next}
                    </p>
                }
            })
        };
        view! {
            <div class="dialog-notices">
                <div role="alert">{held}</div>
                <WaitingNotice waiting access/>
                <OtherTab access/>
            </div>
        }
    })
}

#[component]
fn NotFound() -> impl IntoView {
    view! {
        <ScreenHeader title="Página não encontrada"/>
        <div class="content state">
            <p class="state-text">"Este endereço não existe no Grimório."</p>
            <A href="/" attr:class="button outline">
                "Ir para o início"
            </A>
        </div>
    }
}
