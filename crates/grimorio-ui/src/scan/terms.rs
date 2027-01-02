//! O que vale para as próximas cartas da leva: para onde vão, em que estado e o que a pessoa
//! diz da pilha.

use grimorio_core::{
    csv::{CardCondition, CardFinish},
    storage::StoreError,
};
use leptos::{prelude::*, task::spawn_local};

use super::{
    Defaults,
    batch::Batch,
    images::images,
    send::sending,
    view::{Desk, LANGS, finish_name, header, lang_name},
};
use crate::{
    add_card::{CONDITIONS, picker},
    failure::is_unsure,
    parts::{Button, ButtonKind},
};

/// O acabamento, e se é o automático.
const FINISHES: [((Option<CardFinish>, bool), &str); 4] = [
    ((None, true), "Automático: pergunto só na dúvida"),
    ((Some(CardFinish::Nonfoil), false), "Comuns"),
    ((Some(CardFinish::Foil), false), "Foil"),
    ((None, false), "Misturadas: pergunto em cada uma"),
];

/// "Só MH2 · Caixa A · comum · NM". O que muda a leitura vem primeiro.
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
        set.map(|set| format!("só {}", set.to_uppercase())),
        Some(place),
        Some(
            match defaults.finish {
                Some(finish) => finish_name(finish),
                None if defaults.is_finish_auto => "foil automática",
                None => "comum ou foil",
            }
            .to_owned(),
        ),
        Some(defaults.condition.code().to_owned()),
        defaults
            .lang
            .as_deref()
            .map(|lang| lang_name(lang).to_owned()),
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
    let Some(id) = desk.batch.try_update(Batch::begin_defaults).flatten() else {
        return;
    };
    let stores = desk.stores();
    let answer = stores.batches.set_defaults(id.clone(), defaults.clone());
    spawn_local(async move {
        let answer = answer.await.map(|_| ());
        // A leva vale mesmo com a tela fechada.
        let batch = desk.batch;
        batch.try_update(|batch| batch.answered_defaults(&id, &defaults, &answer));
        desk.send(&stores);
        if answer == Err(StoreError::NotFound) {
            // O local foi excluído agora mesmo.
            desk.load_places();
        }
        // Se os padrões fecharam e abriram de novo, a resposta não é destes.
        let is_saved = answer.is_ok();
        let is_here = trouble.try_set(answer.err()).is_none();
        if is_here && is_saved {
            desk.terms.close();
        }
    });
}

pub(super) fn terms(desk: Desk) -> AnyView {
    let now = desk.batch.with_untracked(|batch| batch.defaults().clone());
    let set = RwSignal::new(now.set.as_deref().unwrap_or_default().to_uppercase());
    let draft = RwSignal::new(now);
    let trouble = RwSignal::new(None::<StoreError>);
    let is_sending = Memo::new(move |_| desk.sending.mode.is_open());
    // O que se mudou aqui e ainda não se gravou espera a volta do envio.
    let inside = move || {
        if is_sending.get() {
            sending(desk)
        } else {
            form(desk, set, draft, trouble)
        }
    };
    inside.into_any()
}

fn form(
    desk: Desk,
    set: RwSignal<String>,
    draft: RwSignal<Defaults>,
    trouble: RwSignal<Option<StoreError>>,
) -> AnyView {
    let wrong = Memo::new(move |_| read_set(&set.read()).err());
    let is_saving = Memo::new(move |_| desk.batch.read().is_saving_defaults());
    // Até se reler a leva, não se sabe o que o banco tem.
    let is_unsure_of = Memo::new(move |_| desk.batch.read().is_unsure_of_defaults());
    let is_busy = move || is_saving.get() || is_unsure_of.get();
    let unsure = "Não sei se gravei. Volte e veja na faixa o que ficou valendo.";
    let said = move || {
        if is_saving.get() {
            return "Gravando…".to_owned();
        }
        match (&*trouble.read(), wrong.get()) {
            (_, Some(wrong)) => wrong.to_owned(),
            (Some(StoreError::NotFound), _) => {
                "Não gravei: esse local acabou de ser excluído. Escolha outro.".to_owned()
            }
            (Some(error), _) if is_unsure(error) => unsure.to_owned(),
            (None, _) if is_unsure_of.get() => unsure.to_owned(),
            (Some(error), _) => format!("Não gravei. {}", desk.access.explain(error)),
            (None, None) => {
                "Vale para as próximas cartas. As que entraram ficam como estão.".to_owned()
            }
        }
    };
    let on_save = move || {
        if untrack(is_busy) {
            return;
        }
        if let Ok(set) = set.with_untracked(|set| read_set(set)) {
            let defaults = Defaults {
                set,
                // Uma leva antiga pode tê-la ligada.
                no_promos: false,
                ..draft.get_untracked()
            };
            save(desk, defaults, trouble);
        }
    };
    let conditions = CONDITIONS.map(|(one, label): (CardCondition, _)| (one, label.to_owned()));
    let finishes = FINISHES.map(|(one, label)| (one, label.to_owned()));
    let langs = LANGS.map(|(code, name)| (Some(code.to_owned()), name.to_owned()));
    let langs = [(None, "Misturadas: pergunto em cada uma".to_owned())]
        .into_iter()
        .chain(langs)
        .collect();
    view! {
        {header("Esta leva")}
        <div class="scan-list scan-terms">
            <p class="unseen scan-title" tabindex="-1">
                "Esta leva"
            </p>
            {place(desk, draft)}
            {choose("Condição", conditions.into(), |now| now.condition, |now, to| now.condition = to, draft)}
            {choose(
                "Acabamento",
                finishes.into(),
                |now| (now.finish, now.is_finish_auto && now.finish.is_none()),
                |now, to| (now.finish, now.is_finish_auto) = to,
                draft,
            )}
            {choose(
                "Idioma, quando não dá para ler na carta",
                langs,
                |now| now.lang.clone(),
                |now, to| now.lang = to,
                draft,
            )}
            {tick("São proxies", |now| now.proxy, |now, to| now.proxy = to, draft)}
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
            {images(desk)}
        </div>
        <div class="scan-foot">
            <p role="status">{said}</p>
            <button
                type="button"
                class="button primary"
                aria-disabled=move || (is_busy() || wrong.read().is_some()).to_string()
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
