//! O que muda os locais, no pedaço de mudar a coleção: o que se pede ao banco, o menu de um local
//! e a exclusão. A fila não vem: `Work` traz por onde pedir.

use std::{collections::HashSet, sync::Arc};

use grimorio_core::{
    collection::{Location, LocationId, Shelves, Totals},
    storage::StoreError,
    text::normalize_name,
};
use leptos::{html, prelude::*, wasm_bindgen::JsCast, web_sys};

use super::{
    Found,
    change::{Bank, Errand},
    place_name::name_form,
    place_order::order_form,
    ready,
};
use crate::{
    Notices,
    collection_list::counted,
    failure::{Retry, can_retry, is_unsure},
    icons,
    modal::Modal,
    parts::{Button, ButtonKind, Icon},
};

/// O que a janela faz, e com que local.
#[derive(Clone)]
pub(super) enum Task {
    Create,
    Menu(LocationId),
    Rename(LocationId),
    /// A ordem é de todos: este é o do menu de onde se veio.
    Order(LocationId),
    Delete(LocationId),
}

impl Task {
    pub(super) fn of(&self) -> Option<&LocationId> {
        match self {
            Self::Create => None,
            Self::Menu(id) | Self::Rename(id) | Self::Order(id) | Self::Delete(id) => Some(id),
        }
    }
}

/// O que o pedaço precisa da tela.
#[derive(Clone, Copy)]
pub(crate) struct Work {
    pub(super) shelves: RwSignal<Found<Shelves>>,
    pub(super) task: RwSignal<Task>,
    pub(super) modal: Modal,
    /// O que está escrito no botão que cria.
    pub(super) create: &'static str,
    /// Põe na fila da página.
    pub(super) push: fn(Errand),
    /// Deu certo: fecha a janela. Leva o local que nasceu.
    pub(super) done: Callback<Option<Location>>,
}

impl Work {
    /// Os locais que a tela conhece agora.
    pub(super) fn locations(self) -> Vec<Location> {
        let shelves = self.shelves.try_get_untracked();
        let shelves = shelves.as_ref().and_then(ready);
        shelves.map_or_default(|shelves| shelves.locations.clone())
    }

    pub(super) fn find(self, id: &LocationId) -> Option<Location> {
        let mut locations = self.locations().into_iter();
        locations.find(|location| location.id == *id)
    }
}

/// O que se quer mudar.
#[derive(Clone)]
pub(super) enum Wish {
    Create(String),
    Rename(LocationId, String),
    /// O local, com as contas que a pessoa viu.
    Delete(Location),
    /// Os locais que a pessoa viu, e a ordem que ela quer.
    Order(Names, Vec<LocationId>),
}

pub(super) type Names = Vec<(LocationId, String)>;

pub(super) fn names(locations: &[Location]) -> Names {
    let locations = locations.iter();
    let names = locations.map(|location| (location.id.clone(), location.name.clone()));
    names.collect()
}

/// Os citados no começo, nesta ordem, como o banco faz. `sort_by_key` pesaria 4 KB por tipo.
pub(super) fn arranged<T>(all: Vec<T>, ids: &[LocationId], id_of: fn(&T) -> &LocationId) -> Vec<T> {
    let mut rest = all;
    let mut arranged = Vec::with_capacity(rest.len());
    for id in ids {
        if let Some(at) = rest.iter().position(|one| id_of(one) == id) {
            arranged.push(rest.remove(at));
        }
    }
    arranged.append(&mut rest);
    arranged
}

/// Como acabou, para quem pediu.
#[derive(Clone)]
pub(super) enum Told {
    /// Com o local que nasceu.
    Done(Option<Location>),
    /// O nome já é deste. Sem ele, o banco não disse de quem.
    Taken(Option<Location>),
    /// Os locais já não são os que a pessoa viu, e nada se pediu.
    Changed,
    Failed(String),
}

