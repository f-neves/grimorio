//! As mudanças da coleção: a fila que as leva ao banco, uma por vez, e o que a resposta de cada
//! uma muda na tela.
//!
//! A tela só muda quando o banco responde. A fila é da página, e não da tela: quem sai antes da
//! resposta não perde o que pediu.

use std::{
    cell::RefCell,
    collections::{HashSet, VecDeque},
    rc::Rc,
    sync::Arc,
};

use grimorio_core::{
    collection::{
        CollectionCard, CollectionCardId, CollectionStore, CollectionWritten, LocationId, Place,
        Shelves, SomeCopies,
    },
    storage::{Reply, StoreError},
    undo::CollectionUndo,
};
use leptos::{prelude::*, task::spawn_local};

use super::{Found, act::quiet, ready};
use crate::{
    Notices,
    collection_list::{Cards, is_same},
    deck_code::Changes,
    failure::{Retry, can_retry, is_unsure},
    row_window::focus_in_place,
    waiting::Kind,
};

#[derive(Clone)]
pub(super) enum Change {
    /// A quantidade de uma linha. Zero a remove.
    Count {
        card: CollectionCardId,
        from: u32,
        to: u32,
        /// O primeiro toque desde que o "− n +" abriu. O desfazer dos outros volta até ele.
        is_first: bool,
    },
    Remove(Vec<CollectionCardId>),
    Move(Vec<CollectionCardId>, Option<LocationId>),
    /// Só parte das cópias, e quantas a linha tinha.
    Split(SomeCopies, u32, Option<LocationId>),
    Undo(CollectionUndo),
}

impl Change {
    fn send(self, store: &dyn CollectionStore) -> Reply<CollectionWritten> {
        match self {
            Self::Count { card, to, .. } => store.set_quantity(card, to),
            Self::Remove(cards) => store.remove_cards(cards),
            Self::Move(cards, to) => store.move_cards(cards, to),
            Self::Split(some, _, to) => store.move_copies(vec![some], to),
            Self::Undo(undo) => store.restore(undo),
        }
    }

    /// O que dizer se falhar.
    fn title(&self) -> &'static str {
        match self {
            Self::Count { .. } => "Não consegui mudar a quantidade",
            Self::Remove(_) => "Não consegui remover",
            Self::Move(..) | Self::Split(..) => "Não consegui mover",
            Self::Undo(_) => "Não consegui desfazer",
        }
    }

    /// As linhas que ela muda, para a falha de uma mudança velha não ser repetida por cima.
    fn targets(&self) -> HashSet<String> {
        let ids: Vec<&CollectionCardId> = match self {
            Self::Count { card, .. } => vec![card],
            Self::Remove(cards) | Self::Move(cards, _) => cards.iter().collect(),
            Self::Split(some, ..) => vec![&some.card],
            Self::Undo(undo) => undo.0.keys().collect(),
        };
        ids.into_iter().map(|id| id.0.clone()).collect()
    }

    /// A mudança está nas linhas que o banco tem agora? `None` se não dá para dizer.
    fn landed(&self, cards: &[CollectionCard]) -> Option<bool> {
        let find = |id: &CollectionCardId| cards.iter().find(|card| card.id == *id);
        let quantity = |id| find(id).map_or(0, |card| card.quantity);
        let told = |now: u32, before: u32, after: u32| match now {
            now if now == after => Some(true),
            now if now == before => Some(false),
            _ => None,
        };
        match self {
            Self::Count { card, from, to, .. } => told(quantity(card), *from, *to),
            Self::Split(some, had, _) => told(
                quantity(&some.card),
                *had,
                had.saturating_sub(some.quantity),
            ),
            // Ou entram todas, ou nenhuma.
            Self::Remove(ids) => Some(ids.iter().all(|id| find(id).is_none())),
            // A que se juntou a outra também saiu.
            Self::Move(ids, to) => {
                let is_there = |id| find(id).is_none_or(|card| card.location == *to);
                Some(ids.iter().all(is_there))
            }
            // O próprio banco confere antes de desfazer: repetido, não muda nada.
            Self::Undo(_) => Some(false),
        }
    }
}

