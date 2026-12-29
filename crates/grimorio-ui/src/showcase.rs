//! Mostruário: todas as peças numa tela só, para conferir no navegador. Fica em
//! `/mostruario` e só existe na montagem de desenvolvimento.

#![expect(unreachable_pub, reason = "a macro component troca pub(crate) por pub")]

use std::time::Duration;

use leptos::prelude::*;
use leptos_router::{components::A, hooks::use_navigate};

use crate::{
    dialogs::{Action, ActionMenu, ConfirmDialog, Dialog, Placement, PromptDialog},
    icons,
    modal::Modal,
    parts::{
        Badge, Button, ButtonKind, EmptyState, ErrorState, IconButton, Loading, OrnamentRule,
        TextField,
    },
    shell::ScreenHeader,
    theme::{PRESETS, Theme, parse_custom_palettes, resolve},
};

/// Uma paleta própria como o site atual grava, só com algumas cores.
const CUSTOM: &str = r##"[{"bg":"#f4efe2","surface":"#fffaf0","surfaceAlt":"#ebe3d0","text":"#2a2417","textDim":"#6b6048"}]"##;

#[component]
pub(crate) fn Showcase() -> impl IntoView {
    let result = RwSignal::new("nada ainda".to_owned());
    view! {
        <ScreenHeader title="Mostruário" parent="/"/>
        <div class="content showcase">
            <Themes/>
            <Parts result/>
            <Dialogs result/>
            <EdgeCases/>
            <p>"Último resultado: " <output>{move || result.get()}</output></p>
            <OrnamentRule label="Estados"/>
            <EmptyState title="Nenhum deck" text="Crie o primeiro para começar."/>
            <Loading/>
            <ErrorState
                title="Não consegui ler os decks"
                text="Confira a conexão e tente de novo."
                on_retry=move |()| result.set("tentou de novo".to_owned())
            />
        </div>
    }
}

#[component]
fn Themes() -> impl IntoView {
    let theme = expect_context::<Theme>();
    let choose = move |label: &'static str, id: String| {
        let on_click = move || theme.set(resolve(&id, &parse_custom_palettes(CUSTOM)));
        view! {
            <Button kind=ButtonKind::Outline on_click>
                {label}
            </Button>
        }
    };
    let presets = PRESETS
        .iter()
        .map(|preset| choose(preset.label, format!("preset:{}", preset.id)))
        .collect_view();
    view! {
        <OrnamentRule label="Temas"/>
        <div class="showcase-row">{presets} {choose("Paleta própria", "custom:0".to_owned())}</div>
        <OrnamentRule label="Letra"/>
        <p class="text-2xl">"Título enorme"</p>
        <p class="text-xl">"Título grande"</p>
        <p class="text-lg">"Título de tela e de janela"</p>
        <p class="text-md">"Texto comum: Lim-Dûl, Æther, coração"</p>
        <p class="text-sm">"Texto de apoio e abas"</p>
        <p class="text-xs">"Selo, legenda e contagem"</p>
    }
}

#[component]
fn Parts(result: RwSignal<String>) -> impl IntoView {
    let name = RwSignal::new(String::new());
    let press = move |what: &'static str| move || result.set(what.to_owned());
    view! {
        <OrnamentRule label="Peças"/>
        <div class="showcase-row">
            <Button on_click=press("principal")>"Principal"</Button>
            <Button kind=ButtonKind::Outline on_click=press("com borda")>"Com borda"</Button>
            <Button kind=ButtonKind::Ghost on_click=press("sem borda")>"Sem borda"</Button>
            <Button kind=ButtonKind::Danger on_click=press("perigo")>"Perigo"</Button>
            <Button disabled=true on_click=press("desligado")>"Desligado"</Button>
            <IconButton icon=icons::PENCIL label="Editar" on_click=press("ícone")/>
            <Badge label="Comandante"/>
        </div>
        <TextField label="Nome do deck" value=name placeholder="Ex.: Elfos"/>
        <OrnamentRule/>
    }
}

