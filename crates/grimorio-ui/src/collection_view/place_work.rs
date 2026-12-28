//! O que muda os locais, no pedaço de mudar a coleção: o que se pede ao banco, o menu de um local
//! e a exclusão. A fila não vem: `Work` traz por onde pedir.

use std::{collections::HashSet, sync::Arc};

use grimorio_core::{
    collection::{CollectionStore, Location, LocationId, Place, Shelves, Totals},
    storage::StoreError,
    text::normalize_name,
    undo::CollectionUndo,
};
use leptos::{ev, html, prelude::*, wasm_bindgen::JsCast, web_sys};

use super::{
    Found,
    act::{now, opens_window},
    change::{Bank, Done, Effects, Errand, Words, is_saving as is_pending},
    place_name::name_form,
    place_order::order_form,
    places::say_lost,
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
    /// Tira as cartas, e o local fica.
    Clear(LocationId),
}

impl Task {
    pub(super) fn of(&self) -> Option<&LocationId> {
        match self {
            Self::Create => None,
            Self::Menu(id)
            | Self::Rename(id)
            | Self::Order(id)
            | Self::Delete(id)
            | Self::Clear(id) => Some(id),
        }
    }
}

/// O que o pedaço precisa da tela.
#[derive(Clone, Copy)]
pub(crate) struct Work {
    pub(super) shelves: RwSignal<Found<Shelves>>,
    /// Quantas vezes o banco saiu e voltou.
    pub(super) lost: RwSignal<u32>,
    pub(super) task: RwSignal<Task>,
    pub(super) modal: Modal,
    /// O que está escrito no botão que cria.
    pub(super) create: &'static str,
    /// O banco saiu e voltou com "Mover" aberta por baixo: o que nasce não leva as cartas.
    pub(super) void: RwSignal<Option<String>>,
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
    /// O local, com o nome que a pessoa viu, e o novo.
    Rename(LocationId, String, String),
    /// O local, com as contas que a pessoa viu.
    Delete(Location),
    /// O mesmo, para tirar as cartas dele.
    Clear(Location),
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
            Self::Clear(_) => "Não consegui remover as cartas",
            Self::Order(..) => "Não consegui ordenar os locais",
        }
    }

    fn name(&self) -> String {
        match self {
            Self::Create(name) | Self::Rename(_, _, name) => name.clone(),
            Self::Delete(location) | Self::Clear(location) => location.name.clone(),
            Self::Order(..) => String::new(),
        }
    }

    /// O que ela muda, para a falha de um pedido velho não ser repetida por cima.
    fn targets(&self) -> Arc<HashSet<String>> {
        let target = match self {
            Self::Create(name) => Some(normalize_name(name)),
            Self::Rename(id, ..) => Some(id.0.clone()),
            Self::Delete(location) | Self::Clear(location) => Some(location.id.0.clone()),
            Self::Order(..) => None,
        };
        Arc::new(target.into_iter().collect())
    }

    /// Quem diz se um nome pode ser gravado são os locais do banco.
    fn is_name(&self) -> bool {
        matches!(self, Self::Create(_) | Self::Rename(..))
    }

    /// O que a pessoa decidiu valia para o que ela viu. É outro agora?
    fn is_stale(&self, now: &Shelves) -> bool {
        let find = |id: &LocationId| now.locations.iter().find(|location| location.id == *id);
        match self {
            Self::Create(_) => false,
            Self::Rename(id, seen, _) => find(id).is_some_and(|now| now.name != *seen),
            Self::Delete(seen) | Self::Clear(seen) => {
                find(&seen.id).is_some_and(|now| has_changed(seen, now))
            }
            Self::Order(seen, _) => names(&now.locations) != *seen,
        }
    }

    /// Como acabou, pelos locais que o banco tem agora. `None` se não entrou. `known` são os que
    /// ele tinha antes do pedido.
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
            Self::Rename(id, _, name) => {
                if let Some(other) = named(&now.locations, name, Some(id)) {
                    return Some(Told::Taken(Some(other.clone())));
                }
                locations.any(|location| location.id == *id && location.name == *name)
            }
            Self::Delete(gone) => locations.all(|location| location.id != gone.id),
            Self::Clear(seen) => {
                locations.any(|location| location.id == seen.id && is_empty(location))
            }
            Self::Order(_, ids) => locations.map(|location| &location.id).eq(ids),
        };
        has_landed.then_some(Told::Done(None))
    }

    /// Pede ao banco, e põe em `now` o que ele responde. Devolve o local que nasceu e como desfazer.
    async fn write(
        self,
        store: &dyn CollectionStore,
        now: &mut Shelves,
    ) -> Result<Wrote, StoreError> {
        let mut wrote = Wrote::default();
        match self {
            Self::Create(name) => {
                let new = store.create_location(name).await?;
                now.locations.push(new.clone());
                wrote.born = Some(new);
            }
            Self::Rename(id, _, name) => {
                let new = store.rename_location(id, name).await?;
                let mut locations = now.locations.iter_mut();
                if let Some(old) = locations.find(|old| old.id == new.id) {
                    *old = new;
                }
            }
            Self::Delete(location) => *now = store.delete_location(location.id).await?.shelves,
            Self::Clear(location) => {
                // O `clear` do banco não se desfaz. Linha a linha, como na seleção, sim.
                let read = store.cards(Place::Location(location.id)).await?;
                let cards = read.cards.into_iter().map(|card| card.id).collect();
                let written = store.remove_cards(cards).await?;
                *now = written.shelves;
                wrote.undo = written.undo;
            }
            Self::Order(_, ids) => {
                store.reorder_locations(ids.clone()).await?;
                let locations = std::mem::take(&mut now.locations);
                now.locations = arranged(locations, &ids, |location| &location.id);
            }
        }
        Ok(wrote)
    }

    /// O que muda nas linhas da tela. `None` se não se sabe se entrou.
    fn effects(&self, landed: Option<bool>, undo: Option<CollectionUndo>) -> Effects {
        match (self, landed) {
            (Self::Clear(location), Some(true)) => {
                let (inside, name) = (inside(location.totals), &location.name);
                // Entrou, e a resposta se perdeu com ele.
                let lost = if undo.is_none() {
                    ". O \"Desfazer\" se perdeu: o banco não respondeu"
                } else {
                    ""
                };
                let words = Words {
                    done: format!("Fora da coleção: {inside}, de \"{name}\"{lost}"),
                    undone: format!("{inside} de volta em \"{name}\""),
                };
                Effects::Moved(Some(Done::new(words, undo)))
            }
            (Self::Delete(_), _) | (Self::Clear(_), None) => Effects::Moved(None),
            _ => Effects::Nothing,
        }
    }
}

