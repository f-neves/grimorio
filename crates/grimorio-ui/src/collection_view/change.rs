//! As mudanças da coleção: a fila que as leva ao banco, uma por vez, e o que a resposta de cada
//! uma muda na tela.
//!
//! A tela só muda quando o banco responde. A fila é da página, e não da tela: quem sai antes da
//! resposta não perde o que pediu.
//!
//! Só quantidade vai atrás de quantidade. As outras se calculam sobre as linhas, e por isso só se
//! pedem com a fila vazia, e nada se pede atrás delas: o que a tela mostra é o que o banco tem.

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet, VecDeque},
    pin::Pin,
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

use super::{Found, PAUSE, act::quiet, ready, rest};
use crate::{
    Notices,
    collection_list::{Cards, by_key, is_in, is_same},
    deck_code::Changes,
    failure::{Retry, can_retry, is_unsure},
    row_window::focus_in_place,
    waiting::Kind,
    writes::Targets,
};

#[derive(Clone)]
pub(super) enum Change {
    /// A quantidade de uma linha. Zero a remove.
    Count {
        card: CollectionCardId,
        /// A última que o banco confirmou.
        from: u32,
        to: u32,
        /// O primeiro toque desde que o "− n +" abriu. O desfazer dos outros volta até ele.
        is_first: bool,
    },
    Remove(Vec<CollectionCardId>),
    Move(Vec<CollectionCardId>, Option<LocationId>),
    /// Só parte das cópias.
    Split(SomeCopies, Option<LocationId>),
    Undo(CollectionUndo),
}

impl Change {
    fn send(self, store: &dyn CollectionStore) -> Reply<CollectionWritten> {
        match self {
            Self::Count { card, to, .. } => store.set_quantity(card, to),
            Self::Remove(cards) => store.remove_cards(cards),
            Self::Move(cards, to) => store.move_cards(cards, to),
            Self::Split(some, to) => store.move_copies(vec![some], to),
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
            Self::Undo(undo) => undo.lines.keys().collect(),
        };
        ids.into_iter().map(|id| id.0.clone()).collect()
    }

    /// Para onde ela leva as cartas.
    fn goal(&self) -> Option<&Option<LocationId>> {
        match self {
            Self::Move(_, to) | Self::Split(_, to) => Some(to),
            _ => None,
        }
    }

    /// A mudança está no que o banco tem agora? `None` se não dá para dizer: só vale o que bate por
    /// inteiro, na origem e no destino.
    fn landed(&self, was: &Was, now: &[CollectionCard]) -> Option<bool> {
        let lines = by_key(now);
        let find = |id: &CollectionCardId| lines.get(&*id.0).copied().flatten();
        let in_place = |place: &Option<LocationId>| -> u64 {
            let here = now.iter().filter(|card| card.location == *place);
            here.map(|card| u64::from(card.quantity)).sum()
        };
        // Quantas o lugar ganhou desde antes.
        let gained = |place: &Option<LocationId>| {
            let before = copies_in(was.shelves.as_ref()?, place.as_ref())?;
            in_place(place).checked_sub(before)
        };
        let is_before = |line: &Line| {
            let now = find(&line.id);
            now.is_some_and(|now| now.quantity == line.quantity && now.location == line.location)
        };
        let mut places = was.lines.iter().map(|line| &line.location);
        let is_untouched = !was.lines.is_empty()
            && was.lines.iter().all(is_before)
            && places.all(|place| gained(place) == Some(0))
            && self.goal().is_none_or(|goal| gained(goal) == Some(0));
        if is_untouched {
            return Some(false);
        }
        let has_landed = match self {
            Self::Count { card, to, .. } => find(card).map_or(0, |card| card.quantity) == *to,
            // Ou entram todas, ou nenhuma.
            Self::Remove(ids) => ids.iter().all(|id| find(id).is_none()),
            // A que se juntou a outra também saiu.
            Self::Move(ids, to) => {
                let is_there = |id| find(id).is_none_or(|card| card.location == *to);
                let moved = was.lines.iter().filter(|line| line.location != *to);
                let moved = moved.map(|line| u64::from(line.quantity)).sum();
                ids.iter().all(is_there) && gained(to) == Some(moved)
            }
            Self::Split(some, to) => {
                let had = was.lines.first().map(|line| line.quantity);
                let left = find(&some.card).map(|card| card.quantity);
                had.and_then(|had| had.checked_sub(some.quantity)) == left
                    && gained(to) == Some(some.quantity.into())
            }
            // Só o banco sabe o que há num desfazer, e ele o esquece se cai.
            Self::Undo(_) => false,
        };
        has_landed.then_some(true)
    }