impl Wish {
    fn title(&self) -> &'static str {
        match self {
            Self::Create(_) => "Não consegui criar o local",
            Self::Rename(..) => "Não consegui renomear o local",
            Self::Delete(_) => "Não consegui excluir o local",
            Self::Order(..) => "Não consegui ordenar os locais",
        }
    }

    fn name(&self) -> String {
        match self {
            Self::Create(name) | Self::Rename(_, name) => name.clone(),
            Self::Delete(location) => location.name.clone(),
            Self::Order(..) => String::new(),
        }
    }

    /// O que ela muda, para a falha de um pedido velho não ser repetida por cima.
    fn targets(&self) -> Arc<HashSet<String>> {
        let target = match self {
            Self::Create(name) => Some(normalize_name(name)),
            Self::Rename(id, _) => Some(id.0.clone()),
            Self::Delete(location) => Some(location.id.0.clone()),
            Self::Order(..) => None,
        };
        Arc::new(target.into_iter().collect())
    }

    /// O que a pessoa decidiu valia para o que ela viu. É outro agora?
    fn is_stale(&self, now: &Shelves) -> bool {
        match self {
            Self::Delete(seen) => {
                let inside = |totals: Totals| (totals.copies, totals.proxies);
                let mut locations = now.locations.iter();
                let now = locations.find(|location| location.id == seen.id);
                now.is_some_and(|now| {
                    now.name != seen.name || inside(now.totals) != inside(seen.totals)
                })
            }
            Self::Order(seen, _) => names(&now.locations) != *seen,
            _ => false,
        }
    }

    /// Como acabou, pelos locais que o banco tem agora. `None` se não entrou. `known` são os que a
    /// tela conhecia antes de pedir.
    fn landed(&self, known: &HashSet<LocationId>, now: &Shelves) -> Option<Told> {
        let mut locations = now.locations.iter();
        let has_landed = match self {
            Self::Create(name) => {
                let found = named(&now.locations, name, None)?.clone();
                let is_old = known.contains(&found.id);
                return Some(if is_old {
                    Told::Taken(Some(found))
                } else {
                    Told::Done(Some(found))
                });
            }
            Self::Rename(id, name) => {
                if let Some(other) = named(&now.locations, name, Some(id)) {
                    return Some(Told::Taken(Some(other.clone())));
                }
                locations.any(|location| location.id == *id && location.name == *name)
            }
            Self::Delete(gone) => locations.all(|location| location.id != gone.id),
            Self::Order(_, ids) => locations.map(|location| &location.id).eq(ids),
        };
        has_landed.then_some(Told::Done(None))
    }
}

/// O local com este nome, como o banco compara: sem acento nem caixa. `but` não conta.
pub(super) fn named<'a>(
    locations: &'a [Location],
    name: &str,
    but: Option<&LocationId>,
) -> Option<&'a Location> {
    let name = normalize_name(name);
    let mut locations = locations.iter();
    locations.find(|location| Some(&location.id) != but && normalize_name(&location.name) == name)
}

/// O que o banco respondeu: o local, ou todos eles depois da mudança.
enum Written {
    One(Location),
    All(Shelves),
}

/// Um pedido, até o fim.
#[derive(Clone)]
pub(super) struct Ask {
    pub(super) wish: Wish,
    pub(super) work: Work,
    /// Diz se quem pediu ainda está na tela e mostrou como acabou.
    pub(super) told: Callback<Told, bool>,
}

impl Ask {
    pub(super) fn send(self) {
        let push = self.work.push;
        push(Errand {
            targets: self.wish.targets(),
            moves_cards: matches!(self.wish, Wish::Delete(_)),
            run: Box::new(move |bank| Box::pin(self.run(bank))),
        });
    }

