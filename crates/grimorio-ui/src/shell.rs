//! A casca: abas no celular, barra lateral no computador e o cabeçalho das telas.

#![expect(unreachable_pub, reason = "a macro component troca pub(crate) por pub")]

use leptos::{prelude::*, wasm_bindgen::JsValue, web_sys::js_sys::Reflect};
use leptos_router::{NavigateOptions, components::A, hooks::use_params_map};

use crate::{
    NotFound,
    deck_code::BackupCode,
    icons,
    modal::{Modal, navigate},
    parts::{EmptyState, Icon, IconButton},
    settings::settings,
};

/// Um destino da navegação.
struct Destination {
    href: &'static str,
    label: &'static str,
    /// O que há lá, mostrado na aba Menus.
    text: &'static str,
    icon: &'static str,
}

const fn to(
    href: &'static str,
    label: &'static str,
    text: &'static str,
    icon: &'static str,
) -> Destination {
    Destination {
        href,
        label,
        text,
        icon,
    }
}

const DECKS: Destination = to("/", "Decks", "", icons::CARDS);
const COLLECTION: Destination = to("/colecao", "Coleção", "", icons::VIEW_GRID);
const ACCOUNT: Destination = to(
    "/conta",
    "Minha conta",
    "Trocar senha, sair",
    icons::ACCOUNT,
);

#[cfg(any(feature = "scan", debug_assertions))]
const SCAN: Destination = to(
    crate::scan::screen::PATH,
    "Ler cartas",
    "Pela câmera, uma atrás da outra",
    icons::CARDS,
);

/// Os destinos além das abas, por grupo.
const GROUPS: [(&str, &[Destination]); 4] = [
    (
        "Ferramentas",
        &[to(
            "/identificar",
            "Identificar carta",
            "Foto: diz qual é, em qualquer idioma",
            icons::CARD_SEARCH,
        )],
    ),
    (
        "Coleção",
        &[
            to(
                "/estatisticas",
                "Estatísticas",
                "Cores, curva, tipos e funções da coleção",
                icons::CHART_ARC,
            ),
            to(
                "/watchlist",
                "Watchlist",
                "Cartas que você quer comprar",
                icons::BOOKMARK,
            ),
            to(
                "/tradelist",
                "Tradelist",
                "Cartas marcadas para troca",
                icons::SWAP,
            ),
            to(
                "/sets",
                "Completar sets",
                "Progresso de coleção por edição",
                icons::GRID,
            ),
            to(
                "/sem-edicao",
                "Cartas sem edição",
                "Definir a edição das pendentes",
                icons::CARDS_OUTLINE,
            ),
        ],
    ),
    (
        "Decks",
        &[
            to(
                "/uso",
                "Uso nos decks",
                "O que você tem e o que usa",
                icons::CHART_BAR,
            ),
            to(
                "/importar",
                "Importar lista",
                "Colar uma decklist",
                icons::TRAY_DOWN,
            ),
        ],
    ),
    (
        "App",
        &[
            to(
                "/configuracoes",
                "Configurações",
                "Trazer seus dados",
                icons::COG,
            ),
            to(
                "/sobre",
                "Sobre",
                "Versão e informações",
                icons::INFORMATION,
            ),
        ],
    ),
];

/// Todos os destinos além das abas. A câmera vem com as ferramentas, só para quem tem leitor.
fn groups() -> impl Iterator<Item = (&'static str, Vec<&'static Destination>)> {
    let mut groups: Vec<(_, Vec<_>)> = GROUPS
        .iter()
        .map(|(title, destinations)| (*title, destinations.iter().collect()))
        .collect();
    #[cfg(any(feature = "scan", debug_assertions))]
    if use_context::<crate::deck_code::ScanCode>().is_some()
        && let Some((_, tools)) = groups.first_mut()
    {
        tools.insert(0, &SCAN);
    }
    groups.into_iter()
}

/// A marca da aba Decks. A casca do Android a procura para o Voltar.
fn home_tab(href: &str) -> Option<&'static str> {
    (href == DECKS.href).then_some("")
}

/// Barra lateral, só a partir de 1024 px.
#[component]
pub(crate) fn Sidebar() -> impl IntoView {
    let link = |destination: &'static Destination| {
        view! {
            <A
                href=destination.href
                exact=true
                attr:class="sidebar-link"
                attr:data-home-tab=home_tab(destination.href)
            >
                <Icon path=destination.icon/>
                <span>{destination.label}</span>
            </A>
        }
    };
    let groups = groups().map(|(title, destinations)| {
        view! {
            <h2 class="group-title">{title}</h2>
            {destinations.into_iter().map(link).collect_view()}
        }
    });
    view! {
        <nav class="sidebar" aria-label="Principal">
            <p class="sidebar-brand">
                <span aria-hidden="true">"✦"</span>
                "Grimório"
            </p>
            {link(&DECKS)}
            {link(&COLLECTION)}
            {groups.collect_view()}
            <div class="sidebar-account">{link(&ACCOUNT)}</div>
        </nav>
    }
}