    /// A linha e o número pedido, se é de quantidade.
    fn count(&self) -> Option<(&CollectionCardId, u32)> {
        match self {
            Self::Count { card, to, .. } => Some((card, *to)),
            _ => None,
        }
    }
}

/// Uma linha que a mudança cita, como estava antes dela.
#[derive(Clone)]
pub(super) struct Line {
    id: CollectionCardId,
    quantity: u32,
    location: Option<LocationId>,
}

impl Line {
    pub(super) fn of(card: &CollectionCard) -> Self {
        Self {
            id: card.id.clone(),
            quantity: card.quantity,
            location: card.location.clone(),
        }
    }
}

/// O que o banco tinha quando a mudança saiu.
#[derive(Clone, Default)]
struct Was {
    lines: Vec<Line>,
    shelves: Option<Shelves>,
}

/// Quantas cópias há no lugar, com os proxies.
fn copies_in(shelves: &Shelves, place: Option<&LocationId>) -> Option<u64> {
    let totals = match place {
        None => shelves.unplaced,
        Some(id) => {
            let mut locations = shelves.locations.iter();
            locations.find(|location| location.id == *id)?.totals
        }
    };
    Some(totals.copies + totals.proxies)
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
    was: Vec<Line>,
    edits: Edits,
    /// Quantas mudanças já tinham entrado quando ela foi calculada.
    clock: u64,
    /// Por que não deu, na que se repete.
    failed: Option<StoreError>,
}

/// O que vale para a página toda, também depois que a tela sai.
#[derive(Clone)]
pub(super) struct Bank {
    pub(super) store: Rc<dyn CollectionStore>,
    pub(super) changes: Changes,
    pub(super) notices: Notices,
}

/// Um pedido que não é de cartas. Vai pela mesma fila, sozinho, e quem o faz sabe o que ele muda.
pub(super) struct Errand {
    /// O que ele muda, para a falha de um velho não ser repetida por cima.
    pub(super) targets: Targets,
    /// Muda também as linhas: o que a tela de agora mostra delas, e o desfazer, já não valem.
    pub(super) moves_cards: bool,
    pub(super) run: Box<dyn FnOnce(Bank) -> Work>,
}

type Work = Pin<Box<dyn Future<Output = ()>>>;

/// O que ainda não tem resposta.
#[derive(Clone, Default, PartialEq)]
struct Pending {
    /// O número pedido de cada linha. O último é o que vale.
    wanted: Vec<(String, u32)>,
    /// Há uma que não é de quantidade: ela vai sozinha.
    is_alone: bool,
}

#[derive(Default)]
struct Jobs {
    bank: Option<Bank>,
    queue: VecDeque<Ask>,
    /// Os que esperam as mudanças de cartas pedidas antes.
    errands: VecDeque<Errand>,
    /// Um deles está no banco.
    is_away: bool,
    /// A que está no banco.
    now: Option<Change>,
    is_running: bool,
    pending: ArcRwSignal<Pending>,
    /// A tela de agora. A de quem pediu pode já ter saído.
    screen: Option<Edits>,
    /// As contas que o banco confirmou por último.
    shelves: Option<Shelves>,
    /// Quantas mudanças já entraram, e qual foi a última de cada linha.
    clock: u64,
    touched: HashMap<String, u64>,
}

thread_local! {
    static JOBS: RefCell<Jobs> = RefCell::default();
}

impl Pending {
    fn wanted(&self, id: &str) -> Option<u32> {
        let mut wanted = self.wanted.iter().rev();
        wanted.find(|(line, _)| line == id).map(|(_, count)| *count)
    }
}

impl Jobs {
    fn pending(&self) -> Pending {
        let mut pending = Pending::default();
        let queued = self.queue.iter().map(|ask| &ask.change);
        for change in self.now.iter().chain(queued) {
            match change.count() {
                Some((card, to)) => {
                    pending.wanted.push((card.0.clone(), to));
                }
                None => pending.is_alone = true,
            }
        }
        pending.is_alone |= self.is_away || !self.errands.is_empty();
        pending
    }