    async fn run(self, bank: Bank) {
        let locations = self.work.locations().into_iter();
        let known: HashSet<LocationId> = locations.map(|location| location.id).collect();
        let store = &bank.store;
        // O que foi pedido antes já entrou, e a tela pode ainda não ter lido.
        let mut before = Shelves::default();
        if matches!(self.wish, Wish::Delete(_) | Wish::Order(..)) {
            before = match store.shelves().await {
                Ok(before) => before,
                Err(error) => return self.fail(&bank, &error, true),
            };
            if self.wish.is_stale(&before) {
                self.show(&bank, |shelves| *shelves = before);
                if self.told.try_run(Told::Changed) != Some(true) {
                    let text = "Nada foi mudado: os locais mudaram antes.".to_owned();
                    self.tell(&bank, text, None);
                }
                return;
            }
        }
        let reply = match self.wish.clone() {
            Wish::Create(name) => store.create_location(name).await.map(Written::One),
            Wish::Rename(id, name) => store.rename_location(id, name).await.map(Written::One),
            Wish::Delete(location) => {
                let written = store.delete_location(location.id).await;
                written.map(|written| Written::All(written.shelves))
            }
            Wish::Order(_, ids) => store.reorder_locations(ids.clone()).await.map(|()| {
                before.locations = arranged(before.locations, &ids, |location| &location.id);
                Written::All(before)
            }),
        };
        let error = match reply {
            Ok(Written::One(location)) => {
                let is_new = matches!(self.wish, Wish::Create(_));
                // O banco devolve o que já tinha este nome.
                if is_new && known.contains(&location.id) {
                    let _ = self.told.try_run(Told::Taken(Some(location)));
                    return;
                }
                self.show(&bank, |shelves| {
                    let mut locations = shelves.locations.iter_mut();
                    match locations.find(|old| old.id == location.id) {
                        Some(old) => *old = location.clone(),
                        None => shelves.locations.push(location.clone()),
                    }
                });
                let _ = self.told.try_run(Told::Done(is_new.then_some(location)));
                return;
            }
            Ok(Written::All(now)) => {
                self.show(&bank, |shelves| *shelves = now);
                let _ = self.told.try_run(Told::Done(None));
                return;
            }
            Err(error) => error,
        };
        // Sem resposta que valha, ou com o nome de outro, quem diz são os locais de agora.
        let is_asked = is_unsure(&error) || error == StoreError::NameTaken;
        let now = if is_asked {
            store.shelves().await.ok()
        } else {
            None
        };
        let landed = now.as_ref().and_then(|now| self.wish.landed(&known, now));
        let is_known = now.is_some() || !is_unsure(&error);
        if let Some(now) = now {
            self.show(&bank, |shelves| *shelves = now);
        }
        let landed =
            landed.or_else(|| (error == StoreError::NameTaken).then_some(Told::Taken(None)));
        let has_landed = matches!(landed, Some(Told::Done(_)));
        if landed.is_some_and(|told| self.told.try_run(told) == Some(true)) || has_landed {
            return;
        }
        self.fail(&bank, &error, is_known);
    }

    /// Não deu: diz a quem pediu ou, se já saiu, à página.
    fn fail(self, bank: &Bank, error: &StoreError, is_known: bool) {
        let text = bank.notices.failure.why(error, is_known);
        if self.told.try_run(Told::Failed(text.clone())) == Some(true) {
            return;
        }
        // Repetir o nome não faz duas vezes. A exclusão e a ordem se decidem olhando.
        let is_name = matches!(self.wish, Wish::Create(_) | Wish::Rename(..));
        let access = bank.notices.access;
        let again = self.clone();
        let retry: Retry = Arc::new(move || {
            access.revive();
            again.clone().send();
        });
        let retry = (is_name && can_retry(error)).then_some(retry);
        self.tell(bank, text, retry);
    }

    fn tell(&self, bank: &Bank, text: String, retry: Option<Retry>) {
        let (title, name) = (self.wish.title(), self.wish.name());
        let failure = bank.notices.failure;
        failure.say(title, name, self.wish.targets(), text, retry, None);
    }

    /// Muda os locais na tela de quem pediu. Se ela já saiu, a de agora lê de novo.
    fn show(&self, bank: &Bank, change: impl FnOnce(&mut Shelves)) {
        let shown = self.work.shelves.try_update(|found| {
            if let Found::Ready(shelves, _) = found {
                change(Arc::make_mut(shelves));
            }
        });
        if shown.is_none() {
            bank.changes.again.update(|again| *again += 1);
        }
    }
}

/// O conteúdo da janela. As ações do menu o trocam, na mesma janela.
pub(crate) fn place_work(work: Work) -> AnyView {
    let inside = move || match work.task.get() {
        Task::Create => name_form(work, None),
        Task::Menu(id) => menu(work, &id),
        Task::Order(_) => order_form(work),
        Task::Rename(id) => match work.find(&id) {
            Some(location) => name_form(work, Some(location)),
            None => gone(work),
        },
        Task::Delete(id) => match work.find(&id) {
            Some(location) => delete_form(work, location),
            None => gone(work),
        },
    };
    inside.into_any()
}

/// O local saiu com a janela aberta.
fn gone(work: Work) -> AnyView {
    view! {
        {start("Este local não existe mais.".into_any())}
        <div class="dialog-buttons">
            <Button kind=ButtonKind::Ghost on_click=move || work.modal.close()>
                "Fechar"
            </Button>
        </div>
    }
    .into_any()
}