/// O que a barra diz quando a mudança dá certo, e depois de desfeita.
#[derive(Clone, Default, PartialEq)]
pub(super) struct Words {
    pub(super) done: String,
    pub(super) undone: String,
}

#[derive(Clone)]
struct Ask {
    change: Change,
    /// De que carta, ou de quantas.
    name: String,
    /// As da quantidade se fazem na hora, com os números.
    words: Words,
    edits: Edits,
}

/// O que vale para a página toda, também depois que a tela sai.
#[derive(Clone)]
struct Bank {
    store: Rc<dyn CollectionStore>,
    changes: Changes,
    notices: Notices,
}

#[derive(Default)]
struct Jobs {
    bank: Option<Bank>,
    queue: VecDeque<Ask>,
    is_running: bool,
}

thread_local! {
    static JOBS: RefCell<Jobs> = RefCell::default();
}

/// A última mudança, para a barra.
#[derive(Clone, PartialEq)]
pub(super) struct Done {
    pub(super) words: Words,
    pub(super) undo: Option<CollectionUndo>,
    /// Se foi de quantidade, a linha e quantas cópias ela tinha.
    count: Option<(CollectionCardId, u32)>,
}

/// A carta aberta que já não está na lista.
#[derive(Clone)]
pub(super) struct Away {
    pub(super) card: CollectionCard,
    /// A chave que ela tinha na lista, e o local.
    pub(super) was: String,
    from: Option<LocationId>,
}

/// O que as mudanças mexem na tela.
#[derive(Clone, Copy)]
pub(super) struct Edits {
    pub(super) read: RwSignal<Found<Cards>>,
    pub(super) shelves: RwSignal<Found<Shelves>>,
    list: StoredValue<List>,
    /// A carta ampliada.
    pub(super) at: RwSignal<String>,
    pub(super) away: RwSignal<Option<Away>>,
    pub(super) done: RwSignal<Option<Done>>,
    /// Quantas mudanças ainda não têm resposta.
    pub(super) busy: RwSignal<u32>,
    /// A linha e a quantidade pedida, até o banco responder.
    pub(super) wanted: RwSignal<Option<(String, u32)>>,
    /// O que se gravou desde que a leitura em curso começou: ela pode chegar sem isto.
    pub(super) since: StoredValue<Vec<CollectionWritten>>,
    pub(super) tries: RwSignal<u32>,
}

/// De que lugar é a lista, e como trocá-la sem tirar de onde está a linha que se olha.
#[derive(Clone)]
struct List {
    place: Place,
    put: Put,
}

type Put = Arc<dyn Fn(&dyn Fn()) + Send + Sync>;

impl Edits {
    pub(super) fn new(
        read: RwSignal<Found<Cards>>,
        shelves: RwSignal<Found<Shelves>>,
        place: Place,
        put: Put,
        since: StoredValue<Vec<CollectionWritten>>,
        tries: RwSignal<u32>,
    ) -> Self {
        Self {
            read,
            shelves,
            list: StoredValue::new(List { place, put }),
            at: RwSignal::new(String::new()),
            away: RwSignal::new(None),
            done: RwSignal::new(None),
            busy: RwSignal::new(0),
            wanted: RwSignal::new(None),
            since,
            tries,
        }
    }

    /// As mudanças desta tela vão a este banco.
    pub(super) fn connect(store: Rc<dyn CollectionStore>, changes: Changes) {
        let bank = Bank {
            store,
            changes,
            notices: expect_context(),
        };
        JOBS.with_borrow_mut(|jobs| jobs.bank = Some(bank));
    }

    pub(super) fn push(self, change: Change, name: String, words: Words) {
        let Some(bank) = JOBS.with_borrow(|jobs| jobs.bank.clone()) else {
            return;
        };
        bank.notices.failure.outdate(&Arc::new(change.targets()));
        if let Change::Count { card, to, .. } = &change {
            self.wanted.try_set(Some((card.0.clone(), *to)));
        }
        let ask = Ask {
            change,
            name,
            words,
            edits: self,
        };
        let is_first = JOBS.with_borrow_mut(|jobs| {
            // Um toque atrás do outro: a que ainda não saiu leva já o número novo.
            if let Some(Ask {
                change: Change::Count { card, to, .. },
                ..
            }) = jobs.queue.back_mut()
                && let Change::Count {
                    card: next,
                    to: now,
                    is_first: false,
                    ..
                } = &ask.change
                && card == next
            {
                *to = *now;
                return false;
            }
            self.busy.try_update(|busy| *busy += 1);
            jobs.queue.push_back(ask);
            !std::mem::replace(&mut jobs.is_running, true)
        });
        if is_first {
            spawn_local(run());
        }
    }

