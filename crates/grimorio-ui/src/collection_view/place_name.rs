//! O nome de um local, novo ou outro: o campo, e o que se pede ao banco. Vem no pedaço de mudar
//! a coleção. A fila não vem: `Naming` traz por onde pedir.

use std::{collections::HashSet, sync::Arc};

use grimorio_core::{
    collection::{Location, LocationId, Shelves},
    storage::StoreError,
    text::normalize_name,
};
use leptos::{ev, html, prelude::*};

use super::{
    Found,
    change::{Bank, Errand},
    ready,
};
use crate::{
    Notices,
    collection_list::describe,
    failure::{Retry, can_retry, is_unsure},
    modal::Modal,
    parts::{Button, ButtonKind},
};

/// O que o campo precisa da tela.
#[derive(Clone)]
pub(crate) struct Naming {
    pub(super) shelves: RwSignal<Found<Shelves>>,
    /// `None` num local novo.
    pub(super) renamed: Option<Location>,
    pub(super) modal: Modal,
    /// Põe na fila da página.
    pub(super) push: fn(Errand),
    pub(super) done: Callback<Location>,
}

/// O nome que se quer, e de que local.
#[derive(Clone)]
struct Wish {
    id: Option<LocationId>,
    name: String,
}

/// Como acabou, para quem pediu.
#[derive(Clone)]
enum Told {
    Done(Location),
    /// O nome já é deste. Sem ele, o banco não disse de quem.
    Taken(Option<Location>),
    Failed(String),
}

impl Wish {
    fn title(&self) -> &'static str {
        if self.id.is_some() {
            "Não consegui renomear o local"
        } else {
            "Não consegui criar o local"
        }
    }

    /// O que ela muda, para a falha de um pedido velho não ser repetida por cima.
    fn targets(&self) -> Arc<HashSet<String>> {
        let target = self.id.as_ref().map(|id| id.0.clone());
        let target = target.unwrap_or_else(|| normalize_name(&self.name));
        Arc::new(HashSet::from([target]))
    }

    /// Como acabou, pelos locais que o banco tem agora. `None` se não entrou. `known` são os que a
    /// tela conhecia antes de pedir.
    fn landed(&self, known: &HashSet<LocationId>, now: &Shelves) -> Option<Told> {
        let same = named(now, &self.name, self.id.as_ref()).cloned();
        let Some(id) = &self.id else {
            let found = same?;
            let is_old = known.contains(&found.id);
            return Some(if is_old {
                Told::Taken(Some(found))
            } else {
                Told::Done(found)
            });
        };
        if same.is_some() {
            return Some(Told::Taken(same));
        }
        let mut locations = now.locations.iter();
        let found = locations.find(|location| location.id == *id && location.name == self.name);
        found.cloned().map(Told::Done)
    }
}

/// O local com este nome, como o banco compara: sem acento nem caixa. `but` não conta.
fn named<'a>(shelves: &'a Shelves, name: &str, but: Option<&LocationId>) -> Option<&'a Location> {
    let name = normalize_name(name);
    let mut locations = shelves.locations.iter();
    locations.find(|location| Some(&location.id) != but && normalize_name(&location.name) == name)
}

/// Um pedido de nome, até o fim.
#[derive(Clone)]
struct Ask {
    wish: Wish,
    shelves: RwSignal<Found<Shelves>>,
    push: fn(Errand),
    /// Diz se quem pediu ainda está na tela e mostrou como acabou.
    told: Callback<Told, bool>,
}

impl Ask {
    fn send(self) {
        let push = self.push;
        push(Errand {
            targets: self.wish.targets(),
            run: Box::new(move |bank| Box::pin(self.run(bank))),
        });
    }

    async fn run(self, bank: Bank) {
        let known: HashSet<LocationId> = {
            let shelves = self.shelves.try_get_untracked();
            let shelves = shelves.as_ref().and_then(ready);
            let locations = shelves.iter().flat_map(|shelves| &shelves.locations);
            locations.map(|location| location.id.clone()).collect()
        };
        let Wish { id, name } = self.wish.clone();
        let is_new = id.is_none();
        let reply = match id {
            Some(id) => bank.store.rename_location(id, name).await,
            None => bank.store.create_location(name).await,
        };
        let error = match reply {
            // O banco devolve o que já tinha este nome.
            Ok(found) if is_new && known.contains(&found.id) => {
                let _ = self.told.try_run(Told::Taken(Some(found)));
                return;
            }
            Ok(location) => {
                self.show(&bank, |shelves| {
                    let mut locations = shelves.locations.iter_mut();
                    match locations.find(|old| old.id == location.id) {
                        Some(old) => *old = location.clone(),
                        None => shelves.locations.push(location.clone()),
                    }
                });
                let _ = self.told.try_run(Told::Done(location));
                return;
            }
            Err(error) => error,
        };
        // Sem resposta que valha, ou com o nome de outro, quem diz são os locais de agora.
        let is_asked = is_unsure(&error) || error == StoreError::NameTaken;
        let now = if is_asked {
            bank.store.shelves().await.ok()
        } else {
            None
        };
        let landed = now.as_ref().and_then(|now| self.wish.landed(&known, now));
        let is_known = now.is_some() || !is_unsure(&error);
        if let Some(now) = now {
            self.show(&bank, |shelves| *shelves = now);
        }
        let has_landed = matches!(landed, Some(Told::Done(_)));
        let told = landed.unwrap_or_else(|| {
            if error == StoreError::NameTaken {
                return Told::Taken(None);
            }
            Told::Failed(bank.notices.failure.why(&error, is_known))
        });
        if self.told.try_run(told) == Some(true) || has_landed {
            return;
        }
        // Quem pediu já saiu.
        let Notices {
            failure, access, ..
        } = bank.notices;
        let (title, name) = (self.wish.title(), self.wish.name.clone());
        let targets = self.wish.targets();
        // Repetir não faz duas vezes: o nome é o mesmo.
        let retry: Retry = Arc::new(move || {
            access.revive();
            self.clone().send();
        });
        let retry = can_retry(&error).then_some(retry);
        failure.tell(title, name, targets, (&error, is_known), retry, None);
    }