/// O texto do começo, que recebe o foco: o do botão tocado sai com ele.
pub(super) fn start(text: AnyView) -> AnyView {
    let node = NodeRef::<html::P>::new();
    Effect::new(move || {
        if let Some(node) = node.get() {
            let _ = node.focus();
        }
    });
    view! {
        <p node_ref=node class="dialog-message dialog-start" tabindex="-1">
            {text}
        </p>
    }
    .into_any()
}

/// O que não deu certo. Fica na página também vazio: é assim que o leitor de tela lê o que chega.
pub(super) fn trouble_line(trouble: RwSignal<String>) -> AnyView {
    view! {
        <p id="place-trouble" class="place-trouble" role="alert">
            {trouble}
        </p>
    }
    .into_any()
}

/// "Cancelar", e o botão que grava. Parado, ele continua com o foco: `disabled` o tiraria.
pub(super) fn buttons(
    work: Work,
    class: &'static str,
    label: &'static str,
    is_saving: RwSignal<bool>,
    run: impl Fn() + 'static,
) -> AnyView {
    view! {
        <div class="dialog-buttons">
            <Button kind=ButtonKind::Ghost on_click=move || work.modal.close()>
                "Cancelar"
            </Button>
            <button
                type="button"
                class=class
                aria-disabled=move || is_saving.get().to_string()
                on:click=move |_| {
                    if !is_saving.get_untracked() {
                        run();
                    }
                }
            >
                {move || if is_saving.get() { "Gravando…" } else { label }}
            </button>
        </div>
    }
    .into_any()
}

fn menu(work: Work, id: &LocationId) -> AnyView {
    let first = NodeRef::<html::Div>::new();
    // O pedaço pode chegar depois que a janela abriu.
    Effect::new(move || {
        let button = first.get().and_then(|menu| menu.first_element_child());
        if let Some(button) = button {
            let _ = button.unchecked_into::<web_sys::HtmlElement>().focus();
        }
    });
    let row = |label: &'static str, icon, class, task: Task| {
        view! {
            <button type="button" class=class on:click=move |_| work.task.set(task.clone())>
                <Icon path=icon/>
                <span>{label}</span>
            </button>
        }
        .into_any()
    };
    let mut rows = vec![row(
        "Renomear",
        icons::PENCIL,
        "action",
        Task::Rename(id.clone()),
    )];
    if work.locations().len() > 1 {
        let task = Task::Order(id.clone());
        rows.push(row("Ordenar locais", icons::SORT, "action", task));
    }
    let task = Task::Delete(id.clone());
    rows.push(row(
        "Excluir local",
        icons::TRASH,
        "action destructive",
        task,
    ));
    view! {
        <div node_ref=first class="actions">
            {rows}
        </div>
        <Button kind=ButtonKind::Outline on_click=move || work.modal.close()>
            "Cancelar"
        </Button>
    }
    .into_any()
}

/// O que acontece com as cartas dele.
fn warning(location: &Location) -> String {
    let Location { name, totals, .. } = location;
    let mut inside = Vec::new();
    if totals.copies > 0 {
        inside.push(counted(totals.copies, "carta", "cartas"));
    }
    if totals.proxies > 0 {
        inside.push(counted(totals.proxies, "proxy", "proxies"));
    }
    let inside = match totals.copies + totals.proxies {
        0 => "Ele está vazio.".to_owned(),
        1 => format!("{} fica em \"Sem local\".", inside.concat()),
        _ => format!("{} ficam em \"Sem local\".", inside.join(" e ")),
    };
    format!("Excluir \"{name}\"? {inside} Isto não tem desfazer.")
}