#[component]
fn Dialogs(result: RwSignal<String>) -> impl IntoView {
    let menu = Modal::new();
    let prompt = Modal::new();
    let confirm = Modal::new();
    let sheet = Modal::new();
    let navigate = use_navigate();
    let action = |label: &str, icon, destructive, run: Callback<()>| Action {
        label: label.to_owned(),
        icon: Some(icon),
        destructive,
        why_not: String::new(),
        run,
    };
    let actions = vec![
        action(
            "Renomear",
            icons::PENCIL,
            false,
            Callback::new(move |()| prompt.open()),
        ),
        action(
            "Ir para as estatísticas",
            icons::CHART_ARC,
            false,
            Callback::new(move |()| navigate("/estatisticas", <_>::default())),
        ),
        action(
            "Excluir",
            icons::TRASH,
            true,
            Callback::new(move |()| confirm.open()),
        ),
    ];
    view! {
        <OrnamentRule label="Janelas"/>
        <div class="showcase-row">
            <Button on_click=move || menu.open()>"Abrir menu"</Button>
            <Button on_click=move || prompt.open()>"Digitar valor"</Button>
            <Button on_click=move || confirm.open()>"Confirmar"</Button>
            <Button on_click=move || sheet.open()>"Abrir caixa"</Button>
        </div>
        <ActionMenu modal=menu title="Elfos" actions/>
        <PromptDialog
            modal=prompt
            title="Renomear deck"
            initial="Elfos"
            placeholder="Nome do deck"
            on_confirm=move |name: String| result.set(format!("nome: {name}"))
        />
        <ConfirmDialog
            modal=confirm
            title="Excluir o deck?"
            message="As cartas do deck saem junto. A coleção não muda."
            confirm_label="Excluir"
            destructive=true
            on_confirm=move |()| result.set("excluiu".to_owned())
        />
        <Dialog modal=sheet title="Caixa" placement=Placement::Sheet>
            <p class="dialog-message">"Sobe no celular e fica no meio a partir de 768 px."</p>
            <A href="/colecao">"Link para a coleção"</A>
            <Button on_click=move || confirm.open()>"Outra por cima"</Button>
        </Dialog>
    }
}

/// Casos que já deram defeito.
#[component]
fn EdgeCases() -> impl IntoView {
    let late = Modal::new();
    let long = Modal::new();
    let again = Modal::new();
    let tries = RwSignal::new(0);
    let ask_again = move |_: String| {
        tries.update(|tries| *tries += 1);
        if tries.get_untracked() % 2 == 1 {
            again.open();
        }
    };
    let has_owner = RwSignal::new(true);
    let open_late = move || set_timeout(move || late.open(), Duration::from_millis(400));
    view! {
        <div class="showcase-row">
            <Button on_click=open_late>"Abrir atrasada"</Button>
            <Button on_click=move || long.open()>"Nome longo"</Button>
            <Button on_click=move || again.open()>"Pedir duas vezes"</Button>
            {move || has_owner.get().then(|| view! { <Owner has_owner/> })}
        </div>
        <PromptDialog
            modal=again
            title=Signal::derive(move || format!("Tentativa {}", tries.get() + 1))
            on_confirm=ask_again
        />
        <Dialog modal=late title="Atrasada">
            <p>"Aberta depois de 400 ms."</p>
        </Dialog>
        <ConfirmDialog
            modal=long
            title="Donaudampfschifffahrtselektrizitätenhauptbetriebswerkbauunterbeamtengesellschaft"
            message="https://exemplo.com/um-endereço-muito-longo-sem-nenhum-espaço-para-quebrar-a-linha"
            confirm_label="Excluir"
            on_confirm=|()| {}
        />
    }
}

/// Sai da página com a própria janela aberta.
#[component]
fn Owner(has_owner: RwSignal<bool>) -> impl IntoView {
    let modal = Modal::new();
    view! {
        <Button on_click=move || modal.open()>"Dona some"</Button>
        <Dialog modal title="Dona some">
            <Button on_click=move || has_owner.set(false)>"Sumir"</Button>
        </Dialog>
    }
}
