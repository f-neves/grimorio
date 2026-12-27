//! O que vale para as próximas cartas da leva: para onde vão, em que estado e o que a pessoa
//! garante sobre a pilha.

use grimorio_core::{
    csv::{CardCondition, CardFinish},
    storage::StoreError,
};
use leptos::{prelude::*, task::spawn_local};

use super::{
    Defaults,
    batch::Batch,
    view::{Desk, LANGS, finish_name, lang_name},
};
use crate::{
    add_card::{CONDITIONS, picker},
    parts::{Button, ButtonKind},
    shell::ScreenHeader,
};

const FINISHES: [(Option<CardFinish>, &str); 3] = [
    (Some(CardFinish::Nonfoil), "Comuns"),
    (Some(CardFinish::Foil), "Foil"),
    (None, "Misturadas: pergunto em cada uma"),
];

/// "Sem promos · Caixa A · comum · NM". O que muda a leitura vem primeiro.
pub(super) fn summary(desk: Desk) -> String {
    let batch = desk.batch.read();
    let defaults = batch.defaults();
    let place = if batch.is_place_lost() {
        "local excluído".to_owned()
    } else {
        match &defaults.location {
            None => "sem local".to_owned(),
            Some(id) => {
                let places = desk.places.read();
                let known = places.as_ref().and_then(|places| places.as_ref().ok());
                let known = known.and_then(|places| places.iter().find(|(one, _)| one == id));
                known.map_or_else(|| "num local".to_owned(), |(_, name)| name.clone())
            }
        }
    };
    let set = defaults.set.as_ref();
    let parts = [
        defaults.no_promos.then(|| "sem promos".to_owned()),
        set.map(|set| format!("só {}", set.to_uppercase())),
        Some(place),
        Some(
            defaults
                .finish
                .map_or("comum ou foil", finish_name)
                .to_owned(),
        ),
        Some(defaults.condition.code().to_owned()),
        (defaults.lang != "en").then(|| lang_name(&defaults.lang).to_owned()),
        defaults.proxy.then(|| "proxies".to_owned()),
    ];
    let parts: Vec<_> = parts.into_iter().flatten().collect();
    parts.join(" · ")
}

/// O código da edição travada: `None` é nenhuma. O erro é a frase.
fn read_set(typed: &str) -> Result<Option<String>, &'static str> {
    let code = typed.trim().to_lowercase();
    if code.is_empty() {
        return Ok(None);
    }
    let is_code = (2..=6).contains(&code.len()) && code.chars().all(|c| c.is_ascii_alphanumeric());
    if is_code {
        Ok(Some(code))
    } else {
        Err("O código da edição tem de 2 a 6 letras e números, como MH2.")
    }
}

/// Uma lista em que se escolhe um dos valores.
fn choose<T: Clone + PartialEq + Send + Sync + 'static>(
    label: &'static str,
    options: Vec<(T, String)>,
    get: impl Fn(&Defaults) -> T + Send + Sync + 'static,
    set: impl Fn(&mut Defaults, T) + Send + Sync + 'static,
    draft: RwSignal<Defaults>,
) -> AnyView {
    let (values, labels): (Vec<_>, Vec<_>) = options.into_iter().unzip();
    let values = StoredValue::new(values);
    let picked = Signal::derive(move || {
        let now = get(&draft.read());
        values.with_value(|values| {
            values
                .iter()
                .position(|one| *one == now)
                .unwrap_or_default()
        })
    });
    let pick = Callback::new(move |at: usize| {
        if let Some(value) = values.with_value(|values| values.get(at).cloned()) {
            draft.update(|draft| set(draft, value));
        }
    });
    picker(label, Signal::stored(labels), picked, pick)
}

fn tick(
    label: &'static str,
    get: fn(&Defaults) -> bool,
    set: fn(&mut Defaults, bool),
    draft: RwSignal<Defaults>,
) -> impl IntoView {
    view! {
        <label class="backup-choice">
            <input
                type="checkbox"
                prop:checked=move || get(&draft.read())
                on:change:target=move |event| {
                    let is_on = event.target().checked();
                    draft.update(|draft| set(draft, is_on));
                }
            />
            {label}
        </label>
    }
}

/// O local, quando a lista deles chega.
fn place(desk: Desk, draft: RwSignal<Defaults>) -> impl IntoView {
    move || match &*desk.places.read() {
        None => view! { <p>"Lendo os locais…"</p> }.into_any(),
        Some(Err(error)) => {
            let text = desk.access.explain(error);
            view! {
                <p>{format!("Não consegui ler os locais. {text}")}</p>
                <Button kind=ButtonKind::Outline on_click=move || desk.load_places()>
                    "Ler os locais de novo"
                </Button>
            }
            .into_any()
        }
        Some(Ok(places)) => {
            let known = draft.with_untracked(|draft| {
                let mut ids = places.iter().map(|(id, _)| Some(id));
                draft.location.is_none() || ids.any(|id| id == draft.location.as_ref())
            });
            if !known {
                draft.update(|draft| draft.location = None);
            }
            let is_lost = !known || desk.batch.read_untracked().is_place_lost();
            let mut options = vec![(None, "Sem local".to_owned())];
            let places = places.iter().cloned();
            options.extend(places.map(|(id, name)| (Some(id), name)));
            let set = |draft: &mut Defaults, id| draft.location = id;
            let get = |draft: &Defaults| draft.location.clone();
            view! {
                {is_lost
                    .then(|| {
                        view! { <p>"O local desta leva foi excluído. Escolha para onde ela vai."</p> }
                    })}
                {choose("Local", options, get, set, draft)}
            }
            .into_any()
        }
    }
}