fn delete_form(work: Work, location: Location) -> AnyView {
    let access = expect_context::<Notices>().access;
    let id = StoredValue::new(location.id.clone());
    let seen = RwSignal::new(location);
    let trouble = RwSignal::new(String::new());
    let is_saving = RwSignal::new(false);
    let told = Callback::new(move |told| {
        is_saving.set(false);
        match told {
            Told::Changed => {
                if let Some(now) = work.find(&id.get_value()) {
                    seen.set(now);
                }
                trouble.set("Este local mudou enquanto isso. Confira e toque de novo.".to_owned());
            }
            Told::Failed(text) => trouble.set(text),
            _ => work.done.run(None),
        }
        true
    });
    let run = move || {
        trouble.set(String::new());
        is_saving.set(true);
        access.revive();
        Ask {
            wish: Wish::Delete(seen.get_untracked()),
            work,
            told,
        }
        .send();
    };
    view! {
        {start((move || warning(&seen.read())).into_any())}
        {trouble_line(trouble)}
        {buttons(work, "button danger", "Excluir", is_saving, run)}
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use grimorio_core::collection::{Location, LocationId, Shelves, Totals};

    use super::{Told, Wish, named, names, warning};

    fn id(id: &str) -> LocationId {
        LocationId(id.to_owned())
    }

    fn location(key: &str, name: &str, copies: u64, proxies: u64) -> Location {
        Location {
            id: id(key),
            name: name.to_owned(),
            cover: None,
            priciest: None,
            totals: Totals {
                copies,
                proxies,
                ..Totals::default()
            },
        }
    }

    fn shelves(locations: &[(&str, &str)]) -> Shelves {
        let locations = locations.iter();
        Shelves {
            locations: locations
                .map(|(id, name)| location(id, name, 2, 0))
                .collect(),
            ..Shelves::default()
        }
    }

    #[test]
    fn the_name_is_compared_as_the_bank_does() {
        let shelves = shelves(&[("a", "Fichário"), ("b", "Caixa")]);
        let find = |name, but: Option<&LocationId>| {
            named(&shelves.locations, name, but).map(|it| &*it.id.0)
        };
        assert_eq!(find("FICHARIO", None), Some("a"));
        assert_eq!(find("fichario", Some(&id("a"))), None);
        assert_eq!(find("Pasta", None), None);
    }

    #[test]
    fn the_locations_of_now_tell_how_it_ended() {
        let known = HashSet::from([id("a"), id("b")]);
        let now = shelves(&[("a", "Um"), ("b", "Dois"), ("c", "Novo")]);
        let ended = |wish: Wish| match wish.landed(&known, &now) {
            Some(Told::Done(Some(location))) => format!("nasceu {}", location.id.0),
            Some(Told::Done(None)) => "feito".to_owned(),
            Some(Told::Taken(Some(location))) => format!("é de {}", location.id.0),
            Some(_) => "outro".to_owned(),
            None => "não entrou".to_owned(),
        };
        let create = |name: &str| ended(Wish::Create(name.to_owned()));
        assert_eq!(create("novo"), "nasceu c");
        assert_eq!(create("um"), "é de a");
        assert_eq!(create("Pasta"), "não entrou");
        let rename = |name: &str| ended(Wish::Rename(id("a"), name.to_owned()));
        assert_eq!(rename("Um"), "feito");
        assert_eq!(rename("dois"), "é de b");
        assert_eq!(rename("Três"), "não entrou");
        let delete = |key: &str| ended(Wish::Delete(location(key, "", 0, 0)));
        assert_eq!(delete("z"), "feito");
        assert_eq!(delete("a"), "não entrou");
        let order = |keys: [&str; 3]| ended(Wish::Order(Vec::new(), keys.map(id).to_vec()));
        assert_eq!(order(["a", "b", "c"]), "feito");
        assert_eq!(order(["b", "a", "c"]), "não entrou");
    }

    #[test]
    fn what_was_not_seen_is_not_written() {
        let now = shelves(&[("a", "Um"), ("b", "Dois")]);
        let delete = |copies, name| Wish::Delete(location("a", name, copies, 0)).is_stale(&now);
        assert!(!delete(2, "Um"));
        assert!(delete(3, "Um"));
        assert!(delete(2, "Uma"));
        let order = |seen: &Shelves| Wish::Order(names(&seen.locations), Vec::new()).is_stale(&now);
        assert!(!order(&now));
        assert!(order(&shelves(&[("a", "Um")])));
        assert!(order(&shelves(&[("a", "Um"), ("b", "Outro")])));
    }

    #[test]
    fn the_warning_counts_what_stays() {
        let warn = |copies, proxies| warning(&location("a", "Caixa", copies, proxies));
        assert!(warn(0, 0).contains("vazio"));
        assert!(warn(1, 0).contains("1 carta fica em"));
        assert!(warn(0, 2).contains("? 2 proxies ficam em"));
        assert!(warn(3, 1).contains("3 cartas e 1 proxy ficam em"));
    }
}