    /// Mostra o que o banco gravou. `None` se a tela já saiu.
    fn show(
        self,
        change: &Change,
        name: &str,
        words: Words,
        written: CollectionWritten,
    ) -> Option<()> {
        let List { place, put } = self.list.try_get_value()?;
        let done = self.join(change, name, words, &written);
        self.follow(change, &written, &place);
        put(&|| {
            self.read.update(|read| {
                if let Found::Ready(cards, _) = read {
                    *cards = Arc::new(cards.changed(&written, &place));
                }
            });
        });
        let shelves = Arc::new(written.shelves.clone());
        self.shelves.set(Found::Ready(shelves, None));
        self.since.update_value(|since| since.push(written));
        self.done.set(done);
        if matches!(change, Change::Count { to: 0, .. }) {
            quiet();
        }
        find_focus(2);
        Some(())
    }

    /// O que a barra diz. Os toques seguidos na quantidade se desfazem de uma vez.
    fn join(
        self,
        change: &Change,
        name: &str,
        words: Words,
        written: &CollectionWritten,
    ) -> Option<Done> {
        let mut done = Done {
            words,
            undo: written.undo.clone(),
            count: None,
        };
        let Change::Count {
            card,
            from,
            to,
            is_first,
        } = change
        else {
            return Some(done);
        };
        done.count = Some((card.clone(), *from));
        let before = self.done.get_untracked().filter(|_| !is_first);
        let before = before.and_then(|done| Some((done.undo?, done.count?)));
        if let Some((undo, (line, first))) = before
            && line == *card
            && let Some(later) = done.undo.take()
        {
            match undo.then(later) {
                // Voltou ao número do começo.
                Ok(both) if both.is_empty() => return None,
                Ok(both) => {
                    done.undo = Some(both);
                    done.count = Some((line, first));
                }
                // Só a última: o texto diz de que número ela partiu.
                Err(later) => done.undo = Some(later),
            }
        }
        let first = done.count.as_ref().map_or(*from, |(_, first)| *first);
        done.words = Words {
            done: if *to == 0 {
                format!("{name}: fora da coleção")
            } else {
                format!("{name}: de {first} para {to}")
            },
            undone: format!("{name} voltou para {first}"),
        };
        Some(done)
    }

    /// A carta ampliada continua sendo a mesma: vai com ela a outro local, ou à linha a que ela
    /// se juntou.
    fn follow(self, change: &Change, written: &CollectionWritten, place: &Place) {
        let at = self.at.get_untracked();
        let away = self.away.get_untracked();
        let card = {
            let read = self.read.read_untracked();
            ready(&read).and_then(|cards| cards.find(&at).cloned())
        };
        let Some(card) = card.or_else(|| away.as_ref().map(|away| away.card.clone())) else {
            return;
        };
        let find = |is_it: &dyn Fn(&CollectionCard) -> bool| {
            written.changed.iter().find(|card| is_it(card)).cloned()
        };
        let is_undo = matches!(change, Change::Undo(_));
        // De volta ao local de onde saiu.
        let back = away
            .as_ref()
            .filter(|_| is_undo)
            .and_then(|away| find(&|other| other.location == away.from && is_same(other, &card)));
        let mine = || find(&|other| other.id == card.id);
        let twin = || {
            let to = match change {
                Change::Move(_, to) => to,
                Change::Undo(_) => &card.location,
                _ => return None,
            };
            let is_gone = written.removed.contains(&card.id);
            find(&|other| is_gone && other.location == *to && is_same(other, &card))
        };
        let Some(now) = back.or_else(mine).or_else(twin) else {
            return;
        };
        let is_here = match place {
            Place::Everywhere => true,
            Place::Unplaced => now.location.is_none(),
            Place::Location(id) => now.location.as_ref() == Some(id),
        };
        let id = now.id.0.clone();
        self.away.set((!is_here).then(|| Away {
            was: away.as_ref().map_or(at, |away| away.was.clone()),
            from: away.map_or(card.location, |away| away.from),
            card: now,
        }));
        self.at.set(id);
    }

