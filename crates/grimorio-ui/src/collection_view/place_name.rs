//! O campo do nome de um local, novo ou outro. Vem no pedaço de mudar a coleção.

use grimorio_core::{collection::Location, storage::StoreError};
use leptos::{ev, html, prelude::*};

use super::place_work::{Ask, Told, Wish, Work, trouble_line};
use crate::{
    Notices,
    collection_list::describe,
    parts::{Button, ButtonKind},
};

/// De quem é o nome.
fn owner(other: &Location) -> String {
    let (name, inside) = (&other.name, describe(other.totals));
    format!("Já existe um local com este nome: \"{name}\" ({inside}).")
}

/// A janela só fecha quando o banco aceita: o que se digitou não se perde.
pub(super) fn name_form(work: Work, renamed: Option<&Location>) -> AnyView {
    let access = expect_context::<Notices>().access;
    let confirm = if renamed.is_some() {
        "Salvar"
    } else {
        work.create
    };
    // O local, com o nome que a pessoa vê.
    let seen = renamed
        .as_ref()
        .map(|old| (old.id.clone(), old.name.clone()));
    let seen = StoredValue::new(seen);
    let value = RwSignal::new(renamed.map_or_default(|old| old.name.clone()));
    let is_saving = RwSignal::new(false);
    let trouble = RwSignal::new(String::new());
    let field = NodeRef::<html::Input>::new();
    let focus = move || {
        if let Some(field) = field.get_untracked() {
            let _ = field.focus();
        }
    };
    // O `autofocus` só vale para a janela que abre, e o campo pode chegar depois dela.
    Effect::new(move || {
        field.track();
        focus();
    });
    let taken = move |other: Option<&Location>| {
        let unknown = || access.explain(&StoreError::NameTaken);
        trouble.set(other.map_or_else(unknown, owner));
        focus();
    };
    let told = Callback::new(move |told| {
        is_saving.set(false);
        match told {
            Told::Done(born) => work.done.run(born),
            Told::Taken(other) => taken(other.as_ref()),
            Told::Failed(text) => trouble.set(text),
            Told::Changed => {
                let id = seen.get_value().map(|(id, _)| id);
                let Some(now) = id.and_then(|id| work.find(&id)) else {
                    return false;
                };
                let name = &now.name;
                trouble.set(format!(
                    "Este local agora se chama \"{name}\". Confira e salve de novo."
                ));
                seen.set_value(Some((now.id, now.name)));
                focus();
            }
        }
        true
    });
    let submit = move |event: ev::SubmitEvent| {
        event.prevent_default();
        let name = value.get_untracked().trim().to_owned();
        if name.is_empty() || is_saving.get_untracked() {
            return;
        }
        trouble.set(String::new());
        is_saving.set(true);
        access.revive();
        let wish = match seen.get_value() {
            Some((id, seen)) => Wish::Rename(id, seen, name),
            None => Wish::Create(name),
        };
        Ask { wish, work, told }.send();
    };
    view! {
        <form class="place-form" on:submit=submit>
            <input
                node_ref=field
                class="field"
                type="text"
                placeholder="Ex.: Fichário azul"
                aria-label="Nome do local"
                aria-invalid=move || (!trouble.read().is_empty()).to_string()
                aria-describedby="place-trouble"
                autocomplete="off"
                readonly=is_saving
                bind:value=value
                on:input=move |_| trouble.set(String::new())
            />
            {trouble_line(trouble)}
            <div class="dialog-buttons">
                <Button kind=ButtonKind::Ghost on_click=move || work.modal.close()>
                    "Cancelar"
                </Button>
                // Enquanto grava ele continua com o foco: `disabled` o tiraria.
                <button
                    type="submit"
                    class="button primary"
                    disabled=move || value.read().trim().is_empty()
                    aria-disabled=move || is_saving.get().to_string()
                >
                    {move || if is_saving.get() { "Gravando…" } else { confirm }}
                </button>
            </div>
        </form>
    }
    .into_any()
}