/// O que o banco fez.
#[derive(Default)]
struct Wrote {
    born: Option<Location>,
    undo: Option<CollectionUndo>,
}

/// O que a pergunta mostra já é outro?
fn has_changed(seen: &Location, now: &Location) -> bool {
    let inside = |location: &Location| (location.totals.copies, location.totals.proxies);
    now.name != seen.name || inside(now) != inside(seen)
}

fn is_empty(location: &Location) -> bool {
    location.totals.copies + location.totals.proxies == 0
}

/// "3 cartas e 1 proxy".
fn inside(totals: Totals) -> String {
    let mut inside = Vec::new();
    if totals.copies > 0 {
        inside.push(counted(totals.copies, "carta", "cartas"));
    }
    if totals.proxies > 0 {
        inside.push(counted(totals.proxies, "proxy", "proxies"));
    }
    inside.join(" e ")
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
        let lost = self.work.lost.get_untracked();
        let is_void = self.is_void();
        push(Errand {
            targets: self.wish.targets(),
            run: Box::new(move |bank| {
                Box::pin(async move {
                    let wish = self.wish.clone();
                    let (landed, undo) = self.run(bank, (lost, is_void)).await;
                    wish.effects(landed, undo)
                })
            }),
        });
    }

    fn is_void(&self) -> bool {
        self.work.void.try_with_untracked(Option::is_some) == Some(true)
    }

    /// Deu certo. A janela pode já ter fechado: o local que nasceu sem levar as cartas se diz na
    /// página.
    fn end(&self, bank: &Bank, born: Option<Location>, was_void: bool) {
        let is_void = was_void || self.is_void();
        let name = born.as_ref().map(|born| born.name.clone());
        if self.told.try_run(Told::Done(born)) != Some(true)
            && is_void
            && let Some(name) = name
        {
            say_lost(bank.notices.failure, name);
        }
    }

    /// `lost`, e se o que nascer não leva as cartas, são de quando se pediu.
    /// Diz se entrou, se dá para saber, e como desfazer.
    async fn run(
        self,
        bank: Bank,
        (lost, is_void): (u32, bool),
    ) -> (Option<bool>, Option<CollectionUndo>) {
        const NOTHING: (Option<bool>, Option<CollectionUndo>) = (Some(false), None);
        let store = &bank.store;
        let mut read_at = bank.changes.lost.get_untracked();
        // O que foi pedido antes já entrou, e a tela pode ainda não ter lido.
        let mut now = match store.shelves().await {
            Ok(now) => now,
            Err(error) => {
                self.fail(&bank, &error, true);
                return NOTHING;
            }
        };
        let locations = now.locations.iter();
        let known: HashSet<LocationId> = locations.map(|location| location.id.clone()).collect();
        // O nome já é de um local, ou já é o deste.
        let is_name = self.wish.is_name();
        if let Some(told) = self.wish.landed(&known, &now).filter(|_| is_name) {
            let is_done = matches!(told, Told::Done(_));
            self.show(&bank, now, read_at);
            if self.told.try_run(told) != Some(true) && !is_done {
                self.fail(&bank, &StoreError::NameTaken, true);
            }
            return NOTHING;
        }
        // A exclusão e a ordem se decidem olhando: o que se viu antes de o banco sair não vale.
        let is_late = !is_name && lost != bank.changes.lost.get_untracked();
        if is_late || self.wish.is_stale(&now) {
            self.show(&bank, now, read_at);
            if self.told.try_run(Told::Changed) != Some(true) {
                let text = "Nada foi mudado: os locais mudaram antes.".to_owned();
                self.tell(&bank, text, None);
            }
            return NOTHING;
        }
        let error = match self.wish.clone().write(&**store, &mut now).await {
            Ok(Wrote { born, undo }) => {
                self.show(&bank, now, read_at);
                self.end(&bank, born, is_void);
                return (Some(true), undo);
            }
            Err(error) => error,
        };
        // Sem resposta que valha, ou com o nome de outro, quem diz são os locais de agora.
        let is_asked = is_unsure(&error) || error == StoreError::NameTaken;
        let now = if is_asked {
            read_at = bank.changes.lost.get_untracked();
            store.shelves().await.ok()
        } else {
            None
        };
        let landed = now.as_ref().and_then(|now| self.wish.landed(&known, now));
        let is_known = now.is_some() || !is_unsure(&error);
        if let Some(now) = now {
            self.show(&bank, now, read_at);
        }
        let landed =
            landed.or_else(|| (error == StoreError::NameTaken).then_some(Told::Taken(None)));
        if let Some(Told::Done(born)) = landed {
            self.end(&bank, born, is_void);
            return (Some(true), None);
        }
        if landed.is_some_and(|told| self.told.try_run(told) == Some(true)) {
            return NOTHING;
        }
        self.fail(&bank, &error, is_known);
        (is_known.then_some(false), None)
    }

    /// Não deu: diz a quem pediu ou, se já saiu, à página.
    fn fail(self, bank: &Bank, error: &StoreError, is_known: bool) {
        let text = bank.notices.failure.why(error, is_known);
        if self.told.try_run(Told::Failed(text.clone())) == Some(true) {
            return;
        }
        // Repetir o nome não faz duas vezes. A exclusão e a ordem se decidem olhando.
        let is_name = self.wish.is_name();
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

    /// Mostra os locais de agora na tela de quem pediu. Se ela já saiu, a de agora lê de novo.
    /// `read_at` é o `lost` de quando se leram: se já é outro, também lê.
    fn show(&self, bank: &Bank, now: Shelves, read_at: u32) {
        let now = Found::Ready(Arc::new(now), None);
        let is_gone = self.work.shelves.try_set(now).is_some();
        bank.changes.shelved.set(read_at);
        if is_gone || read_at != bank.changes.lost.get_untracked() {
            bank.changes.again.update(|again| *again += 1);
        }
    }
}