    /// O pedido que não é de cartas, se é a vez dele.
    fn next_errand(&mut self) -> Option<(Errand, Bank)> {
        if !self.queue.is_empty() {
            return None;
        }
        let next = self.errands.pop_front().zip(self.bank.clone());
        self.is_away = next.is_some();
        next
    }

    /// Alguma linha dela mudou depois que ela foi calculada?
    fn is_late(&self, ask: &Ask) -> bool {
        let is_newer = |id: &String| self.touched.get(id).is_some_and(|at| *at > ask.clock);
        ask.change.targets().iter().any(is_newer)
    }
}

/// Mexe na fila e diz à tela o que falta.
fn with_jobs<T>(run: impl FnOnce(&mut Jobs) -> T) -> T {
    let (done, signal, pending) = JOBS.with_borrow_mut(|jobs| {
        let done = run(jobs);
        (done, jobs.pending.clone(), jobs.pending())
    });
    if *signal.read_untracked() != pending {
        signal.set(pending);
    }
    done
}

fn pending() -> ArcRwSignal<Pending> {
    JOBS.with_borrow(|jobs| jobs.pending.clone())
}

/// O número pedido desta linha, até o banco responder.
pub(super) fn wanted(id: &str) -> Option<u32> {
    pending().read().wanted(id)
}

/// Falta resposta a alguma mudança?
pub(super) fn is_saving() -> bool {
    *pending().read() != Pending::default()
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
    /// Não se sabe se a última entrou: até a leitura seguinte, a lista pode não ser a do banco.
    pub(super) is_doubtful: RwSignal<bool>,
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
        (tries, is_doubtful): (RwSignal<u32>, RwSignal<bool>),
    ) -> Self {
        let edits = Self {
            read,
            shelves,
            list: StoredValue::new(List { place, put }),
            at: RwSignal::new(String::new()),
            away: RwSignal::new(None),
            done: RwSignal::new(None),
            is_doubtful,
            since,
            tries,
        };
        JOBS.with_borrow_mut(|jobs| jobs.screen = Some(edits));
        edits
    }

    /// Dá para pedir o que se calcula sobre as linhas?
    pub(super) fn is_free(self) -> bool {
        !is_saving() && !self.is_doubtful.get()
    }

    /// Dá para mudar a quantidade desta linha? A que está saindo já não muda.
    pub(super) fn may_count(self, id: &str) -> bool {
        let pending = pending();
        let pending = pending.read();
        !pending.is_alone && !self.is_doubtful.get() && pending.wanted(id) != Some(0)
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

    /// `was` são as linhas que ela cita, como a tela as mostra.
    pub(super) fn push(self, change: Change, name: String, words: Words, was: Vec<Line>) {
        let clock = JOBS.with_borrow_mut(|jobs| {
            if let Some(shelves) = self.shelves.try_get_untracked().as_ref().and_then(ready)
                && jobs.queue.is_empty()
                && jobs.now.is_none()
            {
                jobs.shelves = Some(Shelves::clone(shelves));
            }
            jobs.clock
        });
        enqueue(Ask {
            change,
            name,
            words,
            was,
            edits: self,
            clock,
            failed: None,
        });
    }

    /// A tela ainda existe?
    fn is_there(self) -> bool {
        self.list.try_get_value().is_some()
    }

    /// Mostra o que o banco gravou. Quem não pediu só vê a lista mudar.
    fn show(self, ask: &Ask, written: CollectionWritten, is_mine: bool) {
        let Some(List { place, put }) = self.list.try_get_value() else {
            return;
        };
        let done = is_mine.then(|| self.join(ask, &written));
        self.follow(&ask.change, &written, &place);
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
        if let Some(done) = done {
            self.done.set(done);
            if matches!(ask.change, Change::Count { to: 0, .. }) {
                quiet();
            }
            ask.change.find_focus();
        }
    }

    /// Mostra o que se releu, no lugar do que a tela supunha.
    fn show_all(self, ask: &Ask, seen: &Seen) {
        let Some(List { place, put }) = self.list.try_get_value() else {
            return;
        };
        let is_gone = |line: &&Line| seen.cards.iter().all(|card| card.id != line.id);
        let written = CollectionWritten {
            changed: seen.cards.clone(),
            removed: ask
                .was
                .iter()
                .filter(is_gone)
                .map(|line| line.id.clone())
                .collect(),
            ..CollectionWritten::default()
        };
        self.follow(&ask.change, &written, &place);
        let here = seen.cards.iter().filter(|card| is_in(card, &place));
        let cards = Arc::new(Cards::new(here.cloned().collect()));
        put(&|| self.read.set(Found::Ready(cards.clone(), None)));
        let shelves = Arc::new(seen.shelves.clone());
        self.shelves.set(Found::Ready(shelves, None));
    }

    /// O que a barra diz. Os toques seguidos na quantidade se desfazem de uma vez.
    fn join(self, ask: &Ask, written: &CollectionWritten) -> Option<Done> {
        let Ask {
            change,
            name,
            words,
            ..
        } = ask;
        let mut done = Done {
            words: words.clone(),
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
            // Saiu da coleção: a ampliada fecha, também a que já estava em outro local.
            if written.removed.contains(&card.id) {
                self.away.set(None);
            }
            return;
        };
        let is_here = is_in(&now, place);
        let id = now.id.0.clone();
        self.away.set((!is_here).then(|| Away {
            was: away.as_ref().map_or(at, |away| away.was.clone()),
            from: away.map_or(card.location, |away| away.from),
            card: now,
        }));
        self.at.set(id);
    }
}