    /// Muda os locais na tela de quem pediu. Se ela já saiu, a de agora lê de novo.
    fn show(&self, bank: &Bank, change: impl FnOnce(&mut Shelves)) {
        let shown = self.shelves.try_update(|found| {
            if let Found::Ready(shelves, _) = found {
                change(Arc::make_mut(shelves));
            }
        });
        if shown.is_none() {
            bank.changes.again.update(|again| *again += 1);
        }
    }
}

/// De quem é o nome.
fn owner(other: &Location) -> String {
    let (name, inside) = (&other.name, describe(other.totals));
    format!("Já existe um local com este nome: \"{name}\" ({inside}).")
}

/// O campo do nome. A janela só fecha quando o banco aceita: o que se digitou não se perde.
pub(crate) fn name_form(naming: Naming) -> AnyView {
    let Naming {
        shelves,
        renamed,
        modal,
        push,
        done,
    } = naming;
    let access = expect_context::<Notices>().access;
    let confirm = if renamed.is_some() { "Salvar" } else { "Criar" };
    let value = RwSignal::new(renamed.as_ref().map_or_default(|old| old.name.clone()));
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
            Told::Done(location) => done.run(location),
            Told::Taken(other) => taken(other.as_ref()),
            Told::Failed(text) => trouble.set(text),
        }
        true
    });
    let submit = move |event: ev::SubmitEvent| {
        event.prevent_default();
        let name = value.get_untracked().trim().to_owned();
        if name.is_empty() || is_saving.get_untracked() {
            return;
        }
        let id = renamed.as_ref().map(|old| old.id.clone());
        let known = ready(&shelves.read_untracked()).cloned();
        let other = known.and_then(|known| named(&known, &name, id.as_ref()).cloned());
        if other.is_some() {
            taken(other.as_ref());
            return;
        }
        if let Some(old) = renamed.as_ref().filter(|old| old.name == name) {
            done.run(old.clone());
            return;
        }
        trouble.set(String::new());
        is_saving.set(true);
        access.revive();
        Ask {
            wish: Wish { id, name },
            shelves,
            push,
            told,
        }
        .send();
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
            <p id="place-trouble" class="place-trouble" role="alert">
                {trouble}
            </p>
            <div class="dialog-buttons">
                <Button kind=ButtonKind::Ghost on_click=move || modal.close()>
                    "Cancelar"
                </Button>
                <button
                    type="submit"
                    class="button primary"
                    disabled=move || is_saving.get() || value.read().trim().is_empty()
                >
                    {move || if is_saving.get() { "Gravando…" } else { confirm }}
                </button>
            </div>
        </form>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use grimorio_core::collection::{Location, LocationId, Shelves, Totals};

    use super::{Told, Wish, named};

    fn id(id: &str) -> LocationId {
        LocationId(id.to_owned())
    }

    fn shelves(locations: &[(&str, &str)]) -> Shelves {
        let location = |(key, name): &(&str, &str)| Location {
            id: id(key),
            name: (*name).to_owned(),
            cover: None,
            priciest: None,
            totals: Totals::default(),
        };
        Shelves {
            locations: locations.iter().map(location).collect(),
            ..Shelves::default()
        }
    }

    #[test]
    fn the_name_is_compared_as_the_bank_does() {
        let shelves = shelves(&[("a", "Fichário"), ("b", "Caixa")]);
        let find = |name, but: Option<&LocationId>| named(&shelves, name, but).map(|it| &*it.id.0);
        assert_eq!(find("FICHARIO", None), Some("a"));
        assert_eq!(find("fichario", Some(&id("a"))), None);
        assert_eq!(find("Pasta", None), None);
    }

    #[test]
    fn the_locations_of_now_tell_how_it_ended() {
        let known = HashSet::from([id("a"), id("b")]);
        let now = shelves(&[("a", "Um"), ("b", "Dois"), ("c", "Novo")]);
        let ended = |of: Option<&str>, name: &str| {
            let wish = Wish {
                id: of.map(id),
                name: name.to_owned(),
            };
            match wish.landed(&known, &now) {
                Some(Told::Done(location)) => format!("feito em {}", location.id.0),
                Some(Told::Taken(Some(location))) => format!("é de {}", location.id.0),
                Some(_) => "outro".to_owned(),
                None => "não entrou".to_owned(),
            }
        };
        assert_eq!(ended(None, "novo"), "feito em c");
        assert_eq!(ended(None, "um"), "é de a");
        assert_eq!(ended(None, "Pasta"), "não entrou");
        assert_eq!(ended(Some("a"), "Um"), "feito em a");
        assert_eq!(ended(Some("a"), "dois"), "é de b");
        assert_eq!(ended(Some("a"), "Três"), "não entrou");
    }
}
