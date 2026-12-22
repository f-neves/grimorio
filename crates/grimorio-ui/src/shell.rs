//! A casca: abas no celular, barra lateral no computador e o cabeçalho das telas.

#![expect(unreachable_pub, reason = "a macro component troca pub(crate) por pub")]

use leptos::prelude::*;
use leptos_router::{components::A, hooks::use_params_map};

use crate::{
    NotFound, icons,
    parts::{EmptyState, Icon, IconButton},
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
                "/portfolio",
                "Portfólio",
                "Valor da coleção e mais valiosas",
                icons::WALLET,
            ),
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
                "Aparência, preços, cache",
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

/// Barra lateral, só a partir de 1024 px.
#[component]
pub(crate) fn Sidebar() -> impl IntoView {
    let link = |destination: &'static Destination| {
        view! {
            <A href=destination.href exact=true attr:class="sidebar-link">
                <Icon path=destination.icon/>
                <span>{destination.label}</span>
            </A>
        }
    };
    let groups = GROUPS.iter().map(|(title, destinations)| {
        view! {
            <h2 class="group-title">{*title}</h2>
            {destinations.iter().map(link).collect_view()}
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
            <A href=href exact=true attr:class="tab" prop:replace=true>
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
    let groups = GROUPS.iter().map(|(title, destinations)| {
        view! {
            <section class="menu-group">
                <h2 class="group-title">{*title}</h2>
                {destinations.iter().map(row).collect_view()}
            </section>
        }
    });
    view! {
        <ScreenHeader title="Menus" is_tab=true/>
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

/// O cabeçalho de toda tela. Também dá o título da página.
#[component]
pub(crate) fn ScreenHeader(
    /// O nome da tela.
    #[prop(into)]
    title: String,
    /// Tela de aba, sem a seta de voltar.
    #[prop(optional)]
    is_tab: bool,
) -> impl IntoView {
    document().set_title(&format!("{title} · Grimório"));
    let back = || {
        if let Ok(history) = window().history() {
            let _ = history.back();
        }
    };
    view! {
        <header class="screen-header">
            {(!is_tab)
                .then(|| {
                    view! { <IconButton icon=icons::CHEVRON_LEFT label="Voltar" on_click=back/> }
                })}
            <h1>{title}</h1>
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
        let destination = GROUPS
            .iter()
            .flat_map(|(_, destinations)| *destinations)
            .chain([&ACCOUNT])
            .find(|destination| destination.href == path);
        let Some(destination) = destination else {
            return NotFound().into_any();
        };
        view! {
            <ScreenHeader title=destination.label/>
            <div class="content">
                <EmptyState title="Em construção" text="Esta tela ainda não foi feita."/>
            </div>
        }
        .into_any()
    }
}