fn enqueue(ask: Ask) {
    let Some(bank) = JOBS.with_borrow(|jobs| jobs.bank.clone()) else {
        return;
    };
    bank.notices
        .failure
        .outdate(&Arc::new(ask.change.targets()));
    let is_first = with_jobs(|jobs| {
        // Um toque atrás do outro: a da mesma linha que ainda não saiu leva já o número novo.
        if let Some((card, now)) = ask.change.count() {
            for queued in &mut jobs.queue {
                if let Change::Count { card: line, to, .. } = &mut queued.change
                    && line == card
                {
                    *to = now;
                    return false;
                }
            }
        }
        jobs.queue.push_back(ask);
        !std::mem::replace(&mut jobs.is_running, true)
    });
    if is_first {
        spawn_local(run());
    }
}

/// Põe na fila um pedido que não é de cartas.
pub(super) fn push_errand(errand: Errand) {
    if let Some(bank) = JOBS.with_borrow(|jobs| jobs.bank.clone()) {
        bank.notices.failure.outdate(&errand.targets);
    }
    let is_first = with_jobs(|jobs| {
        jobs.errands.push_back(errand);
        !std::mem::replace(&mut jobs.is_running, true)
    });
    if is_first {
        spawn_local(run());
    }
}

async fn run() {
    loop {
        if let Some((errand, bank)) = with_jobs(Jobs::next_errand) {
            let Notices { waiting, .. } = bank.notices;
            let wait = waiting.start(Kind::Write);
            let moves_cards = errand.moves_cards;
            (errand.run)(bank).await;
            waiting.end(wait);
            let screen = with_jobs(|jobs| {
                jobs.is_away = false;
                jobs.screen
            });
            if let Some(screen) = screen.filter(|screen| moves_cards && screen.is_there()) {
                screen.done.set(None);
                screen.is_doubtful.set(true);
                screen.tries.update(|tries| *tries += 1);
            }
            continue;
        }
        let next = with_jobs(|jobs| {
            let next = jobs.queue.pop_front().zip(jobs.bank.clone());
            jobs.is_running = next.is_some();
            let (ask, bank) = next?;
            // Dois toques que se anulam não têm o que gravar.
            if matches!(&ask.change, Change::Count { from, to, .. } if from == to) {
                return Some(None);
            }
            let is_late = jobs.is_late(&ask);
            jobs.now = (!is_late).then(|| ask.change.clone());
            Some(Some((ask, bank, is_late, jobs.shelves.clone())))
        });
        let (ask, bank, is_late, shelves) = match next {
            Some(Some(next)) => next,
            Some(None) => continue,
            None => return,
        };
        if is_late {
            // Só a que se repete espera atrás de outra. O que ela mudaria já não é o que era.
            let error = ask.failed.clone().unwrap_or(StoreError::NotFound);
            ask.tell(&bank, &error, true, false);
            continue;
        }
        let was = Was {
            lines: ask.was.clone(),
            shelves,
        };
        let Notices { waiting, .. } = bank.notices;
        let wait = waiting.start(Kind::Write);
        let reply = ask.change.clone().send(&*bank.store).await;
        // Sem resposta que valha, quem diz se entrou é a coleção de agora.
        let seen = match &reply {
            Err(error) if is_unsure(error) => look(&bank).await,
            _ => None,
        };
        waiting.end(wait);
        ask.finish(&bank, reply, &was, seen.as_ref());
    }
}

