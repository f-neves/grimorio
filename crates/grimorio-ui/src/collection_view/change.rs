//! As mudanças da coleção: a fila que as leva ao banco, uma por vez, e o que a resposta de cada
//! uma muda na tela.
//!
//! A tela só muda quando o banco responde. A fila é da página, e não da tela: quem sai antes da
//! resposta não perde o que pediu.
//!
//! Só quantidade vai atrás de quantidade. As outras se calculam sobre as linhas, e por isso só se
//! pedem com a fila vazia, e nada se pede atrás delas: o que a tela mostra é o que o banco tem.
//!
//! A que falhou e se repete também vai sozinha, e antes de gravar relê a coleção: só vai se as
//! linhas dela estão como quando ela falhou.
//!
//! Do momento em que a página perde o banco até outra leitura completa, nada se pede: outra aba pode
//! ter mudado tudo, e o que se calcula sobre a tela seria sobre linhas que já não são aquelas.

use std::{
    cell::RefCell,
    collections::{BTreeMap, HashSet, VecDeque},
    pin::Pin,
    rc::Rc,
    sync::Arc,
};

use grimorio_core::{
    collection::{
        CollectionCard, CollectionCardId, CollectionStore, CollectionWritten, ImportId, LocationId,
        NewCollectionCard, Place, Shelves, SomeCopies,
    },
    storage::{Reply, StoreError},
    undo::CollectionUndo,
};
use leptos::{prelude::*, task::spawn_local};

use super::{Found, PAUSE, act::quiet, find_card, ready, rest};
use crate::{
    Notices,
    browser::grouped,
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
    /// O que as cartas são: condição, acabamento, edição, etiquetas, proxy e troca.
    Remake(Arc<dyn Remake>),
    /// Uma carta nova, que se soma à linha igual, se há.
    Add(Box<NewCollectionCard>),
    Undo(CollectionUndo),
}

/// Uma mudança do que as cartas são. Quem a faz está no pedaço de mudar a coleção.
pub(crate) trait Remake: Send + Sync {
    fn send(&self, store: &dyn CollectionStore) -> Reply<CollectionWritten>;
    /// O que dizer se falhar.
    fn title(&self) -> &'static str;
    fn cards(&self) -> &[CollectionCard];
    /// Como a linha fica, se muda inteira.
    fn after(&self, card: &CollectionCard) -> CollectionCard;
    /// Está no que o banco tem agora? Como em [`Change::landed`].
    fn landed(&self, now: &[CollectionCard]) -> Option<bool>;
}

impl Change {
    fn send(self, store: &dyn CollectionStore) -> Reply<CollectionWritten> {
        match self {
            Self::Count { card, to, .. } => store.set_quantity(card, to),
            Self::Remove(cards) => store.remove_cards(cards),
            Self::Move(cards, to) => store.move_cards(cards, to),
            Self::Split(some, to) => store.move_copies(vec![some], to),
            Self::Remake(remake) => remake.send(store),
            Self::Add(card) => store.add_card(*card),
            Self::Undo(undo) => store.restore(undo),
        }
    }