/// Guarda os padrões, e fecha se o banco aceitar.
fn save(desk: Desk, defaults: Defaults, trouble: RwSignal<Option<StoreError>>) {
    trouble.set(None);
    desk.is_saving_terms.set(true);
    let id = desk.batch.with_untracked(|batch| batch.id().to_owned());
    let keeper = desk.keeper();
    let answer = keeper.set_defaults(id.clone(), defaults.clone());
    spawn_local(async move {
        let (mut id, mut answer) = (id, answer.await);
        if matches!(answer, Err(StoreError::Invalid(_))) {
            // A leva terminou sem a tela saber: eles valem para a seguinte.
            let _ = desk.batch.try_update(Batch::found_over);
            if desk.renew(&keeper).await {
                id = desk.batch.with_untracked(|batch| batch.id().to_owned());
                answer = keeper.set_defaults(id.clone(), defaults.clone()).await;
            }
        }
        // A leva vale mesmo com a tela fechada.
        let freed = match &answer {
            Ok(()) => desk
                .batch
                .try_update(|batch| {
                    // A que terminou nesse meio-tempo já não tem o que mudar.
                    let is_same = batch.id() == id;
                    is_same.then(|| batch.set_defaults(&defaults))
                })
                .flatten()
                .unwrap_or_default(),
            Err(_) => Vec::new(),
        };
        for no in freed {
            desk.save(no);
        }
        if desk.is_saving_terms.try_set(false).is_some() {
            return;
        }
        match answer {
            Ok(()) => desk.terms.close(),
            Err(error) => {
                if error == StoreError::NotFound {
                    // O local foi excluído agora mesmo.
                    desk.load_places();
                }
                let _ = trouble.try_set(Some(error));
            }
        }
    });
}

pub(super) fn terms(desk: Desk) -> AnyView {
    let now = desk.batch.with_untracked(|batch| batch.defaults().clone());
    let set = RwSignal::new(now.set.as_deref().unwrap_or_default().to_uppercase());
    let draft = RwSignal::new(now);
    let trouble = RwSignal::new(None::<StoreError>);
    let wrong = Memo::new(move |_| read_set(&set.read()).err());
    let is_saving = desk.is_saving_terms;
    let said = move || {
        if is_saving.get() {
            return "Gravando…".to_owned();
        }
        match (&*trouble.read(), wrong.get()) {
            (_, Some(wrong)) => wrong.to_owned(),
            (Some(StoreError::NotFound), _) => {
                "Não gravei: esse local acabou de ser excluído. Escolha outro.".to_owned()
            }
            (Some(error), _) => format!("Não gravei. {}", desk.access.explain(error)),
            (None, None) => {
                "Vale para as próximas cartas. As que entraram ficam como estão.".to_owned()
            }
        }
    };
    let on_save = move || {
        if is_saving.get_untracked() {
            return;
        }
        if let Ok(set) = set.with_untracked(|set| read_set(set)) {
            let defaults = Defaults {
                set,
                ..draft.get_untracked()
            };
            save(desk, defaults, trouble);
        }
    };
    let conditions = CONDITIONS.map(|(one, label): (CardCondition, _)| (one, label.to_owned()));
    let finishes = FINISHES.map(|(one, label)| (one, label.to_owned()));
    let langs = LANGS.map(|(code, name)| (code.to_owned(), name.to_owned()));
    view! {
        <ScreenHeader title="Esta leva" parent="/menus"/>
        <div class="scan-list scan-terms">
            <p class="unseen scan-title" tabindex="-1">
                "Esta leva"
            </p>
            {place(desk, draft)}
            {choose("Condição", conditions.into(), |now| now.condition, |now, to| now.condition = to, draft)}
            {choose("Acabamento", finishes.into(), |now| now.finish, |now, to| now.finish = to, draft)}
            {choose(
                "Idioma, quando não dá para ler na carta",
                langs.into(),
                |now| now.lang.clone(),
                |now, to| now.lang = to,
                draft,
            )}
            {tick("São proxies", |now| now.proxy, |now, to| now.proxy = to, draft)}
            {tick(
                "Nenhuma é promocional nem reimpressão marcada",
                |now| now.no_promos,
                |now, to| now.no_promos = to,
                draft,
            )}
            <p class="scan-place">
                "Ligue só se nenhuma tem carimbo na figura, data ou nome de evento, nem um pequeno sinal branco no canto de baixo, à esquerda. Eu pergunto menos. Se uma passar, entra com a edição errada."
            </p>
            <label class="field-label">
                <span>"Ler só uma edição, pelo código. Vazio lê todas"</span>
                <input
                    class="field"
                    type="text"
                    placeholder="MH2"
                    autocomplete="off"
                    autocapitalize="characters"
                    spellcheck="false"
                    aria-invalid=move || wrong.read().is_some().to_string()
                    prop:value=set
                    on:input:target=move |event| set.set(event.target().value())
                />
            </label>
        </div>
        <div class="scan-foot">
            <p role="status">{said}</p>
            <button
                type="button"
                class="button primary"
                aria-disabled=move || (is_saving.get() || wrong.read().is_some()).to_string()
                on:click=move |_| on_save()
            >
                "Gravar"
            </button>
        </div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use super::read_set;

    #[test]
    fn the_locked_set_is_a_code_or_nothing() {
        assert_eq!(read_set("  "), Ok(None));
        assert_eq!(read_set(" MH2 "), Ok(Some("mh2".to_owned())));
        assert!(read_set("Modern Horizons").is_err());
        assert!(read_set("é2").is_err());
    }
}