/// Quanto dura a pausa depois que o menu dá lugar a outra coisa, em milissegundos.
const PAUSE: f64 = 600.0;

/// O gesto que tocou no menu não pode valer também no botão que aparece debaixo dele: até quando
/// o toque para.
#[derive(Clone, Copy)]
pub(super) struct Rest(StoredValue<f64>);

impl Default for Rest {
    fn default() -> Self {
        Self(StoredValue::new(0.0))
    }
}

impl Rest {
    /// O menu dá lugar a outra coisa.
    pub(super) fn start(self) {
        self.0.set_value(now() + PAUSE);
        // A janela pode encolher, e o toque que sobra cair fora dela e a fechar.
        opens_window();
    }
}

/// O conteúdo da janela. As ações do menu o trocam, na mesma janela.
pub(crate) fn place_work(work: Work) -> AnyView {
    let rest = Rest::default();
    let inside = move || match work.task.get() {
        Task::Create => name_form(work, None),
        Task::Menu(id) => menu(work, rest, &id),
        Task::Order(_) => order_form(work),
        Task::Rename(id) => match work.find(&id) {
            Some(location) => name_form(work, Some(&location)),
            None => gone(work),
        },
        Task::Delete(id) => match work.find(&id) {
            Some(location) => sure_form(work, rest, location, false),
            None => gone(work),
        },
        Task::Clear(id) => match work.find(&id) {
            Some(location) => sure_form(work, rest, location, true),
            None => gone(work),
        },
    };
    rested(rest, inside)
}