/// As três abas, só abaixo de 1024 px. Trocar de aba não enche o histórico.
#[component]
pub(crate) fn Tabs() -> impl IntoView {
    let tab = |href: &'static str, label: &'static str| {
        view! {
            <A
                href=href
                exact=true
                attr:class="tab"
                attr:data-home-tab=home_tab(href)
                prop:replace=true
            >
                {label}
            </A>
        }
    };
    view! {
        <nav class="tabs" aria-label="Abas">
            {tab(DECKS.href, DECKS.label)}
            {tab(COLLECTION.href, COLLECTION.label)}
            {tab("/menus", "Menus")}
        </nav>
    }
}

/// A aba Menus: os destinos da barra lateral, para o celular.
#[component]
pub(crate) fn Menus() -> impl IntoView {
    let row = |destination: &'static Destination| {
        view! {
            <A href=destination.href attr:class="menu-row">
                <Icon path=destination.icon/>
                <span class="menu-label">
                    {destination.label} <small>{destination.text}</small>
                </span>
                <Icon path=icons::CHEVRON_RIGHT/>
            </A>
        }
    };
    let groups = groups().map(|(title, destinations)| {
        view! {
            <section class="menu-group">
                <h2 class="group-title">{title}</h2>
                {destinations.into_iter().map(row).collect_view()}
            </section>
        }
    });
    view! {
        <ScreenHeader title="Menus"/>
        <Tabs/>
        <div class="content">
            {groups.collect_view()}
            <section class="menu-group">
                <h2 class="group-title">"Conta"</h2>
                {row(&ACCOUNT)}
            </section>
        </div>
    }
}

/// Sai do modo da tela, se houver um, ou volta à tela anterior. Se ela não é do
/// Grimório, ou não existe, vai para a mãe.
fn go_back(parent: &str) {
    if Modal::close_top() {
        return;
    }
    if has_previous_screen()
        && let Ok(history) = window().history()
    {
        let _ = history.back();
        return;
    }
    let options = NavigateOptions {
        replace: true,
        ..NavigateOptions::default()
    };
    navigate(parent, options);
}

/// Há uma entrada anterior deste site no histórico? O `history.length` conta também
/// as de outros sites. Navegador sem a Navigation API responde que não.
fn has_previous_screen() -> bool {
    let get = |object: &JsValue, key: &str| Reflect::get(object, &JsValue::from_str(key)).ok();
    get(&window(), "navigation")
        .filter(JsValue::is_object)
        .and_then(|navigation| get(&navigation, "canGoBack"))
        .is_some_and(|answer| answer.is_truthy())
}

/// O cabeçalho de toda tela. Também dá o título da página.
#[component]
pub(crate) fn ScreenHeader(
    /// O nome da tela.
    #[prop(into)]
    title: Signal<String>,
    /// A tela mãe, para onde o voltar vai quando não há tela anterior. Tela de aba
    /// não tem, nem mostra a seta.
    #[prop(optional)]
    parent: Option<&'static str>,
    /// O botão da direita.
    #[prop(optional)]
    children: Option<Children>,
) -> impl IntoView {
    Effect::new(move || document().set_title(&format!("{} · Grimório", title.read())));
    view! {
        <header class="screen-header">
            {parent
                .map(|parent| {
                    let on_click = move || go_back(parent);
                    view! { <IconButton icon=icons::CHEVRON_LEFT label="Voltar" on_click/> }
                })}
            <h1>{move || title.get()}</h1>
            {children.map(|children| children())}
        </header>
    }
}

/// Os destinos que ainda não têm tela. Sai quando a última chegar.
#[component]
pub(crate) fn Pending() -> impl IntoView {
    let params = use_params_map();
    move || {
        let path = format!("/{}", params.read().get("screen").unwrap_or_default());
        #[cfg(debug_assertions)]
        if path == "/mostruario" {
            return crate::showcase::Showcase().into_any();
        }
        #[cfg(any(feature = "scan", debug_assertions))]
        if path == crate::scan::screen::PATH
            && let Some(code) = use_context::<crate::deck_code::ScanCode>()
        {
            return crate::scan::screen::scan_screen(code);
        }
        if path == "/configuracoes"
            && let Some(code) = BackupCode::new()
        {
            return settings(code);
        }
        let destination = GROUPS
            .iter()
            .flat_map(|(_, destinations)| *destinations)
            .chain([&ACCOUNT])
            .find(|destination| destination.href == path);
        let Some(destination) = destination else {
            return NotFound().into_any();
        };
        view! {
            <ScreenHeader title=destination.label parent="/menus"/>
            <div class="content">
                <EmptyState title="Em construção" text="Esta tela ainda não foi feita."/>
            </div>
        }
        .into_any()
    }
}