/// A coleção inteira, relida.
struct Seen {
    cards: Vec<CollectionCard>,
    shelves: Shelves,
}

/// Lê tudo. `None` se não deu, ou se algo muda enquanto se lê.
async fn look(bank: &Bank) -> Option<Seen> {
    for _ in 0..MOST_LOOKS {
        let read = bank.store.cards(Place::Everywhere).await.ok()?;
        if !read.is_outdated {
            return Some(Seen {
                cards: read.cards,
                shelves: bank.store.shelves().await.ok()?,
            });
        }
        rest(PAUSE).await;
    }
    None
}

/// Quantas vezes se relê a coleção que muda enquanto vem.
const MOST_LOOKS: u32 = 3;

impl Ask {
    fn finish(
        self,
        bank: &Bank,
        reply: Result<CollectionWritten, StoreError>,
        was: &Was,
        seen: Option<&Seen>,
    ) {
        let landed = match &reply {
            Err(error) if is_unsure(error) => {
                seen.and_then(|seen| self.change.landed(was, &seen.cards))
            }
            reply => Some(reply.is_ok()),
        };
        self.settle(bank, reply.as_ref().ok(), landed, seen);
        let screen = JOBS.with_borrow(|jobs| jobs.screen);
        let screen = screen.filter(|screen| screen.is_there());
        let is_mine = screen.is_some_and(|screen| screen.at == self.edits.at);
        let error = match reply {
            Ok(written) => {
                match screen {
                    Some(screen) => screen.show(&self, written, is_mine),
                    None => bank.changes.again.update(|again| *again += 1),
                }
                return;
            }
            Err(error) => error,
        };
        // O desfazer que falhou sai da barra: a janela diz por quê. O de antes de uma mudança
        // sem resposta já não vale.
        let is_undo = matches!(self.change, Change::Undo(_));
        if let Some(screen) = screen.filter(|_| is_undo || landed != Some(false)) {
            screen.done.set(None);
        }
        match (screen, seen) {
            (Some(screen), Some(seen)) => screen.show_all(&self, seen),
            (Some(screen), None) => {
                // Com estes nada mudou, e a lista é a do banco.
                let is_known = matches!(error, StoreError::NoSpace | StoreError::InUse);
                screen.is_doubtful.set(!is_known);
                screen.tries.update(|tries| *tries += 1);
            }
            (None, _) => bank.changes.again.update(|again| *again += 1),
        }
        if landed == Some(true) {
            // Entrou, mas o desfazer se perdeu com a resposta.
            if is_mine {
                let edits = self.edits;
                edits
                    .done
                    .set(edits.join(&self, &CollectionWritten::default()));
                self.change.find_focus();
            }
            return;
        }
        // Sem saber, repetir pode mover o dobro.
        let is_known = landed == Some(false);
        self.tell(bank, &error, is_known, is_known && can_retry(&error));
    }

    /// Acerta a fila com o que houve.
    fn settle(
        &self,
        bank: &Bank,
        written: Option<&CollectionWritten>,
        landed: Option<bool>,
        seen: Option<&Seen>,
    ) {
        let mut touched = self.change.targets();
        if let Some(written) = written {
            let changed = written.changed.iter().map(|card| &card.id);
            let changed = changed.chain(&written.removed);
            touched.extend(changed.map(|id| id.0.clone()));
        } else if let Some((goal, seen)) = self.change.goal().zip(seen) {
            // Não se sabe a que linha do destino ela se juntou.
            let there = seen.cards.iter().filter(|card| card.location == *goal);
            touched.extend(there.map(|card| card.id.0.clone()));
        }
        with_jobs(|jobs| {
            jobs.now = None;
            jobs.shelves = match (written, seen) {
                (Some(written), _) => Some(written.shelves.clone()),
                (None, Some(seen)) => Some(seen.shelves.clone()),
                // O que não entrou não muda as contas.
                (None, None) => jobs.shelves.take().filter(|_| landed == Some(false)),
            };
            if landed != Some(false) {
                jobs.clock += 1;
                let clock = jobs.clock;
                let touched = touched.iter().map(|id| (id.clone(), clock));
                jobs.touched.extend(touched);
            }
            let Some((card, now)) = self.change.count() else {
                return;
            };
            let clock = jobs.clock;
            // As seguintes da mesma linha partem do número confirmado, ou caem junto.
            jobs.queue.retain_mut(|ask| match &mut ask.change {
                Change::Count {
                    card: line, from, ..
                } if line == card => {
                    *from = now;
                    ask.clock = clock;
                    landed == Some(true)
                }
                _ => true,
            });
        });
        if landed != Some(false) {
            bank.notices.failure.outdate(&Arc::new(touched));
        }
    }