/// O conteúdo de uma janela que o menu troca, com o gesto que sobra jogado fora.
pub(super) fn rested(Rest(rest): Rest, inside: impl Fn() -> AnyView + Send + 'static) -> AnyView {
    let is_loose =
        move |event: &ev::MouseEvent| event.detail() > 0 && event.time_stamp() < rest.get_value();
    // A lista de escolher abre, e o campo recebe o foco, antes do clique.
    let on_press = move |event: ev::MouseEvent| {
        if is_loose(&event) {
            event.prevent_default();
        }
    };
    // Antes de qualquer botão da janela.
    let on_click = move |event: ev::MouseEvent| {
        if is_loose(&event) {
            event.stop_propagation();
            event.prevent_default();
        }
    };
    let on_key = move |event: ev::KeyboardEvent| {
        // O Enter segurado não grava, nem confirma o que apareceu depois dele: só o que se aperta.
        if event.repeat() && event.key() == "Enter" {
            event.prevent_default();
        }
    };
    view! {
        <div
            class="place-work"
            on:mousedown:capture=on_press
            on:click:capture=on_click
            on:keydown:capture=on_key
        >
            {inside}
        </div>
    }
    .into_any()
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
    start_at(NodeRef::new(), text)
}

fn start_at(node: NodeRef<html::P>, text: AnyView) -> AnyView {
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

fn menu(work: Work, rest: Rest, id: &LocationId) -> AnyView {
    let first = NodeRef::<html::Div>::new();
    // O pedaço pode chegar depois que a janela abriu.
    Effect::new(move || {
        let button = first.get().and_then(|menu| menu.first_element_child());
        if let Some(button) = button {
            let _ = button.unchecked_into::<web_sys::HtmlElement>().focus();
        }
    });
    let row = |label: &'static str, icon, class, task: Task| {
        let on_click = move |_| {
            rest.start();
            work.task.set(task.clone());
        };
        view! {
            <button type="button" class=class on:click=on_click>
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
    // Um local vazio não tem o que remover.
    if work.find(id).is_some_and(|location| !is_empty(&location)) {
        rows.push(row(
            "Remover as cartas",
            icons::CARDS_OUTLINE,
            "action destructive",
            Task::Clear(id.clone()),
        ));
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
    let what = inside(*totals);
    let inside = match totals.copies + totals.proxies {
        0 => "Ele está vazio.".to_owned(),
        1 => format!("{what} fica em \"Sem local\"."),
        _ => format!("{what} ficam em \"Sem local\"."),
    };
    format!("Excluir \"{name}\"? {inside} Isto não tem desfazer.")
}

/// O que sai da coleção.
fn clear_warning(location: &Location) -> String {
    let Location { name, totals, .. } = location;
    if is_empty(location) {
        return format!("\"{name}\" já está vazio.");
    }
    let what = inside(*totals);
    let leave = if totals.copies + totals.proxies == 1 {
        "sai"
    } else {
        "saem"
    };
    format!(
        "Remover todas as cartas de \"{name}\"? {what} {leave} da coleção, e o local fica, vazio. Dá para desfazer só até a próxima mudança, sem sair da tela Coleção."
    )
}

/// A pergunta antes de excluir o local ou, com `is_clear`, de tirar as cartas dele.
///
/// Só se confirma com a fila vazia: uma mudança pedida antes ainda pode trocar o que há no local. E
/// depois de confirmada não se cancela: a janela fica até a resposta, ou até o banco demorar.
fn sure_form(work: Work, rest: Rest, location: Location, is_clear: bool) -> AnyView {
    let Notices {
        access, waiting, ..
    } = expect_context();
    let id = StoredValue::new(location.id.clone());
    let seen = RwSignal::new(location);
    let trouble = RwSignal::new(String::new());
    let is_saving = RwSignal::new(false);
    let text = NodeRef::<html::P>::new();
    let save = move |is_on: bool| {
        is_saving.set(is_on);
        work.modal.hold(is_on);
    };
    // A pergunta é outra: o toque e o Enter que sobram da de antes não a confirmam.
    let change = move |now: Location, says: &str| {
        seen.set(now);
        trouble.set(says.to_owned());
        rest.start();
        if let Some(text) = text.get_untracked() {
            let _ = text.focus();
        }
    };
    let told = Callback::new(move |told| {
        save(false);
        match told {
            Told::Changed => {
                let now = work.find(&id.get_value());
                let now = now.unwrap_or_else(|| seen.get_untracked());
                change(
                    now,
                    "Este local mudou enquanto isso. Confira e toque de novo.",
                );
            }
            Told::Failed(text) => trouble.set(text),
            _ => work.done.run(None),
        }
        true
    });
    // O que se pediu antes muda a conta quando entra.
    Effect::new(move || {
        work.shelves.track();
        let now = work.find(&id.get_value());
        let now = now.filter(|now| has_changed(&seen.read_untracked(), now));
        if let Some(now) = now.filter(|_| !is_saving.get_untracked()) {
            change(now, "Este local mudou enquanto isso. Confira.");
        }
    });
    // O banco que não responde não pode prender a pessoa aqui. A fila conta o pedido inteiro como
    // gravação, também o que ele lê antes: o texto não diz que já grava.
    let is_late = Memo::new(move |_| is_saving.get() && waiting.has_late_write());
    Effect::new(move || {
        if is_late.get() {
            work.modal.hold(false);
            trouble.set("Voltar não cancela: o pedido continua.".to_owned());
        }
    });
    let run = move || {
        if is_saving.get_untracked() || untrack(is_pending) {
            return;
        }
        let location = seen.get_untracked();
        if is_clear && is_empty(&location) {
            work.modal.close();
            return;
        }
        trouble.set(String::new());
        save(true);
        access.revive();
        Ask {
            wish: if is_clear {
                Wish::Clear(location)
            } else {
                Wish::Delete(location)
            },
            work,
            told,
        }
        .send();
    };
    let (ask, label): (fn(&Location) -> String, _) = if is_clear {
        (clear_warning, "Remover")
    } else {
        (warning, "Excluir")
    };
    view! {
        {start_at(text, (move || ask(&seen.read())).into_any())}
        {trouble_line(trouble)}
        {sure_buttons(work, label, is_saving, is_late, run)}
    }
    .into_any()
}

/// Depois de confirmada, o primeiro botão só fecha a janela, e só se o banco demora. Ele não diz
/// "Fechar": o aviso do banco que demora diz que fechar, o aplicativo, perde a mudança.
fn sure_buttons(
    work: Work,
    label: &'static str,
    is_saving: RwSignal<bool>,
    is_late: Memo<bool>,
    run: impl Fn() + 'static,
) -> AnyView {
    let is_stuck = move || is_saving.get() && !is_late.get();
    let label = move || {
        if is_saving.get() {
            "Gravando…"
        } else if is_pending() {
            "Espere…"
        } else {
            label
        }
    };
    view! {
        <div class="dialog-buttons">
            <button
                type="button"
                class="button ghost"
                aria-disabled=move || is_stuck().to_string()
                on:click=move |_| work.modal.close()
            >
                {move || if is_saving.get() { "Voltar" } else { "Cancelar" }}
            </button>
            <button
                type="button"
                class="button danger"
                aria-disabled=move || (is_saving.get() || is_pending()).to_string()
                on:click=move |_| run()
            >
                {label}
            </button>
        </div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use grimorio_core::collection::{Location, LocationId, Shelves, Totals};

    use super::{Told, Wish, clear_warning, named, names, warning};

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
        let rename = |name: &str| ended(Wish::Rename(id("a"), "Um".to_owned(), name.to_owned()));
        assert_eq!(rename("Um"), "feito");
        assert_eq!(rename("dois"), "é de b");
        assert_eq!(rename("Três"), "não entrou");
        let delete = |key: &str| ended(Wish::Delete(location(key, "", 0, 0)));
        assert_eq!(delete("z"), "feito");
        assert_eq!(delete("a"), "não entrou");
        let clear = |key: &str| ended(Wish::Clear(location(key, "", 2, 0)));
        assert_eq!(clear("a"), "não entrou");
        assert_eq!(clear("z"), "não entrou");
        let mut empty = now.clone();
        empty.locations[0].totals = Totals::default();
        let wish = Wish::Clear(location("a", "", 2, 0));
        assert!(matches!(
            wish.landed(&known, &empty),
            Some(Told::Done(None))
        ));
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
        assert!(!Wish::Clear(location("a", "Um", 2, 0)).is_stale(&now));
        assert!(Wish::Clear(location("a", "Um", 1, 1)).is_stale(&now));
        let rename =
            |seen: &str| Wish::Rename(id("a"), seen.to_owned(), "Outro".to_owned()).is_stale(&now);
        assert!(!rename("Um"));
        assert!(rename("Uma"));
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
        let clear = |copies, proxies| clear_warning(&location("a", "Caixa", copies, proxies));
        assert!(clear(0, 0).contains("já está vazio"));
        assert!(clear(1, 0).contains("? 1 carta sai da coleção"));
        assert!(clear(3, 1).contains("? 3 cartas e 1 proxy saem da coleção"));
    }
}