    /// O banco pode já não ser o que a tela mostra.
    fn read_again(self, changes: Changes) {
        if self.tries.try_update(|tries| *tries += 1).is_none() {
            changes.again.update(|again| *again += 1);
        }
    }
}

async fn run() {
    loop {
        let next = JOBS.with_borrow_mut(|jobs| {
            let next = jobs.queue.pop_front().zip(jobs.bank.clone());
            jobs.is_running = next.is_some();
            next
        });
        let Some((ask, bank)) = next else {
            return;
        };
        let Notices { waiting, .. } = bank.notices;
        let wait = waiting.start(Kind::Write);
        let reply = ask.change.clone().send(&*bank.store).await;
        waiting.end(wait);
        ask.finish(&bank, reply).await;
    }
}

impl Ask {
    async fn finish(self, bank: &Bank, reply: Result<CollectionWritten, StoreError>) {
        // Sem resposta que valha, quem diz se entrou é a coleção de agora.
        let landed = match &reply {
            Err(error) if is_unsure(error) => {
                let read = bank.store.cards(Place::Everywhere).await.ok();
                read.and_then(|read| self.change.landed(&read.cards))
            }
            reply => Some(reply.is_ok()),
        };
        let Self {
            change,
            name,
            words,
            edits,
        } = self;
        edits.busy.try_update(|busy| *busy -= 1);
        if let Change::Count { card, to, .. } = &change {
            let is_it = |wanted: &(String, u32)| wanted.0 == card.0 && wanted.1 == *to;
            edits.wanted.try_update(|wanted| {
                if wanted.as_ref().is_some_and(is_it) {
                    *wanted = None;
                }
            });
        }
        let error = match reply {
            Ok(written) => {
                if edits.show(&change, &name, words, written).is_none() {
                    // Outra tela da coleção pode ter lido antes desta mudança.
                    edits.read_again(bank.changes);
                }
                return;
            }
            Err(error) => error,
        };
        // O desfazer que falhou sai da barra: a janela diz por quê. O de antes de uma mudança
        // sem resposta já não vale.
        if matches!(change, Change::Undo(_)) || landed != Some(false) {
            edits.done.try_set(None);
        }
        edits.read_again(bank.changes);
        if landed == Some(true) {
            // Entrou, mas o desfazer se perdeu com a resposta.
            if edits.done.try_get_untracked().is_some() {
                let done = edits.join(&change, &name, words, &CollectionWritten::default());
                edits.done.set(done);
            }
            return;
        }
        let Notices {
            failure, access, ..
        } = bank.notices;
        let title = change.title();
        let targets = Arc::new(change.targets());
        let again = (change, name.clone(), words);
        let retry: Retry = Arc::new(move || {
            let (change, name, words) = again.clone();
            access.revive();
            edits.push(change, name, words);
        });
        let is_known = landed == Some(false);
        // Sem saber, repetir pode mover o dobro.
        let retry = Some(retry).filter(|_| is_known && can_retry(&error));
        failure.tell(title, name, targets, (&error, is_known), retry, None);
    }
}

/// O botão com o foco saiu com a linha: o foco vai para a barra. A lista se redesenha antes.
fn find_focus(frames: u32) {
    request_animation_frame(move || {
        if frames > 0 {
            find_focus(frames - 1);
            return;
        }
        let active = document().active_element();
        if active.is_none_or(|active| active.tag_name() == "BODY") {
            focus_bar();
        }
    });
}

pub(super) fn focus_bar() {
    // Com a carta ampliada aberta, a barra de baixo não se alcança: vale a de dentro.
    let bars = [
        "dialog[open] .undo-bar button",
        "dialog[open] .undo-bar",
        ".undo-bar button",
        ".undo-bar",
    ];
    let is_there = |bar: &&str| {
        document()
            .query_selector(bar)
            .is_ok_and(|bar| bar.is_some())
    };
    if let Some(bar) = bars.into_iter().find(is_there) {
        focus_in_place(bar);
    }
}