    fn tell(self, bank: &Bank, error: &StoreError, is_known: bool, can_repeat: bool) {
        let Notices {
            failure, access, ..
        } = bank.notices;
        let title = self.change.title();
        let targets = Arc::new(self.change.targets());
        let name = self.name.clone();
        let again = Self {
            failed: Some(error.clone()),
            ..self
        };
        let retry: Retry = Arc::new(move || {
            access.revive();
            enqueue(again.clone());
        });
        let retry = can_repeat.then_some(retry);
        failure.tell(title, name, targets, (error, is_known), retry, None);
    }
}

impl Change {
    /// A linha pode ter saído com o foco. A que só mudou de quantidade continua lá, e quem lhe
    /// devolve o foco é a lista, também quando ela troca de trecho.
    fn find_focus(&self) {
        if !matches!(self, Self::Count { to: 1.., .. }) {
            find_focus(2);
        }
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

#[cfg(test)]
mod tests {
    use grimorio_core::{
        collection::{
            CollectionCard, CollectionCardId, Location, LocationId, Shelves, SomeCopies, Totals,
        },
        csv::{CardCondition, CardFinish},
    };

    use super::{Change, Line, Was};

    fn card(id: &str, quantity: u32, location: Option<&str>) -> CollectionCard {
        CollectionCard {
            id: CollectionCardId(id.to_owned()),
            location: location.map(|id| LocationId(id.to_owned())),
            name: "Opt".to_owned(),
            quantity,
            finish: CardFinish::Nonfoil,
            condition: CardCondition::NearMint,
            proxy: false,
            for_trade: false,
            oracle_id: None,
            printing_id: None,
            printing: None,
            added_at: 0,
            tags: Vec::new(),
        }
    }

    /// Quatro cópias sem local, das quais a mudança cita a linha, e uma na caixa.
    fn was() -> Was {
        let totals = |copies| Totals {
            copies,
            ..Totals::default()
        };
        let shelves = Shelves {
            unplaced: totals(4),
            locations: vec![Location {
                id: LocationId("caixa".to_owned()),
                name: String::new(),
                cover: None,
                priciest: None,
                totals: totals(1),
            }],
            ..Shelves::default()
        };
        Was {
            lines: vec![Line::of(&card("a", 4, None))],
            shelves: Some(shelves),
        }
    }

    fn landed(change: &Change, unplaced: u32, boxed: u32) -> Option<bool> {
        let now = [card("a", unplaced, None), card("b", boxed, Some("caixa"))];
        change.landed(&was(), &now[usize::from(unplaced == 0)..])
    }

    #[test]
    fn a_move_without_an_answer_is_told_by_both_places() {
        let to = Some(LocationId("caixa".to_owned()));
        let id = CollectionCardId("a".to_owned());
        let some = SomeCopies {
            card: id.clone(),
            quantity: 1,
        };
        let part = Change::Split(some, to.clone());
        assert_eq!(landed(&part, 3, 2), Some(true));
        assert_eq!(landed(&part, 4, 1), Some(false));
        // A origem parece intocada, e o destino diz outra coisa.
        assert_eq!(landed(&part, 4, 2), None);
        assert_eq!(landed(&part, 3, 1), None);

        let all = Change::Move(vec![id], to);
        assert_eq!(landed(&all, 0, 5), Some(true));
        assert_eq!(landed(&all, 0, 1), None);
        assert_eq!(landed(&all, 4, 1), Some(false));
        // Sem as contas de antes não há como dizer.
        let blind = Was {
            shelves: None,
            ..was()
        };
        let now = [card("a", 4, None), card("b", 1, Some("caixa"))];
        assert_eq!(part.landed(&blind, &now), None);
    }

    #[test]
    fn a_count_without_an_answer_is_told_by_its_number() {
        let change = Change::Count {
            card: CollectionCardId("a".to_owned()),
            from: 4,
            to: 5,
            is_first: true,
        };
        assert_eq!(landed(&change, 5, 1), Some(true));
        assert_eq!(landed(&change, 4, 1), Some(false));
        assert_eq!(landed(&change, 7, 1), None);
    }
}