    /// O que dizer se falhar.
    fn title(&self) -> &'static str {
        match self {
            Self::Count { .. } => "Não consegui mudar a quantidade",
            Self::Remove(_) => "Não consegui remover",
            Self::Move(..) | Self::Split(..) => "Não consegui mover",
            Self::Remake(remake) => remake.title(),
            Self::Add(_) => "Não consegui adicionar a carta",
            Self::Undo(_) => "Não consegui desfazer",
        }
    }

    /// As linhas que ela muda, para a falha de uma mudança velha não ser repetida por cima.
    fn targets(&self) -> HashSet<String> {
        let ids: Vec<&CollectionCardId> = match self {
            Self::Count { card, .. } => vec![card],
            Self::Remove(cards) | Self::Move(cards, _) => cards.iter().collect(),
            Self::Split(some, ..) => vec![&some.card],
            Self::Remake(remake) => remake.cards().iter().map(|card| &card.id).collect(),
            Self::Undo(undo) => undo.lines.keys().collect(),
            // Ainda não tem linha: vale o que a distingue das outras.
            Self::Add(card) => return HashSet::from([line_name(card)]),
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

    /// Como fica a linha que vai inteira, para a achar se ela se juntou a outra.
    fn after(&self, card: &CollectionCard) -> Option<CollectionCard> {
        match self {
            Self::Move(_, to) => Some(CollectionCard {
                location: to.clone(),
                ..card.clone()
            }),
            Self::Remake(remake) => Some(remake.after(card)),
            _ => None,
        }
    }

    /// A mudança está no que o banco tem agora? `None` se não dá para dizer: só vale o que bate por
    /// inteiro, na origem e no destino.
    fn landed(&self, was: &Was, now: &[CollectionCard]) -> Option<bool> {
        if let Self::Remake(remake) = self {
            return remake.landed(now);
        }
        if let Self::Add(card) = self {
            let ((all, same), had) = (holding(card, now), was.holding?);
            let all = all.checked_sub(had.0)?;
            // As duas contas têm de dizer o mesmo.
            return match same.checked_sub(had.1)? {
                same if same != all => None,
                0 => Some(false),
                new => (new == u64::from(card.quantity)).then_some(true),
            };
        }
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
        let mut places = was.lines.iter().map(|line| &line.0.location);
        let is_untouched = !was.lines.is_empty()
            && was.lines.iter().all(|line| line.is_still(&lines))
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
                let moved = was.lines.iter().filter(|line| line.0.location != *to);
                let moved = moved.map(|line| u64::from(line.0.quantity)).sum();
                ids.iter().all(is_there) && gained(to) == Some(moved)
            }
            Self::Split(some, to) => {
                let had = was.lines.first().map(|line| line.0.quantity);
                let left = find(&some.card).map(|card| card.quantity);
                had.and_then(|had| had.checked_sub(some.quantity)) == left
                    && gained(to) == Some(some.quantity.into())
            }
            // Só o banco sabe o que há num desfazer, e ele o esquece se cai.
            Self::Remake(_) | Self::Add(_) | Self::Undo(_) => false,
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

/// Uma linha que a mudança cita, como estava antes dela. Sem o que muda quando a ficha chega.
#[derive(Clone, PartialEq)]
pub(super) struct Line(CollectionCard);

impl Line {
    pub(super) fn of(card: &CollectionCard) -> Self {
        Self(CollectionCard {
            name: String::new(),
            oracle_id: None,
            printing: None,
            ..card.clone()
        })
    }

    /// Entre as linhas de agora, ela está igual?
    fn is_still(&self, now: &BTreeMap<&str, Option<&CollectionCard>>) -> bool {
        let now = now.get(&*self.0.id.0).copied().flatten();
        now.is_some_and(|now| Self::of(now) == *self)
    }
}

/// O que o banco tinha quando a mudança saiu.
#[derive(Clone, Default)]
struct Was {
    lines: Vec<Line>,
    shelves: Option<Shelves>,
    /// Da carta nova, lido logo antes de a gravar: ver [`holding`].
    holding: Option<(u64, u64)>,
}

/// A linha em que a carta nova entra. Ela sempre tem edição.
fn is_line_of(new: &NewCollectionCard, card: &CollectionCard) -> bool {
    let printing = new.printing.as_ref().map(|printing| &printing.id);
    card.location == new.location
        && card.printing_id.as_ref() == printing
        && (card.finish, card.condition) == (new.finish, new.condition)
        && (card.proxy, card.for_trade) == (new.proxy, new.for_trade)
}

/// O que distingue a carta nova das outras, para a falha de uma igual não ser repetida depois.
fn line_name(new: &NewCollectionCard) -> String {
    let place = new.location.as_ref().map_or("", |place| &place.0);
    let printing = new.printing.as_ref().map_or("", |printing| &printing.id);
    let (finish, condition) = (new.finish.code(), new.condition.code());
    format!("nova {place} {printing} {finish} {condition} {}", new.proxy)
}

/// Quantas cópias há no local da carta nova, e quantas na linha em que ela entra.
fn holding(new: &NewCollectionCard, cards: &[CollectionCard]) -> (u64, u64) {
    let mut found = (0, 0);
    for card in cards.iter().filter(|card| card.location == new.location) {
        found.0 += u64::from(card.quantity);
        if is_line_of(new, card) {
            found.1 += u64::from(card.quantity);
        }
    }
    found
}

/// As contas do local da carta nova, lidas do banco. `None` se a leitura falha: sem elas não se
/// saberia se a carta entrou, e ela não vai.
async fn read_holding(new: &NewCollectionCard, bank: &Bank) -> Option<(u64, u64)> {
    let place = match &new.location {
        Some(id) => Place::Location(id.clone()),
        None => Place::Unplaced,
    };
    // Velha só se chegou uma ficha: quem muda as linhas é a fila, que está aqui.
    let read = bank.store.cards(place).await.ok()?;
    Some(holding(new, &read.cards))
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
    /// Escolhida no fim desta importação: as duas se desfazem juntas.
    import: Option<ImportId>,
    edits: Edits,
    /// A mudança que ela desfaz levou a ampliada de uma linha a outra.
    viewed: Option<Viewed>,
    /// Já falhou, e a pessoa pediu de novo.
    is_again: bool,
    /// [`Changes::lost`] quando se pediu: outro número diz que o banco saiu e voltou.
    seen: u32,
}

/// O que vale para a página toda, também depois que a tela sai.
#[derive(Clone)]
pub(super) struct Bank {
    pub(super) store: Rc<dyn CollectionStore>,
    pub(super) changes: Changes,
    pub(super) notices: Notices,
}

impl Bank {
    /// A tela que pediu saiu: a de agora lê de novo.
    fn reread(&self) {
        self.changes.again.update(|again| *again += 1);
    }
}

/// Um pedido que não é de cartas. Vai pela mesma fila, sozinho, e quem o faz sabe o que ele muda.
pub(super) struct Errand {
    /// O que ele muda, para a falha de um velho não ser repetida por cima.
    pub(super) targets: Targets,
    pub(super) run: Box<dyn FnOnce(Bank) -> Work>,
}

type Work = Pin<Box<dyn Future<Output = Effects>>>;

/// O que um pedido desses fez às linhas.
pub(super) enum Effects {
    Nothing,
    /// O que a tela de agora mostra delas, e o desfazer, já não valem. A barra passa a dizer isto.
    Moved(Option<Done>),
    /// Nada se gravou, mas o que a tela mostra pode ser antigo: ela lê de novo, e o desfazer fica.
    Stale,
}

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
    /// A que está no banco, e se é uma que se repete.
    now: Option<(Change, bool)>,
    is_running: bool,
    pending: ArcRwSignal<Pending>,
    /// A tela de agora. A de quem pediu pode já ter saído.
    screen: Option<Edits>,
    /// As contas que o banco confirmou por último.
    shelves: Option<Shelves>,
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
        let now = self
            .now
            .iter()
            .map(|(change, is_again)| (change, *is_again));
        let queued = self.queue.iter().map(|ask| (&ask.change, ask.is_again));
        for (change, is_again) in now.chain(queued) {
            match change.count().filter(|_| !is_again) {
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
}

/// Mexe na fila e diz à tela o que falta.
fn with_jobs<T>(run: impl FnOnce(&mut Jobs) -> T) -> T {
    let (done, signal, pending, waiting) = JOBS.with_borrow_mut(|jobs| {
        let done = run(jobs);
        let waiting = jobs.bank.as_ref().map(|bank| bank.notices.waiting);
        (done, jobs.pending.clone(), jobs.pending(), waiting)
    });
    if let Some(waiting) = waiting {
        waiting.hold_collection(pending != Pending::default());
    }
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

/// O que a barra diz: a última mudança, ou o arquivo que se salvou.
#[derive(Clone, PartialEq)]
pub(super) struct Done {
    pub(super) words: Words,
    pub(super) undo: Option<CollectionUndo>,
    /// Se foi de quantidade, a linha e quantas cópias ela tinha.
    count: Option<(CollectionCardId, u32)>,
    viewed: Option<Viewed>,
    /// É a deste arquivo: o que se escolhe na tela do fim dela se desfaz junto.
    import: Option<ImportId>,
}

impl Done {
    pub(super) fn imported(words: Words, undo: Option<CollectionUndo>, import: ImportId) -> Self {
        Self {
            import: Some(import),
            ..Self::new(words, undo)
        }
    }

    /// Ainda desfaz esta importação inteira?
    pub(super) fn undoes(&self, import: &ImportId) -> bool {
        self.import.as_ref() == Some(import) && self.undo.is_some()
    }

    pub(super) fn new(words: Words, undo: Option<CollectionUndo>) -> Self {
        Self {
            words,
            undo,
            count: None,
            viewed: None,
            import: None,
        }
    }
}

/// A ampliada antes e depois de uma mudança, pelas chaves.
#[derive(Clone, PartialEq)]
pub(super) struct Viewed {
    pub(super) before: String,
    pub(super) after: String,
}

/// A carta aberta que já não está na lista.
#[derive(Clone)]
pub(super) struct Away {
    pub(super) card: CollectionCard,
}

/// O número que se escreve no campo de uma linha, e que ainda não se gravou.
pub(super) struct Typed {
    pub(super) id: String,
    /// No campo da linha, ou no da carta ampliada?
    pub(super) is_row: bool,
    pub(super) name: String,
    /// O que a pessoa via quando começou a escrever.
    pub(super) was: u32,
    pub(super) text: String,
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
    /// A última troca de chave da ampliada: a nova fica no lugar que a outra tinha na ordem.
    pub(super) moved: StoredValue<Option<Viewed>>,
    pub(super) done: RwSignal<Option<Done>>,
    pub(super) typed: RwSignal<Option<Typed>>,
    /// A lista pode não ser a do banco: não se sabe se a última entrou, ou ele saiu e voltou.
    pub(super) is_doubtful: Memo<bool>,
    fresh: Fresh,
    shelved: RwSignal<u32>,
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

/// [`Changes::lost`] quando começou a última leitura completa. `None` depois de uma mudança que não
/// se sabe se entrou.
pub(super) type Fresh = RwSignal<Option<u32>>;

type Put = Arc<dyn Fn(&dyn Fn()) + Send + Sync>;

impl Edits {
    /// Diz isto na barra, se ela não oferece "Desfazer": o aviso o tiraria dela. A tela pode já ter
    /// saído.
    pub(super) fn tell(self, text: String) {
        self.done.try_update(|done| {
            if done.as_ref().is_none_or(|done| done.undo.is_none()) {
                let words = Words {
                    done: text,
                    undone: String::new(),
                };
                *done = Some(Done::new(words, None));
            }
        });
    }

    pub(super) fn new(
        read: RwSignal<Found<Cards>>,
        shelves: RwSignal<Found<Shelves>>,
        place: Place,
        put: Put,
        since: StoredValue<Vec<CollectionWritten>>,
        (tries, fresh): (RwSignal<u32>, Fresh),
        changes: Changes,
    ) -> Self {
        let access = expect_context::<Notices>().access;
        let is_doubtful = Memo::new(move |_| {
            let is_old = fresh.get() != Some(changes.lost.get());
            access.is_coming() || is_old || changes.has_old_shelves()
        });
        let edits = Self {
            read,
            shelves,
            list: StoredValue::new(List { place, put }),
            at: RwSignal::new(String::new()),
            away: RwSignal::new(None),
            moved: StoredValue::new(None),
            done: RwSignal::new(None),
            typed: RwSignal::new(None),
            is_doubtful,
            fresh,
            shelved: changes.shelved,
            since,
            tries,
        };
        // O banco que sai e volta não se lembra mais da mudança.
        Effect::new(move |old: Option<u32>| {
            let lost = changes.lost.get();
            if old.is_some_and(|old| old != lost) {
                edits.done.maybe_update(|done| {
                    let undo = done.as_mut().and_then(|done| done.undo.take());
                    undo.is_some()
                });
            }
            lost
        });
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

    /// O que está escrito no campo desta linha.
    pub(super) fn text(self, id: &str) -> Option<String> {
        let typed = self.typed.read();
        let typed = typed.as_ref().filter(|typed| typed.id == id)?;
        Some(typed.text.clone())
    }

    /// O número escrito não valeu.
    pub(super) fn refuse(typed: Typed, text: &str) {
        let Some(bank) = JOBS.with_borrow(|jobs| jobs.bank.clone()) else {
            return;
        };
        let targets = HashSet::from([typed.id]);
        refuse(
            &bank,
            "Não consegui mudar a quantidade",
            typed.name,
            targets,
            text,
            None,
        );
    }

    /// `was` são as linhas que ela cita, como a tela as mostra.
    pub(super) fn push(self, change: Change, name: String, words: Words, was: Vec<Line>) {
        self.push_from(None, change, name, words, was);
    }

    /// O mesmo. Com `import`, foi na tela do fim daquela importação.
    pub(super) fn push_from(
        self,
        import: Option<ImportId>,
        change: Change,
        name: String,
        words: Words,
        was: Vec<Line>,
    ) {
        let seen = JOBS.with_borrow_mut(|jobs| {
            if let Some(shelves) = self.shelves.try_get_untracked().as_ref().and_then(ready)
                && jobs.queue.is_empty()
                && jobs.now.is_none()
            {
                jobs.shelves = Some(Shelves::clone(shelves));
            }
            let bank = jobs.bank.as_ref();
            bank.map_or(0, |bank| bank.changes.lost.get_untracked())
        });
        let is_undo = matches!(change, Change::Undo(_));
        let done = self.done.try_get_untracked().flatten();
        let viewed = done.filter(|_| is_undo).and_then(|done| done.viewed);
        enqueue(Ask {
            change,
            name,
            words,
            was,
            import,
            edits: self,
            viewed,
            is_again: false,
            seen,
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
        let viewed = self.follow(ask, &written, &place);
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
            self.done.set(done.map(|done| Done { viewed, ..done }));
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
        // Também a ampliada, que pode não ser dela.
        let mut removed = vec![CollectionCardId(self.at.get_untracked())];
        removed.extend(ask.was.iter().map(|line| line.0.id.clone()));
        removed.retain(|id| seen.cards.iter().all(|card| card.id != *id));
        let written = CollectionWritten {
            changed: seen.cards.clone(),
            removed,
            ..CollectionWritten::default()
        };
        self.follow(ask, &written, &place);
        let here = seen.cards.iter().filter(|card| is_in(card, &place));
        let cards = Arc::new(Cards::new(here.cloned().collect()));
        put(&|| self.read.set(Found::Ready(cards.clone(), None)));
        let shelves = Arc::new(seen.shelves.clone());
        self.shelves.set(Found::Ready(shelves, None));
        // Ela é de depois de tudo o que saiu da fila.
        self.fresh.set(Some(seen.lost));
        self.shelved.set(seen.lost);
        // A leitura em curso pode ser de antes, e sem o que se perdeu: outra toma o lugar dela.
        self.tries.update(|tries| *tries += 1);
    }

    /// O que a barra diz. Os toques seguidos na quantidade se desfazem de uma vez.
    fn join(self, ask: &Ask, written: &CollectionWritten) -> Option<Done> {
        let Ask {
            change,
            name,
            words,
            ..
        } = ask;
        let mut done = Done::new(words.clone(), written.undo.clone());
        // A escolha de outra importação, ou a mudança feita em outra tela, tem o próprio desfazer.
        if let Some(id) = &ask.import
            && let Some(before) = self.done.get_untracked().filter(|done| done.undoes(id))
            && let Some(later) = done.undo.take()
        {
            match before.undo.unwrap_or_default().then(later) {
                Ok(undo) => return Some(Done::imported(before.words, Some(undo), id.clone())),
                Err(later) => done.undo = Some(later),
            }
        }
        if let Change::Add(new) = change {
            let mut lines = written.changed.iter();
            let line = lines.find(|card| is_line_of(new, card));
            if let Some(line) = line.filter(|line| line.quantity > new.quantity) {
                let all = grouped(line.quantity.into());
                done.words.done = format!("{}. Com as iguais, agora são {all}", words.done);
            }
        }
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
    /// se juntou, e volta com o desfazer. Diz de que linha a qual ela foi.
    fn follow(self, ask: &Ask, written: &CollectionWritten, place: &Place) -> Option<Viewed> {
        document().query_selector("dialog.viewer[open]").ok()??;
        let at = self.at.get_untracked();
        let card = {
            let read = self.read.read_untracked();
            let away = self.away.read_untracked();
            find_card(&read, away.as_ref(), &at)?.clone()
        };
        let find = |is_it: &dyn Fn(&CollectionCard) -> bool| {
            written.changed.iter().find(|card| is_it(card)).cloned()
        };
        // Se a pessoa não foi a outra depois.
        let undone = ask.viewed.as_ref().filter(|viewed| viewed.after == at);
        let back = undone.and_then(|viewed| find(&|other| other.id.0 == viewed.before));
        let mine = || find(&|other| other.id == card.id);
        let twin = || {
            let after = ask.change.after(&card)?;
            let is_gone = written.removed.contains(&card.id);
            find(&|other| is_gone && other.location == after.location && is_same(other, &after))
        };
        let Some(now) = back.or_else(mine).or_else(twin) else {
            // Saiu da coleção: a ampliada fecha, também a que já estava em outro local.
            if written.removed.contains(&card.id) {
                self.away.set(None);
            }
            return None;
        };
        let is_here = is_in(&now, place);
        let id = now.id.0.clone();
        let viewed = Viewed {
            before: at,
            after: id.clone(),
        };
        if viewed.before != id {
            self.moved.set_value(Some(viewed.clone()));
        }
        self.away.set((!is_here).then_some(Away { card: now }));
        self.at.set(id);
        Some(viewed)
    }

    /// A ampliada que já não está na lista não vem com ela: lê o número dela à parte.
    pub(super) async fn read_away(self, store: Rc<dyn CollectionStore>) -> Result<(), StoreError> {
        let id = || Some(self.away.read_untracked().as_ref()?.card.id.clone());
        let Some(card) = id() else {
            return Ok(());
        };
        let read = store.cards(Place::Everywhere).await?;
        // O que se gravou enquanto ela vinha já está na tela.
        let is_newer = self.since.with_value(|since| {
            let mut changed = since.iter().flat_map(|written| &written.changed);
            changed.any(|other| other.id == card)
        });
        if is_newer || id().as_ref() != Some(&card) {
            return Ok(());
        }
        let now = read.cards.into_iter().find(|other| other.id == card);
        if now.is_none() {
            // A ampliada fecha, e a barra diz por quê.
            let name = self.away.read_untracked();
            let name = name.as_ref().map(|away| away.card.shown_name().to_owned());
            let done = format!("{}: não está mais onde estava", name.unwrap_or_default());
            let words = Words {
                done,
                undone: String::new(),
            };
            self.done.set(Some(Done::new(words, None)));
        }
        // A que voltou à lista vem com ela.
        let is_away = |card: &CollectionCard| {
            let list = self.list.read_value();
            !is_in(card, &list.place)
        };
        let now = now.filter(is_away);
        self.away.update(|away| {
            let old = away.take();
            *away = old.and(now).map(|card| Away { card });
        });
        Ok(())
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
        if let Some((card, now)) = ask.change.count().filter(|_| !ask.is_again) {
            for queued in &mut jobs.queue {
                if let Change::Count { card: line, to, .. } = &mut queued.change
                    && line == card
                {
                    *to = now;
                    // A tela de quem tocou por último é a que mostra o desfazer.
                    queued.edits = ask.edits;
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
            let effects = (errand.run)(bank).await;
            waiting.end(wait);
            let screen = with_jobs(|jobs| {
                jobs.is_away = false;
                jobs.screen
            });
            if !matches!(effects, Effects::Nothing)
                && let Some(screen) = screen.filter(|screen| screen.is_there())
            {
                if let Effects::Moved(done) = effects {
                    screen.done.set(done);
                }
                screen.fresh.set(None);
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
            jobs.now = Some((ask.change.clone(), ask.is_again));
            Some(Some((ask, bank, jobs.shelves.clone())))
        });
        let (ask, bank, mut shelves) = match next {
            Some(Some(next)) => next,
            Some(None) => continue,
            None => return,
        };
        let Notices { waiting, .. } = bank.notices;
        let wait = waiting.start(Kind::Write);
        if ask.is_again || ask.seen != bank.changes.lost.get_untracked() {
            // Outra mudança, ou outra aba, pode ter mexido nas linhas desde então.
            let seen = look(&bank).await;
            let is_still = |seen: &Seen| {
                let lines = by_key(&seen.cards);
                ask.was.iter().all(|line| line.is_still(&lines))
            };
            if !seen.as_ref().is_some_and(is_still) || ask.is_late(&bank) {
                waiting.end(wait);
                ask.give_up(&bank, seen.as_ref());
                continue;
            }
            if let Some(seen) = seen {
                let screen = JOBS.with_borrow(|jobs| jobs.screen);
                if let Some(screen) = screen.filter(|screen| screen.is_there()) {
                    screen.show_all(&ask, &seen);
                }
                shelves = Some(seen.shelves);
            }
        }
        let was = Was {
            lines: ask.was.clone(),
            shelves,
            holding: match &ask.change {
                Change::Add(card) => read_holding(card, &bank).await,
                _ => None,
            },
        };
        // O banco pode ter saído enquanto se lia, ou não ter respondido.
        if ask.is_late(&bank) || ask.is_new() && was.holding.is_none() {
            waiting.end(wait);
            ask.give_up(&bank, None);
            continue;
        }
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
    /// [`Changes::lost`] quando se começou a ler.
    lost: u32,
}

/// Lê tudo. `None` se não deu, ou se algo muda enquanto se lê.
async fn look(bank: &Bank) -> Option<Seen> {
    for _ in 0..MOST_LOOKS {
        let lost = bank.changes.lost.get_untracked();
        let read = bank.store.cards(Place::Everywhere).await.ok()?;
        if !read.is_outdated {
            let shelves = bank.store.shelves().await.ok()?;
            // O banco pode ter saído e voltado no meio.
            if lost == bank.changes.lost.get_untracked() {
                return Some(Seen {
                    cards: read.cards,
                    shelves,
                    lost,
                });
            }
        }
        rest(PAUSE).await;
    }
    None
}

/// Quantas vezes se relê a coleção que muda enquanto vem.
const MOST_LOOKS: u32 = 3;

/// Da mudança que não chegou a sair.
const STALE: &str = "Nada foi mudado: as cartas mudaram depois do pedido. Confira e peça de novo.";

/// Da carta nova que falhou, depois que o banco saiu e voltou.
const DOUBT: &str = "Não se sabe se a carta entrou: o banco saiu e voltou depois do pedido. Confira \
                     na coleção antes de adicionar de novo.";

impl Ask {
    /// É uma carta nova pedida antes de o banco sair e voltar? O local pode ser outro, e as contas
    /// que diriam se ela entrou já não valem.
    fn is_late(&self, bank: &Bank) -> bool {
        self.is_new() && self.seen != bank.changes.lost.get_untracked()
    }

    fn is_new(&self) -> bool {
        matches!(self.change, Change::Add(_))
    }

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
        let landed = landed.filter(|has_landed| *has_landed || !self.is_late(bank));
        self.settle(bank, reply.as_ref().ok(), landed, seen);
        let screen = JOBS.with_borrow(|jobs| jobs.screen);
        let screen = screen.filter(|screen| screen.is_there());
        let is_mine = screen.is_some_and(|screen| screen.at == self.edits.at);
        let error = match reply {
            Ok(written) => {
                match screen {
                    Some(screen) => {
                        // Os locais vêm com a resposta.
                        let changes = bank.changes;
                        changes.shelved.set(changes.lost.get_untracked());
                        screen.show(&self, written, is_mine);
                    }
                    None => bank.reread(),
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
                // Com estes nada mudou. A dúvida que uma anterior deixou continua.
                if !matches!(error, StoreError::NoSpace | StoreError::InUse) {
                    screen.fresh.set(None);
                }
                screen.tries.update(|tries| *tries += 1);
            }
            (None, _) => bank.reread(),
        }
        if landed == Some(true) {
            // Entrou, mas o desfazer se perdeu com a resposta.
            if is_mine {
                let edits = self.edits;
                let written = CollectionWritten {
                    changed: seen.map_or_default(|seen| seen.cards.clone()),
                    ..CollectionWritten::default()
                };
                edits.done.set(edits.join(&self, &written));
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
        }
        with_jobs(|jobs| {
            jobs.now = None;
            jobs.shelves = match (written, seen) {
                (Some(written), _) => Some(written.shelves.clone()),
                (None, Some(seen)) => Some(seen.shelves.clone()),
                // O que não entrou não muda as contas.
                (None, None) => jobs.shelves.take().filter(|_| landed == Some(false)),
            };
            let Some((card, now)) = self.change.count() else {
                return;
            };
            // As seguintes da mesma linha partem do número confirmado, ou caem junto.
            jobs.queue.retain_mut(|ask| match &mut ask.change {
                Change::Count {
                    card: line, from, ..
                } if line == card => {
                    *from = now;
                    ask.was.iter_mut().for_each(|line| line.0.quantity = now);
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
        let Notices { failure, .. } = bank.notices;
        let title = self.change.title();
        let targets = Arc::new(self.change.targets());
        let name = self.name.clone();
        let (is_new, is_late) = (self.is_new(), self.is_late(bank));
        let retry = can_repeat.then(|| self.again(bank));
        failure.tell(title, name, targets, (error, is_known), retry, None);
        if is_new {
            failure.doubt_when_lost(DOUBT);
        }
        if is_late {
            failure.doubt_all();
        }
    }

    fn again(self, bank: &Bank) -> Retry {
        let Notices { access, .. } = bank.notices;
        let again = Self {
            is_again: true,
            ..self
        };
        Arc::new(move || {
            access.revive();
            // O desfazer aparece na tela em que se pediu de novo.
            let screen = JOBS.with_borrow(|jobs| jobs.screen);
            let edits = screen.filter(|screen| screen.is_there());
            let edits = edits.unwrap_or(again.edits);
            enqueue(Self {
                edits,
                ..again.clone()
            });
        })
    }

    /// Não repete: as linhas mudaram, ou não deu para ler como estão. Diz isso, e mostra o que há.
    fn give_up(self, bank: &Bank, seen: Option<&Seen>) {
        let screen = with_jobs(|jobs| {
            jobs.now = None;
            // As seguintes da mesma linha partem do número dela, e caem junto.
            if let Some((card, _)) = self.change.count() {
                let is_other = |ask: &Ask| ask.change.count().is_none_or(|(line, _)| line != card);
                jobs.queue.retain(is_other);
            }
            jobs.shelves = seen.map(|seen| seen.shelves.clone());
            jobs.screen
        });
        match (screen.filter(|screen| screen.is_there()), seen) {
            (Some(screen), Some(seen)) => screen.show_all(&self, seen),
            (Some(screen), None) => screen.tries.update(|tries| *tries += 1),
            (None, _) => bank.reread(),
        }
        let (is_new, is_late) = (self.is_new(), self.is_late(bank));
        let (text, can_repeat) = match seen {
            // Já foi ao banco uma vez.
            _ if is_late && self.is_again => (DOUBT, false),
            None if !is_late => (
                "Nada foi mudado: não consegui ler a coleção para conferir as cartas.",
                true,
            ),
            _ => (STALE, false),
        };
        let doubt = if self.is_again { DOUBT } else { STALE };
        let (title, targets) = (self.change.title(), self.change.targets());
        let name = self.name.clone();
        let retry = can_repeat.then(|| self.again(bank));
        refuse(bank, title, name, targets, text, retry);
        if is_new && can_repeat {
            bank.notices.failure.doubt_when_lost(doubt);
        }
    }
}

/// Nada se gravou, e a janela diz por quê.
fn refuse(
    bank: &Bank,
    title: &'static str,
    name: String,
    targets: HashSet<String>,
    text: &str,
    retry: Option<Retry>,
) {
    leptos::logging::error!("{title}: {text}");
    let failure = bank.notices.failure;
    failure.say(title, name, Arc::new(targets), text.to_owned(), retry, None);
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
            CollectionCard, CollectionCardId, Location, LocationId, NewCollectionCard, Shelves,
            SomeCopies, Totals,
        },
        csv::{CardCondition, CardFinish},
    };

    use super::{Change, Line, Was, holding};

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
            holding: None,
        }
    }

    #[test]
    fn a_new_card_without_an_answer_is_told_by_the_place_and_by_its_line() {
        let new = NewCollectionCard {
            name: "Opt".to_owned(),
            location: None,
            quantity: 2,
            finish: CardFinish::Nonfoil,
            condition: CardCondition::NearMint,
            proxy: false,
            for_trade: false,
            printing: None,
        };
        let foil = |quantity| CollectionCard {
            finish: CardFinish::Foil,
            ..card("b", quantity, None)
        };
        let before = [card("a", 4, None), foil(1), card("c", 7, Some("caixa"))];
        assert_eq!(holding(&new, &before), (5, 4));
        let was = Was {
            holding: Some(holding(&new, &before)),
            ..Was::default()
        };
        let change = Change::Add(Box::new(new));
        let landed = |same, other| change.landed(&was, &[card("a", same, None), foil(other)]);
        assert_eq!(landed(4, 1), Some(false));
        assert_eq!(landed(6, 1), Some(true));
        // Só uma das contas bate, ou o número é outro: não se sabe.
        assert_eq!(landed(4, 3), None);
        assert_eq!(landed(6, 0), None);
        assert_eq!(landed(5, 1), None);
        assert_eq!(landed(3, 1), None);
        // Sem ter lido antes, também não.
        assert_eq!(change.landed(&Was::default(), &before), None);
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
